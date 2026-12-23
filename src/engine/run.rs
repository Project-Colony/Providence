//! One pass of `providence run`: do what is due, write down what happened, and
//! tell the user when it matters.
//!
//! The pass is the only writer of the history. The window asks through
//! [`super::request`] and reads through [`super::status`].

use super::caches::{self, Scan};
use super::catalogue::{self, Catalogue};
use super::cleaning::{self, Agreed, Facts, Leaving, Obstacle};
use super::disk::{self, Space};
use super::due::{self, State};
use super::failure::Failure;
use super::files;
use super::history::{Copy, Entry, History, Known, Outcome, Task};
use super::keyring;
use super::messages::Snapshot;
use super::notice::{self, Notice};
use super::places::Places;
use super::presence::{self, Presence};
use super::progress::{self, Reporter};
use super::put_back;
use super::reach::{self, Left, Reached};
use super::reading;
use super::repository::{self, Extras, Repository};
use super::request::{self, Asked};
use super::restic::{Cancel, Restic};
use super::restore_test::{self, Plan};
use super::room;
use super::settings::{Destination, DiskKind, Settings};
use super::sources::{self, Sources};
use super::status::DestinationStatus;
use super::upheaval::{self, Differences};
use super::uptime::Awake;
use super::volume::{Devices, Standing, Volume};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

/// Proof that the timer works, and what the user was told. Written by each
/// pass, even one with nothing to do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heartbeat {
    pub last_pass: Option<Timestamp>,
    /// The same moment on the clock that stops while the computer sleeps.
    pub awake: Option<Awake>,
    /// The last notification about the state of each destination.
    pub notified: BTreeMap<String, Timestamp>,
    /// The last one about files that disappeared, for each destination.
    pub warned: BTreeMap<String, Timestamp>,
    /// When the user heard that a disk is nearly full. Forgotten once it has
    /// room again.
    pub filling: BTreeMap<String, Timestamp>,
    /// The copies that wait for the end of a game, and since when.
    pub put_off: BTreeMap<String, Timestamp>,
    /// How each disk was left after its last copy.
    pub left: BTreeMap<String, Departure>,
    /// The disks Providence mounted and has not unmounted yet. Written before the
    /// mount: a pass that is killed leaves one behind, and the next lets it go.
    pub mounted: BTreeMap<String, OurMount>,
}

/// A file system that Providence mounted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OurMount {
    pub uuid: String,
    /// Nothing stays mounted when the computer starts again.
    pub at: Option<Awake>,
}

impl OurMount {
    fn is_of(&self, destination: &Destination) -> bool {
        let is_it = |volume: &Volume| volume.uuid == self.uuid;
        let is_same_start = |(then, now): (&Awake, Awake)| now.is_same_start(then);
        destination.volume.as_ref().is_some_and(is_it)
            && self.at.as_ref().zip(Awake::now()).is_none_or(is_same_start)
    }
}

/// The end of the work on a disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Departure {
    pub at: Timestamp,
    pub how: Left,
}

impl Heartbeat {
    pub fn load(places: &Places) -> io::Result<Self> {
        files::load(&places.heartbeat())
    }

