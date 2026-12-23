//! The main screen: the folders of a date, what is ticked, and the restore.

use super::cleaning::Cleaning;
use super::day::{Answer, DayView, Weight};
use super::past::{self, Past};
use super::put_back::{ASKED, Comparison, PutBackMessage};
use super::rescue::{Doubt, Rescue};
use super::search::Search;
use super::server::Stranger;
use super::ticks::{Tick, Ticks};
use super::trace::Trace;
use super::{App, Message, Notice, outside::OutsideMessage, pick};
use crate::background::{self, Event};
use crate::engine::difference::Change;
use crate::engine::history::{FolderCount, History, Outcome, Task as Job};
use crate::engine::messages::Snapshot;
use crate::engine::presence::Presence;
use crate::engine::progress::{Activity, Amount};
use crate::engine::put_back::Last;
use crate::engine::reach::Left;
use crate::engine::reading::Reading;
use crate::engine::repository::{self, Node, NodeKind, Repository, is_inside, parent};
use crate::engine::request::Request;
use crate::engine::restic::Cancel;
use crate::engine::restore::{Restored, Unfinished};
use crate::engine::settings::{Destination, Settings};
use crate::engine::timeline::Source;
use crate::engine::volume::{Standing, Volume};
use crate::engine::{Failure, Places, files, request, run, steam, udisks};
use crate::i18n::{t, t_with};
use crate::ui::focus;
use crate::wording::about;
use crate::wording::amount::cleaned;
use crate::wording::state::{Mood, folder_name, last_name, lower_first};
use iced::advanced::widget::operation::scrollable::AbsoluteOffset;
use iced::time::Instant;
use iced::widget::operation;
use iced::{Task, window};
use jiff::Timestamp;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// The cards drawn at once. A folder can hold a hundred thousand files, and
/// each card costs a little at each frame.
pub(super) const PAGE: usize = 240;
/// The rows of cards of a window so small that everything scrolls together:
/// the button and the timeline must not be a hundred rows away.
const ROWS: usize = 3;

#[derive(Debug)]
pub struct Home {
    /// The destination whose copies are shown alone. `None` shows all.
    pub only: Option<String>,
    pub past: Past,
    /// The copies each repository lists, once it was read.
    snapshots: HashMap<String, Vec<Snapshot>>,
    /// The folder of the copy that is open, as a path inside it.
    pub folder: Option<String>,
    /// What the folders of the copies hold, by copy and folder. A copy never
    /// changes, so this never goes stale.
    listings: HashMap<(String, String), Listing>,
    /// The numbers of the copies the history knows nothing about.
    counts: HashMap<String, Vec<FolderCount>>,
    /// The copy whose files are being counted.
    counting: Option<String>,
    /// How many repositories are being read.
    pub(super) reading: usize,
    /// The user heard that the repository cannot be read. Once is enough: what
    /// the history knows is on the screen all the same.
    told: bool,
    pub ticks: Ticks,
    /// The open folder was reached with the keyboard.
    pub(super) focus_cards: bool,
    /// Where the restored folder will appear.
    pub into: Option<PathBuf>,
    /// Put what is ticked where it was, and not into a new folder.
    pub in_place: bool,
    pub rescue: Rescue,
    /// How many files of the question about them are drawn.
    pub asked_files: usize,
    /// The file of that question whose versions are compared.
    pub comparison: Option<Comparison>,
    /// The last files that were put back, which can be taken away again.
    pub undo: Option<Last>,
    /// What the copies changed, day by day.
    pub day: DayView,
    /// The one file whose versions are on the timeline.
    pub trace: Option<Trace>,
    pub search: Option<Search>,
    /// What would go from a disk to make room, while the user looks at it.
    pub cleaning: Option<Cleaning>,
    /// The letter that opened or closed the versions of a file, and when. It may be the
    /// first one of a word.
    pub(super) held_letter: Option<(Instant, String)>,
    /// The search for a file someone asked to see.
    pub(super) showing: Option<Cancel>,
    /// The window to close when the restore has stopped.
    pub(super) closing: Option<window::Id>,
    /// The repositories changed, or may have.
    pub stale: bool,
    /// How many cards of a large folder are drawn.
    pub limit: usize,
    /// The last row of cards is on the screen.
    pub at_end: bool,
    /// How many rows of cards show when the whole window scrolls.
    pub rows: usize,
    /// By destination. Opened once each: it asks for the password.
    repositories: HashMap<String, Repository>,
    pub panel: Panel,
    /// Since when a copy that was asked for has not started yet.
    pub asked: Option<Instant>,
    /// What the user asked for, until its result is known.
    pub(super) awaited: Option<Awaited>,
    /// The file whose old version is on its way back, as a path in the copy.
    pub(super) taking_back: Option<String>,
    /// The server whose fingerprint has changed, while the user compares it.
    pub stranger: Option<Stranger>,
    /// The destinations that did not answer the last time the window asked, by id. Only
    /// a connection tells that of a server.
    pub(super) silent: HashSet<String>,
    /// The disk the system is mounting, by id.
    pub mounting: Option<String>,
    /// How many times the user asked for more names of unread files.
    pub more_unread: usize,
}

/// Something the user asked for, at these destinations.
#[derive(Debug)]
pub(super) struct Awaited {
    ids: Vec<String>,
    request: Request,
    since: Timestamp,
    /// Nothing was seen to start.
    pub silent: bool,
}

impl Awaited {
    pub fn new(ids: Vec<String>, request: Request) -> Self {
        Self {
            ids,
            request,
            since: Timestamp::now(),
            silent: false,
        }
    }
}

