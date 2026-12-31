//! The window: its state, and what each message does. The drawing is in
//! [`crate::view`].

pub mod cleaning;
pub mod copies;
pub mod day;
#[cfg(test)]
pub(crate) mod driver;
pub mod home;
pub mod outside;
pub mod past;
mod pick;
pub mod practice;
pub mod put_back;
#[cfg(test)]
mod redraw_tests;
pub mod rescue;
#[cfg(test)]
pub(crate) mod sample;
pub mod search;
pub mod server;
pub mod setup;
pub mod sheet;
#[cfg(test)]
mod shots;
pub mod show;
#[cfg(test)]
mod tests;
pub mod ticks;
pub mod trace;

use crate::background;
use crate::engine::caches::Scan;
use crate::engine::disk::Space;
use crate::engine::due;
use crate::engine::exclusion::Exclusion;
use crate::engine::history::History;
use crate::engine::outside::{Place, Sizes, Surroundings};
use crate::engine::presence::Presence;
use crate::engine::progress::{self, Activity};
use crate::engine::repository;
use crate::engine::restore::Unfinished;
use crate::engine::schedule::Schedule;
use crate::engine::settings::{Destination, Settings};
use crate::engine::status::Status;
use crate::engine::volume::{Devices, Standing, Volume};
use crate::engine::{Failure, Places, catalogue, disk, files, keyring, request, sources};
use crate::i18n::{self, t, t_with};
use crate::preferences::{self, Language, Prefs};
use crate::ui::focus;
use crate::ui::hear::Hear;
use crate::wording::state::Mood;
use crate::{single_instance, view, wording};
use cleaning::CleaningMessage;
use colony_ui::preferences::Change;
use colony_ui::theme::{active_palette, effective_accent};
use copies::{Copies, CopiesMessage};
use day::DayMessage;
use home::{Home, HomeMessage, Panel};
use iced::keyboard::{self, Key, key::Named};
use iced::time::{self, Duration, Instant};
use iced::{Element, Event, Subscription, Task, Theme, event, window};
use jiff::{Timestamp, ZonedDateTime};
use outside::{Outside, OutsideMessage};
use practice::{PracticeMessage, PracticeView};
use put_back::PutBackMessage;
use rescue::Rescue;
use search::SearchMessage;
use server::ServerMessage;
use setup::{Setup, SetupMessage};
use sheet::{SheetMessage, SheetView};
use show::ShowMessage;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use trace::TraceMessage;

pub struct App {
    pub prefs: Prefs,
    /// Where preferences are saved. `None` keeps them in memory: in the tests,
    /// and on a system without a configuration folder.
    pub prefs_path: Option<PathBuf>,
    pub preferences_open: bool,
    /// The selected Preferences category, an index into the category list.
    pub category: usize,
    /// The open sections of the Preferences page, by key.
    pub expanded: HashSet<String>,
    pub copies: Copies,