    /// Has the hourly timer missed its passes, on a computer that was on?
    pub fn is_silent(&self, now: Timestamp, awake: Option<&Awake>) -> bool {
        const PATIENCE: i64 = 3 * 3600;
        let Some(last) = self.last_pass else {
            return false;
        };
        let seconds = now.as_second() - last.as_second();
        seconds > PATIENCE
            && awake.is_none_or(|awake| awake.since(self.awake.as_ref()) > PATIENCE as u64)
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

/// The session a pass runs in. The tests have their own.
#[derive(Clone, Copy)]
pub struct Session<'a> {
    pub notify: Notify<'a>,
    /// Is a game running?
    pub is_playing: &'a dyn Fn() -> bool,
}

/// Runs one pass, and more while the window asks for more.
///
/// An error means that Providence cannot work on this computer: settings that
/// cannot be read, notes that cannot be written. Nobody reads the log of a
/// timer, so the user hears of that too.
pub fn run(places: &Places, session: Session<'_>) -> Result<Pass, Failure> {
    let result = run_alone(places, session);
    match &result {
        Ok(Pass::AlreadyRunning) => {}
        Ok(Pass::Fine | Pass::Failed) => {
            let _ = files::remove(&places.trouble());
        }
        Err(failure) => tell_trouble(places, failure, session.notify),
    }
    result
}

fn run_alone(places: &Places, session: Session<'_>) -> Result<Pass, Failure> {
    let Some(lock) = take_lock(places).map_err(of_this_computer)? else {
        request::ask_again(places).map_err(of_this_computer)?;
        return Ok(Pass::AlreadyRunning);
    };

    // What a window that was killed left among the files of the user. The next one may
    // be days away.
    if let Err(error) = put_back::recover(places) {
        tracing::warn!("cannot clean up after the last put back: {error}");
    }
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

    let result = passes(places, &mut history, &mut unsaved, &cancel, session);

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
    session: Session<'_>,
) -> Result<Pass, Failure> {
    let mut asked = request::take(places).map_err(of_this_computer)?;
    loop {
        let mut settings = Settings::load(places)?;
        Devices::default().follow(&mut settings);
        if let Err(error) = catalogue::tidy(places, &settings) {
            tracing::warn!("cannot remove an old catalogue: {error}");
        }
        let mut heartbeat = Heartbeat::load(places).unwrap_or_else(|error| {
            tracing::warn!("cannot read the heartbeat, starting a new one: {error}");
            Heartbeat::default()
        });
        // What was unmounted since is nobody's.
        heartbeat.mounted.retain(|id, mount| {
            let destination = settings.destination(id);
            destination.is_some_and(|one| mount.is_of(one) && one.address.is_there())
        });
        asked.begin(|id| settings.destination(id).is_some_and(Destination::is_ready));
        let mut pass = OnePass {
            places,
            settings: &settings,
            history,
            unsaved,
            cancel,
            session,
            heartbeat: &mut heartbeat,
            asked: &mut asked,
            scan: None,
        };
        for destination in settings.destinations.iter().filter(|d| d.is_ready()) {
            if !cancel.is_stopped() {
                pass.serve(destination);
            }
        }

        if unsaved.is_none() {
            *unsaved = finish(places, &settings, history, &mut heartbeat, session.notify).err();
        }
        let failed = has_failed(&settings, history);
        asked.add(request::take(places).map_err(of_this_computer)?);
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
        if let Some(entry) = running.cut_short() {
            history.add(entry);
            history.save(places)?;
        }
        files::remove(&places.running())?;
    }
    Ok(())
}

/// The last look at each repository, by destination, and what one of them holds now.
type Looks = (BTreeMap<String, Presence>, Vec<Snapshot>);

struct OnePass<'a> {
    places: &'a Places,
    settings: &'a Settings,
    history: &'a mut History,
    unsaved: &'a mut Option<Failure>,
    cancel: &'a Cancel,
    session: Session<'a>,
    heartbeat: &'a mut Heartbeat,
    /// What the user asked for, and is not done yet.
    asked: &'a mut Asked,
    /// What the chosen folders held during this pass.
    scan: Option<Scan>,
}

impl<'a> OnePass<'a> {
    /// Does what is due, or was asked for, at one destination.
    fn serve(&mut self, destination: &Destination) {
        const CHECKS: [Task; 2] = [Task::RestoreTest, Task::ReadCheck];
        let now = ZonedDateTime::now();
        let id = &destination.id;
        let folders = sources::expected(self.settings);
        let known = self.still_there(id);
        let copy_is_due = due::copy_is_due(destination, &known, &folders, &now);
        let check_is_due =
            |pass: &Self, task| pass.can_check(&known, id) && pass.check_is_due(task, id, &now);
        let is_due = copy_is_due || CHECKS.iter().any(|task| check_is_due(self, *task));
        let must_clean = |pass: &Self| pass.must_clean(id, &now);
        let is_due = is_due || must_clean(self);
        let waits = self.waits_for_game(destination, &known, is_due, &now);
        let mut asked = self.asked.take_of(id);

        let must_copy = asked.has(id, Task::Copy) || (copy_is_due && !waits);
        let must_check = CHECKS
            .iter()
            .any(|task| asked.has(id, *task) || (!waits && check_is_due(self, *task)));
        let must_clean = asked.has(id, Task::Cleaning) || (!waits && must_clean(self));
        if !must_copy && !must_check && !must_clean {
            // A search that is not ready is no reason to mount a disk.
            let is_asked = asked.wants_names(id);
            if (!waits || is_asked) && destination.address.is_there() {
                let mut repository = None;
                self.settle(destination, &mut repository);
                self.list_names(destination, &mut repository, is_asked);
            }
            self.let_go(destination);
            return;
        }

        let reached = self.reach(destination, must_copy);
        // Opened once, and only if there is something to do: it needs the
        // password.
        let mut repository = None;
        let mut done = Vec::new();
        if must_copy {
            // Someone who has just plugged in a disk waits for a word. Someone
            // who pressed a button sees the window.
            let is_passing = destination.disk == DiskKind::Removable;
            let is_news = is_passing && !asked.has(id, Task::Copy) && !self.has_tried(id, &now);
            if is_news && reached.is_there() {
                self.tell(&notice::for_start(destination));
            }
            self.attempt(&reached, Task::Copy, &mut repository);
            done.push(Task::Copy);
        }
        for task in CHECKS {
            let due = !waits
                && self.can_check(&known, id)
                && reached.is_there()
                && self.check_is_due(task, id, &now);
            if (asked.has(id, task) || due) && !self.cancel.is_stopped() {
                self.attempt(&reached, task, &mut repository);
                done.push(task);
            }
        }

        if must_clean && reached.is_there() && !self.cancel.is_stopped() {
            self.make_room(&reached, &mut repository);
            done.push(Task::Cleaning);
        }

        // The copy is safe, and the rest of the visit is for the search.
        if reached.is_there() {
            self.list_names(&reached.destination, &mut repository, asked.wants_names(id));
        }

        // What was asked for meanwhile is for this visit too. The disk must not be
        // mounted again once the user heard that it can be taken away.
        while !self.cancel.is_stopped() {
            self.listen();
            let late = self.asked.take_of(id);
            if late.is_empty() {
                break;
            }
            for task in [Task::Copy].into_iter().chain(CHECKS) {
                if late.has(id, task) && !done.contains(&task) {
                    self.attempt(&reached, task, &mut repository);
                    done.push(task);
                }
            }
            if late.has(id, Task::Cleaning) && !done.contains(&Task::Cleaning) {
                self.make_room(&reached, &mut repository);
                done.push(Task::Cleaning);
            }
            if late.wants_names(id) && reached.is_there() {
                self.list_names(&reached.destination, &mut repository, true);
            }
            asked.add(late);
        }

        let how = self.leave(reached, asked.must_eject(id));
        if done.contains(&Task::Copy) {
            self.answer_late_copies(id, how);
            self.say_goodbye(destination, how);
        }
    }

