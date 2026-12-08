//! Historical captures made with the old configurator, which are private pictures and therefore
//! not part of the repository. Their directory is named by an environment variable; nothing is
//! ever written there.
//!
//! ```text
//! <directory>/<timestamp>/img/off/000.jpg  img/on/000.jpg  reference.jpg  <view>.csv
//! <directory>/reference-opencv4/lights.csv  lights-with-hand-edits.csv
//!     lights-from-original-csvs.csv  views/<view>.csv  views-with-hand-edits/<view>.csv
//! ```
//!
//! Every view has a directory of its own, found by its view CSV. `reference-opencv4` holds what
//! the old code computes from the saved pictures, without and with the detections which the owner
//! had rejected by hand.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use rustmas_light_detection::{Detection, read_coordinates, read_view};

pub const DIRECTORY_VARIABLE: &str = "LIGHT_CAPTURES_DIR";
const REFERENCE: &str = "reference-opencv4";

pub struct Captures(PathBuf);

impl Captures {
    /// `None` if the variable isn't set. Panics if it doesn't name a directory of captures.
    pub fn from_environment() -> Option<Self> {
        let directory = PathBuf::from(env::var_os(DIRECTORY_VARIABLE)?);
        assert!(
            directory.join(REFERENCE).is_dir(),
            "{DIRECTORY_VARIABLE} is {directory:?}, which has no {REFERENCE} directory. Use an \
             absolute path: relative ones start in webapi/"
        );
        Some(Self(directory))
    }

    /// The directory with the pictures and the original view CSV of a view.
    pub fn view(&self, view: &str) -> PathBuf {
        let csv = format!("{view}.csv");
        let mut found: Vec<PathBuf> = fs::read_dir(&self.0)
            .unwrap_or_else(|e| panic!("cannot read {:?}: {e}", self.0))
            .map(|entry| entry.unwrap().path())
            .filter(|path| !path.ends_with(REFERENCE) && path.join(&csv).is_file())
            .collect();
        assert_eq!(
            found.len(),
            1,
            "one directory in {:?} should have a {csv}: {found:?}",
            self.0
        );
        found.remove(0)
    }

    /// Positions in the reference folder.
    pub fn reference_positions(&self, file: &str) -> Vec<(f64, f64, f64)> {
        let path = self.0.join(REFERENCE).join(file);
        // Without the error, which can quote a row.
        read_coordinates(read(&path).as_slice())
            .unwrap_or_else(|_| panic!("{path:?} isn't a valid points file"))
    }

    /// A view CSV in the reference folder, from `views` or `views-with-hand-edits`.
    pub fn reference_view(&self, folder: &str, view: &str) -> Vec<Detection> {
        view_file(&self.0.join(REFERENCE).join(folder), view)
    }
}

pub fn view_file(directory: &Path, view: &str) -> Vec<Detection> {
    let path = directory.join(format!("{view}.csv"));
    parse_view(&read(&path), &format!("{path:?}"))
}

/// The rows of a view CSV. A failure doesn't quote any of them.
pub fn parse_view(csv: &[u8], what: &str) -> Vec<Detection> {
    read_view(csv).unwrap_or_else(|_| panic!("{what} isn't a valid view CSV"))
}

pub fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("cannot read {path:?}: {e}"))
}

/// The off or on picture of a light.
pub fn light_picture(directory: &Path, picture: &str, index: usize) -> Vec<u8> {
    read(&directory.join(format!("img/{picture}/{index:03}.jpg")))
}
