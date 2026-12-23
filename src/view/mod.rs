//! What the window shows, as functions of [`App`].

mod banner;
mod cleaning;
mod day;
mod disks;
pub mod folders;
mod left_out;
mod outside;
mod past;
mod pieces;
pub mod practice;
mod preferences;
mod proof;
mod question;
mod rescue;
mod search;
mod server;
mod setup;
mod sheet;
mod trace;

pub(crate) use preferences::COPIES;

use crate::app::home::{HomeMessage, Panel};
use crate::app::rescue::Rescue;
use crate::app::{App, Message, Notice, Page};
use crate::ui::Look;
use crate::ui::still::Still;
use crate::ui::unfold::Unfold;
use iced::alignment::Vertical;
use iced::widget::{column, container, mouse_area, responsive, scrollable, space, stack};
use iced::{Element, Length, Padding, Size, Theme};

pub fn window(app: &App) -> Element<'_, Message> {
    responsive(move |size| {
        // Read once per frame: the theme, both text-size preferences, and
        // OpenDyslexic while the dyslexia font is on.
        let look = Look::current(size);
        let is_main = !app.preferences_open
            && !matches!(app.page, Page::Setup(_))
            && app.home.panel == Panel::None
            && !matches!(app.home.rescue, Rescue::Asking(_));
        let notice = app.notice.as_ref().filter(|_| !is_main);
        let body = with_notice(&look, notice, size.width, body(app, &look, size));
        // In the colour of the banner, or a pale line shows where it goes on.
        let fill = banner::fill(app, &look);
        container(column![banner::view(app, &look, size), body])
            .style(move |_theme: &Theme| container::background(fill))
            .into()
    })
    .into()
}

/// A page with a word to the user. What must be read pushes the page down and hides
/// nothing. A confirmation, which leaves on its own, must not move what is under
/// the pointer: it lies over the bottom for a few seconds.
fn with_notice<'a>(
    look: &Look,
    notice: Option<&'a Notice>,
    width: f32,
    page: Element<'a, Message>,
) -> Element<'a, Message> {
    let bar = notice.map(|notice| {
        let bar = pieces::notice(look, notice, width - look.gap(32.0));
        container(bar)
            .padding(look.gap(12.0))
            .center_x(Length::Fill)
    });
    let stays = notice.is_some_and(|notice| notice.until.is_none());
    // Always the same shape, or the page would forget how far it was scrolled.
    let (above, over) = if stays { (bar, None) } else { (None, bar) };
    let above = container(column![].push(above));
    let over = over.map(|bar| bar.height(Length::Fill).align_y(Vertical::Bottom));
    column![above, stack![page].push(over)].into()
}

fn body<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    if app.preferences_open {
        return Unfold::new(preferences::page(app, look, size)).into();
    }
    if let Page::Setup(setup) = &app.page {
        return setup::view(app, setup, look, size);
    }
    let side = folders::side(look, size);
    if let Rescue::Asking(prepared) = &app.home.rescue {
        return Unfold::new(question::page(app, prepared, look, size)).into();
    }
    match app.home.panel {
        // The same shape as under the open banner, so that the timeline and the
        // cards stay as they are when it opens and closes.
        Panel::None => stack![container(home(app, look, app.notice.as_ref()))].into(),
        // The banner grows over the rest, which stays in sight below it. A
        // click there closes it.
        Panel::Proof => {
            let close = HomeMessage::Panel(Panel::Proof).into();
            let below = mouse_area(space().width(Length::Fill).height(Length::Fill));
            let banner = Unfold::new(proof::view(app, look, size));
            // A point lower: where both begin, the pale one would show as a line
            // through the edge of the other.
            let under = container(home(app, look, None)).padding(Padding::ZERO.top(1.0));
            stack![Still::new(under), column![banner, below.on_press(close)]].into()
        }
        Panel::Look => match &app.home.trace {
            Some(trace) => Unfold::new(trace::page(app, look, trace, side)).into(),
            None => home(app, look, None),
        },
        Panel::Practice => Unfold::new(practice::panel(app, look, side)).into(),
        Panel::Outside => Unfold::new(outside::page(app, look, size)).into(),
        Panel::Sheet => Unfold::new(sheet::panel(app, look, side)).into(),
    }
}

/// The folders over the timeline. A notice stands over the bars, where nothing is,
/// or above everything when there is no room for it there.
fn home<'a>(app: &'a App, look: &Look, notice: Option<&'a Notice>) -> Element<'a, Message> {
    let look = *look;
    responsive(move |size| {
        let side = folders::side(&look, size);
        let spot = notice.and_then(|notice| {
            let room = past::room_for_notice(app, &look, side, size.width, notice);
            room.filter(|_| height_of_days(app, &look, size).is_some())
        });
        let above = notice.filter(|_| spot.is_none());
        let main = folders_and_days(app, &look, notice.zip(spot));
        with_notice(&look, above, size.width, main)
    })
    .into()
}

/// The height of the timeline under one row of folders, and how much of it the bars give
/// up. `None` when the window is too small for both.
fn height_of_days(app: &App, look: &Look, size: Size) -> Option<(f32, f32)> {
    let least = folders::least(app, look, size);
    let strip = past::height(look);
    let missing = (least + strip - size.height).max(0.0);
    // The labels leave some room below them, which a banner of two lines may take, and the
    // bars give up a little of their height for its third line, before anything has to
    // scroll.
    let (spare, bars) = (look.gap(24.0), look.gap(20.0));
    // An old version needs every line there is.
    let given = if app.home.trace.is_some() {
        spare.max(missing)
    } else {
        missing
    };
    (missing <= spare + bars + 0.5).then_some((strip - given, (given - spare).max(0.0)))
}

/// When the window is too small for both, the two scroll together.
fn folders_and_days<'a>(
    app: &'a App,
    look: &Look,
    notice: Option<(&'a Notice, (f32, f32))>,
) -> Element<'a, Message> {
    let look = *look;
    responsive(move |size| {
        let Some((strip, squeezed)) = height_of_days(app, &look, size) else {
            let strip = past::height(&look) - look.gap(24.0);
            let (plan, _) = folders::plan(app, &look, size, None);
            let content = column![
                folders::view(app, &look, size, plan),
                container(past::view(
                    app,
                    &look,
                    plan.side(),
                    (size.width, strip),
                    0.0,
                    None
                ))
                .height(strip),
            ];
            let scrolled = scrollable(content)
                .height(Length::Fill)
                .style(pieces::scroll_style(&look));
            // Whole rows of cards may leave a little room under the timeline.
            return container(scrolled)
                .height(Length::Fill)
                .style(move |_theme: &Theme| container::background(look.surface))
                .into();
        };

        // Rows of folders are worth more than tall bars, and tall bars more
        // than an empty floor.
        let (plan, height) = folders::plan(app, &look, size, Some(size.height - strip));
        let spare = (size.height - strip - height).max(0.0);
        let (extra, plan) = if app.home.trace.is_some() {
            (0.0, plan)
        } else {
            let extra = (spare * 0.75).min(look.gap(300.0));
            (extra, plan.with_spare(spare - extra))
        };
        // The two may meet between two pixels, and the colour of the banner would
        // show through.
        container(column![
            container(folders::view(app, &look, size, plan)).height(Length::Fill),
            container(past::view(
                app,
                &look,
                plan.side(),
                (size.width, strip + extra),
                extra - squeezed,
                notice
            ))
            .height(strip + extra),
        ])
        .style(move |_theme: &Theme| container::background(look.surface))
        .into()
    })
    .into()
}
