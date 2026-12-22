//! The question about the recovery sheet: can it still be read, and does its
//! password open the copies?

use super::home::Panel;
use super::{App, Message, Notice};
use crate::background;
use crate::engine::restic::Cancel;
use crate::engine::settings::Destination;
use crate::engine::{Failure, practice, setup};
use crate::i18n::t;
use iced::Task;

/// The password being typed from the paper.
#[derive(Debug)]
pub struct PracticeView {
    /// The id of the destination it opens.
    pub destination: String,
    pub typed: String,
    /// The last try was a paste, which proves nothing about the sheet.
    pub pasted: bool,
    pub trying: Option<Cancel>,
    /// Why the last try did not open the copies.
    pub problem: Option<Failure>,
}

#[derive(Debug, Clone)]
pub enum PracticeMessage {
    /// Opens the page for a destination.
    Ask(String),
    /// Not now.
    Later(String),
    Typed(String),
    Pasted,
    Try,
    Tried(Result<(), Failure>),
}

impl PracticeView {
    pub fn can_try(&self) -> bool {
        self.trying.is_none() && !self.typed.trim().is_empty()
    }
}

impl Drop for PracticeView {
    fn drop(&mut self) {
        if let Some(cancel) = &self.trying {
            cancel.stop();
        }
    }
}

impl App {
    /// The destination whose sheet is worth asking for now. Its disk must be
    /// there: only the copies can tell whether the password is right.
    pub fn sheet_to_ask(&self) -> Option<&Destination> {
        self.settings()?
            .destinations
            .iter()
            .find(|one| practice::is_due(one, &self.now) && self.is_here(&one.id))
    }

    pub(super) fn update_practice(&mut self, message: PracticeMessage) -> Task<Message> {
        match message {
            PracticeMessage::Ask(destination) => {
                self.home.panel = Panel::Practice;
                self.preferences_open = false;
                self.practice = Some(PracticeView {
                    destination,
                    typed: String::new(),
                    pasted: false,
                    trying: None,
                    problem: None,
                });
                return crate::ui::focus::on(crate::view::practice::FIELD);
            }
            PracticeMessage::Later(id) => {
                self.close_practice();
                let now = self.now.clone();
                return self.change_destination(&id, |one| one.practice.postpone(&now));
            }
            PracticeMessage::Typed(text) => {
                if let Some(view) = &mut self.practice {
                    view.typed = text;
                    view.pasted = false;
                    view.problem = None;
                }
            }
            PracticeMessage::Pasted => {
                if let Some(view) = &mut self.practice {
                    view.pasted = true;
                }
            }
            PracticeMessage::Try => return self.try_sheet(),
            PracticeMessage::Tried(result) => return self.sheet_tried(result),
        }
        Task::none()
    }

    fn try_sheet(&mut self) -> Task<Message> {
        let settings = self.settings().cloned();
        let (Some(view), Some(settings), Some(places)) =
            (&mut self.practice, settings, self.places.clone())
        else {
            return Task::none();
        };
        let Some(destination) = settings.destination(&view.destination).cloned() else {
            return Task::none();
        };
        if !view.can_try() {
            return Task::none();
        }
        let cancel = Cancel::default();
        view.trying = Some(cancel.clone());
        view.pasted = false;
        view.problem = None;
        let typed = view.typed.clone();
        background::once(move || {
            setup::try_sheet(&places, &settings, &destination, &typed, &cancel)
        })
        .map(|result| PracticeMessage::Tried(result).into())
    }

    fn sheet_tried(&mut self, result: Result<(), Failure>) -> Task<Message> {
        // Nobody waits for it any more.
        let Some(view) = &mut self.practice else {
            return Task::none();
        };
        view.trying = None;
        view.pasted = false;
        if let Err(failure) = result {
            view.problem = Some(failure);
            return Task::none();
        }
        let id = view.destination.clone();
        self.close_practice();
        let now = self.now.timestamp();
        let saved = self.change_destination(&id, |one| one.practice.pass(now));
        if self.notice.is_none() {
            self.notice = Some(Notice::information(t("practice_passed")));
        }
        saved
    }

    fn close_practice(&mut self) {
        self.practice = None;
        if self.home.panel == Panel::Practice {
            self.home.panel = Panel::None;
        }
    }

    fn change_destination(&mut self, id: &str, change: impl Fn(&mut Destination)) -> Task<Message> {
        self.change(|settings| {
            let mut all = settings.destinations.iter_mut();
            if let Some(one) = all.find(|one| one.id == id) {
                change(one);
            }
        })
    }
}

impl From<PracticeMessage> for Message {
    fn from(message: PracticeMessage) -> Self {
        Self::Practice(message)
    }
}
