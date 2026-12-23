//! When a copy or a check is due, and what state a destination is in.
//!
//! Everything counts in calendar days of the user's time zone, not in hours:
//! a day of 23 or 25 hours changes nothing, and a copy made at 9 one day does
//! not push the next one to after 9.

use super::failure::Failure;
use super::history::{Different, History, Outcome, Task};
use super::repository::PARTS;
use super::settings::{Destination, DiskKind};
use super::steam;
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp, ToSpan, ZonedDateTime};
use serde::Serialize;
use std::collections::HashSet;

/// Days between two restore tests.
const RESTORE_TEST_EVERY: i32 = 30;
/// How long what is due waits for a game to end.
pub const LONGEST_GAME: SignedDuration = SignedDuration::from_hours(6);
/// Days between two read checks.
const READ_CHECK_EVERY: i32 = 7;

/// The states of a destination, from the best to the worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    UpToDate,
    Waiting,
    Late,
    Failed,
}

/// The state of a destination and what explains it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Verdict {
    pub state: State,
    /// Days since the last copy, or since the destination was added when there
    /// is none. Negative when the clock went back past it.
    pub days: i32,
    /// Why the last attempt did not end in a copy, or why a check failed.
    pub reason: Option<Failure>,
    /// The chosen folders the last copy knows nothing about, as paths inside a
    /// copy: they were added since.
    pub not_copied: Vec<String>,
}

impl DiskKind {
    /// How many days a copy is good for.
    fn every(self) -> i32 {
        match self {
            Self::AlwaysPlugged => 1,
            Self::Removable => 7,
        }
    }

    /// From how many days on a copy is late: twice its rhythm and a day.
    fn late_after(self) -> i32 {
        2 * self.every() + 1
    }
}

/// Calendar days from `then` to `now`. Negative when `then` is in the future.
pub fn days_since(then: Timestamp, now: &ZonedDateTime) -> i32 {
    let then = then.to_zoned_datetime(now.time_zone().clone()).date();
    now.date().duration_since(then).as_hours().div_euclid(24) as i32
}

/// Was the clock wrong when this copy was made, or is it now?
pub fn is_clock_wrong(copy: Timestamp, now: &ZonedDateTime) -> bool {
    is_past_a_day(days_since(copy, now))
}

/// A traveller may gain a day. Beyond that the clock was wrong, and nobody can tell
/// how old the last copy is.
fn is_past_a_day(days: i32) -> bool {
    days < -1
}

/// Is a copy due, provided the disk is there? Once a day for both kinds: a
/// removable disk is copied as soon as it is plugged in. Sooner when one of the
/// `folders` a copy would hold now is not in the last one. A last copy in the
/// future, from a clock that was wrong, counts as none.
pub fn copy_is_due(
    destination: &Destination,
    history: &History,
    folders: &[String],
    now: &ZonedDateTime,
) -> bool {
    history
        .last_copy(&destination.id)
        .is_none_or(|(at, _)| days_since(at, now) != 0)
        || !not_copied(destination, history, folders).is_empty()
}

/// Does a copy or a check that is due wait for the end of a game? Not longer than
/// [`LONGEST_GAME`], counted from the first pass that could have made it: a computer that
/// is on only to play would never get one.
pub fn waits_for_game(put_off: Timestamp, now: Timestamp) -> bool {
    // A clock that went back must not make it wait for a year.
    (0..LONGEST_GAME.as_secs()).contains(&(now.as_second() - put_off.as_second()))
}

/// Is this a disk that may be gone before the end of the game? One that comes
/// now and then does not wait when its last copy is a week old.
pub fn is_passing_by(destination: &Destination, history: &History, now: &ZonedDateTime) -> bool {
    let kind = destination.disk;
    kind == DiskKind::Removable
        && history
            .last_copy(&destination.id)
            .is_none_or(|(at, _)| !(0..kind.every()).contains(&days_since(at, now)))
}

/// Which of the `folders` are not in the last copy. None when there is no copy,
/// or when its folders could not be counted.
fn not_copied(destination: &Destination, history: &History, folders: &[String]) -> Vec<String> {
    let Some((_, copy)) = history.last_copy(&destination.id) else {
        return Vec::new();
    };
    let is_new = |folder: &&String| {
        !copy.folders.iter().any(|known| match folder.as_str() {
            steam::ALL => known.game.is_some() || known.path == steam::ALL,
            folder => known.path == folder,
        })
    };
    folders
        .iter()
        .filter(|_| !copy.folders.is_empty())
        .filter(is_new)
        .cloned()
        .collect()
}

