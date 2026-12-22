//! The page that asks for the password on the recovery sheet.

use super::pieces::{self, Weight, words};
use crate::app::home::{HomeMessage, Panel};
use crate::app::practice::{PracticeMessage, PracticeView};
use crate::app::sheet::SheetMessage;
use crate::app::{App, Message};
use crate::engine::Failure;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::wording::explain_here;
use iced::alignment::Vertical;
use iced::widget::{column, container, row, scrollable, space};
use iced::{Element, Length, Padding};

/// The field the keyboard goes to when the page opens.
pub const FIELD: &str = "practice-field";

pub fn panel<'a>(app: &'a App, look: &Look, side: f32) -> Element<'a, Message> {
    let heading = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let Some(view) = &app.practice else {
        return pieces::page(look, space());
    };
    let name = app
        .settings()
        .and_then(|settings| settings.destination(&view.destination))
        .map_or("", |one| one.name.as_str());
    let title = row![
        words(
            look,
            t_with("practice_title", &[("name", name)]),
            19,
            Weight::Bold,
            heading
        )
        .width(Length::Fill),
        pieces::button_on(
            look,
            t("back"),
            Some(HomeMessage::Panel(Panel::Practice).into()),
            look.ground
        ),
    ]
    .spacing(look.gap(14.0))
    .align_y(Vertical::Center);

    let id = &view.destination;
    let lost = column![
        words(look, t("practice_lost"), 13, Weight::Bold, heading),
        words(look, t("practice_lost_what"), 13, Weight::Plain, muted),
        row![
            pieces::button_on(
                look,
                t("practice_show"),
                Some(SheetMessage::Load(id.clone()).into()),
                look.ground
            ),
            pieces::button_on(
                look,
                t("later"),
                Some(PracticeMessage::Later(id.clone()).into()),
                look.ground
            ),
        ]
        .spacing(look.gap(8.0))
        .wrap()
        .vertical_spacing(look.gap(8.0)),
    ]
    .spacing(look.gap(6.0));

    let content = column![
        title,
        container(words(look, t("practice_what"), 13, Weight::Plain, muted))
            .max_width(look.px(760.0)),
        question(app, look, view),
        container(lost).padding(Padding::ZERO.top(look.gap(10.0))),
    ]
    .spacing(look.gap(16.0))
    .padding(Padding {
        top: look.gap(24.0),
        right: side,
        bottom: look.gap(24.0),
        left: side,
    });
    pieces::page(
        look,
        scrollable(content)
            .height(Length::Fill)
            .style(pieces::scroll_style(look)),
    )
}

/// The field, its button, and what came out of the last try.
fn question<'a>(app: &App, look: &Look, view: &'a PracticeView) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let try_it = view.can_try().then(|| PracticeMessage::Try.into());
    let field = pieces::field(look, t("sheet_typed"), &view.typed, |text| {
        PracticeMessage::Typed(text).into()
    })
    .id(FIELD)
    .on_paste(|_| PracticeMessage::Pasted.into())
    .on_submit_maybe(try_it.clone())
    .width(look.px(420.0));
    let line = row![
        field,
        pieces::button_on(look, t("practice_try"), try_it, look.ground)
    ]
    .spacing(look.gap(8.0))
    .align_y(Vertical::Center)
    .wrap()
    .vertical_spacing(look.gap(8.0));

    let said: Option<Element<'a, Message>> = if view.trying.is_some() {
        Some(
            row![
                pieces::dots(look, look.safe, app.now.second()),
                words(look, t("practice_tries"), 13, Weight::Plain, muted),
            ]
            .spacing(look.gap(10.0))
            .align_y(Vertical::Center)
            .into(),
        )
    } else if view.pasted {
        let color = look.text_in(look.error, look.ground);
        Some(words(look, t("sheet_pasted"), 13, Weight::Plain, color).into())
    } else {
        view.problem.as_ref().map(|failure| {
            let explanation = explain_here(failure);
            let todo = match failure {
                Failure::WrongPassword => t("practice_wrong_todo").to_string(),
                _ => explanation.todo,
            };
            let color = look.text_in(look.error, look.ground);
            column![
                words(look, explanation.what, 13, Weight::Bold, color),
                words(look, todo, 13, Weight::Plain, muted),
            ]
            .spacing(look.gap(3.0))
            .into()
        })
    };
    column![line].push(said).spacing(look.gap(10.0)).into()
}
