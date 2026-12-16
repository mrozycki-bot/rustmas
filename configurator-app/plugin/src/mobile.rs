use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tauri::{
    AppHandle, Runtime,
    plugin::{PluginApi, PluginHandle},
};

use crate::Result;

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_rustmas_device);

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> Result<Device<R>> {
    #[cfg(target_os = "android")]
    let handle = api
        .register_android_plugin("io.rustmas.configurator.device", "DevicePlugin")
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "ios")]
    let handle = api
        .register_ios_plugin(init_plugin_rustmas_device)
        .map_err(|e| e.to_string())?;
    Ok(Device(handle))
}

pub struct Device<R: Runtime>(PluginHandle<R>);

#[derive(Serialize)]
struct OnOff {
    on: bool,
}

#[derive(Deserialize)]
struct Granted {
    granted: bool,
}

impl<R: Runtime> Device<R> {
    /// Asks for the permission to reach the local network, if the system wants one, and tells
    /// whether the app has it.
    pub fn request_local_network(&self) -> Result<bool> {
        let granted: Granted = self
            .0
            .run_mobile_plugin("requestLocalNetwork", ())
            .map_err(|e| e.to_string())?;
        Ok(granted.granted)
    }

    pub fn keep_screen_on(&self, on: bool) -> Result<()> {
        self.0
            .run_mobile_plugin("keepScreenOn", OnOff { on })
            .map_err(|e| e.to_string())
    }

    /// Locks the screen to the orientation it has now, or unlocks it.
    pub fn lock_orientation(&self, lock: bool) -> Result<()> {
        self.0
            .run_mobile_plugin("lockOrientation", OnOff { on: lock })
            .map_err(|e| e.to_string())
    }
}
