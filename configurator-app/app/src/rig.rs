//! The camera and the person of a capture are in the web view. The core asks it for what the
//! driver needs, and waits for the answer.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use rustmas_capture_driver::{Aim, Answer, CameraInfo, Event, Question, Rig, Shot};
use rustmas_configurator_app_bridge::{CaptureMessage, Lang, Reply, Request};
use tokio::{
    sync::oneshot,
    time::{Instant, sleep_until},
};

use crate::jpeg;

/// How long the web view has for taking a picture, opening the camera, or the like. Questions to
/// the user have no limit.
const WEB_VIEW_PATIENCE: Duration = Duration::from_secs(30);

/// What the web view sent for a request.
#[derive(Debug)]
pub enum Incoming {
    Reply(Reply),
    Picture {
        bytes: Vec<u8>,
        width: u32,
        height: u32,
    },
}

/// The requests which wait for an answer.
#[derive(Default)]
pub struct Pending {
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Incoming>>>,
}

impl Pending {
    fn open(&self) -> (u64, oneshot::Receiver<Incoming>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, receiver) = oneshot::channel();
        self.waiting
            .lock()
            .expect("nothing panics while holding the lock")
            .insert(id, sender);
        (id, receiver)
    }

    fn forget(&self, id: u64) {
        self.waiting
            .lock()
            .expect("nothing panics while holding the lock")
            .remove(&id);
    }

    /// Hands an answer to its request. `false` if nothing waits for it anymore.
    pub fn answer(&self, id: u64, incoming: Incoming) -> bool {
        let sender = self
            .waiting
            .lock()
            .expect("nothing panics while holding the lock")
            .remove(&id);
        sender.is_some_and(|sender| sender.send(incoming).is_ok())
    }
}

/// Where the messages to the web view go.
pub trait Messages: Send {
    fn send(&self, message: CaptureMessage) -> Result<(), String>;
}

impl Messages for tauri::ipc::Channel<CaptureMessage> {
    fn send(&self, message: CaptureMessage) -> Result<(), String> {
        tauri::ipc::Channel::send(self, message).map_err(|e| e.to_string())
    }
}

/// What the device does while capturing.
pub trait Device: Send {
    fn keep_screen_on(&self, on: bool);
    fn lock_orientation(&self, lock: bool);
}

/// A camera of the plugin, which needs no web view. Calls block, so they run on the blocking pool.
pub trait NativeCamera: Send + Sync + 'static {
    /// Opens (or reopens) the camera. The description says what is locked.
    fn open(&self) -> Result<CameraInfo, String>;
    /// A JPEG of the first frame captured after this call, and its size.
    fn take(&self) -> Result<(Vec<u8>, u32, u32), String>;
    fn close(&self);
}

pub struct AppRig<M, D> {
    messages: M,
    pending: std::sync::Arc<Pending>,
    device: D,
    /// Takes the pictures instead of the web view.
    native: Option<std::sync::Arc<dyn NativeCamera>>,
    lang: Lang,
}

impl<M: Messages, D: Device> AppRig<M, D> {
    pub fn new(
        messages: M,
        pending: std::sync::Arc<Pending>,
        device: D,
        native: Option<std::sync::Arc<dyn NativeCamera>>,
        lang: Lang,
    ) -> Self {
        device.keep_screen_on(true);
        Self {
            messages,
            pending,
            device,
            native,
            lang,
        }
    }

    /// Sends a request and waits for the answer, which `None` says is not coming.
    async fn request(&self, request: Request, patience: Option<Duration>) -> Option<Incoming> {
        let (id, receiver) = self.pending.open();
        if self
            .messages
            .send(CaptureMessage::Request { id, request })
            .is_err()
        {
            self.pending.forget(id);
            return None;
        }
        // Dropping this future (cancelling) forgets the request.
        let guard = Forget(&self.pending, id);
        let incoming = match patience {
            Some(patience) => tokio::time::timeout(patience, receiver)
                .await
                .ok()
                .and_then(Result::ok),
            None => receiver.await.ok(),
        };
        drop(guard);
        incoming
    }
}

struct Forget<'a>(&'a Pending, u64);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.0.forget(self.1);
    }
}

