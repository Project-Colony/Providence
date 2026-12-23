//! The search over all dates: the field in the place of the title, and the results
//! in the place of the folders.

use super::folders::{CardFace, FIRST_CARD, grid, more_card};
use super::pieces::{self, LINK, Weight, words};
use crate::app::copies::CopiesMessage;
use crate::app::search::{FIELD, Gap, Hit, Search, SearchMessage};
use crate::app::{App, Message};
use crate::engine::progress::Activity;
use crate::engine::repository::{NodeKind, parent};
use crate::i18n::{t, t_with};
use crate::ui::fit::{fit, measure};
use crate::ui::shape::{self, Card, Kind};
use crate::ui::{Look, Press};
use crate::wording::about;
use crate::wording::amount::count;
use crate::wording::date;
use crate::wording::state::last_name;
use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, row, space};
use iced::{Element, Length, Padding};
use jiff::Timestamp;

/// The room for the magnifier before the word.
const GLASS: f32 = 20.0;

/// The width of [`link`]. A narrow window has room for the sign alone.
pub fn link_width(look: &Look, narrow: bool) -> f32 {
    if narrow {
        return look.px(GLASS) + LINK.left;
    }
    let (font, size) = (look.typo.regular, look.typo.sz(13));
    let word = measure(t("search"), font, size, f32::INFINITY).width;
    word + look.px(GLASS) + LINK.left
}

/// The way in for the mouse. A keyboard only has to type.
pub fn link<'a>(app: &App, look: &Look, narrow: bool) -> Option<Element<'a, Message>> {
    let is_free = app.home.trace.is_none() && app.home.cleaning.is_none();
    app.home.past.copy().filter(|_| is_free)?;
    let look = *look;
    let color = look.text_in(look.muted, look.ground);
    // The word ends where the button below it does.
    let padding = Padding {
        left: LINK.left + look.px(GLASS),
        right: 0.0,
        ..LINK
    };
    let press = Press::new(
        words(
            &look,
            if narrow { " " } else { t("search") },
            13,
            Weight::Plain,
            color,
        ),
        move |frame, status| {
            let radius = 6.0 * look.zoom();
            if status.hover > 0.0 {
                let tint = iced::Color {
                    a: 0.16 * status.hover,
                    ..color
                };
                shape::rounded(frame, radius, tint);
            }
            // Alone, it stands where the button ends.
            let left = if narrow {
                frame.width() - look.px(6.0)
            } else {
                LINK.left + look.px(6.0)
            };
            let center = iced::Point::new(left, frame.height() / 2.0);
            shape::magnifier(frame, center, look.px(5.0), color);
            shape::underline(
                frame,
                padding,
                color,
                if narrow { 0.0 } else { status.hover },
            );
            if status.focused {
                shape::rim(frame, radius, color, 2.0);
            }
        },
    )
    .on_press(SearchMessage::Begin(String::new()).into())
    .width(if narrow {
        Length::Fixed(link_width(&look, narrow))
    } else {
        Length::Shrink
    })
    .padding(padding);
    Some(pieces::with_tip(&look, press, t("search_what").to_string()))
}

/// The field, and how much was found.
pub fn heading<'a>(app: &App, look: &Look, search: &'a Search, room: f32) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let field_width = look.px(330.0).min(room * 0.5);
    let field = pieces::field(look, t("search_hint"), &search.text, |text| {
        SearchMessage::Typed(text).into()
    })
    .id(FIELD)
    .on_submit(SearchMessage::Results.into())
    // The title above the folders has this height.
    .padding(Padding::from([look.px(5.0), look.px(12.0)]))
    .width(field_width);
    let found = search
        .answer
        .as_ref()
        .filter(|answer| !answer.results.is_empty());
    let found = found.filter(|_| app.settings().is_some_and(|settings| settings.search));
    let found = found.map(|answer| {
        let number = answer.results.len() as u64;
        let mut what = if answer.is_cut {
            t_with("search_found_cut", &[("n", &number.to_string())])
        } else {
            count("search_found", number)
        };
        if let Some(gaps) = in_short(app, &answer.gaps) {
            what = format!("{what}, {gaps}");
        }
        what
    });
    let can_prepare = found.is_some() && app.chosen_result().is_none() && room >= look.px(760.0);
    let prepare = can_prepare.then(|| prepare(app)).flatten();
    let prepare =
        prepare.map(|message| pieces::link(look, t("search_complete"), 12, muted, Some(message)));
    let close = SearchMessage::Close.into();
    let close = pieces::link(look, t("close"), 12, muted, Some(close));
    let close = close.padding(Padding { right: 0.0, ..LINK });
    // A card has the name of one folder only. The choice deserves the whole address, for
    // someone without a pointer too.
    let (font, size) = (look.typo.regular, look.typo.sz(12));
    let left = room - field_width - 2.0 * look.gap(12.0);
    let left = left - measure(t("close"), font, size, f32::INFINITY).width - LINK.left;
    let words = match app.chosen_result() {
        Some(hit) => {
            let path = fit(&hit.path, font, size, left, 2);
            let color = look.text_in(look.heading, look.ground);
            Some(words(look, path, 12, Weight::Plain, color).wrapping(Wrapping::WordOrGlyph))
        }
        None => found.map(|what| words(look, what, 12, Weight::Plain, muted)),
    };
    row![field]
        .push(container(words).width(Length::Fill))
        .push(prepare)
        .push(close)
        .spacing(look.gap(12.0))
        .align_y(Vertical::Center)
        .into()
}

