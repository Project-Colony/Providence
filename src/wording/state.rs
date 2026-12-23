//! The sentence of the banner: are the files safe, and since when.

use super::amount::{count, number, size};
use super::date::{ago, left};
use super::{Explanation, explain, explain_here, timer};
use crate::engine::Failure;
use crate::engine::due::State;
use crate::engine::history::{Drop, Entry, Task};
use crate::engine::progress::{Activity, Amount, Running};
use crate::engine::schedule::TimerState;
use crate::engine::settings::{Destination, DiskKind};
use crate::engine::status::{DestinationStatus, Status};
use crate::engine::steam;
use crate::engine::upheaval::Upheaval;
use crate::i18n::{t, t_with};
use jiff::ZonedDateTime;
use std::cmp::Reverse;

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

/// The sentence for a program that is set up. `here` says whether the disk of a
/// destination is plugged in.
pub fn sentence(
    status: &Status,
    activity: &Activity,
    here: &dyn Fn(&str) -> bool,
    now: &ZonedDateTime,
) -> Sentence {
    if let Activity::Running(running) = activity {
        return under_way(running.as_ref(), status);
    }
    let mut suspects: Vec<_> = status
        .destinations
        .iter()
        .filter(|one| !one.is_safe())
        .collect();
    // The worst one first. Between two that are as bad, the first.
    suspects.sort_by_key(|one| Reverse((one.verdict.state, one.needs_attention())));
    let safe = status.destinations.iter().find(|one| one.is_safe());

    let sentence = match (suspects.as_slice(), safe) {
        ([], None) => {
            return Sentence {
                mood: Mood::Waiting,
                title: t("state_nothing").to_string(),
                second: t("state_nothing_todo").to_string(),
                repair: false,
            };
        }
        ([], Some(_)) => all_safe(&status.destinations, now),
        ([alone], None) => of_destination(alone, status, here(&alone.destination.id), now),
        // One good copy is what matters most, and the others are the news.
        // Unless they are as recent: what disappeared from them is then more
        // than an old copy.
        ([worst, ..], Some(safe)) if worst.verdict.state != State::UpToDate => Sentence {
            mood: match worst.verdict.state {
                State::Waiting if !suspects.iter().any(|one| one.needs_attention()) => {
                    Mood::Waiting
                }
                _ => Mood::Warning,
            },
            title: t_with("state_safe_on", &[("name", &safe.destination.name)]),
            second: each(&suspects, now),
            repair: false,
        },
        (suspects, _) => none_is_whole(suspects, status, here, now),
    };
    with_timer(with_game(sentence, status), status)
}

/// A copy that waits for the end of a game explains itself. The first thing to
/// know stays first. A line of its own keeps it whole at the size of the design.
fn with_game(sentence: Sentence, status: &Status) -> Sentence {
    if status.put_off.is_empty() {
        return sentence;
    }
    let second = match sentence.mood {
        Mood::Waiting => format!("{}\n{}", t("state_game"), sentence.second),
        _ => format!("{}\n{}", sentence.second, t("state_game")),
    };
    Sentence {
        second: second.trim().to_string(),
        ..sentence
    }
}

/// The timer should run and does not, or has not been heard of.
pub fn timer_is_dead(status: &Status) -> bool {
    status.settings.automatic
        && (timer(status.timer, true).is_some()
            || (status.silent && status.timer == TimerState::Active))
}

/// A dead timer explains why copies are late, and must be said then more than
/// ever.
fn with_timer(sentence: Sentence, status: &Status) -> Sentence {
    if !timer_is_dead(status) {
        return sentence;
    }
    let repair = status.timer != TimerState::Unsupported;
    let cause = t(if repair {
        "state_timer_dead"
    } else {
        "state_timer_none"
    });
    let (mood, second) = match sentence.mood {
        Mood::Safe => (Mood::Warning, cause.to_string()),
        // Something else is broken, and the timer cannot repair that.
        Mood::Danger => (Mood::Danger, format!("{} {cause}", sentence.second)),
        mood => (mood, format!("{cause} {}", sentence.second)),
    };
    Sentence {
        mood,
        second: second.trim().to_string(),
        repair,
        ..sentence
    }
}