fn gone(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "the app does not answer anymore",
        Lang::Pl => "aplikacja przestała odpowiadać",
    }
}

impl<M: Messages, D: Device> Rig for AppRig<M, D> {
    async fn open_camera(&mut self) -> Result<CameraInfo, String> {
        if let Some(native) = self.native.clone() {
            return tokio::task::spawn_blocking(move || native.open())
                .await
                .map_err(|e| e.to_string())?;
        }
        match self
            .request(Request::OpenCamera, Some(WEB_VIEW_PATIENCE))
            .await
        {
            Some(Incoming::Reply(Reply::Camera(result))) => result,
            Some(Incoming::Reply(Reply::Failed(reason))) => Err(reason),
            _ => Err(gone(self.lang).to_owned()),
        }
    }

    async fn take_picture(&mut self, not_before: Instant) -> Result<Shot, String> {
        // The web view returns the first frame presented after the request arrived: so that the
        // two clocks never need to be compared, it is asked only once the time has come.
        sleep_until(not_before).await;
        if let Some(native) = self.native.clone() {
            let (bytes, width, height) = tokio::task::spawn_blocking(move || native.take())
                .await
                .map_err(|e| e.to_string())??;
            return self.shot(bytes, width, height);
        }
        match self
            .request(Request::TakePicture, Some(WEB_VIEW_PATIENCE))
            .await
        {
            Some(Incoming::Picture {
                bytes,
                width,
                height,
            }) => self.shot(bytes, width, height),
            Some(Incoming::Reply(Reply::Failed(reason))) => Err(reason),
            _ => Err(gone(self.lang).to_owned()),
        }
    }

    async fn aim(&mut self, request: Aim) -> Result<(), String> {
        match self.request(Request::Aim(request), None).await {
            Some(Incoming::Reply(Reply::Aimed(result))) => result,
            Some(Incoming::Reply(Reply::Failed(reason))) => Err(reason),
            _ => Err(gone(self.lang).to_owned()),
        }
    }

    async fn ask(&mut self, question: Question) -> Result<Answer, String> {
        match self.request(Request::Ask(question), None).await {
            Some(Incoming::Reply(Reply::Answer(answer))) => Ok(answer),
            Some(Incoming::Reply(Reply::Failed(reason))) => Err(reason),
            _ => Err(gone(self.lang).to_owned()),
        }
    }

    fn report(&mut self, event: Event) {
        match &event {
            // All pictures of a view must have the same size.
            Event::ViewStarted { .. } => self.device.lock_orientation(true),
            Event::ViewComplete { .. } => self.device.lock_orientation(false),
            _ => {}
        }
        // The web view may be gone, which the next request finds out.
        let _ = self.messages.send(CaptureMessage::Event(event));
    }
}

impl<M: Messages, D: Device> AppRig<M, D> {
    /// A picture, once its size is known to be what was said.
    fn shot(&self, bytes: Vec<u8>, width: u32, height: u32) -> Result<Shot, String> {
        let size = jpeg::size(&bytes).ok_or(match self.lang {
            Lang::En => "the picture is not a JPEG",
            Lang::Pl => "zdjęcie nie jest plikiem JPEG",
        })?;
        if size != (width, height) {
            return Err(match self.lang {
                Lang::En => format!(
                    "the picture is {}x{}, not the {width}x{height} that was said",
                    size.0, size.1
                ),
                Lang::Pl => format!(
                    "zdjęcie ma rozmiar {}x{}, a nie podane {width}x{height}",
                    size.0, size.1
                ),
            });
        }
        Ok(Shot {
            picture: bytes,
            size: (
                i32::try_from(width).map_err(|e| e.to_string())?,
                i32::try_from(height).map_err(|e| e.to_string())?,
            ),
        })
    }

    /// The capture is over: the screen and the orientation are the user's again.
    pub fn finish(&self, outcome: rustmas_configurator_app_bridge::Outcome) {
        if let Some(native) = &self.native {
            native.close();
        }
        self.device.lock_orientation(false);
        self.device.keep_screen_on(false);
        let _ = self.messages.send(CaptureMessage::Finished(outcome));
    }
}

#[cfg(test)]
mod tests;
