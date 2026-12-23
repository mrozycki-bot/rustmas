//! The screens of the configurator app, which run in the web view. The code which touches the
//! browser is only built for WebAssembly, so that the rest is tested on the host.

pub mod capture;
pub mod geometry;
pub mod words;

#[cfg(target_arch = "wasm32")]
mod app;
#[cfg(target_arch = "wasm32")]
mod camera;
#[cfg(target_arch = "wasm32")]
mod canvas;
#[cfg(target_arch = "wasm32")]
mod lights;
#[cfg(target_arch = "wasm32")]
mod review;
#[cfg(target_arch = "wasm32")]
mod sessions;
#[cfg(target_arch = "wasm32")]
mod tauri;
#[cfg(target_arch = "wasm32")]
mod trunk;

/// Starts the app in the page.
#[cfg(target_arch = "wasm32")]
pub fn start() {
    yew::Renderer::<app::App>::new().render();
}

#[cfg(not(target_arch = "wasm32"))]
pub fn start() {
    eprintln!("The UI runs in the web view of the app: build it with trunk.");
}
