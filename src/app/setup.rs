//! The first run, and any destination added later: what to copy, on which
//! disk, and the recovery sheet.

use super::home::HomeMessage;
use super::server::ServerForm;
use super::sheet::SheetView;
use super::{App, Message, Notice, Page, pick};
use crate::background::{self, Event};
use crate::engine::caches::{self, Scan, SkippedCache};
use crate::engine::disk::{self, Space};
use crate::engine::history::Task as Job;
use crate::engine::request::{self, Request};
use crate::engine::restic::{Cancel, Restic};
use crate::engine::schedule::TimerState;
use crate::engine::settings::{Destination, DiskKind, Settings};
use crate::engine::setup::{self, Opened, Spot};
use crate::engine::steam::{self, Steam};
use crate::engine::volume::Volume;
use crate::engine::{Failure, files, keyring, sources, udisks};
use crate::i18n::t;
use crate::wording;
use iced::Task;
use iced::time::{Duration, Instant};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Setup {
    pub step: Step,
    /// `None` while Providence looks for restic.
    pub restic: Option<Result<(), Failure>>,
    /// The settings as they will be saved.
    pub draft: Settings,
    /// The folders offered on the first step.
    pub usual: Vec<PathBuf>,
    /// There are saves of Steam games on this computer.
    pub has_games: bool,
    pub scans: BTreeMap<PathBuf, Counting>,
    pub typed: String,
    /// Why the last folder was not accepted.
    pub refusal: Option<&'static str>,
    /// The other disks of this computer.
    pub disks: Vec<Drive>,
    /// Those that are plugged in and not mounted.
    pub unmounted: Vec<udisks::Disk>,
    /// The one the system is mounting, by its number.
    pub mounting: Option<String>,
    /// When they were last looked for.
    looked: Instant,
    pub place: Option<Place>,
    /// The questions about a server, in the place of a disk.
    pub server: Option<ServerForm>,
    /// The repository is being created or opened.
    pub working: Option<Cancel>,
    /// The user gave up meanwhile. What was started must end first: it may
    /// have made a repository, whose password must then be kept.
    leaving: bool,
    pub problem: Option<Failure>,
    /// There is a finished destination already: this can be given up.
    pub adding: bool,
    /// The user has copies from before: the disk comes first, and what it says
    /// answers the question about the folders.
    pub has_copies: bool,
    /// The folders the settings found in the copies had, and which of them do
    /// not exist here.
    pub found: Vec<PathBuf>,
    pub absent: HashSet<PathBuf>,
    /// The list of skipped caches is on the screen.
    pub caches_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Folders,
    Disk,
    Sheet,
}

#[derive(Debug)]
pub enum Counting {
    Running(u64, Cancel),
    Done(Scan),
}

/// Another disk of this computer, offered for the copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub path: PathBuf,
    pub free: Option<u64>,
    /// There are copies on it already.
    pub has_copies: bool,
}

/// The folder chosen for the copies, and the questions about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub spot: Spot,
    pub name: String,
    pub disk: DiskKind,
    /// For copies that are there already.
    pub password: String,
}

#[derive(Debug, Clone)]
pub enum SetupMessage {
    LookForRestic,
    /// "I already have a copy."
    HasCopies,
    Restic(Result<(), Failure>),
    PickRestic,
    ResticPicked(Option<PathBuf>),
    Toggle(PathBuf),
    PickFolder,
    FolderPicked(Option<PathBuf>),
    Typed(String),
    AddTyped,
    Counted(PathBuf, Event<u64, Option<Scan>>),
    SkipCaches(bool),
    ShowCaches,
    PickDisk,
    DiskPicked(Option<PathBuf>),
    /// The disks that are there now, mounted and not.
    Disks(Vec<Drive>, Vec<udisks::Disk>),
    /// Mounts one of them, by its number, and chooses it.
    Mount(String),
    Mounted(Result<PathBuf, Failure>),
    GameSaves,
    Name(String),
    Disk(DiskKind),
    Password(String),
    Continue,
    Back,
    Repository(Result<Opened, Failure>),
    /// Reads the password again, after a keyring that did not answer.
    Reload,
    Finish,
    GiveUp,
}

