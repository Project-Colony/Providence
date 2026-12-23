//! The recovery sheet on the screen: shown, printed, copied, and typed back.

use super::{App, Message};
use crate::background::{self, Event};
use crate::engine::password::Password;
use crate::engine::restic::Cancel;
use crate::engine::settings::Destination;
use crate::engine::sheet::Sheet;
use crate::engine::{Failure, keyring, secret_clipboard};
use iced::Task;

/// The sheet of one destination and what was done with it.
#[derive(Debug)]
pub struct SheetView {
    pub destination: Destination,
    /// `None` while the keyring answers.
    pub sheet: Option<Result<Sheet, Failure>>,
    /// The password is on the screen, and not dots.
    pub shown: bool,
    pub copied: Copied,
    pub print: Print,
    /// What the user typed from the sheet.
    pub typed: String,
    /// The last try was a paste, which proves nothing about the sheet.
    pub pasted: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Copied {
    #[default]
    No,
    /// In the clipboard, for a few seconds.
    Now,
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Print {
    #[default]
    Idle,
    Sending,
    Sent,
    Failed(Failure),
}

#[derive(Debug, Clone)]
pub enum SheetMessage {
    Load(String),
    /// With the fingerprint of the server, for copies that are on one.
    Loaded(Result<(Password, Option<String>), Failure>),
    Show,
    Typed(String),
    /// Refused: only someone who reads the sheet can type it.
    Pasted,
    Copy,
    /// The number of the copy: an older one that ends says nothing about the
    /// one under way.
    Copied(Event<(), bool>),
    Print,
    Printed(Result<(), Failure>),
    /// The password typed again, for a keyring that lost it.
    GiveBack,
    GivenBack(Result<(), Failure>),
}

impl SheetView {
    pub fn new(destination: Destination) -> Self {
        Self {
            destination,
            sheet: None,
            shown: false,
            copied: Copied::No,
            print: Print::Idle,
            typed: String::new(),
            pasted: false,
        }
    }

    pub fn ready(&self) -> Option<&Sheet> {
        self.sheet.as_ref()?.as_ref().ok()
    }

    /// The first group typed wrong, to look for it on the sheet.
    pub fn wrong_group(&self) -> Option<usize> {
        self.ready()?.password.wrong_group(&self.typed)
    }

    /// The user can read the sheet they wrote or printed.
    pub fn is_typed_back(&self) -> bool {
        self.ready()
            .is_some_and(|sheet| sheet.password.is_typed_back(&self.typed))
    }
}

impl App {
    /// Reads the password of a destination, for its sheet.
    pub(super) fn load_sheet(&mut self, destination: Destination) -> Task<Message> {
        let id = destination.id.clone();
        let server = destination.address.server().cloned();
        let known = self.places.clone().zip(server);
        self.sheet = Some(SheetView::new(destination));
        background::once(move || {
            let password = keyring::load(&id, &Cancel::default())?;
            Ok((
                password,
                known.and_then(|(places, server)| places.ssh().known(&server)),
            ))
        })
        .map(|result| SheetMessage::Loaded(result).into())
    }

    pub(super) fn update_sheet(&mut self, message: SheetMessage) -> Task<Message> {
        if let SheetMessage::Load(id) = message {
            let destination = self
                .settings()
                .and_then(|settings| settings.destination(&id).cloned());
            return destination.map_or_else(Task::none, |destination| {
                self.home.panel = super::home::Panel::Sheet;
                self.practice = None;
                self.preferences_open = false;
                self.load_sheet(destination)
            });
        }
        let now = self.now.clone();
        let Some(view) = &mut self.sheet else {
            return Task::none();
        };
        match message {
            SheetMessage::Load(_) => {}
            SheetMessage::Loaded(result) => {
                view.sheet = Some(result.map(|(password, fingerprint)| {
                    let sheet = Sheet::new(&view.destination, password, &now);
                    match fingerprint {
                        Some(fingerprint) => sheet.with_fingerprint(&fingerprint),
                        None => sheet,
                    }
                }));
            }
            SheetMessage::Show => view.shown = !view.shown,
            SheetMessage::Typed(text) => {
                view.typed = text;
                view.pasted = false;
            }
            SheetMessage::Pasted => view.pasted = true,
            SheetMessage::Copy => {
                let Some(password) = view.ready().map(|sheet| sheet.password.clone()) else {
                    return Task::none();
                };
                return background::run(move |progress| {
                    secret_clipboard::copy(&password, || progress.send(()))
                        .inspect_err(|error| tracing::warn!("cannot copy the password: {error}"))
                        .is_ok()
                })
                .map(|event| SheetMessage::Copied(event).into());
            }
            SheetMessage::Copied(event) => {
                view.copied = match event {
                    Event::Progress(()) => Copied::Now,
                    Event::Done(true) => Copied::No,
                    Event::Done(false) => Copied::Failed,
                };
            }
            SheetMessage::Print => {
                let Some(sheet) = view.ready().cloned() else {
                    return Task::none();
                };
                view.print = Print::Sending;
                return background::once(move || sheet.print())
                    .map(|result| SheetMessage::Printed(result).into());
            }
            SheetMessage::Printed(result) => {
                view.print = result.map_or_else(Print::Failed, |()| Print::Sent);
            }
            SheetMessage::GiveBack => {
                let typed = view.typed.clone();
                let (Some(places), Some(settings)) =
                    (self.places.clone(), self.settings().cloned())
                else {
                    return Task::none();
                };
                return self.give_back(typed, places, settings);
            }
            SheetMessage::GivenBack(result) => match result {
                Ok(()) => {
                    let destination = view.destination.clone();
                    return Task::batch([self.load_sheet(destination), self.read_status()]);
                }
                Err(failure) => view.sheet = Some(Err(failure)),
            },
        }
        Task::none()
    }

    /// Opens the copies with the password of the sheet, and keeps it in the
    /// keyring if it works.
    fn give_back(
        &mut self,
        typed: String,
        places: crate::engine::Places,
        settings: crate::engine::settings::Settings,
    ) -> Task<Message> {
        let Some(view) = &mut self.sheet else {
            return Task::none();
        };
        view.sheet = None;
        let destination = view.destination.clone();
        background::once(move || {
            let cancel = Cancel::default();
            let opened = crate::engine::setup::open_repository(
                &places,
                &settings,
                &destination,
                &typed,
                false,
                &cancel,
            );
            opened.map(drop)
        })
        .map(|result| SheetMessage::GivenBack(result).into())
    }
}

impl From<SheetMessage> for Message {
    fn from(message: SheetMessage) -> Self {
        Self::Sheet(message)
    }
}
