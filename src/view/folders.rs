//! The folders as they were on the chosen date, and the button that takes back
//! what is ticked.

use super::outside;
use super::pieces::{self, LINK, Weight, words};
use crate::app::home::{HomeMessage, Listing, Rescue, Root};
use crate::app::ticks::Tick;
use crate::app::{App, Message};
use crate::engine::Failure;
use crate::engine::history::Task as Job;
use crate::engine::progress::Activity;
use crate::engine::repository::{Node, NodeKind};
use crate::engine::steam;
use crate::i18n::{t, t_with};
use crate::ui::fit::{fit, measure};
use crate::ui::look::mix;
use crate::ui::shape::{self, Card, Kind};
use crate::ui::{Look, Press};
use crate::wording::amount::{count, files_in_short, percent, size as size_of};
use crate::wording::state::{folder_name, last_name};
use crate::wording::{date, explain, explain_here};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Row, column, container, row, scrollable, space};
use iced::{Color, Element, Length, Padding, Size, Theme};
use std::path::Path;

/// The control the keyboard goes to when a folder opens.
pub const FIRST_CARD: &str = "first-card";

/// The cards, when they scroll on their own.
pub const CARDS: &str = "cards";

/// The width of the main button, wider for a wider font.
pub fn button_width(look: &Look) -> f32 {
    look.px(270.0) * look.card().width / look.px(120.0)
}

/// Is there room for the button beside the folders?
pub fn is_narrow(look: &Look, size: Size) -> bool {
    let cards = 3.0 * (look.card().width + look.card_gap());
    let least = look.gap(60.0) + cards + button_width(look);
    size.width < least + look.gap(60.0)
}

/// The empty space on both sides of the folders and of the timeline.
pub fn side(look: &Look, size: Size) -> f32 {
    look.gap(if is_narrow(look, size) { 24.0 } else { 60.0 })
}

/// How the cards share the room they are given: whole rows only, since a row
/// cut in half looks like a mistake.
#[derive(Debug, Clone, Copy)]
pub struct Plan {
    narrow: bool,
    side: f32,
    /// The rows on the screen.
    rows: usize,
    /// The cards that are in none of them.
    hidden: usize,
    /// Room left over, above the title and below the cards.
    spare: f32,
    /// The cards do not scroll, because everything does.
    is_long: bool,
    /// One card more than fits at its full width.
    is_tight: bool,
    /// Where the card of what is not in the copies stands among the others: the
    /// last place on the screen, and folders that do not fit come after it.
    outside_at: Option<usize>,
}

/// The parts of [`Plan`] and the height they need.
struct Needs {
    cards: usize,
    columns: usize,
    is_tight: bool,
    /// Everything but the cards.
    around: f32,
    /// A row and the space under it.
    row: f32,
}

impl Needs {
    fn new(app: &App, look: &Look, size: Size) -> Self {
        let narrow = is_narrow(look, size);
        let side = side(look, size);
        let beside = if narrow {
            0.0
        } else {
            button_width(look) + look.gap(20.0)
        };
        let room = size.width - 2.0 * side - beside - SCROLLBAR;
        let cards = count_of_cards(app);
        let columns = |look: &Look| {
            let gap = look.card_gap();
            ((room + gap) / (look.card().width + gap)).max(1.0) as usize
        };
        // The card about what is missing has a place of its own.
        let is_tight = outside::has_card(app)
            && cards > columns(look)
            && columns(&look.tight()) > columns(look);
        let look = &if is_tight { look.tight() } else { *look };
        let gap = look.card_gap();
        // The title may take two lines.
        let line = look.px(24.7);
        let title = if app.home.folder.is_some() {
            line
        } else {
            let (text, room) = (plain_heading(app), size.width - 2.0 * side);
            measure(&text, look.typo.bold, look.typo.sz(19), room).height
        };
        let below = look.gap(50.0).max(look.px(24.0) + look.gap(16.0));
        let button = if narrow {
            look.px(92.0) + look.gap(14.0)
        } else {
            0.0
        };
        Self {
            cards,
            columns: columns(look),
            is_tight,
            around: look.gap(28.8) + title + look.gap(22.5) - gap + below + button,
            row: look.card().height + gap,
        }
    }

    fn rows(&self) -> usize {
        self.cards.div_ceil(self.columns).max(1)
    }

    fn height(&self, rows: usize) -> f32 {
        self.around + rows as f32 * self.row
    }
}

/// The least height this part needs: its title and a row of cards.
pub fn least(app: &App, look: &Look, size: Size) -> f32 {
    Needs::new(app, look, size).height(1)
}

