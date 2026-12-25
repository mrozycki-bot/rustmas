//! The commands which don't capture anything: `apply` and `sessions`.

use webapi_model::capture::{
    AnimationReload, CaptureSessionState, CaptureSessionSummary, ReplacePointsResponse,
};

use crate::{
    api::{Backend, Failure, SHORT_RETRIES, explain, failure, retry},
    console::Ui,
};

/// How often a request which is safe to repeat is tried.
const ATTEMPTS: u32 = 5;

/// Tells what replacing the active points has done.
pub fn report_replaced(ui: &mut Ui, replaced: &ReplacePointsResponse) {
    ui.say(format!(
        "Replaced the active points, there are {} now",
        replaced.point_count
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
    fn sizes_are_readable() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1000), "1.0 kB");
        assert_eq!(size(612_345_678), "612.3 MB");
        assert_eq!(size(999_999_999), "1.0 GB");
        assert_eq!(size(3_200_000_000), "3.2 GB");
    }
}
