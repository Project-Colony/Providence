//! Copies on a server: its address, the fingerprint to compare, the key to give it, and
//! what to do the day it has another one.

use super::setup::Place;
use super::{App, Message, Notice, Page};
use crate::background;
use crate::engine::restic::Cancel;
use crate::engine::settings::Settings;
use crate::engine::setup::{self, Refusal, Spot};
use crate::engine::ssh::{self, HostKey, Server};
use crate::engine::{Failure, Places};
use crate::i18n::t;
use crate::wording;
use iced::Task;

/// The questions about a server, while a destination is set up.
#[derive(Debug)]
pub struct ServerForm {
    pub address: String,
    pub port: String,
    pub path: String,
    pub step: Meeting,
}

#[derive(Debug, Default)]
pub enum Meeting {
    /// The address is being typed.
    #[default]
    Typing,
    /// The server is asked for its fingerprint.
    Calling(Cancel),
    /// The user compares it, and gives the server the key of this computer.
    Met(Met),
    /// The first connection.
    Trying(Met, Cancel),
}

/// A server that has answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Met {
    pub server: Server,
    pub key: HostKey,
    /// The line for its `authorized_keys`.
    pub line: String,
    /// The fingerprint it had, when it was recognised before.
    pub before: Option<String>,
}

impl Met {
    /// It has another key than the one the user recognised, which copies may still be
    /// made with.
    pub fn is_stranger(&self) -> bool {
        let before = self.before.as_ref();
        before.is_some_and(|before| *before != self.key.fingerprint)
    }
}

/// A server that shows another key than the one the user recognised.
#[derive(Debug, Default)]
pub struct Stranger {
    /// The destination it is about.
    pub id: String,
    /// The fingerprint it had.
    pub before: Option<String>,
    /// The one it has. `None` while it is asked.
    pub now: Option<HostKey>,
}

#[derive(Debug, Clone)]
pub enum ServerMessage {
    /// "On a server", in the place of a disk.
    Choose,
    Address(String),
    Port(String),
    Path(String),
    Call,
    Met(Result<Met, Failure>),
    /// The fingerprint is the right one: connect.
    Recognise,
    Connected(Result<Spot, Failure>),
    /// Asks a server that changed for its fingerprint.
    Compare(String),
    Compared(Result<(Option<String>, HostKey), Failure>),
    /// It is the same server all the same.
    TrustAgain,
    /// Copies the line for `authorized_keys`.
    CopyLine,
    Line(Result<String, Failure>),
}

impl ServerForm {
    pub(super) fn new() -> Self {
        Self {
            address: String::new(),
            port: String::new(),
            path: crate::NAME.into(),
            step: Meeting::Typing,
        }
    }

    /// What was found is about another address now.
    pub(super) fn start_over(&mut self) {
        if let Meeting::Calling(cancel) | Meeting::Trying(_, cancel) = &self.step {
            cancel.stop();
        }
        self.step = Meeting::Typing;
    }

    pub fn is_waiting(&self) -> bool {
        matches!(self.step, Meeting::Calling(_) | Meeting::Trying(..))
    }

    pub fn met(&self) -> Option<&Met> {
        match &self.step {
            Meeting::Met(met) | Meeting::Trying(met, _) => Some(met),
            Meeting::Typing | Meeting::Calling(_) => None,
        }
    }
}

impl Drop for ServerForm {
    fn drop(&mut self) {
        self.start_over();
    }
}

impl App {
    pub(super) fn update_server(&mut self, message: ServerMessage) -> Task<Message> {
        match message {
            ServerMessage::Compare(id) => self.compare(id),
            ServerMessage::Compared(result) => {
                match (result, &mut self.home.stranger) {
                    (Ok((before, key)), Some(stranger)) => {
                        stranger.before = before;
                        stranger.now = Some(key);
                    }
                    (Err(failure), stranger) => {
                        *stranger = None;
                        self.notice = Some(Notice::failure(&failure));
                    }
                    (Ok(_), None) => {}
                }
                Task::none()
            }
            ServerMessage::TrustAgain => self.trust_again(),
            ServerMessage::CopyLine => match self.places.clone() {
                Some(places) => background::once(move || places.ssh().line_for_server())
                    .map(|line| ServerMessage::Line(line).into()),
                None => Task::none(),
            },
            ServerMessage::Line(line) => match line {
                Ok(line) => {
                    self.notice = Some(Notice::information(t("server_line_copied")));
                    iced::clipboard::write(line)
                }
                Err(failure) => {
                    self.notice = Some(Notice::failure(&failure));
                    Task::none()
                }
            },
            message => self.set_up_server(message),
        }
    }

