//! The past as the timeline shows it, of one destination or of all: one bar for
//! each day, and the copy the handle is on.

use crate::engine::history::{Copy, FolderCount, History, Outcome};
use crate::engine::timeline::{self, Day, DayCopy, Source};
use crate::ui::strip::{self, Tone};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub struct Past {
    days: BTreeMap<Date, Day>,
    pub bars: Vec<strip::Day>,
    first: Option<Date>,
    /// The last day with a place of its own.
    today: Date,
    /// The day of the chosen copy, and its rank among the copies of that day.
    chosen: Option<(Date, usize)>,
}

impl Past {
    pub fn new(history: &History, sources: &[Source<'_>], now: &ZonedDateTime) -> Self {
        let zone: &TimeZone = now.time_zone();
        let mut days = timeline::days(history, sources, zone);
        let today = now.date();
        // A copy dated in the future comes from a clock that was wrong. All of
        // them stand on one day after today, or ten years of empty bars would
        // come before them.
        let future = days.split_off(&today.saturating_add(1.day()));
        if !future.is_empty() {
            let all = future.into_values().fold(Day::default(), Day::and);
            days.insert(today.saturating_add(1.day()), all);
        }
        let first = days.keys().next().copied().unwrap_or(today);
        let last = days.keys().next_back().copied().unwrap_or(today);
        let mut past = Self {
            bars: bars(&days, first, last.max(today)),
            days,
            first: Some(first),
            today,
            chosen: None,
        };
        past.choose_last();
        past
    }

    /// Forgets all other copies, and shows the sizes given for these.
    pub(super) fn keep_only(&mut self, stops: &HashMap<String, u64>) {
        for day in self.days.values_mut() {
            day.copies.retain(|copy| stops.contains_key(&copy.snapshot));
            for copy in &mut day.copies {
                copy.added_bytes = stops[&copy.snapshot];
            }
            // What else happened that day is about other files.
            *day = Day {
                copies: std::mem::take(&mut day.copies)
                    .into_iter()
                    .map(DayCopy::without_trouble)
                    .collect(),
                ..Day::default()
            };
        }
        if let Some(first) = self.first {
            let last = self.days.keys().next_back().copied().unwrap_or(self.today);
            self.bars = bars(&self.days, first, last.max(self.today));
        }
        self.choose_last();
    }

    /// For each bar, whether one of these copies was made that day.
    pub fn bars_with(&self, copies: &HashSet<&str>) -> Vec<bool> {
        let has = |copy: &DayCopy| {
            copies.contains(copy.snapshot.as_str()) || copies.contains(copy.recorded.as_str())
        };
        self.bars_where(|day| day.copies.iter().any(has))
    }

    /// When the copies of a day were made.
    pub fn made_on(&self, date: Date) -> Vec<Timestamp> {
        let copies = self.days.values().flat_map(|day| &day.copies);
        let copies = copies.filter(|copy| copy.date == date);
        copies.map(|copy| copy.at).collect()
    }

    /// For each bar, whether this is true of its day.
    pub fn bars_where(&self, is: impl Fn(&Day) -> bool) -> Vec<bool> {
        let mut lit = vec![false; self.bars.len()];
        for (date, day) in &self.days {
            if is(day)
                && let Some(bar) = self.bar_of(*date).and_then(|bar| lit.get_mut(bar))
            {
                *bar = true;
            }
        }
        lit
    }

    /// The same copy as in `before`, or the closest day when it is not among
    /// these. A handle on the last copy goes to the newest one.
    pub fn stay_where(&mut self, before: &Self) {
        if before.is_last() {
            return;
        }
        let Some(copy) = before.copy() else {
            return;
        };
        let closest = self
            .with_copies()
            .min_by_key(|(date, _)| date.duration_since(copy.date).abs())
            .map(|(date, day)| (*date, best(day)));
        self.chosen = closest;
        self.choose_copy(&copy.recorded);
    }

    pub fn copy(&self) -> Option<&DayCopy> {
        let (date, rank) = self.chosen?;
        self.days.get(&date)?.copies.get(rank)
    }

    /// The day of the copy the handle is on.
    pub fn date(&self) -> Option<Date> {
        self.copy().map(|copy| copy.date)
    }

    /// The bar the handle is on.
    pub fn bar(&self) -> Option<usize> {
        self.bar_of(self.chosen?.0)
    }

    /// Did the disk of the chosen copy get more than one that day?
    pub fn has_several(&self) -> bool {
        let day = self.chosen.and_then(|(place, _)| self.days.get(&place));
        day.zip(self.copy()).is_some_and(|(day, chosen)| {
            let same = |copy: &&DayCopy| copy.destination == chosen.destination;
            day.copies.iter().filter(same).count() > 1
        })
    }

    /// The day a bar stands for.
    pub fn date_of(&self, bar: usize) -> Date {
        let place = self.place_of(bar);
        let copy = self.days.get(&place).and_then(|day| day.copies.last());
        copy.map_or(place, |copy| copy.date)
    }

    pub fn day_of(&self, bar: usize) -> Option<&Day> {
        self.days.get(&self.place_of(bar))
    }

    fn place_of(&self, bar: usize) -> Date {
        let days = i64::try_from(bar).unwrap_or(0);
        self.first.unwrap_or_default().saturating_add(days.days())
    }

    pub fn bar_of(&self, date: Date) -> Option<usize> {
        let days = date.duration_since(self.first?).as_hours() / 24;
        usize::try_from(days).ok()
    }

    pub fn is_last(&self) -> bool {
        self.chosen == self.last()
    }

    /// The newest copy. One from the future only when there is no other.
    fn last(&self) -> Option<(Date, usize)> {
        let known = |(date, _): &(&Date, &Day)| **date <= self.today;
        self.with_copies()
            .rfind(known)
            .or_else(|| self.with_copies().next_back())
            .map(|(date, day)| (*date, best(day)))
    }

    pub fn choose_last(&mut self) {
        self.chosen = self.last();
    }

    pub fn choose_first(&mut self) {
        let first = self.with_copies().next().map(|(date, _)| (*date, 0));
        self.chosen = first;
    }

    /// The day of the newest copy.
    pub fn last_date(&self) -> Option<Date> {
        self.last().map(|(date, _)| date)
    }

    /// Goes to a copy with this number, if there is one.
    pub fn choose_copy(&mut self, snapshot: &str) {
        let is_it = |copy: &DayCopy| copy.is(snapshot);
        let found = self
            .days
            .iter()
            .find_map(|(date, day)| Some((*date, day.copies.iter().position(is_it)?)));
        self.chosen = found.or(self.chosen);
    }

    /// Goes to the last copy of a day, and on the same day again, to the one
    /// before it.
    pub fn choose_bar(&mut self, bar: usize) {
        let date = self.place_of(bar);
        let Some(count) = self.days.get(&date).map(|day| day.copies.len()) else {
            return;
        };
        self.chosen = match (self.chosen, count) {
            (_, 0) => self.chosen,
            (Some((current, rank)), _) if current == date => {
                Some((date, (rank + count - 1) % count))
            }
            _ => self.days.get(&date).map(|day| (date, best(day))),
        };
    }

    /// Goes a number of copies forward or back.
    pub fn step(&mut self, copies: isize) {
        let all: Vec<_> = self
            .with_copies()
            .flat_map(|(date, day)| (0..day.copies.len()).map(|rank| (*date, rank)))
            .collect();
        let at = self
            .chosen
            .and_then(|chosen| all.iter().position(|one| *one == chosen));
        if let Some(at) = at {
            let to = at.saturating_add_signed(copies).min(all.len() - 1);
            self.chosen = Some(all[to]);
        }
    }

    /// Goes one month forward or back, to the closest day with a copy.
    pub fn step_month(&mut self, forward: bool) {
        let Some((date, _)) = self.chosen else {
            return;
        };
        let target = if forward {
            date.saturating_add(1.month())
        } else {
            date.saturating_sub(1.month())
        };
        let closest = self
            .with_copies()
            .min_by_key(|(day, _)| day.duration_since(target).abs());
        self.chosen = closest.map(|(date, day)| (*date, best(day)));
    }

    fn with_copies(&self) -> impl DoubleEndedIterator<Item = (&Date, &Day)> {
        self.days.iter().filter(|(_, day)| !day.copies.is_empty())
    }
}

/// The copy of a day the handle goes to: the last one that can be opened now, or
/// the last one.
fn best(day: &Day) -> usize {
    let here = day.copies.iter().rposition(|copy| copy.here);
    here.unwrap_or(day.copies.len().saturating_sub(1))
}

fn bars(days: &BTreeMap<Date, Day>, first: Date, last: Date) -> Vec<strip::Day> {
    // The first copy adds everything and the others a few files: only the
    // order of magnitude can be shown for both.
    let size = |day: &Day| {
        let bytes: u64 = day.copies.iter().map(|copy| copy.added_bytes).sum();
        (1.0 + bytes as f32).ln()
    };
    let sizes = || days.values().filter(|d| !d.copies.is_empty()).map(size);
    let smallest = sizes().fold(f32::INFINITY, f32::min);
    let range = sizes().fold(0.0, f32::max) - smallest;

    first
        .series(1.day())
        .take_while(|date| *date <= last)
        .map(|date| {
            let Some(day) = days.get(&date) else {
                return strip::Day::default();
            };
            strip::Day {
                tone: if day.needs_a_look() {
                    Tone::Warning
                } else if day.copies.is_empty() {
                    if day.failed {
                        Tone::Failed
                    } else {
                        Tone::Nothing
                    }
                } else {
                    Tone::Good
                },
                height: (!day.copies.is_empty()).then(|| {
                    if range > 0.0 {
                        (size(day) - smallest) / range
                    } else {
                        0.5
                    }
                }),
            }
        })
        .collect()
}

/// The report of a copy, when this computer made it.
pub fn report<'a>(history: &'a History, copy: &DayCopy) -> Option<&'a Copy> {
    let snapshot = &copy.recorded;
    history
        .entries
        .iter()
        .rev()
        .find_map(|entry| match &entry.outcome {
            Outcome::Copied(copy) if copy.snapshot == *snapshot => Some(copy),
            _ => None,
        })
}