/// Shares `height` between the rows and the empty space. The plan, and the
/// height of the rows with what is around them.
pub fn plan(app: &App, look: &Look, size: Size, height: Option<f32>) -> (Plan, f32) {
    let needs = Needs::new(app, look, size);
    let rows = match height {
        Some(height) => ((height - needs.around) / needs.row).max(1.0) as usize,
        None => app.home.rows,
    };
    let rows = rows.min(needs.rows());
    let places = rows * needs.columns;
    let plan = Plan {
        narrow: is_narrow(look, size),
        side: side(look, size),
        rows,
        hidden: needs.cards.saturating_sub(places),
        spare: 0.0,
        is_long: height.is_none(),
        is_tight: needs.is_tight,
        // Alone, it would hide that there are folders.
        outside_at: (outside::has_card(app) && places > 1)
            .then(|| places.min(needs.cards).saturating_sub(1)),
    };
    (plan, needs.height(rows))
}

fn count_of_cards(app: &App) -> usize {
    if app.home.folder.as_deref() == Some(steam::ALL) {
        return app.games().len();
    }
    if app.home.folder.is_some() {
        return match app.home.listing() {
            Some(Listing::Ready(nodes)) if nodes.len() > app.home.limit => app.home.limit + 1,
            Some(Listing::Ready(nodes)) => nodes.len(),
            _ => 1,
        };
    }
    let folders = match app.settings() {
        _ if app.home.past.copy().is_some() => app.roots().len(),
        Some(settings) => settings.folders.len() + usize::from(settings.game_saves),
        None => 1,
    };
    folders + usize::from(outside::has_card(app))
}

/// How many of the cards that do not fit have something ticked.
fn hidden_ticks(app: &App, plan: &Plan) -> usize {
    let shown = count_of_cards(app) - plan.hidden - usize::from(plan.outside_at.is_some());
    let is_ticked = |path: &str| app.home.ticks.of(path) != Tick::Off;
    if app.home.folder.as_deref() == Some(steam::ALL) {
        let below = app.games().into_iter().skip(shown);
        return below.filter(|game| is_ticked(&game.path)).count();
    }
    match app.home.listing() {
        Some(Listing::Ready(nodes)) => {
            let below = nodes.iter().skip(shown);
            below.filter(|node| is_ticked(&node.path)).count()
        }
        Some(_) => 0,
        None => {
            let roots = app.roots();
            let below = roots.iter().skip(shown);
            below
                .filter(|root| root.tick(&app.home.ticks) != Tick::Off)
                .count()
        }
    }
}

/// The space around a link whose first letter stands under something.
pub const FLUSH: Padding = Padding { left: 0.0, ..LINK };

/// The room the cards leave on their right for the bar that scrolls them.
const SCROLLBAR: f32 = 14.0;

impl Plan {
    pub fn with_spare(self, spare: f32) -> Self {
        Self { spare, ..self }
    }

    pub fn side(&self) -> f32 {
        self.side
    }
}

