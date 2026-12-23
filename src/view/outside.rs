//! What is not in the copies: the last card of the row, and the page behind it.
//! Each card has a reason, a size and an answer.

use super::folders::{self, CardFace, grid};
use super::pieces::{self, LINK, Weight, words};
use crate::app::home::{HomeMessage, Panel};
use crate::app::outside::{OutsideMessage, name_of};
use crate::app::{App, Message};
use crate::engine::outside::{Place, Subject, Total, Why, total};
use crate::engine::rebuildable::Tool;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::ui::fit::fit;
use crate::ui::shape::{Card, Kind};
use crate::wording::amount::{count, size as size_of};
use crate::wording::date;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, row, scrollable};
use iced::{Element, Length, Padding, Size};
use jiff::Timestamp;

/// Is there a card at the end of the folders?
pub fn has_card(app: &App) -> bool {
    folders::is_first_level(app) && !app.around.outside.is_empty()
}

/// The last card of the row.
pub fn card<'a>(app: &App, look: &Look) -> Element<'a, Message> {
    let total = total(&app.around.outside);
    let new = new_caches(app);
    let places = count("outside_places", total.places as u64);
    let size = size_in_all(total);
    let card = CardFace {
        kind: Kind::Folder,
        card: Card::Apart,
        name: t("outside").to_string(),
        // Two numbers, one under the other.
        below: {
            let first = if new > 0 {
                count("outside_new_card", new)
            } else {
                places.clone()
            };
            let size = size.as_ref().map(|size| format!("\n{size}"));
            first + &size.unwrap_or_default()
        },
        below_color: (new > 0).then_some(look.warning),
    };
    let numbers = size.map_or_else(|| places.clone(), |size| format!("{places}, {size}"));
    let what = format!("{numbers}. {}", t("outside_card_what"));
    card.show(look, Some(what), |press| {
        press.on_press(HomeMessage::Panel(Panel::Outside).into())
    })
}

/// The same as words, for a window with no room for the card.
pub fn link<'a>(app: &App, look: &Look) -> Element<'a, Message> {
    let size = size_in_all(total(&app.around.outside));
    let new = new_caches(app);
    let (label, color) = if new > 0 {
        (count("outside_new", new), look.warning)
    } else {
        let label = size.map_or_else(
            || t("outside").to_string(),
            |size| t_with("outside_link", &[("size", &size)]),
        );
        (label, look.muted)
    };
    let message = HomeMessage::Panel(Panel::Outside).into();
    let link = pieces::link(
        look,
        label,
        12,
        look.text_in(color, look.ground),
        Some(message),
    );
    let link = link.padding(folders::FLUSH);
    pieces::with_tip(look, link, t("outside_card_what").to_string())
}

/// `118 Go`, or `plus de 118 Go` while some sizes are unknown.
fn size_in_all(total: Total) -> Option<String> {
    let size = size_of(total.bytes?);
    Some(if total.is_whole {
        size
    } else {
        t_with("size_at_least", &[("size", &size)])
    })
}

/// The caches the user has not seen yet.
fn new_caches(app: &App) -> u64 {
    app.settings()
        .filter(|settings| settings.skip_caches)
        .map_or(0, |settings| {
            app.around.scan.unseen(settings).count() as u64
        })
}

/// The page that opens over the folders and the timeline: it is about today.
pub fn page<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    let narrow = folders::is_narrow(look, size);
    let side = folders::side(look, size);
    let places = app.places_outside();
    let muted = look.text_in(look.muted, look.ground);

    let sections = column(sections(app, look, places)).spacing(look.gap(20.0));
    let sections: Element<'a, Message> = if places.is_empty() {
        words(look, t("outside_all_in"), 13, Weight::Plain, muted).into()
    } else {
        sections.into()
    };
    let list = scrollable(
        container(sections)
            .width(Length::Fill)
            .padding(Padding::ZERO.right(look.gap(14.0)).bottom(look.gap(20.0))),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(pieces::scroll_style(look));

    let answer = answer(app, look, narrow);
    let body: Element<'a, Message> = if narrow {
        column![list, answer].spacing(look.gap(8.0)).into()
    } else {
        let room = Padding::ZERO.bottom(look.gap(12.0)).right(look.gap(14.0));
        let answer = scrollable(container(answer).padding(room)).style(pieces::scroll_style(look));
        row![list, answer].spacing(look.gap(20.0)).into()
    };
    let content = column![heading(app, look), body]
        .spacing(look.gap(16.0) - LINK.bottom)
        .padding(Padding {
            top: look.gap(28.8) - LINK.top,
            right: side - if narrow { 0.0 } else { look.gap(14.0) },
            bottom: if narrow { look.gap(12.0) } else { 0.0 },
            left: side,
        });
    pieces::page(look, content)
}

