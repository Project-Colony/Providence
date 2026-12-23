//! The Copies category of Preferences: folders, what is left out, the disks,
//! the schedule and restic.

use super::{App, Message, Notice, Page, pick};
use crate::background;
use crate::engine::catalogue;
use crate::engine::cleaning::Agreed;
use crate::engine::exclusion::Exclusion;
use crate::engine::repository::path_on_disk;
use crate::engine::restic::Restic;
use crate::engine::schedule::TimerState;
use crate::engine::settings::{DiskKind, Settings};
use crate::engine::unread::{AcceptedGroup, Reason};
use crate::engine::{Failure, setup};
use crate::i18n::t;
use crate::wording;
use crate::wording::state::Mood;
use iced::Task;
use jiff::Timestamp;
use std::path::{Path, PathBuf};

/// What is typed or half done on the page. The rest is in the settings.
#[derive(Debug, Default)]
pub struct Copies {
    pub folder: String,
    pub exclusion: String,
    pub refusal: Option<&'static str>,
    /// The destination whose removal was asked for, and waits for a yes.
    pub removing: Option<String>,
    /// What was found the last time Providence looked for restic.
    pub restic: Option<Result<Restic, Failure>>,
}

#[derive(Debug, Clone)]
pub enum CopiesMessage {
    TypedFolder(String),
    AddTyped,
    PickFolder,
    AddFolder(Option<PathBuf>),
    RemoveFolder(PathBuf),
    TypedExclusion(String),
    AddExclusion,
    PickExclusion,
    ExcludeFolder(Option<PathBuf>),
    RemoveExclusion(Exclusion),
    SkipCaches(bool),
    /// The files a folder has lost were meant to go.
    AcceptDrop(String),
    /// These copies were meant to go, by number.
    AcceptGone(Vec<String>),
    /// This file changed for a reason the user knows.
    AcceptChange(String),
    /// The files of this folder changed all at once for a reason the user knows.
    AcceptUpheaval(String),
    /// These files cannot be read, and the user knows it. With the `group` when it
    /// holds more files than there are names.
    AcceptUnread {
        files: Vec<String>,
        group: Option<(Reason, u64)>,
    },
    /// These files are not to be copied, by path inside a copy.
    ExcludeFiles(Vec<String>),
    GameSaves(bool),
    /// Keep the names of the files for the search, or remove them.
    Search(bool),
    /// This cache was copied all the same, and is not to be any more.
    SkipCache(PathBuf),
    Kind(String, DiskKind),
    Remove(String),
    Keep,
    RemoveForGood(String),
    AddDestination,
    Automatic(bool),
    Repair,
    Repaired(Result<(), Failure>),
    Scheduled(Result<(), Failure>),
    PickRestic,
    Restic(Option<PathBuf>),
    FoundRestic(Result<Restic, Failure>),
}

