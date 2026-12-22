//! The main screen: the folders of a date, what is ticked, and the restore.

use super::past::{self, Past};
use super::ticks::Ticks;
use super::{App, Message, Notice, pick};
use crate::background::{self, Event};
use crate::engine::history::{FolderCount, Task as Job};
use crate::engine::messages::Snapshot;
use crate::engine::progress::{Activity, Amount};
use crate::engine::repository::{self, Node, NodeKind, Repository, is_inside, parent};
use crate::engine::restic::Cancel;
use crate::engine::restore::{self, Order, Restored, Unfinished};
use crate::engine::settings::{Destination, Settings};
use crate::engine::{Failure, Places, request, run};
use crate::i18n::{t, t_with};
use crate::ui::focus;
use crate::wording::date;
use crate::wording::state::last_name;
use iced::advanced::widget::operation::scrollable::AbsoluteOffset;
use iced::time::Instant;
use iced::widget::operation;
use iced::{Task, window};
use std::collections::HashMap;
use std::path::PathBuf;

/// The cards drawn at once. A folder can hold a hundred thousand files, and
/// each card costs a little at each frame.
const PAGE: usize = 240;
/// The rows of cards of a window so small that everything scrolls together:
/// the button and the timeline must not be a hundred rows away.
const ROWS: usize = 3;

#[derive(Debug)]
pub struct Home {
    /// The destination whose past is shown.
    pub destination: Option<String>,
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
    /// The user heard that the repository cannot be read. Once is enough: what
    /// the history knows is on the screen all the same.
    told: bool,
    pub ticks: Ticks,
    /// The open folder was reached with the keyboard.
    focus_cards: bool,
    /// Where the restored folder will appear.
    pub into: Option<PathBuf>,
    pub rescue: Rescue,
    /// The window to close when the restore has stopped.
    pub(super) closing: Option<window::Id>,
    /// The repository changed, or may have.
    pub stale: bool,
    /// The disk was there at the last reading.
    present: bool,
    /// How many cards of a large folder are drawn.
    pub limit: usize,
    /// The last row of cards is on the screen.
    pub at_end: bool,
    /// How many rows of cards show when the whole window scrolls.
    pub rows: usize,
    /// Opened once: it asks for the password.
    repository: Option<(String, Repository)>,
    pub panel: Panel,
    /// Since when a copy that was asked for has not started yet.
    pub asked: Option<Instant>,
}