    /// Did the user agree to let copies go, and is it time?
    fn must_clean(&self, destination: &str, now: &ZonedDateTime) -> bool {
        // Nothing is listed yet.
        let seen = (presence::of_all(self.places, self.settings), Vec::new());
        Agreed::load(self.places, destination).is_some_and(|agreed| {
            agreed.is_due(destination, self.history, now)
                && self.obstacle(destination, &seen).is_none()
        })
    }

    /// Why no copy may go, but for a check that is too old: one comes before anything is
    /// removed.
    fn obstacle(&self, destination: &str, (looks, listed): &Looks) -> Option<Obstacle> {
        let now = ZonedDateTime::now();
        let known = presence::still_there(self.history, looks);
        let all = DestinationStatus::all(self.settings, self.history, looks, &now);
        let one = all.iter().find(|one| one.destination.id == destination)?;
        let why = cleaning::obstacle(one, &known, listed, self.heartbeat.last_pass, &now);
        why.filter(|why| *why != Obstacle::CheckIsOld)
    }

    /// Lists the copies of a repository afresh, before anything goes. What the last look
    /// saw may be a day old, and what a lost copy held would be destroyed for good.
    fn survey(
        &mut self,
        destination: &Destination,
        repository: &Repository,
        cancel: &Cancel,
    ) -> Result<Looks, Failure> {
        let seen = self.look(destination, repository, cancel)?;
        match self.obstacle(&destination.id, &seen) {
            Some(why) => Err(Failure::NoneMayGo { why }),
            None => Ok(seen),
        }
    }

    /// Removes the copies the user agreed to, between two checks. The first one says
    /// that the copies that stay are good, the second that they still are.
    fn make_room(&mut self, reached: &Reached, repository: &mut Option<Repository>) {
        /// A check this recent, in hours, says as much as a new one. Whatever puts the
        /// work off would otherwise have a part of the disk read again every hour.
        const RECENT: i64 = 24;
        let (id, now) = (&reached.destination.id, ZonedDateTime::now());
        // It may have been answered or withdrawn during the copy.
        if !self.must_clean(id, &now) {
            return;
        }
        let last = |pass: &Self, task| pass.history.last(id, task).cloned();
        let is_done = |last: &Entry| last.outcome.is_success();
        // Before the check, which takes long.
        let (surveyed, reporter) =
            self.work(reached, Task::Cleaning, repository, |pass, open, _| {
                pass.survey(&reached.destination, open, pass.cancel)
                    .map(drop)
            });
        if let Err(failure) = surveyed {
            self.note(
                id,
                Task::Cleaning,
                now.timestamp(),
                Outcome::Failed(failure),
            );
            reporter.finish();
            return self.tell_no_room_made(reached);
        }
        reporter.finish();
        let is_recent = |last: &Entry| last.ended > now.saturating_sub(RECENT.hours()).timestamp();
        let checked = last(self, Task::ReadCheck).filter(is_done);
        if !checked.is_some_and(|last| is_recent(&last)) {
            self.attempt(reached, Task::ReadCheck, repository);
            if !last(self, Task::ReadCheck).is_some_and(|last| is_done(&last)) {
                return;
            }
        }
        self.attempt(reached, Task::Cleaning, repository);
        if !last(self, Task::Cleaning).is_some_and(|last| is_done(&last)) {
            return self.tell_no_room_made(reached);
        }
        self.attempt(reached, Task::ReadCheck, repository);
        // There may be room now for the copy that had none.
        let last = self.history.last(id, Task::Copy);
        let had_no_room = last.is_some_and(|last| {
            matches!(
                last.outcome,
                Outcome::Failed(Failure::DiskFull | Failure::NoReserve { .. })
            )
        });
        if had_no_room {
            self.attempt(reached, Task::Copy, repository);
        }
    }

    fn tell_no_room_made(&self, reached: &Reached) {
        let all = self.history.of(&reached.destination.id);
        let mut tries = all.filter(|entry| entry.task == Task::Cleaning);
        let (last, before) = (tries.next(), tries.next());
        let notice =
            last.and_then(|last| notice::for_room_not_made(&reached.destination, last, before));
        if let Some(notice) = notice {
            self.tell(&notice);
        }
    }

