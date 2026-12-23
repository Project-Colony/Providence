//! One symbol for each disk that receives the copies, with its state in a sign
//! and in words. They stand under "copy now".

use super::pieces::{self, Weight, words};
use crate::app::copies::CopiesMessage;
use crate::app::home::{HomeMessage, Panel};
use crate::app::{App, Message, Page};
use crate::engine::due::State;
use crate::engine::history::Task as Job;
use crate::engine::progress::Activity;
use crate::engine::status::DestinationStatus;
use crate::i18n::{t, t_with};
use crate::ui::fit::{fit, measure};
use crate::ui::shape::{self, Sign};
use crate::ui::{Look, Press};
use crate::wording::about;
use crate::wording::state::{lower_first, summary};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Column, row, space};
use iced::{Color, Element, Padding, Size};

/// The size of the drawing.
const SYMBOL: Size = Size::new(24.0, 16.0);
/// The height of a symbol with its words.
const HEIGHT: f32 = 22.0;
const TEXT: u16 = 12;
const PAD: f32 = 6.0;
const GAP: f32 = 6.0;

/// The sign and the key of the word for the state of a destination.
pub fn state(app: &App, one: &DestinationStatus) -> (Sign, &'static str) {
    let id = &one.destination.id;
    if let Activity::Running(Some(running)) = &app.activity
        && running.destination == *id
    {
        return match running.task {
            Some(Job::Copy) => (Sign::Arrow, "word_copying"),
            Some(Job::Cleaning) => (Sign::Glass, "word_cleaning"),
            Some(Job::RestoreTest | Job::ReadCheck) => (Sign::Glass, "word_checking"),
            None => (Sign::Glass, "word_listing"),
        };
    }
    match one.verdict.state {
        State::UpToDate if one.needs_attention() => (Sign::Mark, "word_look"),
        State::UpToDate => (Sign::Tick, "word_up_to_date"),
        State::Waiting => (Sign::Pause, "word_waiting"),
        State::Late => (Sign::Mark, "word_late"),
        State::Failed => (Sign::Cross, "word_failed"),
    }
}

/// The symbols in `room`, and the plus that adds a disk. `None` before there is
/// a disk to show. Disks whose words do not fit side by side take two lines.
pub fn view<'a>(app: &App, look: &Look, fill: Color, room: f32) -> Option<Column<'a, Message>> {
    let status = app.status().filter(|_| matches!(app.page, Page::Home))?;
    let all = &status.destinations;
    if all.is_empty() {
        return None;
    }
    let room = room - look.px(HEIGHT) - look.gap(4.0);
    let taken: f32 = all
        .iter()
        .map(|one| label(app, look, one, f32::INFINITY).width + around(look) + look.gap(4.0))
        .sum();
    let in_line = if taken <= room {
        all.len()
    } else {
        all.len().div_ceil(2)
    };
    let share = room / in_line as f32 - around(look) - look.gap(4.0);
    let lines = all.chunks(in_line).enumerate().map(|(index, disks)| {
        let symbols = disks
            .iter()
            .map(|one| symbol(app, look, fill, one, share, all.len() == 1));
        let is_last = (index + 1) * in_line >= all.len();
        row(symbols)
            .push(is_last.then(|| plus(look, fill)))
            .spacing(look.gap(4.0))
            // The end of the plus stands under the end of the words above it.
            .padding(Padding::ZERO.right(look.px(2.3)))
            .align_y(Vertical::Center)
            .into()
    });
    Some(Column::with_children(lines).align_x(Horizontal::Right))
}

/// What a symbol takes besides its words.
fn around(look: &Look) -> f32 {
    look.px(SYMBOL.width + 2.0 * PAD + GAP)
}

/// The words of a symbol, and how wide they are.
struct Label {
    name: String,
    word: String,
    width: f32,
}

/// The name of a disk and its state in `room`. The name is shortened first. With
/// no room even for that the word goes: the sign says the state, and the pointer
/// the rest.
fn label(app: &App, look: &Look, one: &DestinationStatus, room: f32) -> Label {
    let (font, size) = (look.typo.regular, look.typo.sz(TEXT));
    let width = |text: &str| measure(text, font, size, f32::INFINITY).width;
    let name = one.destination.name.as_str();
    let word = about("", &lower_first(t(state(app, one).1)));
    let word_width = width(&word);
    if width(name) + word_width <= room {
        return Label {
            width: width(name) + word_width,
            name: name.to_string(),
            word,
        };
    }
    let least = look.px(30.0);
    let (word, left) = if room - word_width >= least {
        (word, room - word_width)
    } else {
        (String::new(), room.max(least))
    };
    Label {
        name: fit(name, font, size, left, 1),
        word,
        width: room,
    }
}

fn symbol<'a>(
    app: &App,
    look: &Look,
    fill: Color,
    one: &DestinationStatus,
    room: f32,
    is_alone: bool,
) -> Element<'a, Message> {
    let id = &one.destination.id;
    let sign = state(app, one).0;
    let name = one.destination.name.as_str();
    let label = label(app, look, one, room);

    let only = app.home.only.as_ref();
    let is_chosen = only == Some(id);
    let ink = look.on(fill);
    let color = if only.is_some() && !is_chosen {
        look.quiet_on(fill)
    } else {
        ink
    };
    let scale = look.px(1.0);
    let drawn = Press::new(space(), move |frame, _| {
        shape::drive(frame, SYMBOL, sign, color);
    })
    .width(look.px(SYMBOL.width))
    .height(look.px(SYMBOL.height));
    let message = if is_alone {
        HomeMessage::Panel(Panel::Proof)
    } else {
        HomeMessage::Only(id.clone())
    };
    let control = Press::new(
        row![
            drawn,
            space().width(GAP * scale),
            words(look, label.name, TEXT, Weight::Plain, color),
            words(look, label.word, TEXT, Weight::Plain, look.quiet_on(fill)),
        ]
        .align_y(Vertical::Center),
        move |frame, status| {
            let radius = frame.height() / 2.0;
            let strength = if is_chosen { 0.26 } else { 0.16 * status.hover };
            shape::rounded(frame, radius, Color { a: strength, ..ink });
            if status.focused {
                shape::rim(frame, radius, ink, 2.0);
            }
        },
    )
    .on_press(message.into())
    .height(look.px(HEIGHT))
    .padding(Padding::from([0.0, PAD * scale]));

    let mut tip = summary(one, &app.now);
    if !is_alone {
        let what = if is_chosen { "disk_all" } else { "disk_only" };
        tip = format!("{tip}\n{}", t_with(what, &[("name", name)]));
    }
    pieces::with_tip(look, control, tip)
}

fn plus<'a>(look: &Look, fill: Color) -> Element<'a, Message> {
    let ink = look.on(fill);
    let control = Press::new(space(), move |frame, status| {
        let radius = frame.height() / 2.0;
        let strength = 0.16 * status.hover;
        shape::rounded(frame, radius, Color { a: strength, ..ink });
        shape::plus(frame, ink);
        if status.focused {
            shape::rim(frame, radius, ink, 2.0);
        }
    })
    .on_press(CopiesMessage::AddDestination.into())
    .width(look.px(HEIGHT))
    .height(look.px(HEIGHT));
    pieces::with_tip(look, control, t("destination_add").to_string())
}
