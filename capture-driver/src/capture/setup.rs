//! Creating the session of a capture, or looking at the one to resume.

use super::*;

const CREATE_ATTEMPTS: u32 = 5;

impl<B: Backend, R: Rig> Capture<B, R> {
    /// Creates the session, or looks at the one to resume.
    pub(super) async fn prepare(&mut self) -> Result<CaptureSessionStatus, Stop> {
        match self.options.session.clone() {
            Some(id) => self.resume(id).await,
            None => self.create().await,
        }
    }

    async fn resume(&mut self, id: String) -> Result<CaptureSessionStatus, Stop> {
        let status = self
            .at_startup("read the session", async |api: &B| {
                api.session_status(&id).await
            })
            .await?;
        if status.kind != self.options.kind {
            let kind = match status.kind {
                CaptureKind::ThreeD => "3D",
                CaptureKind::TwoD => "2D",
            };
            return Err(Stop::Failed(format!("session {id} is a {kind} session")));
        }
        if let Some(count) = self.options.light_count
            && count != status.light_count
        {
            return Err(Stop::Failed(format!(
                "session {id} has {} lights, not {count}; the number of a resumed session cannot \
                 be changed",
                status.light_count
            )));
        }
        if let Some(view) = self
            .options
            .redo
            .iter()
            .find(|view| !status.kind.views().contains(view))
        {
            return Err(Stop::Failed(format!("session {id} has no {view} view")));
        }
        if self.options.debug_images && !status.debug_images {
            self.report(Event::DebugImagesUnavailable);
        }
        if status.active {
            self.report(Event::SessionAlreadyActive);
        }
        self.remember(&status.id);
        Ok(status)
    }

    async fn create(&mut self) -> Result<CaptureSessionStatus, Stop> {
        let light_count = self.options.light_count.unwrap_or(DEFAULT_LIGHT_COUNT);
        if !(1..=MAX_CAPTURE_LIGHT_COUNT).contains(&light_count) {
            return Err(Stop::Failed(format!(
                "the number of lights must be from 1 to {MAX_CAPTURE_LIGHT_COUNT}"
            )));
        }
        let request = CreateCaptureSessionRequest {
            kind: self.options.kind,
            light_count,
            debug_images: self.options.debug_images,
            name: self.options.name.clone(),
        };
        let before: Vec<String> = self
            .at_startup("reach the backend", async |api: &B| {
                api.list_sessions().await
            })
            .await?
            .sessions
            .into_iter()
            .map(|session| session.id)
            .collect();
        // So that a camera which doesn't work leaves no session behind.
        self.open_camera().await?;

        let mut lost = false;
        let mut last_error = String::new();
        for _ in 0..CREATE_ATTEMPTS {
            if lost {
                match self.find_created(&before, &request).await {
                    Ok(Some(status)) => return Ok(status),
                    Ok(None) => {}
                    // Creating again without knowing could leave a second session behind.
                    Err(error) => {
                        last_error = explain(&error);
                        self.report(Event::ListingFailed {
                            error: last_error.clone(),
                        });
                        if let Err(stop) = self.pause(PAUSE * 2).await {
                            self.find_before_stopping(&before, &request).await;
                            return Err(stop);
                        }
                        continue;
                    }
                }
            }
            self.check_interrupt()?;
            self.may_hold_lights = true;
            let result = self
                .send(async |api: &B| api.create_session(&request).await)
                .await;
            let result = match result {
                Ok(result) => result,
                Err(stop) => {
                    self.find_before_stopping(&before, &request).await;
                    return Err(stop);
                }
            };
            match result {
                Ok(status) => {
                    self.remember(&status.id);
                    return Ok(status);
                }
                Err(error) => {
                    last_error = explain(&error);
                    match failure(&error) {
                        Failure::Unreachable => lost = true,
                        // Perhaps by the session of a request whose answer got lost.
                        Failure::Refused(409) if lost => {}
                        Failure::Refused(409) => {
                            return Err(Stop::Failed(format!(
                                "cannot create a session: {last_error}. Resume that one, delete it, \
                                 or wait until it gives up the lights"
                            )));
                        }
                        _ => break,
                    }
                    self.report(Event::CreateFailed {
                        error: last_error.clone(),
                    });
                }
            }
            if let Err(stop) = self.pause(PAUSE * 2).await {
                self.find_before_stopping(&before, &request).await;
                return Err(stop);
            }
        }
        if lost {
            if let Ok(Some(status)) = self.find_created(&before, &request).await {
                return Ok(status);
            }
            last_error.push_str(". A session may have been created nevertheless");
        }
        Err(Stop::Failed(format!(
            "cannot create a session: {last_error}"
        )))
    }

    /// Looks for a created session after Ctrl-C, so that it can be released.
    async fn find_before_stopping(
        &mut self,
        before: &[String],
        request: &CreateCaptureSessionRequest,
    ) {
        let _ = timeout(PATIENCE_AFTER_CANCEL, self.find_created(before, request)).await;
    }

    /// Looks for the session which a request without an answer may have created.
    async fn find_created(
        &mut self,
        before: &[String],
        request: &CreateCaptureSessionRequest,
    ) -> ApiResult<Option<CaptureSessionStatus>> {
        let list = self.api.list_sessions().await?;
        let mut new = list.sessions.into_iter().filter(|session| {
            // It needn't be active anymore: the backend may have been restarted meanwhile.
            !before.contains(&session.id)
                && session.kind == Some(request.kind)
                && session.light_count == Some(request.light_count)
                && session.completed_views.is_empty()
                // A backend without names doesn't tell it.
                && (session.name.is_none() || session.name == request.name)
        });
        let (Some(found), None) = (new.next(), new.next()) else {
            return Ok(None);
        };
        // Even if reading its status fails, it is to be released.
        self.remember(&found.id);
        let status = self.api.session_status(&found.id).await?;
        // We haven't started anything yet, so something else is using this one.
        if status.views.iter().any(|view| view.latest.is_some()) {
            self.forget();
            return Ok(None);
        }
        self.report(Event::SessionRecovered {
            session: found.id.clone(),
        });
        Ok(Some(status))
    }

    pub(super) fn remember(&mut self, id: &str) {
        self.session = Some(id.to_owned());
        self.report(Event::SessionKnown {
            session: id.to_owned(),
        });
    }

    fn forget(&mut self) {
        self.session = None;
        self.report(Event::SessionForgotten);
    }

    pub(super) fn views_to_capture(&mut self, status: &CaptureSessionStatus) -> Vec<CaptureView> {
        let mut views = Vec::new();
        for &view in status.kind.views() {
            let of_view = view_status(status, view);
            let completed = of_view.and_then(|v| v.completed.as_ref());
            let unfinished = of_view
                .and_then(|v| v.latest.as_ref())
                .is_some_and(|latest| latest.step != CaptureStep::Complete);
            match completed {
                _ if self.options.redo.contains(&view) => views.push(view),
                None => views.push(view),
                Some(_) if unfinished => {
                    self.report(Event::UnfinishedViewRedone { view });
                    views.push(view);
                }
                Some(completed) => {
                    self.report(Event::ViewAlreadyComplete {
                        view,
                        detected: completed.detected,
                        light_count: status.light_count,
                    });
                }
            }
        }
        views
    }
}
