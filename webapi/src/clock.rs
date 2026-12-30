//! The time which playlists and the schedule follow, so that tests can move it.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};

pub trait Clock: Send + Sync {
    /// The date and time, which may jump when the computer's clock is set.
    #[allow(dead_code)]
    fn now(&self) -> DateTime<Utc>;

    /// Time which passes steadily, since an arbitrary moment.
    fn steady(&self) -> Duration;
}

pub type SharedClock = Arc<dyn Clock>;

pub struct SystemClock(Instant);

impl SystemClock {
    pub fn shared() -> SharedClock {
        Arc::new(Self(Instant::now()))
    }
}

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }

    fn steady(&self) -> Duration {
        self.0.elapsed()
    }
}

/// Time left which can be stopped and continued.
#[derive(Clone)]
pub struct Countdown {
    clock: SharedClock,
    length: Duration,
    /// Until `running_since`, or until it was stopped.
    elapsed: Duration,
    running_since: Option<Duration>,
}

impl Countdown {
    /// Runs right away.
    pub fn start(clock: &SharedClock, length: Duration) -> Self {
        Self::with_left(clock, length, length)
    }

    /// Runs right away, with less than its full length left.
    pub fn with_left(clock: &SharedClock, length: Duration, left: Duration) -> Self {
        Self {
            clock: clock.clone(),
            length,
            elapsed: length.saturating_sub(left),
            running_since: Some(clock.steady()),
        }
    }

    fn elapsed(&self) -> Duration {
        let running = self
            .running_since
            .map(|since| self.clock.steady().saturating_sub(since));
        self.elapsed + running.unwrap_or_default()
    }

    pub fn left(&self) -> Duration {
        self.length.saturating_sub(self.elapsed())
    }

    pub fn set_running(&mut self, running: bool) {
        if running == self.running_since.is_some() {
            return;
        }
        self.elapsed = self.elapsed();
        self.running_since = running.then(|| self.clock.steady());
    }

    /// The time which has elapsed stays the same.
    pub fn set_length(&mut self, length: Duration) {
        self.length = length;
    }
}

#[cfg(test)]
pub struct TestClock(std::sync::Mutex<(DateTime<Utc>, Duration)>);

#[cfg(test)]
impl TestClock {
    pub fn at(now: DateTime<Utc>) -> Arc<Self> {
        Arc::new(Self(std::sync::Mutex::new((now, Duration::ZERO))))
    }

    /// Lets time pass.
    pub fn advance(&self, time: Duration) {
        let mut state = self.0.lock().unwrap();
        state.0 += time;
        state.1 += time;
    }

    /// Sets the date and time without time passing.
    pub fn set(&self, now: DateTime<Utc>) {
        self.0.lock().unwrap().0 = now;
    }
}

#[cfg(test)]
impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        self.0.lock().unwrap().0
    }

    fn steady(&self) -> Duration {
        self.0.lock().unwrap().1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countdown_can_be_stopped_and_change_its_length() {
        let clock = TestClock::at(DateTime::UNIX_EPOCH);
        let shared: SharedClock = clock.clone();
        let seconds = Duration::from_secs;
        let mut countdown = Countdown::start(&shared, seconds(60));
        clock.advance(seconds(20));
        assert_eq!(countdown.left(), seconds(40));

        countdown.set_running(false);
        clock.advance(seconds(100));
        assert_eq!(countdown.left(), seconds(40));
        countdown.set_length(seconds(90));
        assert_eq!(countdown.left(), seconds(70));

        countdown.set_running(true);
        clock.advance(seconds(5));
        countdown.set_running(true);
        assert_eq!(countdown.left(), seconds(65));
        // Setting the date and time doesn't count.
        clock.set(DateTime::UNIX_EPOCH);
        assert_eq!(countdown.left(), seconds(65));
        countdown.set_length(seconds(10));
        assert_eq!(countdown.left(), Duration::ZERO);

        let resumed = Countdown::with_left(&shared, seconds(60), seconds(15));
        assert_eq!(resumed.left(), seconds(15));
    }
}