/// Is a restore test or a read check due? One that failed is tried again the
/// next day, not the next hour: it reads a lot.
pub fn check_is_due(task: Task, destination: &str, history: &History, now: &ZonedDateTime) -> bool {
    let every = match task {
        Task::Copy | Task::Cleaning => return false,
        Task::RestoreTest => RESTORE_TEST_EVERY,
        Task::ReadCheck => READ_CHECK_EVERY,
    };
    let Some(last) = history.last(destination, task) else {
        return true;
    };
    let days = days_since(last.ended, now);
    match &last.outcome {
        Outcome::Failed(failure) if failure.is_wait() => true,
        // Version 0.1.0 could not name the copy that has the older content.
        Outcome::Failed(Failure::Different { .. }) => true,
        // It could not even begin, and may as soon as there is room.
        Outcome::Failed(Failure::DiskFull) => true,
        Outcome::Failed(_) => days != 0,
        // There was no file to restore. There may be one in the next copy.
        Outcome::Tested(test) if test.files == 0 => days != 0,
        // The user may have put the right file back in its place.
        Outcome::Tested(test) if !test.different.is_empty() => {
            days != 0 || test.different.iter().any(Different::was_touched)
        }
        _ => days < 0 || days >= every,
    }
}

/// The part of the repository the next read check covers.
pub fn next_part(destination: &str, history: &History) -> u8 {
    history
        .of(destination)
        .find_map(|entry| match entry.outcome {
            Outcome::Checked { part } => Some(part % PARTS + 1),
            _ => None,
        })
        .unwrap_or(1)
}

/// How many parts of the repository were read again since the round before last
/// ended, out of [`PARTS`].
pub fn parts_read(destination: &str, history: &History, now: &ZonedDateTime) -> usize {
    // One part a week, and some weeks the disk is away.
    const ROUND: i32 = 2 * READ_CHECK_EVERY * PARTS as i32;
    history
        .of(destination)
        .take_while(|entry| days_since(entry.ended, now) <= ROUND)
        .filter_map(|entry| match entry.outcome {
            Outcome::Checked { part } => Some(part),
            _ => None,
        })
        .collect::<HashSet<u8>>()
        .len()
}

/// The day of the next copy. `None` for a removable disk: the day it is
/// plugged in.
pub fn next_copy(
    destination: &Destination,
    history: &History,
    folders: &[String],
    now: &ZonedDateTime,
) -> Option<Date> {
    if destination.disk == DiskKind::Removable {
        return None;
    }
    Some(if copy_is_due(destination, history, folders, now) {
        now.date()
    } else {
        now.date().saturating_add(1.day())
    })
}

