//! Which copies may go to make room, and what the user agreed to.
//!
//! restic applies the rule: everything of the last 30 days, then one copy a week
//! for a year, then one a month for ever. This module only takes copies off its
//! list. Nothing here starts on its own: the user looks at the days that would go
//! and says yes, and only those copies ever leave.

use super::due::{self, days_since};
use super::failure::Failure;
use super::files;
use super::history::{Copy, History, Outcome, Task};
use super::messages::Snapshot;
use super::places::Places;
use super::repository::{is_own_settings, path_in_copy};
use super::settings::KeptDay;
use super::status::DestinationStatus;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io;

/// Days between the answer of the user and the work, to change their mind.
const DELAY: i32 = 7;
/// A check older than this says too little about the copies that stay.
const CHECK_IS_OLD: i32 = 14;
/// A clock may be this wrong without anyone noticing, in seconds.
const CLOCK_ERROR: i64 = 3600;

/// What the user agreed to at one destination. The window writes it, and removes it
/// when the user changes their mind; the pass that does the work removes it at the
/// end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    pub at: Timestamp,
    /// Not before.
    pub due: Timestamp,
    /// The copies that go, the oldest first.
    pub copies: Vec<Leaving>,
    /// The room this gives, as restic worked it out then.
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaving {
    pub snapshot: String,
    pub made: Timestamp,
}

impl Agreed {
    /// `at_once` is for a disk that is nearly full.
    pub fn new(copies: &[&Snapshot], bytes: u64, at_once: bool, now: &ZonedDateTime) -> Self {
        let due = if at_once {
            now.clone()
        } else {
            now.saturating_add(DELAY.days())
        };
        Self {
            at: now.timestamp(),
            due: due.timestamp(),
            copies: copies
                .iter()
                .map(|one| Leaving {
                    snapshot: one.id.clone(),
                    made: one.time,
                })
                .collect(),
            bytes,
        }
    }

    /// `None` when nothing was agreed. A damaged file is worth no more than that:
    /// nothing goes, and the user can ask again.
    pub fn load(places: &Places, destination: &str) -> Option<Self> {
        files::load(&places.cleaning(destination)).unwrap_or_else(|error| {
            tracing::warn!("cannot read what the user agreed to: {error}");
            None
        })
    }

    pub fn save(&self, places: &Places, destination: &str) -> io::Result<()> {
        files::save(&places.cleaning(destination), self)
    }

    pub fn remove(places: &Places, destination: &str) -> io::Result<()> {
        files::remove(&places.cleaning(destination))
    }

    fn holds(&self, copy: &Snapshot) -> bool {
        self.copies.iter().any(|one| copy.is(&one.snapshot))
    }

    /// Those of `copies` the user agreed to. A copy that would go too, because it got
    /// older since, waits for another question.
    pub fn among(&self, copies: Vec<&Snapshot>) -> Vec<String> {
        let copies = copies.into_iter().filter(|one| self.holds(one));
        copies.map(|one| one.id.clone()).collect()
    }

    /// Is it time? What failed is tried again the next day, and what was only put off
    /// at the next pass. So is what waited for an answer of the user, except for a wrong
    /// date: only the disk tells whether that is over.
    pub fn is_due(&self, destination: &str, history: &History, now: &ZonedDateTime) -> bool {
        let last = history.last(destination, Task::Cleaning);
        let has_failed_today = last.is_some_and(|last| match &last.outcome {
            Outcome::Failed(Failure::NoneMayGo { why }) if *why != Obstacle::Clock => false,
            Outcome::Failed(failure) => {
                !failure.is_wait() && last.ended >= self.at && days_since(last.ended, now) == 0
            }
            _ => false,
        });
        self.due <= now.timestamp() && !has_failed_today
    }
}

/// What is known about the copies besides their list.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// Without the copies that are gone.
    pub history: &'a History,
    pub destination: &'a str,
    pub kept: &'a [KeptDay],
    pub zone: &'a TimeZone,
}

