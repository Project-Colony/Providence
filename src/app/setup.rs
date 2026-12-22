//! The first run, and any destination added later: what to copy, on which
//! disk, and the recovery sheet.

use super::home::HomeMessage;
use super::sheet::SheetView;
use super::{App, Message, Notice, Page, pick};
use crate::background::{self, Event};
use crate::engine::caches::{self, Scan, SkippedCache};
use crate::engine::history::Task as Job;
use crate::engine::password::Password;
use crate::engine::restic::{Cancel, Restic};
use crate::engine::schedule::TimerState;
use crate::engine::settings::{Destination, DiskKind, Settings};
use crate::engine::setup::{self, Spot};
use crate::engine::{Failure, disk, files, keyring, repository, request};
use crate::i18n::t;
use crate::wording;
use iced::Task;
use iced::time::{Duration, Instant};
use std::collections::BTreeMap;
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
    pub scans: BTreeMap<PathBuf, Counting>,
    pub typed: String,
    /// Why the last folder was not accepted.
    pub refusal: Option<&'static str>,
    /// The other disks of this computer, with their free space.
    pub disks: Vec<(PathBuf, Option<u64>)>,
    /// When they were last looked for.
    looked: Instant,
    pub place: Option<Place>,
    /// The repository is being created or opened.
    pub working: Option<Cancel>,
    /// The user gave up meanwhile. What was started must end first: it may
    /// have made a repository, whose password must then be kept.
    leaving: bool,
    pub problem: Option<Failure>,
    /// There is a finished destination already: this can be given up.
    pub adding: bool,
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
    /// The disks that are there now.
    Disks(Vec<(PathBuf, Option<u64>)>),
    Name(String),
    Disk(DiskKind),
    Password(String),
    Continue,
    Back,
    Repository(Result<String, Failure>),
    /// Reads the password again, after a keyring that did not answer.
    Reload,
    Finish,
    GiveUp,
}

impl Setup {
    /// Picks up where the saved settings stopped.
    pub fn new(settings: Settings) -> Self {
        let unfinished = settings.destinations.iter().find(|one| !one.is_ready());
        let step = match unfinished {
            _ if settings.folders.is_empty() => Step::Folders,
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
            scans: BTreeMap::new(),
            typed: String::new(),
            refusal: None,
            disks: disks(),
            looked: Instant::now(),
            working: None,
            leaving: false,
            problem: None,
            adding: settings.is_ready(),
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
            Step::Folders => !self.draft.folders.is_empty(),
            Step::Disk => {
                self.working.is_none()
                    && self.place.as_ref().is_some_and(|place| {
                        !place.name.trim().is_empty()
                            && (!place.spot.existing
                                || self.destination().is_some()
                                || Password::typed(&place.password).is_some())
                    })
            }
            Step::Sheet => self.total().2,
        }
    }

    /// Does the disk have room for the files? `None` when nobody knows yet.
    pub fn has_room(&self) -> Option<bool> {
        let (_, bytes, over) = self.total();
        let free = self.place.as_ref()?.spot.free?;
        (over || bytes > free).then_some(bytes < free)
    }

    fn remove(&mut self, folder: &Path) {
        self.draft.folders.retain(|one| one != folder);
        if let Some(Counting::Running(_, cancel)) = self.scans.remove(folder) {
            cancel.stop();
        }
    }

    fn choose_disk(&mut self, folder: &Path) {
        // An earlier choice that led nowhere must not refuse this one.
        self.draft.destinations.retain(Destination::is_ready);
        self.problem = None;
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
        path: destination.path.clone(),
        existing: false,
        disk: destination.disk,
        same_disk: false,
        free: None,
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

fn disks() -> Vec<(PathBuf, Option<u64>)> {
    disk::mounted()
        .into_iter()
        .map(|path| {
            let free = disk::free_space(&path);
            (path, free)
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
        let folders = setup.draft.folders.clone();
        let sheet = (setup.step == Step::Sheet)
            .then(|| setup.destination().cloned())
            .flatten();
        self.page = Page::Setup(Box::new(setup));
        self.preferences_open = false;
        self.home.panel = super::home::Panel::None;

        let mut tasks = vec![self.look_for_restic()];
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
                background::once(disks).map(|disks| SetupMessage::Disks(disks).into())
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
        setup.scans.insert(folder.clone(), started);
        let alone = Settings {
            folders: vec![folder.clone()],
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
                let folders = setup.draft.folders.clone();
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
            SetupMessage::Disks(disks) => setup.disks = disks,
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
                match setup.step {
                    Step::Disk if setup.adding => return self.leave_setup(),
                    Step::Disk => setup.step = Step::Folders,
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
                setup.step = Step::Disk;
                if self.save_draft() && is_complete {
                    return self.leave_setup();
                }
                Task::none()
            }
            Step::Disk => self.prepare_disk(),
            Step::Sheet => self.finish_setup(),
        }
    }

    /// Creates the repository, or opens the one that is there. The destination
    /// is saved first: whatever happens next, its password can be found again.
    fn prepare_disk(&mut self) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        let Some(place) = setup.place.clone() else {
            return Task::none();
        };
        let password = Password::typed(&place.password).filter(|_| place.spot.existing);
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
                match setup::destination(name, place.spot.path.clone(), place.disk) {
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
        let saved = self.save_draft();
        let (Some(places), Some(destination), true) = (self.places.clone(), destination, saved)
        else {
            return Task::none();
        };
        background::once(move || match password {
            Some(password) => {
                setup::open_repository(&places, &settings, &destination, password, &cancel)
            }
            None => setup::create_repository(&places, &settings, &destination, &cancel),
        })
        .map(|result| SetupMessage::Repository(result).into())
    }

    fn repository_ready(&mut self, result: Result<String, Failure>) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        setup.working = None;
        let leaving = setup.leaving;
        let number = match result {
            Ok(number) => number,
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
                one.repository = Some(number.clone());
            }
        }
        setup.step = Step::Sheet;
        // Someone who just typed the password of existing copies has it.
        let typed = setup
            .place
            .as_ref()
            .map_or_else(String::new, |place| place.password.clone());
        let destination = setup.destination().cloned();
        self.save_draft();
        if leaving {
            return self.leave_setup();
        }
        let Some(destination) = destination else {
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
        let automatic = setup.draft.automatic;
        if !self.save_draft() {
            return Task::none();
        }
        self.home.destination = Some(id.clone());
        self.home.asked = Some(Instant::now());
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
                _ if automatic => schedule.install(),
                _ => Ok(()),
            };
            request::start(&places, &id, Job::Copy)?;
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
            .find(|one| one.repository.is_none() && !(is_new && repository::is_present(&one.path)))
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
