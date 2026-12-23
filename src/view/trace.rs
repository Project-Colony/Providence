//! An old version of a file, next to the one of today, in the place of the folders.

use super::pieces::{self, LINK, Weight, words};
use crate::app::home::Panel;
use crate::app::trace::{
    Look as Peek, Seen, SeenContent, SeenPicture, Trace, TraceMessage, Versions,
};
use crate::app::{App, Message};
use crate::engine::files::Stamp;
use crate::engine::preview::{Line, Side, Today};
use crate::engine::repository::parent;
use crate::engine::versions::Version;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::ui::look::mix;
use crate::wording::amount::{count, size as size_of};
use crate::wording::state::last_name;
use crate::wording::{date, explain_here};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::text::Wrapping;
use iced::widget::{Column, column, container, image, row, scrollable};
use iced::{Color, ContentFit, Element, Length, Padding, Theme, border};
use jiff::Timestamp;

/// The folders around the file, and the file itself.
pub fn trail(app: &App, trace: &Trace) -> Vec<(String, String)> {
    let mut trail = parent(&trace.path).map_or_else(Vec::new, |folder| app.trail_to(folder));
    trail.push((last_name(&trace.path).to_string(), trace.path.clone()));
    trail
}

pub fn title(trace: &Trace, name: &str) -> String {
    match &trace.versions {
        Versions::Ready(versions) => {
            let number = count("trace_versions", versions.len() as u64);
            t_with("trace_title", &[("name", name), ("versions", &number)])
        }
        _ => name.to_string(),
    }
}

/// What the version under the handle looks like.
pub fn view<'a>(app: &'a App, look: &Look, trace: &'a Trace) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let waits = |key: &str| {
        row![
            pieces::dots(look, look.safe, app.now.second()),
            words(look, t(key), 13, Weight::Plain, muted),
        ]
        .spacing(look.gap(14.0))
        .align_y(Vertical::Center)
    };
    let failed = |failure| {
        let explanation = explain_here(failure);
        let again = Some(TraceMessage::Open.into());
        column![
            words(
                look,
                explanation.what,
                15,
                Weight::Bold,
                look.text_in(look.error, look.ground)
            ),
            words(look, explanation.todo, 13, Weight::Plain, muted),
            pieces::button_on(look, t("try_again"), again, look.ground),
        ]
        .spacing(look.gap(10.0))
    };
    let versions = match &trace.versions {
        Versions::Loading => return waits("trace_reads").into(),
        Versions::Failed(failure) => return failed(failure).into(),
        Versions::Ready(versions) => versions,
    };
    let copy = app.home.past.copy();
    let Some((rank, version)) = copy.and_then(|copy| trace.version_in(&copy.snapshot)) else {
        return words(look, t("trace_none"), 13, Weight::Plain, muted).into();
    };
    let is_large = app.home.panel == Panel::Look;
    let enlarge = || {
        let key = if is_large {
            "look_smaller"
        } else {
            "look_larger"
        };
        pieces::link(look, t(key), 12, muted, Some(TraceMessage::Enlarge.into())).padding(Padding {
            top: 0.0,
            right: 0.0,
            ..LINK
        })
    };
    let seen = trace.look(version);
    let has_content = matches!(seen, Some(Peek::Ready(seen)) if !matches!(seen.content, SeenContent::Unknown | SeenContent::Link(_)));
    let facts = words(
        look,
        facts(app, version, (rank, versions.len()), seen),
        12,
        Weight::Plain,
        look.text_in(look.heading, look.ground),
    );
    let facts = row![facts.width(Length::Fill)]
        .push(has_content.then(enlarge))
        .spacing(look.gap(10.0));
    let content: Element<'a, Message> = match seen {
        None | Some(Peek::Loading) => waits("trace_looks").into(),
        Some(Peek::Failed(failure)) => failed(failure).into(),
        Some(Peek::Ready(seen)) => content(look, seen),
    };
    column![facts, content].spacing(look.gap(8.0)).into()
}

/// [`view`] over the folders and the timeline.
pub fn page<'a>(app: &'a App, look: &Look, trace: &'a Trace, side: f32) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    let name = title(trace, last_name(&trace.path));
    let day = app.home.past.date();
    let day = day.map(|day| date::on_day(day, app.now.date()));
    let title = day.map_or(name.clone(), |when| {
        t_with("folders_inside", &[("name", &name), ("when", &when)])
    });
    let title = words(look, title, 19, Weight::Bold, color);
    pieces::page(
        look,
        column![title, view(app, look, trace)]
            .spacing(look.gap(12.0))
            .padding(Padding::from([look.gap(20.0), side])),
    )
}

/// `Version 2 of 3: 12 kB, 10 Dec. at 14:05. Today: the same.`
fn facts(app: &App, version: &Version, (rank, all): (usize, usize), seen: Option<&Peek>) -> String {
    let (number, all) = ((rank + 1).to_string(), all.to_string());
    let size = size_of(version.size);
    let mut facts = t_with(
        "trace_version",
        &[("n", &number), ("all", &all), ("size", &size)],
    );
    if let Some(at) = version.modified {
        facts = format!("{facts}, {}", moment(app, at));
    }
    let today = match seen {
        Some(Peek::Ready(seen)) => match seen.today {
            Today::Missing => t("today_missing").to_string(),
            Today::Same => t("today_same").to_string(),
            Today::Different(stamp) => different(app, stamp),
            Today::Unreadable => t("today_unreadable").to_string(),
        },
        _ => String::new(),
    };
    // A short month may end with a dot of its own.
    let facts = format!("{}. {today}", facts.trim_end_matches('.'));
    facts.replace("..", ".").trim_end().to_string()
}