pub fn view<'a>(app: &'a App, look: &Look, size: Size, plan: Plan) -> Element<'a, Message> {
    let Plan { narrow, side, .. } = plan;
    let room = size.width - 2.0 * side;
    let of_cards = &if plan.is_tight { look.tight() } else { *look };

    let button = rescue(app, look, narrow);
    // Words instead of cards keep the height they need.
    let has_cards = match app.home.listing() {
        Some(Listing::Ready(nodes)) => !nodes.is_empty(),
        Some(_) => false,
        None => {
            let is_games = app.home.folder.as_deref() == Some(steam::ALL);
            is_games || (app.home.folder.is_none() && !matches!(app.status, Some(Err(_))))
        }
    };
    let row = look.card().height + of_cards.card_gap();
    let shown = plan.rows as f32 * row - of_cards.card_gap();
    let grid = container(cards(app, of_cards, plan.outside_at))
        .width(Length::Fill)
        .padding(Padding::ZERO.right(SCROLLBAR));
    let grid: Element<'a, Message> = if plan.is_long {
        container(grid)
            .max_height(if has_cards { shown } else { f32::INFINITY })
            .clip(true)
            .into()
    } else {
        let height = if has_cards {
            Length::Fixed(shown)
        } else {
            Length::Fill
        };
        scrollable(grid)
            .id(CARDS)
            .on_scroll(|view| HomeMessage::AtEnd(view.relative_offset().y >= 0.99).into())
            .width(Length::Fill)
            .height(height)
            .style(pieces::scroll_style(look))
            .into()
    };
    // It has a line of its own when it is out of sight.
    let is_outside_below = outside::has_card(app) && plan.outside_at.is_none() && !app.home.at_end;
    let hidden = plan.hidden - usize::from(is_outside_below);
    let more = (hidden > 0 && !app.home.at_end).then(|| {
        let key = if app.home.folder.is_some() {
            "items_more"
        } else {
            "folders_more"
        };
        let mut label = count(key, hidden as u64);
        // The button counts them, so they must not be a surprise.
        let ticked = hidden_ticks(app, &plan);
        if ticked > 0 {
            label = format!("{label}, {}", count("ticked", ticked as u64));
        }
        let message = HomeMessage::MoreRows(plan.rows as f32 * row);
        let color = look.text_in(look.heading, look.ground);
        // The first letter stands under the cards.
        pieces::link(look, label, 12, color, Some(message.into())).padding(FLUSH)
    });
    let about = (app.home.folder.as_deref() == Some(steam::ALL)).then(|| about_games(app, look));
    let below = row![]
        .push(more)
        .push(about)
        .push(is_outside_below.then(|| outside::link(app, look)))
        .spacing(look.gap(10.0));
    let cards = column![grid, below].spacing(look.gap(8.0));

    let content: Element<'a, Message> = if narrow {
        column![cards, button].spacing(look.gap(4.0)).into()
    } else {
        row![
            cards.width(Length::Fill),
            container(button).padding(Padding::ZERO.top(look.px(4.0)))
        ]
        .spacing(look.gap(20.0))
        .into()
    };
    let ground = look.ground;
    container(column![heading(app, look, room), content].spacing(look.gap(22.5) - LINK.bottom))
        .width(Length::Fill)
        .height(if plan.is_long {
            Length::Shrink
        } else {
            Length::Fill
        })
        .padding(Padding {
            top: look.gap(28.8) - LINK.top + plan.spare / 2.0,
            right: side,
            bottom: if narrow { look.gap(12.0) } else { 0.0 },
            left: side,
        })
        .style(move |_theme: &Theme| container::background(ground))
        .into()
}

/// `le 12 décembre`, for the copy the handle is on.
fn when(app: &App) -> Option<String> {
    let date = app.home.past.date()?;
    Some(date::on_day(date, app.now.date()))
}

/// There is no copy to show, and there were some.
fn has_lost_all(app: &App) -> bool {
    let all = app.status().map(|status| &status.destinations);
    all.into_iter().flatten().any(|one| one.had_copies)
}

/// The title of the first level.
fn plain_heading(app: &App) -> String {
    let key = match (when(app), app.status()) {
        (Some(when), _) => return t_with("folders_title", &[("when", &when)]),
        (None, Some(_)) if has_lost_all(app) => "folders_none_left",
        (None, Some(_)) if is_copying(app) => "folders_copying",
        (None, Some(_)) => "folders_first",
        (None, None) => "folders_reading",
    };
    t(key).to_string()
}

/// "Your folders, as they were on 12 December", or the way to the open folder.
fn heading<'a>(app: &'a App, look: &Look, room: f32) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    // The links of a path have a margin of their own. Plain titles get the
    // same height, so opening a folder moves nothing.
    let plain = |text: String| {
        container(words(look, text, 19, Weight::Bold, color))
            .padding(Padding::ZERO.top(LINK.top).bottom(LINK.bottom))
            .into()
    };
    let trail = app.trail();
    let (Some(when), Some(((name, _), parents))) = (when(app), trail.split_last()) else {
        return plain(plain_heading(app));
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
    let all = link(t("folders_all"), None).padding(FLUSH);
    line = line.push(all).push(slash());
    // A deep path keeps its end, which is where the user is.
    let hidden = parents.len().saturating_sub(2);
    if let Some((_, path)) = parents[..hidden].last() {
        line = line.push(link("…", Some(path.clone()))).push(slash());
    }
    for (name, path) in &parents[hidden..] {
        let name = fit(name, look.typo.regular, size, room * 0.22, 1);
        line = line.push(link(&name, Some(path.clone()))).push(slash());
    }
    let name = fit(name, bold, size, room * 0.3, 1);
    line = line.push(
        container(words(
            look,
            t_with("folders_inside", &[("name", &name), ("when", &when)]),
            19,
            Weight::Bold,
            color,
        ))
        .padding(LINK),
    );
    container(line).width(Length::Fill).clip(true).into()
}

