//! The timeline of the main screen, and the choice of the destination above it.

use super::pieces::{self, Weight, words};
use crate::app::home::HomeMessage;
use crate::app::past::Past;
use crate::app::{App, Message};
use crate::engine::history::Task as Job;
use crate::engine::progress::Activity;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::ui::strip::{self, Strip, Words};
use crate::wording::amount::count;
use crate::wording::date;
use iced::widget::{container, row, stack};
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
                && Some(&running.destination) == app.home.destination.as_ref() =>
        {
            Some(running.amount.part)
        }
        _ => None,
    };
    let chosen = past.date().and_then(|date| past.bar_of(date));
    let days = Days {
        past,
        now: &app.now,
    };
    let strip = Strip::new(look, &past.bars, chosen, days, |day| {
        HomeMessage::Day(day).into()
    })
    .growing(growing)
    .extra(extra);

    let surface = look.surface;
    let empty = chosen.is_none() && app.status().is_some();
    container(
        stack![strip]
            .push(destinations(app, look))
            .push(empty.then(|| {
                container(words(
                    look,
                    t("timeline_empty"),
                    13,
                    Weight::Plain,
                    look.text_in(look.muted, surface),
                ))
                .center(Length::Fill)
            })),
    )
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

/// One word for each disk, when there are several: the timeline shows the past
/// of one at a time.
fn destinations<'a>(app: &'a App, look: &Look) -> Option<Element<'a, Message>> {
    let status = app
        .status()
        .filter(|status| status.destinations.len() > 1)?;
    let choices = status.destinations.iter().map(|one| {
        let id = &one.destination.id;
        pieces::choice(
            look,
            &one.destination.name,
            app.home.destination.as_ref() == Some(id),
            HomeMessage::Show(id.clone()).into(),
            look.surface,
        )
        .into()
    });
    Some(
        container(row(choices).spacing(look.gap(8.0)))
            .padding(Padding::ZERO.top(look.gap(14.0)))
            .into(),
    )
}

struct Days<'a> {
    past: &'a Past,
    now: &'a ZonedDateTime,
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

    fn end(&self, day: usize) -> String {
        date::end(self.past.date_of(day), self.now.date())
    }

    fn chosen(&self) -> String {
        let (Some(date), Some(copy)) = (self.past.date(), self.past.copy()) else {
            return String::new();
        };
        let name = date::day(date, self.now.date());
        let several = self.past.day(date).is_some_and(|day| day.copies.len() > 1);
        if several {
            format!("{name}, {}", date::clock(copy.at, self.now))
        } else {
            name
        }
    }

    fn hovered(&self, day: usize) -> String {
        let date = self.past.date_of(day);
        let name = date::day(date, self.now.date());
        let Some(day) = self.past.day(date) else {
            return name;
        };
        match (day.copies.is_empty(), day.changed_files()) {
            (true, _) => name,
            (false, changed) => format!("{name}\u{a0}: {}", count("files_changed", changed)),
        }
    }

    fn note(&self, day: usize) -> Option<String> {
        let date = self.past.date_of(day);
        let day = self.past.day(date)?;
        let what = if day.unread() > 0 {
            count("files_unread", day.unread())
        } else if day.missing() > 0 {
            count("folders_missing", day.missing())
        } else if day.failed && day.copies.is_empty() {
            t("day_failed").to_string()
        } else {
            return None;
        };
        Some(t_with(
            "day_note",
            &[("day", &date::day(date, self.now.date())), ("what", &what)],
        ))
    }
}
