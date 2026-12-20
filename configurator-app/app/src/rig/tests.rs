//! The rig against a stand-in for the web view, in simulated time.

use std::sync::{Arc, Mutex};

use rustmas_capture_driver::CameraInfo;
use rustmas_configurator_app_bridge::Outcome;
use tokio::sync::mpsc;
use webapi_model::capture::{CaptureKind, CaptureView};

use super::*;

struct Channel(mpsc::UnboundedSender<CaptureMessage>);

impl Messages for Channel {
    fn send(&self, message: CaptureMessage) -> Result<(), String> {
        self.0.send(message).map_err(|e| e.to_string())
    }
}

#[derive(Clone, Default)]
struct FakeDevice(Arc<Mutex<Vec<String>>>);

impl Device for FakeDevice {
    fn keep_screen_on(&self, on: bool) {
        self.0.lock().unwrap().push(format!("awake {on}"));
    }

    fn lock_orientation(&self, lock: bool) {
        self.0.lock().unwrap().push(format!("lock {lock}"));
    }
}

struct Setup {
    rig: AppRig<Channel, FakeDevice>,
    web_view: mpsc::UnboundedReceiver<CaptureMessage>,
    pending: Arc<Pending>,
    device: FakeDevice,
}

fn setup() -> Setup {
    let (sender, web_view) = mpsc::unbounded_channel();
    let pending = Arc::new(Pending::default());
    let device = FakeDevice::default();
    Setup {
        rig: AppRig::new(
            Channel(sender),
            pending.clone(),
            device.clone(),
            None,
            Translator::default(),
        ),
        web_view,
        pending,
        device,
    }
}

/// A JPEG header of this size, which is all the core looks at.
fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 8];
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9]);
    bytes
}

