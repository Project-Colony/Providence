//! Copying the password of the recovery sheet.

use super::password::Password;
#[cfg(target_os = "macos")]
use arboard::SetExtApple;
#[cfg(target_os = "linux")]
use arboard::SetExtLinux;
#[cfg(windows)]
use arboard::SetExtWindows;
use arboard::{Clipboard, Error};
use std::sync::{Mutex, MutexGuard, PoisonError};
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
    *ours() = Some(password.clone());
    on_copied();

    // The clipboard must live until then: on X11, dropping it empties it.
    thread::sleep(LASTS);
    *ours() = None;
    take_out(&mut clipboard, password)
}

/// Takes the password out before the end of [`LASTS`], for a window that closes. Only
/// Linux forgets what a program copied when that program ends.
pub fn take_out_now() {
    let Some(password) = ours().take().filter(|_| !cfg!(target_os = "linux")) else {
        return;
    };
    let taken = Clipboard::new().and_then(|mut clipboard| take_out(&mut clipboard, &password));
    if let Err(error) = taken {
        tracing::warn!("cannot take the password out of the clipboard: {error}");
    }
}

/// The password that is in the clipboard, if it is.
fn ours() -> MutexGuard<'static, Option<Password>> {
    static OURS: Mutex<Option<Password>> = Mutex::new(None);
    OURS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn take_out(clipboard: &mut Clipboard, password: &Password) -> Result<(), Error> {
    match clipboard.get_text() {
        // Something else was copied since. It is not ours to remove.
        Ok(text) if text != password.reveal() => Ok(()),
        Err(Error::ContentNotAvailable) => Ok(()),
        // Ours, or something this cannot tell: a lost copy is better than a
        // password left behind.
        Ok(_) | Err(_) => clipboard.clear(),
    }
}

/// Not on Linux, where this is not needed. Only in CI: it empties a real clipboard.
#[cfg(all(test, not(target_os = "linux")))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_window_that_closes_leaves_no_password_behind() {
        if std::env::var_os("CI").is_none() {
            return;
        }
        let password = Password::typed("ab2c-de3f").unwrap();
        let (copied, is_copied) = mpsc::channel();
        thread::spawn({
            let password = password.clone();
            move || copy(&password, || copied.send(()).unwrap())
        });
        is_copied.recv().expect("this computer has a clipboard");
        let read = || Clipboard::new().unwrap().get_text().unwrap_or_default();
        assert_eq!(read(), password.reveal());
        take_out_now();
        assert_eq!(read(), "");
    }
}
