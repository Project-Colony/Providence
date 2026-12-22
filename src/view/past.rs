//! The timeline of the main screen.

use super::pieces::{Weight, words};
use crate::app::home::HomeMessage;
use crate::app::past::Past;
use crate::app::{App, Message};
use crate::engine::history::Task as Job;
use crate::engine::progress::Activity;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::ui::strip::{self, Strip, Words};
use crate::wording::amount::count;
use crate::wording::{date, state};
use iced::widget::{container, stack};
use iced::{Element, Length, Padding, Theme};
use jiff::ZonedDateTime;

/// The height the design gives to the timeline, for this text size.
pub fn height(look: &Look) -> f32 {
    look.gap(strip::HEIGHT - 60.0) + look.px(60.0)
}

pub fn view<'a>(app: &'a App, look: &Look, side: f32, extra: f32) -> Element<'a, Message> {
    let past = &app.home.past;
    let growing = match &app.activity {
        Activity::Running(Some(running))
            if running.task == Job::Copy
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
    };
    let strip = Strip::new(look, &past.bars, chosen, days, |day| {
        HomeMessage::Day(day).into()
    })
    .growing(growing)
    .extra(extra)
    // The date on the handle keeps clear of the bar that scrolls the window.
    .margin((side - look.gap(8.0) - 14.0).clamp(0.0, look.gap(20.0)));

    let surface = look.surface;
    let nothing = past.bars.iter().all(|day| day.tone == strip::Tone::Nothing);
    let empty = nothing && app.status().is_some();
    container(stack![strip].push(empty.then(|| {
        container(words(
            look,
            t("timeline_empty"),
            13,
            Weight::Plain,
            look.text_in(look.muted, surface),
        ))
        .center(Length::Fill)
    })))
    .padding(Padding {
        top: 0.0,
        // The design ends the axis a little further than the button above it.
        right: side - look.gap(8.0),
        bottom: 0.0,
        left: side,
    })
    .style(move |_theme: &Theme| container::background(surface))
    .into()
}

struct Days<'a> {
    past: &'a Past,
    now: &'a ZonedDateTime,
    /// Where the chosen copy is, when the bars are about several disks.
    disk: Option<&'a str>,
}

impl Days<'_> {
    /// What went wrong on a day, the worst only.
    fn problem(&self, day: usize) -> Option<String> {
        let day = self.past.day_of(day)?;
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
        let changed =
            (!what.copies.is_empty()).then(|| count("files_changed", what.changed_files()));
        let words: Vec<_> = self.problem(day).into_iter().chain(changed).collect();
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
