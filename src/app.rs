//! The window: its state, and what each message does. The drawing is in
//! [`crate::view`].

pub mod copies;
#[cfg(test)]
pub(crate) mod driver;
pub mod home;
pub mod past;
mod pick;
pub mod practice;
#[cfg(test)]
pub(crate) mod sample;
pub mod setup;
pub mod sheet;
#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
pub mod ticks;

use crate::background;
use crate::engine::caches::Scan;
use crate::engine::disk::Space;
use crate::engine::due;
use crate::engine::history::Task as Job;
use crate::engine::progress::{self, Activity};
use crate::engine::repository;
use crate::engine::restore::Unfinished;
use crate::engine::schedule::Schedule;
use crate::engine::settings::Settings;
use crate::engine::status::Status;
use crate::engine::{Failure, Places, disk, files, keyring};
use crate::i18n::{self, t, t_with};
use crate::preferences::{self, Language, Prefs};
use crate::ui::focus;
use crate::wording::state::Mood;
use crate::{single_instance, view, wording};
use colony_ui::preferences::Change;
use colony_ui::theme::{active_palette, effective_accent};
use copies::{Copies, CopiesMessage};
use home::{Home, HomeMessage, Panel};
use iced::keyboard::{self, Key, key::Named};
use iced::time::{self, Duration, Instant};
use iced::{Element, Subscription, Task, Theme, window};
use jiff::ZonedDateTime;
use practice::{PracticeMessage, PracticeView};
use setup::{Setup, SetupMessage};
use sheet::{SheetMessage, SheetView};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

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
    /// The recovery sheet on the screen.
    pub sheet: Option<SheetView>,
    /// The password of a sheet, typed to prove that it can be read.
    pub practice: Option<PracticeView>,
    pub notice: Option<Notice>,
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
    /// The caches the last copy left out.
    pub scan: Scan,
    /// The chosen folders that are not there.
    pub gone: HashSet<PathBuf>,
    /// The size of the disk of each destination and what is free, by id.
    pub space: HashMap<String, Space>,
    /// The destinations whose copies are there, by id. `None` before the first
    /// reading.
    pub here: Option<HashSet<String>>,
}

