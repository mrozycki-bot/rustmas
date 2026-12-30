use std::collections::HashMap;

use chrono::DateTime;
use log::warn;
use sqlx::{Connection, Executor, Row};
use webapi_model::ParameterValue;

use crate::{
    db::SharedDbConnection,
    program::{Hold, StoredPlaylist},
};

type Values = HashMap<String, ParameterValue>;

#[derive(Debug, Clone)]
pub struct Storage {
    conn: SharedDbConnection,
}

impl Storage {
    pub fn new(conn: SharedDbConnection) -> Self {
        Self { conn }
    }

    /// Stores the animation playing with its values, or that the lights are off, the playlist it
    /// belongs to, and whether it goes on instead of the schedule.
    pub async fn save_playing(
        &self,
        playing: Option<(&str, &Values)>,
        playlist: Option<&StoredPlaylist>,
        hold: Option<Hold>,
    ) -> anyhow::Result<()> {
        let query = match playing {
            Some((animation_id, values)) => sqlx::query(
                "INSERT INTO playing_animation(id, animation, parameters) VALUES (0, ?, ?) \
                 ON CONFLICT(id) DO UPDATE SET \
                 animation = excluded.animation, parameters = excluded.parameters;",
            )
            .bind(animation_id.to_owned())
            .bind(serde_json::to_string(values)?),
            None => sqlx::query("DELETE FROM playing_animation;"),
        };
        let playlist_query = match playlist {
            Some(playlist) => sqlx::query(
                "INSERT INTO playing_playlist\
                 (id, playlist, entry, seconds_left, paused, entry_order, failed) \
                 VALUES (0, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(id) DO UPDATE SET \
                 playlist = excluded.playlist, entry = excluded.entry, \
                 seconds_left = excluded.seconds_left, paused = excluded.paused, \
                 entry_order = excluded.entry_order, failed = excluded.failed;",
            )
            .bind(playlist.playlist_id as i64)
            .bind(playlist.entry_id as i64)
            .bind(playlist.seconds_left)
            .bind(playlist.paused)
            .bind(serde_json::to_string(&playlist.order)?)
            .bind(serde_json::to_string(&playlist.failed)?),
            None => sqlx::query("DELETE FROM playing_playlist;"),
        };
        let hold_query = match hold {
            Some(Hold { until }) => sqlx::query(
                "INSERT INTO schedule_hold(id, until) VALUES (0, ?) \
                 ON CONFLICT(id) DO UPDATE SET until = excluded.until;",
            )
            .bind(until.map(|until| until.timestamp())),
            None => sqlx::query("DELETE FROM schedule_hold;"),
        };
        let mut conn = self.conn.lock().await;
        let mut transaction = conn.begin().await?;
        transaction.execute(query).await?;
        transaction.execute(playlist_query).await?;
        transaction.execute(hold_query).await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Whether something changed by hand went on instead of the schedule.
    pub async fn fetch_hold(&self) -> anyhow::Result<Option<Hold>> {
        let query = sqlx::query("SELECT until FROM schedule_hold;");
        let Some(row) = self.conn.lock().await.fetch_optional(query).await? else {
            return Ok(None);
        };
        let until: Option<i64> = row.try_get("until")?;
        Ok(Some(Hold {
            until: until.and_then(|until| DateTime::from_timestamp(until, 0)),
        }))
    }

    /// The playlist which played last. It counts only together with the animation: removing that
    /// is the way out of one which hangs the backend.
    pub async fn fetch_playlist(&self) -> anyhow::Result<Option<StoredPlaylist>> {
        let query = sqlx::query(
            "SELECT playlist, entry, seconds_left, paused, entry_order, failed \
             FROM playing_playlist;",
        );
        let Some(row) = self.conn.lock().await.fetch_optional(query).await? else {
            return Ok(None);
        };
        Ok(Some(StoredPlaylist {
            playlist_id: row.try_get::<i64, _>("playlist")? as u64,
            entry_id: row.try_get::<i64, _>("entry")? as u64,
            seconds_left: row.try_get("seconds_left")?,
            paused: row.try_get("paused")?,
            order: serde_json::from_str(row.try_get("entry_order")?)?,
            failed: serde_json::from_str(row.try_get("failed")?)?,
        }))
    }

    /// The animation which played last and its values, unless the lights were turned off.
    pub async fn fetch_playing(&self) -> anyhow::Result<Option<(String, Values)>> {
        let query = sqlx::query("SELECT animation, parameters FROM playing_animation;");
        let Some(row) = self.conn.lock().await.fetch_optional(query).await? else {
            return Ok(None);
        };
        let values = serde_json::from_str(row.try_get("parameters")?)?;
        Ok(Some((row.try_get("animation")?, values)))
    }

    pub async fn save_generator(&self, id: &str, values: &Values) -> anyhow::Result<()> {
        let query = sqlx::query(
            "INSERT INTO event_generator_parameters(generator, parameters) VALUES (?, ?) \
             ON CONFLICT(generator) DO UPDATE SET parameters = excluded.parameters;",
        )
        .bind(id)
        .bind(serde_json::to_string(values)?);
        self.conn.lock().await.execute(query).await?;
        Ok(())
    }

    /// The stored values of the event generators; ones that cannot be read are left out.
    pub async fn fetch_generators(&self) -> anyhow::Result<HashMap<String, Values>> {
        let query = sqlx::query("SELECT generator, parameters FROM event_generator_parameters;");
        let rows = self.conn.lock().await.fetch_all(query).await?;
        let mut generators = HashMap::new();
        for row in rows {
            let id: String = row.try_get("generator")?;
            match serde_json::from_str(row.try_get("parameters")?) {
                Ok(values) => {
                    generators.insert(id, values);
                }
                Err(e) => warn!("Cannot read the stored parameters of {id} events: {e}"),
            }
        }
        Ok(generators)
    }
}