impl Place {
    /// Is it on the disk mounted there?
    pub fn is_on(&self, disk: &Path) -> bool {
        let folder = self.spot.address.folder();
        folder.is_some_and(|folder| folder.starts_with(disk))
    }
}

impl Setup {
    /// Picks up where the saved settings stopped.
    pub fn new(settings: Settings) -> Self {
        let unfinished = settings.destinations.iter().find(|one| !one.is_ready());
        let step = match unfinished {
            _ if !settings.has_something() => Step::Folders,
            Some(destination) if destination.repository.is_some() => Step::Sheet,
            _ if settings.is_ready() => Step::Disk,
            Some(_) => Step::Disk,
            None => Step::Folders,
        };
        Self {
            step,
            restic: None,
            place: unfinished.map(|destination| Place {
                spot: spot_of(destination),
                name: destination.name.clone(),
                disk: destination.disk,
                password: String::new(),
            }),
            usual: usual_folders(),
            has_games: !Steam::of_user().saves.is_empty(),
            scans: BTreeMap::new(),
            typed: String::new(),
            refusal: None,
            disks: disks(),
            unmounted: Vec::new(),
            mounting: None,
            looked: Instant::now(),
            server: None,
            working: None,
            leaving: false,
            problem: None,
            adding: settings.is_ready(),
            has_copies: false,
            found: Vec::new(),
            absent: HashSet::new(),
            caches_open: false,
            draft: settings,
        }
    }

    /// The destination this is about.
    pub fn destination(&self) -> Option<&Destination> {
        self.draft.destinations.iter().find(|one| !one.is_ready())
    }

    /// Files and bytes counted so far, and whether the count is over.
    pub fn total(&self) -> (u64, u64, bool) {
        self.scans
            .values()
            .fold((0, 0, true), |(files, bytes, over), one| match one {
                Counting::Running(count, _) => (files + count, bytes, false),
                Counting::Done(scan) => (files + scan.files, bytes + scan.bytes, over),
            })
    }

    /// The caches that will not be copied, the largest first.
    pub fn caches(&self) -> Vec<&SkippedCache> {
        let mut caches: Vec<_> = self
            .scans
            .values()
            .filter_map(|one| match one {
                Counting::Done(scan) => Some(&scan.caches),
                Counting::Running(..) => None,
            })
            .flatten()
            .collect();
        caches.sort_by_key(|cache| std::cmp::Reverse(cache.bytes));
        caches
    }

    /// Everything the step asks for is there.
    pub fn can_continue(&self) -> bool {
        match self.step {
            Step::Folders => self.draft.has_something(),
            Step::Disk => {
                self.working.is_none()
                    && self.place.as_ref().is_some_and(|place| {
                        let is_open = !place.spot.existing && !self.has_copies;
                        !place.name.trim().is_empty()
                            && (is_open
                                || self.destination().is_some()
                                || (place.spot.existing && !place.password.trim().is_empty()))
                    })
            }
            Step::Sheet => self.total().2,
        }
    }

    /// The size of the files, on a disk that has no room for them.
    pub fn too_large(&self) -> Option<(u64, Space)> {
        let (_, bytes, _) = self.total();
        let space = self.place.as_ref()?.spot.space?;
        (bytes > space.usable()).then_some((bytes, space))
    }

    /// Takes over the settings the copies brought back, next to what was chosen
    /// before. Of two folders that overlap, the one that holds the other stays.
    fn adopt(&mut self, found: Settings) {
        let ticked = std::mem::take(&mut self.draft.folders);
        let is_in = |folder: &Path, all: &[PathBuf]| all.iter().any(|one| folder.starts_with(one));
        let mut folders = found.folders;
        folders.retain(|one| ticked.contains(one) || !is_in(one, &ticked));
        self.absent = folders
            .iter()
            .filter(|folder| !folder.is_dir())
            .cloned()
            .collect();
        self.found.clone_from(&folders);
        for folder in ticked {
            if !is_in(&folder, &folders) {
                folders.push(folder);
            }
        }
        self.draft.folders = folders;
        for rule in found.exclusions {
            if !self.draft.exclusions.contains(&rule) {
                self.draft.exclusions.push(rule);
            }
        }
        self.draft.skip_caches = found.skip_caches;
        self.draft.kept_caches = found.kept_caches;
        self.draft.game_saves |= found.game_saves;
    }

