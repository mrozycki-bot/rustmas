//! Sending requests, waiting, and asking the user: all of which Ctrl-C ends.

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
    /// Reports a request without an answer and returns how long to wait before the next one.
    pub(super) fn failed(&mut self, ui: &mut Ui, error: &CaptureClientError) -> Duration {
        let now = Instant::now();
        let since = *self.since.get_or_insert(now);
        match self.reminded {
            None => {
                ui.warn(format!(
                    "{}\nTrying again until it works (Ctrl-C to stop)",
                    explain(error)
                ));
                self.reminded = Some(now);
            }
            Some(reminded) if now - reminded >= REMINDER => {
                ui.warn(format!(
                    "Still no answer after {}s: {}",
                    (now - since).as_secs(),
                    explain(error)
                ));
                self.reminded = Some(now);
            }
            Some(_) => {}
        }
        let pause =
            (Duration::from_millis(500) * 2u32.saturating_pow(self.tries)).min(LONGEST_PAUSE);
        self.tries = self.tries.saturating_add(1);
        pause
    }

    /// The backend has answered.
    pub(super) fn over(&mut self, ui: &mut Ui) {
        if let Some(since) = self.since
            && since.elapsed() >= LONGEST_PAUSE
        {
            ui.say("The backend answers again");
        }
        *self = Self::default();
    }
}

impl<B: Backend, R: Rig> Capture<B, R> {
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

    /// Asks the user something and waits for the answer.
    pub(super) async fn ask(&mut self, question: impl AsRef<str>) -> Result<String, Stop> {
        self.check_interrupt()?;
        self.questions += 1;
        self.ui.finish_progress();
        self.rig.discard_input();
        self.ui.say(question);
        match self.interrupt.guard(self.rig.read_line()).await {
            None => Err(Stop::Interrupted),
            Some(Some(line)) => Ok(line.trim().to_owned()),
            Some(None) => Err(Stop::Failed(
                "cannot wait for an answer, as standard input is closed".to_owned(),
            )),
        }
    }

    /// Has the user fix something.
    pub(super) async fn confirm(&mut self, problem: impl AsRef<str>) -> Result<(), Stop> {
        self.ask(format!(
            "{}.\nPress Return to continue, or Ctrl-C to stop...",
            problem.as_ref()
        ))
        .await
        .map(drop)
    }

    /// Sends a request once. Ctrl-C doesn't cut it short, as the backend would carry it out
    /// anyway, unless it takes very long.
    pub(super) async fn send<T>(
        &self,
        send: impl AsyncFn(&B) -> ApiResult<T>,
    ) -> Result<ApiResult<T>, Stop> {
        let given_up = async {
            self.interrupt.wait().await;
            sleep(PATIENCE_AFTER_INTERRUPT).await;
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
                    let pause = self.outage.failed(&mut self.ui, &error);
                    self.pause(pause).await?;
                }
                Err(error) if failure(&error) == Failure::Refused(500) => {
                    self.outage.over(&mut self.ui);
                    failures += 1;
                    self.ui.warn(error.to_string());
                    if failures >= REFUSALS_BEFORE_ASKING {
                        failures = 0;
                        self.confirm(format!("The backend keeps failing: {error}"))
                            .await?;
                    } else {
                        self.pause(PAUSE).await?;
                    }
                }
                result => {
                    self.outage.over(&mut self.ui);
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
        self.interrupt
            .guard(retry(&self.api, &mut self.ui, SHORT_RETRIES, send))
            .await
            .ok_or(Stop::Interrupted)?
            .map_err(|error| cannot(what, &error))
    }
}
