//! Capture sessions on disk. Everything here blocks.
//!
//! ```text
//! <capture path>/sessions/<id>/session.json
//! <capture path>/sessions/<id>/<view>/attempt-<n>/
//!     img/off/000.jpg  img/on/000.jpg  img/marked/000.jpg  debug/000/<stage>.jpg
//!     reference_raw.jpg  reference.jpg  <view>.csv
//! ```
//!
//! Uploaded pictures are stored unchanged, as `.jpg` or `.png`.
//!
//! `session.json` and the view CSV files are written so that they are complete after a power loss.
//! Both are checked when read, as damaged data must not give wrong results. Pictures are synced to
//! disk together, before their attempt is recorded as complete.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs, io,
    path::{Path, PathBuf},
};

use rustmas_light_detection::{
    Detection, MAX_PIXEL_COORDINATE, PictureFormat, WithConfidence, read_view, write_view,
};
use serde::{Deserialize, Serialize};
use webapi_model::capture::{
    CaptureKind, CapturePoint, CaptureStep, CaptureView, MAX_CAPTURE_LIGHT_COUNT,
};

use crate::files::{self, Durability};

const SESSION_FILE: &str = "session.json";
const FORMAT_VERSION: u32 = 1;
/// Far more than anyone redoes a view, and small enough that counting on can't overflow.
const MAX_ATTEMPT_NUMBER: u32 = 1_000_000;
const MAX_ID_LENGTH: usize = 40;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("no such session")]
    NoSuchSession,

    #[error("no such picture")]
    NoSuchPicture,

    #[error("the stored data of the session is damaged: {0}")]
    Damaged(String),

    #[error("cannot {action} {}: {source}", .path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
}

fn io_error<'a>(
    action: &'static str,
    path: &'a Path,
) -> impl FnOnce(io::Error) -> StorageError + 'a {
    move |source| StorageError::Io {
        action,
        path: path.to_owned(),
        source,
    }
}

/// The ID of a session, which is also the name of its directory. Only digits and `-`, starting
/// with a digit, so it can't point anywhere else.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(String);

