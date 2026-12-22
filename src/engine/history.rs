//! Every past copy, restore test and read check. The running pass is the only
//! writer.

use super::caches::Wishes;
use super::failure::Failure;
use super::files::{self, Stamp};
use super::places::Places;
use super::repository::{is_inside, path_in_copy, path_on_disk};
use super::unread::Unread;
use super::upheaval::Upheaval;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::mem::discriminant;
use std::path::PathBuf;

/// About five years of daily copies with their checks. The copies themselves
/// stay in the repository, which lists them.
const KEPT: usize = 5000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct History {
    /// In the order they were added. The dates may go backwards when the clock
    /// was corrected.
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The id of a [`super::settings::Destination`].
    pub destination: String,
    pub task: Task,
    pub started: Timestamp,
    pub ended: Timestamp,
    pub outcome: Outcome,
    /// How many times in a row this ended the same way, when it failed. An
    /// absent disk is tried every hour and is worth one entry.
    pub attempts: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    Copy,
    RestoreTest,
    ReadCheck,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Copied(Copy),
    Tested(RestoreTest),
    /// The part of the repository that was read, from 1 to
    /// [`super::repository::PARTS`].
    Checked {
        part: u8,
    },
    Failed(Failure),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Copy {
    /// The number of the copy in the repository.
    pub snapshot: String,
    pub files: u64,
    pub bytes: u64,
    pub changed_files: u64,
    /// The new data the copy found.
    pub added_bytes: u64,
    /// The same once compressed, which is what it takes on the disk. Unknown
    /// for the copies made by 0.1.0.
    pub packed_bytes: Option<u64>,
    pub folders: Vec<FolderCount>,
    /// The files that could not be read, the first thousand. Only the last copy
    /// of a destination keeps their names.
    pub unread: Vec<Unread>,
    pub unread_count: u64,
    /// The chosen folders that no longer exist.
    pub missing: Vec<String>,
    /// The chosen folders that hold files, none of which is in this copy.
    pub nothing_from: Vec<String>,
    /// The folders that lost more than half of their files. A loss stays here,
    /// copy after copy, until the files are back or the user accepts it.
    pub drops: Vec<Drop>,
    /// The folders where most files were changed at once. Each one stays here,
    /// copy after copy, until the user accepts it.
    pub upheavals: Vec<Upheaval>,
    /// What the user had asked to leave out. Unknown for the copies made by
    /// 0.1.0, and kept for the last copy only.
    pub wishes: Option<Box<Wishes>>,
}

/// What a copy holds in one of the chosen folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderCount {
    pub path: String,
    pub files: u64,
    pub bytes: u64,
    /// The name of the game whose saves these are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drop {
    pub path: String,
    pub before: u64,
    pub after: u64,
    /// The copy that saw it first.
    pub since: Timestamp,
    /// The name of the game that lost its saves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RestoreTest {
    pub files: u64,
    pub bytes: u64,
    /// How many of them had not changed since, and were compared with the file
    /// on this computer.
    pub compared: u64,
    /// How many of them were still being written when they were copied, or a
    /// moment before: comparing them would prove nothing.
    pub recent: u64,
    /// How many of them came from the oldest copy.
    pub from_oldest: u64,
    /// The files whose content changed on this computer while their dates said
    /// that nothing had. A file stays here, test after test, until it changes
    /// for good or the user accepts it.
    pub different: Vec<Different>,
}

/// A file that came back whole, and not as it is on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Different {
    pub path: String,
    /// The copy that has the older content.
    pub snapshot: String,
    /// The test that saw it first.
    pub since: Timestamp,
    /// The file on this computer, when the last test read it.
    pub seen: Stamp,
}

impl Outcome {
    pub fn is_success(&self) -> bool {
        match self {
            Self::Copied(_) | Self::Checked { .. } => true,
            Self::Tested(test) => test.files > 0,
            Self::Failed(_) => false,
        }
    }
}

impl Copy {
    /// What the copy took on the disk.
    pub fn taken_on_disk(&self) -> u64 {
        self.packed_bytes.unwrap_or(self.added_bytes)
    }

