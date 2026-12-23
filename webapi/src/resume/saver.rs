use std::{collections::HashMap, time::Duration};

use log::{error, warn};
use tokio::{
    sync::{oneshot, watch},
    task::JoinHandle,
    time::sleep,
};
use webapi_model::{ParameterValue, state::StateUpdate};

use super::Storage;
use crate::state::{SharedState, State};

/// Pause between writes, so that dragging a slider doesn't wear out an SD card.
const WRITE_INTERVAL: Duration = Duration::from_secs(1);

/// The task which stores what plays, whenever it changes.
pub struct Saver {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Saver {
    /// Stores the changes made from now on. What is stored already stays until then, so that an
    /// animation or a device which was missing at this start gets another chance at the next.
    pub fn start(storage: Storage, state: &SharedState) -> Self {
        let mut state = state.subscribe();
        let (seen, generators) = {
            let current = state.borrow_and_update();
            (
                current.revision(),
                generator_values(&current.since(None)).unwrap_or_default(),
            )
        };
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(
            Writer {
                storage,
                state,
                seen,
                generators,
            }
            .run(stopped),
        );
        Self { stop, task }
    }

    /// Stores the last changes and stops.
    pub async fn stop(self) {
        let _ = self.stop.send(());
        if let Err(e) = self.task.await {
            error!("Storing what plays failed unexpectedly: {e}");
        }
    }
}

type GeneratorValues = HashMap<String, HashMap<String, ParameterValue>>;

fn generator_values(update: &StateUpdate) -> Option<GeneratorValues> {
    update.event_generators.as_ref().map(|generators| {
        generators
            .iter()
            .map(|g| (g.id.clone(), g.values.clone()))
            .collect()
    })
}

struct Writer {
    storage: Storage,
    state: watch::Receiver<State>,
    /// The revision which has been stored.
    seen: u64,
    /// The values of the event generators at that revision.
    generators: GeneratorValues,
}

impl Writer {
    async fn run(mut self, mut stopped: oneshot::Receiver<()>) {
        loop {
            let last = tokio::select! {
                changed = self.state.changed() => changed.is_err(),
                _ = &mut stopped => true,
            };
            if let Err(e) = self.write().await {
                // Tried again with the next change.
                warn!("Cannot store what plays: {e}");
            }
            if last {
                return;
            }
            tokio::select! {
                () = sleep(WRITE_INTERVAL) => {}
                _ = &mut stopped => {
                    if let Err(e) = self.write().await {
                        warn!("Cannot store what plays: {e}");
                    }
                    return;
                }
            }
        }
    }

    async fn write(&mut self) -> anyhow::Result<()> {
        let (revision, update) = {
            let state = self.state.borrow_and_update();
            (state.revision(), state.since(Some(self.seen)))
        };
        if let Some(playing) = &update.playing {
            let animation = playing.animation.as_ref();
            self.storage
                .save_playing(animation.map(|a| (a.id.as_str(), &a.values)))
                .await?;
        } else if let Some(playing) = &update.values {
            self.storage
                .save_playing(Some((&playing.animation_id, &playing.values)))
                .await?;
        }
        // Only the ones changed: the others keep following their defaults, such as the default
        // audio device.
        if let Some(generators) = generator_values(&update) {
            for (id, values) in &generators {
                if self.generators.get(id) != Some(values) {
                    self.storage.save_generator(id, values).await?;
                }
            }
            self.generators = generators;
        }
        self.seen = revision;
        Ok(())
    }
}
