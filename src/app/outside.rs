//! What is not in the copies, once its card is open: what the user picked there,
//! the answers, and the count of the sizes.

use super::{App, Message, Notice};
use crate::background::{self, Event};
use crate::engine::caches;
use crate::engine::exclusion::Exclusion;
use crate::engine::outside::{self, Place, Size, Sizes, Subject, Why};
use crate::engine::restic::Cancel;
use crate::engine::settings::Settings;
use crate::i18n::t;
use crate::wording::amount::count;
use iced::Task;
use iced::time::{Duration, Instant};
use std::collections::HashSet;
use std::path::PathBuf;

/// The cards of a section that are drawn at first, and with each click after
/// that. A disk of projects holds thousands of folders to make again, and each
/// card costs a little at each frame.
const FIRST: usize = 50;
const MORE: usize = 200;

#[derive(Debug)]
pub struct Outside {
    /// Cards of one kind only: they are all brought into the copies, or all left
    /// out of them.
    pub chosen: HashSet<Subject>,
    /// How many cards of each section are drawn.
    pub limit: usize,
    /// The hidden folders are on the screen, one by one.
    pub in_group: bool,
    /// The sizes are being counted.
    pub counting: Option<Counting>,
}

#[derive(Debug)]
pub struct Counting {
    /// How many folders are done, and how many there are.
    pub done: usize,
    pub total: usize,
    /// The files met so far.
    pub files: u64,
    cancel: Cancel,
}

impl Default for Outside {
    fn default() -> Self {
        Self {
            chosen: HashSet::new(),
            limit: FIRST,
            in_group: false,
            counting: None,
        }
    }
}

impl Counting {
    #[cfg(test)]
    pub fn made_up(done: usize, total: usize, files: u64) -> Self {
        Self {
            done,
            total,
            files,
            cancel: Cancel::default(),
        }
    }
}

/// One more step of the count.
#[derive(Debug, Clone)]
pub struct Counted {
    done: usize,
    files: u64,
    size: Option<(PathBuf, Size)>,
}

#[derive(Debug, Clone)]
pub enum OutsideMessage {
    Tick(Subject),
    /// Chooses everything that could be made again, or lets go of it.
    TickRebuildable,
    /// Draws more cards.
    More,
    /// Opens the group of the hidden folders, or closes it.
    Group(bool),
    /// Does what the button says to everything that is chosen.
    Answer,
    StopCounting,
    Counted(Event<Counted, ()>),
}

impl Outside {
    pub fn is_chosen(&self, subject: &Subject) -> bool {
        self.chosen.contains(subject)
    }

    /// Nothing is chosen, and each section starts with its largest cards.
    pub fn start_over(&mut self, in_group: bool) {
        self.in_group = in_group;
        self.chosen.clear();
        self.limit = FIRST;
    }
}

impl App {
    /// The cards of the page: the places, or what the group holds.
    pub fn places_outside(&self) -> &[Place] {
        let all = &self.around.outside;
        if !self.outside.in_group {
            return all;
        }
        let group = all.iter().find(|one| one.subject == Subject::Hidden);
        group.map_or(&[], |group| &group.inside)
    }

    /// The chosen places that are still on the list.
    pub fn chosen_outside(&self) -> Vec<&Place> {
        let places = self.places_outside().iter();
        places
            .filter(|place| self.outside.is_chosen(&place.subject))
            .collect()
    }

    pub(super) fn update_outside(&mut self, message: OutsideMessage) -> Task<Message> {
        match message {
            OutsideMessage::Tick(subject) => {
                self.tick_outside(subject);
                Task::none()
            }
            OutsideMessage::Group(open) => {
                self.outside.start_over(open);
                Task::none()
            }
            OutsideMessage::TickRebuildable => {
                let all = self.rebuildable();
                let has_all = self.outside.chosen == all;
                self.outside.chosen = if has_all { HashSet::new() } else { all };
                Task::none()
            }
            OutsideMessage::More => {
                self.outside.limit += MORE;
                Task::none()
            }
            OutsideMessage::Answer => self.answer_outside(),
            OutsideMessage::StopCounting => {
                if let Some(counting) = &self.outside.counting {
                    counting.cancel.stop();
                }
                Task::none()
            }
            OutsideMessage::Counted(Event::Progress(counted)) => {
                if let Some(counting) = &mut self.outside.counting {
                    counting.done = counted.done;
                    counting.files = counted.files;
                }
                if let Some((folder, size)) = counted.size {
                    outside::set_size(&mut self.around.outside, &folder, size);
                }
                Task::none()
            }
            OutsideMessage::Counted(Event::Done(())) => {
                self.outside.counting = None;
                self.read_status()
            }
        }
    }

    fn tick_outside(&mut self, subject: Subject) {
        if self.outside.chosen.remove(&subject) {
            return;
        }
        let kind = |place: &Place| (place.is_copied(), place.has_answer());
        let mut places = self.places_outside().iter();
        let Some(wanted) = places.find(|one| one.subject == subject).map(kind) else {
            return;
        };
        // One button cannot do two things, and a card with nothing to do is
        // only there to be read.
        let chosen = self.chosen_outside().into_iter();
        let same = chosen.filter(|one| kind(one) == wanted && one.has_answer());
        let same: HashSet<_> = same.map(|one| one.subject.clone()).collect();
        self.outside.chosen = same;
        self.outside.chosen.insert(subject);
    }

