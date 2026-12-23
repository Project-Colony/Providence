//! The parts several screens share: texts, buttons, fields, the notice.

use crate::app::day::DayMessage;
use crate::app::{Message, Notice};
use crate::i18n::t;
use crate::ui::fit::measure;
use crate::ui::look::mix;
use crate::ui::{Look, Press, shape};
use crate::wording::state::Mood;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{
    Column, Text, column, container, row, scrollable, space, text, text_input, tooltip,
};
use iced::{Background, Color, Element, Length, Padding, Theme, border};

/// The two weights of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Plain,
    Bold,
}

pub fn words<'a>(
    look: &Look,
    content: impl Into<String>,
    size: u16,
    weight: Weight,
    color: Color,
) -> Text<'a> {
    text(content.into())
        .size(look.typo.sz(size))
        .font(match weight {
            Weight::Plain => look.typo.regular,
            Weight::Bold => look.typo.bold,
        })
        .color(color)
}

/// The strongest button of a screen, a full pill.
pub fn main_button<'a>(
    look: &Look,
    label: impl Into<String>,
    message: Option<Message>,
) -> Press<'a, Message> {
    let look = *look;
    let enabled = message.is_some();
    let fill = if enabled {
        look.ink
    } else {
        mix(look.ground, look.ink, 0.12)
    };
    let color = if enabled { look.on(fill) } else { look.muted };
    Press::new(
        words(&look, label, 16, Weight::Bold, color).align_x(Horizontal::Center),
        move |frame, status| {
            let radius = frame.height() / 2.0;
            // Lighter under the pointer: the colour is already the darkest.
            let lift = 0.14 * status.hover - if status.pressed { 0.14 } else { 0.0 };
            shape::rounded(frame, radius, mix(fill, look.safe, lift.max(0.0)));
            if status.focused {
                shape::inner_ring(frame, radius, 4.0, look.on(fill));
            }
        },
    )
    .on_press_maybe(message)
    .height(look.px(52.0))
    .padding(Padding::from([0.0, look.px(18.0)]))
}

/// Any other button: a thin outline that fills under the pointer.
pub fn button_on<'a>(
    look: &Look,
    label: impl Into<String>,
    message: Option<Message>,
    background: Color,
) -> Press<'a, Message> {
    let look = *look;
    let enabled = message.is_some();
    let color = if enabled {
        look.text_in(look.heading, background)
    } else {
        mix(look.muted, background, 0.35)
    };
    Press::new(
        words(&look, label, 13, Weight::Plain, color),
        move |frame, status| {
            let radius = frame.height() / 2.0;
            let filled = 0.10 * status.hover + if status.pressed { 0.10 } else { 0.0 };
            shape::rounded(frame, radius, mix(background, look.ink, filled));
            let (edge, width) = if status.focused {
                (look.ring(background), 2.0)
            } else {
                (
                    mix(look.edge(background), look.ink, 0.4 * status.hover),
                    1.0,
                )
            };
            shape::rim(frame, radius, edge, width);
        },
    )
    .on_press_maybe(message)
    .height(look.px(32.0))
    .padding(Padding::from([0.0, look.px(14.0)]))
}

/// Words that can be pressed. A line under them comes with the pointer.
pub fn link<'a>(
    look: &Look,
    label: impl Into<String>,
    size: u16,
    color: Color,
    message: Option<Message>,
) -> Press<'a, Message> {
    link_with_line(look, label, size, color, message, 0.0)
}

/// [`link`], whose line is there at rest too, as strong as `rest`: among other
/// words nothing else says that it can be pressed.
pub fn link_with_line<'a>(
    look: &Look,
    label: impl Into<String>,
    size: u16,
    color: Color,
    message: Option<Message>,
    rest: f32,
) -> Press<'a, Message> {
    let look = *look;
    Press::new(
        words(&look, label, size, Weight::Plain, color),
        move |frame, status| {
            let radius = 6.0 * look.zoom();
            let shade = 0.16 * status.hover + if status.pressed { 0.10 } else { 0.0 };
            if shade > 0.0 {
                shape::rounded(frame, radius, Color { a: shade, ..color });
            }
            shape::underline(frame, LINK, color, status.hover.max(rest));
            if status.focused {
                shape::rim(frame, radius, color, 2.0);
            }
        },
    )
    .on_press_maybe(message)
    .padding(LINK)
}