    /// What must be counted: the folders that are here, and the saves together.
    fn sources(&self) -> Vec<PathBuf> {
        let folders = self.draft.folders.iter();
        let games = self.draft.game_saves.then(|| steam::ALL.into());
        folders
            .filter(|folder| !self.absent.contains(*folder))
            .cloned()
            .chain(games)
            .collect()
    }

    fn remove(&mut self, folder: &Path) {
        self.draft.folders.retain(|one| one != folder);
        if let Some(Counting::Running(_, cancel)) = self.scans.remove(folder) {
            cancel.stop();
        }
    }

    /// An earlier choice that led nowhere must not refuse the next one.
    pub(super) fn forget_place(&mut self) {
        self.draft.destinations.retain(Destination::is_ready);
        self.place = None;
        self.server = None;
        self.problem = None;
        self.refusal = None;
    }

    fn choose_disk(&mut self, folder: &Path) {
        self.forget_place();
        match setup::inspect(folder, &self.draft) {
            Ok(spot) => {
                self.refusal = None;
                self.typed.clear();
                self.place = Some(Place {
                    name: disk_name(folder),
                    disk: spot.disk,
                    password: String::new(),
                    spot,
                });
            }
            Err(refusal) => self.refusal = Some(wording::refusal(&refusal)),
        }
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        for scan in self.scans.values() {
            if let Counting::Running(_, cancel) = scan {
                cancel.stop();
            }
        }
    }
}

fn spot_of(destination: &Destination) -> Spot {
    Spot {
        address: destination.address.clone(),
        existing: false,
        disk: destination.disk,
        same_disk: false,
        space: None,
    }
}

/// The folders most people keep their files in, when they exist and hold
/// something.
fn usual_folders() -> Vec<PathBuf> {
    let projects = ["Projects", "Projets"]
        .into_iter()
        .filter_map(|name| Some(dirs::home_dir()?.join(name)));
    let home = dirs::home_dir();
    [
        dirs::document_dir(),
        dirs::picture_dir(),
        dirs::audio_dir(),
        dirs::video_dir(),
        dirs::desktop_dir(),
    ]
    .into_iter()
    .flatten()
    .chain(projects)
    // A folder that was never set up stands for the home folder itself.
    .filter(|folder| Some(folder) != home.as_ref())
    .filter(|folder| std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some()))
    // The address a chosen folder is kept under.
    .map(|folder| files::real_path(&folder).unwrap_or(folder))
    .collect()
}

/// Reads all the disks on another thread: one that sleeps takes its time.
fn read_disks() -> Task<Message> {
    background::once(|| (disks(), udisks::not_mounted()))
        .map(|(disks, unmounted)| SetupMessage::Disks(disks, unmounted).into())
}

fn disks() -> Vec<Drive> {
    disk::mounted()
        .into_iter()
        .map(|path| Drive {
            free: disk::free_space(&path),
            has_copies: setup::has_copies(&path),
            path,
        })
        .collect()
}

