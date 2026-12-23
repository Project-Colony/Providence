//! One file through time: the timeline keeps only the days when it changed, and
//! the folders give their place to a look at its old version.

use super::home::Panel;
use super::{App, Message, Notice, past};
use crate::background;
use crate::engine::Failure;
use crate::engine::messages::Snapshot;
use crate::engine::preview::{self, Content, Line, Preview, Today};
use crate::engine::repository::{NodeKind, parent, path_on_disk};
use crate::engine::restic::Cancel;
use crate::engine::versions::Version;
use crate::i18n::t;
use iced::Task;
use iced::widget::image::Handle;
use std::collections::HashMap;

#[derive(Debug)]
pub struct Trace {
    /// The file, as a path inside the copies, and the destination they are at.
    pub path: String,
    pub destination: String,
    pub versions: Versions,
    /// What the versions look like, by the number of their first copy.
    looks: HashMap<String, Look>,
    /// The folder that was open before.
    folder: Option<String>,
    /// Stops the search for the versions.
    finding: Option<Cancel>,
    /// Stops the look at one of them.
    looking: Option<Cancel>,
}

#[derive(Debug)]
pub enum Versions {
    Loading,
    Ready(Vec<Version>),
    Failed(Failure),
}

#[derive(Debug)]
pub enum Look {
    Loading,
    Ready(Box<Seen>),
    Failed(Failure),
}

/// A [`Preview`], ready to be drawn.
#[derive(Debug)]
pub struct Seen {
    pub today: Today,
    pub content: SeenContent,
}

#[derive(Debug)]
pub enum SeenContent {
    Text {
        lines: Vec<Line>,
        is_cut: bool,
    },
    Pictures {
        old: SeenPicture,
        today: Option<SeenPicture>,
    },
    /// Where a link leads.
    Link(String),
    Unknown,
}

#[derive(Debug)]
pub struct SeenPicture {
    pub handle: Handle,
    pub width: u32,
    pub height: u32,
    /// Its real size.
    pub full: (u32, u32),
}

#[derive(Debug, Clone)]
pub enum TraceMessage {
    /// Shows the versions of the one file that is ticked.
    Open,
    Close,
    /// Gives the look at a version the whole window, or its place again.
    Enlarge,
    Listed(String, Result<Vec<Version>, Failure>),
    /// The version whose first copy has this number.
    Seen(String, Result<Preview, Failure>),
}

impl Trace {
    pub fn new(path: String, destination: String, folder: Option<String>) -> Self {
        Self {
            path,
            destination,
            versions: Versions::Loading,
            looks: HashMap::new(),
            folder,
            finding: None,
            looking: None,
        }
    }

    pub fn list(&self) -> &[Version] {
        match &self.versions {
            Versions::Ready(versions) => versions,
            _ => &[],
        }
    }

    /// The version a copy has, and its rank.
    pub fn version_in(&self, snapshot: &str) -> Option<(usize, &Version)> {
        let mut all = self.list().iter().enumerate();
        all.find(|(_, one)| one.copies.iter().any(|copy| copy == snapshot))
    }

    pub fn look(&self, version: &Version) -> Option<&Look> {
        self.looks.get(version.first())
    }

    /// The copies the handle stops at, with the size the file had: the first one of
    /// each version, and the last one before it was deleted.
    pub(super) fn stops(&self) -> HashMap<String, u64> {
        let mut stops = HashMap::new();
        for one in self.list() {
            stops.insert(one.first().to_string(), one.size);
            if one.is_deleted {
                stops.insert(one.last().to_string(), one.size);
            }
        }
        stops
    }

    #[cfg(test)]
    pub fn know(&mut self, versions: Vec<Version>, look: Seen) {
        let first = versions.last().map(|one| one.first().to_string());
        self.looks
            .insert(first.unwrap_or_default(), Look::Ready(Box::new(look)));
        self.versions = Versions::Ready(versions);
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        for work in [&self.finding, &self.looking].into_iter().flatten() {
            work.stop();
        }
    }
}

