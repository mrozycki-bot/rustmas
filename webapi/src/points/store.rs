//! The points in use, and the database table which keeps them.

use std::sync::{Arc, RwLock};

use anyhow::Context;
use log::info;
use rustmas_light_detection::read_coordinates;
use sqlx::{Executor, Row};
use webapi_model::state::PointsInUse;

use crate::db::SharedDbConnection;

type Point = (f64, f64, f64);

/// Used until a capture is applied.
const EXAMPLE_LAYOUT: &[u8] = include_bytes!("../../../lights.csv.example");

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("invalid points: {0}")]
    Invalid(String),

    #[error("cannot store the points, so they have not been changed: {0}")]
    Database(String),
}

/// Which state of which capture session the points in use are a copy of.
#[derive(Debug, Clone, PartialEq)]
pub struct PointsSource {
    pub session: String,
    pub inputs_revision: u64,
    /// `None` for imported points.
    pub positions_version: Option<u32>,
    /// What has been subtracted from the positions of the session.
    pub offset: [f64; 3],
}

struct InUse {
    /// The row in the database, 0 if there is none.
    id: i64,
    /// `None` for the example layout.
    source: Option<PointsSource>,
    points: Arc<[Point]>,
}

/// The positions of the lights in use. Nothing else writes them.
///
/// They are in the database and not with the captures, so that the lights work without those, which
/// may be on another drive.
pub struct PointsStore {
    conn: SharedDbConnection,
    in_use: RwLock<InUse>,
    /// Held while replacing the points.
    replacing: tokio::sync::Mutex<()>,
}

impl PointsStore {
    /// Reads the points applied last. Without any, the example layout is used.
    pub async fn load(conn: SharedDbConnection) -> anyhow::Result<Self> {
        let query = sqlx::query(
            "SELECT id, session, inputs_revision, positions_version, offset, points \
             FROM applied_points ORDER BY id DESC LIMIT 1;",
        );
        let row = conn.lock().await.fetch_optional(query).await?;
        let in_use = match row {
            Some(row) => {
                let id: i64 = row.try_get("id")?;
                read_row(id, &row).with_context(|| {
                    format!(
                        "the points in use, row {id} of the table applied_points, are damaged; \
                         delete the row to go back to the previous ones"
                    )
                })?
            }
            None => InUse {
                id: 0,
                source: None,
                points: example_layout()?.into(),
            },
        };
        Ok(Self {
            conn,
            in_use: RwLock::new(in_use),
            replacing: tokio::sync::Mutex::new(()),
        })
    }

    /// The points in use.
    pub fn current(&self) -> Arc<[Point]> {
        self.read(|in_use| in_use.points.clone())
    }

    /// Where the points in use come from. `None` for the example layout.
    pub fn source(&self) -> Option<PointsSource> {
        self.read(|in_use| in_use.source.clone())
    }

    /// What clients are told about the points in use.
    pub fn in_use(&self) -> PointsInUse {
        self.read(|in_use| PointsInUse {
            revision: in_use.id.unsigned_abs(),
            session: in_use.source.as_ref().map(|source| source.session.clone()),
        })
    }

