//! Replacing the points in use while the backend runs.

use rustmas_animator::Controller;
use webapi_model::capture::ReplacePointsResponse;

use super::store::{PointsSource, PointsStore, StoreError};
use crate::{animations, state::SharedState};

#[derive(Debug, thiserror::Error)]
pub enum ReplaceError {
    #[error(transparent)]
    Store(#[from] StoreError),

    #[error("a capture session is active, release it first")]
    LightsReserved,
}

/// Stores new points and starts using them: in frames of the controller, in the visualizer and in
/// animations, including the running one.
///
/// The caller holds the lock of the controller throughout, so that no other change of the
/// animation or of the points can happen in between, and the lights must not be reserved. Must not
/// be cancelled half way, see [`crate::requests::detached`].
pub async fn replace_active_points(
    controller: &mut Controller,
    store: &PointsStore,
    animations: &animations::Logic,
    state: &SharedState,
    source: PointsSource,
    points: Vec<(f64, f64, f64)>,
) -> Result<ReplacePointsResponse, ReplaceError> {
    if controller.lights_reserved() {
        return Err(ReplaceError::LightsReserved);
    }
    let point_count = points.len();
    store.replace(source, points.clone()).await?;

    animations.set_points(points);
    controller.set_point_count(point_count).await;
    state.points_changed(store.in_use());
    let animation = animations.recreate(controller).await;

    Ok(ReplacePointsResponse {
        point_count,
        animation,
    })
}
