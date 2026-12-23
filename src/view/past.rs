//! The timeline of the main screen.

use super::pieces::{self, Weight, words};
use super::{cleaning, day};
use crate::app::cleaning::CleaningMessage;
use crate::app::day::DayMessage;
use crate::app::home::HomeMessage;
use crate::app::past::Past;
use crate::app::trace::Trace;
use crate::app::{App, Message, Notice};
use crate::engine::history::Task as Job;
use crate::engine::progress::Activity;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::ui::strip::{self, Strip, Words};
use crate::wording::amount::{count, size};
use crate::wording::{date, state};
use iced::widget::{container, stack};
use iced::{Element, Length, Padding, Theme};
use jiff::ZonedDateTime;

/// The height the design gives to the timeline, for this text size.
pub fn height(look: &Look) -> f32 {
    look.gap(strip::HEIGHT - 60.0) + look.px(60.0)
}

/// Where a notice hides nothing: over the bars, beside the date on the handle. The
/// space on its left, and its width. `width` is the one of the window.
pub fn room_for_notice(
    app: &App,
    look: &Look,
    side: f32,
    width: f32,
    notice: &Notice,
) -> Option<(f32, f32)> {
    let width = width - side - end(look, side);
    let (left, room) = strip(app, look, side, 0.0).beside_handle(width);
    let room_above = look.gap(strip::ABOVE - 60.0) + look.px(60.0) - 2.0 * look.gap(MARGIN);
    let fits = room >= look.px(420.0) && pieces::notice_height(look, notice, room) <= room_above;
    fits.then_some((left, room))
}

/// The space above a notice, and the least under the line about a day.
const MARGIN: f32 = 6.0;

/// The design ends the axis a little further than the button above it.
fn end(look: &Look, side: f32) -> f32 {
    side - look.gap(8.0)
}

/// The timeline in a window of `width`, this much higher than `extra` below. `notice`
/// comes with its place, see [`room_for_notice`].
pub fn view<'a>(
    app: &'a App,
    look: &Look,
    side: f32,
    (width, height): (f32, f32),
    extra: f32,
    notice: Option<(&'a Notice, (f32, f32))>,
) -> Element<'a, Message> {
    let past = &app.home.past;
    let surface = look.surface;
    let room = width - side - end(look, side);
    let nothing = past.bars.iter().all(|day| day.tone == strip::Tone::Nothing);
    let empty = nothing && app.status().is_some();
    let empty = empty.then(|| {
        container(words(
            look,
            t("timeline_empty"),
            13,
            Weight::Plain,
            look.text_in(look.muted, surface),
        ))
        .center(Length::Fill)
    });
    let notice = notice.map(|(notice, (left, room))| {
        container(pieces::notice(look, notice, room))
            .padding(Padding::ZERO.top(look.gap(MARGIN)).left(left))
    });
    let strip = strip(app, look, side, extra);
    // Under the names of the days if there is room, or in their place.
    let (labels, below) = strip.labels_at();
    let line = match &app.home.cleaning {
        Some(cleaning) => cleaning::hint(app, look, cleaning),
        None => day::line(app, look, room),
    };
    let line = line.map(|line| {
        let has_room = below + day::height(look) + look.gap(MARGIN) <= height;
        let top = if has_room { below } else { labels };
        (has_room, container(line).padding(Padding::ZERO.top(top)))
    });
    let has_labels = line.as_ref().is_none_or(|(has_room, _)| *has_room);
    let line = line.map(|(_, line)| line);
    container(
        stack![strip.labels(has_labels)]
            .push(empty)
            .push(line)
            .push(notice),
    )
    .padding(Padding {
        top: 0.0,
        right: end(look, side),
        bottom: 0.0,
        left: side,
    })
    .style(move |_theme: &Theme| container::background(surface))
    .into()
}