    fn read<T>(&self, read: impl FnOnce(&InUse) -> T) -> T {
        // The lock only guards replacing the content, so it can't be left inconsistent.
        read(
            &self
                .in_use
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    /// Stores new points and makes them the ones in use. If this fails, those stay as they are.
    pub async fn replace(
        &self,
        source: PointsSource,
        points: Vec<Point>,
    ) -> Result<(), StoreError> {
        check(&points).map_err(StoreError::Invalid)?;
        let _replacing = self.replacing.lock().await;
        let id = self
            .insert(&source, &points)
            .await
            .map_err(|e| StoreError::Database(format!("{e:#}")))?;
        info!(
            "Now using the {} points of capture session {}",
            points.len(),
            source.session
        );
        self.set(id, Some(source), points);
        Ok(())
    }

    /// Uses points until the backend stops, without storing them.
    pub fn use_temporarily(&self, points: Vec<Point>) {
        self.set(0, None, points);
    }

    fn set(&self, id: i64, source: Option<PointsSource>, points: Vec<Point>) {
        *self
            .in_use
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = InUse {
            id,
            source,
            points: points.into(),
        };
    }

    async fn insert(&self, source: &PointsSource, points: &[Point]) -> anyhow::Result<i64> {
        let query = sqlx::query(
            "INSERT INTO applied_points\
             (applied_at, session, inputs_revision, positions_version, offset, points) \
             VALUES (?, ?, ?, ?, ?, ?);",
        )
        .bind(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .bind(&source.session)
        .bind(i64::try_from(source.inputs_revision)?)
        .bind(source.positions_version)
        .bind(serde_json::to_string(&source.offset)?)
        .bind(serde_json::to_string(points)?);
        let result = self.conn.lock().await.execute(query).await?;
        Ok(result.last_insert_rowid())
    }
}

fn read_row(id: i64, row: &sqlx::sqlite::SqliteRow) -> anyhow::Result<InUse> {
    let points: Vec<Point> = serde_json::from_str(row.try_get("points")?)?;
    check(&points).map_err(anyhow::Error::msg)?;
    Ok(InUse {
        id,
        source: Some(PointsSource {
            session: row.try_get("session")?,
            inputs_revision: row.try_get::<i64, _>("inputs_revision")?.try_into()?,
            positions_version: row.try_get("positions_version")?,
            offset: serde_json::from_str(row.try_get("offset")?)?,
        }),
        points: points.into(),
    })
}

fn example_layout() -> anyhow::Result<Vec<Point>> {
    read_coordinates(EXAMPLE_LAYOUT).context("the example layout is damaged")
}

/// Points which animations can use: there are some, and all are finite numbers.
pub fn check(points: &[Point]) -> Result<(), String> {
    if points.is_empty() {
        return Err("there are none".into());
    }
    match points
        .iter()
        .position(|&(x, y, z)| ![x, y, z].iter().all(|v| v.is_finite()))
    {
        Some(index) => Err(format!("point {index} is not a finite number")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn database() -> SharedDbConnection {
        SharedDbConnection::in_memory().await
    }

    fn source(session: &str) -> PointsSource {
        PointsSource {
            session: session.into(),
            inputs_revision: 7,
            positions_version: Some(3),
            offset: [0.1, 0.0, -0.25],
        }
    }

    #[actix_web::test]
    async fn the_newest_row_is_in_use_and_deleting_it_goes_back() {
        let db = database().await;
        let store = PointsStore::load(db.clone()).await.unwrap();
        assert_eq!(store.source(), None);
        assert_eq!(store.current().len(), 500);
        // Not a number with few digits, which has to survive the way through JSON.
        let first = vec![(0.1 + 0.2, -1.0 / 3.0, 1e-17)];
        store.replace(source("1"), first.clone()).await.unwrap();
        let mut second = source("2");
        second.positions_version = None;
        store
            .replace(second.clone(), vec![(1.0, 2.0, 3.0); 2])
            .await
            .unwrap();

        let store = PointsStore::load(db.clone()).await.unwrap();
        assert_eq!(store.source(), Some(second));
        assert_eq!(*store.current(), [(1.0, 2.0, 3.0); 2]);

        let query = "DELETE FROM applied_points WHERE id = (SELECT MAX(id) FROM applied_points);";
        db.lock().await.execute(query).await.unwrap();
        let store = PointsStore::load(db).await.unwrap();
        assert_eq!(store.source(), Some(source("1")));
        assert_eq!(*store.current(), first[..]);
    }

    #[actix_web::test]
    async fn invalid_points_are_not_stored() {
        let db = database().await;
        let store = PointsStore::load(db.clone()).await.unwrap();
        for points in [
            vec![],
            vec![(0.0, 0.0, 0.0), (0.0, f64::NAN, 0.0)],
            vec![(f64::INFINITY, 0.0, 0.0)],
        ] {
            let result = store.replace(source("1"), points).await;
            assert!(matches!(result, Err(StoreError::Invalid(_))));
        }
        assert_eq!(store.source(), None);
        assert_eq!(PointsStore::load(db).await.unwrap().source(), None);
    }

    #[actix_web::test]
    async fn points_which_cannot_be_stored_are_not_used() {
        let db = database().await;
        let store = PointsStore::load(db.clone()).await.unwrap();
        db.lock()
            .await
            .execute("DROP TABLE applied_points;")
            .await
            .unwrap();
        let result = store.replace(source("1"), vec![(1.0, 2.0, 3.0)]).await;
        assert!(matches!(result, Err(StoreError::Database(_))));
        assert_eq!(store.source(), None);
        assert_eq!(store.current().len(), 500);
    }

    #[actix_web::test]
    async fn damaged_points_are_an_error() {
        let db = database().await;
        let store = PointsStore::load(db.clone()).await.unwrap();
        store
            .replace(source("1"), vec![(1.0, 2.0, 3.0)])
            .await
            .unwrap();
        for points in ["", "[]", "[[1,2]]", "[[1,2,null]]"] {
            let query = sqlx::query("UPDATE applied_points SET points = ?;").bind(points);
            db.lock().await.execute(query).await.unwrap();
            let error = PointsStore::load(db.clone()).await.err().unwrap();
            assert!(error.to_string().contains("applied_points"), "{error}");
        }
    }
}