/// The name this computer has in the copies it made. `None` before the first one.
pub fn host<'a>(all: &'a [Snapshot], facts: &Facts<'_>) -> Option<&'a str> {
    let (_, last) = facts.history.last_copy(facts.destination)?;
    let last = all.iter().find(|one| one.is(&last.snapshot))?;
    Some(&last.hostname)
}

/// The copies that go, the oldest first, out of those the rule of restic lets go
/// (`thinned`, by number).
///
/// Whatever the rule says, these stay: the newest copy, the newest one without a gap,
/// the oldest, those of the days the user keeps, the last one that has a folder which
/// is no longer copied, and a copy without a gap beside one that has some.
pub fn going<'a>(
    all: &'a [Snapshot],
    thinned: &HashSet<String>,
    facts: &Facts<'_>,
) -> Vec<&'a Snapshot> {
    let Some(host) = host(all, facts) else {
        return Vec::new();
    };
    let mut ours: Vec<&Snapshot> = all
        .iter()
        .filter(|one| one.is_ours() && one.hostname == host)
        .collect();
    ours.sort_by_key(|one| one.time);
    let (Some(oldest), Some(newest)) = (ours.first(), ours.last()) else {
        return Vec::new();
    };
    let (oldest, newest) = (oldest.time, newest.time);

    let reports = Reports::new(facts);
    let mut staying: HashSet<&str> = ours
        .iter()
        // Two copies may have the same date.
        .filter(|one| one.time == newest || one.time == oldest || is_kept(one.time, facts.kept))
        .map(|one| one.id.as_str())
        .collect();
    staying.extend(
        ours.iter()
            .filter(|one| !thinned.contains(&one.id))
            .map(|one| one.id.as_str()),
    );
    let whole = ours.iter().rfind(|one| reports.is_whole(one));
    staying.extend(whole.map(|one| one.id.as_str()));

    let mut seen: HashSet<String> = HashSet::new();
    for copy in ours.iter().rev() {
        let mut has_the_last = false;
        for folder in reports.folders(copy) {
            has_the_last |= seen.insert(folder);
        }
        if has_the_last {
            staying.insert(&copy.id);
        }
    }

    // The first of the two is the shorter one.
    let periods: [fn(Date) -> (i16, i8); 2] = [week, month];
    let date = |one: &Snapshot| one.time.to_zoned_datetime(facts.zone.clone()).date();
    let with_gaps: Vec<&Snapshot> = ours
        .iter()
        .copied()
        .filter(|one| staying.contains(one.id.as_str()) && !reports.is_whole(one))
        .collect();
    for copy in with_gaps {
        let beside = periods.iter().find_map(|period| {
            let mut near = ours
                .iter()
                .rev()
                .filter(|one| period(date(one)) == period(date(copy)) && reports.is_whole(one))
                .peekable();
            let newest = near.peek().copied()?;
            Some(
                near.find(|one| staying.contains(one.id.as_str()))
                    .unwrap_or(newest),
            )
        });
        staying.extend(beside.map(|one| one.id.as_str()));
    }

    ours.retain(|one| !staying.contains(one.id.as_str()));
    ours
}

fn week(date: Date) -> (i16, i8) {
    let week = date.iso_week_date();
    (week.year(), week.week())
}

fn month(date: Date) -> (i16, i8) {
    (date.year(), date.month())
}

/// Was a copy made on one of these days?
pub fn is_kept(made: Timestamp, kept: &[KeptDay]) -> bool {
    kept.iter().any(|day| day.holds(made))
}

/// What the history says of each copy.
struct Reports<'a>(HashMap<&'a str, &'a Copy>);

impl<'a> Reports<'a> {
    fn new(facts: &Facts<'a>) -> Self {
        let entries = facts.history.of(facts.destination);
        let copies = entries.filter_map(|entry| match &entry.outcome {
            Outcome::Copied(copy) => Some((copy.snapshot.as_str(), copy)),
            _ => None,
        });
        Self(copies.collect())
    }

    fn of(&self, copy: &Snapshot) -> Option<&Copy> {
        let made_as = copy
            .original
            .as_deref()
            .and_then(|number| self.0.get(number));
        made_as.or_else(|| self.0.get(copy.id.as_str())).copied()
    }