    /// `None` keeps the engine out of reach: in the tests, and on a system
    /// without a home folder.
    pub places: Option<Places>,
    /// The timer this window repairs. `None` where there is none to touch, as
    /// in the tests.
    pub schedule: Option<Schedule>,
    pub now: ZonedDateTime,
    pub page: Page,
    /// `None` until the first reading.
    pub status: Option<Result<Box<Status>, Failure>>,
    /// The work under way, looked at more often than the rest.
    pub activity: Activity,
    pub around: Around,
    pub home: Home,
    /// What is chosen on the page of what is not in the copies.
    pub outside: Outside,
    /// The recovery sheet on the screen.
    pub sheet: Option<SheetView>,
    /// The password of a sheet, typed to prove that it can be read.
    pub practice: Option<PracticeView>,
    pub notice: Option<Notice>,
    /// The file someone asked to see, until the copies are read.
    to_show: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub enum Page {
    #[default]
    Home,
    Setup(Box<Setup>),
}

/// What the disks say, read with the state: a disk that sleeps would freeze the
/// window if it were asked while drawing.
#[derive(Debug, Clone, Default)]
pub struct Around {
    /// What the last copy met in the chosen folders.
    pub scan: Scan,
    /// The chosen folders that are not there.
    pub gone: HashSet<PathBuf>,
    /// Everything that is not in the copies.
    pub outside: Vec<Place>,
    /// The disk that receives the copies and holds the games too, by its name.
    pub games_beside: Option<String>,
    /// The names of the games of this computer, by the path of their saves
    /// inside a copy.
    pub games: HashMap<String, String>,
    /// The size of the disk of each destination and what is free, by id. The
    /// last one known for a disk that is not there.
    pub space: HashMap<String, Space>,
    /// The destinations whose copies are there, by id. `None` before the first
    /// reading.
    pub here: Option<HashSet<String>>,
    /// Where the disks of the others are, by id.
    pub standing: HashMap<String, Standing>,
    /// What the lists of names take on the disk of this computer.
    pub names_size: u64,
    /// The file systems the settings do not know yet, by id.
    pub volumes: Vec<(String, Volume)>,
}

impl Around {
    fn read(places: &Places, status: Option<&Status>) -> Self {
        let settings = status.map(|status| &status.settings);
        let scan = Scan::load(places).unwrap_or_else(|error| {
            tracing::warn!("cannot read the skipped caches: {error}");
            Scan::default()
        });
        let folders = settings.map_or(&[][..], |settings| &settings.folders);
        let destinations = settings.map_or(&[][..], |settings| &settings.destinations);
        let nothing = History::default();
        let history = status.map_or(&nothing, |status| &status.history);
        let surroundings = Surroundings::now(history);
        let is_here = |one: &Destination| one.address.is_there();
        let on_disk = |one: &Destination| one.address.folder().map(Path::to_path_buf);
        let devices = Devices::default();
        let saves = &surroundings.steam.saves;
        let disks_of_games: HashSet<String> = saves
            .iter()
            .map(|one| &one.library)
            .collect::<HashSet<_>>()
            .into_iter()
            .filter_map(|library| Some(disk::of(library)?.name))
            .collect();
        let shares_a_disk = |one: &&Destination| {
            let disk = on_disk(one).and_then(|folder| disk::of(&folder));
            disk.is_some_and(|disk| disks_of_games.contains(&disk.name))
        };
        Self {
            outside: settings.map_or_else(Vec::new, |settings| {
                let sizes = Sizes::load(places);
                let now = Timestamp::now();
                crate::engine::outside::list(settings, &surroundings, &scan, &sizes, now)
            }),
            games_beside: destinations
                .iter()
                .find(shares_a_disk)
                .map(|one| one.name.clone()),
            games: saves
                .iter()
                .map(|one| (repository::path_in_copy(&one.path), one.game.clone()))
                .collect(),
            standing: destinations
                .iter()
                .filter(|one| !is_here(one))
                .filter_map(|one| Some((one.id.clone(), devices.standing(one.volume.as_ref()?))))
                .collect(),
            volumes: destinations
                .iter()
                .filter(|one| one.is_ready() && is_here(one))
                .filter_map(|one| {
                    let now = devices.volume_of(one.address.folder()?)?;
                    let is_known = one.volume.as_ref().is_some_and(|old| old.is_same(&now));
                    (!is_known).then(|| (one.id.clone(), now))
                })
                .collect(),
            names_size: catalogue::size(places),
            scan,
            gone: folders
                .iter()
                .filter(|one| !one.is_dir())
                .cloned()
                .collect(),
            space: destinations
                .iter()
                .filter_map(|one| {
                    let now = on_disk(one).filter(|_| is_here(one));
                    let now = now.and_then(|folder| disk::space(&folder));
                    let seen = || Presence::load(places, &one.id)?.space;
                    Some((one.id.clone(), now.or_else(seen)?))
                })
                .collect(),
            here: Some(
                destinations
                    .iter()
                    .filter(|one| is_here(one))
                    .map(|one| one.id.clone())
                    .collect(),
            ),
        }
    }
}

/// A word to the user, over the bottom of the window until it is closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub mood: Mood,
    pub what: String,
    pub todo: Option<String>,
    /// The words of the system, to copy into a report.
    pub detail: Option<String>,
    /// When it leaves on its own. `None` for what must be read.
    pub until: Option<Instant>,
    /// The rules this is about, which can be taken away again.
    pub left_out: Vec<Exclusion>,
}

impl Notice {
    /// A confirmation, which leaves after a few seconds.
    pub fn information(what: &str) -> Self {
        const LASTS: Duration = Duration::from_secs(7);
        Self {
            mood: Mood::Safe,
            what: what.to_string(),
            todo: None,
            detail: None,
            until: Some(Instant::now() + LASTS),
            left_out: Vec::new(),
        }
    }

