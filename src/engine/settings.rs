//! What the user chose: the folders, what to leave out, where the copies go.

use super::address::Address;
use super::exclusion::Exclusion;
use super::failure::Failure;
use super::files;
use super::places::Places;
use super::practice::Practice;
use super::unread::AcceptedGroup;
use super::volume::Volume;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub folders: Vec<PathBuf>,
    pub exclusions: Vec<Exclusion>,
    /// Leave out the folders that programs mark as a cache (`CACHEDIR.TAG`).
    pub skip_caches: bool,
    /// The caches to copy all the same, under their real address.
    pub kept_caches: Vec<PathBuf>,
    /// Copy the saves of Steam games, wherever they are at that moment.
    pub game_saves: bool,
    /// The skipped caches the user has already been told about.
    pub seen_caches: Vec<PathBuf>,
    /// The folders whose loss of files the user knows about, by path inside a
    /// copy, and when they said so.
    pub accepted_drops: BTreeMap<String, Timestamp>,
    /// The folders whose files were changed all at once, for a reason the user
    /// knows, by path inside a copy, and when they said so.
    pub accepted_upheavals: BTreeMap<String, Timestamp>,
    /// The files the user knows cannot be read, by path inside a copy, and when
    /// they said so.
    pub accepted_unread: BTreeMap<String, Timestamp>,
    /// The same for the reasons with more files than a copy names.
    pub accepted_unread_groups: Vec<AcceptedGroup>,
    /// The files that changed while their dates stayed the same, and that the
    /// user finds normal, by path inside a copy, and when they said so.
    pub accepted_changes: BTreeMap<String, Timestamp>,
    /// The copies the user knows are gone from their disk, by number.
    pub known_gone: BTreeSet<String>,
    /// The days whose copies never go, at any destination.
    pub kept_days: Vec<KeptDay>,
    pub destinations: Vec<Destination>,
    /// The restic program, when it is not the one Providence finds.
    pub restic: Option<PathBuf>,
    /// Keep the names of all copied files, for the search over all dates.
    pub search: bool,
    /// Copy on a schedule. Off, only "copy now" copies.
    pub automatic: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            exclusions: Vec::new(),
            skip_caches: true,
            kept_caches: Vec::new(),
            game_saves: false,
            seen_caches: Vec::new(),
            accepted_drops: BTreeMap::new(),
            accepted_upheavals: BTreeMap::new(),
            accepted_unread: BTreeMap::new(),
            accepted_unread_groups: Vec::new(),
            accepted_changes: BTreeMap::new(),
            known_gone: BTreeSet::new(),
            kept_days: Vec::new(),
            destinations: Vec::new(),
            restic: None,
            search: true,
            automatic: true,
        }
    }
}

/// A day of the user, from midnight to midnight where they were. A date alone would
/// be another day in another time zone, and let a copy go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptDay {
    pub from: Timestamp,
    pub to: Timestamp,
}

impl KeptDay {
    pub fn new(date: Date, zone: &TimeZone) -> Self {
        let midnight = |date: Date| {
            let start = date.to_zoned_datetime(zone.clone());
            start.map_or(Timestamp::UNIX_EPOCH, |start| start.timestamp())
        };
        Self {
            from: midnight(date),
            to: midnight(date.saturating_add(1.day())),
        }
    }

    pub fn holds(&self, at: Timestamp) -> bool {
        (self.from..self.to).contains(&at)
    }
}

/// A folder on a disk, or on a server, that receives the copies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Destination {
    /// Drawn at random. Names this destination in the keyring and the history.
    pub id: String,
    /// What the user calls it.
    pub name: String,
    #[serde(flatten)]
    pub address: Address,
    pub disk: DiskKind,
    pub added: Timestamp,
    /// The number of the repository at `address`, once it exists. Another number
    /// there means another disk, and nothing is written on it.
    pub repository: Option<String>,
    /// The user typed the password back from the recovery sheet. No copy is
    /// made before that.
    pub sheet_confirmed: bool,
    /// Whether the sheet can still be read, asked from time to time.
    #[serde(default)]
    pub practice: Practice,
    /// The file system `address` is on, to find it when it is plugged in and not
    /// mounted. `None` until it was seen, and where the system does not tell.
    #[serde(default)]
    pub volume: Option<Volume>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskKind {
    /// Copied every day.
    AlwaysPlugged,
    /// Copied when it is plugged in, with a reminder every week.
    Removable,
}

impl Destination {
    pub fn is_ready(&self) -> bool {
        self.repository.is_some() && self.sheet_confirmed
    }
}

impl Settings {
    pub fn load(places: &Places) -> Result<Self, Failure> {
        files::read(&places.settings())
    }

    pub fn save(&self, places: &Places) -> io::Result<()> {
        files::save(&places.settings(), self)
    }

    /// Is there something to copy, and somewhere to put it?
    pub fn is_ready(&self) -> bool {
        self.has_something() && self.destinations.iter().any(Destination::is_ready)
    }

    /// Did the user choose anything to copy?
    pub fn has_something(&self) -> bool {
        !self.folders.is_empty() || self.game_saves
    }

    pub fn destination(&self, id: &str) -> Option<&Destination> {
        self.destinations
            .iter()
            .find(|destination| destination.id == id)
    }
}