impl Around {
    fn read(places: &Places, settings: Option<&Settings>) -> Self {
        let scan = Scan::load(places).unwrap_or_else(|error| {
            tracing::warn!("cannot read the skipped caches: {error}");
            Scan::default()
        });
        let folders = settings.map_or(&[][..], |settings| &settings.folders);
        let destinations = settings.map_or(&[][..], |settings| &settings.destinations);
        Self {
            scan,
            gone: folders
                .iter()
                .filter(|one| !one.is_dir())
                .cloned()
                .collect(),
            space: destinations
                .iter()
                .filter_map(|one| Some((one.id.clone(), disk::space(&one.path)?)))
                .collect(),
            here: Some(
                destinations
                    .iter()
                    .filter(|one| repository::is_present(&one.path))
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
        }
    }

    fn not_saved(error: &io::Error) -> Self {
        Self {
            mood: Mood::Danger,
            what: t("change_not_saved").to_string(),
            todo: Some(t("change_not_saved_todo").to_string()),
            detail: Some(error.to_string()),
            until: None,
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

    Read(Result<Box<Status>, Failure>, Box<Around>),
    /// Every minute: the time passes, and the timer works on its own.
    Minute,
    /// Reads everything again, the repository too.
    Again,
    /// The window is asked to close.
    Close(window::Id),
    /// Looks at the work under way.
    Look,
    Home(HomeMessage),
    /// A key that acts on the main screen, wherever the user is.
    Shortcut(HomeMessage),
    Setup(Box<SetupMessage>),
    Sheet(SheetMessage),
    Practice(PracticeMessage),

    Focus(bool),
    Escape,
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
            sheet: None,
            practice: None,
            notice: None,
        }
    }
}

impl App {
    /// The state at launch, with the saved preferences in effect before the
    /// first frame is drawn.
    pub fn boot() -> (Self, Task<Message>) {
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
                }
            }),
            prefs,
            prefs_path,
            places,
            schedule: Schedule::of_user()
                .inspect_err(|error| tracing::warn!("no timer: {error}"))
                .ok(),
            status,
            ..Self::default()
        };
        // The keyring first: everything that opens a repository needs it.
        let start = background::once(keyring::connect).discard();
        let read = app.read_status();
        (app, start.chain(read))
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
            Message::Read(result, around) => {
                let before = std::mem::replace(&mut self.around, *around);
                let followed = self.follow(result, before.here.as_ref());
                return Task::batch([followed, self.welcome(&before)]);
            }
            Message::Minute => return self.read_status(),
            Message::Again => {
                self.home.stale = true;
                return self.read_status();
            }
            Message::Close(id) => return self.close(id),
            Message::Look => return self.look(),
            Message::Home(message) => return self.update_home(message),
            Message::Shortcut(message) => {
                let is_on_screen = matches!(self.page, Page::Home)
                    && !self.preferences_open
                    && (self.home.panel == Panel::None || matches!(message, HomeMessage::Panel(_)));
                if is_on_screen {
                    return self.update_home(message);
                }
            }
            Message::Setup(message) => return self.update_setup(*message),
            Message::Sheet(message) => return self.update_sheet(message),
            Message::Practice(message) => return self.update_practice(message),
            Message::Focus(forward) => return focus::step(forward),
            Message::Escape => return self.escape(),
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
        } else if self.home.panel != Panel::None {
            self.home.panel = Panel::None;
            self.sheet = None;
            self.practice = None;
            Task::none()
        } else if self.home.folder.is_some() {
            self.update(HomeMessage::Up.into())
        } else {
            Task::none()
        }
    }

    /// Reads the settings, the history and the timer on another thread.
    pub(crate) fn read_status(&self) -> Task<Message> {
        let Some(places) = self.places.clone() else {
            return Task::none();
        };
        background::once(move || {
            let status = Status::read(&places, &ZonedDateTime::now()).map(Box::new);
            let settings = status.as_ref().ok().map(|status| &status.settings);
            let around = Box::new(Around::read(&places, settings));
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
        if first {
            // Once at each launch: Colony may have moved the program since.
            tasks.push(self.follow_schedule());
        }
        Task::batch(tasks)
    }

    /// Copies to a disk that was plugged in while the window is open. The timer
    /// may be an hour away, and the disk gone before that.
    fn welcome(&mut self, before: &Around) -> Task<Message> {
        // A copy the user has just asked for may not run yet.
        if matches!(self.page, Page::Setup(_)) || self.home.asked.is_some() {
            return Task::none();
        }
        // On a new computer the folders may only be in the copies yet.
        let has_files = self
            .settings()
            .is_some_and(|settings| !repository::expected(settings).is_empty());
        let ids = self.arrived(before);
        if ids.is_empty() || !has_files {
            return Task::none();
        }
        self.ask(ids, Job::Copy)
    }

    /// The destinations that were not there at the last reading and are due.
    fn arrived(&self, before: &Around) -> Vec<String> {
        let (Some(status), Some(before), Some(here)) =
            (self.status(), &before.here, &self.around.here)
        else {
            return Vec::new();
        };
        if !status.settings.automatic {
            return Vec::new();
        }
        let folders = repository::expected(&status.settings);
        status
            .destinations
            .iter()
            .map(|one| &one.destination)
            .filter(|one| here.contains(&one.id) && !before.contains(&one.id))
            .filter(|one| due::copy_is_due(one, &status.history, &folders, &self.now))
            .map(|one| one.id.clone())
            .collect()
    }

    /// Closes the window, once a restore under way has stopped and removed what
    /// it had started: a folder half full would look like files that are back.
    /// A copy goes on, it is not the work of the window.
    fn close(&mut self, id: window::Id) -> Task<Message> {
        if self.home.is_rescuing() {
            self.home.closing = Some(id);
            return self.update_home(HomeMessage::StopRescue);
        }
        window::close(id)
    }

    fn look(&mut self) -> Task<Message> {
        const PATIENCE: Duration = Duration::from_secs(20);
        self.now = ZonedDateTime::now();
        let over = |notice: &Notice| notice.until.is_some_and(|until| until <= Instant::now());
        self.notice.take_if(|notice| over(notice));
        let Some(places) = &self.places else {
            return Task::none();
        };
        let come = if single_instance::is_called(places) {
            come_forward()
        } else {
            Task::none()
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
            });
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                ..
            } => key_message(&key, physical_key, modifiers),
            _ => None,
        });
        // The open proof asks for the disks that are away. Their buttons must
        // follow when one is plugged in.
        let is_watched = self.home.panel == Panel::Proof
            && self.status().is_some_and(|status| {
                let mut all = status.destinations.iter();
                !all.all(|one| self.is_here(&one.destination.id))
            });
        let pace = if is_watched { 3 } else { 60 };
        Subscription::batch([
            keys,
            time::every(Duration::from_millis(500)).map(|_| Message::Look),
            time::every(Duration::from_secs(pace)).map(|_| Message::Minute),
            window::close_requests().map(Message::Close),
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
        view::window(self)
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

/// The keys no control took for itself.
fn key_message(
    key: &Key,
    physical: keyboard::key::Physical,
    modifiers: keyboard::Modifiers,
) -> Option<Message> {
    if modifiers.command() {
        // The character, not the position: these are named after a letter.
        return match key.to_latin(physical) {
            Some('b') => Some(Message::Shortcut(HomeMessage::CopyNow)),
            Some('r') => Some(Message::Shortcut(HomeMessage::Rescue)),
            Some('i') => Some(Message::Shortcut(HomeMessage::Panel(Panel::Proof))),
            Some(',') => Some(Message::TogglePreferences),
            _ => None,
        };
    }
    let Key::Named(named) = key else {
        return None;
    };
    let message = match named {
        Named::Tab => return Some(Message::Focus(!modifiers.shift())),
        Named::Escape => return Some(Message::Escape),
        Named::F5 => return Some(Message::Again),
        Named::Backspace => HomeMessage::Up,
        Named::ArrowLeft => HomeMessage::Step(-1),
        Named::ArrowRight => HomeMessage::Step(1),
        Named::PageUp => HomeMessage::Month(false),
        Named::PageDown => HomeMessage::Month(true),
        Named::Home => HomeMessage::First,
        Named::End => HomeMessage::Last,
        _ => return None,
    };
    Some(Message::Shortcut(message))
}