/// The way back, and how far the count is.
fn heading<'a>(app: &App, look: &Look) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let slash = || words(look, "/", 19, Weight::Plain, muted);
    let title = |key: &str| {
        let title = words(look, t(key), 19, Weight::Bold, color);
        container(title).padding(LINK)
    };
    let back = HomeMessage::Panel(Panel::Outside).into();
    let all = pieces::link(look, t("folders_all"), 19, muted, Some(back)).padding(folders::FLUSH);
    let mut line = row![all, slash()].align_y(Vertical::Center);
    if app.outside.in_group {
        let up = OutsideMessage::Group(false).into();
        line = line
            .push(pieces::link(look, t("outside"), 19, muted, Some(up)))
            .push(slash())
            .push(title("outside_hidden"));
    } else {
        line = line.push(title("outside"));
    }
    let counting = app.outside.counting.as_ref().map(|counting| {
        let (done, total) = (counting.done.to_string(), counting.total.to_string());
        let files = count("files", counting.files);
        let vars = [("done", done), ("total", total), ("files", files)];
        let vars = vars.each_ref().map(|(name, value)| (*name, value.as_str()));
        let what = t_with("outside_counts", &vars);
        let stop = OutsideMessage::StopCounting.into();
        row![
            pieces::dots(look, look.safe, app.now.second()),
            words(look, what, 12, Weight::Plain, muted),
            pieces::link(look, t("stop"), 12, muted, Some(stop)),
        ]
        .spacing(look.gap(8.0))
        .align_y(Vertical::Center)
    });
    row![line]
        .push(counting)
        .spacing(look.gap(20.0))
        .align_y(Vertical::Center)
        .wrap()
        .into()
}

/// The places by reason, those that may be a mistake first.
fn sections<'a>(app: &App, look: &Look, places: &[Place]) -> Vec<Element<'a, Message>> {
    const KEYS: [&str; 6] = [
        "outside_never",
        "outside_before",
        "outside_elsewhere",
        "outside_rules",
        "outside_caches",
        "outside_rebuildable",
    ];
    let of = |place: &Place| match &place.why {
        // The copies have nothing of these.
        Why::NeverChosen | Why::NotAFolder => KEYS[0],
        Why::Group if place.inside.iter().all(|one| one.why == Why::NeverChosen) => KEYS[0],
        Why::Group | Why::PartlyChosen | Why::Removed(_) | Why::PartlyRemoved(_) => KEYS[1],
        Why::OtherDisk | Why::PartOfDisk | Why::Linked(_) | Why::LinkedFile(_) => KEYS[2],
        Why::ByRule => KEYS[3],
        Why::Cache => KEYS[4],
        Why::Rebuildable(_) => KEYS[5],
    };
    // Inside the group, the title of the page is enough for folders that no copy
    // has.
    let has_titles = !app.outside.in_group || places.iter().any(|one| of(one) != KEYS[0]);
    let mut first = true;
    KEYS.into_iter()
        .filter_map(|key| {
            let all: Vec<_> = places.iter().filter(|place| of(place) == key).collect();
            if all.is_empty() {
                return None;
            }
            let shown = all.iter().take(app.outside.limit);
            let cards = shown.map(|one| place_card(app, look, one, std::mem::take(&mut first)));
            let cards = grid(look, cards.collect());
            let title = has_titles.then(|| {
                let can_have_all = key == KEYS[5] && all.len() > 1;
                section(look, key, can_have_all.then(|| tick_all(app, look)))
            });
            let more = all.len().saturating_sub(app.outside.limit) as u64;
            let more = (more > 0).then(|| {
                let label = count("outside_more", more);
                let color = look.text_in(look.heading, look.ground);
                pieces::link(look, label, 12, color, Some(OutsideMessage::More.into()))
                    .padding(folders::FLUSH)
            });
            Some(
                column![]
                    .push(title)
                    .push(cards)
                    .push(more)
                    .spacing(look.gap(10.0))
                    .into(),
            )
        })
        .collect()
}