/// A name for the destination: the one of the disk, or of the folder.
fn disk_name(folder: &Path) -> String {
    disk::mounted()
        .into_iter()
        .find(|disk| folder.starts_with(disk))
        .as_deref()
        .unwrap_or(folder)
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

impl App {
    /// Opens the setup, for a first run or one more destination.
    pub(super) fn begin_setup(&mut self, settings: Settings) -> Task<Message> {
        let setup = Setup::new(settings);
        let folders = setup.sources();
        let sheet = (setup.step == Step::Sheet)
            .then(|| setup.destination().cloned())
            .flatten();
        self.page = Page::Setup(Box::new(setup));
        self.preferences_open = false;
        self.home.panel = super::home::Panel::None;

        let mut tasks = vec![self.look_for_restic(), read_disks()];
        tasks.extend(folders.into_iter().map(|folder| self.count(folder)));
        tasks.extend(sheet.map(|destination| self.load_sheet(destination)));
        Task::batch(tasks)
    }

    fn look_for_restic(&mut self) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        setup.restic = None;
        let chosen = setup.draft.restic.clone();
        background::once(move || Restic::find(chosen.as_deref()).map(drop))
            .map(|result| SetupMessage::Restic(result).into())
    }

    /// Reads the disks again while the question is on the screen: the one that
    /// was just plugged in must appear.
    pub(super) fn look_for_disks(&mut self) -> Task<Message> {
        const PAUSE: Duration = Duration::from_secs(2);
        match &mut self.page {
            Page::Setup(setup) if setup.step == Step::Disk && setup.looked.elapsed() >= PAUSE => {
                setup.looked = Instant::now();
                read_disks()
            }
            _ => Task::none(),
        }
    }

    /// Walks through one folder on another thread.
    fn count(&mut self, folder: PathBuf) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        let cancel = Cancel::default();
        let started = Counting::Running(0, cancel.clone());
        // An older count, made with other rules, must not end after this one.
        if let Some(Counting::Running(_, old)) = setup.scans.insert(folder.clone(), started) {
            old.stop();
        }
        let is_games = folder.as_path() == Path::new(steam::ALL);
        let alone = Settings {
            folders: (!is_games).then(|| folder.clone()).into_iter().collect(),
            game_saves: is_games,
            ..setup.draft.clone()
        };
        background::run(move |progress| {
            let mut told = 0;
            caches::scan(&alone, &cancel, |files| {
                // Often enough to move, rarely enough to stay out of the way.
                if files >= told + 500 {
                    told = files;
                    progress.send(files);
                }
            })
        })
        .map(move |event| SetupMessage::Counted(folder.clone(), event).into())
    }

    fn add_folder(&mut self, folder: &Path) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        match setup::folder_to_copy(folder, &setup.draft) {
            Ok(folder) => {
                setup.refusal = None;
                setup.typed.clear();
                setup.draft.folders.push(folder.clone());
                self.count(folder)
            }
            Err(refusal) => {
                setup.refusal = Some(wording::refusal(&refusal));
                Task::none()
            }
        }
    }

    pub(super) fn update_setup(&mut self, message: SetupMessage) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        match message {
            SetupMessage::LookForRestic => return self.look_for_restic(),
            SetupMessage::HasCopies => {
                setup.has_copies = true;
                setup.typed.clear();
                setup.refusal = None;
                setup.caches_open = false;
                setup.step = Step::Disk;
            }
            SetupMessage::Restic(result) => setup.restic = Some(result),
            SetupMessage::PickRestic => {
                return pick::file(t("pick_restic"))
                    .map(|path| SetupMessage::ResticPicked(path).into());
            }
            SetupMessage::ResticPicked(path) => {
                if path.is_some() {
                    setup.draft.restic = path;
                    return self.look_for_restic();
                }
            }
            SetupMessage::Toggle(folder) => {
                if setup.draft.folders.contains(&folder) {
                    setup.remove(&folder);
                } else if setup.absent.contains(&folder) {
                    // It may come back with the files.
                    setup.draft.folders.push(folder);
                } else {
                    return self.add_folder(&folder);
                }
            }
            SetupMessage::PickFolder => {
                return pick::folder(t("pick_folder"))
                    .map(|path| SetupMessage::FolderPicked(path).into());
            }
            SetupMessage::FolderPicked(path) => {
                return path.map_or_else(Task::none, |path| self.add_folder(&path));
            }
            SetupMessage::Typed(text) => {
                setup.typed = text;
                setup.refusal = None;
            }
            SetupMessage::AddTyped => {
                let path = pick::typed(&setup.typed);
                if setup.step == Step::Folders {
                    return self.add_folder(&path);
                }
                setup.choose_disk(&path);
            }
            SetupMessage::Counted(folder, event) => {
                if let Some(counting) = setup.scans.get_mut(&folder) {
                    match (event, &counting) {
                        (Event::Progress(files), Counting::Running(_, cancel)) => {
                            *counting = Counting::Running(files, cancel.clone());
                        }
                        (Event::Done(Some(scan)), _) => *counting = Counting::Done(scan),
                        _ => {}
                    }
                }
            }
            SetupMessage::SkipCaches(skip) => {
                setup.draft.skip_caches = skip;
                setup.caches_open = skip;
                let folders = setup.sources();
                let counts = folders.into_iter().map(|folder| self.count(folder));
                return Task::batch(counts.collect::<Vec<_>>());
            }
            SetupMessage::ShowCaches => setup.caches_open = !setup.caches_open,
            SetupMessage::PickDisk => {
                return pick::folder(t("pick_disk"))
                    .map(|path| SetupMessage::DiskPicked(path).into());
            }
            SetupMessage::DiskPicked(path) => {
                if let Some(path) = path {
                    setup.choose_disk(&path);
                }
            }
            SetupMessage::Disks(disks, unmounted) => {
                setup.disks = disks;
                setup.unmounted = unmounted;
            }
            SetupMessage::Mount(uuid) => {
                if setup.mounting.is_some() {
                    return Task::none();
                }
                setup.mounting = Some(uuid.clone());
                setup.refusal = None;
                setup.problem = None;
                let volume = Volume {
                    uuid,
                    container: None,
                    inside: PathBuf::new(),
                };
                return background::once(move || udisks::mount(&volume, true)).map(|mounted| {
                    let result = mounted.map(|one| one.point).map_err(Failure::from);
                    SetupMessage::Mounted(result).into()
                });
            }
            SetupMessage::Mounted(result) => {
                setup.mounting = None;
                match result {
                    Ok(point) => setup.choose_disk(&point),
                    Err(failure) => setup.problem = Some(failure),
                }
                return read_disks();
            }
            SetupMessage::GameSaves => {
                setup.draft.game_saves = !setup.draft.game_saves;
                if setup.draft.game_saves {
                    return self.count(steam::ALL.into());
                }
                setup.remove(Path::new(steam::ALL));
            }
            SetupMessage::Name(name) => {
                if let Some(place) = &mut setup.place {
                    place.name = name;
                }
            }
            SetupMessage::Disk(disk) => {
                if let Some(place) = &mut setup.place {
                    place.disk = disk;
                }
            }
            SetupMessage::Password(password) => {
                if let Some(place) = &mut setup.place {
                    place.password = password;
                }
            }
            SetupMessage::Continue => return self.continue_setup(),
            SetupMessage::Back => {
                setup.caches_open = false;
                // From the fingerprint to the address.
                if let Some(form) = &mut setup.server
                    && setup.step == Step::Disk
                    && setup.place.is_none()
                    && form.met().is_some()
                {
                    form.start_over();
                    setup.problem = None;
                    return Task::none();
                }
                match setup.step {
                    Step::Disk if setup.adding => return self.leave_setup(),
                    Step::Disk => {
                        setup.step = Step::Folders;
                        if std::mem::take(&mut setup.has_copies) {
                            setup.place = None;
                            setup.problem = None;
                        }
                    }
                    Step::Folders if setup.adding => return self.leave_setup(),
                    // The repository exists from the last step on.
                    Step::Folders | Step::Sheet => {}
                }
            }
            SetupMessage::Repository(result) => return self.repository_ready(result),
            SetupMessage::Reload => {
                let destination = setup.destination().cloned();
                return destination.map_or_else(Task::none, |one| self.load_sheet(one));
            }
            SetupMessage::Finish => return self.finish_setup(),
            SetupMessage::GiveUp => {
                if let Some(work) = &setup.working {
                    work.stop();
                    setup.leaving = true;
                } else {
                    return self.leave_setup();
                }
            }
        }
        Task::none()
    }

    fn continue_setup(&mut self) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        if !setup.can_continue() {
            return Task::none();
        }
        match setup.step {
            Step::Folders => {
                setup.typed.clear();
                setup.refusal = None;
                setup.caches_open = false;
                // Only the folders were missing: the disks are ready.
                let is_complete = setup.draft.is_ready();
                let is_open = setup
                    .destination()
                    .is_some_and(|one| one.repository.is_some());
                if !is_open {
                    setup.step = Step::Disk;
                }
                let is_saved = self.save_draft();
                match (is_complete, is_open) {
                    _ if !is_saved => Task::none(),
                    (true, _) => self.leave_setup(),
                    (_, true) => self.go_to_sheet(),
                    _ => Task::none(),
                }
            }
            Step::Disk => self.prepare_disk(),
            Step::Sheet => self.finish_setup(),
        }
    }

    /// Creates the repository, or opens the one that is there. A new destination
    /// is saved first: whatever happens next, its password can be found again.
    /// One with copies is saved once they are open. Closing the window before
    /// that starts the questions over.
    fn prepare_disk(&mut self) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        let Some(place) = setup.place.clone() else {
            return Task::none();
        };
        let typed = place.spot.existing.then(|| place.password.clone());
        let known = setup.destination().map(|one| one.id.clone());
        match known {
            Some(id) => {
                for one in &mut setup.draft.destinations {
                    if one.id == id {
                        one.name = place.name.trim().to_string();
                        one.disk = place.disk;
                    }
                }
            }
            None => {
                let name = place.name.trim().to_string();
                match setup::destination(name, place.spot.address.clone(), place.disk) {
                    Ok(destination) => setup.draft.destinations.push(destination),
                    Err(error) => {
                        setup.problem = Some(error.into());
                        return Task::none();
                    }
                }
            }
        }
        let cancel = Cancel::default();
        setup.working = Some(cancel.clone());
        setup.problem = None;
        setup.refusal = None;
        let destination = setup.destination().cloned();
        let settings = setup.draft.clone();
        let is_new_here = setup.has_copies;
        let saved = typed.is_some() || self.save_draft();
        let (Some(places), Some(destination), true) = (self.places.clone(), destination, saved)
        else {
            return Task::none();
        };
        background::once(
            move || match typed.filter(|typed| !typed.trim().is_empty()) {
                Some(typed) => {
                    let (of, typed) = (&destination, &typed);
                    setup::open_repository(&places, &settings, of, typed, is_new_here, &cancel)
                }
                None => setup::create_repository(&places, &settings, &destination, &cancel).map(
                    |number| Opened {
                        number,
                        settings: None,
                    },
                ),
            },
        )
        .map(|result| SetupMessage::Repository(result).into())
    }

    fn repository_ready(&mut self, result: Result<Opened, Failure>) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        setup.working = None;
        let leaving = setup.leaving;
        let opened = match result {
            Ok(opened) => opened,
            Err(_) if leaving => return self.leave_setup(),
            Err(failure) => {
                setup.problem = Some(failure);
                return Task::none();
            }
        };
        let Some(id) = setup.destination().map(|one| one.id.clone()) else {
            return Task::none();
        };
        for one in &mut setup.draft.destinations {
            if one.id == id {
                one.repository = Some(opened.number.clone());
            }
        }
        // Someone who comes back from a lost computer sees the list it had, also
        // after choosing a folder here.
        let asks_folders = setup.has_copies || !setup.draft.has_something();
        if asks_folders {
            setup.step = Step::Folders;
            if let Some(found) = opened.settings {
                setup.adopt(found);
            }
        }
        // All of them: the rules that came back change what they hold.
        let folders = setup.sources();
        self.save_draft();
        if leaving {
            return self.leave_setup();
        }
        if asks_folders {
            return Task::batch(folders.into_iter().map(|folder| self.count(folder)));
        }
        self.go_to_sheet()
    }

    /// The last question: the sheet, typed back.
    fn go_to_sheet(&mut self) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        setup.step = Step::Sheet;
        // Someone who just typed the password of existing copies has it.
        let typed = setup
            .place
            .as_ref()
            .map_or_else(String::new, |place| place.password.clone());
        let Some(destination) = setup.destination().cloned() else {
            return Task::none();
        };
        let task = self.load_sheet(destination);
        if let Some(sheet) = &mut self.sheet {
            sheet.typed = typed;
        }
        task
    }

    /// The sheet can be read: the first copy starts.
    fn finish_setup(&mut self) -> Task<Message> {
        let typed_back = self.sheet.as_ref().is_some_and(SheetView::is_typed_back);
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        let Some(id) = setup.destination().map(|one| one.id.clone()) else {
            return Task::none();
        };
        if !typed_back || !setup.can_continue() {
            return Task::none();
        }
        for one in &mut setup.draft.destinations {
            if one.id == id {
                one.sheet_confirmed = true;
            }
        }
        let seen: Vec<_> = setup.caches().into_iter().map(|c| c.path.clone()).collect();
        for cache in seen {
            if !setup.draft.seen_caches.contains(&cache) {
                setup.draft.seen_caches.push(cache);
            }
        }
        let settings = setup.draft.clone();
        let automatic = settings.automatic;
        // On a new computer the folders may only exist in the copies yet. The
        // pass then writes down that it waits for them, and copies nothing.
        let has_files = !sources::expected(&setup.draft).is_empty();
        if !self.save_draft() {
            return Task::none();
        }
        self.home.only = None;
        self.home.asked = has_files.then(Instant::now);
        let (places, schedule) = (self.places.clone(), self.schedule.clone());
        let leave = self.leave_setup();
        let (Some(places), Some(schedule)) = (places, schedule) else {
            return leave;
        };
        // The timer first: systemd then runs this copy too, and it outlives
        // the window whatever closes it. Without a timer the copy starts all
        // the same.
        let start = background::once(move || {
            let installed = match schedule.state() {
                TimerState::Unsupported => Ok(()),
                _ if automatic => schedule.install(&settings),
                _ => Ok(()),
            };
            request::start(&places, &id, Request::Do(Job::Copy))?;
            installed
        });
        Task::batch([leave, start.map(|result| HomeMessage::Asked(result).into())])
    }

    fn leave_setup(&mut self) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        // A destination that never got its repository leaves nothing behind,
        // not even a password. One that has a repository stays in Preferences,
        // to be finished, also when the creation was stopped before it could
        // tell the number.
        let is_new = setup.place.as_ref().is_some_and(|one| !one.spot.existing);
        let abandoned = setup
            .draft
            .destinations
            .iter()
            .find(|one| one.repository.is_none() && !(is_new && one.address.is_there()))
            .map(|one| one.id.clone());
        if let Some(id) = &abandoned {
            setup.draft.destinations.retain(|one| one.id != *id);
            self.save_draft();
        }
        self.sheet = None;
        self.page = Page::Home;
        let forget = abandoned.map_or_else(Task::none, |id| {
            background::once(move || {
                if let Err(failure) = keyring::forget(&id) {
                    tracing::warn!("cannot forget a password: {failure:?}");
                }
            })
            .discard()
        });
        Task::batch([forget, self.read_status()])
    }

    /// Writes the draft. A failure is shown, and stops the step.
    fn save_draft(&mut self) -> bool {
        let Page::Setup(setup) = &mut self.page else {
            return false;
        };
        let saved = match &self.places {
            Some(places) => setup.draft.save(places),
            None => Err(io::ErrorKind::NotFound.into()),
        };
        if let Err(error) = saved {
            setup.working = None;
            self.notice = Some(Notice::not_saved(&error));
            return false;
        }
        true
    }
}

impl From<SetupMessage> for Message {
    fn from(message: SetupMessage) -> Self {
        Self::Setup(Box::new(message))
    }
}