impl App {
    pub(super) fn update_copies(&mut self, message: CopiesMessage) -> Task<Message> {
        match message {
            CopiesMessage::TypedFolder(text) => {
                self.copies.folder = text;
                self.copies.refusal = None;
                Task::none()
            }
            CopiesMessage::AddTyped => {
                let folder = pick::typed(&self.copies.folder);
                self.protect(&folder)
            }
            CopiesMessage::PickFolder => {
                pick::folder(t("pick_folder")).map(|path| CopiesMessage::AddFolder(path).into())
            }
            CopiesMessage::AddFolder(folder) => {
                folder.map_or_else(Task::none, |folder| self.protect(&folder))
            }
            CopiesMessage::RemoveFolder(folder) => {
                self.change(move |settings| settings.folders.retain(|one| *one != folder))
            }
            CopiesMessage::TypedExclusion(text) => {
                self.copies.exclusion = text;
                self.copies.refusal = None;
                Task::none()
            }
            CopiesMessage::AddExclusion => {
                let typed = pick::typed(&self.copies.exclusion);
                let typed = typed.to_string_lossy();
                let settings = self.settings();
                let rule = settings.map(|settings| setup::rule_to_leave_out(&typed, settings));
                rule.map_or_else(Task::none, |rule| self.exclude(rule))
            }
            CopiesMessage::PickExclusion => pick::folder(t("pick_exclusion"))
                .map(|path| CopiesMessage::ExcludeFolder(path).into()),
            CopiesMessage::ExcludeFolder(folder) => folder.map_or_else(Task::none, |folder| {
                let settings = self.settings();
                let rule = settings.map(|settings| setup::path_to_leave_out(&folder, settings));
                rule.map_or_else(Task::none, |rule| self.exclude(rule))
            }),
            CopiesMessage::RemoveExclusion(rule) => {
                self.change(move |settings| settings.exclusions.retain(|one| *one != rule))
            }
            CopiesMessage::SkipCaches(skip) => {
                self.change(move |settings| settings.skip_caches = skip)
            }
            CopiesMessage::AcceptDrop(folder) => {
                let now = self.now.timestamp();
                self.change(move |settings| {
                    settings.accepted_drops.insert(folder.clone(), now);
                })
            }
            CopiesMessage::AcceptGone(copies) => {
                self.change(move |settings| settings.known_gone.extend(copies.iter().cloned()))
            }
            CopiesMessage::AcceptChange(path) => {
                let now = self.now.timestamp();
                self.change(move |settings| {
                    settings.accepted_changes.insert(path.clone(), now);
                })
            }
            CopiesMessage::AcceptUpheaval(folder) => {
                let now = self.now.timestamp();
                self.change(move |settings| {
                    settings.accepted_upheavals.insert(folder.clone(), now);
                })
            }
            CopiesMessage::AcceptUnread { files, group } => {
                let at = self.now.timestamp();
                self.change(move |settings| {
                    let files = files.iter().map(|file| (file.clone(), at));
                    settings.accepted_unread.extend(files);
                    if let Some((reason, files)) = &group {
                        let groups = &mut settings.accepted_unread_groups;
                        groups.retain(|one| one.reason != *reason);
                        groups.push(AcceptedGroup {
                            reason: reason.clone(),
                            files: *files,
                            at,
                        });
                    }
                })
            }
            CopiesMessage::ExcludeFiles(files) => self.exclude_files(files),
            CopiesMessage::Search(wanted) => self.switch_search(wanted),
            CopiesMessage::GameSaves(wanted) => {
                self.change(move |settings| settings.game_saves = wanted)
            }
            CopiesMessage::SkipCache(path) => {
                self.change(move |settings| settings.kept_caches.retain(|one| *one != path))
            }
            CopiesMessage::Kind(id, disk) => {
                let saved = self.change(move |settings| {
                    for one in &mut settings.destinations {
                        if one.id == id {
                            one.disk = disk;
                        }
                    }
                });
                // Only a removable disk starts a copy when it is plugged in.
                Task::batch([saved, self.follow_schedule()])
            }
            CopiesMessage::Remove(id) => {
                self.copies.removing = Some(id);
                Task::none()
            }
            CopiesMessage::Keep => {
                self.copies.removing = None;
                Task::none()
            }
            CopiesMessage::RemoveForGood(id) => {
                self.copies.removing = None;
                if let Some(places) = &self.places
                    && let Err(error) = Agreed::remove(places, &id)
                {
                    tracing::warn!("cannot forget what was to be removed: {error}");
                }
                // The password stays in the keyring: the copies stay on the
                // disk, and nothing else on this computer opens them.
                let saved =
                    self.change(move |settings| settings.destinations.retain(|one| one.id != id));
                Task::batch([saved, self.follow_schedule()])
            }
            CopiesMessage::AddDestination => match self.settings().cloned() {
                Some(settings) => self.begin_setup(settings),
                None => Task::none(),
            },
            CopiesMessage::Automatic(automatic) => {
                let saved = self.change(move |settings| settings.automatic = automatic);
                Task::batch([saved, self.follow_schedule()])
            }
            CopiesMessage::Repair => self.repair_schedule(),
            CopiesMessage::Repaired(result) => {
                self.notice = Some(match result {
                    Ok(()) => Notice::information(t("repaired")),
                    Err(failure) => Notice::failure(&failure),
                });
                self.read_status()
            }
            CopiesMessage::Scheduled(result) => {
                if let Err(failure) = result {
                    self.notice = Some(Notice::failure(&failure));
                }
                self.read_status()
            }
            CopiesMessage::PickRestic => {
                pick::file(t("pick_restic")).map(|path| CopiesMessage::Restic(path).into())
            }
            CopiesMessage::Restic(path) => {
                let saved = self.change(move |settings| settings.restic.clone_from(&path));
                Task::batch([saved, self.look_at_restic()])
            }
            CopiesMessage::FoundRestic(found) => {
                self.copies.restic = Some(found);
                Task::none()
            }
        }
    }

    fn protect(&mut self, folder: &Path) -> Task<Message> {
        let Some(settings) = self.settings() else {
            return Task::none();
        };
        match setup::folder_to_copy(folder, settings) {
            Ok(folder) => {
                self.copies.folder.clear();
                self.copies.refusal = None;
                self.change(move |settings| settings.folders.push(folder.clone()))
            }
            Err(refusal) => {
                self.copies.refusal = Some(wording::refusal(&refusal));
                Task::none()
            }
        }
    }

