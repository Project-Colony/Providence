//! Says to a pass that the window reads the copies on a disk, for a list or a
//! restore: the disk must not be unmounted under it.

use super::failure::Failure;
use super::files;
use super::places::Places;
use super::restic::Cancel;
use std::fs::{self, File};
use std::io;
use std::thread;
use std::time::{Duration, Instant};

/// The copies of one destination are read until this is dropped. The system
/// drops it with the process.
#[derive(Debug)]
pub struct Reading(#[expect(dead_code, reason = "holds the lock")] File);

impl Reading {
    /// Fails while a pass removes old copies: what is read could vanish on the way.
    /// Any other trouble with the lock is no reason not to read.
    pub fn start(places: &Places, destination: &str) -> Result<Option<Self>, Failure> {
        // [`is_over`] holds it for an instant.
        const PATIENCE: Duration = Duration::from_secs(2);
        let locked = open(places, destination)
            .and_then(|file| wait(PATIENCE, || false, || file.try_lock_shared()).map(|()| file));
        match locked {
            Ok(file) => Ok(Some(Self(file))),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Err(Failure::RepositoryBusy),
            Err(error) => {
                tracing::warn!("cannot say that the copies are read: {error}");
                Ok(None)
            }
        }
    }
}

/// Tries to get a lock until it comes, or until it no longer matters.
fn wait(
    patience: Duration,
    is_stopped: impl Fn() -> bool,
    lock: impl Fn() -> Result<(), fs::TryLockError>,
) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match lock() {
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < patience && !is_stopped() => {
                thread::sleep(Duration::from_millis(100));
            }
            result => return result.map_err(io::Error::from),
        }
    }
}

fn open(places: &Places, destination: &str) -> io::Result<File> {
    let path = places.reading(destination);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    files::open_private(File::options().create(true).write(true), &path)
}

/// Waits until nothing reads the copies of a destination, and says whether that
/// came in time.
pub fn is_over(places: &Places, destination: &str, patience: Duration, cancel: &Cancel) -> bool {
    // Dropped at once: the window may read again.
    alone(places, destination, patience, cancel).is_some()
}

/// Nobody reads the copies of a destination until this is dropped. `None` when someone
/// still does.
pub fn alone(
    places: &Places,
    destination: &str,
    patience: Duration,
    cancel: &Cancel,
) -> Option<Alone> {
    let Ok(file) = open(places, destination) else {
        return Some(Alone(None));
    };
    match wait(patience, || cancel.is_stopped(), || file.try_lock()) {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => None,
        _ => Some(Alone(Some(file))),
    }
}

/// See [`alone`].
#[derive(Debug)]
pub struct Alone(#[expect(dead_code, reason = "holds the lock")] Option<File>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_is_free_when_the_last_reader_is_done() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let is_free = || is_over(&places, "blue", Duration::ZERO, &Cancel::default());
        assert!(is_free());
        let readers = [(); 2].map(|()| Reading::start(&places, "blue").unwrap().unwrap());
        assert!(!is_free());
        assert!(is_over(&places, "red", Duration::ZERO, &Cancel::default()));
        let [first, second] = readers;
        drop(first);
        assert!(!is_free());
        drop(second);
        assert!(is_free());

        let alone = alone(&places, "blue", Duration::ZERO, &Cancel::default()).unwrap();
        let refused = Reading::start(&places, "blue").unwrap_err();
        assert_eq!(refused, Failure::RepositoryBusy);
        drop(alone);
        assert!(Reading::start(&places, "blue").unwrap().is_some());
    }
}
