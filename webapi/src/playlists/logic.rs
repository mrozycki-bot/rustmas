use std::collections::{HashMap, HashSet};

use webapi_model::{
    ParameterValue,
    playlists::{
        AppendEntryRequest, CreatePlaylistRequest, MAX_DURATION_SECONDS, MIN_DURATION_SECONDS,
        Playlist, PlaylistEntryRequest, ReplacePlaylistRequest,
    },
};

use super::storage::{Storage, StoredEntry};
use crate::{animations, db::SharedDbConnection, parameters};

/// Far more than anyone needs, so that a playlist can't slow down every client.
pub const MAX_ENTRIES: usize = 500;

const MAX_NAME_LENGTH: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum PlaylistError {
    #[error("no such playlist")]
    NoSuchPlaylist,

    #[error("the playlist has no such entry")]
    NoSuchEntry,

    #[error("the playlist has been changed by someone else")]
    Stale,

    #[error("the playlist is used in the schedule")]
    Scheduled,

    #[error("a playlist can't have more than {MAX_ENTRIES} entries")]
    TooManyEntries,

    #[error("{0}")]
    Invalid(String),

    #[error(transparent)]
    Animation(#[from] animations::LogicError),

    #[error("{0}")]
    Internal(String),
}

impl From<sqlx::Error> for PlaylistError {
    fn from(error: sqlx::Error) -> Self {
        PlaylistError::Internal(error.to_string())
    }
}

impl From<anyhow::Error> for PlaylistError {
    fn from(error: anyhow::Error) -> Self {
        PlaylistError::Internal(format!("{error:#}"))
    }
}

type Values = HashMap<String, ParameterValue>;

fn to_json(values: &Values) -> Result<String, PlaylistError> {
    serde_json::to_string(values).map_err(|e| PlaylistError::Invalid(e.to_string()))
}

/// The name without spaces around it.
fn checked_name(name: &str) -> Result<&str, PlaylistError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(PlaylistError::Invalid("a playlist needs a name".into()));
    }
    if name.chars().count() > MAX_NAME_LENGTH {
        return Err(PlaylistError::Invalid(format!(
            "the name is longer than {MAX_NAME_LENGTH} characters"
        )));
    }
    Ok(name)
}

fn check_duration(seconds: u32) -> Result<(), PlaylistError> {
    if (MIN_DURATION_SECONDS..=MAX_DURATION_SECONDS).contains(&seconds) {
        return Ok(());
    }
    Err(PlaylistError::Invalid(format!(
        "an entry has to play for {MIN_DURATION_SECONDS} to {MAX_DURATION_SECONDS} seconds, \
         not {seconds}"
    )))
}

fn check_entries(entries: &[PlaylistEntryRequest]) -> Result<(), PlaylistError> {
    if entries.len() > MAX_ENTRIES {
        return Err(PlaylistError::TooManyEntries);
    }
    for entry in entries {
        check_duration(entry.duration_seconds)?;
    }
    let ids: Vec<_> = entries.iter().filter_map(|entry| entry.id).collect();
    if ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err(PlaylistError::Invalid("an entry is there twice".into()));
    }
    Ok(())
}

pub struct Logic {
    storage: Storage,
}

impl Logic {
    pub fn new(conn: SharedDbConnection) -> Self {
        Self {
            storage: Storage::new(conn),
        }
    }

    pub async fn list(&self) -> Result<Vec<Playlist>, PlaylistError> {
        self.storage.fetch_all().await
    }

    pub async fn get(&self, id: u64) -> Result<Playlist, PlaylistError> {
        self.storage.fetch(id).await
    }

    /// The values for new entries, by their place in `entries`; none for the others. May have to
    /// load animations.
    async fn new_values(
        &self,
        entries: &[PlaylistEntryRequest],
        animations: &animations::Logic,
        parameters: &parameters::Logic,
    ) -> Result<Vec<Option<Values>>, PlaylistError> {
        let mut all = Vec::with_capacity(entries.len());
        for entry in entries {
            all.push(match entry.id {
                Some(_) => None,
                None => Some(
                    animations
                        .values_for_entry(&entry.animation_id, entry.values.clone(), parameters)
                        .await?,
                ),
            });
        }
        Ok(all)
    }

