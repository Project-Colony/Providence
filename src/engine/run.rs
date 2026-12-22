//! One pass of `providence run`: do what is due, write down what happened, and
//! tell the user when it matters.
//!
//! The pass is the only writer of the history. The window asks through
//! [`super::request`] and reads through [`super::status`].

use super::caches::{self, Scan};
use super::disk;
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
use super::status::DestinationStatus;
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
    /// The last notification about the state of each destination.
    pub notified: BTreeMap<String, Timestamp>,
    /// The last one about files that disappeared, for each destination.
    pub warned: BTreeMap<String, Timestamp>,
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

/// Shows a notification.
type Notify<'a> = &'a dyn Fn(&Notice) -> Result<(), String>;

/// Runs one pass, and more while the window asks for more.
///
/// An error means that Providence cannot work on this computer: settings that
/// cannot be read, notes that cannot be written. Nobody reads the log of a
/// timer, so the user hears of that too.
pub fn run(places: &Places, notify: Notify<'_>) -> Result<Pass, Failure> {
    let result = run_alone(places, notify);
    match &result {
        Ok(Pass::AlreadyRunning) => {}
        Ok(Pass::Fine | Pass::Failed) => {
            let _ = files::remove(&places.trouble());
        }
        Err(failure) => tell_trouble(places, failure, notify),
    }
    result
}

fn run_alone(places: &Places, notify: Notify<'_>) -> Result<Pass, Failure> {
    let Some(lock) = take_lock(places).map_err(of_this_computer)? else {
        return Ok(Pass::AlreadyRunning);
    };

    let mut history = History::open(places).map_err(of_this_computer)?;
    let mut unsaved = None;
    if let Err(error) = note_cut_short(places, &mut history) {
        unsaved = Some(of_this_computer(error));
    }
    files::remove(&places.stop()).map_err(of_this_computer)?;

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

    let result = passes(places, &mut history, &mut unsaved, &cancel, notify);

    drop(done);
    let _ = watcher.join();
    let _ = files::remove(&places.stop());
    drop(lock);
    result
}

/// A disk that is full or read-only below the files of Providence, and not
/// below the copies.
fn of_this_computer(error: io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Failure::HomeFull,
        _ => Failure::File {
            detail: error.to_string(),
        },
    }
}

/// Tells the user, once a day, that no pass can do its work. The settings and
/// the heartbeat may be what cannot be read or written, so the day is the date
/// of an empty file, which a full disk still accepts.
fn tell_trouble(places: &Places, failure: &Failure, notify: Notify<'_>) {
    let now = ZonedDateTime::now();
    let last = fs::metadata(places.trouble())
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| Timestamp::try_from(time).ok());
    if last.is_some_and(|last| due::days_since(last, &now) == 0) {
        return;
    }
    if let Err(error) = notify(&notice::for_trouble(failure)) {
        tracing::warn!("cannot show a notification: {error}");
        return;
    }
    let told = File::create(places.trouble())
        .and_then(|file| file.set_modified(std::time::SystemTime::now()));
    if let Err(error) = told {
        tracing::warn!("cannot remember that the user was told: {error}");
    }
}

