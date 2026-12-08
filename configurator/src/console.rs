//! The terminal: messages, the progress bar, lines typed by the user and Ctrl-C.

use std::{
    fmt::Write,
    future::Future,
    io::BufRead,
    sync::{Arc, Mutex},
};

use indicatif::{ProgressBar, ProgressState, ProgressStyle};
use tokio::sync::{mpsc, watch};

/// The exit code after Ctrl-C.
pub const INTERRUPTED_EXIT_CODE: u8 = 130;

/// Whether the user has pressed Ctrl-C.
#[derive(Clone)]
pub struct Interrupt {
    set: watch::Receiver<bool>,
    /// What to say if the user doesn't want to wait for the program to finish.
    parting_words: Arc<Mutex<String>>,
}

impl Interrupt {
    /// Takes over Ctrl-C. The first one is only recorded, the second one quits at once.
    pub fn listen() -> Self {
        let (sender, interrupt) = Self::manual();
        let parting_words = interrupt.parting_words.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_err() {
                return;
            }
            eprintln!("\nInterrupted, finishing up... (press Ctrl-C again to quit at once)");
            let _ = sender.send(true);
            if tokio::signal::ctrl_c().await.is_ok() {
                let words = parting_words
                    .lock()
                    .map(|words| words.clone())
                    .unwrap_or_default();
                eprintln!("\nQuitting at once. {words}");
                std::process::exit(INTERRUPTED_EXIT_CODE.into());
            }
        });
        interrupt
    }

    /// An interrupt which is set through the returned sender.
    pub fn manual() -> (watch::Sender<bool>, Self) {
        let (sender, set) = watch::channel(false);
        let interrupt = Self {
            set,
            parting_words: Arc::default(),
        };
        (sender, interrupt)
    }

    pub fn set_parting_words(&self, words: String) {
        if let Ok(mut current) = self.parting_words.lock() {
            *current = words;
        }
    }

    pub fn is_set(&self) -> bool {
        *self.set.borrow()
    }

    /// Returns once interrupted.
    pub async fn wait(&self) {
        if self.set.clone().wait_for(|&set| set).await.is_err() {
            // Nothing can interrupt anymore.
            std::future::pending::<()>().await;
        }
    }

    /// Runs `future` until it is done or the user interrupts, which drops it and gives `None`.
    pub async fn guard<F: Future>(&self, future: F) -> Option<F::Output> {
        tokio::select! {
            biased;
            () = self.wait() => None,
            output = future => Some(output),
        }
    }
}

/// Lines typed by the user.
pub struct Input {
    lines: mpsc::UnboundedReceiver<String>,
}

impl Input {
    /// Reads standard input on a thread of its own, as that blocks.
    pub fn stdin() -> Self {
        let (sender, lines) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self { lines }
    }

    /// Input which has ended, for tests which don't read any.
    #[cfg(test)]
    pub fn closed() -> Self {
        let (_, lines) = mpsc::unbounded_channel();
        Self { lines }
    }

    /// Forgets what has been typed so far, so that it doesn't answer the next question.
    pub fn discard(&mut self) {
        while self.lines.try_recv().is_ok() {}
    }

    /// The next line. `None` if standard input has ended. Can be cancelled without losing lines.
    pub async fn line(&mut self) -> Option<String> {
        self.lines.recv().await
    }

    /// Whether a line has been typed. `None` if standard input has ended.
    pub fn poll_line(&mut self) -> Option<bool> {
        match self.lines.try_recv() {
            Ok(_) => Some(true),
            Err(mpsc::error::TryRecvError::Empty) => Some(false),
            Err(mpsc::error::TryRecvError::Disconnected) => None,
        }
    }
}

/// What the user gets to see.
#[derive(Default)]
pub struct Ui {
    bar: Option<ProgressBar>,
    /// Everything said, for tests to look at.
    #[cfg(test)]
    pub messages: Vec<String>,
}

impl Ui {
    pub fn say(&mut self, message: impl AsRef<str>) {
        let message = message.as_ref();
        #[cfg(test)]
        self.messages.push(message.to_owned());
        self.above_bar(|| println!("{message}"));
    }

    pub fn warn(&mut self, message: impl AsRef<str>) {
        let message = format!("Warning: {}", message.as_ref());
        #[cfg(test)]
        self.messages.push(message.clone());
        self.above_bar(|| eprintln!("{message}"));
    }

    fn above_bar(&self, print: impl FnOnce()) {
        match &self.bar {
            Some(bar) => bar.suspend(print),
            None => print(),
        }
    }

    /// Shows how far the current view is.
    pub fn progress(&mut self, label: &str, done: usize, total: usize, found: usize) {
        let bar = self.bar.get_or_insert_with(|| {
            let bar = ProgressBar::new(total as u64).with_style(
                ProgressStyle::with_template(
                    "{msg} [{elapsed_precise}] [{wide_bar:.cyan/blue}] {pos}/{len} ({eta})",
                )
                .expect("the template is valid")
                .with_key("eta", |state: &ProgressState, w: &mut dyn Write| {
                    let _ = write!(w, "{:.0}s", state.eta().as_secs_f64());
                })
                .progress_chars("#>-"),
            );
            bar.set_position(done as u64);
            bar.reset_eta();
            bar
        });
        bar.set_position(done as u64);
        bar.set_message(format!("{label}: {found} found"));
    }

    /// Takes the progress bar away.
    pub fn finish_progress(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}
