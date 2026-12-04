//! Replacing the active points while the backend runs.

use actix_web::web;
use log::info;
use rustmas_animator::Controller;
use rustmas_light_detection::center;
use webapi_model::capture::{CenterPointsRequest, ReplacePointsResponse};

use super::store::{PointsStore, StoreError};
use crate::{AnimationController, animations, requests::blocking};

#[derive(Debug, thiserror::Error)]
pub enum ReplaceError {
    #[error(transparent)]
    Store(#[from] StoreError),

    #[error("a capture session is active, release it first")]
    LightsReserved,

    #[error("{0}")]
    Internal(String),
}

/// Writes new points to the points file and starts using them: in frames of the controller, in the
/// visualizer and in animations, including the running one.
///
/// The caller holds the lock of the controller throughout, so that no other change of the
/// animation or of the points can happen in between, and the lights must not be reserved. Must not
/// be cancelled half way, see [`crate::requests::detached`].
pub async fn replace_active_points(
    controller: &mut Controller,
    store: &web::Data<PointsStore>,
    animations: &animations::Logic,
    points: Vec<(f64, f64, f64)>,
) -> Result<ReplacePointsResponse, ReplaceError> {
    if controller.lights_reserved() {
        return Err(ReplaceError::LightsReserved);
    }
    let point_count = points.len();
    let backup = {
        let store = store.clone();
        let points = points.clone();
        blocking(move || store.replace(points))
            .await
            .map_err(ReplaceError::Internal)??
    };

    animations.set_points(points);
    controller.set_point_count(point_count).await;
    let animation = animations.recreate(controller).await;

    Ok(ReplacePointsResponse {
        point_count,
        backup: backup.to_string_lossy().into_owned(),
        animation,
    })
}

/// Subtracts `offset` from every active point, which moves the center of the tree to the origin.
pub async fn center_active_points(
    controller: &AnimationController,
    store: &web::Data<PointsStore>,
    animations: &animations::Logic,
    offset: CenterPointsRequest,
) -> Result<ReplacePointsResponse, ReplaceError> {
    let mut controller = controller.lock().await;
    if controller.lights_reserved() {
        return Err(ReplaceError::LightsReserved);
    }
    info!(
        "Centering the points on ({}, {}, {})",
        offset.x, offset.y, offset.z
    );
    let points = center(&store.current(), (offset.x, offset.y, offset.z));
    replace_active_points(&mut controller, store, animations, points).await
}
