//! Device functions which the web view cannot do, for the configurator app:
//!
//! * asking for the local network permission (Android 17 and later; iOS asks by itself),
//! * keeping the screen on while a view is being captured,
//! * locking the screen orientation, so that all pictures of a view have the same size.
//!
//! On a computer they do nothing.

use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

#[cfg(desktop)]
mod desktop;
#[cfg(mobile)]
mod mobile;

#[cfg(desktop)]
use desktop::Device;
#[cfg(mobile)]
use mobile::Device;

pub type Result<T> = std::result::Result<T, String>;

/// Extension of [`tauri::App`], [`tauri::AppHandle`] and others to reach the device functions.
pub trait DeviceExt<R: Runtime> {
    fn device(&self) -> &Device<R>;
}

impl<R: Runtime, T: Manager<R>> DeviceExt<R> for T {
    fn device(&self) -> &Device<R> {
        self.state::<Device<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("rustmas-device")
        .setup(|app, api| {
            #[cfg(mobile)]
            let device = mobile::init(app, api)?;
            #[cfg(desktop)]
            let device = desktop::init(app, api)?;
            app.manage(device);
            Ok(())
        })
        .build()
}
