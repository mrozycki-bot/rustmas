use instant::{Duration, Instant};

/// Lets an event through at most once per `delay`.
pub struct Debouncer {
    delay: Duration,
    last_event: Option<Instant>,
}

impl Debouncer {
    pub fn new(delay: Duration) -> Self {
        Self {
            delay,
            // Not `now - delay`: in the browser the clock starts at the page's load, and going
            // below zero panics.
            last_event: None,
        }
    }

    pub fn poll(&mut self) -> bool {
        let now = Instant::now();
        match self.last_event {
            Some(last) if now.duration_since(last) < self.delay => false,
            _ => {
                self.last_event = Some(now);
                true
            }
        }
    }
}
