//! What the window shows, as functions of [`App`].

mod banner;
pub mod folders;
mod left_out;
mod past;
mod pieces;
mod preferences;
mod proof;
mod setup;
mod sheet;

#[cfg(test)]
pub(crate) use preferences::COPIES;

use crate::app::home::Panel;
use crate::app::{App, Message, Page};
use crate::ui::Look;
use crate::ui::unfold::Unfold;
use iced::widget::{column, container, responsive, scrollable, stack};
use iced::{Element, Length, Size};

pub fn window(app: &App) -> Element<'_, Message> {
    responsive(move |size| {
        // Read once per frame: the theme, both text-size preferences, and
        // OpenDyslexic while the dyslexia font is on.
        let look = Look::current(size);
        let content = column![banner::view(app, &look, size), body(app, &look, size)];
        let notice = app
            .notice
            .as_ref()
            .map(|notice| pieces::notice(&look, notice));
        stack![content].push(notice).into()
    })
    .into()
}

fn body<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    if app.preferences_open {
        return Unfold::new(preferences::page(app, look)).into();
    }
    if let Page::Setup(setup) = &app.page {
        return setup::view(app, setup, look, size);
    }
    match app.home.panel {
        Panel::None => home(app, look),
        Panel::Proof => Unfold::new(proof::view(app, look)).into(),
        Panel::LeftOut => Unfold::new(left_out::view(app, look)).into(),
        Panel::Sheet => Unfold::new(sheet::panel(app, look)).into(),
    }
}

/// The folders over the timeline. When the window is too small for both, the
/// two scroll together.
fn home<'a>(app: &'a App, look: &Look) -> Element<'a, Message> {
    let look = *look;
    responsive(move |size| {
        let folders_need = folders::height(app, &look, size);
        let strip_needs = past::height(&look);
        // The labels leave some room below them, which a banner of two lines
        // may take before anything has to scroll.
        let missing = folders_need + strip_needs - size.height;
        let strip_needs = strip_needs - missing.clamp(0.0, look.gap(24.0));
        let spare = (-missing).max(0.0);
        // Rows of folders are worth more than tall bars.
        let extra = (spare * 0.4).min(look.gap(160.0));
        let strip = strip_needs + extra;
        let folders = (size.height - strip).max(folders_need);

        let content = column![
            container(folders::view(app, &look, size)).height(folders),
            container(past::view(app, &look, folders::side(&look, size), extra)).height(strip),
        ];
        if folders + strip <= size.height + 0.5 {
            content.into()
        } else {
            scrollable(content)
                .height(Length::Fill)
                .style(pieces::scroll_style(&look))
                .into()
        }
    })
    .into()
}