/// `up to the copy of 3 December`, or `without Archives`: what these results leave out.
fn in_short(app: &App, gaps: &[Gap]) -> Option<String> {
    let missing: Vec<_> = gaps.iter().filter(|gap| gap.until.is_none()).collect();
    if !missing.is_empty() {
        let names: Vec<_> = missing.iter().map(|gap| gap.name.as_str()).collect();
        return Some(t_with("search_without", &[("name", &names.join(", "))]));
    }
    let until = gaps.iter().filter_map(|gap| gap.until).min()?;
    Some(t_with("search_until", &[("day", &day_of(app, until))]))
}

fn day_of(app: &App, at: Timestamp) -> String {
    let day = at.to_zoned_datetime(app.now.time_zone().clone()).date();
    date::day(day, app.now.date())
}

/// Asks for the lists that are missing, when their disk is there and nothing runs.
fn prepare(app: &App) -> Option<Message> {
    let is_free = !matches!(app.activity, Activity::Running(_)) && app.home.asked.is_none();
    (is_free && !app.gaps_here().is_empty()).then(|| SearchMessage::Prepare.into())
}

/// No name was found, in lists that leave copies out: which ones, and the way to
/// complete them.
fn unfinished<'a>(app: &App, look: &Look, text: &str, gaps: &[Gap]) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let say = |text: String| words(look, text, 13, Weight::Plain, muted);
    let mut lines = column![say(t_with("search_none_yet", &[("text", text)]))];
    for gap in gaps {
        let what = match gap.until {
            Some(until) => t_with("search_gap_until", &[("day", &day_of(app, until))]),
            None => t("search_gap_all").to_string(),
        };
        lines = lines.push(say(about(&gap.name, &what)));
    }
    let end = if app.gaps_here().is_empty() {
        Element::from(say(t("search_gap_away").to_string()))
    } else {
        pieces::button_on(look, t("search_complete"), prepare(app), look.ground).into()
    };
    lines.push(end).spacing(look.gap(10.0)).into()
}

/// The cards of the names that were found, or why there are none.
pub fn results<'a>(app: &App, look: &Look, search: &Search) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let say = |text: String| words(look, text, 13, Weight::Plain, muted);
    if app.settings().is_some_and(|settings| !settings.search) {
        let on = CopiesMessage::Search(true).into();
        let on = pieces::button_on(look, t("search_switch_on"), Some(on), look.ground);
        return column![say(t("search_is_off").to_string()), on]
            .spacing(look.gap(10.0))
            .into();
    }
    let Some(answer) = &search.answer else {
        return space().into();
    };
    if answer.is_empty_handed {
        let prepare = pieces::button_on(look, t("search_prepare"), prepare(app), look.ground);
        return column![say(t("search_not_ready").to_string()), prepare]
            .spacing(look.gap(10.0))
            .into();
    }
    if search.text.trim().is_empty() {
        return say(t("search_type").to_string()).into();
    }
    if answer.results.is_empty() && !answer.gaps.is_empty() {
        return unfinished(app, look, search.text.trim(), &answer.gaps);
    }
    if answer.results.is_empty() {
        return say(t_with("search_none", &[("text", search.text.trim())])).into();
    }
    let hits = answer.results.iter().take(app.home.limit).enumerate();
    let mut cards: Vec<_> = hits
        .map(|(index, hit)| card(app, look, search, hit, index == 0))
        .collect();
    cards.extend(more_card(app, look, answer.results.len()));
    grid(look, cards)
}

fn card<'a>(
    app: &App,
    look: &Look,
    search: &Search,
    hit: &Hit,
    first: bool,
) -> Element<'a, Message> {
    let day = |at: Timestamp| at.to_zoned_datetime(app.now.time_zone().clone()).date();
    let last = day(hit.last_seen);
    let folder = parent(&hit.path).map_or("/", last_name);
    let state = if hit.is_gone {
        t_with(
            "search_seen",
            &[("day", &date::short(last, app.now.date()))],
        )
    } else {
        t("search_here").to_string()
    };
    let face = CardFace {
        kind: match hit.kind {
            NodeKind::Folder => Kind::Folder,
            _ => Kind::File,
        },
        card: if search.chosen.as_deref() == Some(hit.path.as_str()) {
            Card::Chosen
        } else {
            Card::Plain
        },
        name: last_name(&hit.path).to_string(),
        below: format!("{}\n{state}", t_with("card_in", &[("name", folder)])),
        below_color: hit.is_gone.then_some(look.warning),
    };
    let what = if hit.is_gone {
        t_with(
            "search_gone_what",
            &[("day", &date::day(last, app.now.date()))],
        )
    } else {
        t("search_here_what").to_string()
    };
    let hint = format!("{}\n{what}", hit.path);
    let path = hit.path.clone();
    face.show(look, Some(hint), |press| {
        let press = press
            .on_press(SearchMessage::Choose(path.clone()).into())
            .on_double(SearchMessage::Open(path.clone()).into())
            .on_enter(SearchMessage::Open(path).into());
        if first { press.id(FIRST_CARD) } else { press }
    })
}