async fn request_of(web_view: &mut mpsc::UnboundedReceiver<CaptureMessage>) -> (u64, Request) {
    loop {
        match web_view.recv().await.expect("the rig is alive") {
            CaptureMessage::Request { id, request } => return (id, request),
            _ => continue,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_picture_is_asked_for_only_once_the_time_has_come() {
    let Setup {
        mut rig,
        mut web_view,
        pending,
        ..
    } = setup();
    let not_before = Instant::now() + Duration::from_millis(300);
    let asked_at = Instant::now();

    let (shot, (id, request)) = tokio::join!(rig.take_picture(not_before), async {
        let (id, request) = request_of(&mut web_view).await;
        assert!(pending.answer(
            id,
            Incoming::Picture {
                bytes: jpeg(1920, 1080),
                width: 1920,
                height: 1080,
            }
        ));
        (id, request)
    });

    assert_eq!(request, Request::TakePicture);
    assert!(id > 0);
    assert!(asked_at.elapsed() >= Duration::from_millis(300));
    assert_eq!(shot.unwrap().size, (1920, 1080));
}

#[tokio::test(start_paused = true)]
async fn a_picture_which_is_not_what_the_web_view_said_is_refused() {
    for (bytes, width, height, reason) in [
        (jpeg(1280, 720), 1920, 1080, "1280x720"),
        (b"not a jpeg".to_vec(), 1920, 1080, "not a JPEG"),
    ] {
        let Setup {
            mut rig,
            mut web_view,
            pending,
            ..
        } = setup();

        let (shot, ()) = tokio::join!(rig.take_picture(Instant::now()), async {
            let (id, _) = request_of(&mut web_view).await;
            pending.answer(
                id,
                Incoming::Picture {
                    bytes,
                    width,
                    height,
                },
            );
        });

        assert!(shot.unwrap_err().contains(reason));
    }
}

#[tokio::test(start_paused = true)]
async fn a_web_view_which_never_answers_is_given_up_on() {
    let Setup {
        mut rig,
        web_view: _web_view,
        ..
    } = setup();

    let started = Instant::now();
    let opened = rig.open_camera().await;

    assert!(opened.is_err());
    assert_eq!(started.elapsed(), WEB_VIEW_PATIENCE);
}

#[tokio::test(start_paused = true)]
async fn the_user_is_waited_for_as_long_as_it_takes() {
    let Setup {
        mut rig,
        mut web_view,
        pending,
        ..
    } = setup();

    let (answer, ()) = tokio::join!(
        rig.ask(Question::Confirm(
            rustmas_capture_driver::Problem::ViewKeepsBeingReplaced
        )),
        async {
            let (id, _) = request_of(&mut web_view).await;
            tokio::time::sleep(Duration::from_secs(3600)).await;
            pending.answer(id, Incoming::Reply(Reply::Answer(Answer::Skip)));
        }
    );

    assert_eq!(answer, Ok(Answer::Skip));
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_request_is_forgotten() {
    let Setup {
        mut rig,
        mut web_view,
        pending,
        ..
    } = setup();

    {
        let aim = Aim {
            view: CaptureView::Front,
            kind: CaptureKind::TwoD,
            reason: rustmas_capture_driver::AimReason::Position,
        };
        let waiting = rig.aim(aim);
        let _ = tokio::time::timeout(Duration::from_secs(1), waiting).await;
    }
    let (id, _) = request_of(&mut web_view).await;

    assert!(!pending.answer(id, Incoming::Reply(Reply::Aimed(Ok(())))));
}

#[tokio::test(start_paused = true)]
async fn the_screen_is_kept_on_and_the_orientation_locked_for_the_views() {
    let Setup {
        mut rig,
        mut web_view,
        device,
        ..
    } = setup();

    rig.report(Event::ViewStarted {
        view: CaptureView::Front,
        attempt: 1,
    });
    rig.report(Event::ViewComplete {
        view: CaptureView::Front,
        detected: Some(1),
        light_count: 1,
        skipped: 0,
    });
    rig.finish(Outcome::Complete {
        session: "1".to_owned(),
    });

    assert_eq!(
        *device.0.lock().unwrap(),
        [
            "awake true",
            "lock true",
            "lock false",
            "lock false",
            "awake false"
        ]
    );
    let mut messages = Vec::new();
    while let Ok(message) = web_view.try_recv() {
        messages.push(message);
    }
    assert!(matches!(
        messages.last(),
        Some(CaptureMessage::Finished(Outcome::Complete { .. }))
    ));
    assert_eq!(messages.len(), 3);
}

type NativeShot = Result<(Vec<u8>, u32, u32), String>;

/// A native camera which says what it was asked.
#[derive(Default)]
struct FakeNative {
    log: Mutex<Vec<&'static str>>,
    shot: Mutex<Option<NativeShot>>,
}

impl NativeCamera for FakeNative {
    fn open(&self) -> Result<CameraInfo, String> {
        self.log.lock().unwrap().push("open");
        Ok(CameraInfo {
            description: "native".to_owned(),
            size: (1280, 720),
        })
    }

    fn take(&self) -> Result<(Vec<u8>, u32, u32), String> {
        self.log.lock().unwrap().push("take");
        self.shot.lock().unwrap().take().expect("a shot was set")
    }

    fn close(&self) {
        self.log.lock().unwrap().push("close");
    }
}

fn native_setup(native: Arc<FakeNative>) -> Setup {
    let (sender, web_view) = mpsc::unbounded_channel();
    let pending = Arc::new(Pending::default());
    let device = FakeDevice::default();
    Setup {
        rig: AppRig::new(
            Channel(sender),
            pending.clone(),
            device.clone(),
            Some(native),
            Translator::default(),
        ),
        web_view,
        pending,
        device,
    }
}

#[tokio::test(start_paused = true)]
async fn the_native_camera_needs_no_web_view_and_its_pictures_are_checked() {
    let native = Arc::new(FakeNative::default());
    let Setup {
        mut rig,
        mut web_view,
        ..
    } = native_setup(native.clone());

    let info = rig.open_camera().await.unwrap();
    assert_eq!(info.description, "native");

    *native.shot.lock().unwrap() = Some(Ok((jpeg(1280, 720), 1280, 720)));
    let shot = rig.take_picture(Instant::now()).await.unwrap();
    assert_eq!(shot.size, (1280, 720));

    // What it says about a picture is checked like what the web view says.
    *native.shot.lock().unwrap() = Some(Ok((jpeg(640, 480), 1280, 720)));
    assert!(
        rig.take_picture(Instant::now())
            .await
            .unwrap_err()
            .contains("640x480")
    );
    *native.shot.lock().unwrap() = Some(Err("no frame".to_owned()));
    assert_eq!(
        rig.take_picture(Instant::now()).await.unwrap_err(),
        "no frame"
    );

    assert_eq!(
        web_view.try_recv().ok(),
        Some(CaptureMessage::CameraSize {
            width: 1280,
            height: 720,
        })
    );
    assert!(web_view.try_recv().is_err(), "the web view was not asked");
    assert_eq!(
        *native.log.lock().unwrap(),
        ["open", "take", "take", "take"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_native_picture_waits_for_the_moment_asked_for() {
    let native = Arc::new(FakeNative::default());
    *native.shot.lock().unwrap() = Some(Ok((jpeg(10, 10), 10, 10)));
    let Setup { mut rig, .. } = native_setup(native);
    let started = Instant::now();

    rig.take_picture(started + Duration::from_millis(300))
        .await
        .unwrap();

    assert!(started.elapsed() >= Duration::from_millis(300));
}

#[tokio::test(start_paused = true)]
async fn the_native_camera_is_closed_when_the_capture_ends() {
    let native = Arc::new(FakeNative::default());
    let Setup { rig, .. } = native_setup(native.clone());

    rig.finish(Outcome::Stopped { session: None });

    assert_eq!(*native.log.lock().unwrap(), ["close"]);
}
