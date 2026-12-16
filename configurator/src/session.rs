//! A capture run from the terminal: the driver captures the views, then the result is saved and
//! applied.

use std::path::PathBuf;

use rustmas_capture_driver::{Backend, Capture, Options as CaptureOptions, Rig, Stop};
use url::Url;
use webapi_model::capture::ReplacePointsResponse;

use crate::{commands::report_replaced, console::SharedUi, output, wording};

pub const DEFAULT_SERVER: &str = "http://localhost:8081/";

/// What to capture, and what to do with the result.
#[derive(Debug, Clone)]
pub struct Options {
    pub capture: CaptureOptions,
    pub output: PathBuf,
    pub apply: bool,
    /// The address of the backend, ending in a slash.
    pub server: Url,
}

/// The `--server` option which a command needs to reach `server`.
pub fn server_option(server: &Url) -> String {
    if server.as_str() == DEFAULT_SERVER {
        String::new()
    } else {
        format!(" --server {server}")
    }
}

/// Captures all views which need it, releases the lights, and saves (and applies) the result.
pub async fn run<B: Backend, R: Rig>(
    capture: &mut Capture<B, R>,
    options: &Options,
    ui: &SharedUi,
) -> Result<(), Stop> {
    let captured = capture.run().await;
    ui.borrow_mut().finish_progress();
    let outcome = match captured {
        Ok(_) => finish(capture, options, ui).await,
        Err(stop) => Err(stop),
    };
    ui.borrow_mut().finish_progress();
    if let Some(id) = capture.session().map(str::to_owned) {
        let mut ui = ui.borrow_mut();
        ui.say(format!("Session ID: {id}"));
        if outcome.is_err() {
            ui.say(resume_hint(capture, options, &id));
        }
    }
    outcome
}

fn resume_hint<B: Backend, R: Rig>(capture: &Capture<B, R>, options: &Options, id: &str) -> String {
    let redo: String = capture
        .redo_pending()
        .iter()
        .map(|view| format!(" --redo {view}"))
        .collect();
    format!(
        "To resume, run `{} --session {id}{redo}` with your other options. Completed views are \
         kept; an unfinished view is captured again from its first light.",
        wording::command(options.capture.kind, &options.server)
    )
}

/// Computes the result, applies it if asked to, and writes it to the output file.
async fn finish<B: Backend, R: Rig>(
    capture: &mut Capture<B, R>,
    options: &Options,
    ui: &SharedUi,
) -> Result<(), Stop> {
    let id = capture
        .session()
        .expect("the session is known by now")
        .to_owned();
    let csv = capture.fetch_csv().await.map_err(|stop| match stop {
        Stop::Failed(reason) => Stop::Failed(format!(
            "{reason}. Views can be captured again with --session {id} --redo VIEW"
        )),
        stop => stop,
    })?;
    let output = options.output.clone();
    // Before applying, which replaces the file if it is the active points file of a backend on
    // this computer.
    let backup = output::back_up(&output);
    if let Ok(Some(backup)) = &backup {
        ui.borrow_mut().say(format!(
            "The previous {} has been copied to {}",
            output.display(),
            backup.display()
        ));
    }
    // Before the file is written, which may be the active points file itself: applying backs
    // up what is in there.
    let applied = if options.apply {
        apply(capture, ui, &id).await
    } else {
        Ok(())
    };
    let written = backup.and_then(|_| output::replace(&output, &csv));
    if let Err(reason) = written {
        let mut message = format!(
            "{reason}. The result stays on the backend: run again with --session {id} and \
             another -o"
        );
        if let Err(Stop::Failed(apply)) = applied {
            message = format!("{apply}. Also, {message}");
        }
        return Err(Stop::Failed(message));
    }
    ui.borrow_mut()
        .say(format!("Light positions written to {}", output.display()));
    applied?;
    if !options.apply {
        ui.borrow_mut().say(format!(
            "To make them the active ones, run `rustmas-configurator{} apply --session {id}`",
            server_option(&options.server)
        ));
    }
    Ok(())
}

async fn apply<B: Backend, R: Rig>(
    capture: &mut Capture<B, R>,
    ui: &SharedUi,
    id: &str,
) -> Result<(), Stop> {
    let replaced: ReplacePointsResponse = capture.apply().await.map_err(|stop| match stop {
        Stop::Failed(reason) => {
            Stop::Failed(format!("{reason}. Try again with `apply --session {id}`"))
        }
        stop => stop,
    })?;
    report_replaced(&mut ui.borrow_mut(), &replaced);
    Ok(())
}

#[cfg(test)]
mod tests;
