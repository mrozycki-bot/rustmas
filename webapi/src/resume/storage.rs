use std::collections::HashMap;

use log::warn;
use sqlx::{Executor, Row};
use webapi_model::ParameterValue;

use crate::db::SharedDbConnection;

type Values = HashMap<String, ParameterValue>;

#[derive(Debug, Clone)]
pub struct Storage {
    conn: SharedDbConnection,
}

impl Storage {
    pub fn new(conn: SharedDbConnection) -> Self {
        Self { conn }
    }

    /// Stores the animation playing with its values, or that the lights are off.
    pub async fn save_playing(&self, playing: Option<(&str, &Values)>) -> anyhow::Result<()> {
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
        self.conn.lock().await.execute(query).await?;
        Ok(())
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
