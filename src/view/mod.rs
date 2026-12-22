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
        let notice = app
            .notice
            .as_ref()
            .map(|notice| pieces::notice(&look, notice));
        // Under the banner, where it hides neither the timeline nor a button.
        let body = stack![body(app, &look, size)].push(notice);
        column![banner::view(app, &look, size), body].into()
    })
    .into()
}

fn body<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    if app.preferences_open {
        return Unfold::new(preferences::page(app, look, size)).into();
    }
    if let Page::Setup(setup) = &app.page {
        return setup::view(app, setup, look, size);
    }
    let side = folders::side(look, size);
    match app.home.panel {
        Panel::None => home(app, look),
        Panel::Proof => Unfold::new(proof::view(app, look, size)).into(),
        Panel::LeftOut => Unfold::new(left_out::view(app, look, side)).into(),
        Panel::Sheet => Unfold::new(sheet::panel(app, look, side)).into(),
    }
}

/// The folders over the timeline. When the window is too small for both, the
/// two scroll together.
fn home<'a>(app: &'a App, look: &Look) -> Element<'a, Message> {
    let look = *look;
    responsive(move |size| {
        let least = folders::least(app, &look, size);
        let strip = past::height(&look);
        // The labels leave some room below them, which a banner of two lines
        // may take before anything has to scroll.
        let missing = (least + strip - size.height).clamp(0.0, look.gap(24.0));
        let strip = strip - missing;
        if least + strip > size.height + 0.5 {
            let (plan, _) = folders::plan(app, &look, size, None);
            let content = column![
                folders::view(app, &look, size, plan),
                container(past::view(app, &look, plan.side(), 0.0)).height(strip),
            ];
            return scrollable(content)
                .height(Length::Fill)
                .style(pieces::scroll_style(&look))
                .into();
        }

        // Rows of folders are worth more than tall bars, and tall bars more
        // than an empty floor.
        let (plan, height) = folders::plan(app, &look, size, Some(size.height - strip));
        let spare = (size.height - strip - height).max(0.0);
        let extra = (spare * 0.75).min(look.gap(300.0));
        let plan = plan.with_spare(spare - extra);
        column![
            container(folders::view(app, &look, size, plan)).height(Length::Fill),
            container(past::view(app, &look, plan.side(), extra)).height(strip + extra),
        ]
        .into()
    })
    .into()
}
