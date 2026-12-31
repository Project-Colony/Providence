//! Where the engine keeps its files.

use super::ssh::Keys;
use crate::NAME;
use colony_ui::paths::locate;
use std::io;
use std::path::{Path, PathBuf};

/// The name of the file with [`crate::engine::settings::Settings`].
pub const SETTINGS_FILE: &str = "backup.json";

/// The folders of the engine. The tests point it at a temporary folder.
#[derive(Debug, Clone)]
pub struct Places {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
    bin: PathBuf,
}

impl Places {
    /// The Colony folders of this user. Creates nothing.
    pub fn of_user() -> io::Result<Self> {
        Ok(Self {
            config: locate::config_dir(NAME)?,
            data: locate::data_dir(NAME)?,
            cache: locate::cache_dir(NAME)?,
            bin: dirs::data_dir()
                .ok_or(io::ErrorKind::NotFound)?
                .join("Trash"),
        })
    }

    /// All its folders inside `root`, under the names they have for real.
    pub fn inside(root: PathBuf) -> Self {
        let folder = |kind: &str| root.join(kind).join(NAME);
        Self {
            config: folder("config"),
            data: folder("data"),
            cache: folder("cache"),
            bin: root.join("bin"),
        }
    }

    /// What to copy and where: [`crate::engine::settings::Settings`].
    pub fn settings(&self) -> PathBuf {
        self.config.join(SETTINGS_FILE)
    }

    /// The same, for the copies, where the file above has another name.
    pub fn settings_twin(&self) -> PathBuf {
        self.data.join(SETTINGS_FILE)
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

    /// The size of what is not copied: [`crate::engine::outside::Sizes`].
    pub fn sizes(&self) -> PathBuf {
        self.data.join("sizes.json")
    }

    /// What a repository was seen to hold:
    /// [`crate::engine::presence::Presence`]. One file for each destination, as
    /// the window and a pass may look at two of them at once.
    pub fn presence(&self, destination: &str) -> PathBuf {
        self.data.join("seen").join(format!("{destination}.json"))
    }

    /// The copies the user agreed to remove from a destination:
    /// [`crate::engine::cleaning::Agreed`].
    pub fn cleaning(&self, destination: &str) -> PathBuf {
        self.data
            .join("cleaning")
            .join(format!("{destination}.json"))
    }

    /// The key for the servers that receive copies, and what is known of them.
    pub fn ssh(&self) -> Keys {
        Keys::new(self.data.join("ssh"))
    }

    /// The icon, for the notifications.
    pub fn icon(&self) -> PathBuf {
        self.data.join("icon.png")
    }

    /// Its date is the last time the user heard that a pass cannot work.
    pub fn trouble(&self) -> PathBuf {
        self.data.join("trouble")
    }

    /// The work under way: [`crate::engine::progress::Running`].
    pub fn running(&self) -> PathBuf {
        self.data.join("running.json")
    }

    /// Held by the one process that copies.
    pub fn lock(&self) -> PathBuf {
        self.data.join("run.lock")
    }

    /// Held by the window while it reads the copies of a destination.
    pub fn reading(&self, destination: &str) -> PathBuf {
        self.data
            .join("reading")
            .join(format!("{destination}.lock"))
    }

    /// Held by the one window.
    pub fn window_lock(&self) -> PathBuf {
        self.data.join("window.lock")
    }

    /// Present while a second launch asks the window to come forward.
    pub fn show(&self) -> PathBuf {
        self.data.join("show")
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

    /// The names of all the files of a repository:
    /// [`crate::engine::catalogue::Catalogue`]. It can be made again.
    pub fn catalogues(&self) -> PathBuf {
        self.cache.join("catalogue")
    }

    /// What was put back in place, to undo it:
    /// [`crate::engine::put_back::Journal`].
    pub fn put_back(&self) -> PathBuf {
        self.data.join("put-back.json")
    }

    /// Held while files are put back or taken away again.
    pub fn put_back_lock(&self) -> PathBuf {
        self.data.join("put-back.lock")
    }

    /// The bin of the user, for the files of the home folder.
    pub fn bin(&self) -> &Path {
        &self.bin
    }

    /// Where a restore test puts its files for a moment.
    pub fn restore_test(&self) -> PathBuf {
        self.cache.join("restore-test")
    }
}
