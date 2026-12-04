//! The points file and the points in it.

use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
};

use log::{error, info, warn};
use rustmas_light_detection::write_coordinates;

use crate::files::{self, Durability, Temporary};

type Point = (f64, f64, f64);

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("invalid points: {0}")]
    Invalid(String),

    #[error("cannot back up the points file to {}, so it has not been changed: {reason}", .path.display())]
    Backup { path: PathBuf, reason: String },

    #[error(
        "cannot write the points file {}: {reason}; {state}. A copy of its previous content is in {}",
        .path.display(),
        .backup.display()
    )]
    Write {
        path: PathBuf,
        backup: PathBuf,
        reason: String,
        state: FileState,
    },
}

/// What a failed write has left in the points file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileState {
    /// Nothing has been written to it.
    Unchanged,
    /// It was being overwritten, and its previous content has been put back.
    Restored,
    /// It was being overwritten, and putting its previous content back failed too, for the given
    /// reason.
    NotRestored(String),
}

impl fmt::Display for FileState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileState::Unchanged => f.write_str("the file has not been changed"),
            FileState::Restored => f.write_str("its previous content has been restored"),
            FileState::NotRestored(reason) => write!(
                f,
                "its previous content could not be restored ({reason}), so it may be incomplete \
                 or mixed: copy the backup over it"
            ),
        }
    }
}

struct WriteFailure {
    reason: io::Error,
    state: FileState,
}

/// For errors from before anything is written to the points file.
impl From<io::Error> for WriteFailure {
    fn from(reason: io::Error) -> Self {
        Self {
            reason,
            state: FileState::Unchanged,
        }
    }
}

/// Writes a new file next to the points file.
type Create = fn(&Path, &[u8]) -> io::Result<Temporary>;
type Rename = fn(&Path, &Path) -> io::Result<()>;

/// The steps of replacing the file which tests need to change.
#[derive(Clone, Copy)]
struct Operations {
    /// For the names of backups.
    timestamp: fn() -> String,
    create: Create,
    rename: Rename,
    /// Replaces the content of the open points file.
    fill: fn(&mut File, &[u8]) -> io::Result<()>,
}

const OPERATIONS: Operations = Operations {
    timestamp: files::timestamp,
    create: |target, content| Temporary::write(target, content, Durability::PowerLoss),
    rename: |from, to| fs::rename(from, to),
    fill,
};

/// The active configuration: where the points file is, and the positions of the lights.
///
/// Nothing else writes the points file.
pub struct PointsStore {
    path: PathBuf,
    backup_dir: PathBuf,
    current: RwLock<Arc<[Point]>>,
    /// Held while replacing the points.
    replacing: Mutex<()>,
    operations: Operations,
}

impl PointsStore {
    /// `points` are the ones read from the file at `path`. Copies of replaced files are kept in
    /// `backup_dir`.
    pub fn new(path: PathBuf, backup_dir: PathBuf, points: Vec<Point>) -> Self {
        Self {
            path,
            backup_dir,
            current: RwLock::new(points.into()),
            replacing: Mutex::new(()),
            operations: OPERATIONS,
        }
    }

    /// Makes renaming over the points file fail, as it does if the file is a mount point.
    #[cfg(test)]
    pub fn with_failing_rename(mut self) -> Self {
        self.operations.rename = |_, _| Err(io::Error::from(io::ErrorKind::ResourceBusy));
        self
    }