impl From<Preview> for Seen {
    fn from(preview: Preview) -> Self {
        let picture = |one: preview::Picture| SeenPicture {
            handle: Handle::from_rgba(one.width, one.height, one.pixels),
            width: one.width,
            height: one.height,
            full: one.full,
        };
        Self {
            today: preview.today,
            content: match preview.content {
                Content::Text { lines, is_cut } => SeenContent::Text { lines, is_cut },
                Content::Pictures { old, today } => SeenContent::Pictures {
                    old: picture(old),
                    today: today.map(picture),
                },
                Content::Link(target) => SeenContent::Link(target),
                Content::Unknown => SeenContent::Unknown,
            },
        }
    }
}

impl App {
    /// The one file that is ticked, if there is no other.
    pub fn ticked_file(&self) -> Option<String> {
        let ticks = &self.home.ticks;
        let is_file = ticks.len() == 1 && ticks.kind() == Some(NodeKind::File);
        is_file.then(|| ticks.paths().remove(0))
    }

    pub(super) fn update_trace(&mut self, message: TraceMessage) -> Task<Message> {
        match message {
            TraceMessage::Open => {
                let file = self.ticked_file().filter(|_| !self.home.is_rescuing());
                match file {
                    Some(path) => self.follow_file(path),
                    None => Task::none(),
                }
            }
            TraceMessage::Close => self.close_trace(),
            TraceMessage::Enlarge => {
                self.home.panel = match self.home.panel {
                    Panel::Look => Panel::None,
                    _ => Panel::Look,
                };
                Task::none()
            }
            TraceMessage::Listed(path, result) => {
                let Some(trace) = self.home.trace.as_mut().filter(|one| one.path == path) else {
                    return Task::none();
                };
                // Of a look at the same file that was closed since.
                if matches!(result, Err(Failure::Stopped)) {
                    return Task::none();
                }
                trace.finding = None;
                trace.versions = match result {
                    Ok(versions) => Versions::Ready(versions),
                    Err(failure) => Versions::Failed(failure),
                };
                self.go_to_version()
            }
            TraceMessage::Seen(version, result) => {
                let Some(trace) = &mut self.home.trace else {
                    return Task::none();
                };
                trace.looking = None;
                let look = match result {
                    Ok(preview) => Look::Ready(Box::new(preview.into())),
                    Err(Failure::Stopped) => {
                        trace.looks.remove(&version);
                        return Task::none();
                    }
                    Err(failure) => Look::Failed(failure),
                };
                trace.looks.insert(version, look);
                Task::none()
            }
        }
    }

    /// Asks restic for the versions of a file at the disk of the copy under the
    /// handle.
    pub(super) fn follow_file(&mut self, path: String) -> Task<Message> {
        let Some(copy) = self.home.past.copy() else {
            return Task::none();
        };
        if path.contains(char::REPLACEMENT_CHARACTER) {
            self.notice = Some(Notice::warning(t("trace_no_name")));
            return Task::none();
        }
        let destination = copy.destination.clone();
        // Another computer that shares this disk has files of its own.
        let listed = self.home.listed(&destination);
        let host = listed
            .iter()
            .find(|one| one.id == copy.snapshot)
            .map(|one| one.hostname.clone());
        let copies: Vec<Snapshot> = listed
            .iter()
            .filter(|one| host.as_ref().is_none_or(|host| one.hostname == *host))
            .cloned()
            .collect();
        let Some(access) = self.access(&destination) else {
            return Task::none();
        };
        self.stop_asking();
        self.notice = None;
        let folder = self.home.folder.clone();
        let cancel = Cancel::default();
        let mut trace = Trace::new(path.clone(), destination, folder);
        trace.finding = Some(cancel.clone());
        self.home.trace = Some(trace);
        let of = path.clone();
        background::once(move || {
            let _reading = access.reading()?;
            let copies: Vec<&Snapshot> = copies.iter().collect();
            access.open(&cancel)?.versions(&of, &copies, &cancel)
        })
        .map(move |result| TraceMessage::Listed(path.clone(), result).into())
    }

