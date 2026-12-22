//! One pass of `providence run`: do what is due, write down what happened, and
//! tell the user when it matters.
//!
//! The pass is the only writer of the history. The window asks through
//! [`super::request`] and reads through [`super::status`].

use super::caches::{self, Scan};
use super::due::{self, State};
use super::failure::Failure;
use super::files;
use super::history::{Entry, History, Outcome, Task};
use super::keyring;
use super::notice::{self, Notice};
use super::places::Places;
use super::progress::{self, Reporter};
use super::repository::{self, Repository};
use super::request;
use super::restic::{Cancel, Restic};
use super::restore_test;
use super::settings::{Destination, Settings};
use jiff::{Timestamp, ZonedDateTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

/// Proof that the timer works, and what the user was told. Written by each
/// pass, even one with nothing to do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heartbeat {
    pub last_pass: Option<Timestamp>,
    /// The last notification about each destination.
    pub notified: BTreeMap<String, Timestamp>,
}

impl Heartbeat {
    pub fn load(places: &Places) -> io::Result<Self> {
        files::load(&places.heartbeat())
    }
}

/// How a pass ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// Nothing failed. Waiting for a disk is not a failure.
    Fine,
    /// At least one destination is in the state [`State::Failed`].
    Failed,
    /// Another pass is under way; this one did nothing.
    AlreadyRunning,
}

/// Runs one pass, and more while the window asks for more. `notify` shows a
/// notification.
pub fn run(
    places: &Places,
    notify: &dyn Fn(&Notice) -> Result<(), String>,
) -> Result<Pass, Failure> {
    let Some(lock) = take_lock(places)? else {
        return Ok(Pass::AlreadyRunning);
    };

    let mut history = History::open(places)?;
    note_cut_short(places, &mut history)?;
    files::remove(&places.stop())?;

    let cancel = Cancel::default();
    let (done, wait) = mpsc::channel::<()>();
    let watcher = thread::spawn({
        let (stop, cancel) = (places.stop(), cancel.clone());
        // Until `done` is dropped, look for a stop request.
        move || {
            while wait.recv_timeout(Duration::from_millis(300)) == Err(RecvTimeoutError::Timeout) {
                if stop.exists() {
                    cancel.stop();
                }
            }
        }
    });

    let result = passes(places, &mut history, &cancel, notify);

    drop(done);
    let _ = watcher.join();
    let _ = files::remove(&places.stop());
    drop(lock);
    result
}

fn passes(
    places: &Places,
    history: &mut History,
    cancel: &Cancel,
    notify: &dyn Fn(&Notice) -> Result<(), String>,
) -> Result<Pass, Failure> {
    let mut asked = request::take(places)?;
    loop {
        let settings = Settings::load(places)?;
        let mut pass = OnePass {
            places,
            settings: &settings,
            history,
            cancel,
            scanned: false,
        };
        for destination in settings.destinations.iter().filter(|d| d.is_ready()) {
            if !cancel.is_stopped() {
                pass.serve(destination, &asked)?;
            }
        }

        let failed = finish(places, &settings, history, notify)?;
        asked = request::take(places)?;
        if asked.is_empty() || cancel.is_stopped() {
            return Ok(if failed { Pass::Failed } else { Pass::Fine });
        }
    }
}

/// The lock ends with the process, so a killed pass leaves none behind.
fn take_lock(places: &Places) -> io::Result<Option<File>> {
    let path = places.lock();
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let file = File::options().create(true).append(true).open(path)?;
    // The window holds a shared lock for an instant when it looks at the
    // activity. That must not cost an hour.
    for _ in 0..5 {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(100)),
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
    }
    Ok(None)
}

/// A task that was under way when its process disappeared goes to the history.
fn note_cut_short(places: &Places, history: &mut History) -> Result<(), Failure> {
    // This process holds the lock, so whatever is written there is over.
    if let Some(running) = progress::left_behind(places) {
        history.add(running.cut_short());
        history.save(places)?;
        files::remove(&places.running())?;
    }
    Ok(())
}

struct OnePass<'a> {
    places: &'a Places,
    settings: &'a Settings,
    history: &'a mut History,
    cancel: &'a Cancel,
    /// The skipped caches were listed during this pass.
    scanned: bool,
}

