//! Says to a pass that the window reads the copies on a disk, for a list or a
//! restore: the disk must not be unmounted under it.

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
    /// A lock that cannot be taken is no reason not to read.
    pub fn start(places: &Places, destination: &str) -> Option<Self> {
        let locked = open(places, destination).and_then(|file| {
            file.lock_shared()?;
            Ok(Self(file))
        });
        locked
            .inspect_err(|error| tracing::warn!("cannot say that the copies are read: {error}"))
            .ok()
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
    let Ok(file) = open(places, destination) else {
        return true;
    };
    let start = Instant::now();
    // Dropped at once: the window may read again.
    while let Err(fs::TryLockError::WouldBlock) = file.try_lock() {
        if start.elapsed() >= patience || cancel.is_stopped() {
            return false;
        }
        thread::sleep(Duration::from_millis(200));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_is_free_when_the_last_reader_is_done() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let is_free = || is_over(&places, "blue", Duration::ZERO, &Cancel::default());
        assert!(is_free());
        let readers = [(); 2].map(|()| Reading::start(&places, "blue").unwrap());
        assert!(!is_free());
        assert!(is_over(&places, "red", Duration::ZERO, &Cancel::default()));
        let [first, second] = readers;
        drop(first);
        assert!(!is_free());
        drop(second);
        assert!(is_free());
    }
}