    /// Puts the handle on the version it was in, or on the last one.
    pub(super) fn go_to_version(&mut self) -> Task<Message> {
        let Some(trace) = &self.home.trace else {
            return Task::none();
        };
        let current = self.home.past.copy().map(|copy| copy.snapshot.clone());
        let version = current
            .and_then(|copy| trace.version_in(&copy))
            .map(|(_, one)| one)
            .or(trace.list().last());
        let Some(first) = version.map(|one| one.first().to_string()) else {
            return Task::none();
        };
        let refreshed = self.refresh_past_at(Some(&first));
        Task::batch([refreshed, self.look_at_version()])
    }

    /// Reads the version under the handle, unless it was read before.
    pub(super) fn look_at_version(&mut self) -> Task<Message> {
        let Some(copy) = self.home.past.copy().map(|copy| copy.snapshot.clone()) else {
            return Task::none();
        };
        let access = self
            .home
            .trace
            .as_ref()
            .and_then(|trace| self.access(&trace.destination));
        let Some(trace) = &mut self.home.trace else {
            return Task::none();
        };
        let version = trace.version_in(&copy).map(|(_, one)| one.clone());
        let (Some(version), Some(access)) = (version, access) else {
            return Task::none();
        };
        let number = version.first().to_string();
        let is_known = |look: &Look| !matches!(look, Look::Failed(_));
        if trace.looks.get(&number).is_some_and(is_known) {
            return Task::none();
        }
        // The one before is not looked at any more.
        if let Some(looking) = trace.looking.take() {
            looking.stop();
        }
        let cancel = Cancel::default();
        trace.looking = Some(cancel.clone());
        trace.looks.insert(number.clone(), Look::Loading);
        let path = trace.path.clone();
        background::once(move || {
            let _reading = access.reading()?;
            let repository = access.open(&cancel)?;
            preview::preview(&repository, &path, &version, &cancel)
        })
        .map(move |result| TraceMessage::Seen(number.clone(), result).into())
    }

    /// Goes back to the folders, on the date of the version that was shown.
    pub(super) fn close_trace(&mut self) -> Task<Message> {
        let Some(trace) = self.home.trace.take() else {
            return Task::none();
        };
        if self.home.panel == Panel::Look {
            self.home.panel = Panel::None;
        }
        self.home.folder.clone_from(&trace.folder);
        let copy = self.home.past.copy().map(|copy| copy.snapshot.clone());
        let refreshed = self.refresh_past_at(copy.as_deref());
        Task::batch([refreshed, self.arrive()])
    }

    /// Shows a file on the main screen, with its versions: the answer to
    /// `providence show`.
    pub(super) fn show_versions(
        &mut self,
        destination: String,
        path: String,
        versions: Vec<Version>,
    ) -> Task<Message> {
        let Some(last) = versions.last().map(|one| one.last().to_string()) else {
            return Task::none();
        };
        let folder = parent(&path).unwrap_or("/").to_string();
        let seen = self.see(destination.clone(), &last, Some(folder.clone()));
        if self.home.past.copy().map(|copy| copy.snapshot.as_str()) != Some(last.as_str()) {
            return seen;
        }
        self.home.ticks.clear();
        self.tick(&path, NodeKind::File);
        let mut trace = Trace::new(path, destination, Some(folder));
        trace.versions = Versions::Ready(versions);
        self.home.trace = Some(trace);
        Task::batch([seen, self.go_to_version()])
    }

    /// Is the file of the trace still on this computer?
    pub fn traced_file_here(&self) -> Option<std::path::PathBuf> {
        let path = path_on_disk(&self.home.trace.as_ref()?.path);
        let look = self.home.past.copy().and_then(|copy| {
            let trace = self.home.trace.as_ref()?;
            trace.look(trace.version_in(&copy.snapshot)?.1)
        });
        match look {
            Some(Look::Ready(seen)) if seen.today != Today::Missing => Some(path),
            _ => None,
        }
    }
}

impl past::Past {
    /// Keeps the copies of one file only. The bars show its size.
    pub(super) fn keep_versions(&mut self, trace: &Trace) {
        if matches!(trace.versions, Versions::Ready(_)) {
            self.keep_only(&trace.stops());
        }
    }
}

impl From<TraceMessage> for Message {
    fn from(message: TraceMessage) -> Self {
        Self::Trace(message)
    }
}
