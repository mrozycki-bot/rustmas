//! Continuing after a restart with the animation which played, its values, saved or not, and the
//! parameters of the event generators.

mod saver;
mod storage;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use log::{info, warn};
use rustmas_animator::Controller;
use webapi_model::playlists::PlaylistEntry;

use crate::{
    animations,
    parameters::{self, reconcile_parameters},
    program::{PlaylistState, Program},
    state::SharedState,
};

pub use saver::Saver;
pub use storage::Storage;

/// Starts what played before the restart. What cannot be restored is left as it is: the backend
/// has to start anyway.
///
/// The parameters of the event generators have to be published afterwards.
pub async fn restore(
    storage: &Storage,
    controller: &Controller,
    animations: &animations::Logic,
    parameters: &parameters::Logic,
    program: &Program,
    state: &SharedState,
) {
    restore_generators(storage, controller).await;

    match storage.fetch_playing().await {
        Ok(Some((id, values))) => {
            let entry = restore_playlist(storage, &id, program).await;
            let playlist = entry.as_ref().map(|(playlist, _)| playlist.clone());
            let resumed = animations
                .resume(&id, values, controller, parameters, entry)
                .await;
            if playlist.is_some() && !matches!(resumed, Ok(true)) {
                // It goes on with the next entry.
                state.playlist_state_changed(playlist);
            }
            match resumed {
                Ok(true) => info!("Continuing with animation {id}"),
                // It would fail at every start.
                Ok(false) => {
                    if let Err(e) = storage.save_playing(None, None).await {
                        warn!("Cannot forget animation {id}: {e}");
                    }
                }
                Err(e) => warn!("Cannot continue with animation {id}, the lights stay off: {e}"),
            }
        }
        Ok(None) => {}
        Err(e) => warn!("Cannot read which animation played last: {e}"),
    }
}

/// The playlist which played with the animation given, and its entry.
async fn restore_playlist(
    storage: &Storage,
    animation_id: &str,
    program: &Program,
) -> Option<(PlaylistState, PlaylistEntry)> {
    let restored = match storage.fetch_playlist().await {
        Ok(Some(stored)) => program
            .restore(stored, animation_id)
            .await
            .map_err(anyhow::Error::from),
        Ok(None) => return None,
        Err(e) => Err(e),
    };
    match restored {
        Ok(Some(restored)) => {
            info!(
                "Continuing with the playlist {:?}",
                restored.0.playlist_name
            );
            Some(restored)
        }
        Ok(None) => {
            warn!("The playlist which played, or its entry, is gone");
            None
        }
        Err(e) => {
            warn!("Cannot continue with the playlist: {e}");
            None
        }
    }
}

async fn restore_generators(storage: &Storage, controller: &Controller) {
    let mut stored = match storage.fetch_generators().await {
        Ok(stored) => stored,
        Err(e) => {
            warn!("Cannot read the stored parameters of the event generators: {e}");
            return;
        }
    };
    if stored.is_empty() {
        return;
    }
    for generator in controller.get_event_generator_parameters().await {
        let Some(stored) = stored.remove(&generator.id) else {
            continue;
        };
        let values =
            reconcile_parameters(generator.values.clone(), stored.clone(), &generator.schema);
        if values != stored {
            warn!(
                "Some stored parameters of {} events are not available now, such as a device \
                 which is not connected",
                generator.id
            );
        }
        // Setting parameters restarts the generator.
        if values == generator.values {
            continue;
        }
        let change = HashMap::from([(generator.id.clone(), values)]);
        if let Err(e) = controller.set_event_generator_parameters(&change).await {
            warn!(
                "Cannot restore the parameters of {} events: {e}",
                generator.id
            );
        }
    }
}
