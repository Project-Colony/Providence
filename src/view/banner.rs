//! The banner: are the files safe, the program's name, and "copy now".

use super::pieces::{self, LINK, Weight, words};
use crate::NAME;
use crate::app::home::{HomeMessage, Panel};
use crate::app::{App, Message, Page};
use crate::engine::history::Task as Job;
use crate::engine::progress::Activity;
use crate::i18n::t;
use crate::ui::look::mix;
use crate::ui::shape::{self, SHIELD, Sign};
use crate::ui::{Look, Press};
use crate::wording::state::{self, Mood, Sentence};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, row, space, stack};
use iced::{Color, Element, Length, Padding, Size, Theme};

pub fn view<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    let sentence = sentence(app);
    let fill = pieces::mood_color(look, sentence.mood);
    let narrow = size.width < look.px(760.0);

    let shield = shield(
        look,
        sign(app, &sentence),
        fill,
        if narrow { 0.62 } else { 1.0 },
    );
    let title = words(
        look,
        sentence.title.clone(),
        if narrow { 20 } else { 28 },
        Weight::Bold,
        look.on(fill),
    );
    let second = words(
        look,
        sentence.second.clone(),
        if narrow { 13 } else { 15 },
        Weight::Plain,
        look.quiet_on(fill),
    );
    let texts = column![title, second].spacing(look.gap(7.0));
    let has_facts = app.status().is_some() && matches!(app.page, Page::Home);
    let message = has_facts.then(|| HomeMessage::Panel(Panel::Proof).into());
    let open = app.home.panel == Panel::Proof && !app.preferences_open;
    let texts = facts_button(look, texts, fill, open, message);

    let top = if narrow {
        column![
            row![space().width(Length::Fill), name(app, look, fill)].push(action(app, look, fill)),
            row![shield, texts]
                .spacing(look.gap(14.0) - LINK.left)
                .align_y(Vertical::Center),
        ]
        .spacing(look.gap(4.0))
        .padding(Padding {
            top: look.gap(8.0),
            right: look.gap(12.0),
            bottom: look.gap(14.0),
            left: look.gap(18.0),
        })
    } else {
        let corner = column![name(app, look, fill)]
            .push(action(app, look, fill))
            .spacing(look.gap(1.0))
            .align_x(Horizontal::Right);
        column![
            row![
                shield,
                container(texts)
                    .padding(Padding::ZERO.top(look.gap(1.7) - LINK.top))
                    .width(Length::Fill),
                container(corner).padding(Padding::ZERO.top(look.gap(12.8) - LINK.top)),
            ]
            .spacing(look.gap(22.0) - LINK.left)
        ]
        .padding(Padding {
            top: look.gap(30.0),
            right: look.gap(34.0) - LINK.right,
            bottom: look.gap(18.0),
            left: look.gap(28.0),
        })
    };

    let banner = container(top)
        .width(Length::Fill)
        .style(move |_theme: &Theme| container::background(fill));
    match progress(app) {
        Some(part) => stack![banner, progress_line(look, fill, part)].into(),
        None => banner.into(),
    }
}

/// The sentence for whatever the window is about.
fn sentence(app: &App) -> Sentence {
    let calm = |title: &str, second: &str| Sentence {
        mood: Mood::Waiting,
        title: t(title).to_string(),
        second: t(second).to_string(),
    };
    match (&app.page, &app.status) {
        (_, None) => calm("state_reading", "state_reading_what"),
        (_, Some(Err(failure))) => {
            let explanation = crate::wording::explain(failure);
            Sentence {
                mood: Mood::Danger,
                title: t("state_unreadable").to_string(),
                second: format!("{} {}", explanation.what, explanation.todo),
            }
        }
        (Page::Setup(setup), _) if setup.adding => calm("setup_more", "setup_more_what"),
        (Page::Setup(_), _) => calm("setup_first", "setup_first_what"),
        (Page::Home, Some(Ok(_))) if app.home.asked.is_some() && !is_running(app) => Sentence {
            mood: Mood::Working,
            title: t("running_starts").to_string(),
            second: t("running_starts_what").to_string(),
        },
        (Page::Home, Some(Ok(status))) => state::sentence(status, &app.activity, &app.now),
    }
}

fn is_running(app: &App) -> bool {
    matches!(app.activity, Activity::Running(_))
}

