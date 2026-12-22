//! The folders as they were on the chosen date, and the button that takes back
//! what is ticked.

use super::pieces::{self, LINK, Weight, words};
use crate::app::home::{HomeMessage, Listing, Panel, Rescue, Root};
use crate::app::ticks::Tick;
use crate::app::{App, Message};
use crate::engine::Failure;
use crate::engine::repository::{Node, NodeKind};
use crate::i18n::{t, t_with};
use crate::ui::fit::{fit, measure};
use crate::ui::look::mix;
use crate::ui::shape::{self, Card, Kind};
use crate::ui::{Look, Press};
use crate::wording::amount::{count, number, percent, size as size_of};
use crate::wording::date;
use crate::wording::explain;
use crate::wording::state::last_name;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Row, column, container, row, scrollable, space, tooltip};
use iced::{Color, Element, Length, Padding, Size, Theme, border};

/// The control the keyboard goes to when a folder opens.
pub const FIRST_CARD: &str = "first-card";

const GAP: f32 = 20.0;
const BUTTON: f32 = 270.0;

/// Is there room for the button beside the folders?
fn is_narrow(look: &Look, size: Size) -> bool {
    let cards = 3.0 * (look.card().width + look.px(GAP));
    let least = look.gap(60.0) + cards + look.px(BUTTON);
    size.width < least + look.gap(60.0)
}

/// The empty space on both sides of the folders and of the timeline.
pub fn side(look: &Look, size: Size) -> f32 {
    look.gap(if is_narrow(look, size) { 24.0 } else { 60.0 })
}

/// The least height this part needs: the title and a row of cards, or two.
pub fn height(app: &App, look: &Look, size: Size) -> f32 {
    // The title takes a second line in a narrow window.
    let lines = if is_narrow(look, size) { 2.0 } else { 1.0 };
    let title = look.gap(28.8) + lines * look.px(24.7) + look.gap(22.5);
    // A narrow window scrolls as a whole, so a second row costs nothing.
    let pitch = look.card().width + look.px(GAP);
    let columns = ((size.width - look.gap(48.0)) / pitch).max(1.0) as usize;
    let count = app.settings().map_or(0, |settings| settings.folders.len());
    let rows = if is_narrow(look, size) && count > columns {
        2.0
    } else {
        1.0
    };
    let cards = rows * look.card().height + (rows - 1.0) * look.px(GAP) + look.gap(50.0);
    let button = if is_narrow(look, size) {
        look.px(80.0) + look.gap(14.0)
    } else {
        0.0
    };
    title + cards + button
}

pub fn view<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    let narrow = is_narrow(look, size);
    let side = side(look, size);
    let room = size.width - 2.0 * side;

    let cards = scrollable(
        container(cards(app, look))
            .width(Length::Fill)
            // Room for the ring of the last row and for the bar.
            .padding(Padding::ZERO.bottom(look.gap(24.0)).right(14.0)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(pieces::scroll_style(look));
    let button = rescue(app, look, narrow);

    let content: Element<'a, Message> = if narrow {
        column![cards, button].spacing(look.gap(4.0)).into()
    } else {
        row![
            cards,
            container(button).padding(Padding::ZERO.top(look.px(4.0)))
        ]
        .spacing(look.gap(20.0))
        .into()
    };
    let ground = look.ground;
    container(column![title(app, look, room), content].spacing(look.gap(22.5) - LINK.bottom))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: look.gap(28.8) - LINK.top,
            right: side,
            bottom: if narrow { look.gap(12.0) } else { 0.0 },
            left: side,
        })
        .style(move |_theme: &Theme| container::background(ground))
        .into()
}