impl Default for Home {
    fn default() -> Self {
        Self {
            only: None,
            past: Past::default(),
            snapshots: HashMap::new(),
            folder: None,
            listings: HashMap::new(),
            counts: HashMap::new(),
            counting: None,
            reading: 0,
            told: false,
            ticks: Ticks::default(),
            focus_cards: false,
            into: None,
            in_place: false,
            rescue: Rescue::Idle,
            asked_files: ASKED,
            comparison: None,
            undo: None,
            day: DayView::default(),
            trace: None,
            search: None,
            cleaning: None,
            held_letter: None,
            showing: None,
            closing: None,
            stale: false,
            limit: PAGE,
            at_end: false,
            rows: ROWS,
            repositories: HashMap::new(),
            panel: Panel::None,
            asked: None,
            awaited: None,
            taking_back: None,
            stranger: None,
            silent: HashSet::new(),
            mounting: None,
            more_unread: 0,
        }
    }
}

/// What covers the folders and the timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Panel {
    #[default]
    None,
    /// The facts behind the sentence of the banner.
    Proof,
    /// What is not in the copies.
    Outside,
    /// An old version of a file, as large as the window.
    Look,
    /// The recovery sheet of a destination.
    Sheet,
    /// Its password, asked from the paper.
    Practice,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Listing {
    Loading,
    Ready(Vec<Node>),
    Failed(Failure),
}

/// What a look into a repository brings back.
#[derive(Debug, Clone)]
pub struct Looked {
    pub(super) repository: Repository,
    pub(super) snapshots: Vec<Snapshot>,
    /// Other copies are missing than at the last look, or none any more.
    changes_the_state: bool,
}

#[derive(Debug, Clone)]
pub enum HomeMessage {
    /// Shows the copies of one destination, or all of them the second time.
    Only(String),
    Day(usize),
    Step(isize),
    Month(bool),
    First,
    Last,
    Tick(String, NodeKind),
    /// The second click of a double click: the first one ticked the folder.
    OpenTicked(String),
    Open(String),
    Up,
    /// Goes to a folder of the path in the title. `None` for the first level.
    GoTo(Option<String>),
    /// The next cards of a large folder.
    More,
    /// The rows of cards that did not fit, this far below.
    MoreRows(f32),
    /// The cards are scrolled to the last row, or not any more.
    AtEnd(bool),
    Panel(Panel),
    PickInto,
    Into(Option<PathBuf>),
    Rescue,
    /// Takes back one file as it is in this copy.
    TakeBack {
        destination: String,
        snapshot: String,
        path: String,
    },
    StopRescue,
    ShowRescued,
    /// Not that, after all: the button has its place again.
    NeverMind,
    CopyNow,
    Ask(String, Request),
    /// Mounts the disk of a destination. The system may ask for a password.
    Mount(String),
    Mounted(Result<(), Failure>),
    /// Goes to a copy, and opens this folder in it.
    See {
        destination: String,
        snapshot: String,
        folder: String,
    },
    MoreUnread,
    Stop,
    Repository(String, Result<Looked, Failure>),
    Counted(String, Result<Vec<FolderCount>, Failure>),
    Listed {
        destination: String,
        snapshot: String,
        folder: String,
        result: Result<(Repository, Vec<Node>), Failure>,
    },
    Rescued(Event<Amount, Result<Restored, Unfinished>>),
    Asked(Result<(), Failure>),
}

/// A card of the first level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// [`steam::ALL`] for the saves of all the games.
    pub path: String,
    /// `None` while they are counted, or when nobody can count them.
    pub files: Option<u64>,
    pub counting: bool,
    /// Chosen, and gone when this copy was made.
    pub missing: bool,
    /// The saves, game by game.
    pub games: Vec<Game>,
}

/// The saves of one game in a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    pub path: String,
    pub name: String,
    pub files: Option<u64>,
}

impl Root {
    pub fn tick(&self, ticks: &Ticks) -> Tick {
        if self.games.is_empty() {
            ticks.of(&self.path)
        } else {
            ticks.of_all(self.games.iter().map(|game| game.path.as_str()))
        }
    }
}

impl Home {
    /// The number of the copy the cards come from.
    pub(super) fn snapshot(&self) -> Option<&str> {
        let copy = self.past.copy()?;
        let changes = self.day.changes(&copy.snapshot);
        // The files that went are in the copy before.
        let before = changes.filter(|_| self.day.filter == Some(Change::Removed));
        Some(before.map_or(&copy.snapshot, |before| &before.before))
    }

    /// The same, for the destination that has this copy.
    pub(super) fn listed_with(&self, snapshot: &str) -> &[Snapshot] {
        let mut lists = self.snapshots.values();
        let has = |list: &&Vec<Snapshot>| list.iter().any(|one| one.id == snapshot);
        lists.find(has).map_or(&[], Vec::as_slice)
    }

    /// The copies the repository of a destination listed, the oldest first.
    pub(super) fn listed(&self, destination: &str) -> &[Snapshot] {
        self.snapshots.get(destination).map_or(&[], Vec::as_slice)
    }

    /// Were the copies of a destination listed since the window opened?
    pub(super) fn has_list(&self, destination: &str) -> bool {
        self.snapshots.contains_key(destination)
    }

    /// The repository of a destination, once it was opened.
    pub(super) fn opened(&self, destination: &str) -> Option<&Repository> {
        self.repositories.get(destination)
    }

    /// What the open folder holds on the chosen date.
    pub fn listing(&self) -> Option<&Listing> {
        let folder = self.folder.as_ref()?;
        self.listings
            .get(&(self.snapshot()?.to_string(), folder.clone()))
    }

    pub(super) fn set_listed(&mut self, destination: &str, snapshots: Vec<Snapshot>) {
        self.snapshots.insert(destination.into(), snapshots);
    }