impl Default for Home {
    fn default() -> Self {
        Self {
            destination: None,
            past: Past::default(),
            snapshots: HashMap::new(),
            folder: None,
            listings: HashMap::new(),
            counts: HashMap::new(),
            counting: None,
            told: false,
            ticks: Ticks::default(),
            focus_cards: false,
            into: None,
            rescue: Rescue::Idle,
            closing: None,
            stale: false,
            present: false,
            limit: PAGE,
            at_end: false,
            rows: ROWS,
            repository: None,
            panel: Panel::None,
            asked: None,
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
    /// The caches that are not in the copies.
    LeftOut,
    /// The recovery sheet of a destination.
    Sheet,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Listing {
    Loading,
    Ready(Vec<Node>),
    Failed(Failure),
}

#[derive(Debug, Default)]
pub enum Rescue {
    #[default]
    Idle,
    /// The files are counted before the first one is restored.
    Counting(Cancel),
    Running(Amount, Cancel),
    Done(Restored),
    Failed(Unfinished),
}

#[derive(Debug, Clone)]
pub enum HomeMessage {
    Show(String),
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
    StopRescue,
    ShowRescued,
    CopyNow,
    Ask(String, Job),
    Stop,
    Repository(String, Result<(Repository, Vec<Snapshot>), Failure>),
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
    pub path: String,
    /// `None` while they are counted, or when nobody can count them.
    pub files: Option<u64>,
    pub counting: bool,
    /// Chosen, and gone when this copy was made.
    pub missing: bool,
}

impl Home {
    /// The number of the copy the handle is on.
    fn snapshot(&self) -> Option<&str> {
        self.past.copy().map(|copy| copy.snapshot.as_str())
    }

    /// What the open folder holds on the chosen date.
    pub fn listing(&self) -> Option<&Listing> {
        let folder = self.folder.as_ref()?;
        self.listings
            .get(&(self.snapshot()?.to_string(), folder.clone()))
    }

    #[cfg(test)]
    pub(super) fn set_listing(&mut self, folder: &str, listing: Listing) {
        let snapshot = self.snapshot().unwrap().to_string();
        self.folder = Some(folder.to_string());
        self.listings
            .insert((snapshot, folder.to_string()), listing);
    }

    pub fn is_rescuing(&self) -> bool {
        matches!(self.rescue, Rescue::Counting(_) | Rescue::Running(..))
    }
}

impl App {
    /// The destination on the screen.
    pub fn shown(&self) -> Option<&Destination> {
        let id = self.home.destination.as_ref()?;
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
        let report = past::report(&status.history, &copy.snapshot);
        let counts: &[FolderCount] = match report {
            Some(report) if !report.folders.is_empty() => &report.folders,
            _ => self
                .home
                .counts
                .get(&copy.snapshot)
                .map_or(&[], Vec::as_slice),
        };
        let snapshot = self
            .home
            .destination
            .as_ref()
            .and_then(|id| self.home.snapshots.get(id))
            .and_then(|all| all.iter().find(|one| one.id == copy.snapshot));
        let paths: Vec<String> = match (counts.is_empty(), snapshot) {
            (false, _) => counts.iter().map(|count| count.path.clone()).collect(),
            (true, Some(snapshot)) => snapshot
                .paths
                .iter()
                .map(|path| repository::path_in_copy(path.as_ref()))
                .collect(),
            (true, None) => status
                .settings
                .folders
                .iter()
                .map(|folder| repository::path_in_copy(folder))
                .collect(),
        };
        let missing = report.map_or(&[][..], |report| &report.missing);

        let counting = self.home.counting.as_ref() == Some(&copy.snapshot);
        let there = paths.into_iter().map(|path| Root {
            files: past::folder_count(counts, &path).map(|count| count.files),
            path,
            counting,
            missing: false,
        });
        let gone = missing.iter().map(|path| Root {
            path: repository::path_in_copy(path.as_ref()),
            files: None,
            counting: false,
            missing: true,
        });
        // What calls for a look comes first.
        gone.chain(there).collect()
    }

    /// Follows a new reading of the history. The date and the ticks stay.
    pub(super) fn refresh_past(&mut self) -> Task<Message> {
        let Some(status) = self.status() else {
            return Task::none();
        };
        let ready = |id: &String| {
            status
                .destinations
                .iter()
                .any(|one| one.destination.id == *id)
        };
        let shown = self
            .home
            .destination
            .clone()
            .filter(ready)
            .or_else(|| Some(status.destinations.first()?.destination.id.clone()));
        let Some(id) = shown else {
            self.home.destination = None;
            self.home.past = Past::default();
            return Task::none();
        };

        let snapshots = self.home.snapshots.get(&id).map_or(&[][..], Vec::as_slice);
        let mut past = Past::new(&status.history, &id, snapshots, &self.now);
        let same = self.home.destination.as_ref() == Some(&id);
        if same {
            past.stay_where(&self.home.past);
        }
        let moved = past.copy().map(|copy| &copy.snapshot)
            != self.home.past.copy().map(|copy| &copy.snapshot);
        self.home.past = past;
        self.home.destination = Some(id);
        if moved { self.arrive() } else { Task::none() }
    }

    /// Is there something new to read in the repository? Asked at each reading
    /// of the state, and true once for a disk that was just plugged in.
    pub(super) fn needs_repository(&mut self) -> bool {
        let present = self
            .shown()
            .is_some_and(|one| repository::is_present(&one.path));
        let appeared = present && !self.home.present;
        self.home.present = present;
        std::mem::take(&mut self.home.stale) || appeared
    }

    /// Reads the list of copies in the repository on the screen. The history of
    /// this computer is not the last word: copies may come from another one.
    pub(super) fn read_repository(&self) -> Task<Message> {
        let Some(access) = self.access() else {
            return Task::none();
        };
        if !repository::is_present(&access.destination.path) {
            return Task::none();
        }
        let id = access.destination.id.clone();
        background::once(move || {
            let cancel = Cancel::default();
            let repository = access.open(&cancel)?;
            let snapshots = repository.snapshots(&cancel)?;
            Ok((repository, snapshots))
        })
        .map(move |result| HomeMessage::Repository(id.clone(), result).into())
    }

    fn access(&self) -> Option<Access> {
        let destination = self.shown()?.clone();
        Some(Access {
            repository: self
                .home
                .repository
                .as_ref()
                .filter(|(id, _)| *id == destination.id)
                .map(|(_, repository)| repository.clone()),
            places: self.places.clone()?,
            settings: self.settings()?.clone(),
            destination,
        })
    }

    pub(super) fn update_home(&mut self, message: HomeMessage) -> Task<Message> {
        match message {
            HomeMessage::Show(id) => {
                self.home.destination = Some(id);
                self.home.repository = None;
                self.home.past = Past::default();
                self.home.folder = None;
                self.home.ticks.clear();
                self.needs_repository();
                let read = self.read_repository();
                Task::batch([self.refresh_past(), read])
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
                self.open(folder)
            }
            HomeMessage::Open(path) => {
                self.home.focus_cards = true;
                self.open(Some(path))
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
            HomeMessage::Rescue => self.start_rescue(),
            HomeMessage::StopRescue => {
                if let Rescue::Counting(cancel) | Rescue::Running(_, cancel) = &self.home.rescue {
                    cancel.stop();
                }
                Task::none()
            }
            HomeMessage::ShowRescued => {
                let folder = match &self.home.rescue {
                    Rescue::Done(done) => Some(done.folder.clone()),
                    Rescue::Failed(unfinished) => unfinished.kept.clone(),
                    _ => None,
                };
                if let Some(folder) = folder {
                    self.show_folder(&folder);
                }
                Task::none()
            }
            HomeMessage::CopyNow => {
                let ids = self.status().map_or_else(Vec::new, |status| {
                    let ready = status.destinations.iter().map(|one| &one.destination);
                    let there: Vec<_> = ready
                        .clone()
                        .filter(|one| repository::is_present(&one.path))
                        .collect();
                    // With no disk at all, the pass says which one is missing.
                    let asked = if there.is_empty() {
                        ready.collect()
                    } else {
                        there
                    };
                    asked.into_iter().map(|one| one.id.clone()).collect()
                });
                self.ask(ids, Job::Copy)
            }
            HomeMessage::Ask(id, job) => self.ask(vec![id], job),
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
                    self.notice = Some(Notice::failure(&failure));
                }
                Task::none()
            }
            HomeMessage::Repository(id, result) => {
                match result {
                    Ok((repository, snapshots)) => {
                        self.home.snapshots.insert(id.clone(), snapshots);
                        self.home.repository = Some((id, repository));
                    }
                    Err(failure) => self.repository_unread(&failure),
                }
                let refreshed = self.refresh_past();
                Task::batch([refreshed, self.count_files()])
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
                        self.home.repository = Some((destination, repository));
                        Listing::Ready(nodes)
                    }
                    Err(failure) => Listing::Failed(failure),
                };
                self.home.listings.insert((snapshot, folder), listing);
                self.focus_cards()
            }
            HomeMessage::Rescued(event) => {
                self.follow_rescue(event);
                match self.home.closing {
                    Some(id) if !self.home.is_rescuing() => window::close(id),
                    _ => Task::none(),
                }
            }
        }
    }

