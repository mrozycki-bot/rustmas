//! The one place which decides what plays by itself: it goes through the entries of a playlist, with
//! no browser open.
//!
//! What plays only changes while the controller is locked, and is published before it is unlocked.
//! Animations of entries are loaded without that lock, as this can take a while, and started only if
//! nothing has changed meanwhile.

mod cursor;
mod logic;
mod service;
#[cfg(test)]
pub mod tests;

pub use logic::{PlaylistState, Program, ProgramError, StoredPlaylist, TICK};
pub use service::service;
