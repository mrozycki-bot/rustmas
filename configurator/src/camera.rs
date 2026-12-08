//! The camera and the preview window, which is what OpenCV is used for.
//!
//! A thread of its own keeps grabbing frames from the camera, so that none pile up in buffers, and
//! hands out one when asked. The blocking calls of OpenCV thus never hold up the async runtime.
//!
//! A frame to be uploaded must have been taken after the lights were set. Cameras and streams say
//! nothing about that, but a grab which has to wait gets a frame which has just arrived, while one
//! which takes a frame out of a buffer returns at once. For this, grabbing must not decode: the
//! FFmpeg backend of OpenCV does, which makes grabbing a buffered frame take as long as waiting
//! for one. MJPEG streams are therefore read undecoded, and other streams are refused.

use std::{
    path::Path,
    sync::mpsc::{self, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use opencv::{
    core::{Mat, Size, Vector},
    highgui, imgcodecs, imgproc,
    prelude::{MatTraitConst, MatTraitConstManual, VectorToVec},
    videoio::{self, VideoCapture, VideoCaptureTrait, VideoCaptureTraitConst},
};
use tokio::sync::oneshot;

/// Longer pictures are scaled down before they are uploaded.
pub const MAX_LONG_EDGE: i32 = 1920;
const JPEG_QUALITY: i32 = 95;

/// A grab which takes less than this has not waited for the camera: the frame was in a buffer. It
/// lies between the time that takes and the time between two frames of a camera.
const WAITING_GRAB: Duration = Duration::from_millis(15);
/// A grab quicker than this is followed by a pause, so that sources which never block don't keep a
/// processor busy.
const INSTANT_GRAB: Duration = Duration::from_millis(2);
/// How far from its end the marker which ends a JPEG picture may be.
const JPEG_TRAILER: usize = 1024;

#[derive(Debug, Clone, Copy)]
struct Timing {
    /// For how long after opening no picture is taken, as a camera may still be adjusting itself.
    warm_up: Duration,
    /// After this long without a grab which had to wait, a video file gives its next frame, and
    /// a camera or stream has failed.
    waiting_for_a_live_frame: Duration,
    /// How long grabbing has to fail before a request for a picture fails.
    failing_for: Duration,
    /// How long to wait for a picture before the camera is taken to be stuck.
    stuck_after: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            warm_up: Duration::from_secs(1),
            waiting_for_a_live_frame: Duration::from_secs(3),
            failing_for: Duration::from_secs(2),
            stuck_after: Duration::from_secs(10),
        }
    }
}

/// Where pictures come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A camera of this computer.
    Index(i32),
    /// A video file or the URL of a stream.
    Path(String),
}

/// How a source delivers its frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// As they are taken: a camera or a stream.
    Live,
    /// As fast as they are asked for: a video file.
    File,
}

impl Source {
    pub fn parse(camera: Option<&str>) -> Self {
        match camera {
            None => Source::Index(0),
            Some(camera) => camera
                .parse()
                .map(Source::Index)
                .unwrap_or_else(|_| Source::Path(camera.to_owned())),
        }
    }

    /// Whether this is the address of something on the network.
    fn is_url(&self) -> bool {
        matches!(self, Source::Path(path) if path.contains("://") && !path.starts_with("file:"))
    }

    /// Anything which isn't clearly a video file counts as live, which is the careful choice.
    fn kind(&self) -> Kind {
        match self {
            Source::Path(path)
                if !self.is_url() && (path.starts_with("file:") || Path::new(path).is_file()) =>
            {
                Kind::File
            }
            _ => Kind::Live,
        }
    }
}

/// What the camera thread gets frames from.
trait Grab: Send + 'static {
    /// Takes a frame which is waiting, or waits for the next one. Whether there is one.
    fn grab(&mut self) -> bool;
    /// The frame which has just been grabbed.
    fn retrieve(&mut self) -> Result<Mat, String>;
}

/// A camera, stream or video file, as OpenCV reads it.
struct Video {
    capture: VideoCapture,
    /// Whether the frames are JPEG pictures which are still to be decoded.
    undecoded: bool,
}