/// [`explain`], without the promise of another try when nothing starts the
/// copies.
pub fn explain_for(status: &Status, failure: &Failure) -> Explanation {
    if status.settings.automatic && !timer_is_dead(status) {
        explain(failure)
    } else {
        explain_here(failure)
    }
}

/// How a destination without a copy gets one. Nothing when the timer is dead,
/// since the sentence says so.
fn next_try(one: &DestinationStatus, status: &Status, is_here: bool) -> &'static str {
    let is_fixed = one.destination.disk == DiskKind::AlwaysPlugged;
    if timer_is_dead(status) {
        ""
    } else if !is_here {
        t("copy_plug_in")
    } else if !status.settings.automatic {
        t("copy_by_hand")
    } else if is_fixed {
        t("copy_soon")
    } else {
        t("copy_soon_removable")
    }
}

/// Every disk has a recent copy without a gap. With several, the newest copy
/// says nothing about the others.
fn all_safe(all: &[DestinationStatus], now: &ZonedDateTime) -> Sentence {
    let mut copies: Vec<_> = all
        .iter()
        .filter_map(|one| Some((one.last_copy.as_ref()?.0, one.destination.name.as_str())))
        .collect();
    copies.sort_by_key(|(at, _)| Reverse(*at));
    let copied = match copies.as_slice() {
        [] => String::new(),
        [(at, _)] => t_with("last_copy", &[("when", &ago(*at, now))]),
        [(at, name), .., (other_at, other)] => {
            let (when, other_when) = (ago(*at, now), ago(*other_at, now));
            let vars = [
                ("when", when.as_str()),
                ("name", name),
                ("other_when", &other_when),
                ("other", other),
            ];
            match copies.len() {
                _ if when == other_when => t_with("last_copy_everywhere", &vars[..1]),
                2 => t_with("last_copy_of_two", &vars),
                _ => t_with("last_copy_of_many", &vars),
            }
        }
    };
    let untested = all.iter().find(|one| one.last_restore_test.is_none());
    let oldest_test = all.iter().filter_map(|one| one.last_restore_test).min();
    let tested = match (untested, oldest_test) {
        (Some(one), _) if all.len() > 1 => {
            t_with("restore_not_tested_on", &[("name", &one.destination.name)])
        }
        (None, Some(_)) if all.len() > 1 => t("restore_tested_everywhere").to_string(),
        (None, Some(at)) => t_with("restore_tested", &[("when", &ago(at, now))]),
        _ => t("restore_not_tested").to_string(),
    };
    Sentence {
        mood: Mood::Safe,
        title: t("state_safe").to_string(),
        second: format!("{copied} {tested}"),
        repair: false,
    }
}

/// Several disks, and what is wrong with one is not made good by another. The
/// first of `suspects` is the worst one.
fn none_is_whole(
    suspects: &[&DestinationStatus],
    status: &Status,
    here: &dyn Fn(&str) -> bool,
    now: &ZonedDateTime,
) -> Sentence {
    let speak = |one: &DestinationStatus| {
        let is_here = here(&one.destination.id);
        of_destination(one, status, is_here, now)
    };
    let recent = suspects
        .iter()
        .position(|one| one.verdict.state == State::UpToDate);
    if let Some(index) = recent {
        // A recent copy exists. What it lacks is the first thing to know, and
        // then the other disks.
        let sentence = speak(suspects[index]);
        let name = &suspects[index].destination.name;
        let others: Vec<_> = suspects
            .iter()
            .enumerate()
            .filter(|(other, one)| *other != index && problem(one) != sentence.title)
            .map(|(_, one)| *one)
            .collect();
        let second = format!("{name}\u{a0}: {}", lower_first(&sentence.second));
        return Sentence {
            second: format!("{second} {}", each(&others, now))
                .trim()
                .to_string(),
            ..sentence
        };
    }

    let worst = suspects[0];
    let says_all = |one: &&DestinationStatus| {
        one.verdict.reason.is_none() && problem(one) == problem(worst) && one.gone.is_empty()
    };
    if suspects.iter().all(says_all) {
        return speak(worst);
    }
    let never = suspects.iter().all(|one| one.last_copy.is_none());
    let (mood, title) = match worst.verdict.state {
        State::Failed => (Mood::Danger, "state_failed"),
        State::Late if never => (Mood::Warning, "state_first_waits"),
        State::Late => (Mood::Warning, "state_none_up_to_date"),
        _ if never => (Mood::Waiting, "state_first_waits"),
        _ => (Mood::Waiting, "state_waits"),
    };
    Sentence {
        mood,
        title: t(title).to_string(),
        second: each(suspects, now),
        repair: false,
    }
}

