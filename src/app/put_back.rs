//! Putting what is ticked back where it was: the question about the files that are
//! not the same today, and the way back.

use super::rescue::{Doubt, Rescue};
use super::trace::Look;
use super::{App, Message, Notice};
use crate::background::{self, Event};
use crate::engine::Failure;
use crate::engine::preview::{self, Preview};
use crate::engine::progress::Amount;
use crate::engine::put_back::{self, Choice, Last, Order, Prepared, Step, Summary, Undone};
use crate::engine::restic::Cancel;
use crate::engine::restore::Unfinished;
use crate::i18n::{t, t_with};
use crate::wording::amount::count;
use crate::wording::date;
use crate::wording::state::Mood;
use iced::Task;

#[derive(Debug, Clone)]
pub enum PutBackMessage {
    /// The files go to their place, or to a new folder.
    InPlace(bool),
    Prepared(Event<Amount, Result<Box<Prepared>, Unfinished>>),
    /// An answer for one file, by its rank.
    Choose(usize, Choice),
    ChooseAll(Choice),
    /// Shows more of the files.
    More,
    /// Does what was chosen.
    Answer,
    Stepped(Result<Step, Failure>),
    /// Puts nothing more back.
    GiveUp,
    GaveUp(Option<Summary>),
    /// Shows what differs between the two versions of one file, by its rank.
    Compare(usize),
    Compared(usize, Result<Preview, Failure>),
    /// Goes back to the question.
    EndComparison,
    /// Asks before undoing something that was done a while ago.
    AskUndo,
    Undo,
    /// The key for [`Self::Undo`].
    UndoKey,
    Undone(Result<Undone, Failure>),
    /// The last time was cleaned up after, and can be undone or not.
    Recovered(Option<Last>),
}

/// Two versions of a file of the question, next to each other.
#[derive(Debug)]
pub struct Comparison {
    /// The rank of the file.
    pub rank: usize,
    pub look: Look,
}

/// The files of the question that are drawn, at first and with each click.
pub const ASKED: usize = 40;

impl App {
    pub(super) fn update_put_back(&mut self, message: PutBackMessage) -> Task<Message> {
        match message {
            PutBackMessage::InPlace(in_place) => {
                if !self.home.is_rescuing() {
                    self.home.in_place = in_place;
                }
            }
            PutBackMessage::Prepared(event) => return self.hear_prepared(event),
            PutBackMessage::Choose(rank, choice) => {
                if let Rescue::Asking(prepared) = &mut self.home.rescue
                    && let Some(one) = prepared.conflicts.get_mut(rank)
                {
                    one.choice = choice;
                }
            }
            PutBackMessage::ChooseAll(choice) => {
                if let Rescue::Asking(prepared) = &mut self.home.rescue {
                    prepared.choose_all(choice);
                }
            }
            PutBackMessage::More => self.home.asked_files += ASKED,
            PutBackMessage::Answer => {
                if let Rescue::Asking(prepared) = &self.home.rescue {
                    let prepared = Prepared::clone(prepared);
                    return self.carry_out(prepared);
                }
            }
            PutBackMessage::Stepped(result) => return self.hear_step(result),
            PutBackMessage::GiveUp => {
                let Some(places) = self.places.clone() else {
                    return Task::none();
                };
                if let Rescue::Asking(prepared) =
                    std::mem::replace(&mut self.home.rescue, Rescue::Placing)
                {
                    return background::once(move || prepared.stop_here(&places))
                        .map(|done| PutBackMessage::GaveUp(done).into());
                }
            }
            PutBackMessage::GaveUp(done) => {
                self.home.rescue = match done {
                    Some(summary) => {
                        self.home.undo = summary.undo;
                        self.notice = what_to_say(&summary);
                        Rescue::Placed(summary)
                    }
                    None => {
                        self.notice = Some(Notice::information(t("put_given_up")));
                        Rescue::Idle
                    }
                };
                return self.close_at_last();
            }
            PutBackMessage::Compare(rank) => return self.compare_versions(rank),
            PutBackMessage::Compared(rank, result) => {
                if let Some(one) = self.home.comparison.as_mut().filter(|one| one.rank == rank) {
                    one.look = match result {
                        Ok(preview) => Look::Ready(Box::new(preview.into())),
                        Err(failure) => Look::Failed(failure),
                    };
                }
            }
            PutBackMessage::EndComparison => self.home.comparison = None,
            PutBackMessage::AskUndo => {
                if let Some(last) = self.home.undo.filter(|_| !self.home.is_rescuing()) {
                    self.notice = None;
                    self.home.rescue = Rescue::Unsure(Doubt::Undo(last));
                }
            }
            PutBackMessage::Undo => return self.undo_put_back(),
            // Someone who corrects a word in the search wants that word back, and a
            // result that left the screen is easily forgotten.
            PutBackMessage::UndoKey => {
                let is_shown = matches!(self.home.rescue, Rescue::Placed(_));
                if is_shown && self.is_home() && self.home.search.is_none() {
                    return self.undo_put_back();
                }
            }
            PutBackMessage::Undone(result) => self.hear_undone(result),
            PutBackMessage::Recovered(last) => self.home.undo = last,
        }
        Task::none()
    }

