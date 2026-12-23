//! The question about files that are not the same today, before anything is put back
//! in place.

use super::folders;
use super::pieces::{self, Weight, words};
use super::trace::{self, moment};
use crate::app::put_back::{Comparison, PutBackMessage};
use crate::app::trace::Look as Peek;
use crate::app::{App, Message};
use crate::engine::put_back::{Choice, Conflict, Face, Kind, Prepared, can_replace};
use crate::i18n::t;
use crate::ui::Look;
use crate::ui::fit::fit;
use crate::wording::amount::{count, size as size_of};
use crate::wording::{about, explain_here};
use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Column, column, container, row, scrollable, space};
use iced::{Element, Length, Padding, Size};

const CHOICES: [(Choice, &str); 3] = [
    (Choice::KeepBoth, "put_keep_both"),
    (Choice::Replace, "put_replace"),
    (Choice::Skip, "put_skip"),
];

/// The space around the words of a file, and the room of the bar that scrolls.
const PAPER: f32 = 12.0;
const SCROLL: f32 = 14.0;

pub fn page<'a>(
    app: &'a App,
    prepared: &'a Prepared,
    look: &Look,
    size: Size,
) -> Element<'a, Message> {
    let narrow = folders::is_narrow(look, size);
    let side = folders::side(look, size);
    if let Some(one) = &app.home.comparison {
        return comparison(app, prepared, one, look, side);
    }
    let color = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let conflicts = &prepared.conflicts;
    let number = conflicts.len() as u64;
    let is_again = conflicts.iter().any(|one| one.is_asked_again);
    let title = count(if is_again { "put_ask_again" } else { "put_ask" }, number);
    let what = t(if can_replace() {
        "put_ask_what"
    } else {
        "put_ask_what_no_bin"
    });
    let heading = column![
        words(look, title, 19, Weight::Bold, color),
        words(look, what, 12, Weight::Plain, muted),
    ]
    .spacing(look.gap(4.0));

    let for_all = (number > 1).then(|| {
        let is_all = |choice| conflicts.iter().all(|one| one.choice == choice);
        let choices = choices(look, look.ground, is_all, |choice| {
            PutBackMessage::ChooseAll(choice).into()
        });
        row![
            words(look, t("put_for_all"), 13, Weight::Plain, color),
            choices
        ]
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center)
        .wrap()
    });
    let files = conflicts.iter().take(app.home.asked_files).enumerate();
    let beside = if narrow {
        0.0
    } else {
        folders::button_width(look) + look.gap(20.0)
    };
    let room = size.width - 2.0 * side - beside - look.gap(SCROLL + 2.0 * PAPER);
    let files = files.map(|(rank, one)| conflict(app, look, rank, one, room));
    let more = conflicts.len().saturating_sub(app.home.asked_files) as u64;
    let more = (more > 0).then(|| {
        let label = count("items_more", more);
        pieces::link(look, label, 12, color, Some(PutBackMessage::More.into()))
            .padding(folders::FLUSH)
    });
    let files = Column::with_children(files)
        .push(more)
        .spacing(look.gap(8.0))
        .padding(Padding::ZERO.right(look.gap(SCROLL)).bottom(look.gap(16.0)));
    // Without room for a few files between the title and the button, everything
    // scrolls together.
    let is_short = narrow && size.height < look.px(560.0);
    let files: Element<'a, Message> = if is_short {
        files.into()
    } else {
        scrollable(files)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(pieces::scroll_style(look))
            .into()
    };

    let width = if narrow {
        Length::Fill
    } else {
        Length::Fixed(folders::button_width(look))
    };
    let answer = pieces::main_button(look, t("put_go"), Some(PutBackMessage::Answer.into()));
    let give_up = Some(PutBackMessage::GiveUp.into());
    let give_up = pieces::link(look, t("put_nothing"), 12, muted, give_up);
    let answer =
        column![answer.width(width), container(give_up).center_x(width),].spacing(look.gap(6.5));
    let list = column![].push(for_all).push(files).spacing(look.gap(12.0));
    let body: Element<'a, Message> = if narrow {
        column![list, answer].spacing(look.gap(8.0)).into()
    } else {
        row![list, answer].spacing(look.gap(20.0)).into()
    };
    let page = column![heading, body]
        .spacing(look.gap(14.0))
        .padding(Padding {
            top: look.gap(24.0),
            right: side,
            bottom: if narrow { look.gap(12.0) } else { 0.0 },
            left: side,
        });
    if is_short {
        let page = scrollable(page).width(Length::Fill).height(Length::Fill);
        return pieces::page(look, page.style(pieces::scroll_style(look)));
    }
    pieces::page(look, page)
}

fn choices<'a>(
    look: &Look,
    background: iced::Color,
    is_on: impl Fn(Choice) -> bool,
    message: impl Fn(Choice) -> Message,
) -> Element<'a, Message> {
    let offered = CHOICES.into_iter();
    let offered = offered.filter(|(choice, _)| can_replace() || *choice != Choice::Replace);
    row(offered.map(|(choice, key)| {
        let pill = pieces::choice(look, t(key), is_on(choice), message(choice), background);
        pieces::with_tip(look, pill, t(&format!("{key}_what")).to_string())
    }))
    .spacing(look.gap(6.0))
    .into()
}

