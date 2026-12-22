//! The windows of the system that pick a folder or a file, and the one that
//! shows a folder.

use iced::Task;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

/// `None` when the user gave up, or when the system has no such window: every
/// screen that uses it also accepts a typed address.
pub fn folder(title: &str) -> Task<Option<PathBuf>> {
    let dialog = rfd::AsyncFileDialog::new().set_title(title);
    Task::future(async move { path(dialog.pick_folder().await) })
}

pub fn file(title: &str) -> Task<Option<PathBuf>> {
    let dialog = rfd::AsyncFileDialog::new().set_title(title);
    Task::future(async move { path(dialog.pick_file().await) })
}

fn path(handle: Option<rfd::FileHandle>) -> Option<PathBuf> {
    handle.map(|handle| handle.path().to_path_buf())
}

/// Opens a folder in the file manager.
pub fn show(folder: &Path) -> io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(program)
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::spawn(move || child.wait());
    Ok(())
}

/// An address the user typed, with `~` for the home folder.
pub fn typed(text: &str) -> PathBuf {
    let text = text.trim();
    match (
        text.strip_prefix('~')
            .filter(|rest| rest.is_empty() || rest.starts_with('/')),
        dirs::home_dir(),
    ) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
        _ => text.into(),
    }
}