    /// The active points.
    pub fn current(&self) -> Arc<[Point]> {
        // The lock only guards replacing the pointer, so it can't be left inconsistent.
        self.current
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Copies the points file to the backup directory, writes the new points to it and makes them
    /// the active ones. Returns the path of the copy. Blocks.
    ///
    /// If this fails, the active points stay as they are.
    pub fn replace(&self, points: Vec<Point>) -> Result<PathBuf, StoreError> {
        if points.is_empty() {
            return Err(StoreError::Invalid("there are none".into()));
        }
        if let Some(index) = points
            .iter()
            .position(|&(x, y, z)| ![x, y, z].iter().all(|v| v.is_finite()))
        {
            return Err(StoreError::Invalid(format!(
                "point {index} is not a finite number"
            )));
        }
        let mut content = Vec::new();
        write_coordinates(&mut content, &points).map_err(|e| StoreError::Invalid(e.to_string()))?;

        let _replacing = self
            .replacing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let backup = self.back_up()?;
        self.write(&content, &backup).map_err(|failure| {
            let error = StoreError::Write {
                path: self.path.clone(),
                backup: backup.clone(),
                reason: failure.reason.to_string(),
                state: failure.state,
            };
            // Also if the client who asked for the change has gone.
            error!("{error}");
            error
        })?;
        info!(
            "Replaced the points file {} with {} points, the previous one is in {}",
            self.path.display(),
            points.len(),
            backup.display()
        );
        *self
            .current
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = points.into();
        Ok(backup)
    }

    fn back_up(&self) -> Result<PathBuf, StoreError> {
        let timestamp = (self.operations.timestamp)();
        let mut backup = self.backup_dir.join(format!("lights-{timestamp}.csv"));
        // Never replaces an earlier backup. The clock can be set back.
        let mut number = 1;
        while backup.exists() {
            number += 1;
            backup = self
                .backup_dir
                .join(format!("lights-{timestamp}-{number}.csv"));
        }

        fs::read(&self.path)
            .and_then(|content| {
                fs::create_dir_all(&self.backup_dir)?;
                files::write_atomically(&backup, &content, Durability::PowerLoss)
            })
            .map_err(|e| StoreError::Backup {
                path: backup.clone(),
                reason: e.to_string(),
            })?;
        Ok(backup)
    }

    /// Replaces the file by renaming a complete new one over it. Where that isn't possible, for
    /// example because the file itself is mounted into a container, it is overwritten. `backup` is
    /// the copy of its content, for the log.
    fn write(&self, content: &[u8], backup: &Path) -> Result<(), WriteFailure> {
        // A symbolic link should stay one, so what it points to gets replaced.
        let target = fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        let overwrite_instead = |what: &str, reason: io::Error| {
            if !leaves_overwriting(&reason) {
                // Overwriting would not be safe, for example if the disk is full.
                return Err(reason.into());
            }
            warn!(
                "Cannot {what} {}, overwriting it (its previous content is in {}): {reason}",
                target.display(),
                backup.display()
            );
            overwrite(&target, content, self.operations.fill)
        };
        let temporary = match (self.operations.create)(&target, content) {
            Ok(temporary) => temporary,
            Err(e) => return overwrite_instead("create a file next to", e),
        };
        if let Ok(metadata) = fs::metadata(&target)
            && let Err(e) = fs::set_permissions(temporary.path(), metadata.permissions())
        {
            // Not every filesystem has permissions to keep.
            warn!("Cannot keep the permissions of {}: {e}", target.display());
        }
        match temporary.persist(&target, Durability::PowerLoss, self.operations.rename) {
            Ok(()) => Ok(()),
            Err(e) => overwrite_instead("rename a new file over", e),
        }
    }
}

/// Whether the points file may still be writable although replacing it by a new file failed with
/// this error: it is mounted into a container by itself (`EBUSY`) or is on another device
/// (`EXDEV`), or its directory can't be changed (`EACCES`, `EPERM`, `EROFS`).
fn leaves_overwriting(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ResourceBusy
            | io::ErrorKind::CrossesDevices
            | io::ErrorKind::PermissionDenied
            | io::ErrorKind::ReadOnlyFilesystem
    )
}

/// Replaces the content of an existing file in place. If writing fails, the previous content is
/// put back as far as possible. Unlike a rename, this can be left half done by a power loss.
fn overwrite(
    path: &Path,
    content: &[u8],
    fill: fn(&mut File, &[u8]) -> io::Result<()>,
) -> Result<(), WriteFailure> {
    let previous = fs::read(path)?;
    let mut file = OpenOptions::new().write(true).open(path)?;
    fill(&mut file, content).map_err(|reason| {
        let state = match fill(&mut file, &previous) {
            Ok(()) => FileState::Restored,
            Err(e) => FileState::NotRestored(e.to_string()),
        };
        WriteFailure { reason, state }
    })
}