    /// Looks for the copies that were about to go when a pass was killed, if the user
    /// changed their mind since. Those that are still there are ordinary copies again:
    /// should one disappear later, it was not Providence.
    fn settle(&mut self, destination: &Destination, repository: &mut Option<Repository>) {
        let id = &destination.id;
        if !self.still_there(id).has_doomed(id) || Agreed::load(self.places, id).is_some() {
            return;
        }
        let open = match repository.take() {
            Some(open) => Ok(open),
            None => open(self.places, self.settings, destination, self.cancel),
        };
        let looked = open.and_then(|open| {
            let looked = self.look(destination, &open, self.cancel);
            *repository = Some(open);
            looked
        });
        if let Err(failure) = looked {
            tracing::warn!("cannot look for the copies that were to go: {failure:?}");
        }
    }

    /// Adds the names of the copied files to the search. Whatever goes wrong here
    /// is worth a line in the log and no more: the copies are made, and the next
    /// pass goes on. Someone who asked waits for the whole list, and gets it.
    fn list_names(
        &mut self,
        destination: &Destination,
        open_repository: &mut Option<Repository>,
        is_asked: bool,
    ) {
        let (id, now) = (&destination.id, Timestamp::now());
        let known = self.still_there(id);
        let Some(number) = destination.repository.as_deref() else {
            return;
        };
        let newest = known.last_copy(id).map(|(made, _)| made);
        let is_wanted = self.settings.search
            && !self.cancel.is_stopped()
            && Catalogue::read(self.places, number)
                .is_none_or(|one| one.hurried(is_asked).is_behind(newest, now));
        if !is_wanted {
            return;
        }
        // Someone may be waiting to take this disk away.
        let patience = Duration::from_mins(match destination.disk {
            DiskKind::AlwaysPlugged => 15,
            DiskKind::Removable if is_asked => 15,
            DiskKind::Removable => 2,
        });
        let reporter = Reporter::start(self.places, id, None, now);
        let open = match open_repository.take() {
            Some(open) => Ok(open),
            None => open(self.places, self.settings, destination, self.cancel),
        };
        let listed = open.and_then(|open| {
            let snapshots = open.snapshots(self.cancel);
            let listed = snapshots.and_then(|snapshots| {
                let mut catalogue = Catalogue::open(self.places, number)?.hurried(is_asked);
                catalogue.update(&open, &snapshots, now, patience, self.cancel)
            });
            *open_repository = Some(open);
            listed
        });
        match listed {
            Ok(is_whole) => tracing::info!("the names are listed, whole: {is_whole}"),
            Err(failure) => tracing::warn!("cannot list the names: {failure:?}"),
        }
        reporter.finish();
    }

    /// Takes the requests that came since the last time.
    fn listen(&mut self) {
        match request::take(self.places) {
            Ok(new) => self.asked.add(new),
            Err(error) => tracing::warn!("cannot read the requests: {error}"),
        }
    }

    /// A copy asked for while the disk was being unmounted is the one that was
    /// just made.
    fn answer_late_copies(&mut self, destination: &str, how: Left) {
        self.listen();
        let late = self.asked.take_of(destination);
        self.asked.add(late.without_copy(how == Left::Free));
    }

    /// Gets to the disk of a destination, and shows it in the window: mounting may
    /// take a while.
    fn reach(&mut self, destination: &Destination, for_copy: bool) -> Reached {
        let mut reached = Reached::new(destination);
        let id = &destination.id;
        if reached.is_there() {
            reached.by_us = self.heartbeat.mounted.contains_key(id);
            return reached;
        }
        let Some(volume) = &destination.volume else {
            return reached;
        };
        let task = if for_copy {
            Task::Copy
        } else {
            Task::ReadCheck
        };
        let reporter = Reporter::start(self.places, id, Some(task), Timestamp::now());
        let ours = OurMount {
            uuid: volume.uuid.clone(),
            at: Awake::now(),
        };
        self.heartbeat.mounted.insert(id.clone(), ours);
        self.save_heartbeat();
        reached.mount();
        if !reached.by_us {
            self.forget_mount(id);
        }
        reporter.finish();
        reached
    }

    /// Unmounts the disk if Providence mounted it, or if it must be ejected.
    fn leave(&mut self, reached: Reached, eject: bool) -> Left {
        // A list takes a second or two. A restore may take hours.
        const PATIENCE: Duration = Duration::from_secs(20);
        let id = reached.destination.id.clone();
        let must_go = (reached.by_us || eject) && reached.is_there();
        if must_go && !reading::is_over(self.places, &id, PATIENCE, self.cancel) {
            return Left::Reading;
        }
        let how = reached.leave(eject);
        if !how.is_held() {
            self.forget_mount(&id);
        }
        how
    }

    /// Unmounts what a pass before this one mounted, and could not unmount or had
    /// no time to.
    fn let_go(&mut self, destination: &Destination) {
        let id = &destination.id;
        if !self.heartbeat.mounted.contains_key(id) {
            return;
        }
        let before = self.heartbeat.left.get(id).map(|left| left.how);
        let mut reached = Reached::new(destination);
        reached.by_us = true;
        let how = self.leave(reached, false);
        // Whoever was told to wait hears that it is over.
        if before.is_some_and(Left::is_held) && how == Left::Free {
            self.say_goodbye(destination, how);
        }
    }