/// "Your folders, as they were on 12 December", or the way to the open folder.
fn title<'a>(app: &'a App, look: &Look, room: f32) -> Element<'a, Message> {
    let heading = look.text_in(look.heading, look.ground);
    // The links of a path have a margin of their own. Plain titles get the
    // same height, so opening a folder moves nothing.
    let plain = |text: String| {
        container(words(look, text, 19, Weight::Bold, heading))
            .padding(Padding::ZERO.top(LINK.top).bottom(LINK.bottom))
            .into()
    };
    let Some(date) = app.home.past.date() else {
        let key = match app.status() {
            Some(_) => "folders_first",
            None => "folders_reading",
        };
        return plain(t(key).to_string());
    };
    let when = date::on_day(date, app.now.date());
    let trail = app.trail();
    let Some(((name, _), parents)) = trail.split_last() else {
        return plain(t_with("folders_title", &[("when", &when)]));
    };

    let size = look.typo.sz(19);
    let bold = look.typo.bold;
    let mut line: Row<'a, Message> = row![].align_y(Vertical::Center);
    let link = |label: &str, folder: Option<String>| {
        pieces::link(
            look,
            label,
            19,
            look.text_in(look.muted, look.ground),
            Some(HomeMessage::GoTo(folder).into()),
        )
    };
    let slash = || {
        words(
            look,
            "/",
            19,
            Weight::Plain,
            look.text_in(look.muted, look.ground),
        )
    };
    // The first letter stands where the title was.
    let all = link(t("folders_all"), None).padding(Padding { left: 0.0, ..LINK });
    line = line.push(all).push(slash());
    // A deep path keeps its end, which is where the user is.
    let hidden = parents.len().saturating_sub(2);
    if let Some((_, path)) = parents[..hidden].last() {
        line = line.push(link("…", Some(path.clone()))).push(slash());
    }
    for (name, path) in &parents[hidden..] {
        let name = fit(name, look.typo.regular, size, room * 0.18, 1);
        line = line.push(link(&name, Some(path.clone()))).push(slash());
    }
    let name = fit(name, bold, size, room * 0.3, 1);
    line = line.push(
        container(words(
            look,
            t_with("folders_inside", &[("name", &name), ("when", &when)]),
            19,
            Weight::Bold,
            heading,
        ))
        .padding(LINK),
    );
    container(line).width(Length::Fill).clip(true).into()
}

fn cards<'a>(app: &'a App, look: &Look) -> Element<'a, Message> {
    if app.home.folder.is_some() {
        return inside(app, look);
    }
    let mut cards: Vec<Element<'a, Message>> = Vec::new();
    let roots = app.roots();
    if app.home.past.copy().is_some() {
        cards.extend(
            roots
                .iter()
                .enumerate()
                .map(|(index, root)| root_card(app, look, root, index == 0)),
        );
    } else if app.status.is_none() {
        // The shapes of what comes, while the state is read.
        cards.extend((0..5).map(|_| {
            let card = CardFace {
                kind: Kind::Folder,
                card: Card::Plain,
                name: String::new(),
                below: String::new(),
                below_color: None,
            };
            card.show(look, None, |press| press)
        }));
    } else if let Some(Err(failure)) = &app.status {
        return unreadable(look, failure);
    } else if let Some(settings) = app.settings() {
        cards.extend(settings.folders.iter().map(|folder| {
            let name = folder.file_name().unwrap_or(folder.as_os_str());
            let card = CardFace {
                kind: Kind::Folder,
                card: Card::Plain,
                name: name.to_string_lossy().into_owned(),
                below: t("card_not_yet").to_string(),
                below_color: None,
            };
            card.show(look, None, |press| press)
        }));
    }
    cards.extend(left_out(app, look));
    grid(look, cards)
}

/// The settings or the history cannot be read: what the system says, for
/// whoever wants to repair the file. Nothing is written over it.
fn unreadable<'a>(look: &Look, failure: &Failure) -> Element<'a, Message> {
    let detail = explain(failure).detail.unwrap_or_default();
    column![
        words(
            look,
            t("state_unreadable_what"),
            13,
            Weight::Plain,
            look.text_in(look.muted, look.ground)
        ),
        words(
            look,
            detail.as_str(),
            13,
            Weight::Plain,
            look.text_in(look.heading, look.ground)
        ),
        pieces::button_on(
            look,
            t("copy_details"),
            Some(Message::CopyText(detail.clone())),
            look.ground
        ),
    ]
    .spacing(look.gap(10.0))
    .into()
}

pub(super) fn grid<'a>(look: &Look, cards: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    row(cards)
        .spacing(look.px(GAP))
        .wrap()
        .vertical_spacing(look.px(GAP))
        .into()
}