    /// Something the user should know, which stays until it is closed.
    pub fn warning(what: &str) -> Self {
        Self {
            mood: Mood::Warning,
            until: None,
            ..Self::information(what)
        }
    }

    pub fn failure(failure: &Failure) -> Self {
        let explanation = wording::explain_here(failure);
        Self {
            mood: Mood::Danger,
            what: explanation.what,
            todo: Some(explanation.todo),
            detail: explanation.detail,
            until: None,
            left_out: Vec::new(),
        }
    }

    fn not_saved(error: &io::Error) -> Self {
        Self {
            mood: Mood::Danger,
            what: t("change_not_saved").to_string(),
            todo: Some(t("change_not_saved_todo").to_string()),
            detail: Some(error.to_string()),
            until: None,
            left_out: Vec::new(),
        }
    }

    /// What is left of a restore that did not finish.
    fn rescue(unfinished: &Unfinished) -> Self {
        let mut notice = Self::failure(&unfinished.failure);
        match unfinished.failure {
            Failure::DiskFull => notice.todo = Some(t("rescue_elsewhere").to_string()),
            Failure::ReadOnly => notice.todo = Some(t("rescue_other_place").to_string()),
            _ => {}
        }
        if let Some(kept) = &unfinished.kept {
            let folder = kept.display().to_string();
            notice.todo = Some(t_with("rescue_kept", &[("folder", &folder)]));
        }
        if !unfinished.files.is_empty() {
            notice.detail = Some(unfinished.files.join("\n"));
        }
        notice
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Sent by the program's name, by the page's Close button and by a key.
    TogglePreferences,
    Category(usize),
    ToggleSection(&'static str),
    Preference(Change),
    Language(Language),
    Copies(CopiesMessage),
    Cleaning(CleaningMessage),

    Read(Result<Box<Status>, Failure>, Box<Around>),
    /// Every minute: the time passes, and the timer works on its own.
    Minute,
    /// Reads everything again, the repository too.
    Again,
    /// The window is asked to close.
    Close,
    /// Looks at the work under way.
    Look,
    Home(HomeMessage),
    Outside(OutsideMessage),
    /// A key that acts on the main screen, wherever the user is.
    Shortcut(HomeMessage),
    Day(DayMessage),
    Trace(TraceMessage),
    Search(SearchMessage),
    PutBack(PutBackMessage),
    Setup(Box<SetupMessage>),
    Server(ServerMessage),
    Sheet(SheetMessage),
    Practice(PracticeMessage),
    Show(ShowMessage),

    Focus(bool),
    /// Letters typed on the main screen, where no field took them.
    Typed(String),
    Escape,
    /// Escape in a text field, which only leaves the field on its own.
    LeaveField,
    CopyText(String),
    ShowFile(PathBuf),
    DismissNotice,
}

impl Default for App {
    fn default() -> Self {
        Self {
            prefs: Prefs::default(),
            prefs_path: None,
            preferences_open: false,
            category: 0,
            expanded: HashSet::new(),
            copies: Copies::default(),
            places: None,
            schedule: None,
            now: ZonedDateTime::now(),
            page: Page::Home,
            status: None,
            activity: Activity::Idle,
            around: Around::default(),
            home: Home::default(),
            outside: Outside::default(),
            sheet: None,
            practice: None,
            notice: None,
            to_show: None,
        }
    }
}

impl App {
    /// The state at launch, with the saved preferences in effect before the
    /// first frame is drawn.
    /// `file` is the one to show, for `providence show`.
    pub fn boot(file: Option<PathBuf>) -> (Self, Task<Message>) {
        let prefs_path = preferences::file_path();
        let loaded = prefs_path
            .as_deref()
            .map_or(Ok(Prefs::default()), preferences::load);
        let (prefs, error) = match loaded {
            Ok(prefs) => (prefs, None),
            Err(error) => (Prefs::default(), Some(error)),
        };
        // Before the notice below, so it is written in the chosen language.
        prefs.apply();

        let (places, status) = match Places::of_user() {
            Ok(places) => (Some(places), None),
            Err(error) => (None, Some(Err(error.into()))),
        };
        let app = Self {
            notice: error.map(|error| {
                tracing::warn!("cannot read the preferences: {error}");
                Notice {
                    mood: Mood::Warning,
                    what: t("preferences_load_failed").to_string(),
                    todo: None,
                    detail: Some(error),
                    until: None,
                    left_out: Vec::new(),
                }
            }),
            prefs,
            prefs_path,
            places,
            schedule: Schedule::of_user()
                .inspect_err(|error| tracing::warn!("no timer: {error}"))
                .ok(),
            status,
            to_show: file,
            ..Self::default()
        };
        // The keyring first: everything that opens a repository needs it.
        let start = background::once(keyring::connect).discard();
        let read = app.read_status();
        let recovered = app.recover_put_back();
        (app, start.chain(read).chain(recovered))
    }

    pub fn status(&self) -> Option<&Status> {
        match &self.status {
            Some(Ok(status)) => Some(status),
            _ => None,
        }
    }

    pub fn settings(&self) -> Option<&Settings> {
        self.status().map(|status| &status.settings)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TogglePreferences => return self.toggle_preferences(),
            Message::Category(index) => self.category = index,
            Message::ToggleSection(key) => {
                if !self.expanded.remove(key) {
                    self.expanded.insert(key.to_string());
                }
            }
            Message::Preference(change) => {
                self.prefs.standard.update(change);
                if matches!(change, Change::Theme { .. }) {
                    self.notice = Some(Notice::information(t("theme_applied")));
                }
                self.save_preferences();
            }
            Message::Language(language) => {
                self.prefs.language = language;
                i18n::set_locale(language.locale());
                self.save_preferences();
            }
            Message::Copies(message) => return self.update_copies(message),
            Message::Cleaning(message) => return self.update_cleaning(message),
            Message::Read(result, around) => {
                let before = std::mem::replace(&mut self.around, *around);
                let followed = self.follow(result, before.here.as_ref());
                return Task::batch([followed, self.welcome(&before), self.learn_volumes()]);
            }
            Message::Minute => return self.read_status(),
            Message::Again => {
                self.home.stale = true;
                return self.read_status();
            }
            Message::Close => return self.close(),
            Message::Look => return self.look(),
            Message::Home(message) => return self.update_home(message),
            Message::Outside(message) => return self.update_outside(message),
            Message::Shortcut(message) => {
                // The question about old copies stands where the folders were.
                let is_free = self.home.cleaning.is_none()
                    || matches!(
                        message,
                        HomeMessage::Step(_)
                            | HomeMessage::Month(_)
                            | HomeMessage::First
                            | HomeMessage::Last
                            | HomeMessage::Panel(_)
                    );
                let is_on_screen = matches!(self.page, Page::Home)
                    && is_free
                    && !self.preferences_open
                    && match self.home.panel {
                        Panel::None => true,
                        Panel::Outside if matches!(message, HomeMessage::Up) => true,
                        // The versions follow each other on the whole window too.
                        Panel::Look => !matches!(message, HomeMessage::Up),
                        _ => matches!(message, HomeMessage::Panel(_)),
                    };
                if is_on_screen {
                    return self.update_home(message);
                }
            }
            Message::Day(message) => return self.update_day(message),
            Message::Trace(message) => return self.update_trace(message),
            Message::Search(message) => return self.update_search(message),
            Message::PutBack(message) => return self.update_put_back(message),
            Message::Setup(message) => return self.update_setup(*message),
            Message::Server(message) => return self.update_server(message),
            Message::Sheet(message) => return self.update_sheet(message),
            Message::Practice(message) => return self.update_practice(message),
            Message::Show(message) => return self.update_show(message),
            Message::Focus(forward) => return focus::step(forward),
            Message::Typed(text) => return self.type_on_screen(text),
            Message::Escape => return self.escape(),
            Message::LeaveField if self.search().is_some() && !self.preferences_open => {
                self.close_search();
            }
            Message::LeaveField => {}
            Message::CopyText(text) => return iced::clipboard::write(text),
            Message::ShowFile(path) => self.show_folder(&path),
            Message::DismissNotice => self.notice = None,
        }
        Task::none()
    }

    fn toggle_preferences(&mut self) -> Task<Message> {
        self.preferences_open = !self.preferences_open;
        // The copies are what this program is about.
        self.category = view::COPIES;
        self.expanded.clear();
        self.copies = Copies::default();
        self.notice = None;
        if self.preferences_open {
            self.look_at_restic()
        } else {
            // A list left empty leads to the first question again.
            self.read_status()
        }
    }

    /// Is the main screen in front, with nothing over it?
    fn is_home(&self) -> bool {
        matches!(self.page, Page::Home) && !self.preferences_open && self.home.panel == Panel::None
    }

    /// `H` shows the versions of the file that is chosen, or closes them. Any other letter
    /// begins a search, and takes along an `H` typed just before it: that was the first
    /// letter of a word.
    fn type_on_screen(&mut self, text: String) -> Task<Message> {
        const MOMENT: Duration = Duration::from_millis(1200);
        if !self.is_home() || self.home.cleaning.is_some() {
            return Task::none();
        }
        let held = self.home.held_letter.take();
        if text.eq_ignore_ascii_case("h") {
            let is_open = self.home.trace.is_some();
            if is_open || self.ticked_file().is_some() {
                self.home.held_letter = Some((Instant::now(), text));
                return if is_open {
                    self.close_trace()
                } else {
                    self.update(TraceMessage::Open.into())
                };
            }
        }
        let held = held.filter(|(at, _)| at.elapsed() < MOMENT);
        let word = held.map_or_else(String::new, |(_, letter)| letter) + &text;
        self.update(SearchMessage::Begin(word).into())
    }

    /// Closes what is on top, one thing at a time. It never stops a copy.
    fn escape(&mut self) -> Task<Message> {
        if self.notice.take().is_some() {
            Task::none()
        } else if self.preferences_open {
            self.toggle_preferences()
        } else if let Page::Setup(setup) = &mut self.page {
            if setup.caches_open {
                setup.caches_open = false;
            }
            Task::none()
        } else if self.home.comparison.is_some() {
            self.update(PutBackMessage::EndComparison.into())
        } else if matches!(self.home.rescue, Rescue::Unsure(_)) && self.is_home() {
            self.update(HomeMessage::NeverMind.into())
        } else if matches!(self.home.rescue, Rescue::Asking(_)) {
            self.update(PutBackMessage::GiveUp.into())
        } else if self.home.panel == Panel::Outside {
            self.update(HomeMessage::Up.into())
        } else if self.home.panel != Panel::None {
            self.home.panel = Panel::None;
            self.sheet = None;
            self.practice = None;
            Task::none()
        } else if self.home.cleaning.is_some() {
            self.leave_cleaning()
        } else if self.home.is_inside() {
            self.update(HomeMessage::Up.into())
        } else {
            self.update(DayMessage::Close.into())
        }
    }

    /// Reads the settings, the history and the timer on another thread.
    pub(crate) fn read_status(&self) -> Task<Message> {
        let Some(places) = self.places.clone() else {
            return Task::none();
        };
        background::once(move || {
            let status = Status::read(&places, &ZonedDateTime::now()).map(Box::new);
            let read = status.as_ref().ok().map(Box::as_ref);
            let around = Box::new(Around::read(&places, read));
            (status, around)
        })
        .map(|(status, around)| Message::Read(status, around))
    }

    /// Takes a new reading of the state.
    fn follow(
        &mut self,
        result: Result<Box<Status>, Failure>,
        before: Option<&HashSet<String>>,
    ) -> Task<Message> {
        self.now = ZonedDateTime::now();
        let first = !matches!(self.status, Some(Ok(_)));
        if let Ok(status) = &result {
            self.activity = status.activity.clone();
        }
        self.status = Some(result);
        let Some(settings) = self.settings() else {
            return Task::none();
        };
        if !settings.is_ready() {
            return match self.page {
                Page::Setup(_) => Task::none(),
                Page::Home if self.preferences_open => Task::none(),
                Page::Home => {
                    let settings = settings.clone();
                    self.begin_setup(settings)
                }
            };
        }
        if matches!(self.page, Page::Setup(_)) {
            return Task::none();
        }
        self.answer();
        let mut tasks = vec![self.refresh_past()];
        let ids = self.unread_repositories(before);
        tasks.push(self.read_repositories(ids));
        tasks.push(self.show_file());
        // A copy that has just ended has new names.
        tasks.push(self.look_for());
        if first {
            // Once at each launch: Colony may have moved the program since.
            tasks.push(self.follow_schedule());
        }
        Task::batch(tasks)
    }

    /// Starts a pass for a disk that was plugged in while the window is open. The
    /// timer may be an hour away, and the disk gone before that. The pass decides
    /// what to do there: nobody asked for a copy, and a game may be running.
    fn welcome(&mut self, before: &Around) -> Task<Message> {
        // A copy the user has just asked for may not run yet.
        if matches!(self.page, Page::Setup(_)) || self.home.asked.is_some() {
            return Task::none();
        }
        let ids = self.arrived(before);
        // On a new computer the folders may only be in the copies yet.
        let has_files = || {
            let settings = self.settings();
            settings.is_some_and(|settings| !sources::expected(settings).is_empty())
        };
        let Some(places) = self
            .places
            .clone()
            .filter(|_| !ids.is_empty() && has_files())
        else {
            return Task::none();
        };
        background::once(move || request::wake(&places))
            .map(|result| HomeMessage::Asked(result).into())
    }

    /// Writes down the file system of each disk the first time it is there, and
    /// has the copies start when it is plugged in.
    fn learn_volumes(&mut self) -> Task<Message> {
        let found = std::mem::take(&mut self.around.volumes);
        if found.is_empty() || matches!(self.page, Page::Setup(_)) {
            return Task::none();
        }
        let saved = self.change(move |settings| {
            for (id, volume) in &found {
                let mut all = settings.destinations.iter_mut();
                if let Some(one) = all.find(|one| one.id == *id) {
                    one.volume = Some(volume.clone());
                }
            }
        });
        Task::batch([saved, self.follow_schedule()])
    }

    /// The destinations that were not there at the last reading and are due.
    fn arrived(&self, before: &Around) -> Vec<String> {
        let (Some(status), Some(before_here), Some(here)) =
            (self.status(), &before.here, &self.around.here)
        else {
            return Vec::new();
        };
        if !status.settings.automatic {
            return Vec::new();
        }
        // Nobody mounts a disk on some desktops. The pass then does.
        let is_there = |here: &HashSet<String>, around: &Around, id: &String| {
            here.contains(id) || around.standing.get(id) == Some(&Standing::Plugged)
        };
        let has_arrived = |one: &&Destination| {
            is_there(here, &self.around, &one.id) && !is_there(before_here, before, &one.id)
        };
        let arrived: Vec<_> = status
            .destinations
            .iter()
            .map(|one| &one.destination)
            .filter(has_arrived)
            .collect();
        if arrived.is_empty() {
            return Vec::new();
        }
        let folders = sources::expected(&status.settings);
        arrived
            .into_iter()
            .filter(|one| due::copy_is_due(one, &status.history, &folders, &self.now))
            .map(|one| one.id.clone())
            .collect()
    }

    /// Closes the window, once a restore under way has stopped and removed what
    /// it had started: a folder half full would look like files that are back.
    /// A copy goes on, it is not the work of the window.
    fn close(&mut self) -> Task<Message> {
        if self.home.is_rescuing() {
            self.home.closing = true;
            return self.update_home(HomeMessage::StopRescue);
        }
        close_window()
    }

    fn look(&mut self) -> Task<Message> {
        const PATIENCE: Duration = Duration::from_secs(20);
        self.now = ZonedDateTime::now();
        let over = |notice: &Notice| notice.until.is_some_and(|until| until <= Instant::now());
        self.notice.take_if(|notice| over(notice));
        let Some(places) = &self.places else {
            return Task::none();
        };
        let come = match single_instance::called(places) {
            Some(call) => {
                self.to_show = call.file.or(self.to_show.take());
                Task::batch([come_forward(), self.show_file()])
            }
            None => Task::none(),
        };
        let Some(places) = &self.places else {
            return come;
        };
        if matches!(self.page, Page::Setup(_)) {
            return Task::batch([come, self.look_for_disks()]);
        }
        let before = std::mem::replace(&mut self.activity, progress::activity(places));
        let running = matches!(self.activity, Activity::Running(_));
        if running {
            self.home.asked = None;
        }
        let ended = matches!(before, Activity::Running(_)) && !running;
        // The pass may have come and gone between two looks.
        let silent = self
            .home
            .asked
            .is_some_and(|asked| asked.elapsed() > PATIENCE);
        if silent && let Some(awaited) = &mut self.home.awaited {
            awaited.silent = true;
        }
        if ended || silent {
            self.home.asked = None;
            self.home.stale = true;
            return Task::batch([come, self.read_status()]);
        }
        come
    }

    /// Writes the preferences after a change; there is no Save button. A
    /// failure is shown, and the change still applies until the window closes.
    fn save_preferences(&mut self) {
        let Some(path) = &self.prefs_path else {
            return;
        };
        if let Err(error) = files::save(path, &self.prefs) {
            tracing::warn!("cannot save the preferences: {error}");
            self.notice = Some(Notice::not_saved(&error));
        }
    }

    pub(crate) fn show_folder(&mut self, folder: &Path) {
        if let Err(error) = pick::show(folder) {
            let folder = folder.display().to_string();
            self.notice = Some(Notice {
                mood: Mood::Warning,
                what: t_with("cannot_show", &[("folder", &folder)]),
                todo: None,
                detail: Some(error.to_string()),
                until: None,
                left_out: Vec::new(),
            });
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        // The open proof asks for the disks that are away. Their buttons must
        // follow when one is plugged in.
        let is_watched = self.home.panel == Panel::Proof
            && self.status().is_some_and(|status| {
                let mut all = status.destinations.iter();
                !all.all(|one| self.is_here(&one.destination.id))
            });
        let pace = if is_watched { 3 } else { 60 };
        Subscription::batch([
            time::every(Duration::from_millis(500)).map(|_| Message::Look),
            time::every(Duration::from_secs(pace)).map(|_| Message::Minute),
        ])
    }

    /// The iced theme built from the active palette, so the widgets the
    /// program does not draw itself (scrollbars, text fields) match the rest.
    pub fn theme(&self) -> Theme {
        let palette = active_palette();
        Theme::custom(
            "Colony",
            iced::theme::Palette {
                background: palette.bg_primary,
                text: palette.text_primary,
                primary: effective_accent(),
                success: palette.success,
                warning: palette.warning,
                danger: palette.error,
            },
        )
    }

    pub fn view(&self) -> Element<'_, Message> {
        Hear::new(view::window(self), heard).into()
    }
}

/// What the window is told by an event, which a control may have captured.
fn heard(event: &Event, status: event::Status) -> Option<Message> {
    match (event, status) {
        (Event::Keyboard(event), event::Status::Ignored) => key_message(event),
        (Event::Keyboard(event), event::Status::Captured) => key_in_field(event),
        (Event::Window(window::Event::CloseRequested), _) => Some(Message::Close),
        _ => None,
    }
}

/// Shows the window to someone who started the program a second time. A desktop
/// that lets no program put itself in front marks it instead.
fn come_forward() -> Task<Message> {
    window::latest().and_then(|id| {
        Task::batch([
            window::minimize(id, false),
            window::gain_focus(id),
            window::request_user_attention(id, Some(window::UserAttention::Informational)),
        ])
    })
}

/// There is only one.
fn close_window() -> Task<Message> {
    window::latest().and_then(window::close)
}

/// The keys a text field took for itself.
fn key_in_field(event: &keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, .. } = event else {
        return None;
    };
    (*key == Key::Named(Named::Escape)).then_some(Message::LeaveField)
}