impl SessionId {
    pub fn parse(id: &str) -> Option<Self> {
        let valid = id.len() <= MAX_ID_LENGTH
            && id.starts_with(|c: char| c.is_ascii_digit())
            && id.chars().all(|c| c.is_ascii_digit() || c == '-');
        valid.then(|| Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The content of `session.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    version: u32,
    pub id: String,
    pub kind: CaptureKind,
    pub light_count: usize,
    pub debug_images: bool,
    pub created_at: String,
    /// The view which was started last.
    pub current_view: Option<CaptureView>,
    /// The attempts of every view which has been started, oldest first.
    pub views: BTreeMap<CaptureView, Vec<Attempt>>,
}

/// One go at capturing a view.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attempt {
    pub number: u32,
    /// The expected step.
    pub step: CaptureStep,
    /// Width and height of the pictures, set by the first one.
    pub size: Option<(u32, u32)>,
    /// One for every light done so far. Empty once the attempt is complete, as the view CSV has
    /// them then.
    pub measurements: Vec<Measurement>,
    pub skipped: BTreeSet<usize>,
    /// Lights whose detection is not to be used.
    pub rejected: BTreeSet<usize>,
    /// Where the user has marked the trunk, as a pixel of the pictures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trunk: Option<CapturePoint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    pub x: usize,
    pub y: usize,
    pub confidence: f64,
}

impl From<&Detection> for Measurement {
    fn from(detection: &Detection) -> Self {
        Self {
            x: detection.inner.0,
            y: detection.inner.1,
            confidence: detection.confidence,
        }
    }
}

impl From<&Measurement> for Detection {
    fn from(measurement: &Measurement) -> Self {
        WithConfidence {
            inner: (measurement.x, measurement.y),
            confidence: measurement.confidence,
        }
    }
}

impl Attempt {
    pub fn new(number: u32) -> Self {
        Self {
            number,
            step: CaptureStep::Light {
                index: 0,
                picture: webapi_model::capture::CapturePicture::Off,
            },
            size: None,
            measurements: Vec::new(),
            skipped: BTreeSet::new(),
            rejected: BTreeSet::new(),
            trunk: None,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.step == CaptureStep::Complete
    }
}

impl Session {
    pub fn latest(&self, view: CaptureView) -> Option<&Attempt> {
        self.views.get(&view)?.last()
    }

    pub fn latest_mut(&mut self, view: CaptureView) -> Option<&mut Attempt> {
        self.views.get_mut(&view)?.last_mut()
    }

    /// The latest completed attempt, which results and reviewing use.
    pub fn completed(&self, view: CaptureView) -> Option<&Attempt> {
        self.views
            .get(&view)?
            .iter()
            .rev()
            .find(|attempt| attempt.is_complete())
    }

    pub fn completed_mut(&mut self, view: CaptureView) -> Option<&mut Attempt> {
        self.views
            .get_mut(&view)?
            .iter_mut()
            .rev()
            .find(|attempt| attempt.is_complete())
    }

    /// Checks that the content makes sense, so that the rest of the code can rely on it.
    fn validate(&self, id: &SessionId) -> Result<(), String> {
        if self.version != FORMAT_VERSION {
            return Err(format!("unknown format version {}", self.version));
        }
        if self.id != id.as_str() {
            return Err(format!("it belongs to session {:?}", self.id));
        }
        if !(1..=MAX_CAPTURE_LIGHT_COUNT).contains(&self.light_count) {
            return Err(format!("invalid light count {}", self.light_count));
        }
        if let Some(view) = self.current_view
            && self.latest(view).is_none()
        {
            return Err(format!("the current view, {view}, has not been started"));
        }
        for (view, attempts) in &self.views {
            if !self.kind.views().contains(view) {
                return Err(format!("a session of this kind has no {view} view"));
            }
            let mut previous = 0;
            for attempt in attempts {
                if attempt.number <= previous || attempt.number > MAX_ATTEMPT_NUMBER {
                    return Err(format!(
                        "invalid attempt number {} in the {view} view",
                        attempt.number
                    ));
                }
                previous = attempt.number;
                self.validate_attempt(attempt)
                    .map_err(|e| format!("attempt {} of the {view} view: {e}", attempt.number))?;
            }
        }
        Ok(())
    }

    fn validate_attempt(&self, attempt: &Attempt) -> Result<(), String> {
        let (measured, step_is_valid) = match attempt.step {
            CaptureStep::Light { index, .. } => (index, index < self.light_count),
            CaptureStep::Reference => (self.light_count, true),
            CaptureStep::Complete => (0, attempt.size.is_some()),
        };
        if !step_is_valid || attempt.measurements.len() != measured {
            return Err("the step doesn't fit the measurements".into());
        }
        if attempt
            .skipped
            .iter()
            .chain(&attempt.rejected)
            .any(|&light| light >= self.light_count)
        {
            return Err("it refers to a light beyond the light count".into());
        }
        if let Some(trunk) = attempt.trunk
            && !attempt
                .size
                .is_some_and(|(width, height)| trunk.x < width && trunk.y < height)
        {
            return Err("the trunk is marked outside of the pictures".into());
        }
        if attempt.measurements.iter().any(|m| {
            m.x > MAX_PIXEL_COORDINATE || m.y > MAX_PIXEL_COORDINATE || !m.confidence.is_finite()
        }) {
            return Err("a measurement is out of range".into());
        }
        Ok(())
    }
}

/// A picture saved for an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    /// Uploaded: all lights off.
    Off(usize),
    /// Uploaded: one light on.
    On(usize),
    /// The on picture with the detection marked.
    Marked(usize),
    /// An intermediate picture of a detection.
    Stage(usize, &'static str),
    /// Uploaded: all lights on.
    ReferenceRaw,
    /// The reference picture with all detections marked.
    Reference,
}

impl Picture {
    /// The path within the directory of an attempt, without the extension.
    fn stem(self) -> PathBuf {
        match self {
            Picture::Off(index) => format!("img/off/{index:03}").into(),
            Picture::On(index) => format!("img/on/{index:03}").into(),
            Picture::Marked(index) => format!("img/marked/{index:03}").into(),
            Picture::Stage(index, stage) => format!("debug/{index:03}/{stage}").into(),
            Picture::ReferenceRaw => "reference_raw".into(),
            Picture::Reference => "reference".into(),
        }
    }
}

const PICTURE_FORMATS: [PictureFormat; 2] = [PictureFormat::Jpeg, PictureFormat::Png];

/// The directory of one attempt.
#[derive(Debug, Clone)]
pub struct AttemptFiles {
    directory: PathBuf,
    view: CaptureView,
    sync_file: fn(&Path) -> io::Result<()>,
}

impl AttemptFiles {
    fn path(&self, picture: Picture, format: PictureFormat) -> PathBuf {
        self.directory
            .join(picture.stem())
            .with_extension(format.extension())
    }

    pub fn save_picture(
        &self,
        picture: Picture,
        format: PictureFormat,
        bytes: &[u8],
    ) -> Result<(), StorageError> {
        let path = self.path(picture, format);
        create_parent(&path)?;
        // Without syncing, which would slow down every upload, see `Self::sync`.
        files::write_atomically(&path, bytes, Durability::Process)
            .map_err(io_error("write", &path))?;
        // An earlier upload for the same step may have had the other format.
        for other in PICTURE_FORMATS.into_iter().filter(|&other| other != format) {
            let path = self.path(picture, other);
            match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(io_error("remove", &path)(e));
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn load_picture(&self, picture: Picture) -> Result<(Vec<u8>, PictureFormat), StorageError> {
        for format in PICTURE_FORMATS {
            let path = self.path(picture, format);
            match fs::read(&path) {
                // A power loss can leave a file which wasn't synced without its content.
                Ok(bytes) if bytes.is_empty() => {
                    return Err(StorageError::Damaged(format!(
                        "{} is empty",
                        path.display()
                    )));
                }
                Ok(bytes) => return Ok((bytes, format)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_error("read", &path)(e)),
            }
        }
        Err(StorageError::NoSuchPicture)
    }

    /// Makes everything saved for the attempt survive a power loss.
    pub fn sync(&self) -> Result<(), StorageError> {
        sync_tree(&self.directory, self.sync_file)?;
        // The directories of the view, the session and the sessions, and the capture path.
        for directory in self.directory.ancestors().skip(1).take(4) {
            files::sync_directory(directory);
        }
        Ok(())
    }

    fn view_csv(&self) -> PathBuf {
        self.directory.join(format!("{}.csv", self.view))
    }

    pub fn save_view_csv(&self, detections: &[Detection]) -> Result<(), StorageError> {
        let path = self.view_csv();
        create_parent(&path)?;
        let mut content = Vec::new();
        write_view(&mut content, detections)
            .map_err(|e| io_error("write", &path)(io::Error::other(e)))?;
        files::write_atomically(&path, &content, Durability::PowerLoss)
            .map_err(io_error("write", &path))
    }

    /// The view CSV of a completed attempt, as bytes and parsed. It has a row for every light.
    pub fn load_view_csv(
        &self,
        light_count: usize,
    ) -> Result<(Vec<u8>, Vec<Detection>), StorageError> {
        let path = self.view_csv();
        let damaged =
            |reason: String| StorageError::Damaged(format!("the {} view CSV: {reason}", self.view));
        let content = match fs::read(&path) {
            Ok(content) => content,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(damaged("it is missing".into()));
            }
            Err(e) => return Err(io_error("read", &path)(e)),
        };
        let detections = read_view(content.as_slice()).map_err(|e| damaged(e.to_string()))?;
        if detections.len() != light_count {
            return Err(damaged(format!(
                "it has {} rows instead of {light_count}",
                detections.len()
            )));
        }
        Ok((content, detections))
    }
}

fn create_parent(path: &Path) -> Result<(), StorageError> {
    match path.parent() {
        Some(parent) => fs::create_dir_all(parent).map_err(io_error("create", parent)),
        None => Ok(()),
    }
}

/// Syncs every file in a directory, and the directories.
fn sync_tree(directory: &Path, sync_file: fn(&Path) -> io::Result<()>) -> Result<(), StorageError> {
    for entry in fs::read_dir(directory).map_err(io_error("read", directory))? {
        let entry = entry.map_err(io_error("read", directory))?;
        let path = entry.path();
        let kind = entry.file_type().map_err(io_error("read", &path))?;
        if kind.is_dir() {
            sync_tree(&path, sync_file)?;
        } else if kind.is_file() {
            sync_file(&path).map_err(io_error("sync", &path))?;
        }
    }
    files::sync_directory(directory);
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Storage {
    sessions: PathBuf,
    /// Writes `session.json`. Tests make it fail.
    write_session: fn(&Path, &[u8]) -> io::Result<()>,
    /// Syncs one file. Tests watch it and make it fail.
    sync_file: fn(&Path) -> io::Result<()>,
}

impl Storage {
    pub fn new(capture_path: &Path) -> Self {
        Self {
            sessions: capture_path.join("sessions"),
            write_session: |path, content| {
                files::write_atomically(path, content, Durability::PowerLoss)
            },
            sync_file: |path| fs::File::open(path)?.sync_all(),
        }
    }

    pub fn session_directory(&self, id: &SessionId) -> PathBuf {
        self.sessions.join(id.as_str())
    }

    /// Free disk space available to unprivileged users on the filesystem storing captures.
    pub fn available_space_bytes(&self) -> Option<u64> {
        available_space_on(&self.sessions)
    }

    /// Whether there is a session with this ID. An error if that can't be found out, which
    /// doesn't mean that there is none.
    pub fn exists(&self, id: &SessionId) -> Result<bool, StorageError> {
        let directory = self.session_directory(id);
        match fs::metadata(&directory) {
            Ok(metadata) => Ok(metadata.is_dir()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(io_error("access", &directory)(e)),
        }
    }

    pub fn attempt(&self, id: &SessionId, view: CaptureView, number: u32) -> AttemptFiles {
        AttemptFiles {
            directory: self
                .session_directory(id)
                .join(view.name())
                .join(format!("attempt-{number}")),
            view,
            sync_file: self.sync_file,
        }
    }

    /// A number for a new attempt of a view, which no earlier one has used, so that no picture is
    /// ever overwritten by a redo.
    pub fn new_attempt_number(
        &self,
        session: &Session,
        id: &SessionId,
        view: CaptureView,
    ) -> Result<u32, StorageError> {
        let mut number = session.latest(view).map_or(0, |attempt| attempt.number) + 1;
        // A directory can exist without being recorded, if saving the session failed.
        loop {
            let directory = self.attempt(id, view, number).directory;
            if !directory
                .try_exists()
                .map_err(io_error("access", &directory))?
            {
                return Ok(number);
            }
            number += 1;
        }
    }

    /// Creates a new session.
    pub fn create(
        &self,
        kind: CaptureKind,
        light_count: usize,
        debug_images: bool,
    ) -> Result<(SessionId, Session), StorageError> {
        fs::create_dir_all(&self.sessions).map_err(io_error("create", &self.sessions))?;
        let timestamp = files::timestamp();
        let mut name = timestamp.clone();
        let mut number = 1;
        let (id, directory) = loop {
            let id = SessionId::parse(&name).expect("time stamps are valid IDs");
            let directory = self.session_directory(&id);
            match fs::create_dir(&directory) {
                Ok(()) => break (id, directory),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && number < 100 => {
                    number += 1;
                    name = format!("{timestamp}-{number}");
                }
                Err(e) => return Err(io_error("create", &directory)(e)),
            }
        };
        let session = Session {
            version: FORMAT_VERSION,
            id: id.as_str().to_owned(),
            kind,
            light_count,
            debug_images,
            created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            current_view: None,
            views: BTreeMap::new(),
        };
        if let Err(e) = self.save(&id, &session) {
            let _ = fs::remove_dir_all(&directory);
            return Err(e);
        }
        Ok((id, session))
    }

    /// The IDs of all sessions, oldest first.
    pub fn ids(&self) -> Result<Vec<SessionId>, StorageError> {
        let entries = match fs::read_dir(&self.sessions) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_error("read", &self.sessions)(e)),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry.map_err(io_error("read", &self.sessions))?;
            if let Some(id) = entry.file_name().to_str().and_then(SessionId::parse)
                // One which can't be accessed is listed too, with its problem.
                && self.exists(&id).unwrap_or(true)
            {
                ids.push(id);
            }
        }
        ids.sort();
        Ok(ids)
    }

    pub fn load(&self, id: &SessionId) -> Result<Session, StorageError> {
        let path = self.session_directory(id).join(SESSION_FILE);
        let content = match fs::read(&path) {
            Ok(content) => content,
            Err(_) if !self.exists(id)? => return Err(StorageError::NoSuchSession),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(StorageError::Damaged(format!("{SESSION_FILE} is missing")));
            }
            Err(e) => return Err(io_error("read", &path)(e)),
        };
        let damaged = |reason: String| StorageError::Damaged(format!("{SESSION_FILE}: {reason}"));
        let session: Session =
            serde_json::from_slice(&content).map_err(|e| damaged(e.to_string()))?;
        session.validate(id).map_err(damaged)?;
        Ok(session)
    }

    pub fn save(&self, id: &SessionId, session: &Session) -> Result<(), StorageError> {
        let path = self.session_directory(id).join(SESSION_FILE);
        let content = serde_json::to_vec(session)
            .map_err(|e| io_error("write", &path)(io::Error::other(e)))?;
        (self.write_session)(&path, &content).map_err(io_error("write", &path))
    }

    /// Removes a session with everything in it.
    pub fn delete(&self, id: &SessionId) -> Result<(), StorageError> {
        let directory = self.session_directory(id);
        fs::remove_dir_all(&directory).map_err(io_error("delete", &directory))
    }

    /// The total size of the files of a session, as far as they can be read.
    pub fn size(&self, id: &SessionId) -> u64 {
        directory_size(&self.session_directory(id))
    }
}

fn directory_size(directory: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(directory) else {
        return 0;
    };
    entries
        .flatten()
        // Doesn't follow symbolic links.
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .map(|(path, metadata)| {
            if metadata.is_dir() {
                directory_size(&path)
            } else {
                metadata.len()
            }
        })
        .sum()
}

#[cfg(unix)]
fn available_space_on(path: &Path) -> Option<u64> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    let target = path
        .ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.exists())
        .unwrap_or_else(|| Path::new("."));
    let c_path = CString::new(target.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c_path` is a valid NUL-terminated path and `stat` points to valid writable memory.
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: `statvfs` returned 0, so `stat` is initialized.
    let stat = unsafe { stat.assume_init() };
    let block_size = if stat.f_frsize > 0 {
        stat.f_frsize
    } else {
        stat.f_bsize
    };
    #[allow(clippy::unnecessary_cast)]
    (stat.f_bavail as u64).checked_mul(block_size as u64)
}

#[cfg(not(unix))]
fn available_space_on(_path: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, io::Cursor, sync::atomic::AtomicUsize, sync::atomic::Ordering};

    use image::{ImageFormat, RgbImage};
    use rustmas_light_detection::NOT_DETECTED;

    use super::{super::protocol, *};

    /// A fresh capture path which is removed when dropped.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "rustmas-storage-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Checks that `write` replaces the file at `path` in one step: another name of the old file
    /// still has the old content afterwards, as the file hasn't been written to.
    fn assert_replaced(path: &Path, write: impl FnOnce()) {
        let before = fs::read(path).unwrap();
        let old = path.with_extension("old");
        fs::hard_link(path, &old).unwrap();
        write();
        assert_ne!(fs::read(path).unwrap(), before);
        assert_eq!(fs::read(&old).unwrap(), before);
        fs::remove_file(old).unwrap();
    }

    #[test]
    fn the_session_file_is_replaced_in_one_step() {
        let dir = TestDir::new();
        let storage = Storage::new(&dir.0);
        let (id, mut session) = storage.create(CaptureKind::TwoD, 2, false).unwrap();

        assert_replaced(&storage.session_directory(&id).join(SESSION_FILE), || {
            session.light_count = 3;
            storage.save(&id, &session).unwrap();
        });
    }

    #[test]
    fn a_view_csv_is_replaced_in_one_step() {
        let dir = TestDir::new();
        let storage = Storage::new(&dir.0);
        let (id, _) = storage.create(CaptureKind::TwoD, 2, false).unwrap();
        let files = storage.attempt(&id, CaptureView::Front, 1);
        files.save_view_csv(&[NOT_DETECTED; 2]).unwrap();

        assert_replaced(&files.view_csv(), || {
            files.save_view_csv(&[NOT_DETECTED; 3]).unwrap();
        });
    }

    #[test]
    fn a_session_which_cannot_be_saved_is_not_created() {
        let dir = TestDir::new();
        let mut storage = Storage::new(&dir.0);
        storage.write_session = |_, _| Err(io::ErrorKind::StorageFull.into());

        let result = storage.create(CaptureKind::TwoD, 2, false);

        assert!(matches!(result, Err(StorageError::Io { .. })));
        assert_eq!(fs::read_dir(&storage.sessions).unwrap().count(), 0);
    }

    thread_local! {
        static SYNCED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    }

    #[test]
    fn the_pictures_are_synced_before_a_view_is_complete() {
        let dir = TestDir::new();
        let mut storage = Storage::new(&dir.0);
        let (id, mut session) = storage.create(CaptureKind::TwoD, 1, false).unwrap();
        let view = CaptureView::Front;
        let mut attempt = Attempt::new(1);
        attempt.step = CaptureStep::Reference;
        attempt.measurements = vec![Measurement::from(&NOT_DETECTED)];
        session.views.insert(view, vec![attempt]);
        session.current_view = Some(view);
        storage.save(&id, &session).unwrap();
        let files = storage.attempt(&id, view, 1);
        let pictures = [
            Picture::Off(0),
            Picture::On(0),
            Picture::Marked(0),
            Picture::Stage(0, "3_diff"),
        ];
        for picture in pictures {
            files
                .save_picture(picture, PictureFormat::Jpeg, b"picture")
                .unwrap();
        }
        let mut reference = Cursor::new(Vec::new());
        RgbImage::new(8, 8)
            .write_to(&mut reference, ImageFormat::Png)
            .unwrap();
        let accept = |storage: &Storage| {
            let session = storage.load(&id).unwrap();
            protocol::accept_reference(storage, &id, session, view, reference.get_ref())
        };

        storage.sync_file = |_| Err(io::ErrorKind::StorageFull.into());
        assert!(accept(&storage).is_err());
        let step = storage.load(&id).unwrap().latest(view).unwrap().step;
        assert_eq!(step, CaptureStep::Reference);

        storage.sync_file = |path| {
            SYNCED.with_borrow_mut(|synced| synced.push(path.to_owned()));
            Ok(())
        };
        accept(&storage).unwrap();
        SYNCED.with_borrow(|synced| {
            for picture in pictures {
                let path = files.path(picture, PictureFormat::Jpeg);
                assert!(synced.contains(&path), "{path:?}: {synced:?}");
            }
            for path in [
                files.path(Picture::ReferenceRaw, PictureFormat::Png),
                files.path(Picture::Reference, PictureFormat::Jpeg),
            ] {
                assert!(synced.contains(&path), "{path:?}: {synced:?}");
            }
        });
    }

    #[test]
    fn a_session_which_cannot_be_accessed_is_not_reported_as_missing() {
        let dir = TestDir::new();
        let storage = Storage::new(&dir.0);
        fs::create_dir_all(&storage.sessions).unwrap();
        let id = SessionId::parse("1").unwrap();
        assert!(!storage.exists(&id).unwrap());
        fs::write(storage.session_directory(&id), "a file").unwrap();
        assert!(!storage.exists(&id).unwrap());
        fs::remove_file(storage.session_directory(&id)).unwrap();

        // A link to itself can't be followed, whoever runs the tests.
        std::os::unix::fs::symlink("1", storage.session_directory(&id)).unwrap();

        assert!(matches!(storage.exists(&id), Err(StorageError::Io { .. })));
        assert!(matches!(storage.load(&id), Err(StorageError::Io { .. })));
        assert_eq!(storage.ids().unwrap(), [id]);
    }

    #[test]
    fn session_ids_cannot_point_elsewhere() {
        for id in ["20261204-153000-123", "20261204-153000-123-2", "0"] {
            assert!(SessionId::parse(id).is_some(), "{id:?} should be valid");
        }
        for id in [
            "",
            ".",
            "..",
            "-1",
            "1/..",
            "1/../2",
            "../1",
            "1\\2",
            "1.2",
            "1 ",
            "1\0",
            "abc",
            "１",
            "11111111111111111111111111111111111111111",
        ] {
            assert!(SessionId::parse(id).is_none(), "{id:?} should be invalid");
        }
    }
}
