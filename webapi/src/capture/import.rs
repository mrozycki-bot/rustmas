//! Taking over the points file of earlier versions, once. To be removed with the setting
//! `controller.points_path`.

use std::{fs, io, path::Path, time::SystemTime};

use anyhow::{Context, bail};
use log::{info, warn};
use rustmas_animator::points_from_path;
use webapi_model::capture::{CaptureKind, CaptureSource, MAX_CAPTURE_LIGHT_COUNT};

use super::storage::{NewSession, Positions, SessionId, Storage, StorageError};
use crate::{
    config::RustmasConfig,
    points::{self, PointsSource, PointsStore},
    requests::blocking,
};

type Point = (f64, f64, f64);

/// How a points file says that a light has no position.
const MISSING: Point = (-1.0, -1.0, -1.0);

/// Makes the points file of the configuration a capture session, and its points those in use, if no
/// points have been stored yet. The file is never changed.
pub async fn import_points(config: &RustmasConfig, store: &PointsStore) -> anyhow::Result<()> {
    let Some(path) = config.controller.points_path.clone() else {
        if store.source().is_none() {
            info!("Using the example layout, as no capture has been applied yet");
        }
        return Ok(());
    };
    if store.source().is_some() {
        warn!(
            "controller.points_path is ignored, as the points are in the database now: remove it \
             from the configuration"
        );
        return Ok(());
    }
    let Some((points, modified)) = read(&path)? else {
        warn!(
            "There is no points file {} to import, using the example layout",
            path.display()
        );
        return Ok(());
    };

    let storage = Storage::new(&config.capture.path);
    let imported = points.clone();
    let session = blocking(move || create_session(&storage, &imported, modified))
        .await
        .map_err(anyhow::Error::msg)?;
    match session {
        Ok(id) => {
            let source = PointsSource {
                session: id.to_string(),
                inputs_revision: 0,
                positions_version: None,
                offset: [0.0; 3],
            };
            store.replace(source, points).await?;
            info!(
                "Imported {} as capture session {id}. The file is not used anymore: remove \
                 controller.points_path from the configuration",
                path.display()
            );
        }
        // The lights should work without the directory of the captures.
        Err(e) => {
            warn!(
                "Using the points of {}, but they cannot be imported, which will be tried again at \
                 the next start: {e}",
                path.display()
            );
            store.use_temporarily(points);
        }
    }
    Ok(())
}

/// The points in the file, and when it was changed. `None` if there is no file.
fn read(path: &Path) -> anyhow::Result<Option<(Vec<Point>, SystemTime)>> {
    let context = || format!("cannot read the points file {}", path.display());
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(context),
    };
    // Docker creates a directory where a file to be mounted is missing.
    if metadata.is_dir() {
        return Ok(None);
    }
    let points = points_from_path(path).with_context(context)?;
    points::check(&points)
        .map_err(anyhow::Error::msg)
        .with_context(context)?;
    if points.len() > MAX_CAPTURE_LIGHT_COUNT {
        bail!("{}: it has too many points", context());
    }
    let modified = metadata.modified().unwrap_or_else(|_| SystemTime::now());
    Ok(Some((points, modified)))
}

/// Creates a session with the points, unless an earlier start has done so and was interrupted
/// before the points were in the database.
fn create_session(
    storage: &Storage,
    points: &[Point],
    modified: SystemTime,
) -> Result<SessionId, StorageError> {
    let positions = Positions {
        inputs_revision: 0,
        positions_version: None,
        trunk: Default::default(),
        points: points
            .iter()
            .map(|&point| (point != MISSING).then_some(point))
            .collect(),
    };
    let known: Vec<_> = positions.points.iter().flatten().collect();
    let kind = if known.windows(2).all(|pair| pair[0].2 == pair[1].2) {
        CaptureKind::TwoD
    } else {
        CaptureKind::ThreeD
    };

    for id in storage.ids()? {
        // Damaged ones are none of ours.
        let Ok(session) = storage.load(&id) else {
            continue;
        };
        if session.source != CaptureSource::Imported
            || session.light_count != points.len()
            || session.kind != kind
        {
            continue;
        }
        match storage.load_positions(&id, session.light_count) {
            Ok(Some(existing)) if existing == positions => return Ok(id),
            // Interrupted between the two files.
            Ok(None) => {
                storage.save_positions(&id, &positions)?;
                return Ok(id);
            }
            _ => {}
        }
    }

    let (id, _) = storage.create(NewSession {
        kind,
        light_count: points.len(),
        debug_images: false,
        source: CaptureSource::Imported,
        name: None,
        created_at: modified.into(),
    })?;
    storage.save_positions(&id, &positions)?;
    Ok(id)
}
