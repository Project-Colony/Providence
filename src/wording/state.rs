//! The sentence of the banner: are the files safe, and since when.

use super::amount::{count, number, size};
use super::date::{ago, left};
use super::{explain, timer};
use crate::engine::due::State;
use crate::engine::history::{Drop, Task};
use crate::engine::progress::{Activity, Amount, Running};
use crate::engine::schedule::TimerState;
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

/// The last pass of the timer is this old, in minutes, before it counts as
/// dead: it comes every hour.
const SILENCE: i64 = 3 * 60;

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
    } else if sentence.mood == Mood::Safe && timer_is_dead(status, now) {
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
pub fn timer_is_dead(status: &Status, now: &ZonedDateTime) -> bool {
    let silent = status
        .last_pass
        .is_some_and(|last| (now.timestamp().as_second() - last.as_second()) / 60 > SILENCE);
    status.settings.automatic
        && (timer(status.timer, true).is_some() || (silent && status.timer == TimerState::Active))
}

fn of_destination(one: &DestinationStatus, now: &ZonedDateTime) -> Sentence {
    let verdict = &one.verdict;
    let last_copy = one
        .last_copy
        .as_ref()
        .map(|(at, _)| t_with("last_copy", &[("when", &ago(*at, now))]));
    if let (State::UpToDate | State::Waiting, Some((title, others))) =
        (verdict.state, attention(one).split_first())
    {
        let second = match others.len() as u64 {
            0 => last_copy.unwrap_or_default(),
            others => count("more_to_look_at", others),
        };
        return Sentence {
            mood: Mood::Warning,
            title: title.clone(),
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

/// What is wrong with a copy that was made, the worst first.
pub fn attention(one: &DestinationStatus) -> Vec<String> {
    let Some((_, copy)) = &one.last_copy else {
        return Vec::new();
    };
    let missing = copy.missing.len() as u64;
    copy.drops
        .iter()
        .map(drop)
        .chain(copy.nothing_from.iter().map(|path| nothing_from(path)))
        .chain((missing > 0).then(|| count("state_missing", missing)))
        .chain((copy.unread_count > 0).then(|| count("state_unread", copy.unread_count)))
        .collect()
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
        None => t("state_waits").to_string(),
    }
}

/// What is wrong with a destination, in a few words.
fn problem(one: &DestinationStatus) -> String {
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

fn lower_first(text: &str) -> String {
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
