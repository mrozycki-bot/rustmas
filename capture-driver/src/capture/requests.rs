//! Sending requests, waiting, and asking the user: all of which cancelling ends.

use super::*;

/// The longest pause between requests to a backend which doesn't answer.
const LONGEST_PAUSE: Duration = Duration::from_secs(5);
/// How often it is repeated that the backend still doesn't answer.
const REMINDER: Duration = Duration::from_secs(30);

/// Requests which got no answer since the last one which did.
#[derive(Default)]
pub(super) struct Outage {
    since: Option<Instant>,
    reminded: Option<Instant>,
    tries: u32,
}

impl Outage {
    /// Returns what to report about a request without an answer, if anything, and how long to
    /// wait before the next one.
    pub(super) fn failed(&mut self, error: &CaptureClientError) -> (Option<Event>, Duration) {
        let mut event = None;
        let now = Instant::now();
        let since = *self.since.get_or_insert(now);
        match self.reminded {
            None => {
                event = Some(Event::OutageBegun {
                    error: explain(error),
                });
                self.reminded = Some(now);
            }
            Some(reminded) if now - reminded >= REMINDER => {
                event = Some(Event::OutageContinues {
                    seconds: (now - since).as_secs(),
                    error: explain(error),
                });
                self.reminded = Some(now);
            }
            Some(_) => {}
        }
        let pause =
            (Duration::from_millis(500) * 2u32.saturating_pow(self.tries)).min(LONGEST_PAUSE);
        self.tries = self.tries.saturating_add(1);
        (event, pause)
    }

    /// The backend has answered. Returns what to report about that, if anything.
    pub(super) fn over(&mut self) -> Option<Event> {
        let event = self
            .since
            .filter(|since| since.elapsed() >= LONGEST_PAUSE)
            .map(|_| Event::OutageOver);
        *self = Self::default();
        event
    }
}

impl<B: Backend, R: Rig> Capture<B, R> {
    /// A request has got no answer. Returns how long to wait before the next one.
    pub(super) fn outage_failed(&mut self, error: &CaptureClientError) -> Duration {
        let (event, pause) = self.outage.failed(error);
        if let Some(event) = event {
            self.report(event);
        }
        pause
    }

    /// The backend has answered.
    pub(super) fn outage_over(&mut self) {
        if let Some(event) = self.outage.over() {
            self.report(event);
        }
    }

    pub(super) fn check_interrupt(&self) -> Result<(), Stop> {
        if self.interrupt.is_set() {
            Err(Stop::Interrupted)
        } else {
            Ok(())
        }
    }

    pub(super) async fn pause(&self, duration: Duration) -> Result<(), Stop> {
        self.interrupt
            .guard(sleep(duration))
            .await
            .ok_or(Stop::Interrupted)
    }

    /// Has the user fix something.
    pub(super) async fn confirm(&mut self, problem: Problem) -> Result<(), Stop> {
        self.ask(Question::Confirm(problem)).await.map(drop)
    }

    /// Asks the user something and waits for the answer.
    pub(super) async fn ask(&mut self, question: Question) -> Result<Answer, Stop> {
        self.check_interrupt()?;
        self.questions += 1;
        self.report(Event::ProgressEnd);
        match self.interrupt.guard(self.rig.ask(question)).await {
            None => Err(Stop::Interrupted),
            Some(Ok(answer)) => Ok(answer),
            Some(Err(reason)) => Err(Stop::Failed(reason)),
        }
    }

    /// Sends a request once. Ctrl-C doesn't cut it short, as the backend would carry it out
    /// anyway, unless it takes very long.
    pub(super) async fn send<T>(
        &self,
        send: impl AsyncFn(&B) -> ApiResult<T>,
    ) -> Result<ApiResult<T>, Stop> {
        let given_up = async {
            self.interrupt.wait().await;
            sleep(PATIENCE_AFTER_CANCEL).await;
        };
        tokio::select! {
            result = send(&self.api) => Ok(result),
            () = given_up => Err(Stop::Interrupted),
        }
    }

    /// Sends a request which is safe to repeat until the backend answers it. An error in the
    /// answer is one which repeating won't change by itself.
    pub(super) async fn answered<T>(
        &mut self,
        send: impl AsyncFn(&B) -> ApiResult<T>,
    ) -> Result<ApiResult<T>, Stop> {
        let mut failures = 0;
        loop {
            self.check_interrupt()?;
            match self.send(&send).await? {
                Err(error) if failure(&error) == Failure::Unreachable => {
                    let pause = self.outage_failed(&error);
                    self.pause(pause).await?;
                }
                Err(error) if failure(&error) == Failure::Refused(500) => {
                    self.outage_over();
                    failures += 1;
                    self.report(Event::BackendFailed {
                        error: error.to_string(),
                    });
                    if failures >= REFUSALS_BEFORE_ASKING {
                        failures = 0;
                        self.confirm(Problem::BackendKeepsFailing {
                            error: error.to_string(),
                        })
                        .await?;
                    } else {
                        self.pause(PAUSE).await?;
                    }
                }
                result => {
                    self.outage_over();
                    return Ok(result);
                }
            }
        }
    }

    /// A request before anything has been captured, which is not worth waiting for for long.
    pub(super) async fn at_startup<T>(
        &mut self,
        what: &str,
        send: impl AsyncFn(&B) -> ApiResult<T>,
    ) -> Result<T, Stop> {
        let rig = &mut self.rig;
        let warn = |error| rig.report(Event::TryingAgain { error });
        self.interrupt
            .guard(retry(&self.api, warn, SHORT_RETRIES, send))
            .await
            .ok_or(Stop::Interrupted)?
            .map_err(|error| cannot(what, &error))
    }
}
