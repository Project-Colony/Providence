//! Every past copy, restore test and read check. The running pass is the only
//! writer.

use super::failure::Failure;
use super::files;
use super::places::Places;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::mem::discriminant;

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
pub struct Copy {
    /// The number of the copy in the repository.
    pub snapshot: String,
    pub files: u64,
    pub bytes: u64,
    pub changed_files: u64,
    /// What the copy added on the disk.
    pub added_bytes: u64,
    pub folders: Vec<FolderCount>,
    /// The files that could not be read, the first thousand.
    pub unread: Vec<String>,
    pub unread_count: u64,
    /// The chosen folders that no longer exist.
    pub missing: Vec<String>,
    /// The folders that lost more than half of their files since the last copy.
    pub drops: Vec<Drop>,
}

/// What a copy holds in one of the chosen folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderCount {
    pub path: String,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drop {
    pub path: String,
    pub before: u64,
    pub after: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RestoreTest {
    pub files: u64,
    pub bytes: u64,
    /// How many of them had not changed since, and were compared with the file
    /// on this computer.
    pub compared: u64,
}

impl Copy {
    /// Made, but something is missing from it.
    pub fn is_partial(&self) -> bool {
        self.unread_count > 0 || !self.missing.is_empty()
    }

    /// The folders in both copies that lost more than half of their files. A
    /// folder is compared with itself, so a disk that is not mounted shows
    /// even when the other folders are ten times larger.
    pub fn drops_since(&self, previous: &Self) -> Vec<Drop> {
        self.folders
            .iter()
            .filter_map(|now| {
                let before = previous.folders.iter().find(|old| old.path == now.path)?;
                (now.files < before.files.div_ceil(2)).then(|| Drop {
                    path: now.path.clone(),
                    before: before.files,
                    after: now.files,
                })
            })
            .collect()
    }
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
            if let Some(last) = last
                && matches!(&last.outcome, Outcome::Failed(old) if discriminant(old) == discriminant(failure))
            {
                // The newest text wins: it may name another file.
                last.outcome = entry.outcome;
                last.ended = entry.ended;
                last.attempts += entry.attempts;
                return;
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

    /// The last time a task succeeded.
    pub fn last_success<'a>(&'a self, destination: &'a str, task: Task) -> Option<&'a Entry> {
        self.of(destination)
            .find(|entry| entry.task == task && !matches!(entry.outcome, Outcome::Failed(_)))
    }

    /// The last copy made to a destination, and when it started.
    pub fn last_copy<'a>(&'a self, destination: &'a str) -> Option<(Timestamp, &'a Copy)> {
        self.of(destination).find_map(|entry| match &entry.outcome {
            Outcome::Copied(copy) => Some((entry.started, copy)),
            _ => None,
        })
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

    #[test]
    fn a_folder_that_lost_more_than_half_is_a_drop() {
        let before = copy_of(&[("/a", 100), ("/b", 100), ("/c", 0), ("/gone", 50)]);
        let after = copy_of(&[("/a", 49), ("/b", 50), ("/c", 0), ("/new", 1)]);

        assert_eq!(
            after.drops_since(&before),
            [Drop {
                path: "/a".into(),
                before: 100,
                after: 49
            }]
        );
        let one_left = copy_of(&[("/a", 1)]).drops_since(&copy_of(&[("/a", 3)]));
        assert_eq!(one_left.len(), 1);
        let half_left = copy_of(&[("/a", 1)]).drops_since(&copy_of(&[("/a", 2)]));
        assert_eq!(half_left, []);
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
