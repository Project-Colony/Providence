//! Making room on a disk: what goes, in the place of the folders, the button that says
//! yes, and the line of the banner until the work is done.

use super::day;
use super::pieces::{self, Weight, words};
use super::rescue::{Under, link, option};
use crate::app::cleaning::{Cleaning, CleaningMessage, Room};
use crate::app::home::{HomeMessage, Panel};
use crate::app::{App, Message};
use crate::engine::cleaning::{Agreed, Obstacle};
use crate::engine::settings::Destination;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::wording::amount::{count, number, size as size_of};
use crate::wording::{about, date, explain_here, obstacle};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, row};
use iced::{Color, Element, Length};
use jiff::Timestamp;

/// `De la place sur Jeux`.
pub fn title(app: &App, cleaning: &Cleaning) -> String {
    let settings = app.settings();
    let disk = settings.and_then(|settings| settings.destination(&cleaning.destination));
    t_with(
        "cleaning_title",
        &[("name", disk.map_or("", |one| &one.name))],
    )
}

/// The rule, and what it means here.
pub fn text<'a>(app: &App, look: &Look, cleaning: &Cleaning) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    if !cleaning.is_ready() {
        return row![
            pieces::dots(look, look.safe, app.now.second()),
            words(look, t("cleaning_reads"), 13, Weight::Plain, muted),
        ]
        .spacing(look.gap(14.0))
        .align_y(Vertical::Center)
        .into();
    }
    let what = match cleaning.going.as_slice() {
        [] => t("cleaning_nothing_goes").to_string(),
        [alone] => t_with("cleaning_goes_one", &[("day", &date_of(app, alone.time))]),
        [first, .., last] => t_with(
            "cleaning_goes_many",
            &[
                ("from", &date_of(app, first.time)),
                ("to", &date_of(app, last.time)),
            ],
        ),
    };
    column![
        words(look, what, 13, Weight::Bold, color),
        words(look, t("cleaning_rule"), 13, Weight::Plain, color),
        words(look, t("cleaning_rule_keeps"), 13, Weight::Plain, muted),
    ]
    .spacing(look.gap(7.0))
    .into()
}

fn date_of(app: &App, at: Timestamp) -> String {
    let date = at.to_zoned_datetime(app.now.time_zone().clone()).date();
    date::day(date, app.now.date())
}

/// The button, and when.
pub fn button<'a>(look: &Look, cleaning: &Cleaning, width: Length) -> Under<'a> {
    let muted = look.text_in(look.muted, look.ground);
    let plain = |text: String, color: Color| {
        words(look, text, 12, Weight::Plain, color).align_x(Horizontal::Center)
    };
    let copies = cleaning.going.len() as u64;
    let never = link(
        look,
        t("cleaning_never").to_string(),
        CleaningMessage::GiveUp.into(),
    );
    let (is_possible, room) = match &cleaning.room {
        _ if !cleaning.is_ready() => (false, None),
        Room::Asking => (false, Some(plain(t("cleaning_weighs").to_string(), muted))),
        Room::Known(0) if copies == 0 => (false, Some(plain(t("cleaning_no_room").into(), muted))),
        Room::Known(bytes) => {
            // A week leaves the time to change one's mind.
            let (key, color) = if cleaning.at_once {
                ("cleaning_gives_at_once", look.warning)
            } else {
                ("cleaning_gives", look.safe)
            };
            let color = look.text_in(color, look.ground);
            let text = t_with(key, &[("size", &size_of(*bytes))]);
            (true, Some(plain(text, color)))
        }
        Room::Unknown(failure) => {
            let color = look.text_in(look.error, look.ground);
            (false, Some(plain(explain_here(failure).what, color)))
        }
    };
    let label = match copies {
        0 => t("cleaning_leftovers").to_string(),
        copies => count("cleaning_go", copies),
    };
    let button = pieces::main_button(
        look,
        label,
        is_possible.then(|| CleaningMessage::Agree.into()),
    )
    .width(width);
    let choice = |key: &str, at_once: bool| {
        let message = CleaningMessage::AtOnce(at_once).into();
        let choice = option(
            look,
            t(key).to_string(),
            cleaning.at_once == at_once,
            message,
        );
        pieces::with_tip(look, choice, t(&format!("{key}_what")).to_string())
    };
    let when = is_possible.then(|| {
        row![
            choice("cleaning_later", false),
            choice("cleaning_at_once", true),
        ]
        .wrap()
    });
    let below = column![]
        .push(room)
        .push(when)
        .push(never)
        .spacing(look.gap(2.0));
    (button.into(), below)
}

