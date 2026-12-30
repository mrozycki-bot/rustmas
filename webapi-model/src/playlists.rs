//! Playlists: several animations played in turn, each with its own values and length.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::ParameterValue;

/// The shortest time an entry can play for.
pub const MIN_DURATION_SECONDS: u32 = 10;

/// The longest time an entry can play for: a day.
pub const MAX_DURATION_SECONDS: u32 = 24 * 60 * 60;

/// How long an appended entry plays unless the request says otherwise.
pub const DEFAULT_DURATION_SECONDS: u32 = 10 * 60;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Playlist {
    /// Never used again for another playlist.
    pub id: u64,
    pub name: String,
    /// Plays in a random order, another one every round.
    pub shuffle: bool,
    /// Grows with every change of the playlist or its entries.
    pub revision: u64,
    pub entries: Vec<PlaylistEntry>,
}

impl Playlist {
    /// The request which leaves the playlist as it is, to be changed and sent.
    pub fn to_request(&self) -> ReplacePlaylistRequest {
        ReplacePlaylistRequest {
            revision: self.revision,
            name: self.name.clone(),
            shuffle: self.shuffle,
            entries: self
                .entries
                .iter()
                .map(|entry| PlaylistEntryRequest {
                    id: Some(entry.id),
                    animation_id: entry.animation_id.clone(),
                    values: None,
                    duration_seconds: entry.duration_seconds,
                })
                .collect(),
        }
    }
}

/// The same animation may be in a playlist several times.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlaylistEntry {
    /// Stays the same when the playlist changes. Never used again for another entry.
    pub id: u64,
    pub animation_id: String,
    pub values: HashMap<String, ParameterValue>,
    pub duration_seconds: u32,
    /// The animation is registered. Otherwise the entry is skipped.
    pub available: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ListPlaylistsResponse {
    pub playlists: Vec<Playlist>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CreatePlaylistRequest {
    pub name: String,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub entries: Vec<PlaylistEntryRequest>,
}

/// Replaces the whole playlist.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ReplacePlaylistRequest {
    /// The revision which the client has changed. If there is a newer one, the request is refused
    /// with 412.
    pub revision: u64,
    pub name: String,
    pub shuffle: bool,
    pub entries: Vec<PlaylistEntryRequest>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlaylistEntryRequest {
    /// The entry of the playlist this is, `None` for a new one.
    #[serde(default)]
    pub id: Option<u64>,
    /// Can't be changed for an entry which exists.
    pub animation_id: String,
    /// All values of the animation. Without them, an entry keeps the ones it has, and a new one gets
    /// the saved values of the animation, or its defaults.
    #[serde(default)]
    pub values: Option<HashMap<String, ParameterValue>>,
    pub duration_seconds: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AppendEntryRequest {
    pub animation_id: String,
    /// As in [`PlaylistEntryRequest`].
    #[serde(default)]
    pub values: Option<HashMap<String, ParameterValue>>,
    #[serde(default = "default_duration")]
    pub duration_seconds: u32,
}

fn default_duration() -> u32 {
    DEFAULT_DURATION_SECONDS
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EntryValuesRequest {
    /// All values of the animation.
    pub values: HashMap<String, ParameterValue>,
}

/// Plays a playlist.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayRequest {
    pub playlist_id: u64,
    /// The entry to begin with; the first one if there is none.
    #[serde(default)]
    pub entry_id: Option<u64>,
}
