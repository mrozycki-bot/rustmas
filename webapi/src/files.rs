//! Writing files so that an interruption doesn't leave them half-written. Everything here blocks.

use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// How much a write has to withstand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durability {
    /// The file is complete or missing if the backend or a write fails.
    Process,
    /// As [`Durability::Process`], and the file is on disk when the write returns, so that it also
    /// survives a power loss. Slower.
    PowerLoss,
}

/// How many names which are taken a new temporary file passes over. Far more than crashes leave.
const MAX_TAKEN_NAMES: u32 = 10_000;

/// A complete file which hasn't got its final name yet. Removed when dropped, unless persisted.
pub struct Temporary {
    path: PathBuf,
    persisted: bool,
}

impl Temporary {
    /// Writes the content to a new file next to `target`.
    pub fn write(target: &Path, bytes: &[u8], durability: Durability) -> io::Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);

        Self::write_numbered(target, bytes, durability, &COUNTER)
    }

    fn write_numbered(
        target: &Path,
        bytes: &[u8],
        durability: Durability,
        counter: &AtomicU64,
    ) -> io::Result<Self> {
        let (path, mut file) = create_temporary(target, counter)?;
        let temporary = Self {
            path,
            persisted: false,
        };
        file.write_all(bytes)?;
        if durability == Durability::PowerLoss {
            file.sync_all()?;
        }
        Ok(temporary)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives the file its final name, replacing whatever has it. `rename` is [`fs::rename`]
    /// outside of tests.
    pub fn persist(
        mut self,
        target: &Path,
        durability: Durability,
        rename: fn(&Path, &Path) -> io::Result<()>,
    ) -> io::Result<()> {
        rename(&self.path, target)?;
        self.persisted = true;
        if durability == Durability::PowerLoss {
            sync_directory(directory_of(target));
        }
        Ok(())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.persisted {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Creates an empty file with a new name next to `target`.
///
/// Names which are taken are passed over: a crash can leave temporary files behind, and the process
/// ID doesn't tell runs apart, as it is always the same in a container.
fn create_temporary(target: &Path, counter: &AtomicU64) -> io::Result<(PathBuf, File)> {
    let file_name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the path has no file name"))?;
    let mut taken = 0;
    loop {
        let mut name = OsString::from(".");
        name.push(file_name);
        name.push(format!(
            ".{}-{}.tmp",
            std::process::id(),
            counter.fetch_add(1, Ordering::Relaxed)
        ));
        let path = directory_of(target).join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && taken < MAX_TAKEN_NAMES => {
                taken += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Replaces the content of a file in one step: readers see either the old or the new one.
pub fn write_atomically(path: &Path, bytes: &[u8], durability: Durability) -> io::Result<()> {
    Temporary::write(path, bytes, durability)?
        .persist(path, durability, |from, to| fs::rename(from, to))
}

/// The directory a file is in, also for a bare file name.
fn directory_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// Makes the entries of a directory durable, such as a rename in it. Best effort, as not every
/// filesystem supports it.
pub fn sync_directory(path: &Path) {
    if let Ok(directory) = File::open(path) {
        let _ = directory.sync_all();
    }
}

/// A time stamp for file names, without characters which some filesystems don't allow.
pub fn timestamp() -> String {
    chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_files_left_by_a_crash_are_passed_over() {
        let directory = std::env::temp_dir().join(format!("rustmas-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let target = directory.join("file");
        // As a run with the same process ID would have named them.
        let leftover =
            |number| directory.join(format!(".file.{}-{number}.tmp", std::process::id()));
        for number in 0..3 {
            fs::write(leftover(number), "left over").unwrap();
        }

        let temporary =
            Temporary::write_numbered(&target, b"new", Durability::Process, &AtomicU64::new(0))
                .unwrap();
        assert_eq!(temporary.path(), leftover(3));
        temporary
            .persist(&target, Durability::Process, |from, to| {
                fs::rename(from, to)
            })
            .unwrap();

        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        for number in 0..3 {
            assert_eq!(fs::read_to_string(leftover(number)).unwrap(), "left over");
        }
        fs::remove_dir_all(&directory).unwrap();
    }
}
