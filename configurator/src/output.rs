//! The output file. It can be the active points file of a backend on this computer, so what is in
//! it is kept, and it is never left half written.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use chrono::Local;

/// Far more files of one name than there can be at once.
const ATTEMPTS: u32 = 1000;

/// What is going to be written.
struct Target {
    /// The file itself, which a link at the given path stays pointing to.
    path: PathBuf,
    directory: PathBuf,
    /// Of the file which is there already.
    existing: Option<fs::Metadata>,
}

fn target(path: &Path) -> Result<Target, String> {
    let shown = path.display();
    let is_link = fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink());
    let path = if is_link {
        fs::canonicalize(path).map_err(|e| format!("cannot follow the link {shown}: {e}"))?
    } else {
        path.to_owned()
    };
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_owned(),
        _ => PathBuf::from("."),
    };
    if path.file_name().is_none() {
        return Err(format!("{shown} is not the name of a file"));
    }
    if !directory.is_dir() {
        return Err(format!("there is no directory {}", directory.display()));
    }
    let existing = match fs::metadata(&path) {
        Ok(metadata) if metadata.is_dir() => return Err(format!("{shown} is a directory")),
        Ok(metadata) if !metadata.is_file() => return Err(format!("{shown} is not a file")),
        Ok(metadata) if metadata.permissions().readonly() => {
            return Err(format!("{shown} is read-only"));
        }
        Ok(metadata) => Some(metadata),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("cannot look at {shown}: {e}")),
    };
    Ok(Target {
        path,
        directory,
        existing,
    })
}

