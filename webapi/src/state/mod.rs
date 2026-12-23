//! The state which all clients see: what plays with which values, the registered animations and
//! the event generators. Changes are published here and sent to every websocket at `/state/`.

mod service;
mod shared;
#[cfg(test)]
mod tests;

pub use service::service;
pub use shared::{SharedState, State};