/// The state of a destination, from its history and the `folders` a copy would
/// hold now.
pub fn verdict(
    destination: &Destination,
    history: &History,
    folders: &[String],
    now: &ZonedDateTime,
) -> Verdict {
    let not_copied = not_copied(destination, history, folders);
    let last_copy = history.last_copy(&destination.id).map(|(at, _)| at);
    let days = days_since(last_copy.unwrap_or(destination.added), now);
    let failure_of = |task| match &history.last(&destination.id, task)?.outcome {
        Outcome::Failed(failure) => Some(failure.clone()),
        _ => None,
    };
    let last_attempt = failure_of(Task::Copy);

    let broken = last_attempt
        .iter()
        .cloned()
        .chain(failure_of(Task::ReadCheck))
        .chain(failure_of(Task::RestoreTest))
        .find(|failure| !failure.is_wait());
    if broken.is_some() {
        return Verdict {
            state: State::Failed,
            days,
            reason: broken,
            not_copied,
        };
    }

    let every = destination.disk.every();
    let state = if is_past_a_day(days) || days >= destination.disk.late_after() {
        State::Late
    } else if last_copy.is_none()
        || !not_copied.is_empty()
        || days > every
        || (days == every && last_attempt.is_some())
    {
        State::Waiting
    } else {
        State::UpToDate
    };
    Verdict {
        state,
        days,
        reason: last_attempt.filter(|_| state != State::UpToDate),
        not_copied,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::files::Stamp;
    use crate::engine::history::tests::{copy_of, entry};
    use crate::engine::history::{Copy, RestoreTest};

    fn now(text: &str) -> ZonedDateTime {
        text.parse().unwrap()
    }

    fn disk(kind: DiskKind) -> Destination {
        Destination {
            id: "d".into(),
            name: "Disk".into(),
            address: "/mnt/disk".into(),
            disk: kind,
            added: "2026-12-01T12:00:00Z".parse().unwrap(),
            repository: Some("r".into()),
            sheet_confirmed: true,
            practice: Default::default(),
            volume: None,
        }
    }

    fn copied(date: &str) -> History {
        History {
            entries: vec![entry(date, Task::Copy, Outcome::Copied(Copy::default()))],
        }
    }

    fn state(destination: &Destination, history: &History, at: &str) -> State {
        verdict(destination, history, &[], &now(at)).state
    }

    #[test]
    fn a_fixed_disk_is_due_every_calendar_day() {
        let disk = disk(DiskKind::AlwaysPlugged);
        // 23:30 in Brussels on the 10th.
        let history = copied("2026-12-10T22:30:00Z");
        let due = |at: &str| copy_is_due(&disk, &history, &[], &now(at));

        assert!(!due("2026-12-10T23:59:00[Europe/Brussels]"));
        assert!(due("2026-12-11T00:05:00[Europe/Brussels]"));
        assert!(copy_is_due(
            &disk,
            &History::default(),
            &[],
            &now("2026-12-01T13:00[UTC]")
        ));
    }

    #[test]
    fn the_nights_the_clocks_change_are_ordinary_nights() {
        let disk = disk(DiskKind::AlwaysPlugged);
        // 25 October 2026 lasts 25 hours in Brussels, 29 March 2026 only 23.
        for (copy, before, after) in [
            (
                "2026-10-25T00:30:00+02:00",
                "2026-10-25T23:30",
                "2026-10-26T00:10",
            ),
            (
                "2026-03-29T00:30:00+01:00",
                "2026-03-29T23:30",
                "2026-03-30T00:10",
            ),
        ] {
            let history = copied(copy);
            let at = |time: &str| now(&format!("{time}[Europe/Brussels]"));
            assert!(!copy_is_due(&disk, &history, &[], &at(before)));
            assert!(copy_is_due(&disk, &history, &[], &at(after)));
            assert_eq!(days_since(copy.parse().unwrap(), &at(after)), 1);
        }
    }

    #[test]
    fn a_fixed_disk_is_late_after_three_days() {
        let disk = disk(DiskKind::AlwaysPlugged);
        let history = copied("2026-12-10T08:00:00Z");

        assert_eq!(
            state(&disk, &history, "2026-12-11T23:00[UTC]"),
            State::UpToDate
        );
        assert_eq!(
            state(&disk, &history, "2026-12-12T01:00[UTC]"),
            State::Waiting
        );
        assert_eq!(state(&disk, &history, "2026-12-13T01:00[UTC]"), State::Late);
    }

    #[test]
    fn a_removable_disk_may_stay_away_for_two_weeks() {
        let disk = disk(DiskKind::Removable);
        let mut history = copied("2026-12-01T08:00:00Z");
        history.add(entry(
            "2026-12-02T08:00:00Z",
            Task::Copy,
            Outcome::Failed(Failure::DestinationAbsent),
        ));

        assert_eq!(
            state(&disk, &history, "2026-12-07T08:00[UTC]"),
            State::UpToDate
        );
        assert_eq!(
            state(&disk, &history, "2026-12-08T08:00[UTC]"),
            State::Waiting
        );
        assert_eq!(
            state(&disk, &history, "2026-12-15T08:00[UTC]"),
            State::Waiting
        );
        assert_eq!(state(&disk, &history, "2026-12-16T08:00[UTC]"), State::Late);
        assert!(copy_is_due(
            &disk,
            &history,
            &[],
            &now("2026-12-02T09:00[UTC]")
        ));
    }

    #[test]
    fn a_destination_that_never_got_a_copy_waits_then_is_late() {
        let disk = disk(DiskKind::AlwaysPlugged);
        let history = History::default();

        assert_eq!(
            state(&disk, &history, "2026-12-01T13:00[UTC]"),
            State::Waiting
        );
        assert_eq!(state(&disk, &history, "2026-12-04T13:00[UTC]"), State::Late);
    }

    #[test]
    fn a_real_failure_is_red_at_once_and_until_a_success() {
        let disk = disk(DiskKind::AlwaysPlugged);
        let mut history = copied("2026-12-10T08:00:00Z");
        let at = "2026-12-10T12:00[UTC]";
        let failed = |task, failure| entry("2026-12-10T09:00:00Z", task, Outcome::Failed(failure));

        history.add(failed(Task::Copy, Failure::DestinationAbsent));
        assert_eq!(state(&disk, &history, at), State::UpToDate, "copied today");

        history.add(failed(
            Task::Copy,
            Failure::Restic {
                code: Some(99),
                detail: String::new(),
            },
        ));
        assert_eq!(state(&disk, &history, at), State::Failed);

        history.add(entry(
            "2026-12-10T10:00:00Z",
            Task::Copy,
            Outcome::Copied(Copy::default()),
        ));
        assert_eq!(state(&disk, &history, at), State::UpToDate);

        history.add(failed(
            Task::ReadCheck,
            Failure::Damaged {
                detail: String::new(),
            },
        ));
        history.add(entry(
            "2026-12-10T11:00:00Z",
            Task::Copy,
            Outcome::Copied(Copy::default()),
        ));
        assert_eq!(
            state(&disk, &history, at),
            State::Failed,
            "a new copy does not repair a damaged disk"
        );
    }

    /// A computer that believed it was 2030, then found the right date again.
    #[test]
    fn a_copy_from_the_future_does_not_hide_the_missing_ones() {
        let disk = disk(DiskKind::AlwaysPlugged);
        let history = copied("2030-01-01T08:00:00Z");
        let today = "2026-12-10T08:00[UTC]";

        assert!(copy_is_due(&disk, &history, &[], &now(today)));
        assert_eq!(state(&disk, &history, today), State::Late);
        assert!(verdict(&disk, &history, &[], &now(today)).days < 0);

        let mut history = history;
        history.add(entry(
            "2026-12-10T08:00:00Z",
            Task::Copy,
            Outcome::Copied(Copy::default()),
        ));
        assert_eq!(state(&disk, &history, today), State::UpToDate);
        assert!(!copy_is_due(&disk, &history, &[], &now(today)));
    }

    #[test]
    fn a_flight_west_is_not_a_wrong_clock() {
        let disk = disk(DiskKind::AlwaysPlugged);
        // Copied on the 11th in Tokyo, seen from Honolulu on the 10th.
        let history = copied("2026-12-11T01:00:00+09:00");
        assert_eq!(
            state(&disk, &history, "2026-12-10T10:00[Pacific/Honolulu]"),
            State::UpToDate
        );
    }

    #[test]
    fn a_folder_added_today_is_not_safe_yet() {
        let disk = disk(DiskKind::AlwaysPlugged);
        let mut history = History::default();
        let copy = copy_of(&[("/home/ada/Docs", 3)]);
        history.add(entry(
            "2026-12-10T08:00:00Z",
            Task::Copy,
            Outcome::Copied(copy),
        ));
        let now = now("2026-12-10T12:00[UTC]");
        let old = ["/home/ada/Docs".to_string()];
        let both = ["/home/ada/Docs".to_string(), "/home/ada/New".to_string()];

        assert!(!copy_is_due(&disk, &history, &old, &now));
        assert!(copy_is_due(&disk, &history, &both, &now));
        let verdict = verdict(&disk, &history, &both, &now);
        assert_eq!(verdict.state, State::Waiting);
        assert_eq!(verdict.not_copied, both[1..]);
    }

    #[test]
    fn checks_have_their_own_rhythm() {
        let due = |task, history: &History, at: &str| check_is_due(task, "d", history, &now(at));
        let mut history = History::default();
        assert!(due(Task::RestoreTest, &history, "2026-12-01T09:00[UTC]"));

        // A copy without a single file proves nothing about the next ones.
        let empty = Outcome::Tested(RestoreTest::default());
        history.add(entry("2026-12-01T07:00:00Z", Task::RestoreTest, empty));
        assert!(!due(Task::RestoreTest, &history, "2026-12-01T09:00[UTC]"));
        assert!(due(Task::RestoreTest, &history, "2026-12-02T09:00[UTC]"));

        let tested = Outcome::Tested(RestoreTest {
            files: 20,
            ..RestoreTest::default()
        });
        history.add(entry("2026-12-01T08:00:00Z", Task::RestoreTest, tested));
        history.add(entry(
            "2026-12-01T08:00:00Z",
            Task::ReadCheck,
            Outcome::Checked { part: 26 },
        ));
        assert!(!due(Task::RestoreTest, &history, "2026-12-30T09:00[UTC]"));
        assert!(due(Task::RestoreTest, &history, "2026-12-31T09:00[UTC]"));
        assert!(!due(Task::ReadCheck, &history, "2026-12-07T09:00[UTC]"));
        assert!(due(Task::ReadCheck, &history, "2026-12-08T09:00[UTC]"));
        assert_eq!(
            next_part("d", &history),
            1,
            "after the last part, the first"
        );

        let failed = Outcome::Failed(Failure::Damaged {
            detail: String::new(),
        });
        history.add(entry("2026-12-08T09:00:00Z", Task::ReadCheck, failed));
        assert!(!due(Task::ReadCheck, &history, "2026-12-08T10:00[UTC]"));
        assert!(due(Task::ReadCheck, &history, "2026-12-09T00:10[UTC]"));
        assert_eq!(next_part("d", &history), 1, "the failed part is read again");
        assert_eq!(parts_read("d", &history, &now("2026-12-09T00:10[UTC]")), 1);
        assert_eq!(parts_read("d", &history, &now("2027-12-31T00:10[UTC]")), 0);
    }

    /// The banner stays orange until the test is made again. The day after, or
    /// at once when something happened to the file.
    #[test]
    fn a_file_that_differs_is_looked_at_again_soon() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("letter");
        std::fs::write(&path, "rotten").unwrap();
        let found = Different {
            path: crate::engine::repository::path_in_copy(&path),
            snapshot: "s".into(),
            since: "2026-12-01T08:00:00Z".parse().unwrap(),
            seen: Stamp::of(&path).unwrap(),
        };
        let mut history = History::default();
        let tested = Outcome::Tested(RestoreTest {
            files: 20,
            different: vec![found],
            ..RestoreTest::default()
        });
        history.add(entry("2026-12-01T08:00:00Z", Task::RestoreTest, tested));
        let due = |at: &str| check_is_due(Task::RestoreTest, "d", &history, &now(at));
        assert!(!due("2026-12-01T09:00[UTC]"));
        assert!(due("2026-12-02T09:00[UTC]"));
        std::fs::write(&path, "the good one").unwrap();
        assert!(due("2026-12-01T09:00[UTC]"));
    }

    #[test]
    fn a_game_delays_a_copy_for_a_few_hours_only() {
        let waits = |put_off: &str, now: &str| {
            waits_for_game(put_off.parse().unwrap(), now.parse().unwrap())
        };
        let start = "2026-12-10T18:00:00Z";
        assert!(waits(start, start));
        assert!(waits(start, "2026-12-10T23:59:00Z"));
        assert!(!waits(start, "2026-12-11T00:00:00Z"));
        assert!(!waits("2030-01-01T00:00:00Z", start), "a wrong clock");

        let history = copied("2026-12-10T08:00:00Z");
        let passing = |kind, at: &str| is_passing_by(&disk(kind), &history, &now(at));
        assert!(!passing(DiskKind::Removable, "2026-12-16T08:00[UTC]"));
        assert!(passing(DiskKind::Removable, "2026-12-17T08:00[UTC]"));
        assert!(!passing(DiskKind::AlwaysPlugged, "2026-12-17T08:00[UTC]"));
    }

    #[test]
    fn a_new_game_calls_for_no_copy_of_its_own() {
        let disk = disk(DiskKind::AlwaysPlugged);
        let wanted = ["/home/ada/Docs".to_string(), steam::ALL.to_string()];
        let with = |games: &[&str]| {
            let mut copy = copy_of(&[("/home/ada/Docs", 3)]);
            for game in games {
                let mut saves = copy_of(&[(*game, 3)]).folders.remove(0);
                saves.game = Some("Portal".into());
                copy.folders.push(saves);
            }
            let mut history = History::default();
            let at = "2026-12-10T08:00:00Z";
            history.add(entry(at, Task::Copy, Outcome::Copied(copy)));
            not_copied(&disk, &history, &wanted)
        };
        assert_eq!(with(&[]), [steam::ALL]);
        assert_eq!(
            with(&["/games/400/pfx/drive_c/users"]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_next_copy_is_today_or_tomorrow() {
        let fixed = disk(DiskKind::AlwaysPlugged);
        let history = copied("2026-12-10T08:00:00Z");
        let next = |at: &str| {
            next_copy(&fixed, &history, &[], &now(at))
                .unwrap()
                .to_string()
        };

        assert_eq!(next("2026-12-10T12:00[UTC]"), "2026-12-11");
        assert_eq!(next("2026-12-12T12:00[UTC]"), "2026-12-12");
        let removable = disk(DiskKind::Removable);
        assert_eq!(
            next_copy(&removable, &history, &[], &now("2026-12-12T12:00[UTC]")),
            None
        );
    }
}