    /// Nothing is missing from this copy, as far as anyone knows.
    fn is_whole(&self, copy: &Snapshot) -> bool {
        self.of(copy).is_some_and(|report| {
            !report.is_partial() && report.drops.is_empty() && report.upheavals.is_empty()
        })
    }

    /// The chosen folders this copy has files from.
    fn folders(&self, copy: &Snapshot) -> Vec<String> {
        let report = self.of(copy);
        let is_empty = |path: &String| {
            let mut counts = report.iter().flat_map(|report| &report.folders);
            counts.any(|one| one.path == *path && one.files == 0)
        };
        copy.paths
            .iter()
            .map(|path| path_in_copy(path.as_ref()))
            .filter(|path| !is_own_settings(path) && !is_empty(path))
            .collect()
    }
}

/// Why no copy may go now. The first ones are questions the user has not answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obstacle {
    /// Copies disappeared, and nobody knows why.
    Gone,
    /// A folder lost most of its files. The older copies may be all that is left.
    Drop,
    /// The files of a folder were changed all at once.
    Upheaval,
    /// A file changed behind its dates.
    Different,
    /// No copy to keep.
    NoCopy,
    /// The last copy, restore test or check went wrong.
    CopyFailed,
    TestFailed,
    CheckFailed,
    /// None for two weeks.
    CheckIsOld,
    /// The clock of this computer was wrong, or is.
    Clock,
}

