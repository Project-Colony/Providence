//! The recovery sheet: everything it takes to get the files back without this
//! computer and without Providence.

use super::pieces::{self, Weight, words};
use crate::app::home::{HomeMessage, Panel};
use crate::app::sheet::{Copied, Print, SheetMessage, SheetView};
use crate::app::{App, Message};
use crate::engine::Failure;
use crate::engine::sheet::Sheet;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::wording::explain;
use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Column, column, container, row, scrollable};
use iced::{Color, Element, Length, Padding};

/// The sheet of a destination that is already in use.
pub fn panel<'a>(app: &'a App, look: &Look) -> Element<'a, Message> {
    let heading = look.text_in(look.heading, look.ground);
    let name = app
        .sheet
        .as_ref()
        .map_or("", |view| view.destination.name.as_str());
    let title = row![
        words(
            look,
            t_with("sheet_panel", &[("name", name)]),
            19,
            Weight::Bold,
            heading
        )
        .width(Length::Fill),
        pieces::button_on(
            look,
            t("back"),
            Some(HomeMessage::Panel(Panel::Sheet).into()),
            look.ground
        ),
    ]
    .align_y(Vertical::Center);
    let sheet = app.sheet.as_ref().map(|view| match &view.sheet {
        Some(Err(failure)) => lost(look, view, failure),
        _ => body(app, look, view),
    });
    let content = column![title]
        .push(sheet)
        .spacing(look.gap(16.0))
        .padding(Padding {
            top: look.gap(24.0),
            right: look.gap(60.0),
            bottom: look.gap(24.0),
            left: look.gap(60.0),
        });
    pieces::page(
        look,
        scrollable(content)
            .height(Length::Fill)
            .style(pieces::scroll_style(look)),
    )
}

/// The sheet itself, with what can be done with it on its right.
pub fn body<'a>(app: &'a App, look: &Look, view: &'a SheetView) -> Element<'a, Message> {
    let Some(sheet) = view.ready() else {
        return row![
            pieces::dots(look, look.safe, app.now.second()),
            words(
                look,
                t("sheet_reads"),
                13,
                Weight::Plain,
                look.text_in(look.muted, look.ground)
            ),
        ]
        .spacing(look.gap(14.0))
        .align_y(Vertical::Center)
        .into();
    };
    pieces::paper(look, paper(look, view, sheet))
        .width(Length::Fill)
        .into()
}

fn paper<'a>(look: &Look, view: &'a SheetView, sheet: &'a Sheet) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.surface);
    let muted = look.text_in(look.muted, look.surface);
    let label = |key: &str| words(look, t(key), 11, Weight::Plain, muted);
    let password = if view.shown {
        sheet.password.reveal().to_string()
    } else {
        // As many dots as letters, in the same groups.
        let hide = |c: char| if c == '-' { '-' } else { '•' };
        sheet.password.reveal().chars().map(hide).collect()
    };

    let steps = (1..).zip(&sheet.steps).map(|(number, step)| {
        let what = words(
            look,
            format!("{number}. {}", step.what),
            12,
            Weight::Plain,
            color,
        );
        let command = step.command.as_ref().map(|command| code(look, command));
        column![what].push(command).spacing(look.gap(4.0)).into()
    });
    column![
        words(look, t("sheet_intro"), 13, Weight::Plain, color),
        column![
            label("sheet_password"),
            words(look, password, 20, Weight::Bold, color).wrapping(Wrapping::WordOrGlyph),
        ]
        .spacing(look.gap(2.0)),
        buttons(look, view),
        column![
            label("sheet_address"),
            words(look, sheet.address.as_str(), 13, Weight::Plain, color)
                .wrapping(Wrapping::WordOrGlyph),
        ]
        .spacing(look.gap(2.0)),
        Column::with_children(steps).spacing(look.gap(8.0)),
    ]
    .spacing(look.gap(14.0))
    .into()
}

fn buttons<'a>(look: &Look, view: &SheetView) -> Element<'a, Message> {
    let button = |label: &str, message: Option<SheetMessage>| {
        pieces::button_on(look, label, message.map(Message::from), look.surface)
    };
    let show = if view.shown {
        "sheet_hide"
    } else {
        "sheet_show"
    };
    let copy = match view.copied {
        Copied::Now => ("sheet_copied", None),
        Copied::No | Copied::Failed => ("sheet_copy", Some(SheetMessage::Copy)),
    };
    let print = match view.print {
        Print::Sending => ("sheet_printing", None),
        _ => ("sheet_print", Some(SheetMessage::Print)),
    };
    let said = |text: String, color: Color| {
        words(
            look,
            text,
            12,
            Weight::Plain,
            look.text_in(color, look.surface),
        )
    };
    let result = match (&view.print, view.copied) {
        (Print::Failed(failure), _) => {
            let detail = explain(failure).detail.unwrap_or_default();
            Some(said(
                t_with("sheet_print_failed", &[("detail", &detail)]),
                look.error,
            ))
        }
        (_, Copied::Failed) => Some(said(t("sheet_copy_failed").to_string(), look.error)),
        (Print::Sent, _) => Some(said(t("sheet_printed").to_string(), look.safe)),
        _ => None,
    };
    let line = row![
        button(t(show), Some(SheetMessage::Show)),
        button(t(print.0), print.1),
        button(t(copy.0), copy.1),
    ]
    .spacing(look.gap(8.0))
    .wrap()
    .vertical_spacing(look.gap(8.0));
    column![line].push(result).spacing(look.gap(8.0)).into()
}

/// A command to type, which can be taken by hand from the screen.
pub fn code<'a>(look: &Look, command: &str) -> Element<'a, Message> {
    let look = *look;
    container(
        words(
            &look,
            command,
            12,
            Weight::Plain,
            look.text_in(look.heading, look.ground),
        )
        .wrapping(Wrapping::WordOrGlyph),
    )
    .padding(Padding::from([look.gap(5.0), look.gap(10.0)]))
    .style(move |_theme: &iced::Theme| iced::widget::container::Style {
        background: Some(look.ground.into()),
        border: iced::border::rounded(6.0 * look.zoom()),
        ..iced::widget::container::Style::default()
    })
    .into()
}

/// The keyring has no password for these copies any more. The one on paper
/// gives it back.
fn lost<'a>(look: &Look, view: &'a SheetView, failure: &Failure) -> Element<'a, Message> {
    let explanation = explain(failure);
    let ready = !view.typed.trim().is_empty();
    let message = ready.then(|| SheetMessage::GiveBack.into());
    let field = pieces::field(look, t("sheet_typed"), &view.typed, |text| {
        SheetMessage::Typed(text).into()
    })
    .on_submit_maybe(message.clone())
    .width(look.px(420.0));
    column![
        words(
            look,
            explanation.what,
            15,
            Weight::Bold,
            look.text_in(look.error, look.ground)
        ),
        words(
            look,
            explanation.todo,
            13,
            Weight::Plain,
            look.text_in(look.muted, look.ground)
        ),
        row![
            field,
            pieces::button_on(look, t("sheet_give_back"), message, look.ground)
        ]
        .spacing(look.gap(8.0))
        .align_y(Vertical::Center),
    ]
    .spacing(look.gap(12.0))
    .into()
}
