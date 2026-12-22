//! The log: a file in the data directory, and stderr.

use crate::NAME;
use colony_ui::paths;
use std::fs::File;
use std::path::PathBuf;
use std::sync::Mutex;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::MakeWriterExt;

/// Who writes. The hourly pass has a file of its own: it would empty that of
/// the window.
#[derive(Debug, Clone, Copy)]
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

/// Starts logging, in a file that holds one run and starts empty at each
/// launch. A desktop launch has no terminal, and a Windows build no console,
/// so stderr alone would reach nobody. `RUST_LOG` replaces the default filter.
pub fn init(log: Log) {
    // iced and wgpu are chatty at info, so only their warnings are kept.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(concat!("warn,", env!("CARGO_CRATE_NAME"), "=info")));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false);

    match paths::data_dir(NAME).and_then(|dir| File::create(dir.join(log.file()))) {
        Ok(file) => builder
            .with_writer(Mutex::new(file).and(std::io::stderr))
            .init(),
        Err(error) => {
            builder.with_writer(std::io::stderr).init();
            tracing::warn!("no log file, stderr only: {error}");
        }
    }
}