fn different(app: &App, stamp: Stamp) -> String {
    let size = size_of(stamp.size);
    match stamp.modified {
        Some(at) => t_with(
            "today_different",
            &[("size", &size), ("when", &short_day(app, at))],
        ),
        None => t_with("today_different_size", &[("size", &size)]),
    }
}

fn short_day(app: &App, at: Timestamp) -> String {
    let day = at.to_zoned_datetime(app.now.time_zone().clone()).date();
    date::short(day, app.now.date())
}

/// `12 déc. à 14 h 05`.
pub fn moment(app: &App, at: Timestamp) -> String {
    let (day, time) = (short_day(app, at), date::clock(at, &app.now));
    t_with("moment", &[("day", &day), ("time", &time)])
}

/// The two versions next to each other.
pub fn content<'a>(look: &Look, seen: &'a Seen) -> Element<'a, Message> {
    let frame = |content: Element<'a, Message>, padding: Padding| {
        let look = *look;
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(padding)
            .style(move |_theme: &Theme| container::Style {
                background: Some(look.surface.into()),
                border: border::rounded(8.0 * look.zoom())
                    .color(look.edge(look.ground))
                    .width(1),
                ..container::Style::default()
            })
            .into()
    };
    match &seen.content {
        SeenContent::Text { lines, .. } if lines.is_empty() => {
            let muted = look.text_in(look.muted, look.ground);
            words(look, t("look_empty"), 13, Weight::Plain, muted).into()
        }
        SeenContent::Text { lines, is_cut } => {
            let text = text(look, lines, *is_cut);
            frame(text, Padding::from([look.gap(4.0), 1.0]))
        }
        SeenContent::Pictures { old, today } => {
            let today = today
                .as_ref()
                .map(|today| picture(look, today, "look_today"));
            let old = picture(look, old, "look_old");
            let both = row![old].push(today).spacing(look.gap(16.0));
            frame(both.into(), Padding::new(look.gap(8.0)))
        }
        SeenContent::Link(target) => {
            let muted = look.text_in(look.muted, look.ground);
            let what = t_with("look_link", &[("target", target)]);
            words(look, what, 13, Weight::Plain, muted).into()
        }
        SeenContent::Unknown => {
            let muted = look.text_in(look.muted, look.ground);
            words(look, t("look_unknown"), 13, Weight::Plain, muted).into()
        }
    }
}

/// The lines of a text, those that differ in the colours of a comparison.
fn text<'a>(look: &Look, lines: &'a [Line], is_cut: bool) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.surface);
    let has_changes = lines.iter().any(|line| line.side != Side::Both);
    let all = lines.iter().map(|line| {
        let (sign, color, fill) = match line.side {
            Side::Both => (" ", look.text_in(look.heading, look.surface), None),
            Side::Old => ("-", look.error, Some(look.error)),
            Side::Today => ("+", look.safe, Some(look.safe)),
            Side::Skipped(number) => {
                let what = count("look_skipped", number as u64);
                let what = words(look, what, 11, Weight::Plain, muted);
                return container(what)
                    .padding(Padding::from([look.gap(3.0), look.px(26.0)]))
                    .into();
            }
        };
        let fill = fill.map(|fill| mix(look.surface, fill, 0.12));
        let color = look.text_in(color, fill.unwrap_or(look.surface));
        let line = row![]
            .push(has_changes.then(|| {
                words(look, sign, 11, Weight::Bold, color)
                    .width(look.px(14.0))
                    .align_x(Horizontal::Center)
            }))
            .push(
                words(look, line.text.as_str(), 11, Weight::Plain, color)
                    .wrapping(Wrapping::WordOrGlyph)
                    .width(Length::Fill),
            )
            .spacing(look.gap(4.0));
        container(line)
            .width(Length::Fill)
            .padding(Padding::from([0.0, look.px(8.0)]))
            .style(move |_theme: &Theme| {
                fill.map_or_else(container::Style::default, container::background)
            })
            .into()
    });
    let legend = has_changes.then(|| {
        let part = |key: &str, color: Color| {
            let color = look.text_in(color, look.surface);
            words(look, t(key), 11, Weight::Plain, color)
        };
        container(
            row![
                part("look_only_old", look.error),
                part("look_only_today", look.safe)
            ]
            .spacing(look.gap(16.0)),
        )
        .padding(Padding::from([look.gap(2.0), look.px(10.0)]))
    });
    let cut = is_cut.then(|| {
        container(words(look, t("look_cut"), 11, Weight::Plain, muted))
            .padding(Padding::from([look.gap(4.0), look.px(10.0)]))
    });
    let lines = Column::with_children(all).push(cut);
    let lines = scrollable(lines)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(pieces::scroll_style_on(look, look.surface));
    column![].push(legend).push(lines).into()
}

/// A picture in the room there is, with its size in points under it.
fn picture<'a>(look: &Look, picture: &SeenPicture, key: &str) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.surface);
    let (width, height) = (picture.full.0.to_string(), picture.full.1.to_string());
    let what = t_with(key, &[("width", &width), ("height", &height)]);
    // A small icon stays as sharp as it is.
    let shown = image(picture.handle.clone())
        .content_fit(ContentFit::ScaleDown)
        .width(Length::Fill)
        .height(Length::Fill);
    column![
        shown,
        words(look, what, 11, Weight::Plain, muted)
            .width(Length::Fill)
            .align_x(Horizontal::Center),
    ]
    .spacing(look.gap(3.0))
    .into()
}
