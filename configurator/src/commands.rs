//! The commands which don't capture anything: `apply`, `center` and `sessions`.

use webapi_model::capture::{
    AnimationReload, CaptureSessionState, CaptureSessionSummary, CenterPointsRequest,
    ReplacePointsResponse,
};

use crate::{
    api::{Backend, Failure, SHORT_RETRIES, explain, failure, retry},
    console::Ui,
};

/// How often a request which is safe to repeat is tried.
const ATTEMPTS: u32 = 5;
/// How far apart coordinates of the active points can be and still count as the same, as they are
/// reported with limited precision.
const TOLERANCE: f64 = 1e-4;

/// Tells what replacing the active points has done.
pub fn report_replaced(ui: &mut Ui, replaced: &ReplacePointsResponse) {
    ui.say(format!(
        "Replaced the active points, there are {} now. The previous points file has been copied \
         to {} on the backend",
        replaced.point_count, replaced.backup
    ));
    match &replaced.animation {
        AnimationReload::NoAnimation => {}
        AnimationReload::Reloaded { animation_id } => {
            ui.say(format!("Restarted the animation {animation_id}"));
        }
        AnimationReload::TurnedOff {
            animation_id,
            reason,
        } => ui.warn(format!(
            "The animation {animation_id} couldn't be started with the new points and has been \
             turned off: {reason}"
        )),
    }
    ui.say("A visualizer open in a browser needs a page reload to show the new positions");
}

pub async fn apply<B: Backend>(api: &B, ui: &mut Ui, id: &str) -> Result<(), String> {
    // Applying twice does no harm.
    let replaced = retry(api, ui, ATTEMPTS, async |api: &B| {
        api.apply_session(id).await
    })
    .await
    .map_err(|e| format!("cannot apply session {id}: {}", explain(&e)))?;
    report_replaced(ui, &replaced);
    Ok(())
}

pub async fn center<B: Backend>(
    api: &B,
    ui: &mut Ui,
    offset: CenterPointsRequest,
) -> Result<(), String> {
    if offset.x == 0.0 && offset.y == 0.0 && offset.z == 0.0 {
        return Err("nothing to do: give the center of the tree with -x, -y or -z".to_owned());
    }
    // To tell afterwards whether a request without an answer has done anything.
    let before = retry(api, ui, SHORT_RETRIES, async |api: &B| {
        api.active_points().await
    })
    .await
    .map_err(|e| format!("cannot read the active points: {}", explain(&e)))?;

    let error = match api.center_points(&offset).await {
        Ok(replaced) => {
            report_replaced(ui, &replaced);
            return Ok(());
        }
        Err(error) => error,
    };
    if failure(&error) != Failure::Unreachable {
        return Err(format!("cannot center the points: {}", explain(&error)));
    }

    // Repeating would move the points a second time if the first request has worked.
    ui.warn(format!(
        "{}. Checking whether the points have been centred...",
        explain(&error)
    ));
    let after = retry(api, ui, ATTEMPTS, async |api: &B| api.active_points().await)
        .await
        .map_err(|e| {
            format!(
                "it is unknown whether the points have been centred, and they cannot be read: {}. \
                 Don't just run this again: every run moves the points",
                explain(&e)
            )
        })?;
    if moved_by(&before, &after, offset) {
        ui.say("The points have been centred, only the answer got lost");
        Ok(())
    } else if after == before {
        Err(
            "the active points are unchanged, although the backend may still be working on the \
             request. Check again before running this again: every run moves the points"
                .to_owned(),
        )
    } else {
        Err(
            "the active points have changed in another way than expected. Check them before \
             running this again"
                .to_owned(),
        )
    }
}

/// Whether `after` is `before` with `offset` subtracted from every point.
fn moved_by(
    before: &[(f32, f32, f32)],
    after: &[(f32, f32, f32)],
    offset: CenterPointsRequest,
) -> bool {
    let close = |before: f32, offset: f64, after: f32| {
        (f64::from(before) - offset - f64::from(after)).abs() < TOLERANCE
    };
    before != after
        && before.len() == after.len()
        && before.iter().zip(after).all(|(before, after)| {
            close(before.0, offset.x, after.0)
                && close(before.1, offset.y, after.1)
                && close(before.2, offset.z, after.2)
        })
}