    /// What could be made again and be left out.
    pub fn rebuildable(&self) -> HashSet<Subject> {
        let places = self.places_outside().iter();
        places
            .filter(|one| one.is_copied() && one.has_answer())
            .map(|one| one.subject.clone())
            .collect()
    }

    fn answer_outside(&mut self) -> Task<Message> {
        let places: Vec<Place> = self.chosen_outside().into_iter().cloned().collect();
        let is_out = places.iter().all(Place::is_copied);
        if places.is_empty() || !places.iter().all(Place::has_answer) {
            return Task::none();
        }
        self.outside.chosen.clear();
        let key = if is_out { "now_left_out" } else { "now_copied" };
        let number = places.len() as u64;
        let changed = self.change(move |settings| {
            for place in &places {
                apply(place, settings);
            }
        });
        // A failure to save has a notice of its own.
        if self.notice.is_none() {
            self.notice = Some(Notice::information(&count(key, number)));
        }
        changed
    }

    /// Counts what has no size yet, or an old one. What was counted stays when
    /// it is stopped.
    pub(super) fn count_sizes(&mut self) -> Task<Message> {
        let (Some(places), Some(settings)) = (self.places.clone(), self.settings().cloned()) else {
            return Task::none();
        };
        if self.outside.counting.is_some() {
            return Task::none();
        }
        let list = self.around.outside.clone();
        let now = self.now.clone();
        let mut sizes = Sizes::load(&places);
        let folders = outside::to_count(&list, &sizes, &now);
        // The walk of a copy says the rest. Without a recent one, nothing tells
        // what is inside the chosen folders.
        let must_scan = outside::is_old(self.around.scan.at, &now);
        let total = folders.len() + usize::from(must_scan);
        if total == 0 {
            return Task::none();
        }
        let cancel = Cancel::default();
        self.outside.counting = Some(Counting {
            done: 0,
            total,
            files: 0,
            cancel: cancel.clone(),
        });
        background::run(move |progress| {
            sizes.keep(&outside::countable(&list));
            let folders_to_count = folders.len();
            let (mut files, mut last) = (0, Instant::now());
            // One folder may take minutes, and must show that it goes on.
            let mut say = |done, files| {
                const PAUSE: Duration = Duration::from_millis(400);
                if last.elapsed() >= PAUSE {
                    last = Instant::now();
                    progress.send(Counted {
                        done,
                        files,
                        size: None,
                    });
                }
            };
            for (index, folder) in folders.into_iter().enumerate() {
                let on_files = |so_far| say(index, files + so_far);
                let Some(size) = outside::count(&folder, &settings, &cancel, on_files) else {
                    return;
                };
                files += size.files;
                sizes.set(folder.clone(), size);
                if let Err(error) = sizes.save(&places) {
                    tracing::warn!("cannot save the sizes: {error}");
                }
                progress.send(Counted {
                    done: index + 1,
                    files,
                    size: Some((folder, size)),
                });
            }
            if must_scan
                && let Some(scan) = caches::scan(&settings, &cancel, |so_far| {
                    say(folders_to_count, files + so_far);
                })
                && let Err(error) = scan.save(&places)
            {
                tracing::warn!("cannot save the list of skipped caches: {error}");
            }
        })
        .map(|event| OutsideMessage::Counted(event).into())
    }

    /// Is there room for this much more on every disk that receives the copies?
    pub fn room_for(&self, bytes: u64) -> bool {
        let Some(status) = self.status() else {
            return true;
        };
        let mut disks = status.destinations.iter();
        disks.all(|one| {
            let space = self.around.space.get(&one.destination.id);
            space.is_none_or(|space| bytes <= space.usable())
        })
    }
}

/// Brings a place into the copies, or leaves it out of them.
fn apply(place: &Place, settings: &mut Settings) {
    match (&place.subject, &place.why) {
        (Subject::Folder(path), Why::Rebuildable(_)) => {
            let rule = Exclusion::of_path(path);
            let rule = rule.filter(|rule| !settings.exclusions.contains(rule));
            settings.exclusions.extend(rule);
        }
        (Subject::Folder(path), Why::Cache) => settings.kept_caches.push(path.clone()),
        (Subject::Folder(path), _) => {
            // The whole takes the place of its parts.
            settings.folders.retain(|one| !one.starts_with(path));
            settings.folders.push(path.clone());
        }
        (Subject::Rule(rule), _) => settings.exclusions.retain(|one| one != rule),
        (Subject::Games, _) => settings.game_saves = true,
        (Subject::Hidden | Subject::Loose | Subject::GameCaches, _) => {}
    }
}

/// The name of a place on its card.
pub fn name_of(subject: &Subject) -> String {
    match subject {
        Subject::Folder(path) => {
            let name = path.file_name().unwrap_or(path.as_os_str());
            name.to_string_lossy().into_owned()
        }
        Subject::Rule(rule) => {
            let text = rule.as_str();
            text.rsplit(std::path::MAIN_SEPARATOR)
                .next()
                .unwrap_or(text)
                .to_string()
        }
        Subject::Games => t("games").to_string(),
        Subject::Hidden => t("outside_hidden").to_string(),
        Subject::Loose => t("outside_loose").to_string(),
        Subject::GameCaches => t("outside_game_caches").to_string(),
    }
}

impl From<OutsideMessage> for Message {
    fn from(message: OutsideMessage) -> Self {
        Self::Outside(message)
    }
}