/// Is there a reason to let nothing go? `listed` is what the repository holds, and
/// `last_pass` the last one of all.
pub fn obstacle(
    one: &DestinationStatus,
    history: &History,
    listed: &[Snapshot],
    last_pass: Option<Timestamp>,
    now: &ZonedDateTime,
) -> Option<Obstacle> {
    let id = &one.destination.id;
    let went_wrong = |task| match history.last(id, task).map(|last| &last.outcome) {
        // A full disk is a reason to make room.
        Some(Outcome::Failed(Failure::DiskFull | Failure::NoReserve { .. })) => false,
        Some(Outcome::Failed(failure)) => !failure.is_wait(),
        _ => false,
    };
    let is_to_come = |at: Timestamp| at.as_second() > now.timestamp().as_second() + CLOCK_ERROR;
    let is_old = |at: Timestamp| days_since(at, now) > CHECK_IS_OLD;
    let Some((made, copy)) = &one.last_copy else {
        return Some(if one.gone.is_empty() {
            Obstacle::NoCopy
        } else {
            Obstacle::Gone
        });
    };
    let mut started = history.of(id).map(|entry| entry.started);
    [
        (!one.gone.is_empty(), Obstacle::Gone),
        (!copy.drops.is_empty(), Obstacle::Drop),
        (!copy.upheavals.is_empty(), Obstacle::Upheaval),
        (!one.different.is_empty(), Obstacle::Different),
        (went_wrong(Task::Copy), Obstacle::CopyFailed),
        (went_wrong(Task::RestoreTest), Obstacle::TestFailed),
        (went_wrong(Task::ReadCheck), Obstacle::CheckFailed),
        (
            due::is_clock_wrong(*made, now)
                || last_pass.is_some_and(is_to_come)
                || started.any(is_to_come)
                || listed.iter().any(|one| is_to_come(one.time)),
            Obstacle::Clock,
        ),
        (one.last_read_check.is_none_or(is_old), Obstacle::CheckIsOld),
    ]
    .into_iter()
    .find_map(|(is_there, obstacle)| is_there.then_some(obstacle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::history::tests::entry;
    use crate::engine::history::{Drop, FolderCount, RestoreTest};
    use crate::engine::settings::{DiskKind, Settings};
    use std::collections::BTreeMap;

    /// A made-up past of one disk.
    struct Past {
        zone: TimeZone,
        copies: Vec<Snapshot>,
        history: History,
        kept: Vec<KeptDay>,
    }

    impl Past {
        fn new() -> Self {
            Self {
                zone: TimeZone::get("Europe/Brussels").unwrap(),
                copies: Vec::new(),
                history: History::default(),
                kept: Vec::new(),
            }
        }

        /// A copy of these folders, made then.
        fn add(&mut self, at: &str, folders: &[&str], report: Copy) -> String {
            let at = self.at(at);
            self.add_at(at, folders, report)
        }

        fn add_at(&mut self, at: Timestamp, folders: &[&str], report: Copy) -> String {
            let id = format!("copy{:04}", self.copies.len());
            let paths = serde_json::json!(folders);
            let json = serde_json::json!({"id": id, "time": at, "hostname": "laptop",
                "tags": ["providence"], "paths": paths});
            self.copies.push(serde_json::from_value(json).unwrap());
            let report = Copy {
                snapshot: id.clone(),
                ..report
            };
            let made = entry(&at.to_string(), Task::Copy, Outcome::Copied(report));
            // `History::add` keeps the details of the last copy only.
            self.history.entries.push(made);
            id
        }

        fn at(&self, text: &str) -> Timestamp {
            let at: jiff::civil::DateTime = text.parse().unwrap();
            at.to_zoned_datetime(self.zone.clone()).unwrap().timestamp()
        }

        /// What restic answers for the rule. The tests with the real one compare.
        fn thinned(&self) -> HashSet<String> {
            let date = |one: &Snapshot| one.time.to_zoned_datetime(self.zone.clone()).date();
            let mut all: Vec<&Snapshot> = self.copies.iter().collect();
            all.sort_by_key(|one| std::cmp::Reverse(one.time));
            let newest = date(all[0]);
            let (mut weeks, mut months) = (HashSet::new(), HashSet::new());
            let goes = all.iter().filter(|one| {
                let made = date(one);
                let is_recent = made > newest.saturating_sub(30.days());
                let in_year = made > newest.saturating_sub(1.year());
                let of_week = weeks.insert(week(made)) && in_year;
                !(months.insert(month(made)) || of_week || is_recent)
            });
            goes.map(|one| one.id.clone()).collect()
        }

        fn going(&self) -> Vec<String> {
            let facts = Facts {
                history: &self.history,
                destination: "d",
                kept: &self.kept,
                zone: &self.zone,
            };
            let going = going(&self.copies, &self.thinned(), &facts);
            going.into_iter().map(|one| one.id.clone()).collect()
        }
    }

    fn partial() -> Copy {
        Copy {
            unread_count: 1,
            ..Copy::default()
        }
    }

    /// Two years of copies at the hours when clocks change, with gaps, two copies at the
    /// same moment, and folders that come and go. Whatever comes out, some copies stay.
    #[test]
    fn whatever_the_calendar_the_copies_that_count_stay() {
        // Drawn once, so that a failure can be read again.
        let mut seed: u64 = 7;
        let mut draw = |below: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below
        };
        for round in 0..40 {
            let mut past = Past::new();
            let first: Date = "2024-12-20".parse().unwrap();
            for day in 0..760 {
                // Round 0 has every day, the others miss some.
                if round > 0 && draw(10) < round % 9 {
                    continue;
                }
                let date = first.saturating_add(i64::from(day).days());
                let hour = i8::try_from(draw(24)).unwrap();
                let at = date.at(hour, 30, 0, 0).to_zoned_datetime(past.zone.clone());
                let at = at.unwrap().timestamp();
                let folders: &[&str] = match day {
                    0..100 => &["/home/ada/Docs", "/home/ada/Old"],
                    400..420 => &["/home/ada/Docs", "/home/ada/Trip"],
                    _ => &["/home/ada/Docs"],
                };
                let report = if draw(3) == 0 {
                    partial()
                } else {
                    Copy::default()
                };
                past.add_at(at, folders, report.clone());
                if draw(20) == 0 {
                    past.add_at(at, folders, report);
                }
                if draw(90) == 0 {
                    past.kept.push(KeptDay::new(date, &past.zone));
                }
            }

            let going: HashSet<String> = past.going().into_iter().collect();
            let stays = |one: &&Snapshot| !going.contains(&one.id);
            let staying: Vec<&Snapshot> = past.copies.iter().filter(stays).collect();
            assert!(going.len() > 50, "round {round}: {}", going.len());
            assert!(
                going.is_subset(&past.thinned()),
                "only what the rule lets go"
            );
            let has = |one: Option<&Snapshot>| one.is_some_and(|one| !going.contains(&one.id));
            assert!(has(past.copies.first()) && has(past.copies.last()));
            let facts = Facts {
                history: &past.history,
                destination: "d",
                kept: &past.kept,
                zone: &past.zone,
            };
            let reports = Reports::new(&facts);
            assert!(has(past.copies.iter().rfind(|one| reports.is_whole(one))));
            for folder in ["/home/ada/Docs", "/home/ada/Old", "/home/ada/Trip"] {
                let has_it = |one: &&Snapshot| one.paths.iter().any(|path| path == folder);
                assert!(has(past.copies.iter().rfind(has_it)), "{folder}");
            }
            assert!(
                past.copies
                    .iter()
                    .all(|one| !is_kept(one.time, &past.kept) || stays(&one))
            );
            // A copy with a gap has one without beside it, when there was one.
            let date = |one: &Snapshot| one.time.to_zoned_datetime(past.zone.clone()).date();
            for copy in &staying {
                let (one_week, one_month) = (week(date(copy)), month(date(copy)));
                let near = |one: &&Snapshot| {
                    let is_near = week(date(one)) == one_week || month(date(one)) == one_month;
                    is_near && reports.is_whole(one)
                };
                if past.copies.iter().any(|one| near(&one)) {
                    assert!(staying.iter().any(near), "round {round}: {}", copy.time);
                }
            }
        }
    }

    #[test]
    fn a_whole_copy_stays_beside_the_partial_one_of_its_week() {
        let mut past = Past::new();
        let docs = &["/home/ada/Docs"];
        past.add("2026-01-05T10:00", docs, Copy::default());
        // The rule keeps the last one of the week, which lacks a file.
        let whole = past.add("2026-08-04T10:00", docs, Copy::default());
        let older = past.add("2026-08-03T10:00", docs, Copy::default());
        let lacks = past.add("2026-08-06T10:00", docs, partial());
        past.add("2026-12-20T10:00", docs, Copy::default());
        past.copies.sort_by_key(|one| one.time);
        let thinned = past.thinned();
        assert!(thinned.contains(&whole) && !thinned.contains(&lacks));
        assert_eq!(past.going(), [older]);
    }

    /// Kept in Brussels, looked at in Tokyo: the copy of 23:30 has the date of the next
    /// day there.
    #[test]
    fn a_day_is_kept_for_ever_in_every_time_zone() {
        let mut past = Past::new();
        let docs = &["/home/ada/Docs"];
        past.add("2026-01-05T10:00", docs, Copy::default());
        let late = past.add("2026-03-10T23:30", docs, Copy::default());
        past.add("2026-03-12T10:00", docs, Copy::default());
        past.add("2026-12-20T10:00", docs, Copy::default());
        assert_eq!(past.going(), [late.as_str()]);
        past.kept = vec![KeptDay::new("2026-03-10".parse().unwrap(), &past.zone)];
        past.zone = TimeZone::get("Asia/Tokyo").unwrap();
        assert_eq!(past.going(), Vec::<String>::new());

        let brussels = TimeZone::get("Europe/Brussels").unwrap();
        for (date, hours) in [("2026-03-29", 23), ("2026-10-25", 25), ("2026-12-31", 24)] {
            let day = KeptDay::new(date.parse().unwrap(), &brussels);
            assert_eq!(day.to.as_second() - day.from.as_second(), hours * 3600);
        }
    }

    #[test]
    fn copies_of_another_computer_and_those_made_by_hand_never_go() {
        let mut past = Past::new();
        let docs = &["/home/ada/Docs"];
        past.add("2026-01-05T10:00", docs, Copy::default());
        let ours = past.add("2026-03-10T10:00", docs, Copy::default());
        let other = past.add("2026-03-10T11:00", docs, Copy::default());
        let by_hand = past.add("2026-03-10T12:00", docs, Copy::default());
        past.add("2026-03-12T10:00", docs, Copy::default());
        past.add("2026-12-20T10:00", docs, Copy::default());
        past.copies[2].hostname = "desktop".into();
        past.copies[3].tags = vec!["mine".into()];
        assert!(past.thinned().contains(&other) && past.thinned().contains(&by_hand));
        assert_eq!(past.going(), [ours]);

        // Nothing made here: nothing to say about the others.
        past.history = History::default();
        assert_eq!(past.going(), Vec::<String>::new());
    }

    #[test]
    fn a_folder_that_was_empty_in_the_end_keeps_its_last_files() {
        let mut past = Past::new();
        let both = &["/home/ada/Docs", "/home/ada/Photos"];
        let counted = |photos| Copy {
            folders: vec![FolderCount {
                // Another text on Windows.
                path: path_in_copy("/home/ada/Photos".as_ref()),
                files: photos,
                bytes: 0,
                game: None,
            }],
            ..Copy::default()
        };
        past.add("2026-01-05T10:00", both, counted(9));
        let last = past.add("2026-03-10T10:00", both, counted(9));
        let empty = past.add("2026-03-11T10:00", both, counted(0));
        past.add("2026-03-12T10:00", both, counted(0));
        past.add("2026-12-20T10:00", both, counted(0));
        assert!(past.thinned().contains(&last));
        assert_eq!(past.going(), [empty]);
    }

    #[test]
    fn nothing_goes_before_the_questions_are_answered() {
        let now: ZonedDateTime = "2026-12-20T12:00[UTC]".parse().unwrap();
        let destination = super::super::settings::Destination {
            id: "d".into(),
            name: "Disk".into(),
            address: "/mnt/disk".into(),
            disk: DiskKind::AlwaysPlugged,
            added: "2026-01-01T00:00:00Z".parse().unwrap(),
            repository: Some("r".into()),
            sheet_confirmed: true,
            practice: Default::default(),
            volume: None,
        };
        let settings = Settings {
            destinations: vec![destination],
            ..Settings::default()
        };
        let good = || {
            let mut history = History::default();
            let copied = Outcome::Copied(Copy::default());
            history.add(entry("2026-12-20T02:00:00Z", Task::Copy, copied));
            let checked = Outcome::Checked { part: 1 };
            history.add(entry("2026-12-08T02:00:00Z", Task::ReadCheck, checked));
            history
        };
        let with =
            |settings: &Settings, change: &dyn Fn(&mut History), listed: &[Snapshot], last| {
                let mut history = good();
                change(&mut history);
                let all = DestinationStatus::all(settings, &history, &BTreeMap::new(), &now);
                obstacle(&all[0], &history, listed, last, &now)
            };
        let after = |outcome: Outcome, task| {
            let add = |history: &mut History| {
                history.add(entry("2026-12-20T03:00:00Z", task, outcome.clone()));
            };
            with(&settings, &add, &[], None)
        };
        let failed = |failure: Failure, task| after(Outcome::Failed(failure), task);
        let damaged = || Failure::Damaged { detail: "x".into() };

        assert_eq!(with(&settings, &|_| {}, &[], None), None);
        assert_eq!(failed(damaged(), Task::Copy), Some(Obstacle::CopyFailed));
        assert_eq!(
            failed(damaged(), Task::RestoreTest),
            Some(Obstacle::TestFailed)
        );
        assert_eq!(
            failed(damaged(), Task::ReadCheck),
            Some(Obstacle::CheckFailed)
        );
        // Room is what is missing, and a disk that is away has nothing wrong.
        assert_eq!(failed(Failure::DiskFull, Task::Copy), None);
        assert_eq!(failed(Failure::DestinationAbsent, Task::Copy), None);

        let since = "2026-12-20T03:00:00Z".parse().unwrap();
        let dropped = Copy {
            drops: vec![Drop {
                path: "/home/ada/Photos".into(),
                before: 100,
                after: 1,
                since,
                game: None,
            }],
            ..Copy::default()
        };
        let dropped = Outcome::Copied(dropped);
        assert_eq!(after(dropped.clone(), Task::Copy), Some(Obstacle::Drop));
        let accepted = Settings {
            accepted_drops: [("/home/ada/Photos".to_string(), since)].into(),
            ..settings.clone()
        };
        let add = |history: &mut History| {
            history.add(entry("2026-12-20T03:00:00Z", Task::Copy, dropped.clone()));
        };
        assert_eq!(with(&accepted, &add, &[], None), None, "the user answered");

        let odd = Outcome::Tested(RestoreTest {
            files: 1,
            different: vec![crate::engine::history::Different {
                path: "/a".into(),
                snapshot: "s".into(),
                since,
                seen: crate::engine::files::Stamp::of(&std::env::temp_dir()).unwrap(),
            }],
            ..RestoreTest::default()
        });
        assert_eq!(after(odd, Task::RestoreTest), Some(Obstacle::Different));

        let old = |history: &mut History| {
            history.entries[1].ended = "2026-12-04T02:00:00Z".parse().unwrap()
        };
        assert_eq!(with(&settings, &old, &[], None), Some(Obstacle::CheckIsOld));
        let future = "2027-01-01T00:00:00Z".parse().unwrap();
        assert_eq!(
            with(&settings, &|_| {}, &[], Some(future)),
            Some(Obstacle::Clock)
        );
        let listed = r#"[{"id":"x","time":"2030-01-01T00:00:00Z","paths":[]}]"#;
        let listed: Vec<Snapshot> = serde_json::from_str(listed).unwrap();
        assert_eq!(
            with(&settings, &|_| {}, &listed, None),
            Some(Obstacle::Clock)
        );
        let nothing = |history: &mut History| history.entries.clear();
        assert_eq!(with(&settings, &nothing, &[], None), Some(Obstacle::NoCopy));
    }

    #[test]
    fn a_week_to_change_ones_mind_and_a_day_after_a_failure() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let now = |text: &str| -> ZonedDateTime { text.parse().unwrap() };
        assert_eq!(Agreed::load(&places, "d"), None);
        let copies = r#"[{"id":"b2","original":"b","time":"2026-01-01T00:00:00Z","paths":[]},
            {"id":"new","time":"2026-01-02T00:00:00Z","paths":[]}]"#;
        let copies: Vec<Snapshot> = serde_json::from_str(copies).unwrap();
        // It got another number since.
        let before = Snapshot {
            id: "b".into(),
            original: None,
            ..copies[0].clone()
        };
        // The clocks changed in between.
        let start = now("2026-10-20T09:00[Europe/Brussels]");
        let agreed = Agreed::new(&[&before], 5, false, &start);
        agreed.save(&places, "d").unwrap();
        assert_eq!(Agreed::load(&places, "d"), Some(agreed.clone()));
        assert_eq!(agreed.among(copies.iter().collect()), ["b2"]);

        let mut history = History::default();
        let is_due = |history: &History, at: &str| agreed.is_due("d", history, &now(at));
        assert!(!is_due(&history, "2026-10-27T08:59[Europe/Brussels]"));
        assert!(is_due(&history, "2026-10-27T09:00[Europe/Brussels]"));
        let failed = |failure| Outcome::Failed(failure);
        let at = "2026-10-27T09:00:00Z";
        history.add(entry(at, Task::Cleaning, failed(Failure::Interrupted)));
        assert!(is_due(&history, "2026-10-27T11:00[Europe/Brussels]"));
        history.add(entry(at, Task::Cleaning, failed(Failure::ReadOnly)));
        assert!(!is_due(&history, "2026-10-27T11:00[Europe/Brussels]"));
        assert!(is_due(&history, "2026-10-28T00:10[Europe/Brussels]"));

        let at_once = Agreed::new(&[], 5, true, &start);
        assert!(at_once.is_due("d", &history, &start));
        Agreed::remove(&places, "d").unwrap();
        assert_eq!(Agreed::load(&places, "d"), None);
    }
}
