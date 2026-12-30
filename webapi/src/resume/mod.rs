//! Continuing after a restart with the animation which played, its values, saved or not, and the
//! parameters of the event generators.

mod saver;
mod storage;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use log::{info, warn};
use rustmas_animator::Controller;
use webapi_model::{playlists::PlaylistEntry, schedule::Scheduled};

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

    let played = storage.fetch_playing().await;
    let id = played.as_ref().ok().and_then(|p| Some(&p.as_ref()?.0));
    if !may_continue(storage, id, program).await {
        info!("The schedule plays something else now than before the restart");
        if let Err(e) = storage.save_playing(None, None, None).await {
            warn!("Cannot forget what played before the restart: {e}");
        }
        return;
    }
    match played {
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
                    if let Err(e) = storage.save_playing(None, None, None).await {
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

/// Whether the schedule lets go on what played before the restart: because it is due, or was chosen by
/// hand and the next change hasn't come yet.
async fn may_continue(storage: &Storage, animation: Option<&String>, program: &Program) -> bool {
    let hold = storage.fetch_hold().await.unwrap_or_else(|e| {
        warn!("Cannot read whether something was changed by hand: {e}");
        None
    });
    // Reported when it is restored.
    let playlist = storage.fetch_playlist().await.ok().flatten();
    let played = animation.map(|id| match playlist {
        Some(playlist) => Scheduled::Playlist {
            playlist_id: playlist.playlist_id,
        },
        None => Scheduled::Animation {
            animation_id: id.clone(),
        },
    });
    program.restore_schedule(hold, played.as_ref())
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
