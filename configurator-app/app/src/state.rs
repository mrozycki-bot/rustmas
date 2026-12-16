use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use rustmas_configurator_app_bridge::Settings;
use tokio::sync::watch;

use crate::{
    rig::{Incoming, Pending},
    settings,
};

/// The capture which is running.
pub struct Running {
    pub cancel: watch::Sender<bool>,
    pub pending: Arc<Pending>,
}

pub struct AppState {
    settings_path: PathBuf,
    settings: Mutex<Settings>,
    capture: Mutex<Option<Running>>,
}

impl AppState {
    pub fn new(settings_path: PathBuf) -> Self {
        Self {
            settings: Mutex::new(settings::load(&settings_path)),
            settings_path,
            capture: Mutex::new(None),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings
            .lock()
            .expect("no panic under the lock")
            .clone()
    }

    pub fn set_settings(&self, new: Settings) -> Result<Settings, String> {
        let new = settings::validate(&new)?;
        settings::save(&self.settings_path, &new)?;
        *self.settings.lock().expect("no panic under the lock") = new.clone();
        Ok(new)
    }

    /// Makes room for a capture. At most one runs.
    pub fn begin_capture(&self, running: Running) -> Result<(), String> {
        let mut capture = self.capture.lock().expect("no panic under the lock");
        if capture.is_some() {
            return Err("a capture is running already".to_owned());
        }
        *capture = Some(running);
        Ok(())
    }

    pub fn end_capture(&self) {
        self.capture.lock().expect("no panic under the lock").take();
    }

    pub fn cancel_capture(&self) {
        if let Some(running) = self
            .capture
            .lock()
            .expect("no panic under the lock")
            .as_ref()
        {
            let _ = running.cancel.send(true);
        }
    }

    /// Hands an answer of the web view to the capture which asked. `false` if nothing waits.
    pub fn deliver(&self, request: u64, incoming: Incoming) -> bool {
        let pending = self
            .capture
            .lock()
            .expect("no panic under the lock")
            .as_ref()
            .map(|running| running.pending.clone());
        pending.is_some_and(|pending| pending.answer(request, incoming))
    }
}
