//! Making room on a disk. The days that would go are hollow on the timeline, a click on
//! one keeps it for ever, and nothing leaves before the user has said so.

use super::home::{HomeMessage, Looked, Panel};
use super::{App, Message, Notice};
use crate::background;
use crate::engine::Failure;
use crate::engine::cleaning::{self, Agreed, Facts, Leaving, Obstacle};
use crate::engine::history::Task as Job;
use crate::engine::messages::Snapshot;
use crate::engine::request::{self, Request};
use crate::engine::restic::{Cancel, WEIGHS};
use crate::engine::settings::KeptDay;
use crate::engine::status::Status;
use crate::i18n::{t, t_with};
use crate::wording;
use iced::Task;
use std::collections::HashSet;

/// What would go from one disk, while the user looks at it.
#[derive(Debug)]
pub struct Cleaning {
    pub destination: String,
    /// Which destination was shown alone before.
    only: Option<String>,
    /// `None` until the repository has answered.
    found: Option<Found>,
    /// The copies that go, the oldest first.
    pub going: Vec<Snapshot>,
    pub room: Room,
    /// Now, and not in a week.
    pub at_once: bool,
    cancel: Cancel,
}

/// What a repository holds, and what the rule lets go of it.
#[derive(Debug, Clone)]
pub struct Found {
    pub listed: Vec<Snapshot>,
    pub thinned: HashSet<String>,
}

/// How much room there would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Room {
    Asking,
    Known(u64),
    Unknown(Failure),
}

#[derive(Debug, Clone)]
pub enum CleaningMessage {
    /// Shows what would go from this disk.
    Look(String),
    /// With the state as it is after that look at the copies.
    Found(Result<(Found, Box<Status>), Failure>),
    /// The room these copies take, by number.
    Weighed(Vec<String>, Result<u64, Failure>),
    /// Keeps the day of a hollow bar, or lets a kept one go.
    Press(usize),
    AtOnce(bool),
    Agree,
    /// Nothing goes after all.
    GiveUp,
    /// What was agreed is no longer.
    Withdraw(String),
    /// What was agreed is not to wait any longer.
    Hurry(String),
    /// Keeps the day under the handle for ever, or not any more.
    Keep(bool),
}

impl Cleaning {
    pub fn is_ready(&self) -> bool {
        self.found.is_some()
    }

    fn numbers(&self) -> Vec<String> {
        self.going.iter().map(|one| one.id.clone()).collect()
    }

    #[cfg(test)]
    pub fn sample(destination: &str, found: Option<Found>, room: Room) -> Self {
        Self {
            destination: destination.into(),
            only: None,
            found,
            going: Vec::new(),
            room,
            at_once: false,
            cancel: Cancel::default(),
        }
    }
}

impl Drop for Cleaning {
    fn drop(&mut self) {
        self.cancel.stop();
    }
}

impl App {
    /// Why nothing may go from this disk now.
    pub fn obstacle(&self, destination: &str) -> Option<Obstacle> {
        let status = self.status()?;
        let mut all = status.destinations.iter();
        let one = all.find(|one| one.destination.id == destination)?;
        let listed = self.home.listed(destination);
        cleaning::obstacle(one, &status.history, listed, status.last_pass, &self.now)
    }

