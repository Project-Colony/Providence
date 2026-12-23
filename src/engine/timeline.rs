//! The past, day by day, for the bars of the timeline.

use super::history::{Drop, History, Outcome, Task};
use super::messages::Snapshot;
use super::presence::Gone;
use super::upheaval::Upheaval;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use std::collections::{BTreeMap, HashMap, HashSet};

/// What is known about the copies of one destination, besides the history.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub destination: &'a str,
    /// What the repository lists, empty while the disk is away.
    pub snapshots: &'a [Snapshot],
    /// What it no longer lists.
    pub gone: &'a [Gone],
    /// The disk is there: its copies can be opened.
    pub here: bool,
}

/// What happened on one day.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Day {
    /// The copies made that day, the oldest first.
    pub copies: Vec<DayCopy>,
    /// A copy or a check failed that day, waits aside.
    pub failed: bool,
    /// How many copies of that day have disappeared from their disk.
    pub gone: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DayCopy {
    pub destination: String,
    /// The number that opens it.
    pub snapshot: String,
    /// The number it has in the history, which `restic tag` changes in the
    /// repository.
    pub recorded: String,
    pub at: Timestamp,
    /// The day of `at` where the user is.
    pub date: Date,
    pub here: bool,
    pub changed_files: u64,
    pub added_bytes: u64,
    /// Files that could not be read.
    pub unread: u64,
    /// Chosen folders that were not found.
    pub missing: u64,
    /// Chosen folders of which nothing was copied.
    pub nothing_from: u64,
    /// The folders that had just lost most of their files.
    pub drops: Vec<Drop>,
    /// The folders whose files had just changed all at once.
    pub upheavals: Vec<Upheaval>,
}

impl DayCopy {
    /// The same copy, with nothing to say about it.
    pub fn without_trouble(self) -> Self {
        Self {
            unread: 0,
            missing: 0,
            nothing_from: 0,
            drops: Vec::new(),
            upheavals: Vec::new(),
            ..self
        }
    }

    /// Is this the copy with this number, the one it has now or the one it was made
    /// with?
    pub fn is(&self, number: &str) -> bool {
        self.snapshot == number || self.recorded == number
    }
}

impl Day {
    pub fn unread(&self) -> u64 {
        self.most(|copy| copy.unread)
    }

    pub fn missing(&self) -> u64 {
        self.most(|copy| copy.missing)
    }

    pub fn nothing_from(&self) -> u64 {
        self.most(|copy| copy.nothing_from)
    }

    pub fn drop(&self) -> Option<&Drop> {
        self.copies.iter().find_map(|copy| copy.drops.first())
    }

    pub fn upheaval(&self) -> Option<&Upheaval> {
        self.copies.iter().find_map(|copy| copy.upheavals.first())
    }

    /// Something about this day calls for a look.
    pub fn needs_a_look(&self) -> bool {
        self.unread() + self.missing() + self.nothing_from() + self.gone > 0
            || self.drop().is_some()
            || self.upheaval().is_some()
    }

    /// Two days seen as one.
    pub fn and(mut self, other: Self) -> Self {
        self.copies.extend(other.copies);
        self.failed |= other.failed;
        self.gone += other.gone;
        self
    }

    fn most(&self, number: impl Fn(&DayCopy) -> u64) -> u64 {
        self.copies.iter().map(number).max().unwrap_or(0)
    }

    /// Two disks get the same changes, which must not count twice.
    pub fn changed_files(&self) -> u64 {
        let mut by_disk: BTreeMap<&str, u64> = BTreeMap::new();
        for copy in &self.copies {
            *by_disk.entry(&copy.destination).or_default() += copy.changed_files;
        }
        by_disk.into_values().max().unwrap_or(0)
    }
}