/// `Bleu : aucune copie depuis 21 jours. Jeux : …`, for the first two.
fn each(suspects: &[&DestinationStatus], now: &ZonedDateTime) -> String {
    const NAMED: usize = 2;
    let mut lines: Vec<String> = suspects
        .iter()
        .take(NAMED)
        .map(|one| {
            let what = match (&one.last_copy, one.verdict.state) {
                // It waits for the next hour. The date says more.
                (Some((at, _)), State::Waiting) if problem(one) == t("state_waits") => {
                    t_with("last_copy", &[("when", &ago(*at, now))])
                }
                _ => problem(one),
            };
            let what = lower_first(what.trim_end_matches('.'));
            let line = format!("{}\u{a0}: {what}.", one.destination.name);
            with_more(line, hidden_losses(one))
        })
        .collect();
    let more = suspects.len().saturating_sub(NAMED) as u64;
    lines.extend((more > 0).then(|| count("more_disks", more)));
    lines.join(" ")
}

/// The losses that a late or failed disk does not mention.
fn hidden_losses(one: &DestinationStatus) -> u64 {
    match news(one) {
        Some((_, others)) => others,
        None => attention(one).len() as u64,
    }
}

fn with_more(text: String, more: u64) -> String {
    if more > 0 {
        format!("{text} {}", count("more_to_look_at", more))
    } else {
        text
    }
}

/// The sentence when one destination speaks alone.
fn of_destination(
    one: &DestinationStatus,
    status: &Status,
    is_here: bool,
    now: &ZonedDateTime,
) -> Sentence {
    let verdict = &one.verdict;
    let last_copy = one
        .last_copy
        .as_ref()
        .map(|(at, _)| t_with("last_copy", &[("when", &ago(*at, now))]));
    if let Some((title, others)) = news(one) {
        let none_left = || {
            let next = next_try(one, status, is_here);
            format!("{} {next}", t("state_none_left"))
        };
        let second = match others {
            0 => last_copy.unwrap_or_else(none_left).trim().to_string(),
            others => count("more_to_look_at", others),
        };
        // All the copies are gone, which is worse than a gap in one of them.
        let nothing_is_left = !one.gone.is_empty() && one.last_copy.is_none();
        return Sentence {
            mood: if nothing_is_left {
                Mood::Danger
            } else {
                Mood::Warning
            },
            title,
            second,
            repair: false,
        };
    }
    let never = one.last_copy.is_none();
    let (mood, title) = match verdict.state {
        State::UpToDate => return all_safe(std::slice::from_ref(one), now),
        _ if verdict.reason == Some(Failure::FoldersNotBack) => {
            let mood = match verdict.state {
                State::Late => Mood::Warning,
                _ => Mood::Waiting,
            };
            (mood, t("state_not_back").to_string())
        }
        State::Waiting | State::Late if never && one.had_copies => {
            (Mood::Warning, t("state_no_copy").to_string())
        }
        State::Waiting if never => (Mood::Waiting, t("state_first_waits").to_string()),
        State::Late if never => (Mood::Warning, t("state_first_waits").to_string()),
        State::Waiting => (Mood::Waiting, waits(one)),
        State::Late => (Mood::Warning, late(one)),
        State::Failed => (Mood::Danger, t("state_failed").to_string()),
    };
    let second = match &verdict.reason {
        Some(failure) => {
            let explanation = explain_for(status, failure);
            format!("{} {}", explanation.what, explanation.todo)
        }
        None => last_copy.unwrap_or_else(|| next_try(one, status, is_here).to_string()),
    };
    Sentence {
        mood,
        title,
        second: with_more(second, hidden_losses(one)),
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
        .chain(copy.upheavals.iter().map(upheaval))
        .chain(
            copy.nothing_from
                .iter()
                .map(|path| nothing_from(path, copy.game_at(path))),
        )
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
            (
                "name",
                drop.game
                    .as_deref()
                    .unwrap_or_else(|| last_name(&drop.path)),
            ),
            ("before", &number(drop.before)),
            ("after", &number(drop.after)),
        ],
    )
}

