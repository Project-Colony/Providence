//! The sentence of the banner: are the files safe, and since when.

use super::amount::{count, number, size};
use super::date::{ago, left};
use super::{explain, timer};
use crate::engine::Failure;
use crate::engine::due::State;
use crate::engine::history::{Drop, Entry, Task};
use crate::engine::progress::{Activity, Amount, Running};
use crate::engine::schedule::TimerState;
use crate::engine::settings::{Destination, DiskKind};
use crate::engine::status::{DestinationStatus, Status};
use crate::i18n::{t, t_with};
use jiff::ZonedDateTime;

/// The feeling of a sentence. The window gives it a colour and a sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Safe,
    Working,
    Waiting,
    /// Safe, with something to look at, or late.
    Warning,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    pub mood: Mood,
    pub title: String,
    pub second: String,
    /// The automatic copies have stopped, and can be started again.
    pub repair: bool,
}

/// The sentence for a program that is set up.
pub fn sentence(status: &Status, activity: &Activity, now: &ZonedDateTime) -> Sentence {
    if let Activity::Running(running) = activity {
        return under_way(running.as_ref(), status);
    }

    // The worst destination speaks. Between two that are as bad, the first.
    let worst = status
        .destinations
        .iter()
        .rev()
        .max_by_key(|one| (one.verdict.state, one.needs_attention()));
    let Some(worst) = worst else {
        return Sentence {
            mood: Mood::Waiting,
            title: t("state_nothing").to_string(),
            second: t("state_nothing_todo").to_string(),
            repair: false,
        };
    };
    let mut sentence = of_destination(worst, now);

    let name = &worst.destination.name;
    let is_alone = status.destinations.len() == 1;
    let still_safe = status
        .destinations
        .iter()
        .find(|one| one.verdict.state == State::UpToDate);
    if worst.verdict.state != State::UpToDate
        && let Some(safe) = still_safe
    {
        // One good copy is what matters most. The other one is the news.
        sentence.title = t_with("state_safe_on", &[("name", &safe.destination.name)]);
        sentence.second = format!("{}\u{a0}: {}", name, lower_first(&problem(worst)));
        if sentence.mood == Mood::Danger {
            sentence.mood = Mood::Warning;
        }
    } else if !is_alone && sentence.mood == Mood::Warning {
        // Every disk is up to date, and one of them has something to say.
        sentence.second = format!("{name}\u{a0}: {}", lower_first(&sentence.second));
    } else if sentence.mood == Mood::Safe && timer_is_dead(status) {
        sentence.mood = Mood::Warning;
        sentence.repair = status.timer != TimerState::Unsupported;
        let second = if sentence.repair {
            "state_timer_dead"
        } else {
            "state_timer_none"
        };
        sentence.second = t(second).to_string();
    }
    sentence
}

/// The timer should run and does not, or has not been heard of.
pub fn timer_is_dead(status: &Status) -> bool {
    status.settings.automatic
        && (timer(status.timer, true).is_some()
            || (status.silent && status.timer == TimerState::Active))
}

fn of_destination(one: &DestinationStatus, now: &ZonedDateTime) -> Sentence {
    let verdict = &one.verdict;
    let last_copy = one
        .last_copy
        .as_ref()
        .map(|(at, _)| t_with("last_copy", &[("when", &ago(*at, now))]));
    if let Some((title, others)) = news(one) {
        let second = match others {
            0 => last_copy.unwrap_or_else(|| t("state_none_left").to_string()),
            others => count("more_to_look_at", others),
        };
        return Sentence {
            mood: Mood::Warning,
            title,
            second,
            repair: false,
        };
    }
    let (mood, title) = match verdict.state {
        State::UpToDate => (Mood::Safe, t("state_safe").to_string()),
        State::Waiting if one.last_copy.is_none() => {
            (Mood::Waiting, t("state_first_waits").to_string())
        }
        State::Late if one.last_copy.is_none() => {
            (Mood::Warning, t("state_first_waits").to_string())
        }
        State::Waiting => (Mood::Waiting, waits(one)),
        State::Late => (Mood::Warning, late(one)),
        State::Failed => (Mood::Danger, t("state_failed").to_string()),
    };
    let second = match (verdict.state, last_copy) {
        (State::UpToDate, Some(last_copy)) => {
            let tested = one.last_restore_test.map_or_else(
                || t("restore_not_tested").to_string(),
                |at| t_with("restore_tested", &[("when", &ago(at, now))]),
            );
            format!("{last_copy} {tested}")
        }
        (_, last_copy) => match &verdict.reason {
            Some(failure) => {
                let explanation = explain(failure);
                format!("{} {}", explanation.what, explanation.todo)
            }
            None => last_copy.unwrap_or_else(|| t("state_first_soon").to_string()),
        },
    };
    Sentence {
        mood,
        title,
        second,
        repair: false,
    }
}