fn sign(app: &App, sentence: &Sentence) -> Sign {
    if matches!(app.page, Page::Setup(_)) {
        return Sign::Plus;
    }
    match sentence.mood {
        Mood::Safe => Sign::Tick,
        Mood::Working => Sign::Arrow,
        Mood::Waiting => Sign::Pause,
        Mood::Warning => Sign::Mark,
        Mood::Danger => Sign::Cross,
    }
}

fn shield<'a>(look: &Look, sign: Sign, fill: Color, scale: f32) -> Element<'a, Message> {
    let ink = look.on(fill);
    Press::new(space(), move |frame, _| {
        shape::shield(frame, sign, ink, fill)
    })
    .width(SHIELD.width * look.zoom() * scale)
    .height(SHIELD.height * look.zoom() * scale)
    .into()
}

/// The two sentences open the facts they are made from.
fn facts_button<'a>(
    look: &Look,
    texts: impl Into<Element<'a, Message>>,
    fill: Color,
    open: bool,
    message: Option<Message>,
) -> Press<'a, Message> {
    let look = *look;
    Press::new(texts, move |frame, status| {
        let radius = 8.0 * look.zoom();
        let strength = if open { 0.16 } else { 0.12 * status.hover };
        if strength > 0.0 {
            let tint = Color {
                a: strength,
                ..look.on(fill)
            };
            shape::rounded(frame, radius, tint);
        }
        if status.focused {
            shape::rim(frame, radius, look.on(fill), 2.0);
        }
    })
    .on_press_maybe(message)
    .padding(LINK)
}

/// The program's name opens and closes Preferences. A plate behind it says
/// that the page is open.
fn name<'a>(app: &App, look: &Look, fill: Color) -> Press<'a, Message> {
    let open = app.preferences_open;
    let look = *look;
    let plate = mix(fill, look.on(fill), 0.92);
    let color = if open {
        look.text_in(fill, plate)
    } else {
        look.on(fill)
    };
    Press::new(
        words(&look, NAME, 17, Weight::Bold, color),
        move |frame, status| {
            let radius = 8.0 * look.zoom();
            if open {
                shape::rounded(frame, radius, plate);
            } else if status.hover > 0.0 {
                let tint = Color {
                    a: 0.18 * status.hover,
                    ..look.on(fill)
                };
                shape::rounded(frame, radius, tint);
            }
            if status.focused {
                shape::rim(frame, radius, look.on(if open { plate } else { fill }), 2.0);
            }
        },
    )
    .on_press(Message::TogglePreferences)
    .padding(LINK)
}

/// "Copy now", or "stop" while something is under way.
fn action<'a>(app: &App, look: &Look, fill: Color) -> Option<Press<'a, Message>> {
    let color = look.quiet_on(fill);
    let link = |key, message| Some(pieces::link(look, t(key), 14, color, message));
    if let Page::Setup(setup) = &app.page {
        let message = super::setup::give_up();
        return setup
            .adding
            .then(|| link("cancel", Some(message)))
            .flatten();
    }
    if matches!(app.status, Some(Err(_))) {
        return link("try_again", Some(Message::Again));
    }
    let status = app.status()?;
    if is_running(app) {
        link("stop", Some(HomeMessage::Stop.into()))
    } else if app.home.asked.is_some() {
        link("copy_now", None)
    } else {
        let ready = !status.destinations.is_empty();
        link("copy_now", ready.then(|| HomeMessage::CopyNow.into()))
    }
}

/// How far the copy under way has come. The checks do not say.
fn progress(app: &App) -> Option<f32> {
    match &app.activity {
        Activity::Running(Some(running)) if running.task == Job::Copy => Some(running.amount.part),
        _ => None,
    }
}

/// The lower edge of the banner fills from left to right.
fn progress_line<'a>(look: &Look, fill: Color, part: f32) -> Element<'a, Message> {
    let ink = look.on(fill);
    let height = 5.0 * look.zoom();
    let line = Press::new(space(), move |frame, _| {
        let size = frame.size();
        frame.fill_rectangle(iced::Point::ORIGIN, size, Color { a: 0.25, ..ink });
        let done = Size::new(size.width * part.clamp(0.0, 1.0), size.height);
        frame.fill_rectangle(iced::Point::ORIGIN, done, ink);
    })
    .width(Length::Fill)
    .height(height);
    container(line)
        .width(Length::Fill)
        .align_bottom(Length::Fill)
        .into()
}