    fn forget_mount(&mut self, destination: &str) {
        if self.heartbeat.mounted.remove(destination).is_some() {
            self.save_heartbeat();
        }
    }

    fn save_heartbeat(&self) {
        if let Err(error) = files::save(&self.places.heartbeat(), self.heartbeat) {
            tracing::warn!("cannot save the heartbeat: {error}");
        }
    }

    /// Whatever stopped the last copy would stop the checks too, except a lack
    /// of room: they need none, and the copies on a full disk are the last ones
    /// to leave unread.
    fn can_check(&self, known: &History, destination: &str) -> bool {
        let last = self.history.last(destination, Task::Copy);
        match last.map(|last| &last.outcome) {
            None => false,
            Some(Outcome::Failed(Failure::NoReserve { .. } | Failure::DiskFull)) => {
                known.last_copy(destination).is_some()
            }
            Some(outcome) => outcome.is_success(),
        }
    }

    fn check_is_due(&self, task: Task, destination: &str, now: &ZonedDateTime) -> bool {
        due::check_is_due(task, destination, self.history, now)
    }

    /// Puts off what is due while a game runs, and remembers since when.
    fn waits_for_game(
        &mut self,
        destination: &Destination,
        known: &History,
        is_due: bool,
        now: &ZonedDateTime,
    ) -> bool {
        let put_off = &mut self.heartbeat.put_off;
        let is_there = || {
            let volume = destination.volume.as_ref();
            destination.address.is_there()
                || volume.is_some_and(|one| Devices::default().standing(one) == Standing::Plugged)
        };
        let may_wait = is_due
            && !due::is_passing_by(destination, known, now)
            && is_there()
            && (self.session.is_playing)();
        if !may_wait {
            put_off.remove(&destination.id);
            return false;
        }
        let since = put_off.entry(destination.id.clone());
        due::waits_for_game(*since.or_insert(now.timestamp()), now.timestamp())
    }

    /// Did a copy to this disk fail today while it was there? The next tries come
    /// every hour, and must not say so each time.
    fn has_tried(&self, destination: &str, now: &ZonedDateTime) -> bool {
        let last = self.history.last(destination, Task::Copy);
        last.is_some_and(|last| match &last.outcome {
            Outcome::Failed(failure) => {
                !failure.is_about_absence() && due::days_since(last.ended, now) == 0
            }
            _ => false,
        })
    }

    fn tell(&self, notice: &Notice) {
        if let Err(error) = (self.session.notify)(notice) {
            tracing::warn!("cannot show a notification: {error}");
        }
    }

    /// The disk can be taken away, or not yet. A failure has its own words, at
    /// the end of the pass.
    fn say_goodbye(&mut self, destination: &Destination, how: Left) {
        let departure = Departure {
            at: Timestamp::now(),
            how,
        };
        let id = &destination.id;
        self.heartbeat.left.insert(id.clone(), departure);
        let last = self.history.last(id, Task::Copy);
        let notice = last.and_then(|last| notice::for_end(destination, &last.outcome, how));
        if let Some(notice) = notice.filter(|_| destination.disk == DiskKind::Removable) {
            self.tell(&notice);
        }
    }

    /// The history without the copies that have left the repository.
    fn still_there(&self, destination: &str) -> History {
        let look = Presence::load(self.places, destination);
        let looks = look.map(|look| (destination.to_string(), look));
        presence::still_there(self.history, &looks.into_iter().collect())
    }

    /// Runs one task and writes its result down, whatever it is.
    fn attempt(&mut self, reached: &Reached, task: Task, open_repository: &mut Option<Repository>) {
        let started = Timestamp::now();
        let (result, reporter) =
            self.work(reached, task, open_repository, |pass, open, reporter| {
                pass.perform(&reached.destination, task, started, open, reporter)
            });
        let outcome = result.unwrap_or_else(Outcome::Failed);
        self.note(&reached.destination.id, task, started, outcome);
        reporter.finish();
    }

