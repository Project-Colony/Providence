//! Will the disk of the copies have room, and for how long?

use super::disk::Space;
use super::due::days_since;
use super::history::{History, Outcome};
use jiff::ZonedDateTime;
use std::collections::BTreeMap;

/// Fewer days with a copy than this say nothing about the next ones.
const LEAST_DAYS: usize = 14;
/// The forecast looks at the last days with a copy, this many at most.
const LOOKED_AT: usize = 30;
/// Under this many days the user is told, once.
pub const SOON: u32 = 60;
/// Above this many days a later warning is news again. Not the same number: a
/// disk that wavers around it would warn every other day.
pub const PLENTY: u32 = 90;

/// For how many days the disk still has room at the pace of the last copies.
/// `None` while there are too few of them, or when they add nothing.
///
/// The pace is the middle one of the daily additions: a day with a film on it
/// is not the pace of a year. For a disk that is not there every day, it counts
/// the days between its copies too.
pub fn days_left(
    history: &History,
    destination: &str,
    space: Space,
    now: &ZonedDateTime,
) -> Option<u32> {
    // By how many days ago, so the newest come first.
    let mut added: BTreeMap<i32, u64> = BTreeMap::new();
    for entry in history.of(destination) {
        let ago = days_since(entry.started, now);
        if let Outcome::Copied(copy) = &entry.outcome
            && ago >= 0
        {
            *added.entry(ago).or_default() += copy.taken_on_disk();
        }
    }
    let last: Vec<(i32, u64)> = added.into_iter().take(LOOKED_AT).collect();
    if last.len() < LEAST_DAYS {
        return None;
    }
    let mut sizes: Vec<u64> = last.iter().map(|(_, bytes)| *bytes).collect();
    sizes.sort_unstable();
    let middle = sizes[sizes.len() / 2];
    let (newest, oldest) = (last.first()?.0, last.last()?.0);
    let between = f64::from(oldest - newest) / (last.len() - 1) as f64;
    let a_day = middle as f64 / between;
    (a_day > 0.0).then(|| (space.usable() as f64 / a_day) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::history::tests::entry;
    use crate::engine::history::{Copy, Task};
    use jiff::{Timestamp, ToSpan};

    const NOW: &str = "2026-12-22T09:00[UTC]";

    /// One copy every `pace` days, the newest one first.
    fn days(pace: i64, added: &[u64]) -> Option<u32> {
        let now: ZonedDateTime = NOW.parse().unwrap();
        let mut history = History::default();
        for (index, bytes) in added.iter().enumerate().rev() {
            let index = i64::try_from(index).unwrap();
            let at: Timestamp = now.saturating_sub((index * pace).days()).timestamp();
            history.add(entry(
                &at.to_string(),
                Task::Copy,
                Outcome::Copied(Copy {
                    packed_bytes: Some(*bytes),
                    ..Copy::default()
                }),
            ));
        }
        let space = Space {
            free: 102_000_000_000,
            total: 100_000_000_000,
        };
        days_left(&history, "d", space, &now)
    }

    #[test]
    fn one_very_large_day_does_not_change_the_pace() {
        let quiet = vec![1_000_000_000; 30];
        assert_eq!(days(1, &quiet), Some(100));
        let mut film = quiet;
        film[4] = 80_000_000_000;
        assert_eq!(days(1, &film), Some(100));
    }

    #[test]
    fn a_disk_that_comes_once_a_week_lasts_longer() {
        assert_eq!(days(7, &[1_000_000_000; 14]), Some(700));
    }

    #[test]
    fn nothing_is_said_without_two_weeks_of_copies_or_without_an_addition() {
        assert_eq!(days(1, &[1_000_000_000; 13]), None);
        assert_eq!(days(1, &[0; 30]), None);
        // The oldest copies, before the last thirty, no longer count.
        let mut old = vec![1_000_000_000; 30];
        old.extend([50_000_000_000; 40]);
        assert_eq!(days(1, &old), Some(100));
    }
}