/// What a destination without a failure has to say first, and how many other
/// things there are to look at.
fn news(one: &DestinationStatus) -> Option<(String, u64)> {
    let speaks = match one.verdict.state {
        State::UpToDate | State::Waiting => true,
        // Copies that disappeared explain why the last one is so old.
        State::Late => !one.gone.is_empty(),
        State::Failed => false,
    };
    let mut all = attention(one).into_iter().filter(|_| speaks);
    all.next().map(|first| (first, all.count() as u64))
}

/// What is wrong with the copies that were made, the worst first.
pub fn attention(one: &DestinationStatus) -> Vec<String> {
    let gone = (!one.gone.is_empty()).then(|| gone(one.gone.len()));
    let different = one.different.iter().map(|one| different(&one.path));
    let Some((_, copy)) = &one.last_copy else {
        return gone.into_iter().chain(different).collect();
    };
    let missing = copy.missing.len() as u64;
    gone.into_iter()
        .chain(copy.drops.iter().map(drop))
        .chain(copy.nothing_from.iter().map(|path| nothing_from(path)))
        .chain(different)
        .chain((missing > 0).then(|| count("state_missing", missing)))
        .chain((copy.unread_count > 0).then(|| count("state_unread", copy.unread_count)))
        .collect()
}

/// `2 copies ont disparu du disque`.
pub fn gone(copies: usize) -> String {
    count("state_gone", copies as u64)
}

/// An error of the past with all there is to know, for a report.
pub fn details(destination: &Destination, entry: &Entry, failure: &Failure) -> String {
    let explanation = explain(failure);
    let task = match entry.task {
        Task::Copy => "fact_copy",
        Task::RestoreTest => "fact_test",
        Task::ReadCheck => "fact_check",
    };
    let path = destination.path.display();
    let mut lines = vec![
        format!(
            "{} {}, {}",
            crate::NAME,
            env!("CARGO_PKG_VERSION"),
            entry.ended
        ),
        format!("{} ({path}), {}", destination.name, t(task)),
        explanation.what,
    ];
    lines.extend(explanation.detail);
    lines.join("\n")
}

/// `lettre.odt a changé sans que sa date change`.
pub fn different(path: &str) -> String {
    t_with("state_different", &[("name", last_name(path))])
}

/// How long the disk still has room, from the days left.
pub fn room(days: u32) -> String {
    const MONTH: u32 = 30;
    match days {
        0 => t("room_none").to_string(),
        1..60 => count("room_days", u64::from(days)),
        60..730 => count("room_months", u64::from(days / MONTH)),
        _ => t("room_years").to_string(),
    }
}

/// `Photos est passé de 8 911 fichiers à 12`.
pub fn drop(drop: &Drop) -> String {
    t_with(
        "state_drop",
        &[
            ("name", last_name(&drop.path)),
            ("before", &number(drop.before)),
            ("after", &number(drop.after)),
        ],
    )
}

pub fn nothing_from(path: &str) -> String {
    t_with("state_nothing_from", &[("name", last_name(path))])
}

/// Why the next copy is awaited: a new folder, or nothing in particular.
fn waits(one: &DestinationStatus) -> String {
    match one.verdict.not_copied.first() {
        Some(path) => t_with("state_not_copied", &[("name", last_name(path))]),
        // It waits for someone, not for the next hour.
        None if one.destination.disk == DiskKind::Removable && one.verdict.reason.is_none() => {
            let days = u64::try_from(one.verdict.days).unwrap_or(0);
            count("state_plug_in", days)
        }
        None => t("state_waits").to_string(),
    }
}

/// A destination in one line, for the symbol of its disk.
pub fn summary(one: &DestinationStatus, now: &ZonedDateTime) -> String {
    let what = match one.verdict.state {
        State::UpToDate if !one.needs_attention() => {
            let last = one.last_copy.as_ref();
            last.map_or_else(String::new, |(at, _)| {
                t_with("last_copy", &[("when", &ago(*at, now))])
            })
        }
        _ => problem(one),
    };
    format!("{}\u{a0}: {}", one.destination.name, lower_first(&what))
}

/// What is wrong with a destination, in a few words.
fn problem(one: &DestinationStatus) -> String {
    if let Some(news) = news(one) {
        return news.0;
    }
    match (one.verdict.state, &one.verdict.reason) {
        (State::Late, _) => late(one),
        (_, Some(failure)) => explain(failure).what,
        (_, None) => waits(one),
    }
}

