//! The caches that restic leaves out, with their size, for the first run.

use super::pieces::{self, Weight, words};
use crate::app::Message;
use crate::engine::caches::SkippedCache;
use crate::i18n::t;
use crate::ui::Look;
use crate::ui::fit::fit;
use crate::wording::amount::{count, size as size_of};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Column, container, row};
use iced::{Element, Length};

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
            words(look, count("files", cache.files), 12, Weight::Plain, muted)
                .width(look.px(110.0))
                .align_x(Horizontal::Right),
            words(look, size_of(cache.bytes), 13, Weight::Bold, color)
                .width(look.px(60.0))
                .align_x(Horizontal::Right),
            pieces::link(
                look,
                t("open_folder"),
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
