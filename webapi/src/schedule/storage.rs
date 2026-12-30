use sqlx::{Connection, Row};
use webapi_model::schedule::Rule;

use super::logic::ScheduleError;
use crate::db::SharedDbConnection;

pub struct Stored {
    pub followed: bool,
    pub revision: u64,
    pub seed: u64,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone)]
pub struct Storage {
    conn: SharedDbConnection,
}

impl Storage {
    pub fn new(conn: SharedDbConnection) -> Self {
        Self { conn }
    }

    pub async fn fetch(&self) -> anyhow::Result<Stored> {
        let mut conn = self.conn.lock().await;
        let row = sqlx::query("SELECT followed, revision, seed FROM schedule;")
            .fetch_one(&mut *conn)
            .await?;
        let rules = sqlx::query("SELECT rule FROM schedule_rules ORDER BY position;")
            .fetch_all(&mut *conn)
            .await?
            .iter()
            .map(|row| Ok(serde_json::from_str(row.try_get("rule")?)?))
            .collect::<anyhow::Result<_>>()?;
        Ok(Stored {
            followed: row.try_get("followed")?,
            revision: row.try_get::<i64, _>("revision")?.try_into()?,
            // Any 64 bits.
            seed: row.try_get::<i64, _>("seed")?.cast_unsigned(),
            rules,
        })
    }

    /// Fails if the schedule doesn't have the revision expected. Returns the new one.
    pub async fn replace(
        &self,
        expected_revision: u64,
        rules: &[Rule],
    ) -> Result<u64, ScheduleError> {
        let mut conn = self.conn.lock().await;
        let mut transaction = conn.begin().await?;
        // No schedule has a revision which doesn't fit.
        let expected = i64::try_from(expected_revision).map_err(|_| ScheduleError::Stale)?;
        let changed =
            sqlx::query("UPDATE schedule SET revision = revision + 1 WHERE revision = ?;")
                .bind(expected)
                .execute(&mut *transaction)
                .await?
                .rows_affected();
        if changed == 0 {
            return Err(ScheduleError::Stale);
        }
        sqlx::query("DELETE FROM schedule_rules;")
            .execute(&mut *transaction)
            .await?;
        for (position, rule) in (0i64..).zip(rules) {
            let rule = serde_json::to_string(rule).map_err(anyhow::Error::from)?;
            sqlx::query("INSERT INTO schedule_rules(position, rule) VALUES (?, ?);")
                .bind(position)
                .bind(rule)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(expected_revision + 1)
    }

    pub async fn set_followed(&self, followed: bool) -> Result<(), ScheduleError> {
        sqlx::query("UPDATE schedule SET followed = ?;")
            .bind(followed)
            .execute(&mut *self.conn.lock().await)
            .await?;
        Ok(())
    }
}