/// One file, its two versions, and what to do, in this much room.
fn conflict<'a>(
    app: &App,
    look: &Look,
    rank: usize,
    one: &Conflict,
    room: f32,
) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.surface);
    let muted = look.text_in(look.muted, look.surface);
    let (name, folder) = address(one);
    let font = look.typo;
    // Two versions that are files can be read.
    let compare = (one.old.kind == Kind::File && one.today.kind == Kind::File).then(|| {
        let message = PutBackMessage::Compare(rank).into();
        let link = pieces::link_with_line(look, t("put_compare"), 12, color, Some(message), 0.6);
        pieces::with_tip(look, link.padding(TIGHT), t("put_compare_what").to_string())
    });
    let left = room - look.px(90.0);
    let names = column![
        words(
            look,
            fit(&name, font.bold, font.sz(13), left, 1),
            13,
            Weight::Bold,
            color
        ),
        words(
            look,
            fit(&folder, font.regular, font.sz(11), left, 2),
            11,
            Weight::Plain,
            muted
        )
        .wrapping(Wrapping::WordOrGlyph),
    ]
    .spacing(look.gap(1.0))
    .width(Length::Fill);

    let version = |key: &str, face: Face| {
        column![
            words(look, t(key), 11, Weight::Plain, muted),
            words(look, facts(app, face), 11, Weight::Plain, color),
        ]
        .spacing(look.gap(1.0))
        .width(look.px(184.0))
    };
    let versions =
        row![version("put_old", one.old), version("put_today", one.today)].spacing(look.gap(8.0));
    let choices = choices(
        look,
        look.surface,
        |choice| one.choice == choice,
        |choice| PutBackMessage::Choose(rank, choice).into(),
    );
    let answer = row![versions, choices]
        .spacing(look.gap(8.0))
        .align_y(Vertical::Center)
        .wrap()
        .vertical_spacing(look.gap(8.0));
    let line = column![row![names].push(compare), answer].spacing(look.gap(6.0));
    pieces::paper(look, line)
        .padding(Padding::from([look.gap(9.0), look.gap(PAPER)]))
        .width(Length::Fill)
        .into()
}

/// A link on the line of a title.
const TIGHT: Padding = Padding {
    top: 0.0,
    ..pieces::LINK
};

/// The name of a file, and the folder it is in.
fn address(one: &Conflict) -> (String, String) {
    let name = one.place.file_name().unwrap_or_default().to_string_lossy();
    let folder = one
        .place
        .parent()
        .map(|folder| folder.display().to_string());
    (name.into_owned(), folder.unwrap_or_default())
}

/// `48 kB, 3 Dec. at 14:05`.
fn facts(app: &App, face: Face) -> String {
    let what = match face.kind {
        Kind::File => size_of(face.size),
        Kind::Folder => t("card_folder").to_string(),
        Kind::Link => t("card_link").to_string(),
    };
    let when = face.modified.map(|at| moment(app, at));
    let parts = [Some(what), when];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// What differs between the two versions of one file, with the same answers under it.
fn comparison<'a>(
    app: &'a App,
    prepared: &'a Prepared,
    comparison: &'a Comparison,
    look: &Look,
    side: f32,
) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let rank = comparison.rank;
    let Some(one) = prepared.conflicts.get(rank) else {
        return space().into();
    };
    let (name, folder) = address(one);
    let back = t(if prepared.conflicts.len() > 1 {
        "put_back_to_all"
    } else {
        "put_back_to_one"
    });
    let back = pieces::link(
        look,
        back,
        12,
        muted,
        Some(PutBackMessage::EndComparison.into()),
    );
    let old = about(t("put_old"), &facts(app, one.old));
    let today = about(t("put_today"), &facts(app, one.today));
    let heading = column![
        row![
            words(look, name, 19, Weight::Bold, color)
                .wrapping(Wrapping::WordOrGlyph)
                .width(Length::Fill),
            back.padding(Padding {
                right: 0.0,
                ..pieces::LINK
            }),
        ]
        .spacing(look.gap(12.0)),
        words(look, folder, 12, Weight::Plain, muted).wrapping(Wrapping::WordOrGlyph),
        row![
            words(look, old, 12, Weight::Plain, color),
            words(look, today, 12, Weight::Plain, color)
        ]
        .spacing(look.gap(24.0))
        .wrap()
        .vertical_spacing(look.gap(3.0)),
    ]
    .spacing(look.gap(3.0));
    let content: Element<'a, Message> = match &comparison.look {
        Peek::Ready(seen) => trace::content(look, seen),
        Peek::Loading => pieces::dots(look, look.safe, app.now.second()),
        Peek::Failed(failure) => {
            let again = Some(PutBackMessage::Compare(rank).into());
            column![
                words(look, explain_here(failure).what, 13, Weight::Plain, color),
                pieces::button_on(look, t("try_again"), again, look.ground),
            ]
            .spacing(look.gap(10.0))
            .into()
        }
    };
    let choices = choices(
        look,
        look.ground,
        |choice| one.choice == choice,
        |choice| PutBackMessage::Choose(rank, choice).into(),
    );
    let page = column![heading, container(content).height(Length::Fill), choices]
        .spacing(look.gap(12.0))
        .padding(Padding::from([look.gap(18.0), side]));
    pieces::page(look, page)
}
