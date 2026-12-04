//! What the tests which are run by hand share: where they write, and the median.
//!
//! Their sessions take up to a few GB, and those of the replay, and of the benchmark with real
//! pictures, hold copies of private pictures. So they don't go into the temporary directory, which
//! on Linux may be shared with other users or be in memory, but into `private-capture-run` below
//! `target/` of the repository, or below the existing directory named by `LIGHT_CAPTURES_WORK_DIR`
//! (an absolute path). Only the user can read it (mode 0700). It is removed at the end of a run,
//! also if the test fails.
//!
//! An interrupted run (Ctrl-C, a kill, a power loss) leaves it behind, with all it had written.
//! The next run of either test with the same place removes it. To delete it by hand, when no run
//! is going: `rm -rf target/private-capture-run`, from the root of the repository. Only one run at
//! a time uses it: it holds a lock on `private-capture-run.lock` next to it, and another one waits.

use std::{
    env,
    fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError},
    io,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use super::harness::TestDir;

pub const WORK_DIRECTORY_VARIABLE: &str = "LIGHT_CAPTURES_WORK_DIR";
const RUN_DIRECTORY: &str = "private-capture-run";
const LOCK_FILE: &str = "private-capture-run.lock";

/// The directory of a run. Removed when dropped.
pub struct RunDirectory {
    path: PathBuf,
    /// Locked until the directory is gone, which tells other runs that it is in use. The lock ends
    /// with the process, however that ends.
    _lock: File,
}

impl RunDirectory {
    /// Removes what an interrupted run left behind and makes a new, empty directory. With
    /// `real_pictures`, panics if it can't be made private.
    pub fn create(real_pictures: bool) -> Self {
        let parent = match env::var_os(WORK_DIRECTORY_VARIABLE) {
            Some(directory) => {
                let directory = PathBuf::from(directory);
                assert!(
                    directory.is_absolute() && directory.is_dir(),
                    "{WORK_DIRECTORY_VARIABLE} is {directory:?}, which has to be the absolute path \
                     of an existing directory"
                );
                directory
            }
            None => {
                let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
                let target = root.join("target");
                fs::create_dir_all(&target)
                    .unwrap_or_else(|e| panic!("cannot create {target:?}: {e}"));
                target
            }
        };
        let run = Self::create_in(&parent, real_pictures);
        println!(
            "Writing into {:?}, which is removed at the end. If the run is interrupted, it stays \
             until the next run or until you delete it.",
            run.path
        );
        run
    }

    fn create_in(parent: &Path, real_pictures: bool) -> Self {
        let lock_path = parent.join(LOCK_FILE);
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .unwrap_or_else(|e| panic!("cannot open {lock_path:?}: {e}"));
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                println!("Another run holds {lock_path:?}: waiting for it to end");
                lock.lock()
                    .unwrap_or_else(|e| panic!("cannot lock {lock_path:?}: {e}"));
            }
            Err(TryLockError::Error(e)) => panic!("cannot lock {lock_path:?}: {e}"),
        }

        // Nobody else is using it, as we hold the lock.
        let path = parent.join(RUN_DIRECTORY);
        match fs::symlink_metadata(&path) {
            Ok(found) => {
                assert!(
                    found.is_dir(),
                    "{path:?} isn't a directory, so no run has made it: move it away"
                );
                println!("Removing {path:?}, which an interrupted run left behind");
                fs::remove_dir_all(&path).unwrap_or_else(|e| panic!("cannot remove {path:?}: {e}"));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => panic!("cannot look at {path:?}: {e}"),
        }

        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap_or_else(|e| panic!("cannot create {path:?}: {e}"));
        let run = Self { path, _lock: lock };
        // Whatever the umask is. Some filesystems have no permissions to set.
        let private = fs::set_permissions(&run.path, Permissions::from_mode(0o700))
            .and_then(|()| fs::metadata(&run.path))
            .is_ok_and(|metadata| metadata.mode() & 0o777 == 0o700);
        assert!(
            private || !real_pictures,
            "cannot make {:?} private, so no pictures are copied there. Set \
             {WORK_DIRECTORY_VARIABLE} to a directory on another filesystem",
            run.path
        );
        run
    }

    /// A new directory for a backend, within this one.
    pub fn test_dir(&self) -> TestDir {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        TestDir::at(self.path.join(format!("backend-{number}")))
    }
}

impl Drop for RunDirectory {
    fn drop(&mut self) {
        // Before the lock is released, which happens when the fields are dropped.
        if let Err(e) = fs::remove_dir_all(&self.path) {
            eprintln!("cannot remove {:?}: {e}", self.path);
        }
    }
}

/// The middle value, or the mean of the two middle ones. 0 if there are none.
pub fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    (sorted[(sorted.len() - 1) / 2] + sorted[sorted.len() / 2]) / 2.0
}

#[test]
fn a_run_removes_only_what_an_interrupted_run_left() {
    let dir = TestDir::new();
    let parent = dir.0.join("work");
    // As an interrupted run leaves it, next to things which merely look similar.
    let left = parent.join(RUN_DIRECTORY).join("backend-0");
    let others = ["private-capture-run-2", "captures"].map(|name| parent.join(name));
    for directory in others.iter().chain([&left]) {
        fs::create_dir_all(directory).unwrap();
    }

    let run = RunDirectory::create_in(&parent, true);
    assert!(!left.exists());
    assert!(others.iter().all(|directory| directory.is_dir()));
    assert_eq!(fs::metadata(&run.path).unwrap().mode() & 0o777, 0o700);
    let lock = File::open(parent.join(LOCK_FILE)).unwrap();
    assert!(matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));

    let path = run.path.clone();
    drop(run);
    assert!(!path.exists());
    lock.try_lock().unwrap();
}