/// Replaces the content of an open file.
fn fill(file: &mut File, content: &[u8]) -> io::Result<()> {
    file.rewind()?;
    file.write_all(content)?;
    file.set_len(content.len() as u64)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    use super::*;

    /// A fresh directory which is removed when dropped.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("rustmas-points-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("config")).unwrap();
            fs::write(path.join("config/lights.csv"), "1.0,2.0,3.0\n").unwrap();
            Self(path)
        }

        fn store(&self) -> PointsStore {
            PointsStore::new(
                self.0.join("config/lights.csv"),
                self.0.join("backups"),
                vec![(1.0, 2.0, 3.0)],
            )
        }

        fn points_file(&self) -> String {
            fs::read_to_string(self.0.join("config/lights.csv")).unwrap()
        }

        fn set_writable(&self, writable: bool) {
            let mode = if writable { 0o755 } else { 0o555 };
            fs::set_permissions(self.0.join("config"), fs::Permissions::from_mode(mode)).unwrap();
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            self.set_writable(true);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn invalid_points_are_not_written() {
        let dir = TestDir::new("invalid");
        let store = dir.store();

        for points in [
            Vec::new(),
            vec![(0.0, f64::NAN, 0.0)],
            vec![(0.0, 0.0, 0.0), (f64::INFINITY, 0.0, 0.0)],
        ] {
            assert!(matches!(store.replace(points), Err(StoreError::Invalid(_))));
        }

        assert_eq!(dir.points_file(), "1.0,2.0,3.0\n");
        assert_eq!(*store.current(), [(1.0, 2.0, 3.0)]);
    }

    #[test]
    fn the_permissions_of_the_points_file_are_kept() {
        let dir = TestDir::new("permissions");
        let path = dir.0.join("config/lights.csv");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();

        dir.store().replace(vec![(4.0, 5.0, 6.0)]).unwrap();

        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o660);
    }

    #[test]
    fn a_file_in_a_read_only_directory_is_overwritten() {
        let dir = TestDir::new("read-only");
        let store = dir.store();
        dir.set_writable(false);

        let backup = store.replace(vec![(4.0, 5.0, 6.0)]).unwrap();

        assert_eq!(dir.points_file(), "4.0,5.0,6.0\n");
        assert_eq!(fs::read_to_string(backup).unwrap(), "1.0,2.0,3.0\n");
        assert_eq!(*store.current(), [(4.0, 5.0, 6.0)]);
    }

    #[test]
    fn a_missing_points_file_is_not_replaced() {
        let dir = TestDir::new("missing");
        let store = dir.store();
        fs::remove_file(dir.0.join("config/lights.csv")).unwrap();

        let result = store.replace(vec![(4.0, 5.0, 6.0)]);

        assert!(matches!(result, Err(StoreError::Backup { .. })));
        assert_eq!(*store.current(), [(1.0, 2.0, 3.0)]);
    }

    // The same numbers on Linux and macOS.
    const EPERM: i32 = 1;
    const EIO: i32 = 5;
    const EACCES: i32 = 13;
    const EBUSY: i32 = 16;
    const EXDEV: i32 = 18;
    const ENOSPC: i32 = 28;
    const EROFS: i32 = 30;

    fn refuse_create<const ERRNO: i32>(_: &Path, _: &[u8]) -> io::Result<Temporary> {
        Err(io::Error::from_raw_os_error(ERRNO))
    }

    fn refuse_rename<const ERRNO: i32>(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from_raw_os_error(ERRNO))
    }

    const NEW: (f64, f64, f64) = (4.0, 5.0, 6.0);

    /// Writes only the start of the new points, and leaves the rest of the file as it was.
    fn fail_on_new_points(file: &mut File, content: &[u8]) -> io::Result<()> {
        if content.starts_with(b"4.0") {
            file.rewind()?;
            file.write_all(&content[..3])?;
            Err(io::Error::from_raw_os_error(ENOSPC))
        } else {
            fill(file, content)
        }
    }

    fn fail_always(file: &mut File, content: &[u8]) -> io::Result<()> {
        file.rewind()?;
        file.write_all(&content[..3])?;
        Err(io::Error::from_raw_os_error(EIO))
    }

    /// Replacing fails and says what that has left. The points in memory stay, and the error and
    /// the backup it names have the previous content.
    fn failure(store: &PointsStore) -> (FileState, String) {
        let error = store.replace(vec![NEW]).unwrap_err();
        assert_eq!(*store.current(), [(1.0, 2.0, 3.0)]);
        let message = error.to_string();
        let StoreError::Write { backup, state, .. } = error else {
            panic!("not a write error: {message}");
        };
        assert!(
            message.contains(backup.to_str().unwrap()) && message.contains(&state.to_string()),
            "{message}"
        );
        assert_eq!(fs::read_to_string(backup).unwrap(), "1.0,2.0,3.0\n");
        (state, message)
    }

    #[test]
    fn a_file_which_cannot_be_replaced_is_overwritten() {
        let creating: [Create; 3] = [
            refuse_create::<EPERM>,
            refuse_create::<EACCES>,
            refuse_create::<EROFS>,
        ];
        let renaming: [Rename; 5] = [
            refuse_rename::<EBUSY>,
            refuse_rename::<EXDEV>,
            refuse_rename::<EPERM>,
            refuse_rename::<EACCES>,
            refuse_rename::<EROFS>,
        ];
        let operations = creating
            .map(|create| Operations {
                create,
                ..OPERATIONS
            })
            .into_iter()
            .chain(renaming.map(|rename| Operations {
                rename,
                ..OPERATIONS
            }));
        for (number, operations) in operations.enumerate() {
            let dir = TestDir::new(&format!("fallback-{number}"));
            let mut store = dir.store();
            store.operations = operations;

            store.replace(vec![NEW]).unwrap();

            assert_eq!(dir.points_file(), "4.0,5.0,6.0\n", "case {number}");
        }
    }

    #[test]
    fn other_errors_do_not_lead_to_overwriting() {
        let creating: [Create; 2] = [refuse_create::<ENOSPC>, refuse_create::<EIO>];
        let renaming: [Rename; 2] = [refuse_rename::<ENOSPC>, refuse_rename::<EIO>];
        let operations = creating
            .map(|create| Operations {
                create,
                ..OPERATIONS
            })
            .into_iter()
            .chain(renaming.map(|rename| Operations {
                rename,
                ..OPERATIONS
            }));
        for (number, operations) in operations.enumerate() {
            let dir = TestDir::new(&format!("no-fallback-{number}"));
            let mut store = dir.store();
            store.operations = operations;

            let (state, _) = failure(&store);

            assert_eq!(state, FileState::Unchanged, "case {number}");
            assert_eq!(dir.points_file(), "1.0,2.0,3.0\n", "case {number}");
            // Nor is a temporary file left behind.
            assert_eq!(fs::read_dir(dir.0.join("config")).unwrap().count(), 1);
        }
    }

    #[test]
    fn a_failed_overwrite_restores_the_previous_content() {
        let dir = TestDir::new("restore");
        let mut store = dir.store();
        store.operations.rename = refuse_rename::<EBUSY>;
        store.operations.fill = fail_on_new_points;

        let (state, message) = failure(&store);

        assert_eq!(state, FileState::Restored);
        assert!(message.contains("has been restored"), "{message}");
        assert_eq!(dir.points_file(), "1.0,2.0,3.0\n");
    }

    #[test]
    fn a_failed_restore_is_reported() {
        let dir = TestDir::new("no-restore");
        let mut store = dir.store();
        store.operations.rename = refuse_rename::<EBUSY>;
        store.operations.fill = fail_always;

        let (state, message) = failure(&store);

        assert!(matches!(state, FileState::NotRestored(_)), "{state:?}");
        assert!(message.contains("incomplete or mixed"), "{message}");
    }

    #[test]
    fn backups_never_replace_earlier_ones() {
        let dir = TestDir::new("backups");
        let mut store = dir.store();
        // As if the clock stood still, or had been set back.
        store.operations.timestamp = || "20261204-000000-000".into();

        let backups: Vec<_> = [NEW, (7.0, 8.0, 9.0), (0.0, 0.0, 0.0)]
            .map(|point| store.replace(vec![point]).unwrap())
            .into();

        let contents: Vec<_> = backups
            .iter()
            .map(|backup| fs::read_to_string(backup).unwrap())
            .collect();
        assert_eq!(
            contents,
            ["1.0,2.0,3.0\n", "4.0,5.0,6.0\n", "7.0,8.0,9.0\n"]
        );
    }
}