    #[cfg(test)]
    pub(super) fn set_listing(&mut self, folder: &str, listing: Listing) {
        let snapshot = self.snapshot().unwrap().to_string();
        self.folder = Some(folder.to_string());
        self.listings
            .insert((snapshot, folder.to_string()), listing);
    }

    /// Something is open: a folder, a file, a search, or what a day changed.
    pub(super) fn is_inside(&self) -> bool {
        self.folder.is_some()
            || self.trace.is_some()
            || self.search.is_some()
            || self.day.filter.is_some()
    }

    pub fn is_rescuing(&self) -> bool {
        self.rescue.is_under_way()
    }
}

impl App {
    /// The destination of the copy the handle is on.
    pub fn shown(&self) -> Option<&Destination> {
        let id = &self.home.past.copy()?.destination;
        self.settings()?.destination(id)
    }

    /// The folders of the chosen copy, as cards.
    pub fn roots(&self) -> Vec<Root> {
        let Some(status) = self.status() else {
            return Vec::new();
        };
        let Some(copy) = self.home.past.copy() else {
            return Vec::new();
        };
        let report = past::report(&status.history, copy);
        let counted = self.home.counts.get(&copy.snapshot);
        let counted = counted.map_or(&[][..], Vec::as_slice);
        let counts: &[FolderCount] = match report {
            Some(report) if !report.folders.is_empty() => &report.folders,
            _ => counted,
        };
        let count_of =
            |path: &str| past::folder_count(counts, path).or(past::folder_count(counted, path));
        // An old copy has one number for its games. The repository knows which.
        let folded = past::folder_count(counts, steam::ALL);
        let listed = self.home.snapshots.get(&copy.destination);
        let snapshot = listed.and_then(|all| all.iter().find(|one| one.id == copy.snapshot));
        let mut paths: Vec<String> = match (counts.is_empty(), snapshot) {
            (false, _) => counts
                .iter()
                .map(|count| count.path.clone())
                .filter(|path| path != steam::ALL)
                .collect(),
            (true, Some(snapshot)) => snapshot
                .paths
                .iter()
                .map(|path| repository::path_in_copy(path.as_ref()))
                .filter(|path| !repository::is_own_settings(path))
                .collect(),
            (true, None) => status
                .settings
                .folders
                .iter()
                .map(|folder| repository::path_in_copy(folder))
                .collect(),
        };
        if folded.is_some() {
            let listed = snapshot.iter().flat_map(|one| &one.paths);
            let games = listed
                .map(|path| repository::path_in_copy(path.as_ref()))
                .filter(|path| steam::of_path(path).is_some() && !paths.contains(path));
            let games: Vec<_> = games.collect();
            paths.extend(games);
        }
        let missing = report.map_or(&[][..], |report| &report.missing);

        let counting = self.home.counting.as_ref() == Some(&copy.snapshot);
        let (saves, folders): (Vec<_>, Vec<_>) = paths
            .into_iter()
            .partition(|path| steam::of_path(path).is_some());
        let there = folders.into_iter().map(|path| Root {
            files: count_of(&path).map(|count| count.files),
            path,
            counting,
            missing: false,
            games: Vec::new(),
        });
        let games = self.games_of(&count_of, saves);
        let games = (!games.is_empty() || folded.is_some()).then(|| Root {
            path: steam::ALL.to_string(),
            files: match folded {
                Some(others) => {
                    let named = counts.iter().filter(|one| one.game.is_some());
                    Some(others.files + named.map(|one| one.files).sum::<u64>())
                }
                None => games.iter().map(|game| game.files).sum(),
            },
            counting,
            missing: false,
            games,
        });
        let gone = missing.iter().map(|path| Root {
            path: repository::path_in_copy(path.as_ref()),
            files: None,
            counting: false,
            missing: true,
            games: Vec::new(),
        });
        // What calls for a look comes first.
        gone.chain(there).chain(games).collect()
    }

