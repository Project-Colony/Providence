//! One window at a time. Two would each show settings the other has changed
//! since, and a second launch wants the window that is there anyway.

use crate::engine::files::ExactPath;
use crate::engine::{Places, files};
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// Kept as long as the window lives. The system lets go of the lock when the
/// process ends, however it ends.
#[derive(Debug)]
pub struct Claim(#[expect(dead_code, reason = "held for its lock")] Option<File>);

/// Takes the place of the one window. `None` when there is one already: it is
/// asked to come forward, and to show `file`. When the lock cannot be used, a second window is
/// better than none.
pub fn claim(places: &Places, file: Option<&Path>) -> Option<Claim> {
    match lock(places, file) {
        Ok(None) => None,
        Ok(file) => {
            // From a launch that found a window about to close.
            let _ = files::remove(&places.show());
            Some(Claim(file))
        }
        Err(_) => Some(Claim(None)),
    }
}

fn lock(places: &Places, shown: Option<&Path>) -> io::Result<Option<File>> {
    let path = places.window_lock();
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // Not opened to append: Windows refuses to lock such a file.
    let file = files::open_private(File::options().create(true).write(true), &path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => {
            call(places, shown)?;
            Ok(None)
        }
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Leaves a word for the window: come forward, and show this file. It appears
/// whole, or the window could read half of a path.
fn call(places: &Places, shown: Option<&Path>) -> io::Result<()> {
    let written = places.show().with_extension(std::process::id().to_string());
    let shown = shown.map(|path| ExactPath(path.to_path_buf()));
    files::save_volatile(&written, &shown)?;
    fs::rename(&written, places.show())
}

/// What another launch asked of this window since the last call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub file: Option<PathBuf>,
}

pub fn called(places: &Places) -> Option<Call> {
    if !places.show().exists() {
        return None;
    }
    let file: Option<ExactPath> = files::load(&places.show()).unwrap_or_default();
    files::remove(&places.show()).ok()?;
    Some(Call {
        file: file.map(|path| path.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_calls_the_first_window() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());

        let first = claim(&places, None).unwrap();
        assert_eq!(called(&places), None);
        assert!(claim(&places, None).is_none());
        assert_eq!(called(&places), Some(Call { file: None }));
        assert_eq!(called(&places), None, "one call is answered once");
        let file = Path::new("/home/ada/notes.txt");
        assert!(claim(&places, Some(file)).is_none());
        assert_eq!(called(&places).unwrap().file.as_deref(), Some(file));

        drop(first);
        assert!(claim(&places, None).is_some());
    }
}