/// `unsaved` receives what stops Providence from writing its own files. The
/// copies go on: they are worth more than the notes about them.
fn passes(
    places: &Places,
    history: &mut History,
    unsaved: &mut Option<Failure>,
    cancel: &Cancel,
    notify: Notify<'_>,
) -> Result<Pass, Failure> {
    let mut asked = request::take(places).map_err(of_this_computer)?;
    loop {
        let settings = Settings::load(places)?;
        let mut pass = OnePass {
            places,
            settings: &settings,
            history,
            unsaved,
            cancel,
            scanned: false,
        };
        for destination in settings.destinations.iter().filter(|d| d.is_ready()) {
            if !cancel.is_stopped() {
                pass.serve(destination, &asked);
            }
        }

        if unsaved.is_none() {
            *unsaved = finish(places, &settings, history, notify).err();
        }
        let failed = has_failed(&settings, history);
        asked = request::take(places).map_err(of_this_computer)?;
        if asked.is_empty() || cancel.is_stopped() {
            if let Some(failure) = unsaved.take() {
                return Err(failure);
            }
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
    // Not opened to append: Windows refuses to lock such a file.
    let file = files::open_private(File::options().create(true).write(true), &path)?;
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
fn note_cut_short(places: &Places, history: &mut History) -> io::Result<()> {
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
    unsaved: &'a mut Option<Failure>,
    cancel: &'a Cancel,
    /// The skipped caches were listed during this pass.
    scanned: bool,
}

impl OnePass<'_> {
    /// Does what is due, or was asked for, at one destination.
    fn serve(&mut self, destination: &Destination, asked: &[(String, Task)]) {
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
        let folders = repository::expected(self.settings);
        if is_asked(Task::Copy) || due::copy_is_due(destination, self.history, &folders, &now) {
            self.attempt(destination, Task::Copy, &mut repository);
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
                self.attempt(destination, task, &mut repository);
            }
        }
    }

    /// Runs one task and writes its result down, whatever it is.
    fn attempt(
        &mut self,
        destination: &Destination,
        task: Task,
        open_repository: &mut Option<Repository>,
    ) {
        let started = Timestamp::now();
        let mut reporter = Reporter::start(self.places, &destination.id, task, started);
        tracing::info!("{task:?} on {} starts", destination.path.display());

        let result = match open_repository.take() {
            Some(open) => Ok(open),
            None => open(self.places, self.settings, destination, self.cancel),
        }
        .and_then(|open| {
            let result = self.perform(destination, task, started, &open, &mut reporter);
            *open_repository = Some(open);
            result
        })
        .map_err(|failure| {
            // A disk unplugged in the middle makes restic report missing
            // files, which would pass for a damaged repository.
            if !failure.is_wait() && !repository::is_present(&destination.path) {
                Failure::DestinationAbsent
            } else if failure == Failure::DiskFull {
                fuller(self.places, destination)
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
        if let Err(error) = self.history.save(self.places) {
            tracing::warn!("cannot save the history: {error}");
            *self.unsaved = Some(of_this_computer(error));
        }
        reporter.finish();
    }

    fn perform(
        &mut self,
        destination: &Destination,
        task: Task,
        started: Timestamp,
        repository: &Repository,
        reporter: &mut Reporter<'_>,
    ) -> Result<Outcome, Failure> {
        if task == Task::Copy {
            self.list_caches();
        }
        match task {
            Task::Copy => {
                let mut copy = repository
                    .copy(self.settings, self.cancel, |amount| reporter.report(amount))?;
                let accepted = &self.settings.accepted_drops;
                copy.drops = self
                    .history
                    .drops(&destination.id, &copy, accepted, started);
                Ok(Outcome::Copied(copy))
            }
            Task::RestoreTest => {
                let last_copy = self.history.last_copy(&destination.id);
                let (_, copy) = last_copy.ok_or(Failure::NothingToCopy)?;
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

/// restic says that a disk is full and not which one: the one of the copies, or
/// the one of its temporary files and its cache.
fn fuller(places: &Places, destination: &Destination) -> Failure {
    let cache = places.restic_cache();
    let of_restic = [cache.as_path(), &std::env::temp_dir()]
        .into_iter()
        .filter_map(|folder| folder.ancestors().find_map(disk::free_space))
        .min();
    match (of_restic, disk::free_space(&destination.path)) {
        (Some(here), Some(there)) if here < there => Failure::HomeFull,
        _ => Failure::DiskFull,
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
        password: keyring::load(&destination.id, cancel)?,
        cache: places.restic_cache(),
    };
    let id = repository.id(cancel)?;
    if destination.repository.as_ref() != Some(&id) {
        return Err(Failure::WrongRepository);
    }
    Ok(repository)
}

/// Is a destination in failure?
fn has_failed(settings: &Settings, history: &History) -> bool {
    let now = ZonedDateTime::now();
    settings
        .destinations
        .iter()
        .filter(|one| one.is_ready())
        .any(|one| due::verdict(one, history, &[], &now).state == State::Failed)
}

/// The end of a pass: the heartbeat, and the notifications.
fn finish(
    places: &Places,
    settings: &Settings,
    history: &History,
    notify: Notify<'_>,
) -> Result<(), Failure> {
    let now = ZonedDateTime::now();
    let mut heartbeat = Heartbeat::load(places).unwrap_or_else(|error| {
        tracing::warn!("cannot read the heartbeat, starting a new one: {error}");
        Heartbeat::default()
    });
    heartbeat.last_pass = Some(now.timestamp());
    // Before the notifications: when this cannot be written down, they would
    // come back every hour.
    let save = |heartbeat: &Heartbeat| {
        files::save(&places.heartbeat(), heartbeat).map_err(of_this_computer)
    };
    save(&heartbeat)?;

    let show = |notice: Option<Notice>, id: &str, told: &mut BTreeMap<String, Timestamp>| {
        let Some(notice) = notice else {
            return;
        };
        match notify(&notice) {
            Ok(()) => {
                told.insert(id.to_string(), now.timestamp());
            }
            // Tried again in an hour.
            Err(error) => tracing::warn!("cannot show a notification: {error}"),
        }
    };
    for status in DestinationStatus::all(settings, history, &now) {
        let destination = &status.destination;
        let id = &destination.id;
        let last = heartbeat.notified.get(id).copied();
        let notice = notice::for_verdict(destination, &status.verdict, last, &now);
        show(notice, id, &mut heartbeat.notified);

        let last = heartbeat.warned.get(id).copied();
        let notice = status
            .last_copy
            .and_then(|(_, copy)| notice::for_losses(&copy, last, &now));
        show(notice, id, &mut heartbeat.warned);
    }
    save(&heartbeat)
}
