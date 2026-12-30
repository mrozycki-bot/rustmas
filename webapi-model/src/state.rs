//! The state every client of the web API shares, as the websocket at `/state/` sends it.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{Animation, Configuration, ParameterValue, schedule::NextChange};

/// How often `/state/` sends a message at least: an empty update if nothing changes. A client
/// which hears nothing for much longer has lost its connection.
pub const HEARTBEAT_SECONDS: u32 = 30;

/// The parts of the state which changed since the previous message; what is `None` did not.
/// The first message of a connection has all parts, except that `values` never comes together
/// with `playing`, which contains the values.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct StateUpdate {
    /// Grows with every change, and starts again with the backend.
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing: Option<Playing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<PlayingValues>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animations: Option<Vec<Animation>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_generators: Option<Vec<Configuration>>,
    /// Other points are in use now: `/visualizer/points/` has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<PointsInUse>,
    /// The revision in which the list of captures, or what it says about one, last changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captures: Option<u64>,
    /// What the backend plays by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Program>,
    /// The revision in which a playlist, or whether its animations are registered, last changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlists: Option<u64>,
    /// The revision in which the rules of the schedule, or whether it is followed, last changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<u64>,
}

/// What the backend plays by itself.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Program {
    /// `None` when no playlist plays.
    pub playlist: Option<PlayingPlaylist>,
    /// The schedule decides what plays: it is followed, and at least one of its rules is enabled.
    #[serde(default)]
    pub scheduled: bool,
    /// Something was changed by hand, which goes on until the next change of the schedule.
    #[serde(default)]
    pub held: bool,
    /// When the schedule starts something else. `None` if it doesn't decide what plays, or if nothing
    /// changes within a year.
    #[serde(default)]
    pub next_change: Option<NextChange>,
}

/// The playlist which plays, and its entry. The animation of the entry is in [`Playing`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayingPlaylist {
    pub playlist_id: u64,
    pub name: String,
    pub entry_id: u64,
    /// The place of the entry in the playlist, from 1. 0 if it was just removed from it.
    pub position: usize,
    pub entry_count: usize,
    /// Until the next entry, at the time of this message. Clients count down themselves, unless it is
    /// `paused` or `waiting`.
    pub seconds_left: u32,
    /// Stays on this entry until told to continue.
    pub paused: bool,
    /// Goes on once a capture session gives the lights back.
    pub waiting: bool,
}

/// Which positions of the lights are in use.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PointsInUse {
    /// Another one whenever points are applied. Unlike the revision of the state, it stays the same
    /// when the backend restarts. 0 if the points aren't stored, as for the example layout.
    pub revision: u64,
    /// The capture session they were copied from, which may be gone. `None` for the example layout.
    pub session: Option<String>,
}

/// What the lights show.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Playing {
    /// The animation with its current values; `None` with the lights off.
    pub animation: Option<Configuration>,
    /// The values differ from the saved ones.
    pub unsaved: bool,
    /// The lights are off because this animation did something wrong. `None` again once another one
    /// is started or the lights are turned off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<StoppedAnimation>,
}

/// An animation which the backend has stopped by itself. It can be started again.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct StoppedAnimation {
    pub animation_id: String,
    pub reason: StopReason,
}

/// What an animation did wrong.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// It took too long, such as in an endless loop.
    TimedOut,
    /// It wanted more memory than it can get.
    OutOfMemory,
    /// It returned something which makes no sense or is far too large.
    InvalidData,
    /// It panicked, exited or isn't a working plugin. Also stands for reasons of later versions.
    #[serde(other)]
    Crashed,
}

/// New values of the parameters of the animation playing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayingValues {
    pub animation_id: String,
    pub values: HashMap<String, ParameterValue>,
    /// The values differ from the saved ones.
    pub unsaved: bool,
}

/// The answer to a change of parameters: the revision of the state which contains it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeResponse {
    pub revision: u64,
}
