use serde::de::DeserializeOwned;
use tauri::{AppHandle, Runtime, plugin::PluginApi};

use crate::Result;

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Result<Device<R>> {
    Ok(Device(app.clone()))
}

pub struct Device<R: Runtime>(#[allow(dead_code)] AppHandle<R>);

impl<R: Runtime> Device<R> {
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
}