/// The days on which something happened at one or several destinations. The
/// history knows about failures and unread files; the repositories add the
/// copies made before this history, by another computer or by hand.
pub fn days(history: &History, sources: &[Source<'_>], zone: &TimeZone) -> BTreeMap<Date, Day> {
    let mut days: BTreeMap<Date, Day> = BTreeMap::new();
    for source in sources {
        add(&mut days, history, source, zone);
    }
    for day in days.values_mut() {
        day.copies.sort_by_key(|copy| copy.at);
    }
    days
}

fn add(days: &mut BTreeMap<Date, Day>, history: &History, source: &Source<'_>, zone: &TimeZone) {
    let date = |at: Timestamp| at.to_zoned_datetime(zone.clone()).date();
    let destination = source.destination;
    let mut known: HashSet<&str> = HashSet::new();
    let listed: HashMap<&str, &str> = source
        .snapshots
        .iter()
        .flat_map(|one| {
            let numbers = [one.original.as_deref(), Some(one.id.as_str())];
            numbers.map(|number| number.map(|number| (number, one.id.as_str())))
        })
        .flatten()
        .collect();

    for entry in history.of(destination) {
        match &entry.outcome {
            Outcome::Copied(copy) => {
                let id = listed.get(copy.snapshot.as_str()).copied();
                let id = id.unwrap_or(&copy.snapshot);
                known.insert(id);
                days.entry(date(entry.started))
                    .or_default()
                    .copies
                    .push(DayCopy {
                        destination: destination.to_string(),
                        snapshot: id.to_string(),
                        recorded: copy.snapshot.clone(),
                        at: entry.started,
                        date: date(entry.started),
                        here: source.here,
                        changed_files: copy.changed_files,
                        added_bytes: copy.added_bytes,
                        unread: copy.unread_count,
                        missing: copy.missing.len() as u64,
                        nothing_from: copy.nothing_from.len() as u64,
                        // The next copies carry it too, and it happened once.
                        drops: copy
                            .drops
                            .iter()
                            .filter(|drop| drop.since == entry.started)
                            .cloned()
                            .collect(),
                        upheavals: copy
                            .upheavals
                            .iter()
                            .filter(|one| one.since == entry.started)
                            .cloned()
                            .collect(),
                    });
            }
            // Room that could not be made is no day without a copy.
            Outcome::Failed(failure) if !failure.is_wait() && entry.task != Task::Cleaning => {
                days.entry(date(entry.ended)).or_default().failed = true;
            }
            _ => {}
        }
    }

    let others = source.snapshots.iter();
    for snapshot in others.filter(|snapshot| !known.contains(snapshot.id.as_str())) {
        let summary = snapshot.summary.unwrap_or_default();
        days.entry(date(snapshot.time))
            .or_default()
            .copies
            .push(DayCopy {
                destination: destination.to_string(),
                snapshot: snapshot.id.clone(),
                recorded: snapshot.id.clone(),
                at: snapshot.time,
                date: date(snapshot.time),
                here: source.here,
                changed_files: summary.files_new + summary.files_changed,
                added_bytes: summary.data_added,
                unread: 0,
                missing: 0,
                nothing_from: 0,
                drops: Vec::new(),
                upheavals: Vec::new(),
            });
    }

    for one in source.gone {
        days.entry(date(one.made)).or_default().gone += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::failure::Failure;
    use crate::engine::history::tests::entry;
    use crate::engine::history::{Copy, Task};

    #[test]
    fn history_and_repository_make_one_timeline() {
        let copied = |snapshot: &str, unread_count| {
            Outcome::Copied(Copy {
                snapshot: snapshot.into(),
                unread_count,
                changed_files: 5,
                ..Copy::default()
            })
        };
        let mut history = History::default();
        history.add(entry("2026-12-10T22:30:00Z", Task::Copy, copied("a", 3)));
        history.add(entry(
            "2026-12-12T10:00:00Z",
            Task::Copy,
            Outcome::Failed(Failure::DiskFull),
        ));
        history.add(entry(
            "2026-12-13T10:00:00Z",
            Task::Copy,
            Outcome::Failed(Failure::DestinationAbsent),
        ));
        let snapshots: Vec<Snapshot> = serde_json::from_str(
            r#"[{"id":"old","time":"2026-11-01T10:00:00+01:00","paths":["/a"]},
                {"id":"a2","original":"a","time":"2026-12-11T00:00:01+01:00","paths":["/a"]}]"#,
        )
        .unwrap();

        let gone = Gone {
            by_us: false,
            snapshot: "z".into(),
            made: "2026-10-01T10:00:00Z".parse().unwrap(),
            noticed: "2026-12-13T10:00:00Z".parse().unwrap(),
        };
        let source = Source {
            destination: "d",
            snapshots: &snapshots,
            gone: std::slice::from_ref(&gone),
            here: true,
        };
        let days = days(&history, &[source], &TimeZone::UTC);

        let dates: Vec<_> = days.keys().map(Date::to_string).collect();
        assert_eq!(
            dates,
            ["2026-10-01", "2026-11-01", "2026-12-10", "2026-12-12"]
        );
        let first = &days[&"2026-10-01".parse().unwrap()];
        assert!(first.gone == 1 && first.copies.is_empty() && first.needs_a_look());
        let tenth = &days[&"2026-12-10".parse().unwrap()];
        assert_eq!((tenth.copies.len(), tenth.unread()), (1, 3));
        assert_eq!(tenth.changed_files(), 5);
        assert_eq!(tenth.copies[0].snapshot, "a2", "the number that opens it");
        assert_eq!(tenth.copies[0].recorded, "a", "the one of the history");
        assert!(days[&"2026-12-12".parse().unwrap()].failed);
    }

    #[test]
    fn two_disks_share_the_days() {
        let mut history = History::default();
        for (id, hour) in [("d", 8), ("e", 12)] {
            let copied = Outcome::Copied(Copy {
                snapshot: id.into(),
                changed_files: 5,
                ..Copy::default()
            });
            let at = format!("2026-12-10T{hour:02}:00:00Z");
            let mut one = entry(&at, Task::Copy, copied);
            one.destination = id.into();
            history.add(one);
        }
        let source = |destination, here| Source {
            destination,
            snapshots: &[],
            gone: &[],
            here,
        };
        let both = [source("e", true), source("d", false)];
        let days = days(&history, &both, &TimeZone::UTC);
        let day = &days[&"2026-12-10".parse().unwrap()];
        let made = day.copies.iter().map(|copy| (&*copy.snapshot, copy.here));
        assert_eq!(made.collect::<Vec<_>>(), [("d", false), ("e", true)]);
        assert_eq!(day.changed_files(), 5, "the same files on both");
    }
}