/// `game` is the name of the game whose saves these are.
pub fn nothing_from(path: &str, game: Option<&str>) -> String {
    let name = game.unwrap_or_else(|| last_name(path));
    t_with("state_nothing_from", &[("name", name)])
}

/// `Photos : 8 600 fichiers sur 8 911 ont changé d'un coup`.
pub fn upheaval(one: &Upheaval) -> String {
    let name = one.game.as_deref().unwrap_or_else(|| last_name(&one.path));
    let (changed, files) = (number(one.changed), number(one.files));
    let vars = [("name", name), ("changed", &changed), ("files", &files)];
    t_with("state_upheaval", &vars)
}

/// The name of a folder of the copies: all the saves together have one too.
pub fn folder_name(path: &str) -> &str {
    if path == steam::ALL {
        t("games")
    } else {
        last_name(path)
    }
}

/// Why the next copy is awaited: a new folder, or nothing in particular.
fn waits(one: &DestinationStatus) -> String {
    match one.verdict.not_copied.first() {
        Some(path) => t_with("state_not_copied", &[("name", folder_name(path))]),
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
    let what = match &one.last_copy {
        Some((at, _)) if one.is_safe() => t_with("last_copy", &[("when", &ago(*at, now))]),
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
        Some(Task::Copy) => "running_copy",
        Some(Task::RestoreTest) => "running_test",
        Some(Task::ReadCheck) => "running_check",
        None => "running_names",
    })
    .to_string();
    let title = match status.settings.destination(&running.destination) {
        Some(destination) if status.destinations.len() > 1 => {
            format!("{title}\u{a0}: {}", destination.name)
        }
        _ => title,
    };
    let second = match running.task {
        Some(Task::Copy) if running.amount.files_total > 0 => amount(&running.amount),
        Some(Task::Copy) => t("running_looks").to_string(),
        Some(Task::RestoreTest) => t("running_test_what").to_string(),
        Some(Task::ReadCheck) => t("running_check_what").to_string(),
        None => t("running_names_what").to_string(),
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
    use crate::engine::history::{Copy, History, Outcome};

    /// Every disk is plugged in.
    fn speak(status: &Status) -> Sentence {
        sentence(status, &Activity::Idle, &|_| true, &sample::now())
    }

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
        speak(&status(settings, history))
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

    /// Jeux got a copy today, without most of the photos, and Blue ended with
    /// this three weeks ago, or today.
    fn after_a_loss(blue: Option<Outcome>) -> Status {
        let mut settings = sample::settings();
        let disk = DiskKind::AlwaysPlugged;
        let other = sample::destination("blue", "Blue", "/mnt/blue", disk);
        settings.destinations.push(other);
        let mut history = sample::history();
        let old = sample::night(sample::date("2026-12-01"));
        let now = sample::now().timestamp();
        history.add(entry(
            "blue",
            Task::Copy,
            old,
            Outcome::Copied(Copy::default()),
        ));
        if let Some(outcome) = blue {
            history.add(entry("blue", Task::Copy, now, outcome));
        }
        let lost = Copy {
            drops: vec![Drop {
                path: "/home/ada/Photos".into(),
                before: 8911,
                after: 12,
                since: now,
                game: None,
            }],
            ..Copy::default()
        };
        history.add(entry("games", Task::Copy, now, Outcome::Copied(lost)));
        status(settings, history)
    }

    #[test]
    fn a_recent_copy_with_a_loss_is_never_called_safe() {
        with_globals(|| {
            let both = speak(&after_a_loss(None));
            assert_eq!(both.mood, Mood::Warning);
            assert!(both.title.starts_with("Photos went from"), "{both:?}");
            assert!(both.second.starts_with("Jeux\u{a0}: "), "{both:?}");
            assert!(both.second.contains("Blue\u{a0}: no copy for 21 days."));

            // A third disk without a gap is safe, and hides neither of them.
            let mut three = after_a_loss(None);
            let mut green = three.destinations[0].clone();
            green.destination.name = "Green".into();
            green.last_copy = Some((sample::now().timestamp(), Copy::default()));
            three.destinations.push(green);
            let three = speak(&three);
            assert_eq!(three.title, "Your files are safe on Green");
            assert!(three.second.contains("Blue\u{a0}: no copy for 21 days."));
            assert!(three.second.contains("Jeux\u{a0}: photos went from"));

            // The same loss on both is said once.
            let mut twice = after_a_loss(None);
            twice.destinations[1] = twice.destinations[0].clone();
            assert!(!speak(&twice).second.contains("photos"));

            // Late or failed, a disk alone names its problem and not the loss.
            let mut alone = after_a_loss(None);
            alone.destinations.truncate(1);
            alone.destinations[0].verdict.state = State::Late;
            let alone = speak(&alone);
            assert!(alone.second.ends_with("And 1 more thing to look at."));
        });
    }

    #[test]
    fn disks_that_fail_together_are_named() {
        with_globals(|| {
            let mut status = after_a_loss(Some(Outcome::Failed(Failure::ReadOnly)));
            let blue = status.destinations[1].verdict.clone();
            let games = &mut status.destinations[0];
            games.verdict = blue;
            games.last_copy = Some((sample::now().timestamp(), Copy::default()));
            let failed = speak(&status);
            assert_eq!(failed.mood, Mood::Danger);
            assert_eq!(failed.title, "Your files are not safe");
            assert!(failed.second.starts_with("Jeux\u{a0}: "), "{failed:?}");
            assert!(failed.second.contains(" Blue\u{a0}: "), "{failed:?}");
        });
    }

    #[test]
    fn a_dead_timer_is_said_when_the_copies_are_late() {
        with_globals(|| {
            let games = |day: Option<&str>| {
                let mut history = History::default();
                if let Some(day) = day {
                    let copied = Outcome::Copied(Copy::default());
                    let at = sample::night(sample::date(day));
                    history.add(entry("games", Task::Copy, at, copied));
                }
                let mut status = status(sample::settings(), history);
                status.timer = TimerState::Stopped;
                status
            };
            for day in [
                Some("2026-12-22"),
                Some("2026-12-20"),
                Some("2026-12-16"),
                None,
            ] {
                let sentence = speak(&games(day));
                let dead = "Automatic copies are not running.";
                assert!(sentence.repair, "{day:?}");
                assert!(sentence.second.starts_with(dead), "{day:?} {sentence:?}");
                assert!(!sentence.second.contains("within the hour"), "{day:?}");
            }
            let mut loss = after_a_loss(None);
            loss.timer = TimerState::Missing;
            assert!(speak(&loss).repair);
            // Nothing to repair on a system without a timer.
            loss.timer = TimerState::Unsupported;
            let sentence = speak(&loss);
            assert!(!sentence.repair && sentence.second.starts_with("Nothing can start"));

            // A failure keeps its own words, without a promise.
            let mut failed = games(Some("2026-12-20"));
            failed.destinations[0].verdict.reason = Some(Failure::KeyringLocked);
            let sentence = speak(&failed);
            assert!(sentence.second.contains("Unlock it, then try again."));
        });
    }

    #[test]
    fn the_next_copy_is_promised_only_when_it_will_come() {
        with_globals(|| {
            let mut status = status(sample::settings(), History::default());
            let says = |status: &Status, is_here: bool| {
                let idle = Activity::Idle;
                sentence(status, &idle, &|_| is_here, &sample::now()).second
            };
            assert!(says(&status, true).contains("within the hour"));
            assert!(says(&status, false).starts_with("Plug the disk in"));
            status.settings.automatic = false;
            assert!(says(&status, true).starts_with("Automatic copies are off"));
        });
    }

    #[test]
    fn two_good_disks_are_both_in_the_sentence() {
        with_globals(|| {
            let mut settings = sample::settings();
            let disk = DiskKind::Removable;
            let blue = sample::destination("blue", "Blue", "/mnt/blue", disk);
            settings.destinations.push(blue);
            let mut history = sample::history();
            let at = sample::night(sample::date("2026-12-18"));
            let copied = Outcome::Copied(Copy::default());
            history.add(entry("blue", Task::Copy, at, copied));
            let both = speak(&status(settings, history));
            assert_eq!(both.mood, Mood::Safe);
            assert_eq!(
                both.second,
                "Last copy last night on Jeux, four days ago on Blue. \
                 Restore not tested yet on Blue."
            );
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
