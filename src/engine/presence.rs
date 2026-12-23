//! What each repository was seen to hold. The history says which copies were
//! made; only the repository says which ones are still there, and it has the
//! last word.

use super::disk::Space;
use super::files;
use super::history::{History, Outcome};
use super::messages::Snapshot;
use super::places::Places;
use super::settings::Settings;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;

/// The last look at one repository, by the window or after a copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub seen: Timestamp,
    /// The copies this computer made that are no longer there, the oldest
    /// first.
    pub gone: Vec<Gone>,
    /// The room there was. The disk may be unmounted most of the time.
    #[serde(default)]
    pub space: Option<Space>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    pub snapshot: String,
    pub made: Timestamp,
    /// The look that missed it first.
    pub noticed: Timestamp,
    /// Providence removed it, to make room.
    #[serde(default)]
    pub by_us: bool,
}

impl Presence {
    /// Compares the copies of `history` with the list a repository gave.
    ///
    /// The history must have been read before that list: a copy made in between
    /// would pass for one that disappeared.
    pub fn take(
        history: &History,
        destination: &str,
        snapshots: &[Snapshot],
        before: Option<&Self>,
        now: Timestamp,
    ) -> Self {
        // `restic tag` gives a copy another number and keeps the first one
        // beside it.
        let there: HashSet<&str> = snapshots.iter().flat_map(Snapshot::numbers).collect();
        let known: HashMap<&str, Timestamp> = before
            .iter()
            .flat_map(|before| &before.gone)
            .map(|one| (one.snapshot.as_str(), one.noticed))
            .collect();
        let mut gone: Vec<Gone> = history
            .of(destination)
            .filter_map(|entry| match &entry.outcome {
                Outcome::Copied(copy) => Some((copy, entry.started)),
                _ => None,
            })
            .map(|(copy, made)| (copy.snapshot.as_str(), copy.removed, made))
            .filter(|(snapshot, ..)| !there.contains(snapshot))
            .map(|(snapshot, by_us, made)| Gone {
                snapshot: snapshot.to_string(),
                by_us,
                made,
                noticed: known.get(snapshot).copied().unwrap_or(now),
            })
            .collect();
        gone.reverse();
        Self {
            seen: now,
            gone,
            space: before.and_then(|before| before.space),
        }
    }

    /// The last look at a repository. `None` before the first one. A damaged
    /// file is no reason to stop: the next look replaces it.
    pub fn load(places: &Places, destination: &str) -> Option<Self> {
        files::load(&places.presence(destination)).unwrap_or_else(|error| {
            tracing::warn!("cannot read the last look at the copies: {error}");
            None
        })
    }

    pub fn save(&self, places: &Places, destination: &str) -> io::Result<()> {
        files::save(&places.presence(destination), self)
    }

    /// The copies that disappeared without the user knowing about it.
    pub fn news(&self, settings: &Settings) -> Vec<Gone> {
        self.gone
            .iter()
            .filter(|one| !one.by_us && !settings.known_gone.contains(&one.snapshot))
            .cloned()
            .collect()
    }
}

/// The last look at each destination, by id.
pub fn of_all(places: &Places, settings: &Settings) -> BTreeMap<String, Presence> {
    settings
        .destinations
        .iter()
        .filter_map(|one| Some((one.id.clone(), Presence::load(places, &one.id)?)))
        .collect()
}

/// The history without the copies that are no longer there. Everything that
/// tells whether the files are safe starts from this one.
pub fn still_there(history: &History, looks: &BTreeMap<String, Presence>) -> History {
    let gone: HashSet<(&str, &str)> = looks
        .iter()
        .flat_map(|(id, look)| {
            look.gone
                .iter()
                .map(move |one| (id.as_str(), one.snapshot.as_str()))
        })
        .collect();
    let is_there = |destination: &str, outcome: &Outcome| match outcome {
        Outcome::Copied(copy) => !gone.contains(&(destination, copy.snapshot.as_str())),
        _ => true,
    };
    History {
        entries: history
            .entries
            .iter()
            .filter(|entry| is_there(&entry.destination, &entry.outcome))
            .cloned()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::history::tests::entry;
    use crate::engine::history::{Copy, Task};

    fn copied(snapshot: &str) -> Outcome {
        Outcome::Copied(Copy {
            snapshot: snapshot.into(),
            ..Copy::default()
        })
    }

    fn history() -> History {
        let mut history = History::default();
        for (day, snapshot) in [("08", "a"), ("09", "b"), ("10", "c")] {
            let at = format!("2026-12-{day}T08:00:00Z");
            history.add(entry(&at, Task::Copy, copied(snapshot)));
        }
        history
    }

    fn list(json: &str) -> Vec<Snapshot> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_copy_that_disappeared_is_named_with_the_day_it_was_missed_first() {
        let history = history();
        let at = |text: &str| -> Timestamp { text.parse().unwrap() };
        // `b` was given a tag by hand, which changed its number.
        let snapshots = list(
            r#"[{"id":"b2","original":"b","time":"2026-12-09T08:00:00Z","paths":["/a"]},
                {"id":"other","time":"2026-12-09T09:00:00Z","paths":["/a"]}]"#,
        );
        let first = Presence::take(&history, "d", &snapshots, None, at("2026-12-10T09:00:00Z"));
        let gone = |look: &Presence| -> Vec<String> {
            look.gone.iter().map(|one| one.snapshot.clone()).collect()
        };
        assert_eq!(gone(&first), ["a", "c"]);

        let next = at("2026-12-11T09:00:00Z");
        let second = Presence::take(&history, "d", &[], Some(&first), next);
        assert_eq!(gone(&second), ["a", "b", "c"]);
        assert_eq!(second.gone[0].noticed, first.seen);
        assert_eq!(second.gone[1].noticed, next);

        let settings = Settings {
            known_gone: ["a".to_string()].into(),
            ..Settings::default()
        };
        assert_eq!(second.news(&settings).len(), 2);
    }

    #[test]
    fn what_is_gone_no_longer_counts_as_the_last_copy() {
        let history = history();
        let snapshots = list(r#"[{"id":"a","time":"2026-12-08T08:00:00Z","paths":["/a"]}]"#);
        let now = "2026-12-10T09:00:00Z".parse().unwrap();
        let look = Presence::take(&history, "d", &snapshots, None, now);

        let left = still_there(&history, &[("d".to_string(), look.clone())].into());
        assert_eq!(left.last_copy("d").unwrap().1.snapshot, "a");
        // The same numbers at another destination are other copies.
        let left = still_there(&history, &[("other".to_string(), look)].into());
        assert_eq!(left, history);
    }
}