/// A [`link`] that stays pressed: a plate in its colour says that it is on.
pub fn toggle<'a>(
    look: &Look,
    label: impl Into<String>,
    size: u16,
    color: Color,
    background: Color,
    message: Message,
    is_on: bool,
) -> Press<'a, Message> {
    let look = *look;
    let ink = if is_on { look.on(color) } else { color };
    Press::new(
        words(&look, label, size, Weight::Plain, ink),
        move |frame, status| {
            let radius = 6.0 * look.zoom();
            if is_on {
                shape::rounded(frame, radius, mix(color, look.ink, 0.15 * status.hover));
            } else if status.hover > 0.0 {
                shape::rounded(frame, radius, mix(background, color, 0.16 * status.hover));
            }
            let around = Padding {
                bottom: 1.0,
                ..LINK
            };
            shape::underline(frame, around, ink, if is_on { 0.0 } else { 0.6 });
            if status.focused {
                let around = if is_on { color } else { background };
                shape::rim(frame, radius, look.ring(around), 2.0);
            }
        },
    )
    .on_press(message)
    .padding(LINK)
}

/// `control`, with a word that appears under it when the pointer rests there.
pub fn with_tip<'a>(
    look: &Look,
    control: impl Into<Element<'a, Message>>,
    text: String,
) -> Element<'a, Message> {
    let fill = look.ink;
    let zoom = look.zoom();
    let tip = container(words(look, text, 11, Weight::Plain, look.on(fill)))
        .padding(Padding::from([look.gap(6.0), look.gap(10.0)]))
        .max_width(look.px(320.0))
        .style(move |_theme: &Theme| container::Style {
            background: Some(fill.into()),
            border: border::rounded(6.0 * zoom),
            ..container::Style::default()
        });
    tooltip(control, tip, tooltip::Position::Bottom)
        .gap(6)
        .delay(std::time::Duration::from_millis(500))
        .into()
}

/// The empty space around a link, for its background and its ring.
pub const LINK: Padding = Padding {
    top: 4.0,
    right: 8.0,
    bottom: 4.0,
    left: 8.0,
};

pub fn field<'a>(
    look: &Look,
    placeholder: &str,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
) -> text_input::TextInput<'a, Message> {
    let look = *look;
    text_input(placeholder, value)
        .on_input(on_input)
        .size(look.typo.sz(13))
        .font(look.typo.regular)
        .padding(Padding::from([look.px(8.0), look.px(12.0)]))
        .style(move |_theme, status| {
            let focused = matches!(status, text_input::Status::Focused { .. });
            let hovered = matches!(status, text_input::Status::Hovered);
            text_input::Style {
                background: look.surface.into(),
                border: border::rounded(8.0 * look.zoom())
                    .color(if focused {
                        look.ring(look.surface)
                    } else if hovered {
                        mix(look.line, look.ink, 0.4)
                    } else {
                        look.line
                    })
                    .width(if focused { 2 } else { 1 }),
                icon: look.muted,
                placeholder: look.muted,
                value: look.text_in(look.heading, look.surface),
                selection: mix(look.surface, look.safe, 0.4),
            }
        })
}

/// A white sheet with round corners.
pub fn paper<'a>(
    look: &Look,
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    let look = *look;
    container(content)
        .padding(look.gap(20.0))
        .style(move |_theme: &Theme| container::Style {
            background: Some(look.surface.into()),
            border: border::rounded(10.0 * look.zoom())
                .color(look.line)
                .width(1),
            ..container::Style::default()
        })
}

/// The colour a mood has on the banner and on a notice.
pub fn mood_color(look: &Look, mood: Mood) -> Color {
    match mood {
        Mood::Safe | Mood::Working => look.safe,
        Mood::Waiting => look.calm,
        Mood::Warning => look.warning,
        Mood::Danger => look.error,
    }
}