    /// The games of a copy, by name, without those that saved nothing.
    fn games_of<'a>(
        &self,
        count_of: &impl Fn(&str) -> Option<&'a FolderCount>,
        paths: Vec<String>,
    ) -> Vec<Game> {
        let of = |path: String| {
            let count = count_of(&path);
            let known = count.and_then(|count| count.game.as_deref());
            let number = || steam::of_path(&path).flatten().map(str::to_string);
            let name = known
                .or_else(|| self.around.games.get(&path).map(String::as_str))
                .or_else(|| self.status()?.history.name_of_game(&path))
                .map(str::to_string);
            Game {
                name: name.or_else(number).unwrap_or_else(|| "Steam".into()),
                files: count.map(|count| count.files),
                path,
            }
        };
        let mut games: Vec<_> = paths.into_iter().map(of).collect();
        games.retain(|game| game.files != Some(0));
        games.sort_by_cached_key(|game| game.name.to_lowercase());
        games
    }

    /// The games of the copy the handle is on.
    pub fn games(&self) -> Vec<Game> {
        self.roots()
            .into_iter()
            .flat_map(|root| root.games)
            .collect()
    }

    /// The game of this copy whose saves are at `path`, or around it.
    fn game_around<'a>(roots: &'a [Root], path: &str) -> Option<&'a Game> {
        let mut games = roots.iter().flat_map(|root| &root.games);
        games.find(|game| is_inside(path, &game.path))
    }

    /// Follows a new reading of the history. The date and the ticks stay.
    pub(super) fn refresh_past(&mut self) -> Task<Message> {
        self.refresh_past_at(None)
    }

    /// The same, with the handle on this copy.
    pub(super) fn refresh_past_at(&mut self, copy: Option<&str>) -> Task<Message> {
        let Some(status) = self.status() else {
            return Task::none();
        };
        let only = self.home.only.clone().filter(|id| {
            let mut all = status.destinations.iter();
            all.any(|one| one.destination.id == *id)
        });
        let sources: Vec<Source<'_>> = status
            .destinations
            .iter()
            .filter(|one| only.as_ref().is_none_or(|id| one.destination.id == *id))
            .map(|one| {
                let id = &one.destination.id;
                Source {
                    destination: id,
                    snapshots: self.home.snapshots.get(id).map_or(&[], Vec::as_slice),
                    gone: &one.gone,
                    here: self.is_here(id),
                }
            })
            .collect();
        let mut past = Past::new(&status.history, &sources, &self.now);
        if let Some(trace) = &self.home.trace {
            past.keep_versions(trace);
        }
        match copy {
            Some(copy) => past.choose_copy(copy),
            None => past.stay_where(&self.home.past),
        }
        let moved = past.copy().map(|copy| &copy.snapshot)
            != self.home.past.copy().map(|copy| &copy.snapshot);
        self.home.past = past;
        self.home.only = only;
        if moved { self.arrive() } else { Task::none() }
    }

    /// Was the disk of this destination there at the last reading?
    pub fn is_here(&self, id: &str) -> bool {
        let here = self.around.here.as_ref();
        here.is_some_and(|here| here.contains(id)) && !self.home.silent.contains(id)
    }

    /// The destinations whose repository is worth reading now: all of them after
    /// a copy or when asked, otherwise those that have just appeared. Not every
    /// minute, since it may ask to unlock the keyring.
    pub(super) fn unread_repositories(&mut self, before: Option<&HashSet<String>>) -> Vec<String> {
        let all = std::mem::take(&mut self.home.stale);
        if all {
            self.home.silent.clear();
        }
        let is_new = |id: &String| all || before.is_none_or(|before| !before.contains(id));
        self.status()
            .iter()
            .flat_map(|status| &status.destinations)
            .map(|one| one.destination.id.clone())
            .filter(|id| self.is_here(id) && is_new(id))
            .collect()
    }

    /// Reads the list of copies in these repositories, one after the other so
    /// that a locked keyring asks once. They have the last word over the
    /// history: copies may come from another computer, or have disappeared.
    pub(super) fn read_repositories(&mut self, ids: Vec<String>) -> Task<Message> {
        let ids = ids.into_iter();
        let all: Vec<_> = ids.filter_map(|id| Some((self.access(&id)?, id))).collect();
        self.home.reading += all.len();
        all.into_iter().fold(Task::none(), |before, (access, id)| {
            before.chain(
                Task::done(())
                    .then(move |()| {
                        let access = access.clone();
                        background::once(move || access.look(&Cancel::default()))
                    })
                    .map(move |result| HomeMessage::Repository(id.clone(), result).into()),
            )
        })
    }

    pub(super) fn access(&self, id: &str) -> Option<Access> {
        Some(Access {
            repository: self.home.repositories.get(id).cloned(),
            places: self.places.clone()?,
            settings: self.settings()?.clone(),
            destination: self.settings()?.destination(id)?.clone(),
        })
    }

    /// [`Self::access`] to the copy the handle is on.
    pub(super) fn access_shown(&self) -> Option<Access> {
        self.access(&self.shown()?.id)
    }

    pub(super) fn update_home(&mut self, message: HomeMessage) -> Task<Message> {
        match message {
            HomeMessage::Only(id) => {
                if self.home.is_rescuing() {
                    return self.wait_for_rescue();
                }
                self.home.cleaning = None;
                self.home.only = (self.home.only.as_ref() != Some(&id)).then_some(id);
                // What it changes is under these.
                self.preferences_open = false;
                self.home.panel = Panel::None;
                self.sheet = None;
                self.practice = None;
                self.forget_rescue();
                let refreshed = self.refresh_past();
                Task::batch([refreshed, self.look_for()])
            }
            HomeMessage::Mount(id) => self.mount(id),
            HomeMessage::Mounted(result) => {
                self.home.mounting = None;
                if let Err(failure) = result {
                    self.notice = Some(Notice::failure(&failure));
                }
                self.read_status()
            }
            HomeMessage::See {
                destination,
                snapshot,
                folder,
            } => self.see(destination, &snapshot, Some(folder)),
            HomeMessage::MoreUnread => {
                self.home.more_unread += 1;
                Task::none()
            }
            HomeMessage::Day(bar) => self.travel(|past| past.choose_bar(bar)),
            HomeMessage::Step(copies) => self.travel(|past| past.step(copies)),
            HomeMessage::Month(forward) => self.travel(|past| past.step_month(forward)),
            HomeMessage::First => self.travel(Past::choose_first),
            HomeMessage::Last => self.travel(Past::choose_last),
            HomeMessage::Tick(path, kind) => {
                self.tick(&path, kind);
                Task::none()
            }
            HomeMessage::OpenTicked(path) => {
                self.tick(&path, NodeKind::Folder);
                self.home.focus_cards = false;
                self.open(Some(path))
            }
            HomeMessage::GoTo(folder) => {
                self.home.focus_cards = false;
                let closed = self.close_trace();
                self.close_search();
                Task::batch([closed, self.open(folder)])
            }
            HomeMessage::Open(path) => {
                self.home.focus_cards = true;
                self.open(Some(path))
            }
            HomeMessage::Up if self.home.panel == Panel::Outside => {
                if self.outside.in_group {
                    self.update_outside(OutsideMessage::Group(false))
                } else {
                    self.toggle_panel(Panel::Outside)
                }
            }
            HomeMessage::Up if self.home.trace.is_some() => self.close_trace(),
            HomeMessage::Up if self.home.search.is_some() => {
                self.close_search();
                Task::none()
            }
            HomeMessage::Up if self.home.folder.is_none() && self.home.day.filter.is_some() => {
                self.home.day.filter = None;
                self.home.ticks.clear();
                self.open(None)
            }
            HomeMessage::Up => {
                self.home.focus_cards = true;
                self.go_up()
            }
            HomeMessage::More => {
                self.home.limit += PAGE;
                Task::none()
            }
            // The cards scroll, or stand in a window that scrolls as a whole and
            // then gets more of them.
            HomeMessage::MoreRows(below) => {
                self.home.rows += ROWS;
                let down = AbsoluteOffset { x: 0.0, y: below };
                operation::scroll_by(crate::view::folders::CARDS, down)
            }
            HomeMessage::AtEnd(at_end) => {
                self.home.at_end = at_end;
                Task::none()
            }
            HomeMessage::Panel(panel) => self.toggle_panel(panel),
            HomeMessage::PickInto => {
                pick::folder(t("pick_into")).map(|path| HomeMessage::Into(path).into())
            }
            HomeMessage::Into(path) => {
                self.home.into = path.or(self.home.into.take());
                Task::none()
            }
            HomeMessage::Rescue => self.press_rescue(),
            HomeMessage::TakeBack {
                destination,
                snapshot,
                path,
            } => self.take_back(destination, &snapshot, path),
            HomeMessage::StopRescue => {
                match &self.home.rescue {
                    Rescue::Counting(cancel) | Rescue::Running(_, cancel) => cancel.stop(),
                    Rescue::Asking(_) => return self.update_put_back(PutBackMessage::GiveUp),
                    _ => {}
                }
                Task::none()
            }
            HomeMessage::ShowRescued => {
                let folder = match &self.home.rescue {
                    Rescue::Done(done) => Some(done.folder.clone()),
                    Rescue::Placed(summary) => summary.folder.clone(),
                    Rescue::Failed(unfinished) => unfinished.kept.clone(),
                    _ => None,
                };
                if let Some(folder) = folder {
                    self.show_folder(&folder);
                }
                Task::none()
            }
            HomeMessage::NeverMind => {
                self.forget_rescue();
                Task::none()
            }
            HomeMessage::CopyNow => {
                let ids = self.status().map_or_else(Vec::new, |status| {
                    let ready = status.destinations.iter().map(|one| &one.destination);
                    let is_there = |one: &&Destination| {
                        one.address.is_there()
                            || self.around.standing.get(&one.id) == Some(&Standing::Plugged)
                    };
                    let there: Vec<_> = ready.clone().filter(is_there).collect();
                    // With no disk at all, the pass says which one is missing.
                    let asked = if there.is_empty() {
                        ready.collect()
                    } else {
                        there
                    };
                    asked.into_iter().map(|one| one.id.clone()).collect()
                });
                self.ask(ids, Request::Do(Job::Copy))
            }
            HomeMessage::Ask(id, request) => self.ask(vec![id], request),
            HomeMessage::Stop => {
                if let Some(places) = &self.places
                    && let Err(error) = request::stop(places)
                {
                    self.notice = Some(Notice::failure(&error.into()));
                }
                Task::none()
            }
            HomeMessage::Asked(result) => {
                if let Err(failure) = result {
                    self.home.asked = None;
                    self.home.awaited = None;
                    self.notice = Some(Notice::failure(&failure));
                }
                Task::none()
            }
            HomeMessage::Repository(id, result) => {
                self.home.reading = self.home.reading.saturating_sub(1);
                match result {
                    Ok(looked) => {
                        self.home.snapshots.insert(id.clone(), looked.snapshots);
                        self.home.repositories.insert(id, looked.repository);
                        if looked.changes_the_state {
                            return self.read_status();
                        }
                    }
                    // A laptop away from home is no news. The proof says it.
                    Err(Failure::ServerAway { .. } | Failure::NotOnServer) => {
                        self.home.silent.insert(id);
                    }
                    Err(failure) => self.repository_unread(&failure),
                }
                let refreshed = self.refresh_past();
                Task::batch([refreshed, self.count_files(), self.show_file()])
            }
            HomeMessage::Counted(snapshot, result) => {
                self.home.counting = None;
                match result {
                    Ok(counts) => {
                        self.home.counts.insert(snapshot, counts);
                    }
                    Err(failure) => self.repository_unread(&failure),
                }
                Task::none()
            }
            HomeMessage::Listed {
                destination,
                snapshot,
                folder,
                result,
            } => {
                let listing = match result {
                    Ok((repository, nodes)) => {
                        self.home.repositories.insert(destination, repository);
                        Listing::Ready(nodes)
                    }
                    Err(failure) => Listing::Failed(failure),
                };
                self.home.listings.insert((snapshot, folder), listing);
                self.focus_cards()
            }
            HomeMessage::Rescued(event) => self.follow_rescue(event),
        }
    }

    /// Moves the handle. The folder that is open stays open, at the new date.
    fn travel(&mut self, to: impl FnOnce(&mut Past)) -> Task<Message> {
        if self.home.is_rescuing() {
            return self.wait_for_rescue();
        }
        let before = self.home.past.copy().map(|copy| copy.snapshot.clone());
        to(&mut self.home.past);
        if self.home.past.copy().map(|copy| &copy.snapshot) == before.as_ref() {
            return Task::none();
        }
        self.forget_rescue();
        self.arrive()
    }

    /// The files of the date on the screen are on their way.
    pub(super) fn wait_for_rescue(&mut self) -> Task<Message> {
        self.notice = Some(Notice::information(t("rescue_first")));
        Task::none()
    }

    /// What a new date changes. The folders of the first level keep their tick:
    /// they are the same ones at another date. What was ticked deeper is not
    /// known to exist there.
    pub(super) fn arrive(&mut self) -> Task<Message> {
        if self.home.trace.is_some() {
            return self.look_at_version();
        }
        // The other days may not have been asked for, and then have no such cards.
        if self.home.day.filter.is_some() {
            self.home.ticks.clear();
            if !matches!(self.told_day(), Some(Answer::Ready(_))) {
                self.home.day.filter = None;
            }
        }
        let roots = self.roots();
        let hit = self.chosen_result().cloned();
        let copy = self.home.past.copy().cloned();
        let kept = |path: &str| {
            if let (Some(hit), Some(copy)) = (&hit, &copy) {
                return hit.path == path && hit.copies.iter().any(|one| copy.is(&one.2));
            }
            let mut there = roots.iter().filter(|root| !root.missing);
            there.any(|root| root.path == path || root.games.iter().any(|one| one.path == path))
        };
        if self.home.ticks.retain(kept) {
            self.notice = Some(Notice::information(t("ticks_lost")));
        }

        self.sift();
        Task::batch([self.list(), self.count_files()])
    }

    /// Counts the files of the chosen copy, when this computer did not make it.
    fn count_files(&mut self) -> Task<Message> {
        let is_unknown = |root: &Root| {
            let mut games = root.games.iter();
            !root.missing && (root.files.is_none() || games.any(|game| game.files.is_none()))
        };
        let mut unknown = self.roots();
        unknown.retain(is_unknown);
        if unknown.iter().all(|root| root.counting) {
            return Task::none();
        }
        let (Some(snapshot), Some(access)) = (
            self.home.snapshot().map(str::to_string),
            self.access_shown(),
        ) else {
            return Task::none();
        };
        if access.repository.is_none() {
            return Task::none();
        }
        self.home.counting = Some(snapshot.clone());
        let paths: Vec<_> = unknown
            .into_iter()
            .flat_map(|root| match root.games.as_slice() {
                [] => vec![root.path],
                games => games.iter().map(|game| game.path.clone()).collect(),
            })
            .collect();
        let of = snapshot.clone();
        background::once(move || {
            let cancel = Cancel::default();
            let _reading = access.reading()?;
            access.open(&cancel)?.count(&of, &paths, &cancel)
        })
        .map(move |result| HomeMessage::Counted(snapshot.clone(), result).into())
    }

    /// The list of copies, or their numbers, could not be read.
    fn repository_unread(&mut self, failure: &Failure) {
        tracing::warn!("cannot read the copies: {failure:?}");
        if !std::mem::replace(&mut self.home.told, true) {
            let explained = Notice::failure(failure);
            let todo = explained.todo.unwrap_or_default();
            self.notice = Some(Notice {
                what: t("list_unread").to_string(),
                todo: Some(format!("{} {todo}", explained.what)),
                ..explained
            });
        }
    }

    pub(super) fn open(&mut self, folder: Option<String>) -> Task<Message> {
        self.home.folder = folder;
        self.home.limit = PAGE;
        self.home.rows = ROWS;
        self.home.at_end = false;
        self.forget_rescue();
        self.sift();
        Task::batch([self.list(), self.focus_cards()])
    }

    /// Someone who opens a folder with the keyboard goes on from its first
    /// card. Someone who uses the mouse sees no ring.
    fn focus_cards(&self) -> Task<Message> {
        if self.home.focus_cards {
            focus::on(crate::view::folders::FIRST_CARD)
        } else {
            Task::none()
        }
    }

    fn go_up(&mut self) -> Task<Message> {
        let Some(folder) = self.home.folder.clone() else {
            return Task::none();
        };
        let roots = self.roots();
        let above = if roots.iter().any(|root| root.path == folder) {
            None
        } else if roots
            .iter()
            .flat_map(|one| &one.games)
            .any(|game| game.path == folder)
        {
            Some(steam::ALL)
        } else {
            parent(&folder)
        };
        self.open(above.map(str::to_string))
    }

    /// Reads the open folder, unless it was already read.
    fn list(&mut self) -> Task<Message> {
        let (Some(folder), Some(snapshot)) = (
            self.home.folder.clone(),
            self.home.snapshot().map(str::to_string),
        ) else {
            return Task::none();
        };
        // The games are in the report of the copy, and what changed is known.
        if folder == steam::ALL || self.home.day.filter.is_some() {
            return Task::none();
        }
        let known = self
            .home
            .listings
            .get(&(snapshot.clone(), folder.clone()))
            .is_some_and(|listing| !matches!(listing, Listing::Failed(_)));
        let Some(access) = self.access_shown().filter(|_| !known) else {
            return Task::none();
        };
        self.home
            .listings
            .insert((snapshot.clone(), folder.clone()), Listing::Loading);

        let destination = access.destination.id.clone();
        let (of, inside) = (snapshot.clone(), folder.clone());
        background::once(move || {
            let cancel = Cancel::default();
            let _reading = access.reading()?;
            let repository = access.open(&cancel)?;
            let nodes = repository.list(&of, &inside, &cancel)?;
            Ok((repository, nodes))
        })
        .map(move |result| {
            HomeMessage::Listed {
                destination: destination.clone(),
                snapshot: snapshot.clone(),
                folder: folder.clone(),
                result,
            }
            .into()
        })
    }

    pub(super) fn tick(&mut self, path: &str, kind: NodeKind) {
        if self.home.is_rescuing() {
            return;
        }
        self.forget_rescue();
        if path == steam::ALL {
            let roots = self.roots();
            let games = roots.iter().flat_map(|root| &root.games);
            let paths = games.map(|game| game.path.as_str());
            self.home.ticks.toggle_all(paths);
            return;
        }
        let Some(snapshot) = self.home.snapshot().map(str::to_string) else {
            return;
        };
        let mut ticks = std::mem::take(&mut self.home.ticks);
        ticks.toggle(path, kind, |folder| {
            if let Some((changes, filter)) = self.sieve() {
                let cards = changes.inside(folder, filter).into_iter();
                return Some(cards.map(|one| (one.path, one.kind)).collect());
            }
            let listing = (snapshot.clone(), folder.to_string());
            match self.home.listings.get(&listing)? {
                Listing::Ready(nodes) => {
                    let nodes = nodes.iter();
                    Some(nodes.map(|node| (node.path.clone(), node.kind)).collect())
                }
                Listing::Loading | Listing::Failed(_) => None,
            }
        });
        self.home.ticks = ticks;
    }

    fn toggle_panel(&mut self, panel: Panel) -> Task<Message> {
        if self.home.cleaning.is_some() {
            let _ = self.leave_cleaning();
        }
        let closes = self.home.panel == panel;
        self.home.panel = if closes { Panel::None } else { panel };
        self.sheet = None;
        self.practice = None;
        self.home.more_unread = 0;
        self.outside.start_over(false);
        if self.home.panel == Panel::Outside {
            self.see_caches();
            return self.count_sizes();
        }
        Task::none()
    }

    /// Has the system mount a disk that is plugged in. This is the only call
    /// that may open a window for a password.
    fn mount(&mut self, id: String) -> Task<Message> {
        let settings = self.settings();
        let volume = settings.and_then(|all| all.destination(&id)?.volume.clone());
        let Some(volume) = volume.filter(|_| self.home.mounting.is_none()) else {
            return Task::none();
        };
        self.home.mounting = Some(id);
        self.notice = None;
        background::once(move || mount(&volume)).map(|result| HomeMessage::Mounted(result).into())
    }

    /// Shows a folder as one copy has it.
    pub(super) fn see(
        &mut self,
        destination: String,
        snapshot: &str,
        folder: Option<String>,
    ) -> Task<Message> {
        if self.home.is_rescuing() {
            return self.wait_for_rescue();
        }
        self.home.panel = Panel::None;
        self.home.trace = None;
        self.home.search = None;
        self.home.cleaning = None;
        self.home.day.filter = None;
        if self
            .home
            .only
            .as_ref()
            .is_some_and(|only| *only != destination)
        {
            self.home.only = None;
        }
        self.home.focus_cards = false;
        let refreshed = self.refresh_past();
        self.home.past.choose_copy(snapshot);
        if self.home.snapshot() != Some(snapshot) {
            self.notice = Some(Notice::warning(t("copy_gone")));
            return refreshed;
        }
        let opened = self.open(folder);
        Task::batch([refreshed, opened])
    }

    /// A finished restore gives its place back to the button at the next
    /// choice.
    pub(super) fn forget_rescue(&mut self) {
        if let Rescue::Unsure(Doubt::LeaveOut {
            files: Weight::Asking(asking),
            ..
        }) = &self.home.rescue
        {
            asking.stop();
        }
        if !self.home.is_rescuing() {
            self.home.rescue = Rescue::Idle;
        }
    }

    pub(super) fn ask(&mut self, ids: Vec<String>, request: Request) -> Task<Message> {
        let (Some(places), Some((last, others))) = (self.places.clone(), ids.split_last()) else {
            return Task::none();
        };
        if matches!(self.activity, Activity::Running(_)) {
            return Task::none();
        }
        self.home.asked = Some(Instant::now());
        self.home.awaited = Some(Awaited::new(ids.clone(), request));
        self.notice = None;
        let (last, others) = (last.clone(), others.to_vec());
        background::once(move || {
            for id in &others {
                request::ask(&places, id, request)?;
            }
            request::start(&places, &last, request)
        })
        .map(|result| HomeMessage::Asked(result).into())
    }

    /// Tells how a task the user asked for ended, when nothing else on the
    /// screen does: waiting for a disk or for the keyring changes no state as
    /// long as the last copy is recent.
    pub(super) fn answer(&mut self) {
        let Some(awaited) = self.home.awaited.take_if(|_| self.home.asked.is_none()) else {
            return;
        };
        let Some(status) = self
            .status()
            .filter(|_| !matches!(self.activity, Activity::Running(_)))
        else {
            self.home.awaited = Some(awaited);
            return;
        };
        let job = match awaited.request {
            Request::Do(job) => job,
            Request::CopyAndEject => Job::Copy,
            // What it changes is on the screen.
            Request::Names => return,
        };
        let ended: Vec<_> = awaited
            .ids
            .iter()
            .filter_map(|id| Some((id, status.history.last(id, job)?)))
            .filter(|(_, entry)| entry.ended >= awaited.since)
            .collect();
        if let [(id, entry)] = ended.as_slice()
            && let Outcome::Failed(failure @ Failure::NoneMayGo { .. }) = &entry.outcome
        {
            let name = &status.settings.destination(id).map_or("", |one| &one.name);
            let notice = Notice::failure(failure);
            self.notice = Some(Notice {
                mood: Mood::Warning,
                what: about(name, &lower_first(&notice.what)),
                ..notice
            });
            return;
        }
        if ended.is_empty() {
            // Something to answer first stands beside what was agreed.
            if job == Job::Cleaning && !awaited.silent {
                return;
            }
            if awaited.silent {
                self.notice = Some(Notice {
                    mood: Mood::Warning,
                    what: t("not_started").to_string(),
                    todo: Some(t("not_started_todo").to_string()),
                    detail: None,
                    until: None,
                    left_out: Vec::new(),
                });
            } else {
                // Read before the pass wrote it down.
                self.home.awaited = Some(awaited);
            }
            return;
        }
        if let [(id, entry)] = ended.as_slice()
            && let Outcome::Cleaned { copies, bytes } = &entry.outcome
        {
            let name = &status.settings.destination(id).map_or("", |one| &one.name);
            self.notice = Some(Notice::information(&about(name, &cleaned(*copies, *bytes))));
            return;
        }
        let waits = ended.into_iter().find_map(|(id, entry)| {
            let name = &status.settings.destination(id)?.name;
            match &entry.outcome {
                Outcome::Failed(failure) if failure.is_wait() => Some((name, failure)),
                _ => None,
            }
        });
        if waits.is_none() && awaited.request == Request::CopyAndEject {
            self.notice = awaited.ids.first().and_then(|id| {
                let name = &status.settings.destination(id)?.name;
                Some(may_leave(name, status.left.get(id)?.how))
            });
            return;
        }
        if let Some((name, failure)) = waits {
            self.notice = Some(if *failure == Failure::Stopped {
                Notice::information(t("failure_stopped"))
            } else {
                let notice = Notice::failure(failure);
                Notice {
                    mood: Mood::Warning,
                    what: about(name, &lower_first(&notice.what)),
                    ..notice
                }
            });
        }
    }

    /// The name of the open folder and of those around it, from the first
    /// level down.
    pub fn trail(&self) -> Vec<(String, String)> {
        let folder = self.home.folder.as_deref();
        folder.map_or_else(Vec::new, |folder| self.trail_to(folder))
    }

    /// The same for any folder of the copy.
    pub fn trail_to(&self, folder: &str) -> Vec<(String, String)> {
        let roots = self.roots();
        if folder == steam::ALL {
            return vec![(folder_name(folder).to_string(), folder.to_string())];
        }
        let game = Self::game_around(&roots, folder);
        let root = roots
            .iter()
            .map(|root| root.path.as_str())
            .find(|root| is_inside(folder, root))
            .or(game.map(|game| game.path.as_str()))
            .unwrap_or(folder);
        let mut trail = match game {
            Some(game) => vec![
                (folder_name(steam::ALL).to_string(), steam::ALL.to_string()),
                (game.name.clone(), game.path.clone()),
            ],
            None => vec![(last_name(root).to_string(), root.to_string())],
        };
        let mut path = root.trim_end_matches('/').to_string();
        for name in folder[path.len()..]
            .split('/')
            .filter(|name| !name.is_empty())
        {
            path = format!("{path}/{name}");
            trail.push((name.to_string(), path.clone()));
        }
        trail
    }
}

