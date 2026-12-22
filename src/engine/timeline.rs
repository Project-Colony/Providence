//! The past, day by day, for the bars of the timeline.

use super::history::{Drop, History, Outcome};
use super::messages::Snapshot;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use std::collections::{BTreeMap, HashSet};

/// What happened on one day at one destination.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Day {
    /// The copies made that day, the oldest first.
    pub copies: Vec<DayCopy>,
    /// A copy or a check failed that day, waits aside.
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DayCopy {
    pub snapshot: String,
    pub at: Timestamp,
    /// The day of `at` where the user is.
    pub date: Date,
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

    /// A copy was made, and something about it calls for a look.
    pub fn needs_a_look(&self) -> bool {
        self.unread() + self.missing() + self.nothing_from() > 0 || self.drop().is_some()
    }

    /// Two days seen as one.
    pub fn and(mut self, other: Self) -> Self {
        self.copies.extend(other.copies);
        self.failed |= other.failed;
        self
    }

    fn most(&self, number: impl Fn(&DayCopy) -> u64) -> u64 {
        self.copies.iter().map(number).max().unwrap_or(0)
    }

    pub fn changed_files(&self) -> u64 {
        self.copies.iter().map(|copy| copy.changed_files).sum()
    }
}

/// The days on which something happened. The history knows about failures and
/// unread files; `snapshots`, empty while the disk is away, adds the copies
/// made before this history, by another computer or by hand.
pub fn days(
    history: &History,
    destination: &str,
    snapshots: &[Snapshot],
    zone: &TimeZone,
) -> BTreeMap<Date, Day> {
    let mut days: BTreeMap<Date, Day> = BTreeMap::new();
    let date = |at: Timestamp| at.to_zoned_datetime(zone.clone()).date();

    for entry in history.of(destination) {
        match &entry.outcome {
            Outcome::Copied(copy) => {
                days.entry(date(entry.started))
                    .or_default()
                    .copies
                    .push(DayCopy {
                        snapshot: copy.snapshot.clone(),
                        at: entry.started,
                        date: date(entry.started),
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
                    })
            }
            Outcome::Failed(failure) if !failure.is_wait() => {
                days.entry(date(entry.ended)).or_default().failed = true;
            }
            _ => {}
        }
    }

    let known: HashSet<String> = days
        .values()
        .flat_map(|day| &day.copies)
        .map(|copy| copy.snapshot.clone())
        .collect();
    for snapshot in snapshots
        .iter()
        .filter(|snapshot| !known.contains(&snapshot.id))
    {
        let summary = snapshot.summary.unwrap_or_default();
        days.entry(date(snapshot.time))
            .or_default()
            .copies
            .push(DayCopy {
                snapshot: snapshot.id.clone(),
                at: snapshot.time,
                date: date(snapshot.time),
                changed_files: summary.files_new + summary.files_changed,
                added_bytes: summary.data_added,
                unread: 0,
                missing: 0,
                nothing_from: 0,
                drops: Vec::new(),
            });
    }

    for day in days.values_mut() {
        day.copies.sort_by_key(|copy| copy.at);
    }
    days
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
                {"id":"a","time":"2026-12-11T00:00:01+01:00","paths":["/a"]}]"#,
        )
        .unwrap();

        let days = days(&history, "d", &snapshots, &TimeZone::UTC);

        let dates: Vec<_> = days.keys().map(Date::to_string).collect();
        assert_eq!(dates, ["2026-11-01", "2026-12-10", "2026-12-12"]);
        let tenth = &days[&"2026-12-10".parse().unwrap()];
        assert_eq!((tenth.copies.len(), tenth.unread()), (1, 3));
        assert_eq!(tenth.changed_files(), 5);
        assert!(days[&"2026-12-12".parse().unwrap()].failed);
    }
}