impl Video {
    fn open(source: &Source) -> Result<Self, String> {
        let capture = match source {
            Source::Index(index) => VideoCapture::new(*index, videoio::CAP_ANY),
            Source::Path(path) => {
                let backend = if source.is_url() {
                    videoio::CAP_FFMPEG
                } else {
                    videoio::CAP_ANY
                };
                VideoCapture::from_file(path, backend)
            }
        };
        let mut capture = capture.map_err(|e| format!("cannot open the camera: {e}"))?;
        // Not every kind of source supports this.
        let _ = capture.set(videoio::CAP_PROP_BUFFERSIZE, 1.0);
        if !capture.is_opened().unwrap_or(false) {
            return Err("cannot open the camera".to_owned());
        }
        // The FFmpeg backend decodes while grabbing.
        let undecoded = matches!(source, Source::Path(_))
            && source.kind() == Kind::Live
            && (source.is_url()
                || capture
                    .get_backend_name()
                    .is_ok_and(|name| name == "FFMPEG"));
        if undecoded {
            read_undecoded(&mut capture)?;
        }
        Ok(Self { capture, undecoded })
    }
}

/// Has an MJPEG stream deliver its pictures as they arrive.
fn read_undecoded(capture: &mut VideoCapture) -> Result<(), String> {
    let codec = codec_name(capture.get(videoio::CAP_PROP_FOURCC).unwrap_or(0.0));
    if !names_mjpeg(&codec) {
        return Err(format!(
            "the stream is not MJPEG (its codec is {codec}). Pictures of other streams can be \
             delayed in a way which cannot be noticed, which would put lights in wrong places. \
             Use the MJPEG address of the camera application, or a camera of this computer (-c \
             with its index)"
        ));
    }
    if !capture.set(videoio::CAP_PROP_FORMAT, -1.0).unwrap_or(false) {
        return Err(
            "this OpenCV cannot read the stream without decoding it, which is needed to tell new \
             pictures from delayed ones. Use a camera of this computer (-c with its index)"
                .to_owned(),
        );
    }
    Ok(())
}

/// Whether OpenCV names MJPEG with these characters.
///
/// For a stream without a codec tag, as received over HTTP, OpenCV 4.6 gives the first four letters
/// of FFmpeg's name of the codec: `mjpe` for `mjpeg`. Later versions give `MJPG`. FFmpeg's `mjpegb`
/// begins with the same letters, but its packets are not JPEG pictures, so [`decode_jpeg`] refuses
/// every one of them.
fn names_mjpeg(codec: &str) -> bool {
    codec.eq_ignore_ascii_case("MJPG") || codec == "mjpe"
}

/// The four characters which name a codec.
fn codec_name(fourcc: f64) -> String {
    let bytes = (fourcc as i64 as u32).to_le_bytes();
    if fourcc > 0.0 && bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
        String::from_utf8_lossy(&bytes).trim().to_owned()
    } else {
        "unknown".to_owned()
    }
}

impl Grab for Video {
    fn grab(&mut self) -> bool {
        self.capture.grab().unwrap_or(false)
    }

    fn retrieve(&mut self) -> Result<Mat, String> {
        let mut frame = Mat::default();
        match self.capture.retrieve(&mut frame, 0) {
            Ok(true) if frame.cols() > 0 && frame.rows() > 0 => {}
            Ok(_) => return Err("the camera delivered an empty frame".to_owned()),
            Err(e) => return Err(format!("cannot read a frame from the camera: {e}")),
        }
        if self.undecoded {
            decode_jpeg(&frame)
        } else {
            Ok(frame)
        }
    }
}

/// Decodes a picture of a stream which is read undecoded.
fn decode_jpeg(packet: &Mat) -> Result<Mat, String> {
    let broken = || "the camera delivered a broken picture".to_owned();
    if !packet.data_bytes().is_ok_and(is_whole_jpeg) {
        return Err(broken());
    }
    match imgcodecs::imdecode(packet, imgcodecs::IMREAD_COLOR) {
        Ok(frame) if frame.cols() > 0 && frame.rows() > 0 => Ok(frame),
        _ => Err(broken()),
    }
}

/// Whether `bytes` start and end like a JPEG picture. One which has been cut off on the way
/// doesn't, while decoders fill in what is missing without complaint.
fn is_whole_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8])
        && bytes[bytes.len().saturating_sub(JPEG_TRAILER)..]
            .windows(2)
            .any(|pair| pair == [0xff, 0xd9])
}

/// What to do with the frame of a successful grab, when a new one is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// Wait for another one.
    Wait,
    Take,
    /// No new frame can be told from an old one.
    GiveUp,
}

/// Decides which grabbed frame is one the camera has delivered after a certain moment.
struct Freshness {
    not_before: Instant,
    /// Whether a frame has been grabbed since then.
    seen: bool,
}

impl Freshness {
    fn new(not_before: Instant) -> Self {
        Self {
            not_before,
            seen: false,
        }
    }