/// How high a [`notice`] is, in this much room.
pub fn notice_height(look: &Look, notice: &Notice, room: f32) -> f32 {
    let width = |key: &str| {
        let text = measure(t(key), look.typo.regular, look.typo.sz(12), f32::INFINITY);
        text.width + LINK.left + LINK.right + look.gap(14.0)
    };
    let copy = notice
        .detail
        .as_ref()
        .map_or(0.0, |_| width("copy_details"));
    let undo = if notice.left_out.is_empty() {
        0.0
    } else {
        width("take_in_again")
    };
    let room = room - look.gap(36.0) - copy - undo - width("close");
    let what = measure(&notice.what, look.typo.bold, look.typo.sz(13), room);
    let todo = notice.todo.as_ref().map_or(0.0, |todo| {
        look.gap(3.0) + measure(todo, look.typo.regular, look.typo.sz(12), room).height
    });
    look.gap(24.0) + what.height + todo
}

/// A word to the user with its way out, in this much room.
pub fn notice<'a>(look: &Look, notice: &'a Notice, room: f32) -> Element<'a, Message> {
    let fill = match notice.mood {
        // A confirmation is not an alarm: the ink, not the green of a banner.
        Mood::Safe => look.ink,
        mood => mood_color(look, mood),
    };
    let color = look.on(fill);
    let (size, zoom) = (look.typo.sz(13), look.zoom());
    let mut lines: Column<'a, Message> =
        column![words(look, notice.what.as_str(), 13, Weight::Bold, color).size(size)]
            .spacing(look.gap(3.0));
    if let Some(todo) = &notice.todo {
        lines = lines.push(words(look, todo.as_str(), 12, Weight::Plain, color));
    }
    let copy = notice.detail.as_ref().map(|detail| {
        link(
            look,
            t("copy_details"),
            12,
            color,
            Some(Message::CopyText(detail.clone())),
        )
    });
    let undo = (!notice.left_out.is_empty()).then(|| {
        let undo = DayMessage::TakeIn(notice.left_out.clone()).into();
        link_with_line(look, t("take_in_again"), 12, color, Some(undo), 0.6)
    });
    let close = link(look, t("close"), 12, color, Some(Message::DismissNotice));
    // Texts that wrap would leave no room for the words on their right.
    let longest = [Some(&notice.what), notice.todo.as_ref()]
        .into_iter()
        .flatten()
        .map(|text| measure(text, look.typo.bold, size, f32::INFINITY).width)
        .fold(0.0, f32::max);
    let width = if longest > look.px(500.0) {
        Length::Fill
    } else {
        Length::Shrink
    };
    container(
        row![container(lines).width(width)]
            .push(copy)
            .push(undo)
            .push(close)
            .spacing(look.gap(14.0))
            .align_y(Vertical::Center),
    )
    .padding(Padding::from([look.gap(12.0), look.gap(18.0)]))
    .max_width(room.min(look.px(900.0)))
    .style(move |_theme: &Theme| container::Style {
        background: Some(fill.into()),
        border: border::rounded(12.0 * zoom),
        shadow: iced::Shadow {
            color: Color {
                a: 0.25,
                ..Color::BLACK
            },
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        ..container::Style::default()
    })
    .into()
}

pub fn scroll_style(
    look: &Look,
) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style + use<> {
    scroll_style_on(look, look.ground)
}

/// [`scroll_style`], over another colour.
pub fn scroll_style_on(
    look: &Look,
    background: Color,
) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style + use<> {
    let look = *look;
    move |theme, status| {
        let mut style = scrollable::default(theme, status);
        let busy = !matches!(status, scrollable::Status::Active { .. });
        let thumb = Background::Color(mix(background, look.ink, if busy { 0.45 } else { 0.25 }));
        for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
            rail.background = None;
            rail.scroller.background = thumb;
        }
        style
    }
}