/// What to say to someone who wants to take a disk away.
pub(super) fn may_leave(name: &str, how: Left) -> Notice {
    let vars = [("name", name)];
    match how {
        Left::Free => Notice {
            until: None,
            ..Notice::information(&t_with("notice_free", &vars))
        },
        Left::Gone => Notice::information(&t_with("disk_left", &vars)),
        Left::Busy | Left::Mounted | Left::Reading => Notice {
            mood: Mood::Warning,
            what: t_with("notice_busy", &vars),
            todo: Some(
                t(if how == Left::Reading {
                    "notice_reading_todo"
                } else {
                    "notice_busy_todo"
                })
                .to_string(),
            ),
            detail: None,
            until: None,
            left_out: Vec::new(),
        },
    }
}

/// Mounts a file system, on another thread.
fn mount(volume: &Volume) -> Result<(), Failure> {
    let mounted = udisks::mount(volume, true)?;
    // Another disk of the same number, or a folder that was moved.
    if repository::is_present(&volume.at(&mounted.point)) {
        Ok(())
    } else {
        Err(Failure::DestinationAbsent)
    }
}

/// What it takes to open a repository, on another thread.
#[derive(Clone)]
pub(super) struct Access {
    pub places: Places,
    settings: Settings,
    pub destination: Destination,
    repository: Option<Repository>,
}