    /// Made, but something is missing from it.
    pub fn is_partial(&self) -> bool {
        self.unread_count > 0 || !self.missing.is_empty() || !self.nothing_from.is_empty()
    }

    /// The name of the game whose saves are at `path`.
    pub fn game_at(&self, path: &str) -> Option<&str> {
        let folder = self.folders.iter().find(|one| one.path == path)?;
        folder.game.as_deref()
    }
}

impl RestoreTest {
    /// How many files have no counterpart here any more: they were changed or
    /// deleted since their copy.
    pub fn changed_since(&self) -> u64 {
        let answered = self.compared + self.recent + self.different.len() as u64;
        self.files.saturating_sub(answered)
    }
}

impl Different {
    /// Something happened to the file since the test that read it: the old
    /// version may be back in its place.
    pub fn was_touched(&self) -> bool {
        Stamp::of(&path_on_disk(&self.path)).is_some_and(|now| now != self.seen)
    }

    /// The user said that this is normal.
    pub fn is_accepted(&self, accepted: &BTreeMap<String, Timestamp>) -> bool {
        accepted.get(&self.path).is_some_and(|at| self.since <= *at)
    }
}

impl Drop {
    /// The user said that these files were meant to go.
    pub fn is_accepted(&self, accepted: &BTreeMap<String, Timestamp>) -> bool {
        accepted.get(&self.path).is_some_and(|at| self.since <= *at)
    }
}

/// What explains that files are no longer there.
#[derive(Debug, Clone, Copy, Default)]
pub struct Known<'a> {
    /// The Steam libraries that are not there now. `None` when no saves are
    /// wanted.
    pub libraries: Option<&'a [PathBuf]>,
    /// How many files the user has asked to leave out since the last copy.
    pub left_out: u64,
}

impl History {
    /// Reads the history. One that cannot be read is set aside under another
    /// name and a new one starts: it must never prevent a copy.
    pub fn open(places: &Places) -> io::Result<Self> {
        let path = places.history();
        files::load(&path).or_else(|error| {
            let aside = path.with_extension("damaged.json");
            tracing::warn!(
                "the history is unreadable, kept as {}: {error}",
                aside.display()
            );
            fs::rename(&path, aside)?;
            Ok(Self::default())
        })
    }

    pub fn save(&self, places: &Places) -> io::Result<()> {
        files::save(&places.history(), self)
    }

