use serde::de::DeserializeOwned;
use tauri::{AppHandle, Runtime, plugin::PluginApi};

use crate::{NativeInfo, NativeShot, Result};

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Result<Device<R>> {
    Ok(Device(app.clone()))
}

pub struct Device<R: Runtime>(#[allow(dead_code)] AppHandle<R>);

fn is_polish_desktop() -> bool {
    for tag in env_languages() {
        let primary = tag.trim().split(['-', '_', '.', '@']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("pl") {
            return true;
        }
        if primary.eq_ignore_ascii_case("en") {
            return false;
        }
    }
    false
}

fn env_languages() -> Vec<String> {
    let mut tags = Vec::new();
    if let Ok(list) = std::env::var("LANGUAGE") {
        for part in list.split(':') {
            let trimmed = part.trim();
            if !trimmed.is_empty() && !matches!(trimmed, "C" | "POSIX") {
                tags.push(trimmed.to_owned());
            }
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty()
                && !trimmed.starts_with("C.")
                && !matches!(trimmed, "C" | "POSIX")
            {
                tags.push(trimmed.to_owned());
            }
        }
    }
    tags
}

impl<R: Runtime> Device<R> {
    /// The operating system's preferred languages, if known from the environment.
    pub fn preferred_languages(&self) -> Result<Vec<String>> {
        Ok(env_languages())
    }

    /// Whether the app may reach the local network. Always on a computer.
    pub fn request_local_network(&self) -> Result<bool> {
        Ok(true)
    }

    pub fn keep_screen_on(&self, _on: bool) -> Result<()> {
        Ok(())
    }

    pub fn lock_orientation(&self, _lock: bool) -> Result<()> {
        Ok(())
    }

    /// Opens the back camera with a preview behind the web view, and locks exposure, white
    /// balance and focus as far as the camera allows. There is none on a computer.
    pub fn camera_open(&self) -> Result<NativeInfo> {
        Err(if is_polish_desktop() {
            "na komputerze nie ma natywnego aparatu"
        } else {
            "there is no native camera on a computer"
        }
        .to_owned())
    }

    /// The first picture whose frame was captured after this call.
    pub fn camera_take_picture(&self) -> Result<NativeShot> {
        Err(if is_polish_desktop() {
            "na komputerze nie ma natywnego aparatu"
        } else {
            "there is no native camera on a computer"
        }
        .to_owned())
    }

    pub fn camera_close(&self) -> Result<()> {
        Ok(())
    }
}
