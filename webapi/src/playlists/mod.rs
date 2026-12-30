//! Playlists as data: stored in the database and served at `/playlists/`.

mod logic;
mod service;
mod storage;
#[cfg(test)]
mod tests;

pub use logic::{Logic, PlaylistError};
pub use service::{service, status};
