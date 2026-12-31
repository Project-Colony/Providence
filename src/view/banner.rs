//! The banner: are the files safe, the program's name, and "copy now".

use super::pieces::{self, LINK, Weight, words};
use super::{cleaning, disks};
use crate::NAME;
use crate::app::copies::CopiesMessage;
use crate::app::home::{HomeMessage, Panel};
use crate::app::practice::PracticeMessage;
use crate::app::{App, Message, Page};
use crate::engine::history::Task as Job;
use crate::engine::progress::Activity;
use crate::engine::schedule::TimerState;
use crate::i18n::{t, t_with};
use crate::ui::look::mix;
use crate::ui::shape::{self, SHIELD, Sign};
use crate::ui::{Look, Press};
use crate::wording::state::{self, Mood, Sentence};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, row, space, stack};
use iced::{Color, Element, Length, Padding, Size, Theme};

/// The colour of the banner, for what grows out of it.
pub fn fill(app: &App, look: &Look) -> Color {
    pieces::mood_color(look, sentence(app).mood)
}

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
    let texts = if has_facts {
        let tip = t_with("facts_open", &[("key", "Ctrl+I")]);
        pieces::with_tip(look, texts, tip)
    } else {
        texts.into()
    };

    let action = action(app, look, fill, &sentence);
    let question = question(app, look, fill, sentence.mood);
    let top =
        if narrow {
            // A window as low as this keeps its room for the folders.
            let room = size.width - look.gap(30.0);
            let disks = (size.height >= look.px(360.0))
                .then(|| disks::view(app, look, fill, room))
                .flatten();
            column![
                // Two sizes on one line of writing.
                row![space().width(Length::Fill), name(app, look, fill)]
                    .push(action.map(|link| {
                        container(link).padding(Padding::ZERO.bottom(look.px(1.0)))
                    }))
                    .align_y(Vertical::Bottom),
                row![shield, texts]
                    .spacing(look.gap(14.0) - LINK.left)
                    .align_y(Vertical::Center),
            ]
            .push(disks)
            .spacing(look.gap(4.0))
            .padding(Padding {
                top: look.gap(8.0),
                right: look.gap(12.0),
                bottom: look.gap(12.0),
                left: look.gap(18.0),
            })
        } else {
            let corner = column![name(app, look, fill)]
                .push(action)
                .push(disks::view(app, look, fill, size.width * 0.42))
                .spacing(look.gap(1.0))
                .align_x(Horizontal::Right);
            // The symbols of the disks stand lower than the shield.
            let below = LOWER;
            column![
                row![
                    container(shield).padding(Padding::ZERO.bottom(look.gap(below))),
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
                bottom: look.gap(18.0 - below),
                left: look.gap(28.0),
            })
        };

    let banner = container(column![top].push(question))
        .width(Length::Fill)
        .style(move |_theme: &Theme| container::background(fill));
    match progress(app) {
        Some(progress) => stack![banner, progress_line(app, look, fill, progress)].into(),
        None => banner.into(),
    }
}

/// How far the corner on the right may reach under the shield.
const LOWER: f32 = 8.0;

/// A quiet line at the foot of the banner: copies that are about to go, or, from time to
/// time, the password on the paper. Nothing waits for the answer.
fn question<'a>(app: &App, look: &Look, fill: Color, mood: Mood) -> Option<Element<'a, Message>> {
    let is_free = matches!(app.page, Page::Home) && !app.preferences_open && !is_running(app);
    let shade = mix(fill, look.ink, 0.22);
    let ink = look.on(shade);
    let agreed: Vec<_> = app.status().filter(|_| is_free)?.agreed().collect();
    let line = match agreed.as_slice() {
        [] => practice(app, look, mood, ink)?,
        [(destination, agreed)] => {
            cleaning::agreed(app, look, destination, agreed, &destination.name, ink)
        }
        several => cleaning::agreed_in(app, look, several.len(), ink),
    };
    Some(
        container(line)
            .width(Length::Fill)
            .padding(Padding {
                top: look.gap(4.0),
                right: look.gap(18.0),
                bottom: look.gap(4.0),
                left: look.gap(28.0),
            })
            .style(move |_theme: &Theme| container::background(shade))
            .into(),
    )
}

