//! One window at a time. Two would each show settings the other has changed
//! since, and a second launch wants the window that is there anyway.

use crate::engine::{Places, files};
use std::fs::{self, File, TryLockError};
use std::io;

/// Kept as long as the window lives. The system lets go of the lock when the
/// process ends, however it ends.
#[derive(Debug)]
pub struct Claim(#[expect(dead_code, reason = "held for its lock")] Option<File>);

/// Takes the place of the one window. `None` when there is one already: it is
/// asked to come forward. When the lock cannot be used, a second window is
/// better than none.
pub fn claim(places: &Places) -> Option<Claim> {
    match lock(places) {
        Ok(None) => None,
        Ok(file) => {
            // From a launch that found a window about to close.
            let _ = files::remove(&places.show());
            Some(Claim(file))
        }
        Err(_) => Some(Claim(None)),
    }
}

fn lock(places: &Places) -> io::Result<Option<File>> {
    let path = places.window_lock();
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // Not opened to append: Windows refuses to lock such a file.
    let file = files::open_private(File::options().create(true).write(true), &path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => {
            files::open_private(File::options().create(true).append(true), &places.show())?;
            Ok(None)
        }
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Did another launch ask for this window since the last call?
pub fn is_called(places: &Places) -> bool {
    places.show().exists() && files::remove(&places.show()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_calls_the_first_window() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());

        let first = claim(&places).unwrap();
        assert!(!is_called(&places));
        assert!(claim(&places).is_none());
        assert!(is_called(&places));
        assert!(!is_called(&places), "one call is answered once");

        drop(first);
        assert!(claim(&places).is_some());
    }
}