/// The keys no control took for itself.
fn key_message(event: &keyboard::Event) -> Option<Message> {
    let keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        text,
        ..
    } = event
    else {
        return None;
    };
    if modifiers.command() {
        // The character, not the position: these are named after a letter.
        return match key.to_latin(*physical_key) {
            Some('f') => Some(SearchMessage::Begin(String::new()).into()),
            Some('z') => Some(PutBackMessage::UndoKey.into()),
            Some('b') => Some(Message::Shortcut(HomeMessage::CopyNow)),
            Some('r') => Some(Message::Shortcut(HomeMessage::Rescue)),
            Some('i') => Some(Message::Shortcut(HomeMessage::Panel(Panel::Proof))),
            Some(',') => Some(Message::TogglePreferences),
            _ => None,
        };
    }
    let Key::Named(named) = key else {
        let is_plain = !modifiers.alt() && !modifiers.logo();
        let text = text
            .as_ref()
            .filter(|text| is_plain && !text.is_empty() && !text.chars().any(char::is_control));
        return text.map(|text| Message::Typed(text.to_string()));
    };
    let message = match named {
        Named::Tab => return Some(Message::Focus(!modifiers.shift())),
        Named::Escape => return Some(Message::Escape),
        Named::F5 => return Some(Message::Again),
        Named::Backspace => HomeMessage::Up,
        Named::ArrowLeft => HomeMessage::Step(-1),
        Named::ArrowRight => HomeMessage::Step(1),
        Named::ArrowDown => return Some(SearchMessage::Results.into()),
        Named::PageUp => HomeMessage::Month(false),
        Named::PageDown => HomeMessage::Month(true),
        Named::Home => HomeMessage::First,
        Named::End => HomeMessage::Last,
        _ => return None,
    };
    Some(Message::Shortcut(message))
}