    /// Moves the handle. The folder that is open stays open, at the new date.
    fn travel(&mut self, to: impl FnOnce(&mut Past)) -> Task<Message> {
        if self.home.is_rescuing() {
            self.notice = Some(Notice::information(t("rescue_first")));
            return Task::none();
        }
        let before = self.home.past.copy().map(|copy| copy.snapshot.clone());
        to(&mut self.home.past);
        if self.home.past.copy().map(|copy| &copy.snapshot) == before.as_ref() {
            return Task::none();
        }
        self.forget_rescue();
        self.arrive()
    }

    /// What a new date changes. The folders of the first level keep their tick:
    /// they are the same ones at another date. What was ticked deeper is not
    /// known to exist there.
    fn arrive(&mut self) -> Task<Message> {
        let roots = self.roots();
        let kept = |path: &str| roots.iter().any(|root| root.path == path && !root.missing);
        if self.home.ticks.retain(kept) {
            self.notice = Some(Notice::information(t("ticks_lost")));
        }

        Task::batch([self.list(), self.count_files()])
    }

    /// Counts the files of the chosen copy, when this computer did not make it.
    fn count_files(&mut self) -> Task<Message> {
        let unknown: Vec<_> = self
            .roots()
            .into_iter()
            .filter(|root| !root.missing)
            .collect();
        if unknown
            .iter()
            .all(|root| root.files.is_some() || root.counting)
        {
            return Task::none();
        }
        let (Some(snapshot), Some(access)) =
            (self.home.snapshot().map(str::to_string), self.access())
        else {
            return Task::none();
        };
        if access.repository.is_none() {
            return Task::none();
        }
        self.home.counting = Some(snapshot.clone());
        let paths: Vec<_> = unknown.into_iter().map(|root| root.path).collect();
        let of = snapshot.clone();
        background::once(move || {
            let cancel = Cancel::default();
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

    fn open(&mut self, folder: Option<String>) -> Task<Message> {
        self.home.folder = folder;
        self.home.limit = PAGE;
        self.home.rows = ROWS;
        self.home.at_end = false;
        self.forget_rescue();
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
        let is_root = self.roots().iter().any(|root| root.path == folder);
        self.open(parent(&folder).filter(|_| !is_root).map(str::to_string))
    }

    /// Reads the open folder, unless it was already read.
    fn list(&mut self) -> Task<Message> {
        let (Some(folder), Some(snapshot)) = (
            self.home.folder.clone(),
            self.home.snapshot().map(str::to_string),
        ) else {
            return Task::none();
        };
        let known = self
            .home
            .listings
            .get(&(snapshot.clone(), folder.clone()))
            .is_some_and(|listing| !matches!(listing, Listing::Failed(_)));
        let Some(access) = self.access().filter(|_| !known) else {
            return Task::none();
        };
        self.home
            .listings
            .insert((snapshot.clone(), folder.clone()), Listing::Loading);

        let destination = access.destination.id.clone();
        let (of, inside) = (snapshot.clone(), folder.clone());
        background::once(move || {
            let cancel = Cancel::default();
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

    fn tick(&mut self, path: &str, kind: NodeKind) {
        if self.home.is_rescuing() {
            return;
        }
        self.forget_rescue();
        let Some(snapshot) = self.home.snapshot().map(str::to_string) else {
            return;
        };
        let listings = &self.home.listings;
        self.home.ticks.toggle(path, kind, |folder| {
            match listings.get(&(snapshot.clone(), folder.to_string()))? {
                Listing::Ready(nodes) => Some(nodes),
                Listing::Loading | Listing::Failed(_) => None,
            }
        });
    }

    fn toggle_panel(&mut self, panel: Panel) -> Task<Message> {
        let closes = self.home.panel == panel;
        self.home.panel = if closes { Panel::None } else { panel };
        self.sheet = None;
        if self.home.panel == Panel::LeftOut {
            self.see_caches();
        }
        Task::none()
    }

    /// A finished restore gives its place back to the button at the next
    /// choice.
    fn forget_rescue(&mut self) {
        if !self.home.is_rescuing() {
            self.home.rescue = Rescue::Idle;
        }
    }

    fn start_rescue(&mut self) -> Task<Message> {
        if self.home.ticks.is_empty() || self.home.is_rescuing() {
            return Task::none();
        }
        let (Some(access), Some(copy), Some(day), Some(into)) = (
            self.access(),
            self.home.past.copy(),
            self.home.past.date(),
            self.rescue_place(),
        ) else {
            return Task::none();
        };
        let order = Order {
            snapshot: copy.snapshot.clone(),
            items: self.home.ticks.paths(),
            into,
            name: t_with("rescue_name", &[("day", &date::day(day, self.now.date()))]),
            unfinished: t("rescue_unfinished").to_string(),
        };
        let cancel = Cancel::default();
        self.home.rescue = Rescue::Counting(cancel.clone());
        self.notice = None;
        background::run(move |progress| {
            let repository = access.open(&cancel)?;
            restore::restore(&repository, &order, &cancel, |amount| progress.send(amount))
        })
        .map(|event| HomeMessage::Rescued(event).into())
    }

    /// The folder that will receive the new one: the one the user chose, the
    /// downloads, or the home folder.
    pub fn rescue_place(&self) -> Option<PathBuf> {
        self.home
            .into
            .clone()
            .or_else(|| dirs::download_dir().filter(|folder| folder.is_dir()))
            .or_else(dirs::home_dir)
    }

    fn follow_rescue(&mut self, event: Event<Amount, Result<Restored, Unfinished>>) {
        let cancel = match &self.home.rescue {
            Rescue::Counting(cancel) | Rescue::Running(_, cancel) => cancel.clone(),
            _ => return,
        };
        self.home.rescue = match event {
            Event::Progress(amount) => Rescue::Running(amount, cancel),
            Event::Done(Ok(done)) => {
                self.home.ticks.clear();
                Rescue::Done(done)
            }
            Event::Done(Err(unfinished)) if unfinished.failure == Failure::Stopped => {
                self.notice = Some(Notice::information(t("rescue_stopped")));
                Rescue::Idle
            }
            Event::Done(Err(unfinished)) => {
                self.notice = Some(Notice::rescue(&unfinished));
                Rescue::Failed(unfinished)
            }
        };
    }

    pub(super) fn ask(&mut self, ids: Vec<String>, job: Job) -> Task<Message> {
        let (Some(places), Some((last, others))) = (self.places.clone(), ids.split_last()) else {
            return Task::none();
        };
        if matches!(self.activity, Activity::Running(_)) {
            return Task::none();
        }
        self.home.asked = Some(Instant::now());
        self.notice = None;
        let (last, others) = (last.clone(), others.to_vec());
        background::once(move || {
            for id in &others {
                request::ask(&places, id, job)?;
            }
            request::start(&places, &last, job)
        })
        .map(|result| HomeMessage::Asked(result).into())
    }

    /// The name of the open folder and of those around it, from the first
    /// level down.
    pub fn trail(&self) -> Vec<(String, String)> {
        let Some(folder) = &self.home.folder else {
            return Vec::new();
        };
        let roots = self.roots();
        let root = roots
            .iter()
            .map(|root| root.path.as_str())
            .find(|root| is_inside(folder, root))
            .unwrap_or(folder);
        let mut trail = vec![(last_name(root).to_string(), root.to_string())];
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

/// What it takes to open a repository, on another thread.
struct Access {
    places: Places,
    settings: Settings,
    destination: Destination,
    repository: Option<Repository>,
}

impl Access {
    /// The repository opened before, if its disk is still there.
    fn open(self, cancel: &Cancel) -> Result<Repository, Failure> {
        match self.repository {
            Some(repository) if repository::is_present(&repository.address) => Ok(repository),
            _ => run::open(&self.places, &self.settings, &self.destination, cancel),
        }
    }
}

impl From<HomeMessage> for Message {
    fn from(message: HomeMessage) -> Self {
        Self::Home(message)
    }
}