/// Chooses the whole section at once, or lets go of it.
fn tick_all<'a>(app: &App, look: &Look) -> Element<'a, Message> {
    let has_all = app.outside.chosen == app.rebuildable();
    let key = if has_all { "untick_all" } else { "tick_all" };
    let color = look.text_in(look.heading, look.ground);
    let message = OutsideMessage::TickRebuildable.into();
    pieces::link_with_line(look, t(key), 12, color, Some(message), 0.6).into()
}

fn section<'a>(
    look: &Look,
    key: &str,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let title = row![words(look, t(key), 14, Weight::Bold, color)]
        .push(action)
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center);
    column![
        title,
        words(look, t(&format!("{key}_what")), 12, Weight::Plain, muted),
    ]
    .spacing(look.gap(1.0))
    .into()
}

fn place_card<'a>(app: &App, look: &Look, place: &Place, first: bool) -> Element<'a, Message> {
    let is_group = place.subject == Subject::Hidden;
    let card = CardFace {
        kind: match &place.why {
            Why::OtherDisk | Why::PartOfDisk => Kind::Disk,
            Why::NotAFolder | Why::LinkedFile(_) | Why::ByRule => Kind::File,
            _ => Kind::Folder,
        },
        card: if app.outside.is_chosen(&place.subject) {
            Card::Chosen
        } else if place.is_copied() {
            Card::Plain
        } else {
            Card::Apart
        },
        name: name_of(&place.subject),
        below: {
            let size = match place.size {
                Some(size) => size_of(size.bytes),
                None if app.outside.counting.is_some() => "…".to_string(),
                None => t("card_unknown_size").to_string(),
            };
            // Projects have folders of the same name by the dozen.
            around(place).map_or(size.clone(), |around| format!("{around}\n{size}"))
        },
        below_color: None,
    };
    let hint = if is_group {
        t("card_open_group").to_string()
    } else {
        address(&place.subject).unwrap_or_default()
    };
    let message = if is_group {
        OutsideMessage::Group(true)
    } else {
        OutsideMessage::Tick(place.subject.clone())
    };
    card.show(look, Some(hint).filter(|hint| !hint.is_empty()), |press| {
        let press = press.on_press(message.into());
        if first {
            press.id(folders::FIRST_CARD)
        } else {
            press
        }
    })
}

/// The folder around a cache or a folder that a tool makes again.
fn around(place: &Place) -> Option<String> {
    let Subject::Folder(path) = &place.subject else {
        return None;
    };
    let name = path.parent()?.file_name()?.to_string_lossy();
    matches!(place.why, Why::Cache | Why::Rebuildable(_))
        .then(|| t_with("card_in", &[("name", &name)]))
}

/// Where it is, or the rule as it was written.
fn address(subject: &Subject) -> Option<String> {
    match subject {
        Subject::Folder(path) => Some(path.display().to_string()),
        Subject::Rule(rule) => Some(rule.as_str().to_string()),
        _ => None,
    }
}

/// The button that answers for what is chosen, and why it is not in the copies.
fn answer<'a>(app: &App, look: &Look, narrow: bool) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let chosen = app.chosen_outside();
    let number = chosen.len() as u64;
    let can = chosen.first().is_some_and(|one| one.has_answer());
    let label = match chosen.first() {
        Some(one) if one.is_copied() => count("leave_out", number),
        Some(one) if one.can_be_protected() => count("protect", number),
        _ => t("protect").to_string(),
    };
    let width = folders::button_width(look);
    let button = pieces::main_button(look, label, can.then(|| OutsideMessage::Answer.into()));
    let button = button.width(if narrow {
        Length::Fill
    } else {
        Length::Fixed(width)
    });
    let below: Element<'a, Message> = match chosen.as_slice() {
        [] => words(look, t("outside_choose"), 12, Weight::Plain, muted)
            .align_x(Horizontal::Center)
            .into(),
        [alone] => reason(app, look, alone),
        several => {
            let known = several.iter().filter_map(|one| one.size);
            let bytes = known.map(|size| size.bytes).sum();
            let what = count("outside_places", number);
            let what = format!("{what}, {}", size_of(bytes));
            let what = words(look, what, 13, Weight::Plain, muted);
            let full = too_large(app, look, several[0], bytes);
            column![what].push(full).spacing(look.gap(6.0)).into()
        }
    };
    let below = container(below).width(if narrow {
        Length::Fill
    } else {
        Length::Fixed(width)
    });
    let below = if chosen.is_empty() {
        below.center_x(if narrow {
            Length::Fill
        } else {
            Length::Fixed(width)
        })
    } else {
        below
    };
    column![button, below].spacing(look.gap(10.0)).into()
}