fn root_card<'a>(app: &App, look: &Look, root: &Root, first: bool) -> Element<'a, Message> {
    let name = last_name(&root.path).to_string();
    if root.missing {
        let card = CardFace {
            kind: Kind::Folder,
            card: Card::Missing,
            name,
            below: t("card_missing").to_string(),
            below_color: Some(look.warning),
        };
        return card.show(look, Some(t("card_missing_what").to_string()), |press| {
            press
        });
    }
    let below = root
        .files
        .map_or_else(|| "…".to_string(), |files| files_on_card(look, files));
    folder_card(app, look, &root.path, name, below, first)
}

/// `2 104 fichiers`, or the number alone when there is no room for the word.
pub(super) fn files_on_card(look: &Look, files: u64) -> String {
    let words = count("files", files);
    let (font, size) = (look.typo.regular, look.typo.sz(11));
    if measure(&words, font, size, f32::INFINITY).width <= card_room(look) {
        words
    } else {
        number(files)
    }
}

/// The width of the words of a card.
fn card_room(look: &Look) -> f32 {
    look.card().width - look.px(24.0)
}

/// A folder: a click ticks it, a double click or Enter opens it.
fn folder_card<'a>(
    app: &App,
    look: &Look,
    path: &str,
    name: String,
    below: String,
    first: bool,
) -> Element<'a, Message> {
    let tick = app.home.ticks.of(path);
    let below = match tick {
        Tick::Partly(ticked) => count("ticked_inside", ticked as u64),
        _ => below,
    };
    let card = CardFace {
        kind: Kind::Folder,
        card: if tick == Tick::On {
            Card::Chosen
        } else {
            Card::Plain
        },
        name,
        below,
        below_color: matches!(tick, Tick::Partly(_)).then_some(look.safe),
    };
    let path = path.to_string();
    card.show(look, Some(t("card_open").to_string()), |press| {
        let press = press
            .on_press(HomeMessage::Tick(path.clone(), NodeKind::Folder).into())
            .on_double(HomeMessage::OpenTicked(path.clone()).into())
            .on_enter(HomeMessage::Open(path).into());
        if first { press.id(FIRST_CARD) } else { press }
    })
}

/// What an open folder holds.
fn inside<'a>(app: &'a App, look: &Look) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    match app.home.listing() {
        None | Some(Listing::Loading) => row![
            pieces::dots(look, look.safe, app.now.second()),
            words(look, t("listing_reads"), 13, Weight::Plain, muted),
        ]
        .spacing(look.gap(14.0))
        .align_y(Vertical::Center)
        .into(),
        Some(Listing::Failed(failure)) => {
            let explanation = explain(failure);
            let again = app.home.folder.clone().map(|folder| {
                pieces::button_on(
                    look,
                    t("try_again"),
                    Some(HomeMessage::Open(folder).into()),
                    look.ground,
                )
            });
            column![
                words(
                    look,
                    explanation.what,
                    15,
                    Weight::Bold,
                    look.text_in(look.error, look.ground)
                ),
                words(look, explanation.todo, 13, Weight::Plain, muted),
            ]
            .push(again)
            .spacing(look.gap(10.0))
            .into()
        }
        Some(Listing::Ready(nodes)) if nodes.is_empty() => {
            words(look, t("listing_empty"), 13, Weight::Plain, muted).into()
        }
        Some(Listing::Ready(nodes)) => {
            let shown = nodes.iter().take(app.home.limit);
            let mut cards: Vec<_> = shown
                .enumerate()
                .map(|(index, node)| node_card(app, look, node, index == 0))
                .collect();
            let more = nodes.len().saturating_sub(app.home.limit);
            if more > 0 {
                let card = CardFace {
                    kind: Kind::File,
                    card: Card::Apart,
                    name: t("card_more").to_string(),
                    below: count("files_more", more as u64),
                    below_color: None,
                };
                cards.push(card.show(look, None, |press| press.on_press(HomeMessage::More.into())));
            }
            grid(look, cards)
        }
    }
}