pub async fn list_sessions<B: Backend>(api: &B, ui: &mut Ui) -> Result<(), String> {
    let list = retry(api, ui, SHORT_RETRIES, async |api: &B| {
        api.list_sessions().await
    })
    .await
    .map_err(|e| format!("cannot list the sessions: {}", explain(&e)))?;
    if list.sessions.is_empty() {
        ui.say("There are no capture sessions");
    } else {
        ui.say(row([
            "ID",
            "STATE",
            "KIND",
            "LIGHTS",
            "CREATED",
            "SIZE",
            "COMPLETED VIEWS",
        ]));
        for session in &list.sessions {
            ui.say(session_row(session));
        }
    }
    Ok(())
}

fn row(columns: [&str; 7]) -> String {
    let [id, state, kind, lights, created, size, views] = columns;
    format!("{id:<20} {state:<8} {kind:<4} {lights:>6} {created:<20} {size:>9}  {views}")
}

fn session_row(session: &CaptureSessionSummary) -> String {
    let state = match session.state {
        CaptureSessionState::Active => "active",
        CaptureSessionState::Inactive => "inactive",
        CaptureSessionState::Damaged => "damaged",
    };
    let kind = session.kind.map_or("-", |kind| match kind.views().len() {
        1 => "2d",
        _ => "3d",
    });
    let lights = session
        .light_count
        .map_or_else(|| "-".to_owned(), |count| count.to_string());
    let views = match &session.problem {
        Some(problem) => problem.clone(),
        None if session.completed_views.is_empty() => "none".to_owned(),
        None => {
            let names: Vec<_> = session.completed_views.iter().map(|v| v.name()).collect();
            let mut views = names.join(", ");
            if session.complete {
                views.push_str(" (complete)");
            }
            views
        }
    };
    row([
        &session.id,
        state,
        kind,
        &lights,
        session.created_at.as_deref().unwrap_or("-"),
        &size(session.size_bytes),
        &views,
    ])
}

/// A number of bytes for people.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.95 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

pub async fn delete_session<B: Backend>(api: &B, ui: &mut Ui, id: &str) -> Result<(), String> {
    let mut lost = false;
    for attempt in 1..=ATTEMPTS {
        match api.delete_session(id).await {
            Ok(()) => break,
            // Gone after a request whose answer got lost.
            Err(error) if lost && error_status(&error) == Some(404) => break,
            Err(error) if failure(&error) == Failure::Unreachable && attempt < ATTEMPTS => {
                lost = true;
                ui.warn(format!("{}. Trying again...", explain(&error)));
                tokio::time::sleep(std::time::Duration::from_secs(attempt.into())).await;
            }
            Err(error) => return Err(format!("cannot delete session {id}: {}", explain(&error))),
        }
    }
    ui.say(format!("Deleted session {id}"));
    Ok(())
}

fn error_status(error: &rustmas_webapi_client::capture::CaptureClientError) -> Option<u16> {
    match error {
        rustmas_webapi_client::capture::CaptureClientError::Api { status, .. } => Some(*status),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centring_is_recognized_in_the_active_points() {
        let offset = CenterPointsRequest {
            x: 0.1,
            y: 0.0,
            z: -0.25,
        };
        let before = vec![(0.5, 1.0, 0.0), (-1.0, -1.0, -1.0)];
        let after: Vec<_> = before
            .iter()
            .map(|&(x, y, z): &(f32, f32, f32)| {
                ((f64::from(x) - 0.1) as f32, y, (f64::from(z) + 0.25) as f32)
            })
            .collect();

        assert!(moved_by(&before, &after, offset));
        assert!(!moved_by(&before, &before, offset));
        assert!(!moved_by(&before, &after[..1], offset));
        // Centred twice.
        assert!(!moved_by(
            &after,
            &after
                .iter()
                .map(|&(x, y, z)| (x - 0.2, y, z + 0.5))
                .collect::<Vec<_>>(),
            offset
        ));
    }

    #[test]
    fn sizes_are_readable() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1000), "1.0 kB");
        assert_eq!(size(612_345_678), "612.3 MB");
        assert_eq!(size(999_999_999), "1.0 GB");
        assert_eq!(size(3_200_000_000), "3.2 GB");
    }
}