fn cards<'a>(app: &'a App, look: &Look, outside_at: Option<usize>) -> Element<'a, Message> {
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
                below: t(if is_copying(app) {
                    "card_copying"
                } else {
                    "card_not_yet"
                })
                .to_string(),
                below_color: None,
            };
            card.show(look, None, |press| press)
        }));
        if settings.game_saves {
            let card = CardFace {
                kind: Kind::Folder,
                card: Card::Plain,
                name: t("games").to_string(),
                below: t("card_not_yet").to_string(),
                below_color: None,
            };
            cards.push(card.show(look, None, |press| press));
        }
    }
    if outside::has_card(app) {
        let at = outside_at.unwrap_or(cards.len()).min(cards.len());
        cards.insert(at, outside::card(app, look));
    }
    grid(look, cards)
}

fn is_copying(app: &App) -> bool {
    matches!(&app.activity, Activity::Running(Some(running)) if running.task == Some(Job::Copy))
}

/// The settings or the history cannot be read: what the system says, for
/// whoever wants to repair the file. Nothing is written over it.
fn unreadable<'a>(look: &Look, failure: &Failure) -> Element<'a, Message> {
    let detail = explain(failure).detail.unwrap_or_default();
    let folder = match failure {
        Failure::Unreadable { path, .. } => Path::new(path).parent(),
        _ => None,
    };
    let show = folder.map(|folder| {
        let message = Message::ShowFile(folder.to_path_buf());
        pieces::button_on(look, t("open_its_folder"), Some(message), look.ground)
    });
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
        row![pieces::button_on(
            look,
            t("copy_details"),
            Some(Message::CopyText(detail.clone())),
            look.ground
        )]
        .push(show)
        .spacing(look.gap(8.0)),
    ]
    .spacing(look.gap(10.0))
    .into()
}

pub(super) fn grid<'a>(look: &Look, cards: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    row(cards)
        .spacing(look.card_gap())
        .wrap()
        .vertical_spacing(look.card_gap())
        .into()
}

fn root_card<'a>(app: &App, look: &Look, root: &Root, first: bool) -> Element<'a, Message> {
    let name = folder_name(&root.path).to_string();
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
    let below = match root.files {
        Some(files) => files_on_card(look, files),
        None if root.counting => "…".to_string(),
        None => t("card_unknown").to_string(),
    };
    let tick = root.tick(&app.home.ticks);
    folder_card(look, tick, &root.path, name, below, first)
}

/// `2 104 fichiers`, or `3,4 M fichiers` when there is no room for that.
pub(super) fn files_on_card(look: &Look, files: u64) -> String {
    let words = count("files", files);
    let (font, size) = (look.typo.regular, look.typo.sz(11));
    if measure(&words, font, size, f32::INFINITY).width <= look.card_room() {
        words
    } else {
        files_in_short(files)
    }
}