fn node_card<'a>(app: &App, look: &Look, node: &Node, first: bool) -> Element<'a, Message> {
    let name = last_name(&node.path).to_string();
    let day = node
        .modified
        .map(|at| at.to_zoned_datetime(app.now.time_zone().clone()).date())
        .map(|modified| date::short(modified, app.now.date()));
    if node.kind == NodeKind::Folder {
        let below = day.unwrap_or_else(|| t("card_folder").to_string());
        return folder_card(app, look, &node.path, name, below, first);
    }
    let below = match node.kind {
        NodeKind::File => size_of(node.size),
        _ => t("card_link").to_string(),
    };
    let card = CardFace {
        kind: Kind::File,
        card: match app.home.ticks.of(&node.path) {
            Tick::On => Card::Chosen,
            _ => Card::Plain,
        },
        name,
        below,
        below_color: None,
    };
    let hint = day.map(|day| t_with("card_modified", &[("day", &day)]));
    let message = HomeMessage::Tick(node.path.clone(), node.kind);
    card.show(look, hint, |press| {
        let press = press.on_press(message.into());
        if first { press.id(FIRST_CARD) } else { press }
    })
}

/// The caches that are not in the copies: never left out in silence.
fn left_out<'a>(app: &App, look: &Look) -> Option<Element<'a, Message>> {
    let settings = app.settings()?;
    let scan = &app.around.scan;
    if !settings.skip_caches || scan.caches.is_empty() {
        return None;
    }
    let new = scan.unseen(settings).count() as u64;
    let bytes = scan.caches.iter().map(|cache| cache.bytes).sum();
    let card = CardFace {
        kind: Kind::Folder,
        card: Card::Apart,
        name: t("card_left_out").to_string(),
        below: if new > 0 {
            count("caches_new", new)
        } else {
            size_of(bytes)
        },
        below_color: (new > 0).then_some(look.warning),
    };
    Some(
        card.show(look, Some(t("card_left_out_what").to_string()), |press| {
            press.on_press(HomeMessage::Panel(Panel::LeftOut).into())
        }),
    )
}

/// The words of a card and its drawing.
pub(super) struct CardFace {
    pub kind: Kind,
    pub card: Card,
    pub name: String,
    pub below: String,
    pub below_color: Option<Color>,
}

impl CardFace {
    /// The card, with its whole name and `hint` under the pointer.
    pub fn show<'a>(
        self,
        look: &Look,
        hint: Option<String>,
        control: impl FnOnce(Press<'a, Message>) -> Press<'a, Message>,
    ) -> Element<'a, Message> {
        let look = *look;
        let fill = match self.card {
            Card::Chosen => look.safe,
            Card::Plain => look.surface,
            Card::Apart | Card::Missing => look.ground,
        };
        let (name_color, below_color) = if self.card == Card::Chosen {
            (look.on(fill), look.quiet_on(fill))
        } else {
            (
                look.text_in(look.heading, fill),
                look.text_in(self.below_color.unwrap_or(look.muted), fill),
            )
        };
        let room = card_room(&look);
        let size = look.typo.sz(13);
        let name = fit(&self.name, look.typo.bold, size, room, 2);
        let crowded = measure(&name, look.typo.bold, size, room).height > 2.0 * size;
        let below = fit(&self.below, look.typo.regular, look.typo.sz(11), room, 1);
        let whole = (name != self.name).then_some(self.name);

        let texts = column![
            words(&look, name, 13, Weight::Bold, name_color)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            words(&look, below, 11, Weight::Plain, below_color),
        ]
        .spacing(look.px(2.1))
        .width(room);
        let (kind, card) = (self.kind, self.card);
        let press = Press::new(texts, move |frame, status| {
            shape::card(frame, &look, kind, card, crowded, status);
        })
        .width(look.card().width)
        .height(look.card().height)
        .padding(Padding {
            top: 0.0,
            right: look.px(8.0),
            bottom: look.px(7.8),
            left: look.px(14.0),
        })
        .align(Horizontal::Left, Vertical::Bottom);

        let bubble: Vec<String> = whole.into_iter().chain(hint).collect();
        if bubble.is_empty() {
            return control(press).into();
        }
        tooltip(
            control(press),
            tip(&look, bubble.join("\n")),
            tooltip::Position::Bottom,
        )
        .gap(6)
        .delay(std::time::Duration::from_millis(500))
        .into()
    }
}

/// A word that appears next to the pointer.
pub(super) fn tip<'a>(look: &Look, text: String) -> Element<'a, Message> {
    let fill = look.ink;
    let zoom = look.zoom();
    container(words(look, text, 11, Weight::Plain, look.on(fill)))
        .padding(Padding::from([look.gap(6.0), look.gap(10.0)]))
        .max_width(look.px(320.0))
        .style(move |_theme: &Theme| container::Style {
            background: Some(fill.into()),
            border: border::rounded(6.0 * zoom),
            ..container::Style::default()
        })
        .into()
}

