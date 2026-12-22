//! Where the engine keeps its files.

use crate::NAME;
use colony_ui::paths::locate;
use std::io;
use std::path::PathBuf;

/// The folders of the engine. The tests point it at a temporary folder.
#[derive(Debug, Clone)]
pub struct Places {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
}

impl Places {
    /// The Colony folders of this user. Creates nothing.
    pub fn of_user() -> io::Result<Self> {
        Ok(Self {
            config: locate::config_dir(NAME)?,
            data: locate::data_dir(NAME)?,
            cache: locate::cache_dir(NAME)?,
        })
    }

    /// All three folders inside `root`.
    pub fn inside(root: PathBuf) -> Self {
        Self {
            config: root.join("config"),
            data: root.join("data"),
            cache: root.join("cache"),
        }
    }

    /// What to copy and where: [`crate::engine::settings::Settings`].
    pub fn settings(&self) -> PathBuf {
        self.config.join("backup.json")
    }

    /// Every past pass: [`crate::engine::history::History`].
    pub fn history(&self) -> PathBuf {
        self.data.join("history.json")
    }

    /// When the timer last ran: [`crate::engine::run::Heartbeat`].
    pub fn heartbeat(&self) -> PathBuf {
        self.data.join("heartbeat.json")
    }

    /// The cache folders left out: [`crate::engine::caches::Scan`].
    pub fn scan(&self) -> PathBuf {
        self.data.join("skipped-caches.json")
    }

    /// The work under way: [`crate::engine::progress::Running`].
    pub fn running(&self) -> PathBuf {
        self.data.join("running.json")
    }

    /// Held by the one process that copies.
    pub fn lock(&self) -> PathBuf {
        self.data.join("run.lock")
    }

    /// What the window asked for: [`crate::engine::request::Request`].
    pub fn requests(&self) -> PathBuf {
        self.data.join("requests")
    }

    /// Present while the window asks the running pass to stop.
    pub fn stop(&self) -> PathBuf {
        self.data.join("stop")
    }

    /// The part of restic's cache that speeds up reading a repository.
    pub fn restic_cache(&self) -> PathBuf {
        self.cache.join("restic")
    }

    /// Where a restore test puts its files for a moment.
    pub fn restore_test(&self) -> PathBuf {
        self.cache.join("restore-test")
    }
}