    fn judge(
        &mut self,
        grab_started: Instant,
        took: Duration,
        kind: Kind,
        timing: &Timing,
    ) -> Verdict {
        if grab_started < self.not_before {
            return Verdict::Wait;
        }
        // The first one may have been waiting in the camera since before.
        if !std::mem::replace(&mut self.seen, true) {
            return Verdict::Wait;
        }
        // Of the others, one the grab had to wait for has certainly just arrived.
        if took >= WAITING_GRAB {
            Verdict::Take
        } else if grab_started - self.not_before < timing.waiting_for_a_live_frame {
            Verdict::Wait
        } else if kind == Kind::File {
            Verdict::Take
        } else {
            Verdict::GiveUp
        }
    }
}

enum Wanted {
    /// A frame delivered after a certain moment.
    Fresh(Freshness),
    /// Whatever comes next, for the preview.
    Any(Instant),
}

impl Wanted {
    fn not_before(&self) -> Instant {
        match self {
            Wanted::Fresh(freshness) => freshness.not_before,
            Wanted::Any(asked) => *asked,
        }
    }

    fn judge(
        &mut self,
        grab_started: Instant,
        took: Duration,
        kind: Kind,
        timing: &Timing,
    ) -> Verdict {
        match self {
            Wanted::Fresh(freshness) => freshness.judge(grab_started, took, kind, timing),
            Wanted::Any(_) => Verdict::Take,
        }
    }
}

struct Request {
    wanted: Wanted,
    reply: oneshot::Sender<Result<Mat, String>>,
}

pub struct Camera {
    requests: Option<mpsc::Sender<Request>>,
    /// Tells when the grabber has let go of the camera.
    stopped: mpsc::Receiver<()>,
    /// Until then the camera is warming up.
    ready_from: Instant,
    timing: Timing,
}

impl Camera {
    /// Opens a camera. Should be called on the main thread: macOS can only ask for permission to
    /// use a camera there. A camera of this computer is therefore opened before this returns
    /// control; anything else is opened on the camera thread, as it can take long to answer and
    /// must not keep Ctrl-C waiting.
    pub async fn open(source: &Source) -> Result<Self, String> {
        let kind = source.kind();
        let timing = Timing::default();
        match source {
            Source::Index(_) => {
                let video = Video::open(source)?;
                Self::start(move || Ok(video), kind, timing).await
            }
            Source::Path(_) => {
                let source = source.clone();
                Self::start(move || Video::open(&source), kind, timing).await
            }
        }
    }

    /// Starts the camera thread, which opens the source and then grabs from it.
    async fn start<G: Grab>(
        open: impl FnOnce() -> Result<G, String> + Send + 'static,
        kind: Kind,
        timing: Timing,
    ) -> Result<Self, String> {
        let (requests, receiver) = mpsc::channel();
        let (stopping, stopped) = mpsc::channel();
        let (opened, opening) = oneshot::channel();
        thread::Builder::new()
            .name("camera".to_owned())
            .spawn(move || {
                match open() {
                    // Not if nobody waits for it anymore.
                    Ok(source) => {
                        if opened.send(Ok(())).is_ok() {
                            grab_frames(source, kind, timing, receiver);
                        }
                    }
                    Err(reason) => {
                        let _ = opened.send(Err(reason));
                    }
                }
                let _ = stopping.send(());
            })
            .map_err(|e| format!("cannot start the camera thread: {e}"))?;
        opening
            .await
            .map_err(|_| "cannot open the camera".to_owned())??;
        Ok(Self {
            requests: Some(requests),
            stopped,
            ready_from: Instant::now() + timing.warm_up,
            timing,
        })
    }

    /// A frame which the camera has delivered after `not_before`, and after warming up.
    pub async fn fresh_frame(&self, not_before: Instant) -> Result<Mat, String> {
        let not_before = not_before.max(self.ready_from);
        self.frame(Wanted::Fresh(Freshness::new(not_before))).await
    }

    /// The next frame.
    pub async fn next_frame(&self) -> Result<Mat, String> {
        self.frame(Wanted::Any(Instant::now())).await
    }