/// The button on the right, which is also the progress of the restore and the
/// way to its result, and the words under it.
fn rescue<'a>(app: &App, look: &Look, narrow: bool) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let width = if narrow {
        Length::Fill
    } else {
        Length::Fixed(look.px(BUTTON))
    };
    let link =
        |label: String, message: Option<Message>| pieces::link(look, label, 12, muted, message);

    let (button, below): (Element<'a, Message>, Element<'a, Message>) = match &app.home.rescue {
        Rescue::Counting(_) => (
            gauge(look, t("rescue_counts").to_string(), 0.0, width),
            link(t("stop").to_string(), Some(HomeMessage::StopRescue.into())).into(),
        ),
        Rescue::Running(amount, _) => {
            // restic reaches the end before it reads the files again.
            let label = if amount.part >= 1.0 {
                t("rescue_checks").to_string()
            } else {
                t_with("rescue_runs", &[("part", &percent(amount.part))])
            };
            (
                gauge(look, label, amount.part, width),
                link(t("stop").to_string(), Some(HomeMessage::StopRescue.into())).into(),
            )
        }
        Rescue::Done(done) => (
            pieces::main_button(
                look,
                t("rescue_show"),
                Some(HomeMessage::ShowRescued.into()),
            )
            .width(width)
            .into(),
            words(
                look,
                count("rescue_done", done.files),
                12,
                Weight::Plain,
                look.text_in(look.safe, look.ground),
            )
            .into(),
        ),
        Rescue::Idle | Rescue::Failed(_) => {
            let ticks = &app.home.ticks;
            let message = (!ticks.is_empty()).then(|| HomeMessage::Rescue.into());
            let number = ticks.len() as u64;
            let label = match ticks.kind() {
                None if number == 0 => t("rescue").to_string(),
                Some(NodeKind::Folder) => count("rescue_folders", number),
                Some(NodeKind::File) => count("rescue_files", number),
                _ => count("rescue_items", number),
            };
            let below = if ticks.is_empty() {
                let word = match app.status() {
                    None => "",
                    Some(_) if app.home.past.copy().is_some() => t("rescue_choose"),
                    Some(_) => t("rescue_nothing_yet"),
                };
                words(look, word, 12, Weight::Plain, muted)
                    .align_x(Horizontal::Center)
                    .into()
            } else {
                place(app, look, link)
            };
            (
                pieces::main_button(look, label, message)
                    .width(width)
                    .into(),
                below,
            )
        }
    };
    // The word under the button stands at the same height, link or not.
    column![
        button,
        container(below)
            .center_x(width)
            .height(look.px(24.0))
            .align_y(Vertical::Center),
    ]
    .spacing(look.gap(6.5))
    .into()
}

/// "Into a new folder", which opens the choice of where.
fn place<'a>(
    app: &App,
    look: &Look,
    link: impl Fn(String, Option<Message>) -> Press<'a, Message>,
) -> Element<'a, Message> {
    let folder = app.rescue_place();
    let name = app
        .home
        .into
        .as_ref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned());
    let label = match name {
        Some(name) => {
            let room = look.px(110.0);
            let name = fit(&name, look.typo.regular, look.typo.sz(12), room, 1);
            t_with("rescue_into", &[("name", &name)])
        }
        None => t("rescue_into_new").to_string(),
    };
    let link = link(label, Some(HomeMessage::PickInto.into()));
    match folder {
        Some(folder) => {
            let folder = folder.display().to_string();
            tooltip(
                link,
                tip(look, t_with("rescue_into_what", &[("folder", &folder)])),
                tooltip::Position::Bottom,
            )
            .into()
        }
        None => link.into(),
    }
}

/// The button while it works: it fills from left to right.
fn gauge<'a>(look: &Look, label: String, part: f32, width: Length) -> Element<'a, Message> {
    let look = *look;
    let empty = mix(look.ground, look.ink, 0.72);
    Press::new(
        row![words(&look, label, 16, Weight::Bold, look.on(look.ink))].push(space()),
        move |frame, _| {
            shape::rounded(frame, frame.height() / 2.0, empty);
            shape::pill_part(frame, part, look.ink);
        },
    )
    .width(width)
    .height(look.px(52.0))
    .into()
}