    /// Leaves these files out of the copies, by path inside a copy.
    fn exclude_files(&mut self, files: Vec<String>) -> Task<Message> {
        let rules: Vec<_> = files
            .into_iter()
            .filter_map(|file| Some((Exclusion::of_path(&path_on_disk(&file))?, file)))
            .collect();
        if rules.is_empty() {
            self.notice = Some(Notice {
                mood: Mood::Warning,
                what: t("cannot_exclude").to_string(),
                todo: Some(t("cannot_exclude_todo").to_string()),
                detail: None,
                until: None,
                left_out: Vec::new(),
            });
            return Task::none();
        }
        self.change(move |settings| {
            // The next copy is made without them. Until then they are no question
            // any more.
            let now = Timestamp::now();
            for (rule, file) in &rules {
                if !settings.exclusions.contains(rule) {
                    settings.exclusions.push(rule.clone());
                }
                settings.accepted_unread.insert(file.clone(), now);
            }
        })
    }

    /// Without the search, no list of names stays on the disk.
    fn switch_search(&mut self, wanted: bool) -> Task<Message> {
        let changed = self.change(move |settings| settings.search = wanted);
        self.search_again();
        let Some(places) = self.places.clone().filter(|_| !wanted) else {
            return changed;
        };
        let removed = background::once(move || {
            if let Err(error) = catalogue::remove_all(&places) {
                tracing::warn!("cannot remove the names of the files: {error}");
            }
        });
        Task::batch([changed, removed.discard()])
    }

    fn exclude(&mut self, rule: Result<Exclusion, setup::Refusal>) -> Task<Message> {
        let rule = match rule {
            Ok(rule) => rule,
            Err(refusal) => {
                self.copies.refusal = Some(wording::refusal(&refusal));
                return Task::none();
            }
        };
        self.copies.exclusion.clear();
        self.copies.refusal = None;
        self.change(move |settings| {
            if !settings.exclusions.contains(&rule) {
                settings.exclusions.push(rule.clone());
            }
        })
    }

    /// Changes the settings, saves them, and reads the state again. They change
    /// on the screen only if they were saved.
    ///
    /// The change is made to what the file holds now, not to what this window
    /// read earlier: whatever else was written since stays.
    pub(super) fn change(&mut self, change: impl Fn(&mut Settings)) -> Task<Message> {
        let Some(places) = &self.places else {
            return Task::none();
        };
        let mut settings = match Settings::load(places) {
            Ok(settings) => settings,
            Err(failure) => {
                self.notice = Some(Notice::failure(&failure));
                return Task::none();
            }
        };
        change(&mut settings);
        if let Err(error) = settings.save(places) {
            tracing::warn!("cannot save the settings: {error}");
            self.notice = Some(Notice::not_saved(&error));
            return Task::none();
        }
        if let Some(Ok(status)) = &mut self.status {
            status.settings = settings;
        }
        // Preferences can be opened from the setup, which saves its own copy
        // of the settings later.
        if let Page::Setup(setup) = &mut self.page {
            change(&mut setup.draft);
        }
        self.read_status()
    }

    /// Makes the timer of systemd follow the settings: written, repaired, or
    /// taken away.
    pub(super) fn follow_schedule(&self) -> Task<Message> {
        let (Some(settings), Some(schedule)) = (self.settings(), self.schedule.clone()) else {
            return Task::none();
        };
        let settings = settings.clone();
        let wanted = settings.automatic && settings.is_ready();
        background::once(move || match schedule.state() {
            TimerState::Unsupported => Ok(()),
            _ if wanted => schedule.install(&settings),
            _ => schedule.remove(),
        })
        .map(|result| CopiesMessage::Scheduled(result).into())
    }

    /// Starts the timer again, whatever it says of itself.
    fn repair_schedule(&self) -> Task<Message> {
        let (Some(settings), Some(schedule)) = (self.settings(), self.schedule.clone()) else {
            return Task::none();
        };
        let settings = settings.clone();
        background::once(move || schedule.repair(&settings))
            .map(|result| CopiesMessage::Repaired(result).into())
    }

    /// The skipped caches were on the screen: they are no news any more.
    pub(super) fn see_caches(&mut self) {
        let Some(settings) = self.settings() else {
            return;
        };
        let new: Vec<_> = self
            .around
            .scan
            .unseen(settings)
            .map(|c| c.path.clone())
            .collect();
        if !new.is_empty() {
            // Nothing the state depends on: no need to read it again.
            let _ = self.change(move |settings| settings.seen_caches.extend(new.iter().cloned()));
        }
    }

    pub(super) fn look_at_restic(&self) -> Task<Message> {
        let chosen = self.settings().and_then(|settings| settings.restic.clone());
        background::once(move || Restic::find(chosen.as_deref()))
            .map(|found| CopiesMessage::FoundRestic(found).into())
    }
}

impl From<CopiesMessage> for Message {
    fn from(message: CopiesMessage) -> Self {
        Self::Copies(message)
    }
}
