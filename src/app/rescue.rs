//! Taking back what is ticked, into a new folder. [`super::put_back`] puts it where
//! it was.

use super::day::Weight;
use super::home::HomeMessage;
use super::{App, Message, Notice};
use crate::background::{self, Event};
use crate::engine::Failure;
use crate::engine::exclusion::Exclusion;
use crate::engine::progress::Amount;
use crate::engine::put_back::{Last, Prepared, Summary};
use crate::engine::repository::{self, NodeKind, parent};
use crate::engine::restic::Cancel;
use crate::engine::restore::{self, Order, Restored, Unfinished};
use crate::i18n::{t, t_with};
use crate::wording::date;
use crate::wording::state::{last_name, timer_is_dead};
use iced::{Task, window};
use jiff::civil::Date;
use std::path::PathBuf;

#[derive(Debug, Default)]
pub enum Rescue {
    #[default]
    Idle,
    /// The files are counted before the first one is restored.
    Counting(Cancel),
    Running(Amount, Cancel),
    /// They are beside their place, where something else is now.
    Asking(Box<Prepared>),
    /// They go to their place.
    Placing,
    Done(Restored),
    Placed(Summary),
    Failed(Unfinished),
    /// A second word is asked for, in the place of the button.
    Unsure(Doubt),
}

/// Something that reaches further than it seems.
#[derive(Debug)]
pub enum Doubt {
    /// Taking away what was put back a while ago.
    Undo(Last),
    /// Leaving whole folders out of the copies, while the cards show a part of them.
    LeaveOut {
        rules: Vec<Exclusion>,
        /// The names of these folders.
        folders: Vec<String>,
        files: Weight,
    },
}

impl Rescue {
    /// Files are on their way, or wait for an answer.
    pub fn is_under_way(&self) -> bool {
        match self {
            Self::Counting(_) | Self::Running(..) | Self::Asking(_) | Self::Placing => true,
            Self::Idle | Self::Done(_) | Self::Placed(_) | Self::Failed(_) | Self::Unsure(_) => {
                false
            }
        }
    }
}

impl App {
    /// The copy the cards on the screen come from, by number, and its day. Files
    /// that are gone come from the copy before the one under the handle.
    pub(super) fn source(&self) -> Option<(String, Date)> {
        let copy = self.home.past.copy()?;
        let source = self.home.snapshot()?;
        let before = self.home.day.changes(&copy.snapshot);
        let before = before.filter(|before| before.before == source);
        Some((source.to_string(), before.map_or(copy.date, |one| one.date)))
    }

    /// The paths the button takes back. Among the cards of what a day changed, a ticked
    /// folder stands for the files it shows and for no other.
    pub(super) fn wanted(&self) -> Vec<String> {
        let ticks = &self.home.ticks;
        let Some((changes, filter)) = self.sieve() else {
            return ticks.paths();
        };
        let mut wanted: Vec<String> = Vec::new();
        for (path, kind) in ticks.iter() {
            match kind {
                NodeKind::Folder => wanted.extend(changes.paths_in(path, filter)),
                _ => wanted.push(path.to_string()),
            }
        }
        wanted
    }

    /// How many files that is, when a ticked folder is not taken whole.
    pub fn files_wanted(&self) -> Option<u64> {
        let (changes, filter) = self.sieve()?;
        let ticks = self.home.ticks.iter();
        let files = ticks.map(|(path, kind)| match kind {
            NodeKind::Folder => changes.files_in(path, filter),
            _ => 1,
        });
        Some(files.sum())
    }

    /// `Files of 12 December`.
    pub(super) fn name_of_rescue(&self, day: Date) -> String {
        t_with("rescue_name", &[("day", &date::day(day, self.now.date()))])
    }

    /// Does what the button says.
    pub(super) fn press_rescue(&mut self) -> Task<Message> {
        if self.home.in_place {
            self.start_put_back()
        } else {
            self.start_rescue()
        }
    }

