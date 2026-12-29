//! Ctrl-C, `SIGTERM` and a closing terminal all end a run by way of teardown.

use std::io;

use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;

pub(super) struct Signals(watch::Receiver<bool>);

impl Signals {
    /// Takes over the signals. Further ones are acknowledged and otherwise ignored, so that they
    /// cannot cut teardown short.
    pub(super) fn listen() -> io::Result<Self> {
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        let mut hangup = signal(SignalKind::hangup())?;
        let (sender, receiver) = watch::channel(false);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = interrupt.recv() => {}
                    _ = terminate.recv() => {}
                    _ = hangup.recv() => {}
                }
                if sender.send_replace(true) {
                    eprintln!("sour: still cleaning up; the VM has to be removed first");
                }
            }
        });
        Ok(Self(receiver))
    }

    #[cfg(test)]
    pub(super) fn from_channel(receiver: watch::Receiver<bool>) -> Self {
        Self(receiver)
    }

    /// Resolves once a signal has arrived.
    pub(super) async fn received(&mut self) {
        if self.0.wait_for(|&received| received).await.is_err() {
            // Nothing can send one any more.
            std::future::pending::<()>().await;
        }
    }
}
