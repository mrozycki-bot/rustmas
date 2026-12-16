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

    /// Opens the back camera with a preview behind the web view, and locks exposure, white
    /// balance and focus as far as the camera allows. There is none on a computer.
    pub fn camera_open(&self) -> Result<NativeInfo> {
        Err("there is no native camera on a computer".to_owned())
    }

    /// The first picture whose frame was captured after this call.
    pub fn camera_take_picture(&self) -> Result<NativeShot> {
        Err("there is no native camera on a computer".to_owned())
    }

    pub fn camera_close(&self) -> Result<()> {
        Ok(())
    }
}