/// The numbers of one folder in a report.
pub fn folder_count<'a>(counts: &'a [FolderCount], path: &str) -> Option<&'a FolderCount> {
    counts.iter().find(|count| count.path == path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::failure::Failure;
    use crate::engine::history::{Entry, Task};

    fn history(copies: &[(&str, &str, u64)]) -> History {
        let mut history = History::default();
        for (at, snapshot, added_bytes) in copies {
            let at = at.parse().unwrap();
            history.add(Entry {
                destination: "d".into(),
                task: Task::Copy,
                started: at,
                ended: at,
                outcome: Outcome::Copied(Copy {
                    snapshot: (*snapshot).into(),
                    added_bytes: *added_bytes,
                    ..Copy::default()
                }),
                attempts: 1,
            });
        }
        history
    }

    fn past(history: &History) -> Past {
        let now = "2026-12-10T12:00[UTC]".parse().unwrap();
        let source = Source {
            destination: "d",
            snapshots: &[],
            gone: &[],
            here: true,
        };
        Past::new(history, &[source], &now)
    }

    fn at(past: &Past) -> &str {
        &past.copy().unwrap().snapshot
    }

    #[test]
    fn the_handle_walks_through_the_copies() {
        let history = history(&[
            ("2026-10-30T08:00:00Z", "a", 1_000_000),
            ("2026-12-05T08:00:00Z", "b", 10),
            ("2026-12-05T18:00:00Z", "c", 10),
            ("2026-12-08T08:00:00Z", "d", 5000),
        ]);
        let mut past = past(&history);

        assert_eq!(past.bars.len(), 42, "every day up to today has its place");
        assert_eq!(at(&past), "d");
        past.step(-1);
        assert_eq!(at(&past), "c");
        past.choose_bar(past.bar_of("2026-12-05".parse().unwrap()).unwrap());
        assert_eq!(at(&past), "b", "the same day again: the copy before");
        past.step_month(false);
        assert_eq!(at(&past), "a");
        past.step(-5);
        assert_eq!(at(&past), "a");
        past.step(50);
        assert_eq!(at(&past), "d");
        past.choose_first();
        assert_eq!(at(&past), "a");
        // A day without a copy cannot be chosen.
        past.choose_bar(3);
        assert_eq!(at(&past), "a");
    }

    /// A computer that believed for a day that it was 2036.
    #[test]
    fn a_copy_from_the_future_neither_hides_the_others_nor_makes_ten_years_of_bars() {
        let history = history(&[
            ("2026-12-08T08:00:00Z", "a", 10),
            ("2036-05-01T08:00:00Z", "future", 10),
            ("2026-12-09T08:00:00Z", "b", 10),
        ]);
        let mut past = past(&history);

        assert_eq!(at(&past), "b");
        assert!(past.is_last());
        assert_eq!(
            past.bars.len(),
            4,
            "8, 9 and 10 December, and the other one"
        );
        past.step(1);
        assert_eq!(at(&past), "future");
        assert_eq!(past.date().unwrap().to_string(), "2036-05-01");
        assert_eq!(past.bar(), Some(3));
        assert_eq!(past.date_of(3).to_string(), "2036-05-01");
    }

    #[test]
    fn a_new_copy_moves_only_a_handle_that_was_at_the_end() {
        let copies = [
            ("2026-12-05T08:00:00Z", "a", 10),
            ("2026-12-06T08:00:00Z", "b", 10),
            ("2026-12-07T08:00:00Z", "c", 10),
        ];
        let mut before = past(&history(&copies[..2]));
        let mut after = past(&history(&copies));
        after.stay_where(&before);
        assert_eq!(at(&after), "c");

        before.choose_first();
        after.stay_where(&before);
        assert_eq!(at(&after), "a");
    }

    #[test]
    fn bars_show_sizes_problems_and_failures() {
        let mut history = history(&[
            ("2026-12-05T08:00:00Z", "a", 40_000_000_000),
            ("2026-12-06T08:00:00Z", "b", 0),
            ("2026-12-07T08:00:00Z", "c", 1_000_000),
        ]);
        let failed = "2026-12-08T08:00:00Z".parse().unwrap();
        history.add(Entry {
            destination: "d".into(),
            task: Task::Copy,
            started: failed,
            ended: failed,
            outcome: Outcome::Failed(Failure::DiskFull),
            attempts: 1,
        });
        let bars = past(&history).bars;

        assert_eq!(bars[0].height, Some(1.0));
        assert_eq!(bars[1].height, Some(0.0));
        assert!(
            bars[2]
                .height
                .is_some_and(|height| height > 0.4 && height < 0.8)
        );
        assert_eq!((bars[3].tone, bars[3].height), (Tone::Failed, None));
        assert_eq!(bars[4].tone, Tone::Nothing);
    }
}
