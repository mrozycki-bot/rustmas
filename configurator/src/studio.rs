//! The real camera, preview window and keyboard. Used on the main thread only.

use std::time::Duration;

use opencv::prelude::MatTraitConst;
use rustmas_capture_driver::{Aim, Answer, CameraInfo, Event, Level, Question, Rig, Shot};
use tokio::time::{Instant, sleep};
use url::Url;

use crate::{
    camera::{Camera, Display, Source, downscale, encode_for_upload, upload_size},
    console::{Input, Interrupt, SharedUi},
    wording,
};

/// Failures in a row after which the preview opens the camera again.
const PREVIEW_FAILURES_BEFORE_REOPENING: u32 = 3;

pub struct Studio {
    source: Source,
    camera: Option<Camera>,
    input: Input,
    ui: SharedUi,
    interrupt: Interrupt,
    /// What the words depend on.
    context: wording::Context,
}

impl Studio {
    pub fn new(source: Source, ui: SharedUi, interrupt: Interrupt, server: Url) -> Self {
        Self {
            source,
            camera: None,
            input: Input::stdin(),
            ui,
            interrupt,
            context: wording::Context {
                server,
                session: None,
            },
        }
    }

    fn camera(&self) -> Result<&Camera, String> {
        self.camera
            .as_ref()
            .ok_or_else(|| "the camera is not open".to_owned())
    }
}

impl Rig for Studio {
    async fn open_camera(&mut self) -> Result<CameraInfo, String> {
        // The old one has to let go of the device first.
        self.camera = None;
        let camera = Camera::open(&self.source).await?;
        let frame = camera.fresh_frame(std::time::Instant::now()).await?;
        self.camera = Some(camera);
        let (width, height) = (frame.cols(), frame.rows());
        let (upload_width, upload_height) = upload_size(width, height);
        let description = if (width, height) == (upload_width, upload_height) {
            format!("The camera delivers {width}x{height} pictures")
        } else {
            format!(
                "The camera delivers {width}x{height} pictures, which are uploaded as \
                 {upload_width}x{upload_height}"
            )
        };
        Ok(CameraInfo {
            description,
            size: (width, height),
        })
    }

    async fn take_picture(&mut self, not_before: Instant) -> Result<Shot, String> {
        let frame = self.camera()?.fresh_frame(not_before.into_std()).await?;
        let size = (frame.cols(), frame.rows());
        Ok(Shot {
            picture: encode_for_upload(frame)?,
            size,
        })
    }

    async fn aim(&mut self, request: Aim) -> Result<(), String> {
        // What was typed before doesn't count for this.
        self.input.discard();
        self.ui.borrow_mut().say(wording::aim(&request));
        self.preview().await
    }

    async fn ask(&mut self, question: Question) -> Result<Answer, String> {
        self.input.discard();
        let words = wording::question(&self.context, &question);
        self.ui.borrow_mut().say(words);
        let Some(line) = self.input.line().await else {
            return Err("cannot wait for an answer, as standard input is closed".to_owned());
        };
        Ok(match question {
            Question::RetryOrSkip { .. } if line.trim().eq_ignore_ascii_case("s") => Answer::Skip,
            _ => Answer::Continue,
        })
    }

    fn report(&mut self, event: Event) {
        match &event {
            Event::SessionKnown { session } => {
                self.interrupt
                    .set_parting_words(wording::parting_words(session));
                self.context.session = Some(session.clone());
            }
            Event::SessionForgotten => {
                self.interrupt.set_parting_words(String::new());
                self.context.session = None;
            }
            Event::Progress {
                view,
                done,
                total,
                found,
            } => self
                .ui
                .borrow_mut()
                .progress(view.name(), *done, *total, *found),
            Event::ProgressEnd => self.ui.borrow_mut().finish_progress(),
            event => {
                if let Some(words) = wording::event(&self.context, event) {
                    let mut ui = self.ui.borrow_mut();
                    match event.level() {
                        Level::Info => ui.say(words),
                        Level::Warning => ui.warn(words),
                    }
                }
            }
        }
    }
}

impl Studio {
    /// Shows the live picture until the user is ready.
    async fn preview(&mut self) -> Result<(), String> {
        let window = |e: opencv::Error| format!("cannot show the preview window: {e}");
        let display = Display::new("Preview").map_err(window)?;
        let mut failures = 0;
        loop {
            let frame = match self.camera() {
                Ok(camera) => camera.next_frame().await,
                Err(reason) => Err(reason),
            };
            // Whether the window shows what the camera sees now.
            let live = frame.is_ok();
            match frame {
                Ok(frame) => {
                    failures = 0;
                    let frame = downscale(frame).map_err(window)?;
                    display.show(&frame).map_err(window)?;
                }
                Err(reason) => {
                    if failures == 0 {
                        eprintln!("Warning: no picture from the camera: {reason}");
                    }
                    failures += 1;
                    if failures >= PREVIEW_FAILURES_BEFORE_REOPENING {
                        failures = 0;
                        if let Err(reason) = self.open_camera().await {
                            eprintln!("Warning: {reason}");
                            sleep(Duration::from_secs(1)).await;
                        }
                        // What was typed before doesn't count for the camera there is now.
                        self.input.discard();
                    }
                }
            }
            let Some(typed) = self.input.poll_line() else {
                return Err("cannot wait for Return, as standard input is closed".to_owned());
            };
            if display.key_pressed().map_err(window)? || typed {
                if live {
                    break;
                }
                eprintln!("There is no picture from the camera to confirm yet (Ctrl-C to stop)");
            }
            // Lets other things happen, such as noticing Ctrl-C.
            sleep(Duration::from_millis(20)).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use opencv::{core::Vector, imgcodecs};

    use super::*;
    use crate::camera::fake;

    #[tokio::test]
    async fn a_picture_is_of_a_frame_delivered_after_the_moment_asked_for() {
        let (camera, log) = fake::live().await;
        let (_, interrupt) = Interrupt::manual();
        let mut studio = Studio {
            source: Source::Index(0),
            camera: Some(camera),
            input: Input::closed(),
            ui: SharedUi::default(),
            interrupt,
            context: wording::Context {
                server: Url::parse("http://localhost:8081/").unwrap(),
                session: None,
            },
        };
        // As the settle delay asks for it.
        let not_before = Instant::now() + Duration::from_millis(300);

        let shot = studio.take_picture(not_before).await.unwrap();

        assert!(log.grabbed_at(shot.size.0) >= not_before.into_std());
        let decoded = imgcodecs::imdecode(
            &Vector::<u8>::from_slice(&shot.picture),
            imgcodecs::IMREAD_COLOR,
        )
        .unwrap();
        assert_eq!((decoded.cols(), decoded.rows()), shot.size);
    }
}
