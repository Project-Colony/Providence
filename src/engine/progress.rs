//! The work under way, written by the process that does it and read by the
//! window.

use super::failure::Failure;
use super::files;
use super::history::{Entry, Outcome, Task};
use super::places::Places;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::fs::{File, TryLockError};
use std::time::{Duration, Instant};

/// How far a copy or a restore has come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Amount {
    /// From 0 to 1.
    pub part: f32,
    pub files: u64,
    pub files_total: u64,
    pub bytes: u64,
    pub bytes_total: u64,
    pub seconds_left: Option<u64>,
}

/// What the running pass is doing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Running {
    pub destination: String,
    /// `None` while the names of the copied files go to the search.
    pub task: Option<Task>,
    pub started: Timestamp,
    pub amount: Amount,
}

/// What `running.json` and the lock say together.
#[derive(Debug, Clone, PartialEq)]
pub enum Activity {
    Idle,
    /// A pass is under way. `None` between two tasks.
    Running(Option<Running>),
    /// The process that did this is gone and never said how it ended.
    CutShort(Running),
}

/// Reads the state of the running pass, from another process.
pub fn activity(places: &Places) -> Activity {
    if is_locked(places) {
        return Activity::Running(left_behind(places));
    }
    left_behind(places).map_or(Activity::Idle, Activity::CutShort)
}

/// The content of `running.json`: the current task, or the one that was cut
/// short if no pass is under way.
pub fn left_behind(places: &Places) -> Option<Running> {
    files::load(&places.running()).unwrap_or_else(|error| {
        tracing::warn!("cannot read the progress: {error}");
        None
    })
}

impl Running {
    /// The history entry of a task whose process disappeared. The search goes on
    /// from where it was, and is no news.
    pub fn cut_short(self) -> Option<Entry> {
        Some(Entry {
            destination: self.destination,
            task: self.task?,
            started: self.started,
            ended: self.started,
            outcome: Outcome::Failed(Failure::Interrupted),
            attempts: 1,
        })
    }
}

/// The system releases the lock when its process ends, however it ends.
fn is_locked(places: &Places) -> bool {
    File::open(places.lock())
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

/// Writes `running.json` during one task, at most twice a second.
pub struct Reporter<'a> {
    places: &'a Places,
    running: Running,
    written: Option<Instant>,
}

impl<'a> Reporter<'a> {
    pub fn start(
        places: &'a Places,
        destination: &str,
        task: Option<Task>,
        started: Timestamp,
    ) -> Self {
        let mut reporter = Self {
            places,
            running: Running {
                destination: destination.to_string(),
                task,
                started,
                amount: Amount::default(),
            },
            written: None,
        };
        reporter.report(Amount::default());
        reporter
    }

    pub fn report(&mut self, amount: Amount) {
        const PAUSE: Duration = Duration::from_millis(500);
        if self
            .written
            .is_some_and(|written| written.elapsed() < PAUSE)
        {
            return;
        }
        self.running.amount = amount;
        self.written = Some(Instant::now());
        // Progress that cannot be shown is no reason to stop a copy.
        if let Err(error) = files::save_volatile(&self.places.running(), &self.running) {
            tracing::warn!("cannot write the progress: {error}");
        }
    }

    /// The task ended, well or badly, and its result is in the history.
    pub fn finish(self) {
        if let Err(error) = files::remove(&self.places.running()) {
            tracing::warn!("cannot remove the progress: {error}");
        }
    }
}