    /// Cleans up after a window that was killed while files were on their way.
    pub(super) fn recover_put_back(&self) -> Task<Message> {
        let Some(places) = self.places.clone() else {
            return Task::none();
        };
        background::once(move || {
            if let Err(error) = put_back::recover(&places) {
                tracing::warn!("cannot clean up after the last put back: {error}");
            }
            put_back::last(&places)
        })
        .map(|last| PutBackMessage::Recovered(last).into())
    }

    pub(super) fn start_put_back(&mut self) -> Task<Message> {
        if self.home.ticks.is_empty() || self.home.is_rescuing() {
            return Task::none();
        }
        self.home.taking_back = None;
        let (Some(access), Some((snapshot, day))) = (self.access_shown(), self.source()) else {
            return Task::none();
        };
        let order = Order {
            snapshot,
            items: self.wanted(),
            mark: format!("({})", date::day(day, self.now.date())),
            rest: self.name_of_rescue(day),
        };
        let cancel = Cancel::default();
        self.home.rescue = Rescue::Counting(cancel.clone());
        self.home.asked_files = ASKED;
        self.notice = None;
        background::run(move |progress| {
            let _reading = access.reading()?;
            let places = access.places.clone();
            let repository = access.open(&cancel)?;
            put_back::prepare(&places, &repository, &order, &cancel, |amount| {
                progress.send(amount);
            })
            .map(Box::new)
        })
        .map(|event| PutBackMessage::Prepared(event).into())
    }

    fn hear_prepared(
        &mut self,
        event: Event<Amount, Result<Box<Prepared>, Unfinished>>,
    ) -> Task<Message> {
        let cancel = match &self.home.rescue {
            Rescue::Counting(cancel) | Rescue::Running(_, cancel) => cancel.clone(),
            _ => return Task::none(),
        };
        match event {
            Event::Progress(amount) => self.home.rescue = Rescue::Running(amount, cancel),
            // The window is about to close, and nobody is there to answer.
            Event::Done(Ok(prepared)) if self.home.closing.is_some() => {
                self.home.rescue = Rescue::Asking(prepared);
                return self.update_put_back(PutBackMessage::GiveUp);
            }
            Event::Done(Ok(prepared)) if prepared.conflicts.is_empty() => {
                return self.carry_out(*prepared);
            }
            Event::Done(Ok(prepared)) => self.home.rescue = Rescue::Asking(prepared),
            Event::Done(Err(unfinished)) if unfinished.failure == Failure::Stopped => {
                self.notice = Some(Notice::information(t("rescue_stopped")));
                self.home.rescue = Rescue::Idle;
            }
            Event::Done(Err(unfinished)) => {
                self.notice = Some(Notice::rescue(&unfinished));
                self.home.rescue = Rescue::Failed(unfinished);
            }
        }
        self.close_at_last()
    }

