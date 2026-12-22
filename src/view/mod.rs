//! What the window shows, as functions of [`App`].

mod banner;
mod disks;
pub mod folders;
mod left_out;
mod outside;
mod past;
mod pieces;
pub mod practice;
mod preferences;
mod proof;
mod setup;
mod sheet;

pub(crate) use preferences::COPIES;

use crate::app::home::{HomeMessage, Panel};
use crate::app::{App, Message, Page};
use crate::ui::Look;
use crate::ui::still::Still;
use crate::ui::unfold::Unfold;
use iced::widget::{column, container, mouse_area, responsive, scrollable, space, stack};
use iced::{Element, Length, Padding, Size, Theme};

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
        // In the colour of the banner, or a pale line shows where it goes on.
        let fill = banner::fill(app, &look);
        container(column![banner::view(app, &look, size), body])
            .style(move |_theme: &Theme| container::background(fill))
            .into()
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
        // The same shape as under the open banner, so that the timeline and the
        // cards stay as they are when it opens and closes.
        Panel::None => stack![container(home(app, look))].into(),
        // The banner grows over the rest, which stays in sight below it. A
        // click there closes it.
        Panel::Proof => {
            let close = HomeMessage::Panel(Panel::Proof).into();
            let below = mouse_area(space().width(Length::Fill).height(Length::Fill));
            let banner = Unfold::new(proof::view(app, look, size));
            // A point lower: where both begin, the pale one would show as a line
            // through the edge of the other.
            let under = container(home(app, look)).padding(Padding::ZERO.top(1.0));
            stack![Still::new(under), column![banner, below.on_press(close)]].into()
        }
        Panel::Practice => Unfold::new(practice::panel(app, look, side)).into(),
        Panel::Outside => Unfold::new(outside::page(app, look, size)).into(),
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
            let scrolled = scrollable(content)
                .height(Length::Fill)
                .style(pieces::scroll_style(&look));
            // Whole rows of cards may leave a little room under the timeline.
            return container(scrolled)
                .height(Length::Fill)
                .style(move |_theme: &Theme| container::background(look.surface))
                .into();
        }

        // Rows of folders are worth more than tall bars, and tall bars more
        // than an empty floor.
        let (plan, height) = folders::plan(app, &look, size, Some(size.height - strip));
        let spare = (size.height - strip - height).max(0.0);
        let extra = (spare * 0.75).min(look.gap(300.0));
        let plan = plan.with_spare(spare - extra);
        // The two may meet between two pixels, and the colour of the banner would
        // show through.
        container(column![
            container(folders::view(app, &look, size, plan)).height(Length::Fill),
            container(past::view(app, &look, plan.side(), extra)).height(strip + extra),
        ])
        .style(move |_theme: &Theme| container::background(look.surface))
        .into()
    })
    .into()
}