impl Access {
    /// Keeps the disk mounted until it is dropped.
    pub fn reading(&self) -> Result<Option<Reading>, Failure> {
        Reading::start(&self.places, &self.destination.id)
    }

    /// The repository opened before, if its disk is still there.
    pub fn open(self, cancel: &Cancel) -> Result<Repository, Failure> {
        match self.repository {
            Some(repository) if repository.address.is_there() => Ok(repository),
            _ => run::open(&self.places, &self.settings, &self.destination, cancel),
        }
    }

    /// Lists the copies, and writes down which ones are missing.
    pub fn look(self, cancel: &Cancel) -> Result<Looked, Failure> {
        let id = self.destination.id.clone();
        let places = self.places.clone();
        // Before the list, see `Presence::take`.
        let history: History = files::read(&places.history())?;
        let before = Presence::load(&places, &id);
        let _reading = self.reading()?;
        let repository = self.open(cancel)?;
        let snapshots = repository.snapshots(cancel)?;
        let now = Timestamp::now();
        let known = before.as_ref().and_then(|before| before.space);
        let look = Presence {
            space: repository.space(cancel).unwrap_or(known),
            ..Presence::take(&history, &id, &snapshots, before.as_ref(), now)
        };
        if let Err(error) = look.save(&places, &id) {
            tracing::warn!("cannot save the last look at the copies: {error}");
        }
        Ok(Looked {
            repository,
            snapshots,
            changes_the_state: before.map_or(!look.gone.is_empty(), |one| one.gone != look.gone),
        })
    }
}

impl From<HomeMessage> for Message {
    fn from(message: HomeMessage) -> Self {
        Self::Home(message)
    }
}
