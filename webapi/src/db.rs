use std::{str::FromStr, sync::Arc};

use sqlx::{
    ConnectOptions, SqliteConnection,
    sqlite::{SqliteConnectOptions, SqliteJournalMode},
};
use tokio::sync::{Mutex, MutexGuard};

use crate::config::RustmasConfig;

#[derive(Debug, Clone)]
pub struct SharedDbConnection {
    inner: Arc<Mutex<SqliteConnection>>,
}

impl SharedDbConnection {
    pub async fn from_config(config: &RustmasConfig) -> anyhow::Result<Self> {
        Self::open(&config.database_path.to_string_lossy()).await
    }

    async fn open(path: &str) -> anyhow::Result<Self> {
        let mut conn = SqliteConnectOptions::from_str(path)?
            // With a write-ahead log, changes stay in a file next to the database, for long. Docker
            // mounts only the database, so they would be lost with the container.
            .journal_mode(SqliteJournalMode::Delete)
            .disable_statement_logging()
            .connect()
            .await?;

        sqlx::migrate!("../migrations").run(&mut conn).await?;

        Ok(Self {
            inner: Arc::new(Mutex::new(conn)),
        })
    }

    /// An empty database which goes away with the connection.
    #[cfg(test)]
    pub async fn in_memory() -> Self {
        let mut conn = SqliteConnectOptions::new()
            .in_memory(true)
            .connect()
            .await
            .unwrap();
        sqlx::migrate!("../migrations")
            .run(&mut conn)
            .await
            .unwrap();
        Self {
            inner: Arc::new(Mutex::new(conn)),
        }
    }

    pub async fn lock(&self) -> MutexGuard<'_, SqliteConnection> {
        self.inner.lock().await
    }
}

#[cfg(test)]
mod tests {
    use sqlx::{Executor, Row};

    use super::*;

    /// Docker mounts the database file only.
    #[actix_web::test]
    async fn changes_are_in_the_database_file_at_once() {
        let dir = crate::capture::tests::harness::TestDir::new();
        let path = dir.0.join("db.sqlite");
        // It has a write-ahead log, like databases of earlier versions.
        std::fs::write(&path, include_bytes!("../../db.sqlite.example")).unwrap();
        let db = SharedDbConnection::open(path.to_str().unwrap())
            .await
            .unwrap();
        let query = "INSERT INTO applied_points VALUES (7, '', 'a', 0, 1, '[0,0,0]', '[]');";
        db.lock().await.execute(query).await.unwrap();

        // While the database is still open, as after a crash.
        let copy = dir.0.join("copy.sqlite");
        std::fs::copy(&path, &copy).unwrap();
        let copy = SharedDbConnection::open(copy.to_str().unwrap())
            .await
            .unwrap();
        let query = "SELECT session FROM applied_points WHERE id = 7;";
        let row = copy.lock().await.fetch_one(query).await.unwrap();
        assert_eq!(row.get::<String, _>("session"), "a");
    }
}