fn practice<'a>(app: &App, look: &Look, mood: Mood, ink: Color) -> Option<Element<'a, Message>> {
    let is_free = matches!(mood, Mood::Safe | Mood::Warning) && app.home.panel == Panel::None;
    let destination = app.sheet_to_ask().filter(|_| is_free)?;
    let ask = t_with("practice_ask", &[("name", &destination.name)]);
    let link = |key: &str, message: PracticeMessage| {
        pieces::link_with_line(look, t(key), 13, ink, Some(message.into()), 0.6)
    };
    let id = &destination.id;
    let line = row![
        words(look, ask, 13, Weight::Plain, ink),
        link("practice_answer", PracticeMessage::Ask(id.clone())),
        link("later", PracticeMessage::Later(id.clone())),
    ];
    let line = line.spacing(look.gap(10.0)).align_y(Vertical::Center);
    Some(line.wrap().into())
}

/// The sentence for whatever the window is about.
fn sentence(app: &App) -> Sentence {
    let calm = |title: &str, second: &str| Sentence {
        mood: Mood::Waiting,
        title: t(title).to_string(),
        second: t(second).to_string(),
        repair: false,
    };
    match (&app.page, &app.status) {
        (_, None) => calm("state_reading", "state_reading_what"),
        (_, Some(Err(failure))) => {
            let explanation = crate::wording::explain(failure);
            Sentence {
                mood: Mood::Danger,
                title: t("state_unreadable").to_string(),
                second: format!("{} {}", explanation.what, explanation.todo),
                repair: false,
            }
        }
        (Page::Setup(setup), _) if setup.adding => calm("setup_more", "setup_more_what"),
        (Page::Setup(setup), _) if setup.has_copies => calm("setup_back", "setup_back_what"),
        (Page::Setup(_), Some(Ok(status))) if status.timer == TimerState::Unsupported => {
            calm("setup_first", "state_timer_none")
        }
        (Page::Setup(_), _) => calm("setup_first", "setup_first_what"),
        (Page::Home, Some(Ok(_))) if app.home.asked.is_some() && !is_running(app) => Sentence {
            mood: Mood::Working,
            title: t("running_starts").to_string(),
            second: t("running_starts_what").to_string(),
            repair: false,
        },
        (Page::Home, Some(Ok(status))) => {
            state::sentence(status, &app.activity, &|id| app.is_here(id), &app.now)
        }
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
        Mood::Working if progress(app) == Some(Progress::Unknown) => Sign::Glass,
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
        shape::underline(frame, LINK, look.on(fill), status.hover);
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
fn action<'a>(
    app: &App,
    look: &Look,
    fill: Color,
    sentence: &Sentence,
) -> Option<Element<'a, Message>> {
    let color = look.quiet_on(fill);
    let link = |key: &str, message| {
        let link = pieces::link(look, t(key), 14, color, message);
        Some(match key {
            "copy_now" => pieces::with_tip(look, link, "Ctrl+B".to_string()),
            "try_again" => pieces::with_tip(look, link, "F5".to_string()),
            _ => link.into(),
        })
    };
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
        // The sentence says that it starts.
        None
    } else if sentence.repair {
        link("repair", Some(CopiesMessage::Repair.into()))
    } else {
        let ready = !status.destinations.is_empty();
        link("copy_now", ready.then(|| HomeMessage::CopyNow.into()))
    }
}

/// How far the work under way has come. The checks do not say.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Progress {
    Known(f32),
    Unknown,
}

fn progress(app: &App) -> Option<Progress> {
    match &app.activity {
        Activity::Running(Some(running)) if running.task == Some(Job::Copy) => {
            Some(Progress::Known(running.amount.part))
        }
        Activity::Running(Some(_)) => Some(Progress::Unknown),
        _ => None,
    }
}

/// The lower edge of the banner fills from left to right. For work whose end
/// nobody knows, a piece of it walks, once a second.
fn progress_line<'a>(
    app: &App,
    look: &Look,
    fill: Color,
    progress: Progress,
) -> Element<'a, Message> {
    let ink = look.on(fill);
    let height = 5.0 * look.zoom();
    let (from, part) = match progress {
        Progress::Known(part) => (0.0, part.clamp(0.0, 1.0)),
        Progress::Unknown => (pieces::beat(app.now.second()) as f32 / 4.0, 0.25),
    };
    let line = Press::new(space(), move |frame, _| {
        let size = frame.size();
        frame.fill_rectangle(iced::Point::ORIGIN, size, Color { a: 0.25, ..ink });
        let at = iced::Point::new(size.width * from, 0.0);
        frame.fill_rectangle(at, Size::new(size.width * part, size.height), ink);
    })
    .width(Length::Fill)
    .height(height);
    container(line)
        .width(Length::Fill)
        .align_bottom(Length::Fill)
        .into()
}