/// Everything there is to know about one place.
fn reason<'a>(app: &App, look: &Look, place: &Place) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let room = folders::button_width(look);
    let address = address(&place.subject).map(|text| {
        let font = look.typo.regular;
        words(
            look,
            fit(&text, font, look.typo.sz(12), room, 3),
            12,
            Weight::Plain,
            color,
        )
    });
    let beside = app
        .around
        .games_beside
        .as_ref()
        .filter(|_| place.subject == Subject::Games)
        .map(|name| {
            let color = look.text_in(look.warning, look.ground);
            let what = t_with("why_games_beside", &[("name", name)]);
            words(look, what, 12, Weight::Plain, color)
        });
    let numbers = match place.size {
        Some(size) if place.is_disk() => t_with("size_used", &[("size", &size_of(size.bytes))]),
        Some(size) => {
            let when = date::ago(size.at, &app.now);
            let counted = t_with("size_counted", &[("when", &when)]);
            let files = count("files", size.files);
            format!("{files}, {}, {counted}.", size_of(size.bytes))
        }
        None => t("size_unknown").to_string(),
    };
    let unwritable = (!place.has_plain_name()).then(|| {
        let color = look.text_in(look.warning, look.ground);
        words(look, t("refusal_name"), 12, Weight::Plain, color)
    });
    let show = match &place.subject {
        Subject::Folder(path) => {
            let message = Message::ShowFile(path.clone());
            let link = pieces::link(look, t("open_folder"), 12, muted, Some(message));
            Some(link.padding(folders::FLUSH))
        }
        _ => None,
    };
    let bytes = place.size.map_or(0, |size| size.bytes);
    column![]
        .push(address)
        .push(words(look, why(app, place), 12, Weight::Plain, color))
        .push(unwritable)
        .push(beside)
        .push(words(look, numbers, 12, Weight::Plain, muted))
        .push(too_large(app, look, place, bytes))
        .push(show)
        .spacing(look.gap(6.0))
        .into()
}

fn too_large<'a>(
    app: &App,
    look: &Look,
    place: &Place,
    bytes: u64,
) -> Option<Element<'a, Message>> {
    let is_too_large = place.can_be_protected() && !app.room_for(bytes);
    is_too_large.then(|| {
        let color = look.text_in(look.warning, look.ground);
        words(look, t("no_room_for_it"), 12, Weight::Bold, color).into()
    })
}

fn why(app: &App, place: &Place) -> String {
    let until = |key: &str, at: Timestamp| {
        let day = at.to_zoned_datetime(app.now.time_zone().clone()).date();
        t_with(key, &[("day", &date::day(day, app.now.date()))])
    };
    let key = match &place.why {
        Why::Removed(at) if place.subject == Subject::Games => {
            return format!("{} {}", until("why_removed", *at), t("why_games"));
        }
        Why::Removed(at) => return until("why_removed", *at),
        Why::PartlyRemoved(at) => return until("why_partly_removed", *at),
        Why::NeverChosen if place.subject == Subject::Games => "why_games",
        Why::NeverChosen | Why::Group => "why_never",
        Why::PartlyChosen => "why_partly",
        Why::NotAFolder => "why_loose",
        Why::OtherDisk => "why_disk",
        Why::PartOfDisk => "why_partly_disk",
        Why::Linked(link) => {
            return t_with("why_link", &[("link", &link.display().to_string())]);
        }
        Why::LinkedFile(link) => {
            return t_with("why_link_file", &[("link", &link.display().to_string())]);
        }
        Why::ByRule => "why_rule",
        Why::Cache if place.subject == Subject::GameCaches => "why_game_caches",
        Why::Cache => "why_cache",
        Why::Rebuildable(Tool::NodeModules) => "why_node_modules",
        Why::Rebuildable(Tool::PythonEnvironment) => "why_python",
        Why::Rebuildable(Tool::Download) => "why_download",
        Why::Rebuildable(Tool::Work) => "why_work",
    };
    t(key).to_string()
}
