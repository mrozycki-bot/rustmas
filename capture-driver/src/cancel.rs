//! Cancelling a capture: Ctrl-C in a terminal, a button in an app.

use std::future::Future;

use tokio::sync::watch;

/// Whether the user has asked to stop.
#[derive(Clone)]
pub struct Cancel {
    set: watch::Receiver<bool>,
}

impl Cancel {
    /// A cancel which is set through the returned sender.
    pub fn manual() -> (watch::Sender<bool>, Self) {
        let (sender, set) = watch::channel(false);
        (sender, Self { set })
    }

    pub fn is_set(&self) -> bool {
        *self.set.borrow()
    }

    /// Returns once cancelled.
    pub async fn wait(&self) {
        if self.set.clone().wait_for(|&set| set).await.is_err() {
            // Nothing can cancel anymore.
            std::future::pending::<()>().await;
        }
    }

    /// Runs `future` until it is done or cancelled, which drops it and gives `None`.
    pub async fn guard<F: Future>(&self, future: F) -> Option<F::Output> {
        tokio::select! {
            biased;
            () = self.wait() => None,
            output = future => Some(output),
        }
    }
}