fn strip<'a>(app: &'a App, look: &Look, side: f32, extra: f32) -> Strip<'a, Message> {
    let past = &app.home.past;
    let growing = match &app.activity {
        Activity::Running(Some(running))
            if running.task == Some(Job::Copy)
                && app
                    .home
                    .only
                    .as_ref()
                    .is_none_or(|id| *id == running.destination) =>
        {
            Some(running.amount.part)
        }
        _ => None,
    };
    let chosen = past.bar();
    let days = Days {
        past,
        now: &app.now,
        disk: app
            .status()
            .filter(|status| status.destinations.len() > 1 && app.home.only.is_none())
            .and_then(|_| app.shown())
            .map(|one| one.name.as_str()),
        trace: app.home.trace.as_ref(),
        kept: app.kept_days(),
    };
    Strip::new(look, &past.bars, chosen, days, |day| {
        HomeMessage::Day(day).into()
    })
    .on_ask(DayMessage::Ask.into())
    .on_press_maybe(
        (app.home.cleaning.is_some()).then_some(|day| CleaningMessage::Press(day).into()),
    )
    .hollow(app.hollow_days())
    .kept(app.kept_days())
    .lit(app.lit_days())
    .growing(growing)
    .extra(extra)
    // The date on the handle keeps clear of the bar that scrolls the window.
    .margin((side - look.gap(8.0) - 14.0).clamp(0.0, look.gap(20.0)))
}

struct Days<'a> {
    past: &'a Past,
    now: &'a ZonedDateTime,
    /// Where the chosen copy is, when the bars are about several disks.
    disk: Option<&'a str>,
    /// The bars are about the versions of this file.
    trace: Option<&'a Trace>,
    /// The days that never go, by bar.
    kept: Vec<bool>,
}

impl Days<'_> {
    /// What went wrong on a day, the worst only.
    fn problem(&self, day: usize) -> Option<String> {
        let day = self.past.day_of(day)?;
        if let Some(trace) = self.trace {
            // The last day of a file that was deleted after it.
            let mut copies = day.copies.iter();
            let is_last = copies.any(|copy| {
                let version = trace.version_in(&copy.snapshot);
                version.is_some_and(|(_, one)| one.is_deleted && copy.is(one.last()))
            });
            return is_last.then(|| t("trace_last_day").to_string());
        }
        if day.gone > 0 {
            Some(count("day_gone", day.gone))
        } else if let Some(drop) = day.drop() {
            Some(state::drop(drop))
        } else if let Some(upheaval) = day.upheaval() {
            Some(state::upheaval(upheaval))
        } else if day.missing() + day.nothing_from() > 0 {
            Some(count("folders_missing", day.missing() + day.nothing_from()))
        } else if day.unread() > 0 {
            Some(count("files_unread", day.unread()))
        } else if day.failed && day.copies.is_empty() {
            Some(t("day_failed").to_string())
        } else {
            None
        }
    }
}

impl Words for Days<'_> {
    fn start(&self, day: usize) -> String {
        let date = self.past.date_of(day);
        // A short past would be a single month for all its bars.
        if self.past.bars.len() - day > 20 {
            date::month(date).to_string()
        } else {
            date::day(date, self.now.date())
        }
    }

    fn month(&self, day: usize) -> Option<String> {
        let date = self.past.date_of(day);
        (date.day() == 1).then(|| date::month(date).to_string())
    }

    fn end(&self, day: usize) -> String {
        date::end(self.past.date_of(day), self.now.date())
    }

    fn chosen(&self) -> String {
        let (Some(date), Some(copy)) = (self.past.date(), self.past.copy()) else {
            return String::new();
        };
        let name = date::day(date, self.now.date());
        let clock = self
            .past
            .has_several()
            .then(|| date::clock(copy.at, self.now));
        let parts = [Some(name), clock, self.disk.map(str::to_string)];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }

    fn hovered(&self, day: usize) -> String {
        let date = self.past.date_of(day);
        let name = date::day(date, self.now.date());
        let Some(what) = self.past.day_of(day) else {
            return name;
        };
        let changed = (!what.copies.is_empty()).then(|| match self.trace {
            // A bar is as tall as the file was large.
            Some(_) => size(
                what.copies
                    .iter()
                    .map(|copy| copy.added_bytes)
                    .max()
                    .unwrap_or(0),
            ),
            None => count("files_changed", what.changed_files()),
        });
        let is_kept = self.kept.get(day) == Some(&true);
        let kept = is_kept.then(|| t("day_kept").to_string());
        let words = self.problem(day).into_iter().chain(changed).chain(kept);
        let words: Vec<_> = words.collect();
        if words.is_empty() {
            return name;
        }
        t_with("day_note", &[("day", &name), ("what", &words.join(", "))])
    }

    fn note(&self, day: usize) -> Option<String> {
        let date = self.past.date_of(day);
        let what = self.problem(day)?;
        Some(t_with(
            "day_note",
            &[("day", &date::day(date, self.now.date())), ("what", &what)],
        ))
    }
}