impl OnePass<'_> {
    /// Does what is due, or was asked for, at one destination.
    fn serve(&mut self, destination: &Destination, asked: &[(String, Task)]) -> io::Result<()> {
        let now = ZonedDateTime::now();
        let id = &destination.id;
        let is_asked = |task| {
            asked
                .iter()
                .any(|(other, what)| other == id && *what == task)
        };

        // Opened once, and only if there is something to do: it needs the
        // password.
        let mut repository = None;
        if is_asked(Task::Copy) || due::copy_is_due(destination, self.history, &now) {
            self.attempt(destination, Task::Copy, &mut repository)?;
        }
        // Whatever stopped the copy would stop the checks too.
        let copied = !matches!(
            self.history.last(id, Task::Copy),
            None | Some(Entry {
                outcome: Outcome::Failed(_),
                ..
            })
        );
        for task in [Task::RestoreTest, Task::ReadCheck] {
            let due = copied
                && repository::is_present(&destination.path)
                && due::check_is_due(task, id, self.history, &now);
            if (is_asked(task) || due) && !self.cancel.is_stopped() {
                self.attempt(destination, task, &mut repository)?;
            }
        }
        Ok(())
    }

    /// Runs one task and writes its result down, whatever it is.
    fn attempt(
        &mut self,
        destination: &Destination,
        task: Task,
        open_repository: &mut Option<Repository>,
    ) -> io::Result<()> {
        let started = Timestamp::now();
        let mut reporter = Reporter::start(self.places, &destination.id, task, started);
        tracing::info!("{task:?} on {} starts", destination.path.display());

        let result = match open_repository.take() {
            Some(open) => Ok(open),
            None => open(self.places, self.settings, destination, self.cancel),
        }
        .and_then(|open| {
            let result = self.perform(destination, task, &open, &mut reporter);
            *open_repository = Some(open);
            result
        })
        .map_err(|failure| {
            // A disk unplugged in the middle makes restic report missing
            // files, which would pass for a damaged repository.
            if !failure.is_wait() && !repository::is_present(&destination.path) {
                Failure::DestinationAbsent
            } else {
                failure
            }
        });
        match &result {
            Ok(_) => tracing::info!("{task:?} done"),
            Err(failure) => tracing::warn!("{task:?} failed: {failure:?}"),
        }

        self.history.add(Entry {
            destination: destination.id.clone(),
            task,
            started,
            ended: Timestamp::now(),
            outcome: result.unwrap_or_else(Outcome::Failed),
            attempts: 1,
        });
        self.history.save(self.places)?;
        reporter.finish();
        Ok(())
    }

    fn perform(
        &mut self,
        destination: &Destination,
        task: Task,
        repository: &Repository,
        reporter: &mut Reporter<'_>,
    ) -> Result<Outcome, Failure> {
        if task == Task::Copy {
            self.list_caches();
        }
        let last_copy = self
            .history
            .last_copy(&destination.id)
            .map(|(_, copy)| copy);
        match task {
            Task::Copy => {
                let mut copy = repository
                    .copy(self.settings, self.cancel, |amount| reporter.report(amount))?;
                if let Some(previous) = last_copy {
                    copy.drops = copy.drops_since(previous);
                }
                Ok(Outcome::Copied(copy))
            }
            Task::RestoreTest => {
                let copy = last_copy.ok_or(Failure::NothingToCopy)?;
                restore_test::run(
                    repository,
                    &copy.snapshot,
                    &self.places.restore_test(),
                    self.cancel,
                )
                .map(Outcome::Tested)
            }
            Task::ReadCheck => {
                let part = due::next_part(&destination.id, self.history);
                repository.check(part, self.cancel)?;
                Ok(Outcome::Checked { part })
            }
        }
    }

    /// Lists the caches restic is about to skip, once per pass.
    fn list_caches(&mut self) {
        if self.scanned {
            return;
        }
        self.scanned = true;
        let saved = caches::scan(self.settings, self.cancel, |_| {})
            .map_or(Ok(()), |scan: Scan| scan.save(self.places));
        if let Err(error) = saved {
            tracing::warn!("cannot save the list of skipped caches: {error}");
        }
    }
}

/// Opens the repository of a destination, after making sure that it is there,
/// that the password opens it, and that it is the right one.
pub fn open(
    places: &Places,
    settings: &Settings,
    destination: &Destination,
    cancel: &Cancel,
) -> Result<Repository, Failure> {
    if !repository::is_present(&destination.path) {
        return Err(Failure::DestinationAbsent);
    }
    let repository = Repository {
        restic: Restic::find(settings.restic.as_deref())?,
        address: destination.path.clone(),
        password: keyring::load(&destination.id)?,
        cache: places.restic_cache(),
    };
    let id = repository.id(cancel)?;
    if destination.repository.as_ref() != Some(&id) {
        return Err(Failure::WrongRepository);
    }
    Ok(repository)
}

/// The end of a pass: the heartbeat, and the notifications. Tells whether a
/// destination is in failure.
fn finish(
    places: &Places,
    settings: &Settings,
    history: &History,
    notify: &dyn Fn(&Notice) -> Result<(), String>,
) -> Result<bool, Failure> {
    let now = ZonedDateTime::now();
    let mut heartbeat = Heartbeat::load(places).unwrap_or_else(|error| {
        tracing::warn!("cannot read the heartbeat, starting a new one: {error}");
        Heartbeat::default()
    });
    heartbeat.last_pass = Some(now.timestamp());

    let mut failed = false;
    for destination in settings.destinations.iter().filter(|d| d.is_ready()) {
        let verdict = due::verdict(destination, history, &now);
        failed |= verdict.state == State::Failed;

        let last = heartbeat.notified.get(&destination.id).copied();
        if let Some(notice) = notice::for_verdict(destination, &verdict, last, &now) {
            match notify(&notice) {
                Ok(()) => {
                    heartbeat
                        .notified
                        .insert(destination.id.clone(), now.timestamp());
                }
                // Tried again in an hour.
                Err(error) => tracing::warn!("cannot show a notification: {error}"),
            }
        }
    }
    files::save(&places.heartbeat(), &heartbeat)?;
    Ok(failed)
}