/// A folder: a click ticks it, a double click or Enter opens it.
fn folder_card<'a>(
    look: &Look,
    tick: Tick,
    path: &str,
    name: String,
    below: String,
    first: bool,
) -> Element<'a, Message> {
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
    if app.home.folder.as_deref() == Some(steam::ALL) {
        return games(app, look);
    }
    match app.home.listing() {
        None | Some(Listing::Loading) => row![
            pieces::dots(look, look.safe, app.now.second()),
            words(look, t("listing_reads"), 13, Weight::Plain, muted),
        ]
        .spacing(look.gap(14.0))
        .align_y(Vertical::Center)
        .into(),
        Some(Listing::Failed(failure)) => {
            let explanation = explain_here(failure);
            let again = app.home.folder.clone().map(|folder| {
                pieces::button_on(
                    look,
                    t("try_again"),
                    Some(HomeMessage::Open(folder).into()),
                    look.ground,
                )
            });
            let mount = app.shown().filter(|_| *failure == Failure::NotMounted);
            let mount = mount.map(|one| {
                let message = HomeMessage::Mount(one.id.clone()).into();
                let free = app.home.mounting.is_none();
                pieces::button_on(look, t("mount"), free.then_some(message), look.ground)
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
            .push(row![].push(mount).push(again).spacing(look.gap(8.0)))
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

/// What the saves do not protect from.
fn about_games<'a>(app: &App, look: &Look) -> Element<'a, Message> {
    let (what, color) = match &app.around.games_beside {
        Some(name) => (t_with("why_games_beside", &[("name", name)]), look.warning),
        None => (t("games_files_what").to_string(), look.muted),
    };
    let color = look.text_in(color, look.ground);
    words(look, what, 12, Weight::Plain, color).into()
}

/// The saves, a card for each game.
fn games<'a>(app: &App, look: &Look) -> Element<'a, Message> {
    let cards = app.games().into_iter().enumerate().map(|(index, game)| {
        let below = match game.files {
            Some(files) => files_on_card(look, files),
            None => t("card_unknown").to_string(),
        };
        let tick = app.home.ticks.of(&game.path);
        folder_card(look, tick, &game.path, game.name, below, index == 0)
    });
    grid(look, cards.collect())
}

fn node_card<'a>(app: &App, look: &Look, node: &Node, first: bool) -> Element<'a, Message> {
    let name = last_name(&node.path).to_string();
    let day = node
        .modified
        .map(|at| at.to_zoned_datetime(app.now.time_zone().clone()).date())
        .map(|modified| date::short(modified, app.now.date()));
    if node.kind == NodeKind::Folder {
        let below = day.unwrap_or_else(|| t("card_folder").to_string());
        let tick = app.home.ticks.of(&node.path);
        return folder_card(look, tick, &node.path, name, below, first);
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

/// The height of a line in a name of two lines, so that it stays clear of the
/// tick in the corner.
const CLOSE: f32 = 1.12;

/// A name as a card shows it.
struct NameOnCard {
    name: String,
    size: u16,
    lines: u8,
}

/// The largest size at which no word is cut: `Téléchargements` is one of the
/// most common names there are. A name of two lines is smaller, and so is one over
/// two other lines (`is_high`): it stands beside the tick.
fn name_on_card(look: &Look, name: &str, is_high: bool) -> NameOnCard {
    let room = look.card_room();
    let bold = look.typo.bold;
    let width =
        |word: &str, size: u16| measure(word, bold, look.typo.sz(size), f32::INFINITY).width;
    let whole = |size: &u16| {
        name.split_whitespace()
            .all(|word| width(word, *size) <= room)
    };
    let sizes = [13, 12, 11, 10].into_iter();
    let mut sizes = sizes.filter(|size| !is_high || *size <= 11);
    let size = sizes.find(whole).unwrap_or(11);
    if width(name, size) <= room {
        return NameOnCard {
            name: name.to_string(),
            size,
            lines: 1,
        };
    }
    let size = size.min(11);
    NameOnCard {
        name: fit(name, bold, look.typo.sz(size), room, 2),
        size,
        lines: 2,
    }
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
            Card::Apart | Card::Missing | Card::ChosenAway => look.ground,
        };
        let (name_color, below_color) = if self.card == Card::Chosen {
            (look.on(fill), look.quiet_on(fill))
        } else {
            (
                look.text_in(look.heading, fill),
                look.text_in(self.below_color.unwrap_or(look.muted), fill),
            )
        };
        let room = look.card_room();
        let is_high = self.below.lines().count() > 1;
        let text = name_on_card(&look, &self.name, is_high);
        let crowded = text.lines > 1 || is_high;
        let lines = self.below.lines();
        let fitted = lines.map(|line| fit(line, look.typo.regular, look.typo.sz(11), room, 1));
        let below = fitted.collect::<Vec<_>>().join("\n");
        let whole = (text.name != self.name).then_some(self.name);

        let texts = column![
            words(&look, text.name, text.size, Weight::Bold, name_color)
                .line_height(if crowded { CLOSE } else { 1.3 })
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
            left: look.card_margin(),
        })
        .align(Horizontal::Left, Vertical::Bottom);

        let bubble: Vec<String> = whole.into_iter().chain(hint).collect();
        if bubble.is_empty() {
            return control(press).into();
        }
        pieces::with_tip(&look, control(press), bubble.join("\n"))
    }
}

/// The button on the right, which is also the progress of the restore and the
/// way to its result, and the words under it.
fn rescue<'a>(app: &App, look: &Look, narrow: bool) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let width = if narrow {
        Length::Fill
    } else {
        Length::Fixed(button_width(look))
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
                    Some(_) if has_lost_all(app) => t("rescue_none_left"),
                    Some(_) => t("rescue_nothing_yet"),
                };
                words(look, word, 12, Weight::Plain, muted)
                    .align_x(Horizontal::Center)
                    .into()
            } else {
                place(app, look, link)
            };
            (
                pieces::with_tip(
                    look,
                    pieces::main_button(look, label, message).width(width),
                    "Ctrl+R".to_string(),
                ),
                below,
            )
        }
    };
    // The word under the button stands at the same height, link or not.
    column![
        button,
        container(below)
            .center_x(width)
            .height(look.px(34.0))
            .align_y(Vertical::Top),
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
            pieces::with_tip(
                look,
                link,
                t_with("rescue_into_what", &[("folder", &folder)]),
            )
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