/// Copies are to go from several disks. Each has a line of its own among the facts.
pub fn agreed_in<'a>(app: &App, look: &Look, places: usize, ink: Color) -> Element<'a, Message> {
    let what = t_with("cleaning_places", &[("n", &places.to_string())]);
    let see = (app.home.panel == Panel::None).then(|| {
        let open = HomeMessage::Panel(Panel::Proof).into();
        pieces::link_with_line(look, t("cleaning_see"), 13, ink, Some(open), 0.6)
    });
    row![words(look, what, 13, Weight::Plain, ink)]
        .push(see)
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center)
        .wrap()
        .into()
}

/// The line under the axis: a click keeps a day.
pub fn hint<'a>(app: &App, look: &Look, cleaning: &Cleaning) -> Option<Element<'a, Message>> {
    let color = look.text_in(look.muted, look.surface);
    let key = match cleaning.going.as_slice() {
        [] if app.kept_days().is_empty() => return None,
        [] => "cleaning_hint_none",
        _ => "cleaning_hint",
    };
    let hint = words(look, t(key), 13, Weight::Plain, color);
    // At the height of the line about a day.
    Some(container(hint).padding(day::TIGHT.left(0.0)).into())
}

/// What was agreed for a disk, and what can still be done about it: on the banner, or in
/// the block of the disk when there are several.
pub fn agreed<'a>(
    app: &App,
    look: &Look,
    destination: &Destination,
    agreed: &Agreed,
    title: &str,
    ink: Color,
) -> Element<'a, Message> {
    let id = &destination.id;
    let mut going = app.still_to_go(id, agreed);
    let gone = agreed.copies.len() - going.len();
    let is_over = going.is_empty() && gone > 0;
    going.retain(|one| !app.is_kept(one.made));
    let copies = count("copies", going.len() as u64);
    // The pass checks the copies itself.
    let held = app.obstacle(id).filter(|one| *one != Obstacle::CheckIsOld);
    let when = agreed.due.to_zoned_datetime(app.now.time_zone().clone());
    let size = size_of(agreed.bytes);
    let what = if held.is_some() {
        t_with("cleaning_held", &[("copies", &copies)])
    } else if is_over {
        t("cleaning_goes_on").to_string()
    } else if gone > 0 {
        t_with(
            &format!("cleaning_begun_{}", if gone == 1 { "one" } else { "many" }),
            &[("gone", &number(gone as u64)), ("copies", &copies)],
        )
    } else if agreed.due <= app.now.timestamp() {
        t_with("cleaning_soon", &[("copies", &copies), ("size", &size)])
    } else {
        let day = date::on_day(when.date(), app.now.date());
        let vars = [("copies", copies.as_str()), ("size", &size), ("when", &day)];
        t_with("cleaning_agreed", &vars)
    };
    let button = |key: &str, message: Message| {
        pieces::link_with_line(look, t(key), 13, ink, Some(message), 0.6)
    };
    let why = held.map(|held| {
        let open = HomeMessage::Panel(Panel::Proof).into();
        pieces::with_tip(
            look,
            button("cleaning_why", open),
            obstacle(held).to_string(),
        )
    });
    let is_waiting = held.is_none() && agreed.due > app.now.timestamp();
    let hurry =
        is_waiting.then(|| button("cleaning_hurry", CleaningMessage::Hurry(id.clone()).into()));
    // Once they are all gone, the room they took is all there is left to take.
    let withdraw =
        (!is_over).then(|| button("cancel", CleaningMessage::Withdraw(id.clone()).into()));
    row![words(look, about(title, &what), 13, Weight::Plain, ink)]
        .push(why.filter(|_| app.home.panel == Panel::None))
        .push(withdraw)
        .push(hurry)
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center)
        .wrap()
        .into()
}
