//! The log: a file in the data directory, and stderr.

use crate::NAME;
use crate::engine::files;
use colony_ui::paths;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::MakeWriterExt;

/// Who writes. The hourly pass has a file of its own: it would empty that of
/// the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Log {
    Window,
    Run,
}

impl Log {
    fn file(self) -> &'static str {
        match self {
            Self::Window => concat!(env!("CARGO_PKG_NAME"), ".log"),
            Self::Run => concat!(env!("CARGO_PKG_NAME"), "-run.log"),
        }
    }
}

/// Where the log of the window is, found without creating anything.
pub fn file_path() -> Option<PathBuf> {
    paths::locate::data_dir(NAME)
        .ok()
        .map(|dir| dir.join(Log::Window.file()))
}

/// Starts logging, in a file only the user can read: it names their disks. A
/// desktop launch has no terminal, and a Windows build no console,
/// so stderr alone would reach nobody. `RUST_LOG` replaces the default filter.
pub fn init(log: Log) {
    // iced and wgpu are chatty at info, so only their warnings are kept.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(concat!("warn,", env!("CARGO_CRATE_NAME"), "=info")));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false);

    match paths::data_dir(NAME).and_then(|dir| open(log, &dir.join(log.file()))) {
        Ok(file) => builder
            .with_writer(Mutex::new(file).and(std::io::stderr))
            .init(),
        Err(error) => {
            builder.with_writer(std::io::stderr).init();
            tracing::warn!("no log file, stderr only: {error}");
        }
    }
}

/// The window starts its file over. Two passes may write at the same time, one
/// to say that the other is under way, so theirs goes on until it is too long.
fn open(log: Log, path: &Path) -> io::Result<File> {
    const LONGEST: u64 = 1_000_000;
    if log == Log::Window || path.metadata().is_ok_and(|file| file.len() > LONGEST) {
        files::remove(path)?;
    }
    files::open_private(File::options().create(true).append(true), path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_second_pass_does_not_empty_the_log_of_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("run.log");
        let read = || std::fs::read_to_string(&path).unwrap();
        let mut first = open(Log::Run, &path).unwrap();
        writeln!(first, "one").unwrap();
        let mut second = open(Log::Run, &path).unwrap();
        writeln!(second, "two").unwrap();
        writeln!(first, "three").unwrap();
        assert_eq!(read(), "one\ntwo\nthree\n");

        drop((first, second));
        std::fs::write(&path, vec![b'x'; 1_000_001]).unwrap();
        writeln!(open(Log::Run, &path).unwrap(), "four").unwrap();
        assert_eq!(read(), "four\n");
        open(Log::Window, &path).unwrap();
        assert_eq!(read(), "");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