    /// Reads both versions of a file. The old one is beside its place already.
    fn compare_versions(&mut self, rank: usize) -> Task<Message> {
        let Rescue::Asking(prepared) = &self.home.rescue else {
            return Task::none();
        };
        let Some(one) = prepared.conflicts.get(rank) else {
            return Task::none();
        };
        let (old, today) = (one.old_file().to_path_buf(), one.place.clone());
        let look = Look::Loading;
        self.home.comparison = Some(Comparison { rank, look });
        background::once(move || preview::preview_here(&old, &today))
            .map(move |result| PutBackMessage::Compared(rank, result).into())
    }

    fn carry_out(&mut self, prepared: Prepared) -> Task<Message> {
        let Some(places) = self.places.clone() else {
            return Task::none();
        };
        self.home.comparison = None;
        self.home.rescue = Rescue::Placing;
        self.notice = None;
        background::once(move || prepared.carry_out(&places))
            .map(|result| PutBackMessage::Stepped(result).into())
    }

    fn hear_step(&mut self, result: Result<Step, Failure>) -> Task<Message> {
        match result {
            Ok(Step::Ask(prepared)) => {
                self.notice = Some(Notice::warning(t("put_changed_meanwhile")));
                self.home.rescue = Rescue::Asking(prepared);
                if self.home.closing.is_some() {
                    return self.update_put_back(PutBackMessage::GiveUp);
                }
            }
            Ok(Step::Done(summary)) => {
                self.home.ticks.clear();
                self.home.undo = summary.undo;
                self.notice = what_to_say(&summary);
                self.home.rescue = Rescue::Placed(summary);
            }
            Err(failure) => {
                self.notice = Some(Notice::failure(&failure));
                self.home.rescue = Rescue::Idle;
            }
        }
        self.close_at_last()
    }

    fn undo_put_back(&mut self) -> Task<Message> {
        // Right after it, or once the user said yes.
        let is_meant = matches!(
            self.home.rescue,
            Rescue::Placed(_) | Rescue::Unsure(Doubt::Undo(_))
        );
        let places = self.places.clone().filter(|_| self.home.undo.is_some());
        let Some(places) = places.filter(|_| is_meant) else {
            return Task::none();
        };
        self.home.rescue = Rescue::Placing;
        self.home.undo = None;
        background::once(move || put_back::undo(&places))
            .map(|result| PutBackMessage::Undone(result).into())
    }

    fn hear_undone(&mut self, result: Result<Undone, Failure>) {
        self.home.rescue = Rescue::Idle;
        self.notice = Some(match result {
            Ok(undone) => {
                let what = count("put_undone", undone.files);
                let left = (undone.refused > 0).then(|| count("put_undone_not", undone.refused));
                let where_to = (undone.files > 0).then(|| t("put_undone_todo").to_string());
                Notice {
                    mood: if left.is_some() {
                        Mood::Warning
                    } else {
                        Mood::Safe
                    },
                    until: left
                        .is_none()
                        .then_some(())
                        .and(Notice::information(&what).until),
                    todo: left.or(where_to),
                    ..Notice::information(&what)
                }
            }
            Err(failure) => Notice::failure(&failure),
        });
    }
}

/// What the words under the button do not say.
fn what_to_say(summary: &Summary) -> Option<Notice> {
    if !summary.failed.is_empty() {
        let number = summary.failed.len() as u64;
        let todo = match &summary.rest {
            Some(rest) => t_with(
                "put_failed_kept",
                &[("folder", &rest.display().to_string())],
            ),
            None => t("put_failed_todo").to_string(),
        };
        let lines = summary.failed.iter();
        let lines = lines.map(|(place, error)| format!("{}: {error}", place.display()));
        return Some(Notice {
            todo: Some(todo),
            detail: Some(lines.collect::<Vec<_>>().join("\n")),
            ..Notice::warning(&count("put_failed", number))
        });
    }
    let why = match summary {
        Summary {
            without_bin: 1.., ..
        } => "put_without_bin_todo",
        Summary { protected: 1.., .. } => "put_protected_todo",
        _ => return None,
    };
    Some(Notice {
        todo: Some(t(why).to_string()),
        ..Notice::warning(t("put_both_kept"))
    })
}

impl From<PutBackMessage> for Message {
    fn from(message: PutBackMessage) -> Self {
        Self::PutBack(message)
    }
}
