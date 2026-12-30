use sqlx::{Connection, Row, SqliteConnection};
use webapi_model::playlists::{Playlist, PlaylistEntry};

use super::logic::PlaylistError;
use crate::db::SharedDbConnection;

/// An entry to store. `id` is `None` for a new one.
pub struct StoredEntry {
    pub id: Option<u64>,
    pub animation_id: String,
    /// JSON
    pub values: String,
    pub duration_seconds: u32,
}

/// Every method makes its change completely or not at all. Whether the animations of the entries are
/// registered comes from the table of the animations.
#[derive(Debug, Clone)]
pub struct Storage {
    conn: SharedDbConnection,
}

const SELECT_PLAYLISTS: &str = "SELECT id, name, shuffle, revision FROM playlists";

const SELECT_ENTRIES: &str = "SELECT id, playlist, animation, parameters, duration_seconds, \
    EXISTS (SELECT 1 FROM animation_plugins WHERE animation_plugins.id = animation) AS available \
    FROM playlist_entries";

fn number(id: u64) -> Result<i64, PlaylistError> {
    // No row has such an ID.
    i64::try_from(id).map_err(|_| PlaylistError::NoSuchPlaylist)
}

fn read_playlist(row: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Playlist> {
    Ok(Playlist {
        id: row.try_get::<i64, _>("id")?.try_into()?,
        name: row.try_get("name")?,
        shuffle: row.try_get("shuffle")?,
        revision: row.try_get::<i64, _>("revision")?.try_into()?,
        entries: vec![],
    })
}

fn read_entry(row: &sqlx::sqlite::SqliteRow) -> anyhow::Result<PlaylistEntry> {
    Ok(PlaylistEntry {
        id: row.try_get::<i64, _>("id")?.try_into()?,
        animation_id: row.try_get("animation")?,
        values: serde_json::from_str(row.try_get("parameters")?)?,
        duration_seconds: row.try_get("duration_seconds")?,
        available: row.try_get("available")?,
    })
}

async fn fetch(conn: &mut SqliteConnection, id: u64) -> Result<Playlist, PlaylistError> {
    let id = number(id)?;
    let row = sqlx::query(&format!("{SELECT_PLAYLISTS} WHERE id = ?;"))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(PlaylistError::NoSuchPlaylist)?;
    let mut playlist = read_playlist(&row)?;
    let rows = sqlx::query(&format!(
        "{SELECT_ENTRIES} WHERE playlist = ? ORDER BY position;"
    ))
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    playlist.entries = rows.iter().map(read_entry).collect::<Result<_, _>>()?;
    Ok(playlist)
}

async fn insert_entry(
    conn: &mut SqliteConnection,
    playlist: i64,
    position: i64,
    entry: &StoredEntry,
) -> Result<(), PlaylistError> {
    sqlx::query(
        "INSERT INTO playlist_entries(id, playlist, position, animation, parameters, duration_seconds) \
         VALUES (?, ?, ?, ?, ?, ?);",
    )
    .bind(entry.id.map(number).transpose()?)
    .bind(playlist)
    .bind(position)
    .bind(&entry.animation_id)
    .bind(&entry.values)
    .bind(entry.duration_seconds)
    .execute(conn)
    .await?;
    Ok(())
}

async fn insert_entries(
    conn: &mut SqliteConnection,
    playlist: i64,
    entries: &[StoredEntry],
) -> Result<(), PlaylistError> {
    for (position, entry) in (0..).zip(entries) {
        insert_entry(conn, playlist, position, entry).await?;
    }
    Ok(())
}

async fn increase_revision(
    conn: &mut SqliteConnection,
    playlist: i64,
) -> Result<(), PlaylistError> {
    sqlx::query("UPDATE playlists SET revision = revision + 1 WHERE id = ?;")
        .bind(playlist)
        .execute(conn)
        .await?;
    Ok(())
}

impl Storage {
    pub fn new(conn: SharedDbConnection) -> Self {
        Self { conn }
    }

    /// In the order they were created in.
    pub async fn fetch_all(&self) -> Result<Vec<Playlist>, PlaylistError> {
        let mut conn = self.conn.lock().await;
        let ids: Vec<i64> = sqlx::query("SELECT id FROM playlists ORDER BY id;")
            .fetch_all(&mut *conn)
            .await?
            .iter()
            .map(|row| row.try_get("id"))
            .collect::<Result<_, _>>()?;
        let mut playlists = Vec::with_capacity(ids.len());
        for id in ids {
            playlists.push(fetch(&mut conn, id.unsigned_abs()).await?);
        }
        Ok(playlists)
    }

    pub async fn fetch(&self, id: u64) -> Result<Playlist, PlaylistError> {
        fetch(&mut *self.conn.lock().await, id).await
    }

    pub async fn create(
        &self,
        name: &str,
        shuffle: bool,
        entries: &[StoredEntry],
    ) -> Result<Playlist, PlaylistError> {
        let mut conn = self.conn.lock().await;
        let mut transaction = conn.begin().await?;
        let id = sqlx::query("INSERT INTO playlists(name, shuffle, revision) VALUES (?, ?, 1);")
            .bind(name)
            .bind(shuffle)
            .execute(&mut *transaction)
            .await?
            .last_insert_rowid();
        insert_entries(&mut transaction, id, entries).await?;
        let playlist = fetch(&mut transaction, id.unsigned_abs()).await?;
        transaction.commit().await?;
        Ok(playlist)
    }

    /// `entries` makes the new entries from the playlist as it is now. Fails if it doesn't have the
    /// revision expected.
    pub async fn replace(
        &self,
        id: u64,
        expected_revision: u64,
        name: &str,
        shuffle: bool,
        entries: impl FnOnce(&Playlist) -> Result<Vec<StoredEntry>, PlaylistError>,
    ) -> Result<Playlist, PlaylistError> {
        let mut conn = self.conn.lock().await;
        let mut transaction = conn.begin().await?;
        let current = fetch(&mut transaction, id).await?;
        if current.revision != expected_revision {
            return Err(PlaylistError::Stale);
        }
        let entries = entries(&current)?;
        let row = number(id)?;
        sqlx::query("UPDATE playlists SET name = ?, shuffle = ? WHERE id = ?;")
            .bind(name)
            .bind(shuffle)
            .bind(row)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM playlist_entries WHERE playlist = ?;")
            .bind(row)
            .execute(&mut *transaction)
            .await?;
        insert_entries(&mut transaction, row, &entries).await?;
        increase_revision(&mut transaction, row).await?;
        let playlist = fetch(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(playlist)
    }

    pub async fn append(&self, id: u64, entry: &StoredEntry) -> Result<Playlist, PlaylistError> {
        let mut conn = self.conn.lock().await;
        let mut transaction = conn.begin().await?;
        let count = fetch(&mut transaction, id).await?.entries.len();
        if count >= super::logic::MAX_ENTRIES {
            return Err(PlaylistError::TooManyEntries);
        }
        let row = number(id)?;
        insert_entry(
            &mut transaction,
            row,
            i64::try_from(count).unwrap_or(i64::MAX),
            entry,
        )
        .await?;
        increase_revision(&mut transaction, row).await?;
        let playlist = fetch(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(playlist)
    }

    /// `values` is JSON.
    pub async fn set_values(
        &self,
        id: u64,
        entry: u64,
        values: &str,
    ) -> Result<Playlist, PlaylistError> {
        let mut conn = self.conn.lock().await;
        let mut transaction = conn.begin().await?;
        fetch(&mut transaction, id).await?;
        let row = number(id)?;
        let changed = sqlx::query(
            "UPDATE playlist_entries SET parameters = ? WHERE playlist = ? AND id = ?;",
        )
        .bind(values)
        .bind(row)
        .bind(number(entry)?)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed == 0 {
            return Err(PlaylistError::NoSuchEntry);
        }
        increase_revision(&mut transaction, row).await?;
        let playlist = fetch(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(playlist)
    }

    /// Deletes the playlist with its entries.
    pub async fn delete(&self, id: u64) -> Result<(), PlaylistError> {
        let deleted = sqlx::query("DELETE FROM playlists WHERE id = ?;")
            .bind(number(id)?)
            .execute(&mut *self.conn.lock().await)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(PlaylistError::NoSuchPlaylist);
        }
        Ok(())
    }
}