    /// The part of the setup.
    fn set_up_server(&mut self, message: ServerMessage) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        if matches!(message, ServerMessage::Choose) {
            setup.forget_place();
            setup.server = Some(ServerForm::new());
            return iced::widget::operation::focus(ADDRESS);
        }
        let Some(form) = &mut setup.server else {
            return Task::none();
        };
        match message {
            ServerMessage::Address(text) => form.address = text,
            ServerMessage::Port(text) => form.port = text,
            ServerMessage::Path(text) => form.path = text,
            ServerMessage::Call => return self.call_server(),
            ServerMessage::Met(result) => {
                form.step = Meeting::Typing;
                match result {
                    Ok(met) => form.step = Meeting::Met(met),
                    Err(Failure::Stopped) => {}
                    Err(failure) => setup.problem = Some(failure),
                }
                return Task::none();
            }
            ServerMessage::Recognise => return self.connect_server(),
            ServerMessage::Connected(result) => {
                if let Meeting::Trying(met, _) = &form.step {
                    form.step = Meeting::Met(met.clone());
                }
                match result {
                    Ok(spot) => {
                        let name = form.met().map(|met| met.server.host.clone());
                        setup.place = Some(Place {
                            name: name.unwrap_or_default(),
                            disk: spot.disk,
                            password: String::new(),
                            spot,
                        });
                    }
                    Err(Failure::Stopped) => {}
                    Err(failure) => setup.problem = Some(failure),
                }
                return Task::none();
            }
            _ => return Task::none(),
        }
        // One of the fields has changed.
        form.start_over();
        setup.place = None;
        setup.problem = None;
        setup.refusal = None;
        Task::none()
    }

    fn call_server(&mut self) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        let Some(form) = &mut setup.server else {
            return Task::none();
        };
        if form.is_waiting() || form.address.trim().is_empty() {
            return Task::none();
        }
        setup.problem = None;
        setup.refusal = None;
        let server = match Server::parse(&form.address, &form.port, &form.path) {
            Ok(server) if setup::is_used(&server, &setup.draft) => {
                setup.refusal = Some(wording::refusal(&Refusal::AlreadyUsed));
                return Task::none();
            }
            Ok(server) => server,
            Err(bad) => {
                setup.refusal = Some(wording::bad_address(bad));
                return Task::none();
            }
        };
        let Some(places) = self.places.clone() else {
            return Task::none();
        };
        let cancel = Cancel::default();
        form.step = Meeting::Calling(cancel.clone());
        background::once(move || {
            let keys = places.ssh();
            Ok(Met {
                line: keys.line_for_server()?,
                key: ssh::scan(&server, &cancel)?,
                before: keys.known(&server),
                server,
            })
        })
        .map(|met| ServerMessage::Met(met).into())
    }

    fn connect_server(&mut self) -> Task<Message> {
        let Page::Setup(setup) = &mut self.page else {
            return Task::none();
        };
        let settings: Settings = setup.draft.clone();
        let (Some(form), Some(places)) = (&mut setup.server, self.places.clone()) else {
            return Task::none();
        };
        let Meeting::Met(met) = &form.step else {
            return Task::none();
        };
        let met = met.clone();
        setup.problem = None;
        let cancel = Cancel::default();
        form.step = Meeting::Trying(met.clone(), cancel.clone());
        background::once(move || {
            places.ssh().trust(&met.server, &met.key)?;
            setup::inspect_server(&places, &settings, &met.server, &cancel)
        })
        .map(|spot| ServerMessage::Connected(spot).into())
    }

    fn server_of(&self, id: &str) -> Option<(Places, Server)> {
        let server = self.settings()?.destination(id)?.address.server()?;
        Some((self.places.clone()?, server.clone()))
    }

    fn compare(&mut self, id: String) -> Task<Message> {
        let Some((places, server)) = self.server_of(&id) else {
            return Task::none();
        };
        self.notice = None;
        self.home.stranger = Some(Stranger {
            id,
            ..Stranger::default()
        });
        background::once(move || {
            let before = places.ssh().known(&server);
            Ok((before, ssh::scan(&server, &Cancel::default())?))
        })
        .map(|compared| ServerMessage::Compared(compared).into())
    }

    fn trust_again(&mut self) -> Task<Message> {
        let Some(stranger) = self.home.stranger.take() else {
            return Task::none();
        };
        let (Some((places, server)), Some(key)) = (self.server_of(&stranger.id), stranger.now)
        else {
            return Task::none();
        };
        if let Err(error) = places.ssh().trust(&server, &key) {
            self.notice = Some(Notice::not_saved(&error));
            return Task::none();
        }
        // The next copy says that all is well again.
        let copy = crate::engine::request::Request::Do(crate::engine::history::Task::Copy);
        self.ask(vec![stranger.id], copy)
    }
}

/// The first field of a server.
pub const ADDRESS: &str = "server-address";

impl From<ServerMessage> for Message {
    fn from(message: ServerMessage) -> Self {
        Self::Server(message)
    }
}