    /// Does something with a repository, opened first if nobody has, while the window
    /// shows this task. Finish the report once the result is written down: the window
    /// then looks for it.
    fn work<T>(
        &mut self,
        reached: &Reached,
        task: Task,
        open_repository: &mut Option<Repository>,
        work: impl FnOnce(&mut Self, &Repository, &mut Reporter<'_>) -> Result<T, Failure>,
    ) -> (Result<T, Failure>, Reporter<'a>) {
        let destination = &reached.destination;
        let was_there = reached.is_there();
        let now = Timestamp::now();
        let mut reporter = Reporter::start(self.places, &destination.id, Some(task), now);
        tracing::info!("{task:?} on {} starts", destination.address);

        let result = match open_repository.take() {
            Some(open) => Ok(open),
            None => open(self.places, self.settings, destination, self.cancel),
        }
        .and_then(|open| {
            let result = work(self, &open, &mut reporter);
            *open_repository = Some(open);
            result
        })
        .map_err(|failure| {
            // A disk unplugged in the middle makes restic report missing
            // files, which would pass for a damaged repository.
            if was_there && failure != Failure::Stopped && !reached.is_there() {
                Failure::Unplugged
            } else if !was_there && let Some(refusal) = &reached.refusal {
                refusal.clone()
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
        (result, reporter)
    }

    /// Writes down how a task ended.
    fn note(&mut self, destination: &str, task: Task, started: Timestamp, outcome: Outcome) {
        self.history.add(Entry {
            destination: destination.to_string(),
            task,
            started,
            ended: Timestamp::now(),
            outcome,
            attempts: 1,
        });
        self.save_history();
    }

    fn save_history(&mut self) {
        if let Err(error) = self.history.save(self.places) {
            tracing::warn!("cannot save the history: {error}");
            *self.unsaved = Some(of_this_computer(error));
        }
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
            has_room(repository, self.cancel)?;
            self.list_caches();
        }
        match task {
            Task::Copy => {
                let settings_file = self.settings_file();
                let caches: Option<Vec<PathBuf>> = self
                    .scan
                    .as_ref()
                    .map(|scan| scan.caches.iter().map(|one| one.path.clone()).collect());
                let extras = Extras {
                    settings_file: &settings_file,
                    read_all: self.must_read_all(&destination.id),
                    caches: caches.as_deref(),
                };
                let sources = Sources::of(self.settings);
                // Not to the last byte: the disk could no longer be cleaned.
                let mut filled = None;
                // The folder of a disk that was pulled out may still answer.
                let is_plugged =
                    |volume: &&Volume| Devices::default().standing(volume) != Standing::Away;
                let volume = destination.volume.as_ref().filter(is_plugged);
                let mut is_gone = false;
                let copied =
                    repository.copy(self.settings, &sources, extras, self.cancel, |amount| {
                        reporter.report(amount);
                        // A server would have to be asked over another connection.
                        let space = destination.address.folder().and_then(disk::space);
                        if let Some(space) = space.filter(|one| one.free < one.reserve() / 2)
                            && filled.is_none()
                        {
                            filled = Some(space);
                            self.cancel.interrupt();
                        }
                        let is_there = destination.address.is_there()
                            && volume.as_ref().is_none_or(is_plugged);
                        if !is_gone && !is_there {
                            is_gone = true;
                            self.cancel.abandon();
                        }
                    });
                let mut copy = match (copied, filled) {
                    (Err(_), _) if is_gone => return Err(Failure::Unplugged),
                    (Err(Failure::Interrupted), Some(space)) => return Err(no_reserve(space)),
                    (Err(Failure::NothingToCopy), _) if self.is_new_here(repository) => {
                        return Err(Failure::FoldersNotBack);
                    }
                    (copied, _) => copied?,
                };
                self.compare(&destination.id, repository, &sources, &mut copy, started);
                self.look_again(destination, repository);
                Ok(Outcome::Copied(copy))
            }
            Task::RestoreTest => {
                let known = self.still_there(&destination.id);
                let (_, copy) = known
                    .last_copy(&destination.id)
                    .ok_or(Failure::NothingToCopy)?;
                let id = &destination.id;
                let plan = Plan::new(self.history, self.settings, id, copy, started);
                let folder = self.places.restore_test();
                restore_test::run(repository, &plan, &folder, self.cancel).map(Outcome::Tested)
            }
            Task::ReadCheck => {
                let part = due::next_part(&destination.id, self.history);
                repository.check(part, self.cancel)?;
                Ok(Outcome::Checked { part })
            }
            Task::Cleaning => {
                let cleaned = self.clean(destination, repository);
                // There is more room now.
                self.look_again(destination, repository);
                cleaned
            }
        }
    }

    /// Removes the copies the user agreed to that may still go, and frees their room. A
    /// pass that was cut short is taken up again where it was.
    fn clean(
        &mut self,
        destination: &Destination,
        repository: &Repository,
    ) -> Result<Outcome, Failure> {
        const PATIENCE: Duration = Duration::from_secs(20);
        let id = &destination.id;
        // The window reads without a lock, and what it reads may be about to go.
        let alone = reading::alone(self.places, id, PATIENCE, self.cancel);
        let _alone = alone.ok_or(Failure::RepositoryBusy)?;

        // All of it as late as possible: the user may have kept a day, or changed their
        // mind. Another program may have removed copies.
        let kept = Settings::load(self.places)?.kept_days;
        let (looks, listed) = self.survey(destination, repository, self.cancel)?;
        let known = presence::still_there(self.history, &looks);
        let zone = TimeZone::system();
        let facts = Facts {
            history: &known,
            destination: id,
            kept: &kept,
            zone: &zone,
        };
        let host = cleaning::host(&listed, &facts).ok_or(Failure::NothingWouldStay)?;
        let thinned = repository.thin(host, self.cancel)?;
        let agreed = Agreed::load(self.places, id).ok_or(Failure::Stopped)?;
        let going = agreed.among(cleaning::going(&listed, &thinned, &facts));
        // restic has no such net for copies that are named one by one.
        let (_, newest) = known.last_copy(id).ok_or(Failure::NothingWouldStay)?;
        let mut staying = listed.iter().filter(|one| !going.contains(&one.id));
        if !staying.any(|one| one.is(&newest.snapshot)) {
            return Err(Failure::NothingWouldStay);
        }

        let is_tight = repository
            .space(self.cancel)?
            .is_some_and(|space| space.usable() == 0);
        let leaving = listed.iter().filter(|one| going.contains(&one.id));
        self.history.mark_removed(id, leaving, true);
        self.history.save(self.places).map_err(of_this_computer)?;

        let forgotten = repository.forget(&going, self.cancel);
        // Once more, whatever stopped this: the list tells how far it came. And the data of
        // a copy that was lost meanwhile would go with the rest.
        let surveyed = self.survey(destination, repository, &Cancel::default());
        forgotten?;
        let (_, left) = surveyed?;
        let bytes = repository.prune(is_tight, self.cancel)?;
        Agreed::remove(self.places, id).map_err(of_this_computer)?;
        let is_left = |one: &&Leaving| left.iter().any(|copy| copy.is(&one.snapshot));
        let still_there = agreed.copies.iter().filter(is_left).count();
        Ok(Outcome::Cleaned {
            copies: (agreed.copies.len() - still_there) as u64,
            bytes,
        })
    }

    /// What a new copy lacks or changed next to the one before it.
    fn compare(
        &self,
        id: &str,
        repository: &Repository,
        sources: &Sources,
        copy: &mut Copy,
        now: Timestamp,
    ) {
        let wants_games = self.settings.game_saves;
        let before = self.history.last_copy(id).map(|(_, last)| last);
        let wishes = before.and_then(|last| last.wishes.as_deref());
        let left_out = wishes.zip(self.scan.as_ref());
        let left_out = left_out.map(|(wishes, scan)| scan.newly_left_out(wishes, &sources.paths()));
        let known = Known {
            libraries: wants_games.then_some(sources.missing_libraries.as_slice()),
            left_out: left_out.as_ref(),
        };
        let accepted = &self.settings.accepted_drops;
        copy.drops = self.history.drops(id, copy, accepted, known, now);
        self.history.date_unread(id, copy, now);

        let known = self.still_there(id);
        let Some((made, last)) = known.last_copy(id) else {
            return;
        };
        let mut new = Vec::new();
        if upheaval::is_possible(copy.changed_files) {
            let mut differences = Differences::new(last);
            let (before, after) = (&last.snapshot, &copy.snapshot);
            let compared =
                repository.diff(before, after, self.cancel, |line| differences.add(line));
            match compared {
                Ok(()) => new = differences.upheavals((before, made), now),
                // The copy is made, and counts for more than a warning.
                Err(failure) => tracing::warn!("cannot compare two copies: {failure:?}"),
            }
            // A folder that lost its files is told once.
            new.retain(|one| !copy.drops.iter().any(|drop| drop.path == one.path));
        }
        let accepted = &self.settings.accepted_upheavals;
        copy.upheavals = upheaval::still_open(last, new, accepted);
        let is_chosen = |path: &str| copy.folders.iter().any(|folder| folder.path == path);
        if !copy.folders.is_empty() {
            copy.upheavals.retain(|one| is_chosen(&one.path));
        }
    }

    /// There are copies, and none was made from here: this computer is new, and
    /// its folders are still in the copies.
    fn is_new_here(&self, repository: &Repository) -> bool {
        let is_copy = |entry: &Entry| matches!(entry.outcome, Outcome::Copied(_));
        !self.history.entries.iter().any(is_copy)
            && repository
                .snapshots(self.cancel)
                .is_ok_and(|copies| !copies.is_empty())
    }

    /// The file with the settings, as it goes into each copy. When a link leads
    /// to it under another name, nothing in the copy would tell what it is, so
    /// a twin with the right name goes there.
    fn settings_file(&self) -> PathBuf {
        let file = self.places.settings();
        let real = files::real_path(&file).unwrap_or_else(|_| file.clone());
        if repository::is_own_settings(&repository::path_in_copy(&real)) {
            return file;
        }
        let twin = self.places.settings_twin();
        let is_the_same = files::read::<Settings>(&twin).is_ok_and(|old| old == *self.settings);
        if !is_the_same && let Err(error) = files::save(&twin, self.settings) {
            tracing::warn!("cannot write the settings for the copy: {error}");
        }
        twin
    }

    /// restic trusts the dates of a file, so one whose content changed behind
    /// them would keep its old content in every copy to come. Once the user says
    /// that the new content is the right one, the next copy reads everything.
    fn must_read_all(&self, destination: &str) -> bool {
        let last = self.history.last_copy(destination).map(|(at, _)| at);
        let mut accepted = self.settings.accepted_changes.values();
        accepted.any(|at| last.is_some_and(|last| *at >= last))
    }

    /// Compares the history with what the repository lists, and writes down what is
    /// missing. The last look at each repository comes back, this one included, with the
    /// list.
    fn look(
        &mut self,
        destination: &Destination,
        repository: &Repository,
        cancel: &Cancel,
    ) -> Result<Looks, Failure> {
        let id = &destination.id;
        let listed = repository.snapshots(cancel)?;
        // A copy that is there was not removed, whatever was about to happen to it. It must
        // be missed if it disappears later.
        if self.history.mark_removed(id, &listed, false) {
            self.save_history();
        }
        let mut looks = presence::of_all(self.places, self.settings);
        let before = looks.get(id);
        // Without an answer, what was known stays.
        let known = before.and_then(|before| before.space);
        let look = Presence {
            space: repository.space(cancel).unwrap_or(known),
            ..Presence::take(self.history, id, &listed, before, Timestamp::now())
        };
        if let Err(error) = look.save(self.places, id) {
            tracing::warn!("cannot save the last look at the copies: {error}");
        }
        looks.insert(id.clone(), look);
        Ok((looks, listed))
    }

    /// [`Self::look`] after some work, which is done whatever comes out of it.
    fn look_again(&mut self, destination: &Destination, repository: &Repository) {
        if let Err(failure) = self.look(destination, repository, self.cancel) {
            tracing::warn!("cannot list the copies: {failure:?}");
        }
    }

    /// Lists the caches restic is about to skip, and the rest of [`Scan`], once
    /// per pass.
    fn list_caches(&mut self) {
        if self.scan.is_some() {
            return;
        }
        let Some(scan) = caches::scan(self.settings, self.cancel, |_| {}) else {
            return;
        };
        if let Err(error) = scan.save(self.places) {
            tracing::warn!("cannot save the list of skipped caches: {error}");
        }
        self.scan = Some(scan);
    }
}

/// Refuses a copy that would fill the disk to the last byte.
fn has_room(repository: &Repository, cancel: &Cancel) -> Result<(), Failure> {
    match repository.space(cancel)? {
        Some(space) if space.usable() == 0 => Err(no_reserve(space)),
        _ => Ok(()),
    }
}

fn no_reserve(space: Space) -> Failure {
    Failure::NoReserve {
        free: space.free,
        reserve: space.reserve(),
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
    let of_copies = destination.address.folder().and_then(disk::free_space);
    match (of_restic, of_copies) {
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
    if !destination.address.is_there() {
        return Err(reach::why_absent(destination));
    }
    let restic = Restic::find(settings.restic.as_deref())?;
    let password = keyring::load(&destination.id, cancel)?;
    let repository = Repository::new(places, restic, &destination.address, password);
    if repository.address.server().is_some() {
        // restic often loses the words of ssh, and with them the reason.
        repository.space(cancel)?;
    }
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
    heartbeat: &mut Heartbeat,
    notify: Notify<'_>,
) -> Result<(), Failure> {
    let now = ZonedDateTime::now();
    heartbeat.last_pass = Some(now.timestamp());
    let is_known = |id: &String| settings.destination(id).is_some();
    heartbeat.put_off.retain(|id, _| is_known(id));
    heartbeat.left.retain(|id, _| is_known(id));
    heartbeat.awake = Awake::now();
    // Before the notifications: when this cannot be written down, they would
    // come back every hour.
    let save = |heartbeat: &Heartbeat| {
        files::save(&places.heartbeat(), heartbeat).map_err(of_this_computer)
    };
    save(heartbeat)?;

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
    let looks = presence::of_all(places, settings);
    for status in DestinationStatus::all(settings, history, &looks, &now) {
        let destination = &status.destination;
        let id = &destination.id;
        let last = heartbeat.notified.get(id).copied();
        let notice = notice::for_verdict(destination, &status.verdict, last, &now);
        show(notice, id, &mut heartbeat.notified);

        let last = heartbeat.warned.get(id).copied();
        let notice = notice::for_losses(&status, last, &now);
        show(notice, id, &mut heartbeat.warned);

        // The room there was at the last look, for a disk that is unmounted.
        let seen = looks.get(id).and_then(|look| look.space);
        let now_there = destination.address.folder().and_then(disk::space);
        if let Some(space) = now_there.or(seen) {
            let days = room::days_left(history, id, space, &now);
            if days.is_none_or(|days| days > room::PLENTY) {
                heartbeat.filling.remove(id);
            }
            // A copy that was refused for this has already said it.
            let is_refused = matches!(status.verdict.reason, Some(Failure::NoReserve { .. }));
            let is_told = is_refused || heartbeat.filling.contains_key(id);
            let notice = notice::for_room(destination, days.filter(|_| !is_told));
            show(notice, id, &mut heartbeat.filling);
        }
    }
    save(heartbeat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_that_slept_has_no_dead_timer() {
        let now: Timestamp = "2026-12-22T12:00:00Z".parse().unwrap();
        let heartbeat = |ago: i64, awake| Heartbeat {
            last_pass: Some(Timestamp::from_second(now.as_second() - ago).unwrap()),
            awake,
            ..Heartbeat::default()
        };
        let hour = 3600;
        let then = Some(Awake::made_up("a", 1000));
        let after = |seconds: u64| Awake::made_up("a", 1000 + seconds);

        let old = heartbeat(5 * hour, then);
        assert!(old.is_silent(now, Some(&after(5 * 3600))));
        assert!(!old.is_silent(now, Some(&after(600))), "it slept");
        let started = Awake::made_up("b", 600);
        assert!(!old.is_silent(now, Some(&started)), "it was off");
        assert!(!heartbeat(2 * hour, None).is_silent(now, None));
        // Written by 0.1.0, or on a system that does not count.
        assert!(heartbeat(5 * hour, None).is_silent(now, None));
        assert!(!Heartbeat::default().is_silent(now, None));
    }
}