/// A choice between a few words, one of them chosen.
pub fn choice<'a>(
    look: &Look,
    label: &str,
    chosen: bool,
    message: Message,
    background: Color,
) -> Press<'a, Message> {
    let look = *look;
    let color = if chosen {
        look.on(look.safe)
    } else {
        look.text_in(look.heading, background)
    };
    Press::new(
        words(&look, label, 13, Weight::Plain, color),
        move |frame, status| {
            let radius = 8.0 * look.zoom();
            let base = if chosen { look.safe } else { background };
            shape::rounded(frame, radius, mix(base, look.ink, 0.08 * status.hover));
            let edge = if chosen {
                look.safe
            } else {
                look.edge(background)
            };
            if status.focused {
                shape::rim(frame, radius, look.ring(base), 2.0);
            } else {
                shape::rim(frame, radius, edge, 1.0);
            }
        },
    )
    .on_press(message)
    .height(look.px(32.0))
    .padding(Padding::from([0.0, look.px(12.0)]))
}

/// From 0 to 3, one step a second. Always 0 when the user asked for less motion.
pub fn beat(second: i8) -> usize {
    if colony_ui::effects_enabled() {
        usize::from(second.unsigned_abs() % 4)
    } else {
        0
    }
}

/// A setting that is on or off: `key` is its name, and `<key>_what` what it
/// does. The one of colony-ui writes the second line too pale to be read.
pub fn switch<'a>(look: &Look, key: &str, on: bool, message: Message) -> Press<'a, Message> {
    let look = *look;
    let color = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let (width, height) = (look.px(34.0), look.px(18.0));
    let fill = if on { look.safe } else { look.muted };
    let knob = Press::new(space(), move |frame, _| {
        let radius = frame.height() / 2.0;
        shape::rounded(frame, radius, fill);
        let x = if on { frame.width() - radius } else { radius };
        shape::disc(
            frame,
            iced::Point::new(x, radius),
            radius * 0.7,
            look.on(fill),
        );
    })
    .width(width)
    .height(height);
    let texts = column![
        words(&look, t(key), 13, Weight::Plain, color),
        words(&look, t(&format!("{key}_what")), 11, Weight::Plain, muted),
    ]
    .spacing(look.px(2.0))
    .width(Length::Fill);
    Press::new(
        row![texts, knob]
            .spacing(look.gap(10.0))
            .align_y(Vertical::Center),
        move |frame, status| {
            let radius = 6.0 * look.zoom();
            let shade = 0.08 * status.hover + if status.pressed { 0.08 } else { 0.0 };
            shape::rounded(frame, radius, mix(look.ground, look.ink, shade));
            if status.focused {
                shape::rim(frame, radius, look.ring(look.ground), 2.0);
            }
        },
    )
    .on_press(message)
    .width(Length::Fill)
    .padding(Padding::from([look.px(6.0), look.px(4.0)]))
}

/// The four dots of work whose end nobody knows. They change place with the
/// seconds, and stand still when the user asked for less motion.
pub fn dots<'a>(look: &Look, color: Color, second: i8) -> Element<'a, Message> {
    let step = beat(second);
    Press::new(space(), move |frame, _| shape::dots(frame, color, step))
        .width(look.px(44.0))
        .height(look.px(7.0))
        .into()
}

/// A fact on a sheet of paper: what it is about, what is known, and the numbers
/// that go with it.
pub fn fact<'a>(
    look: &Look,
    label: &str,
    value: impl Into<String>,
    note: Option<String>,
    warns: bool,
) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.surface);
    let note_color = if warns {
        look.text_in(look.warning, look.surface)
    } else {
        muted
    };
    let weight = if warns { Weight::Bold } else { Weight::Plain };
    column![
        words(look, label, 11, Weight::Plain, muted),
        words(
            look,
            value,
            13,
            Weight::Plain,
            look.text_in(look.heading, look.surface)
        ),
    ]
    .push(note.map(|note| words(look, note, 11, weight, note_color)))
    .spacing(look.gap(2.0))
    .into()
}

/// A page in the colour of the ground, over the whole room it is given.
pub fn page<'a>(look: &Look, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let ground = look.ground;
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_theme: &Theme| container::background(ground))
        .into()
}