fn late(one: &DestinationStatus) -> String {
    match u64::try_from(one.verdict.days) {
        Ok(days) => count("state_late", days),
        // The clock went back past the last copy.
        Err(_) => t("state_clock").to_string(),
    }
}

/// The last part of a path inside a copy.
pub fn last_name(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

pub fn lower_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

fn under_way(running: Option<&Running>, status: &Status) -> Sentence {
    let Some(running) = running else {
        return Sentence {
            mood: Mood::Working,
            title: t("running_starts").to_string(),
            second: t("running_closing").to_string(),
            repair: false,
        };
    };
    let title = t(match running.task {
        Task::Copy => "running_copy",
        Task::RestoreTest => "running_test",
        Task::ReadCheck => "running_check",
    })
    .to_string();
    let title = match status.settings.destination(&running.destination) {
        Some(destination) if status.destinations.len() > 1 => {
            format!("{title}\u{a0}: {}", destination.name)
        }
        _ => title,
    };
    let second = match running.task {
        Task::Copy if running.amount.files_total > 0 => amount(&running.amount),
        Task::Copy => t("running_looks").to_string(),
        Task::RestoreTest => t("running_test_what").to_string(),
        Task::ReadCheck => t("running_check_what").to_string(),
    };
    Sentence {
        mood: Mood::Working,
        title,
        second,
        repair: false,
    }
}

/// Files, size and time left. The first seconds of a copy give an estimate
/// that is worth nothing, so it waits for one percent.
pub fn amount(amount: &Amount) -> String {
    let files = t_with(
        "files_of",
        &[
            ("done", &number(amount.files)),
            ("total", &number(amount.files_total)),
        ],
    );
    let bytes = t_with(
        "size_of",
        &[
            ("done", &size(amount.bytes)),
            ("total", &size(amount.bytes_total)),
        ],
    );
    match amount.seconds_left.filter(|_| amount.part >= 0.01) {
        Some(seconds) => format!("{files}, {bytes}, {}.", left(seconds)),
        None => format!("{files}, {bytes}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::driver::with_globals;
    use crate::app::sample::{self, entry, status};
    use crate::engine::history::{Copy, Outcome};

    /// The sentence for a disk that works and another one where this happened
    /// last, or where nothing did for three weeks.
    fn with_another(last: Option<Outcome>) -> Sentence {
        let mut settings = sample::settings();
        let disk = DiskKind::AlwaysPlugged;
        let blue = sample::destination("blue", "Blue", "/mnt/blue", disk);
        // The bad one first: its place in the list changes nothing.
        settings.destinations.insert(0, blue);
        let mut history = sample::history();
        let old = sample::night(sample::date("2026-12-01"));
        let copied = Outcome::Copied(Copy::default());
        history.add(entry("blue", Task::Copy, old, copied));
        if let Some(outcome) = last {
            let now = sample::now().timestamp();
            history.add(entry("blue", Task::Copy, now, outcome));
        }
        sentence(&status(settings, history), &Activity::Idle, &sample::now())
    }

    #[test]
    fn a_good_disk_and_a_bad_one_are_both_named() {
        with_globals(|| {
            let late = with_another(None);
            assert_eq!(late.mood, Mood::Warning);
            assert_eq!(late.title, "Your files are safe on Jeux");
            assert!(late.second.contains("21 days"), "{}", late.second);

            let failed = with_another(Some(Outcome::Failed(Failure::ReadOnly)));
            assert_eq!(failed.mood, Mood::Warning, "one good copy is there");
            assert_eq!(failed.title, "Your files are safe on Jeux");
            assert!(
                failed.second.starts_with("Blue\u{a0}: "),
                "{}",
                failed.second
            );

            let partial = Copy {
                unread_count: 2,
                ..Copy::default()
            };
            let partial = with_another(Some(Outcome::Copied(partial)));
            assert_eq!(partial.mood, Mood::Warning);
            assert!(partial.title.contains('2'), "{}", partial.title);
            assert!(
                partial.second.starts_with("Blue\u{a0}: "),
                "{}",
                partial.second
            );

            let fine = with_another(Some(Outcome::Copied(Copy::default())));
            assert_eq!(fine.mood, Mood::Safe);
        });
    }

    #[test]
    fn the_room_left_is_said_in_days_then_in_months() {
        with_globals(|| {
            assert_eq!(room(0), "no room for another copy");
            assert_eq!(room(1), "1 more day at this pace");
            assert_eq!(room(59), "59 more days at this pace");
            assert_eq!(room(215), "7 more months at this pace");
            assert_eq!(room(5000), "more than two years at this pace");
        });
    }
}