    pub fn add(&mut self, entry: Entry) {
        if let Outcome::Failed(failure) = &entry.outcome {
            let last = self
                .entries
                .iter_mut()
                .rev()
                .find(|old| old.destination == entry.destination && old.task == entry.task);
            // A real failure gets an entry for each day: the timeline shows on
            // which days no copy was made.
            let zone = TimeZone::system();
            let day = |at: Timestamp| at.to_zoned_datetime(zone.clone()).date();
            if let Some(last) = last
                && matches!(&last.outcome, Outcome::Failed(old) if discriminant(old) == discriminant(failure))
                && (failure.is_wait() || day(last.ended) == day(entry.ended))
            {
                // The newest text wins: it may name another file.
                last.outcome = entry.outcome;
                last.ended = entry.ended;
                last.attempts += entry.attempts;
                return;
            }
        }
        if let Outcome::Copied(_) = entry.outcome {
            // A year of a thousand names a day is a file of 24 MB.
            for old in &mut self.entries {
                if let Outcome::Copied(copy) = &mut old.outcome
                    && old.destination == entry.destination
                {
                    copy.unread = Vec::new();
                    copy.wishes = None;
                }
            }
        }
        self.entries.push(entry);
        let extra = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..extra);
    }

    /// The entries of one destination, the last one first.
    pub fn of<'a>(&'a self, destination: &'a str) -> impl Iterator<Item = &'a Entry> {
        self.entries
            .iter()
            .rev()
            .filter(move |entry| entry.destination == destination)
    }

    /// The last attempt at a task.
    pub fn last<'a>(&'a self, destination: &'a str, task: Task) -> Option<&'a Entry> {
        self.of(destination).find(|entry| entry.task == task)
    }

    /// The last time a task succeeded. A restore test that found no file to
    /// restore proves nothing.
    pub fn last_success<'a>(&'a self, destination: &'a str, task: Task) -> Option<&'a Entry> {
        self.of(destination)
            .find(|entry| entry.task == task && entry.outcome.is_success())
    }

    /// What the last restore test found changed behind its dates.
    pub fn different<'a>(&'a self, destination: &'a str) -> &'a [Different] {
        let last = self.last_success(destination, Task::RestoreTest);
        match last.map(|entry| &entry.outcome) {
            Some(Outcome::Tested(test)) => &test.different,
            _ => &[],
        }
    }

    /// The last thing that went wrong at a destination. Waiting for a disk or
    /// for the keyring is not that.
    pub fn last_failure<'a>(&'a self, destination: &'a str) -> Option<(&'a Entry, &'a Failure)> {
        self.of(destination).find_map(|entry| match &entry.outcome {
            Outcome::Failed(failure) if !failure.is_wait() => Some((entry, failure)),
            _ => None,
        })
    }

    /// The last copy made to a destination, and when it started.
    pub fn last_copy<'a>(&'a self, destination: &'a str) -> Option<(Timestamp, &'a Copy)> {
        self.of(destination).find_map(|entry| match &entry.outcome {
            Outcome::Copied(copy) => Some((entry.started, copy)),
            _ => None,
        })
    }

    /// The folders of a new copy, started at `now`, that lost more than half of
    /// their files. A folder is compared with itself, so a disk that is not
    /// mounted shows even when the other folders are ten times larger, and with
    /// the last copy that counted it.
    ///
    /// Nobody chose the saves of a game one by one, so nobody would miss them:
    /// see [`Known::libraries`].
    pub fn drops(
        &self,
        destination: &str,
        copy: &Copy,
        accepted: &BTreeMap<String, Timestamp>,
        known: Known<'_>,
        now: Timestamp,
    ) -> Vec<Drop> {
        let find = |folder: &FolderCount| {
            let (files, old) = self
                .of(destination)
                .find_map(|entry| match &entry.outcome {
                    Outcome::Copied(copy) => copy
                        .folders
                        .iter()
                        .find(|old| old.path == folder.path)
                        .map(|old| (old.files, copy)),
                    _ => None,
                })?;
            // Measured from before the first loss, or the next copy would find
            // everything normal.
            let open = old
                .drops
                .iter()
                .find(|drop| drop.path == folder.path && !drop.is_accepted(accepted));
            // Files that went because the user said so are not lost.
            let expected = files.saturating_sub(known.left_out);
            let (before, since) = open.map_or((expected, now), |drop| (drop.before, drop.since));
            (folder.files < before.div_ceil(2)).then(|| Drop {
                path: folder.path.clone(),
                before,
                after: folder.files,
                since,
                game: folder.game.clone(),
            })
        };
        let mut drops: Vec<Drop> = copy.folders.iter().filter_map(find).collect();
        if let Some(libraries) = known.libraries {
            drops.extend(self.lost_saves(destination, copy, accepted, libraries, now));
        }
        drops
    }

    /// The games of the last copy that are not in this one, or the library they
    /// were in when all of it is gone.
    fn lost_saves(
        &self,
        destination: &str,
        copy: &Copy,
        accepted: &BTreeMap<String, Timestamp>,
        libraries: &[PathBuf],
        now: Timestamp,
    ) -> Vec<Drop> {
        // One that could not be counted says nothing.
        let counted = |copy: &&Copy| !copy.folders.is_empty();
        let last = self.of(destination).find_map(|entry| match &entry.outcome {
            Outcome::Copied(copy) => Some(copy).filter(counted),
            _ => None,
        });
        let Some(last) = last.filter(|_| counted(&copy)) else {
            return Vec::new();
        };
        let is_back = |path: &str| copy.folders.iter().any(|one| is_inside(&one.path, path));
        let of_games = |drop: &&Drop| last.folders.iter().all(|one| one.path != drop.path);
        let mut lost: Vec<Drop> = last
            .drops
            .iter()
            .filter(of_games)
            .filter(|drop| !drop.is_accepted(accepted) && !is_back(&drop.path))
            .cloned()
            .collect();
        for old in last.folders.iter().filter(|one| one.files > 0) {
            let Some(game) = old.game.as_ref().filter(|_| !is_back(&old.path)) else {
                continue;
            };
            let mut around = libraries.iter().map(|library| path_in_copy(library));
            let library = around.find(|library| is_inside(&old.path, library));
            let game = library.is_none().then(|| game.clone());
            let path = library.unwrap_or_else(|| old.path.clone());
            // It may have lost most of them already.
            let open = last
                .drops
                .iter()
                .find(|drop| drop.path == old.path && !drop.is_accepted(accepted));
            let before = open.map_or(old.files, |drop| drop.before);
            match lost.iter_mut().find(|drop| drop.path == path) {
                Some(drop) => drop.before += before,
                None => lost.push(Drop {
                    path,
                    before,
                    after: 0,
                    since: now,
                    game,
                }),
            }
        }
        lost
    }

    /// Since when each of these files cannot be read: the last copy may have met
    /// them too.
    pub fn date_unread(&self, destination: &str, unread: &mut [Unread], now: Timestamp) {
        let known: BTreeMap<&str, Option<Timestamp>> = self
            .last_copy(destination)
            .iter()
            .flat_map(|(_, copy)| &copy.unread)
            .map(|one| (one.path.as_str(), one.since))
            .collect();
        for one in unread {
            one.since = known.get(one.path.as_str()).copied().unwrap_or(Some(now));
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn entry(date: &str, task: Task, outcome: Outcome) -> Entry {
        let at: Timestamp = date.parse().unwrap();
        Entry {
            destination: "d".into(),
            task,
            started: at,
            ended: at,
            outcome,
            attempts: 1,
        }
    }

    pub fn copy_of(folders: &[(&str, u64)]) -> Copy {
        Copy {
            folders: folders
                .iter()
                .map(|(path, files)| FolderCount {
                    path: path.to_string(),
                    files: *files,
                    bytes: 0,
                    game: None,
                })
                .collect(),
            ..Copy::default()
        }
    }

    #[test]
    fn the_same_failure_every_hour_is_one_entry() {
        let mut history = History::default();
        let absent = || Outcome::Failed(Failure::DestinationAbsent);
        history.add(entry("2026-12-01T01:00:00Z", Task::Copy, absent()));
        history.add(entry("2026-12-01T01:30:00Z", Task::ReadCheck, absent()));
        history.add(entry("2026-12-01T02:00:00Z", Task::Copy, absent()));

        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries[0].attempts, 2);
        assert_eq!(history.entries[0].ended.to_string(), "2026-12-01T02:00:00Z");

        let copied = || Outcome::Copied(Copy::default());
        history.add(entry("2026-12-01T03:00:00Z", Task::Copy, copied()));
        history.add(entry("2026-12-01T04:00:00Z", Task::Copy, absent()));
        history.add(entry("2026-12-02T04:00:00Z", Task::Copy, copied()));
        assert_eq!(history.entries.len(), 5, "a success is never merged");
    }

    /// The days before the last one of a failure used to look as if nothing had
    /// happened.
    #[test]
    fn a_failure_that_lasts_marks_each_day() {
        let mut history = History::default();
        for day in 10..15 {
            let at = format!("2026-12-{day}T12:00:00Z");
            let full = Outcome::Failed(Failure::DiskFull);
            history.add(entry(&at, Task::Copy, full.clone()));
            history.add(entry(&at, Task::Copy, full));
        }
        assert_eq!(history.entries.len(), 5);
        assert_eq!(history.entries[4].attempts, 2);
    }

    #[test]
    fn only_the_last_copy_keeps_the_names_of_unread_files() {
        let mut history = History::default();
        for day in 1..=2 {
            let copy = Copy {
                unread: vec![Unread {
                    path: "/a/locked".into(),
                    reason: crate::engine::unread::Reason::NotAllowed,
                    since: None,
                }],
                unread_count: 1,
                ..Copy::default()
            };
            let at = format!("2026-12-0{day}T12:00:00Z");
            history.add(entry(&at, Task::Copy, Outcome::Copied(copy)));
        }
        let names = history.entries.iter().map(|entry| match &entry.outcome {
            Outcome::Copied(copy) => (copy.unread.len(), copy.unread_count),
            _ => unreachable!(),
        });
        assert_eq!(names.collect::<Vec<_>>(), [(0, 1), (1, 1)]);
    }

    /// One copy a day, each compared with the ones before, as a pass does it.
    struct Days {
        history: History,
        accepted: BTreeMap<String, Timestamp>,
        known: Known<'static>,
        day: u8,
    }

    impl Days {
        fn next(&mut self, folders: &[(&str, u64)]) -> Vec<(String, u64, u64)> {
            self.day += 1;
            let at = format!("2026-12-{:02}T12:00:00Z", self.day);
            let mut copy = copy_of(folders);
            let now = at.parse().unwrap();
            copy.drops = self
                .history
                .drops("d", &copy, &self.accepted, self.known, now);
            let drops = copy.drops.clone();
            self.history
                .add(entry(&at, Task::Copy, Outcome::Copied(copy)));
            drops
                .into_iter()
                .map(|drop| (drop.path, drop.before, drop.after))
                .collect()
        }
    }

    #[test]
    fn a_folder_that_lost_more_than_half_is_a_drop() {
        let mut days = Days {
            history: History::default(),
            accepted: BTreeMap::new(),
            known: Known::default(),
            day: 0,
        };
        assert_eq!(
            days.next(&[("/a", 100), ("/b", 100), ("/c", 0), ("/one", 3)]),
            []
        );
        // The folders could not be counted that day.
        assert_eq!(days.next(&[]), []);
        assert_eq!(
            days.next(&[("/a", 49), ("/b", 50), ("/c", 0), ("/one", 1), ("/new", 1)]),
            [("/a".into(), 100, 49), ("/one".into(), 3, 1)]
        );
    }

    /// Nobody opens the window every day: the loss must still be there later.
    #[test]
    fn a_drop_lasts_until_the_files_are_back_or_the_user_accepts_it() {
        let mut days = Days {
            history: History::default(),
            accepted: BTreeMap::new(),
            known: Known::default(),
            day: 0,
        };
        days.next(&[("/a", 100)]);
        let lost = [("/a".to_string(), 100, 2)];
        assert_eq!(days.next(&[("/a", 2)]), lost);
        assert_eq!(days.next(&[("/a", 2)]), lost);
        assert_eq!(days.next(&[("/a", 90)]), [], "they are back");

        assert_eq!(days.next(&[("/a", 2)]), [("/a".to_string(), 90, 2)]);
        let accepted = "2026-12-05T18:00:00Z".parse().unwrap();
        days.accepted.insert("/a".into(), accepted);
        assert_eq!(days.next(&[("/a", 2)]), [], "they were meant to go");
        days.next(&[("/a", 90)]);
        assert_eq!(days.next(&[("/a", 2)]).len(), 1, "and it happens again");
    }

    #[test]
    fn files_the_user_left_out_are_not_lost() {
        let mut days = Days {
            history: History::default(),
            accepted: BTreeMap::new(),
            known: Known::default(),
            day: 0,
        };
        days.next(&[("/a", 1000)]);
        days.known.left_out = 900;
        assert_eq!(days.next(&[("/a", 100)]), []);
        days.known.left_out = 0;
        assert_eq!(days.next(&[("/a", 40)]), [("/a".into(), 100, 40)]);
    }

    #[test]
    fn a_damaged_history_is_set_aside() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let mut history = History::default();
        history.add(entry(
            "2026-12-01T01:00:00Z",
            Task::Copy,
            Outcome::Copied(copy_of(&[("/a", 1)])),
        ));
        history.save(&places).unwrap();
        assert_eq!(History::open(&places).unwrap(), history);

        fs::write(places.history(), "[{").unwrap();
        assert_eq!(History::open(&places).unwrap(), History::default());
        assert!(places.history().with_extension("damaged.json").exists());
    }
}