    fn start_rescue(&mut self) -> Task<Message> {
        if self.home.ticks.is_empty() || self.home.is_rescuing() {
            return Task::none();
        }
        self.home.taking_back = None;
        let (Some(access), Some((snapshot, day)), Some(into)) =
            (self.access_shown(), self.source(), self.rescue_place())
        else {
            return Task::none();
        };
        let order = Order {
            snapshot,
            items: self.wanted(),
            into,
            name: self.name_of_rescue(day),
            unfinished: t("rescue_unfinished").to_string(),
        };
        let cancel = Cancel::default();
        self.home.rescue = Rescue::Counting(cancel.clone());
        self.notice = None;
        background::run(move |progress| {
            let _reading = access.reading()?;
            let repository = access.open(&cancel)?;
            restore::restore(&repository, &order, &cancel, |amount| progress.send(amount))
        })
        .map(|event| HomeMessage::Rescued(event).into())
    }

    /// Goes to a file as one copy has it, ticks it alone, and takes it back. All
    /// on the screen: the button then leads to it like after any restore.
    pub(super) fn take_back(
        &mut self,
        destination: String,
        snapshot: &str,
        path: String,
    ) -> Task<Message> {
        if self.home.is_rescuing() {
            return self.wait_for_rescue();
        }
        self.home.ticks.clear();
        let folder = parent(&path).unwrap_or("/").to_string();
        let shown = self.see(destination, snapshot, Some(folder));
        if self.home.snapshot() != Some(snapshot) {
            return shown;
        }
        self.tick(&path, NodeKind::File);
        let started = self.start_rescue();
        self.home.taking_back = Some(path);
        Task::batch([shown, started])
    }

    /// The file is in a new folder, like after any restore, and the other one is
    /// still where it was.
    fn say_where_it_goes(&mut self) {
        let Some(path) = self.home.taking_back.take() else {
            return;
        };
        let folder = parent(&path).map(repository::path_on_disk);
        let folder = folder.unwrap_or_default().display().to_string();
        let runs_alone = self
            .status()
            .is_some_and(|status| status.settings.automatic && !timer_is_dead(status));
        let todo = if runs_alone {
            "take_back_done_todo"
        } else {
            "take_back_done_by_hand"
        };
        let what = t_with("take_back_done", &[("name", last_name(&path))]);
        self.notice = Some(Notice {
            todo: Some(t_with(todo, &[("folder", &folder)])),
            until: None,
            ..Notice::information(&what)
        });
    }

    /// The folder that will receive the new one: the one the user chose, the
    /// downloads, or the home folder.
    pub fn rescue_place(&self) -> Option<PathBuf> {
        self.home
            .into
            .clone()
            .or_else(|| dirs::download_dir().filter(|folder| folder.is_dir()))
            .or_else(dirs::home_dir)
    }

    pub(super) fn follow_rescue(
        &mut self,
        event: Event<Amount, Result<Restored, Unfinished>>,
    ) -> Task<Message> {
        let cancel = match &self.home.rescue {
            Rescue::Counting(cancel) | Rescue::Running(_, cancel) => cancel.clone(),
            _ => return Task::none(),
        };
        self.home.rescue = match event {
            Event::Progress(amount) => Rescue::Running(amount, cancel),
            Event::Done(Ok(done)) => {
                self.home.ticks.clear();
                self.say_where_it_goes();
                Rescue::Done(done)
            }
            Event::Done(Err(unfinished)) if unfinished.failure == Failure::Stopped => {
                self.notice = Some(Notice::information(t("rescue_stopped")));
                Rescue::Idle
            }
            Event::Done(Err(unfinished)) => {
                self.notice = Some(Notice::rescue(&unfinished));
                Rescue::Failed(unfinished)
            }
        };
        self.close_at_last()
    }

    /// Closes a window that waited for the end of a restore.
    pub(super) fn close_at_last(&mut self) -> Task<Message> {
        match self.home.closing {
            Some(id) if !self.home.is_rescuing() => window::close(id),
            _ => Task::none(),
        }
    }
}
