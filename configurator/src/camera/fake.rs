//! A stand-in for a camera, for tests: a script of how long grabs take and whether they work.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use opencv::core::{CV_8UC3, Scalar};

use super::*;

/// The height of the frames. Their width is the number of the grab they come from, from 1.
const HEIGHT: i32 = 8;

/// One grab: how long it takes and whether there is a frame.
pub type Step = (Duration, bool);

/// A grab which waits for the next frame, 25 ms away.
pub const WAITS: Step = (Duration::from_millis(25), true);
/// A grab which takes a frame out of a buffer.
pub const BUFFERED: Step = (Duration::ZERO, true);
/// A grab which gives nothing.
pub const FAILS: Step = (Duration::ZERO, false);

/// When each grab has started.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<Instant>>>);

impl Log {
    /// The start of the grab which gave a frame.
    pub fn grabbed_at(&self, frame_width: i32) -> Instant {
        self.0.lock().unwrap()[frame_width as usize - 1]
    }

    pub fn grabs(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

pub struct Script {
    /// The first grabs.
    pub first: VecDeque<Step>,
    /// All grabs after those.
    pub then: Step,
    /// Why frames cannot be retrieved, if they cannot.
    pub broken: Option<&'static str>,
}

impl Script {
    pub fn new(first: impl IntoIterator<Item = Step>, then: Step) -> Self {
        Self {
            first: first.into_iter().collect(),
            then,
            broken: None,
        }
    }
}

struct Fake {
    script: Script,
    log: Log,
}

impl Grab for Fake {
    fn grab(&mut self) -> bool {
        self.log.0.lock().unwrap().push(Instant::now());
        let (takes, works) = self.script.first.pop_front().unwrap_or(self.script.then);
        thread::sleep(takes);
        works
    }

    fn retrieve(&mut self) -> Result<Mat, String> {
        if let Some(reason) = self.script.broken {
            return Err(reason.to_owned());
        }
        let width = self.log.grabs() as i32;
        Mat::new_rows_cols_with_default(HEIGHT, width, CV_8UC3, Scalar::all(0.0))
            .map_err(|e| e.to_string())
    }
}

/// Short times, so that tests needn't wait for long.
pub(super) fn quick() -> Timing {
    Timing {
        warm_up: Duration::ZERO,
        waiting_for_a_live_frame: Duration::from_millis(600),
        failing_for: Duration::from_millis(300),
        stuck_after: Duration::from_secs(5),
    }
}

pub(super) async fn camera(script: Script, kind: Kind, timing: Timing) -> (Camera, Log) {
    let log = Log::default();
    let fake = Fake {
        script,
        log: log.clone(),
    };
    let camera = Camera::start(move || Ok(fake), kind, timing).await.unwrap();
    (camera, log)
}

/// A camera which is in order.
pub async fn live() -> (Camera, Log) {
    camera(Script::new([], WAITS), Kind::Live, quick()).await
}
