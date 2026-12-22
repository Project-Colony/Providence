//! The caches that restic leaves out, with their size.

use super::pieces::{self, Weight, words};
use crate::app::copies::CopiesMessage;
use crate::app::home::{HomeMessage, Panel};
use crate::app::{App, Message};
use crate::engine::caches::SkippedCache;
use crate::i18n::t;
use crate::ui::Look;
use crate::ui::fit::fit;
use crate::ui::reach::Reach;
use crate::wording::amount::{count, size as size_of};
use colony_ui::widgets;
use iced::alignment::Vertical;
use iced::widget::{Column, column, container, row, scrollable};
use iced::{Element, Length, Padding};

pub fn view<'a>(app: &'a App, look: &Look) -> Element<'a, Message> {
    let heading = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let caches: Vec<_> = app.around.scan.caches.iter().collect();
    let skip = app.settings().is_some_and(|settings| settings.skip_caches);

    let title = row![
        words(look, t("left_out_title"), 19, Weight::Bold, heading).width(Length::Fill),
        pieces::button_on(
            look,
            t("back"),
            Some(HomeMessage::Panel(Panel::LeftOut).into()),
            look.ground
        ),
    ]
    .align_y(Vertical::Center);
    let toggle = Reach::new(
        widgets::functional_toggle(
            &look.typo,
            t("skip_caches"),
            t("skip_caches_what"),
            skip,
            CopiesMessage::SkipCaches(!skip).into(),
        ),
        look,
    );
    let content = column![
        title,
        words(look, t("left_out_what"), 13, Weight::Plain, muted),
        toggle,
        list(look, &caches),
    ]
    .spacing(look.gap(14.0))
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

/// The skipped folders, one line each, with a way to look at them.
pub fn list<'a>(look: &Look, caches: &[&SkippedCache]) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.surface);
    let muted = look.text_in(look.muted, look.surface);
    if caches.is_empty() {
        return words(look, t("left_out_none"), 13, Weight::Plain, muted).into();
    }
    let lines = caches.iter().map(|cache| {
        let path = cache.path.display().to_string();
        let path = fit(
            &path,
            look.typo.regular,
            look.typo.sz(13),
            look.px(560.0),
            2,
        );
        row![
            words(look, path, 13, Weight::Plain, color).width(Length::Fill),
            words(look, count("files", cache.files), 12, Weight::Plain, muted),
            words(look, size_of(cache.bytes), 13, Weight::Bold, color),
            pieces::link(
                look,
                t("look"),
                12,
                muted,
                Some(Message::ShowFile(cache.path.clone()))
            ),
        ]
        .spacing(look.gap(14.0))
        .align_y(Vertical::Center)
        .into()
    });
    container(pieces::paper(
        look,
        Column::with_children(lines).spacing(look.gap(4.0)),
    ))
    .width(Length::Fill)
    .into()
}
