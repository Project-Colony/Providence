//! Most files of a folder changed at once. Someone who sorts their photos does
//! that, and so does a program that encrypts them against a ransom, which a
//! count of files alone does not show.

use super::history::{Copy, FolderCount};
use super::messages::DiffLine;
use super::repository::is_inside;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Under this many files nothing is said: a small project changes whole.
const LEAST: u64 = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upheaval {
    pub path: String,
    /// The files that got another content or another name.
    pub changed: u64,
    /// How many the folder held before.
    pub files: u64,
    /// The copy that saw it.
    pub since: Timestamp,
    /// The last copy before it, by its number, and when it was made.
    pub before: String,
    pub made: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
}

impl Upheaval {
    /// The user said that this is normal.
    pub fn is_accepted(&self, accepted: &BTreeMap<String, Timestamp>) -> bool {
        accepted.get(&self.path).is_some_and(|at| self.since <= *at)
    }
}

/// Could a copy that found this many new and changed files hold one?
pub fn is_possible(changed_files: u64) -> bool {
    changed_files >= LEAST
}

/// What two copies have done to one folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Tally {
    changed: u64,
    added: u64,
    removed: u64,
}

/// The differences between two copies, counted by folder.
pub struct Differences<'a> {
    folders: Vec<(&'a FolderCount, Tally)>,
}

impl<'a> Differences<'a> {
    /// `before` is the older of the two copies.
    pub fn new(before: &'a Copy) -> Self {
        let folders = before.folders.iter();
        Self {
            folders: folders.map(|one| (one, Tally::default())).collect(),
        }
    }

    pub fn add(&mut self, line: &DiffLine) {
        let DiffLine::Change { path, modifier } = line else {
            return;
        };
        // A folder ends with a slash.
        if path.ends_with('/') {
            return;
        }
        let of = self
            .folders
            .iter_mut()
            .find(|(folder, _)| is_inside(path, &folder.path));
        let Some((_, tally)) = of else {
            return;
        };
        // Several letters when several things changed.
        if modifier.contains('M') {
            tally.changed += 1;
        } else if modifier.contains('+') {
            tally.added += 1;
        } else if modifier.contains('-') {
            tally.removed += 1;
        }
    }

    /// The folders where more than half of the files changed, and [`LEAST`] of
    /// them at least. A file that went while another came counts as changed: an
    /// encrypted file often gets another name. Files that only went are a drop.
    pub fn upheavals(&self, copy: (&str, Timestamp), now: Timestamp) -> Vec<Upheaval> {
        let of = |(folder, tally): &(&FolderCount, Tally)| {
            let changed = tally.changed + tally.added.min(tally.removed);
            (changed >= LEAST && changed * 2 > folder.files).then(|| Upheaval {
                path: folder.path.clone(),
                changed,
                files: folder.files,
                since: now,
                before: copy.0.to_string(),
                made: copy.1,
                game: folder.game.clone(),
            })
        };
        self.folders.iter().filter_map(of).collect()
    }
}

/// The upheavals of a new copy: those of the last one that nobody answered, and
/// then the new ones. The older one stays when a folder has both, since the good
/// files are in the copies before it.
pub fn still_open(
    last: &Copy,
    new: Vec<Upheaval>,
    accepted: &BTreeMap<String, Timestamp>,
) -> Vec<Upheaval> {
    let mut open: Vec<Upheaval> = last
        .upheavals
        .iter()
        .filter(|one| !one.is_accepted(accepted))
        .cloned()
        .collect();
    for one in new {
        if !open.iter().any(|old| old.path == one.path) {
            open.push(one);
        }
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::history::tests::copy_of;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn found(
        before: &Copy,
        lines: impl IntoIterator<Item = (String, &'static str)>,
    ) -> Vec<Upheaval> {
        let mut differences = Differences::new(before);
        for (path, modifier) in lines {
            let line =
                format!(r#"{{"message_type":"change","path":"{path}","modifier":"{modifier}"}}"#);
            differences.add(&serde_json::from_str(&line).unwrap());
        }
        let made = at("2026-12-04T12:00:00Z");
        differences.upheavals(("old", made), at("2026-12-05T12:00:00Z"))
    }

    fn files(
        folder: &'static str,
        how_many: u64,
        modifier: &'static str,
    ) -> impl Iterator<Item = (String, &'static str)> {
        (0..how_many).map(move |n| (format!("{folder}/{n}"), modifier))
    }

    #[test]
    fn more_than_half_and_five_hundred() {
        let before = copy_of(&[("/a", 1000), ("/ab", 600), ("/small", 10)]);
        assert_eq!(found(&before, files("/a", 500, "M")), []);
        assert_eq!(found(&before, files("/ab", 499, "M")), []);
        assert_eq!(found(&before, files("/small", 10, "M")), []);

        let all = files("/a", 501, "M").chain(files("/ab", 100, "M"));
        let all = found(&before, all);
        assert_eq!(all.len(), 1);
        assert_eq!(
            (all[0].path.as_str(), all[0].changed, all[0].files),
            ("/a", 501, 1000)
        );
        assert_eq!(all[0].before, "old");
    }

    /// `photo.jpg` becomes `photo.jpg.locked`.
    #[test]
    fn files_under_another_name_count_too() {
        let before = copy_of(&[("/a", 1000)]);
        let renamed = files("/a", 900, "-").chain(files("/a", 900, "+"));
        assert_eq!(found(&before, renamed)[0].changed, 900);
        // Nothing but new files, or nothing but files that went.
        assert_eq!(found(&before, files("/a", 5000, "+")), []);
        assert_eq!(found(&before, files("/a", 900, "-")), []);
        let folders = (0..900).map(|n| (format!("/a/{n}/"), "M"));
        assert_eq!(found(&before, folders), []);
    }

    #[test]
    fn it_stays_until_the_user_answers_and_comes_back() {
        let before = copy_of(&[("/a", 1000)]);
        let first = found(&before, files("/a", 900, "M"));
        let none = BTreeMap::new();
        let mut last = Copy {
            upheavals: still_open(&Copy::default(), first.clone(), &none),
            ..Copy::default()
        };
        assert_eq!(still_open(&last, Vec::new(), &none), first);
        // The good files are still those before the first time.
        let again = Upheaval {
            before: "later".into(),
            since: at("2026-12-09T12:00:00Z"),
            ..first[0].clone()
        };
        assert_eq!(still_open(&last, vec![again.clone()], &none), first);

        let accepted = [("/a".to_string(), at("2026-12-06T12:00:00Z"))].into();
        last.upheavals = still_open(&last, Vec::new(), &accepted);
        assert_eq!(last.upheavals, []);
        assert_eq!(still_open(&last, vec![again.clone()], &accepted), [again]);
    }
}