    async fn frame(&self, wanted: Wanted) -> Result<Mat, String> {
        let stopped = || "the camera has stopped".to_owned();
        let timeout = wanted
            .not_before()
            .saturating_duration_since(Instant::now())
            + self.timing.stuck_after;
        let (reply, answer) = oneshot::channel();
        self.requests
            .as_ref()
            .ok_or_else(stopped)?
            .send(Request { wanted, reply })
            .map_err(|_| stopped())?;
        match tokio::time::timeout(timeout, answer).await {
            Ok(answer) => answer.map_err(|_| stopped())?,
            Err(_) => Err("the camera is stuck".to_owned()),
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.requests = None;
        // A camera which is stuck is left behind.
        let _ = self.stopped.recv_timeout(Duration::from_secs(2));
    }
}

/// Grabs frames until the [`Camera`] is dropped.
fn grab_frames(
    mut source: impl Grab,
    kind: Kind,
    timing: Timing,
    requests: mpsc::Receiver<Request>,
) {
    let mut waiting: Option<Request> = None;
    let mut failing_since = None;
    loop {
        match requests.try_recv() {
            // Replaces one whose caller has stopped waiting.
            Ok(request) => {
                waiting = Some(request);
                failing_since = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => break,
        }

        let started = Instant::now();
        let grabbed = source.grab();
        let took = started.elapsed();

        if let Some(mut request) = waiting.take()
            && !request.reply.is_closed()
        {
            let answer = if grabbed {
                failing_since = None;
                match request.wanted.judge(started, took, kind, &timing) {
                    Verdict::Wait => None,
                    Verdict::Take => Some(source.retrieve()),
                    Verdict::GiveUp => Some(Err(format!(
                        "no new picture could be told from a delayed one in {} seconds. The \
                         camera delivers more than about 65 pictures per second (set it to 60 or \
                         less), or pictures pile up faster than they can be read",
                        timing.waiting_for_a_live_frame.as_secs()
                    ))),
                }
            } else if started >= request.wanted.not_before()
                && failing_since.get_or_insert(started).elapsed() >= timing.failing_for
            {
                Some(Err("the camera delivers no frames".to_owned()))
            } else {
                None
            };
            match answer {
                Some(answer) => {
                    let _ = request.reply.send(answer);
                }
                None => waiting = Some(request),
            }
        }

        if !grabbed {
            thread::sleep(Duration::from_millis(20));
        } else if took < INSTANT_GRAB {
            thread::sleep(INSTANT_GRAB);
        }
    }
}

/// The size of a picture after scaling it down for uploading.
pub fn upload_size(width: i32, height: i32) -> (i32, i32) {
    let long = width.max(height);
    if long <= MAX_LONG_EDGE {
        return (width, height);
    }
    let scale = |side: i32| {
        let rounded =
            (i64::from(side) * i64::from(MAX_LONG_EDGE) + i64::from(long) / 2) / i64::from(long);
        (rounded as i32).max(1)
    };
    (scale(width), scale(height))
}

/// Scales a frame down if its long edge exceeds [`MAX_LONG_EDGE`].
pub fn downscale(frame: Mat) -> opencv::Result<Mat> {
    let (width, height) = upload_size(frame.cols(), frame.rows());
    if (width, height) == (frame.cols(), frame.rows()) {
        return Ok(frame);
    }
    let mut scaled = Mat::default();
    imgproc::resize(
        &frame,
        &mut scaled,
        Size::new(width, height),
        0.0,
        0.0,
        imgproc::INTER_AREA,
    )?;
    Ok(scaled)
}

/// A frame as it is uploaded: scaled down and as JPEG.
pub fn encode_for_upload(frame: Mat) -> Result<Vec<u8>, String> {
    let encode = || -> opencv::Result<Option<Vec<u8>>> {
        let frame = downscale(frame)?;
        let mut encoded = Vector::<u8>::new();
        let parameters =
            Vector::<i32>::from_slice(&[imgcodecs::IMWRITE_JPEG_QUALITY, JPEG_QUALITY]);
        let done = imgcodecs::imencode(".jpg", &frame, &mut encoded, &parameters)?;
        Ok(done.then(|| encoded.to_vec()))
    };
    encode()
        .map_err(|e| format!("cannot encode the picture: {e}"))?
        .ok_or_else(|| "cannot encode the picture".to_owned())
}

/// The preview window. Must only be used on the main thread.
pub struct Display {
    window_name: &'static str,
}

impl Display {
    pub fn new(window_name: &'static str) -> opencv::Result<Self> {
        highgui::named_window(window_name, highgui::WINDOW_AUTOSIZE)?;
        highgui::set_window_property(window_name, highgui::WND_PROP_TOPMOST, 1.0)?;
        Ok(Self { window_name })
    }

    pub fn show(&self, frame: &Mat) -> opencv::Result<()> {
        highgui::imshow(self.window_name, frame)
    }

    /// Lets the window handle its events, and returns whether a key was pressed in it.
    pub fn key_pressed(&self) -> opencv::Result<bool> {
        let key = highgui::wait_key(10)?;
        Ok(key > 0 && key != 255)
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        let _ = highgui::destroy_window(self.window_name);
        // Gets the window to close, see https://stackoverflow.com/a/50710994
        let _ = highgui::wait_key(1);
    }
}

#[cfg(test)]
pub mod fake;
#[cfg(test)]
mod tests;
