//! Asking something that may never answer: the keyring, the notifications.

use super::restic::Cancel;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

/// Runs `work` on a thread of its own and waits for its answer, for `limit` at
/// most and no longer than `cancel` allows. `None` without an answer; the
/// thread is then left behind.
pub fn within<T: Send + 'static>(
    limit: Duration,
    cancel: &Cancel,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    const LOOK: Duration = Duration::from_millis(100);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(work()));

    let start = Instant::now();
    while start.elapsed() < limit && !cancel.is_stopped() {
        match receiver.recv_timeout(LOOK) {
            Err(RecvTimeoutError::Timeout) => {}
            answer => return answer.ok(),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_service_does_not_hold_the_caller() {
        let start = Instant::now();
        let long = Duration::from_secs(30);
        let silent = move || thread::sleep(long);

        assert_eq!(within(long, &Cancel::default(), || 4), Some(4));
        let short = Duration::from_millis(150);
        assert_eq!(within(short, &Cancel::default(), silent), None);
        let cancel = Cancel::default();
        cancel.stop();
        assert_eq!(within(long, &cancel, silent), None);
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