/// Checks that the file can be written, rather than finding out after capturing for an hour.
/// Changes nothing.
pub fn check(path: &Path) -> Result<(), String> {
    let target = target(path)?;
    if target.existing.is_some() {
        // For the backup of it.
        File::open(&target.path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    }
    let (probe, _) = temporary(&target)?;
    fs::remove_file(&probe).map_err(|e| format!("cannot remove {}: {e}", probe.display()))
}

/// Copies the file, if there is one, to a new file next to it. Returns where to.
pub fn back_up(path: &Path) -> Result<Option<PathBuf>, String> {
    let target = target(path)?;
    if target.existing.is_none() {
        return Ok(None);
    }
    let cannot = |e: io::Error| format!("cannot back up {}: {e}", path.display());
    let content = fs::read(&target.path).map_err(cannot)?;
    let stem = target
        .path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let extension = target
        .path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let now = Local::now().format("%Y%m%d-%H%M%S");
    let (backup, file) = create_new(|attempt| {
        let number = if attempt == 1 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        target
            .directory
            .join(format!("{stem}.backup-{now}{number}{extension}"))
    })
    .map_err(cannot)?;
    if let Err(e) = fill(file, &content) {
        let _ = fs::remove_file(&backup);
        return Err(cannot(e));
    }
    Ok(Some(backup))
}

/// Writes the file so that it has either its old or the new content, whatever happens.
pub fn replace(path: &Path, content: &[u8]) -> Result<(), String> {
    let target = target(path)?;
    let cannot = |e: io::Error| format!("cannot write {}: {e}", path.display());
    let (temporary, file) = temporary(&target)?;
    let permissions = target.existing.map(|metadata| metadata.permissions());
    let written = permissions
        .map_or(Ok(()), |permissions| file.set_permissions(permissions))
        .and_then(|()| fill(file, content))
        .and_then(|()| fs::rename(&temporary, &target.path));
    if let Err(e) = written {
        let _ = fs::remove_file(&temporary);
        return Err(cannot(e));
    }
    // So that the new name outlasts a power loss. Not every file system allows this.
    let _ = File::open(&target.directory).and_then(|directory| directory.sync_all());
    Ok(())
}

/// A new empty file next to the target.
fn temporary(target: &Target) -> Result<(PathBuf, File), String> {
    let name = target
        .path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    create_new(|attempt| {
        target
            .directory
            .join(format!(".{name}.{}-{attempt}.tmp", std::process::id()))
    })
    .map_err(|e| {
        format!(
            "cannot create files in the directory {}: {e}",
            target.directory.display()
        )
    })
}

/// Creates the first of the files named by `name` which doesn't exist yet.
fn create_new(name: impl Fn(u32) -> PathBuf) -> io::Result<(PathBuf, File)> {
    let mut attempt = 1;
    loop {
        let path = name(attempt);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < ATTEMPTS => {
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

fn fill(mut file: File, content: &[u8]) -> io::Result<()> {
    file.write_all(content)?;
    file.sync_all()
}

#[cfg(test)]
pub mod tests {
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::*;

    /// A fresh directory which is removed when dropped.
    pub struct TestDir(pub PathBuf);

    impl TestDir {
        pub fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "rustmas-configurator-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// The names of the files in it, sorted.
        pub fn files(&self) -> Vec<String> {
            let mut files: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            files.sort();
            files
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            set_mode(&self.0, 0o755);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn set_mode(path: &Path, mode: u32) {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }

    fn save(path: &Path, content: &[u8]) -> Option<PathBuf> {
        check(path).unwrap();
        let backup = back_up(path).unwrap();
        replace(path, content).unwrap();
        backup
    }

    #[test]
    fn a_new_file_is_written_without_a_backup() {
        let dir = TestDir::new();
        let output = dir.0.join("lights.csv");

        assert_eq!(save(&output, b"new"), None);

        assert_eq!(fs::read(&output).unwrap(), b"new");
        assert_eq!(dir.files(), ["lights.csv"]);
    }

    #[test]
    fn what_was_there_is_backed_up_every_time() {
        let dir = TestDir::new();
        let output = dir.0.join("lights.csv");
        fs::write(&output, "first").unwrap();
        set_mode(&output, 0o640);

        // Several within the same second.
        let first = save(&output, b"second").unwrap();
        let second = save(&output, b"third").unwrap();
        let third = save(&output, b"fourth").unwrap();

        assert_eq!(fs::read(&output).unwrap(), b"fourth");
        for (backup, content) in [(first, "first"), (second, "second"), (third, "third")] {
            assert_eq!(fs::read_to_string(&backup).unwrap(), content);
            let name = backup.file_name().unwrap().to_str().unwrap();
            assert!(
                name.starts_with("lights.backup-2") && name.ends_with(".csv"),
                "{name}"
            );
        }
        assert_eq!(dir.files().len(), 4, "{:?}", dir.files());
        let mode = fs::metadata(&output).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }

    #[test]
    fn a_link_stays_a_link() {
        let dir = TestDir::new();
        let points = dir.0.join("points.csv");
        let output = dir.0.join("lights.csv");
        fs::write(&points, "old").unwrap();
        symlink(&points, &output).unwrap();

        let backup = save(&output, b"new").unwrap();

        assert!(fs::symlink_metadata(&output).unwrap().is_symlink());
        assert_eq!(fs::read(&points).unwrap(), b"new");
        assert_eq!(fs::read(backup).unwrap(), b"old");
        fs::remove_file(&points).unwrap();
        assert!(check(&output).unwrap_err().contains("link"));
    }

    #[test]
    fn places_which_cannot_be_written_are_found_before_capturing() {
        let dir = TestDir::new();
        let missing = dir.0.join("missing/lights.csv");
        assert!(check(&missing).unwrap_err().contains("no directory"));
        assert!(check(&dir.0).unwrap_err().contains("is a directory"));
        assert!(
            check(Path::new("/dev/null"))
                .unwrap_err()
                .contains("not a file")
        );

        let output = dir.0.join("lights.csv");
        fs::write(&output, "old").unwrap();
        set_mode(&output, 0o444);
        assert!(check(&output).unwrap_err().contains("read-only"));
        set_mode(&output, 0o644);

        set_mode(&dir.0, 0o555);
        // Permissions don't stop the administrator.
        if File::create(dir.0.join("probe")).is_err() {
            assert!(check(&output).unwrap_err().contains("cannot create files"));
            assert!(replace(&output, b"new").is_err());
            assert!(back_up(&output).is_err());
            assert_eq!(fs::read(&output).unwrap(), b"old");
            assert_eq!(dir.files(), ["lights.csv"]);
        }
    }

    #[test]
    fn checking_changes_nothing() {
        let dir = TestDir::new();
        let output = dir.0.join("lights.csv");

        check(&output).unwrap();
        assert_eq!(dir.files(), Vec::<String>::new());
        fs::write(&output, "old").unwrap();
        check(&output).unwrap();

        assert_eq!(dir.files(), ["lights.csv"]);
        assert_eq!(fs::read(&output).unwrap(), b"old");
    }
}