    pub async fn create(
        &self,
        request: CreatePlaylistRequest,
        animations: &animations::Logic,
        parameters: &parameters::Logic,
    ) -> Result<Playlist, PlaylistError> {
        let name = checked_name(&request.name)?;
        check_entries(&request.entries)?;
        if request.entries.iter().any(|entry| entry.id.is_some()) {
            return Err(PlaylistError::Invalid(
                "the entries of a new playlist can't have IDs".into(),
            ));
        }
        let values = self
            .new_values(&request.entries, animations, parameters)
            .await?;
        let entries = request
            .entries
            .iter()
            .zip(values)
            .map(|(entry, values)| {
                Ok(StoredEntry {
                    id: None,
                    animation_id: entry.animation_id.clone(),
                    values: to_json(&values.unwrap_or_default())?,
                    duration_seconds: entry.duration_seconds,
                })
            })
            .collect::<Result<Vec<_>, PlaylistError>>()?;
        self.storage.create(name, request.shuffle, &entries).await
    }

    /// Loads the animations of new entries whose values aren't given, which may take a while.
    /// [`Self::replace`] then makes the change.
    pub async fn prepare_replacing(
        &self,
        request: ReplacePlaylistRequest,
        animations: &animations::Logic,
        parameters: &parameters::Logic,
    ) -> Result<PreparedReplacement, PlaylistError> {
        checked_name(&request.name)?;
        check_entries(&request.entries)?;
        let new_values = self
            .new_values(&request.entries, animations, parameters)
            .await?;
        Ok(PreparedReplacement {
            request,
            new_values,
        })
    }

    pub async fn replace(
        &self,
        id: u64,
        replacement: PreparedReplacement,
    ) -> Result<Playlist, PlaylistError> {
        let PreparedReplacement {
            request,
            new_values,
        } = replacement;
        let name = checked_name(&request.name)?;
        let entries = |current: &Playlist| {
            let existing: HashMap<u64, _> = current.entries.iter().map(|e| (e.id, e)).collect();
            request
                .entries
                .iter()
                .zip(new_values)
                .map(|(entry, new_values)| {
                    let values = match entry.id {
                        None => to_json(&new_values.unwrap_or_default())?,
                        Some(id) => {
                            let existing = existing.get(&id).ok_or(PlaylistError::NoSuchEntry)?;
                            if existing.animation_id != entry.animation_id {
                                return Err(PlaylistError::Invalid(
                                    "the animation of an entry can't be changed".into(),
                                ));
                            }
                            to_json(entry.values.as_ref().unwrap_or(&existing.values))?
                        }
                    };
                    Ok(StoredEntry {
                        id: entry.id,
                        animation_id: entry.animation_id.clone(),
                        values,
                        duration_seconds: entry.duration_seconds,
                    })
                })
                .collect()
        };
        self.storage
            .replace(id, request.revision, name, request.shuffle, entries)
            .await
    }

    /// Fills in the values of an entry to append, which may take a while. [`Self::append`] then
    /// makes the change.
    pub async fn prepare_entry(
        &self,
        request: AppendEntryRequest,
        animations: &animations::Logic,
        parameters: &parameters::Logic,
    ) -> Result<StoredEntry, PlaylistError> {
        check_duration(request.duration_seconds)?;
        let values = animations
            .values_for_entry(&request.animation_id, request.values, parameters)
            .await?;
        Ok(StoredEntry {
            id: None,
            animation_id: request.animation_id,
            values: to_json(&values)?,
            duration_seconds: request.duration_seconds,
        })
    }

    pub async fn append(&self, id: u64, entry: &StoredEntry) -> Result<Playlist, PlaylistError> {
        self.storage.append(id, entry).await
    }

    pub async fn set_values(
        &self,
        id: u64,
        entry: u64,
        values: &Values,
    ) -> Result<Playlist, PlaylistError> {
        self.storage.set_values(id, entry, &to_json(values)?).await
    }

    pub async fn delete(&self, id: u64) -> Result<(), PlaylistError> {
        self.storage.delete(id).await
    }
}

/// A request to replace a playlist, with the values of its new entries.
pub struct PreparedReplacement {
    request: ReplacePlaylistRequest,
    new_values: Vec<Option<Values>>,
}