    /// The copies the user agreed to remove that are still there, as far as anyone has
    /// seen.
    pub fn still_to_go<'a>(&self, destination: &str, agreed: &'a Agreed) -> Vec<&'a Leaving> {
        let all = self.status().map_or(&[][..], |one| &one.destinations);
        let removed = all.iter().find(|one| one.destination.id == destination);
        let is_removed =
            |copy: &Leaving| removed.is_some_and(|one| one.removed.contains(&copy.snapshot));
        // Empty until the disk was read.
        let listed = self.home.listed(destination);
        let is_listed = |copy: &Leaving| listed.iter().any(|one| one.is(&copy.snapshot));
        let is_there =
            |copy: &&Leaving| (listed.is_empty() || is_listed(copy)) && !is_removed(copy);
        agreed.copies.iter().filter(is_there).collect()
    }

    /// Does the user keep a day, whatever is removed?
    pub fn is_kept(&self, made: jiff::Timestamp) -> bool {
        let settings = self.settings();
        settings.is_some_and(|settings| cleaning::is_kept(made, &settings.kept_days))
    }

    /// The bars of the days whose copies all go: those of the question on the screen, or
    /// those the user agreed to.
    pub fn hollow_days(&self) -> Vec<bool> {
        let mut going: HashSet<&str> = HashSet::new();
        if let Some(cleaning) = &self.home.cleaning {
            going.extend(cleaning.going.iter().flat_map(Snapshot::numbers));
        } else if let Some(status) = self.status() {
            let agreed = status.cleaning.iter();
            let agreed = agreed.flat_map(|(id, agreed)| self.still_to_go(id, agreed));
            let agreed = agreed.filter(|one| !self.is_kept(one.made));
            going.extend(agreed.map(|one| one.snapshot.as_str()));
        }
        if going.is_empty() {
            return Vec::new();
        }
        self.home.past.bars_where(|day| {
            let goes = |copy: &crate::engine::timeline::DayCopy| {
                going.contains(copy.snapshot.as_str()) || going.contains(copy.recorded.as_str())
            };
            !day.copies.is_empty() && day.copies.iter().all(goes)
        })
    }

    /// The bars of the days that never go.
    pub fn kept_days(&self) -> Vec<bool> {
        if self.settings().is_none_or(|one| one.kept_days.is_empty()) {
            return Vec::new();
        }
        let past = &self.home.past;
        past.bars_where(|day| day.copies.iter().any(|copy| self.is_kept(copy.at)))
    }

    /// What to say about the restic that opened these copies, if it cannot say how much
    /// room old ones take.
    pub fn restic_too_old(&self, destination: &str) -> Option<String> {
        let restic = &self.home.opened(destination)?.restic;
        (restic.version < WEIGHS).then(|| needs(&restic.version.to_string()))
    }

    pub(super) fn update_cleaning(&mut self, message: CleaningMessage) -> Task<Message> {
        match message {
            CleaningMessage::Look(id) => self.look_for_room(id),
            CleaningMessage::Found(result) => self.found_what_goes(result),
            CleaningMessage::Weighed(copies, result) => {
                if let Some(cleaning) = &mut self.home.cleaning
                    && cleaning.numbers() == copies
                {
                    cleaning.room = result.map_or_else(Room::Unknown, Room::Known);
                }
                Task::none()
            }
            CleaningMessage::Press(bar) => self.press_day(bar),
            CleaningMessage::AtOnce(at_once) => {
                if let Some(cleaning) = &mut self.home.cleaning {
                    cleaning.at_once = at_once;
                }
                Task::none()
            }
            CleaningMessage::Agree => self.agree(),
            CleaningMessage::GiveUp => self.leave_cleaning(),
            CleaningMessage::Withdraw(id) => {
                let Some(places) = &self.places else {
                    return Task::none();
                };
                if let Err(error) = Agreed::remove(places, &id) {
                    self.notice = Some(Notice::not_saved(&error));
                    return self.read_status();
                }
                let agreed = self.status().and_then(|one| one.cleaning.get(&id));
                let has_begun =
                    agreed.is_some_and(|one| self.still_to_go(&id, one).len() < one.copies.len());
                self.notice = Some(Notice::information(t(if has_begun {
                    "cleaning_withdrawn_rest"
                } else {
                    "cleaning_withdrawn"
                })));
                // A pass that was killed on the way left notes that no longer hold.
                let places = places.clone();
                let is_unsettled = self.status().is_some_and(|one| one.history.has_doomed(&id));
                let settled = if is_unsettled {
                    background::once(move || request::wake(&places))
                        .map(|result| HomeMessage::Asked(result).into())
                } else {
                    Task::none()
                };
                Task::batch([self.read_status(), settled])
            }
            CleaningMessage::Hurry(id) => {
                let now = self.now.timestamp();
                let agreed = self.status().and_then(|one| one.cleaning.get(&id)).cloned();
                match agreed {
                    Some(agreed) => self.save_agreement(
                        &id,
                        &Agreed {
                            at: now,
                            due: now,
                            ..agreed
                        },
                    ),
                    None => Task::none(),
                }
            }
            CleaningMessage::Keep(keep) => match self.home.past.date() {
                Some(date) => self.keep_day(date, keep),
                None => Task::none(),
            },
        }
    }

    /// Reads what the rule of restic lets go. Nothing is written.
    fn look_for_room(&mut self, id: String) -> Task<Message> {
        if self.home.is_rescuing() {
            return self.wait_for_rescue();
        }
        let Some(access) = self.access(&id) else {
            return Task::none();
        };
        self.home.panel = Panel::None;
        self.home.trace = None;
        self.close_search();
        self.home.day.filter = None;
        self.home.day.is_open = false;
        self.home.folder = None;
        self.forget_rescue();
        self.notice = None;
        let cancel = Cancel::default();
        self.home.cleaning = Some(Cleaning {
            destination: id.clone(),
            only: self.home.only.replace(id.clone()),
            found: None,
            going: Vec::new(),
            room: Room::Asking,
            at_once: false,
            cancel: cancel.clone(),
        });
        let now = self.now.clone();
        let look = background::once(move || {
            let (places, _reading) = (access.places.clone(), access.reading()?);
            let Looked {
                repository,
                snapshots: listed,
                ..
            } = access.look(&cancel)?;
            let status = Status::read(&places, &now).map(Box::new)?;
            let mut all = status.destinations.iter();
            // Copies may have disappeared since the last look. That comes first.
            let is_whole = all.all(|one| one.destination.id != id || one.gone.is_empty());
            if is_whole && repository.restic.version < WEIGHS {
                return Err(Failure::ResticTooOld {
                    found: repository.restic.version.to_string(),
                });
            }
            let facts = Facts {
                history: &status.history,
                destination: &id,
                kept: &[],
                zone: now.time_zone(),
            };
            let thinned = match cleaning::host(&listed, &facts) {
                Some(host) => repository.thin(host, &cancel)?,
                None => HashSet::new(),
            };
            Ok((Found { listed, thinned }, status))
        });
        let refreshed = self.refresh_past();
        Task::batch([
            refreshed,
            look.map(|found| CleaningMessage::Found(found).into()),
        ])
    }

    fn found_what_goes(&mut self, result: Result<(Found, Box<Status>), Failure>) -> Task<Message> {
        let Some(cleaning) = &mut self.home.cleaning else {
            return Task::none();
        };
        let (found, status) = match result {
            Ok(found) => found,
            Err(failure) => {
                let left = self.leave_cleaning();
                if failure != Failure::Stopped {
                    let mut notice = Notice::failure(&failure);
                    if let Failure::ResticTooOld { found } = &failure {
                        notice.what = needs(found);
                        notice.todo = None;
                    }
                    self.notice = Some(notice);
                }
                return left;
            }
        };
        let id = cleaning.destination.clone();
        // Both are newer than what the button was drawn from.
        self.status = Some(Ok(status));
        self.home.set_listed(&id, found.listed.clone());
        if let Some(cleaning) = &mut self.home.cleaning {
            cleaning.found = Some(found);
        }
        let refreshed = self.refresh_past();
        if let Some(obstacle) = self.obstacle(&id) {
            let left = self.leave_cleaning();
            self.notice = Some(Notice::warning(wording::obstacle(obstacle)));
            return Task::batch([refreshed, left]);
        }
        let worked_out = self.work_out();
        // The hollow bars may be out of sight. The handle leads to the newest one.
        let going = self.home.cleaning.as_ref().and_then(|one| one.going.last());
        if let Some(newest) = going.map(|one| one.id.clone()) {
            self.home.past.choose_copy(&newest);
        }
        Task::batch([refreshed, worked_out])
    }

    /// Works out which copies go, and asks how much room they take.
    pub(super) fn work_out(&mut self) -> Task<Message> {
        let Some(status) = self.status() else {
            return Task::none();
        };
        let Some((cleaning, found)) = self
            .home
            .cleaning
            .as_ref()
            .and_then(|one| Some((one, one.found.as_ref()?)))
        else {
            return Task::none();
        };
        let facts = Facts {
            history: &status.history,
            destination: &cleaning.destination,
            kept: &status.settings.kept_days,
            zone: self.now.time_zone(),
        };
        let going = cleaning::going(&found.listed, &found.thinned, &facts);
        let going: Vec<Snapshot> = going.into_iter().cloned().collect();
        let access = self.access(&cleaning.destination);
        let Some(cleaning) = &mut self.home.cleaning else {
            return Task::none();
        };
        cleaning.going = going;
        let Some(access) = access else {
            return Task::none();
        };
        cleaning.cancel.stop();
        cleaning.cancel = Cancel::default();
        cleaning.room = Room::Asking;
        let (copies, cancel) = (cleaning.numbers(), cleaning.cancel.clone());
        let asked = copies.clone();
        background::once(move || {
            let _reading = access.reading()?;
            let repository = access.open(&cancel)?;
            let tight = repository
                .space(&cancel)?
                .is_some_and(|one| one.usable() == 0);
            repository.weigh(&asked, tight, &cancel)
        })
        .map(move |room| CleaningMessage::Weighed(copies.clone(), room).into())
    }

    /// A click on a bar while the question is on the screen.
    fn press_day(&mut self, bar: usize) -> Task<Message> {
        let is = |days: Vec<bool>| days.get(bar) == Some(&true);
        let (is_hollow, is_kept) = (is(self.hollow_days()), is(self.kept_days()));
        if !is_hollow && !is_kept {
            return Task::none();
        }
        self.keep_day(self.home.past.date_of(bar), is_hollow)
    }

    fn keep_day(&mut self, date: jiff::civil::Date, keep: bool) -> Task<Message> {
        let day = KeptDay::new(date, self.now.time_zone());
        let copies = self.home.past.made_on(date);
        let changed = self.change(move |settings| {
            // One that was kept in another time zone has other limits.
            let kept = &mut settings.kept_days;
            kept.retain(|one| *one != day && !copies.iter().any(|at| one.holds(*at)));
            if keep {
                kept.push(day);
            }
        });
        Task::batch([changed, self.work_out()])
    }

    fn agree(&mut self) -> Task<Message> {
        let Some(cleaning) = &self.home.cleaning else {
            return Task::none();
        };
        let Room::Known(bytes) = cleaning.room else {
            return Task::none();
        };
        if cleaning.going.is_empty() && bytes == 0 {
            return Task::none();
        }
        let going: Vec<&Snapshot> = cleaning.going.iter().collect();
        let agreed = Agreed::new(&going, bytes, cleaning.at_once, &self.now);
        let id = cleaning.destination.clone();
        let saved = self.save_agreement(&id, &agreed);
        Task::batch([saved, self.leave_cleaning()])
    }

    /// Writes down what the user agreed to, and starts the work if it is not to wait.
    fn save_agreement(&mut self, id: &str, agreed: &Agreed) -> Task<Message> {
        let Some(places) = self.places.clone() else {
            return Task::none();
        };
        if let Err(error) = agreed.save(&places, id) {
            self.notice = Some(Notice::not_saved(&error));
            return Task::none();
        }
        let read = self.read_status();
        if agreed.due > self.now.timestamp() {
            return read;
        }
        let id = id.to_string();
        let start = self.ask(vec![id], Request::Do(Job::Cleaning));
        Task::batch([read, start])
    }

    /// The timeline is what it was.
    pub(super) fn leave_cleaning(&mut self) -> Task<Message> {
        let Some(mut cleaning) = self.home.cleaning.take() else {
            return Task::none();
        };
        self.home.only = cleaning.only.take();
        self.refresh_past()
    }
}

fn needs(found: &str) -> String {
    let version = WEIGHS.to_string();
    t_with("cleaning_needs", &[("found", found), ("version", &version)])
}

impl From<CleaningMessage> for Message {
    fn from(message: CleaningMessage) -> Self {
        Self::Cleaning(message)
    }
}
