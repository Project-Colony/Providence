//! Copying the password of the recovery sheet.

use super::password::Password;
#[cfg(target_os = "macos")]
use arboard::SetExtApple;
#[cfg(target_os = "linux")]
use arboard::SetExtLinux;
#[cfg(windows)]
use arboard::SetExtWindows;
use arboard::{Clipboard, Error};
use std::thread;
use std::time::Duration;

/// How long the password can be pasted.
pub const LASTS: Duration = Duration::from_secs(30);

/// Puts the password in the clipboard, marked as a secret so that clipboard
/// managers do not keep it, and takes it out after [`LASTS`]. Blocks until
/// then; `on_copied` is called as soon as it can be pasted.
pub fn copy(password: &Password, on_copied: impl FnOnce()) -> Result<(), Error> {
    let mut clipboard = Clipboard::new()?;
    clipboard
        .set()
        .exclude_from_history()
        .text(password.reveal())?;
    on_copied();

    // The clipboard must live until then: on X11, dropping it empties it.
    thread::sleep(LASTS);
    match clipboard.get_text() {
        // Something else was copied since. It is not ours to remove.
        Ok(text) if text != password.reveal() => Ok(()),
        Err(Error::ContentNotAvailable) => Ok(()),
        // Ours, or something this cannot tell: a lost copy is better than a
        // password left behind.
        Ok(_) | Err(_) => clipboard.clear(),
    }
}
