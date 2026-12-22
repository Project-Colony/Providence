//! What the user chose: the folders, what to leave out, where the copies go.

use super::exclusion::Exclusion;
use super::failure::Failure;
use super::files;
use super::places::Places;
use super::practice::Practice;
use jiff::Timestamp;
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
    /// The skipped caches the user has already been told about.
    pub seen_caches: Vec<PathBuf>,
    /// The folders whose loss of files the user knows about, by path inside a
    /// copy, and when they said so.
    pub accepted_drops: BTreeMap<String, Timestamp>,
    /// The files that changed while their dates stayed the same, and that the
    /// user finds normal, by path inside a copy, and when they said so.
    pub accepted_changes: BTreeMap<String, Timestamp>,
    /// The copies the user knows are gone from their disk, by number.
    pub known_gone: BTreeSet<String>,
    pub destinations: Vec<Destination>,
    /// The restic program, when it is not the one Providence finds.
    pub restic: Option<PathBuf>,
    /// Copy on a schedule. Off, only "copy now" copies.
    pub automatic: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            exclusions: Vec::new(),
            skip_caches: true,
            seen_caches: Vec::new(),
            accepted_drops: BTreeMap::new(),
            accepted_changes: BTreeMap::new(),
            known_gone: BTreeSet::new(),
            destinations: Vec::new(),
            restic: None,
            automatic: true,
        }
    }
}

/// A folder on a disk that receives the copies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Destination {
    /// Drawn at random. Names this destination in the keyring and the history.
    pub id: String,
    /// What the user calls it.
    pub name: String,
    pub path: PathBuf,
    pub disk: DiskKind,
    pub added: Timestamp,
    /// The number of the repository at `path`, once it exists. Another number
    /// there means another disk, and nothing is written on it.
    pub repository: Option<String>,
    /// The user typed the password back from the recovery sheet. No copy is
    /// made before that.
    pub sheet_confirmed: bool,
    /// Whether the sheet can still be read, asked from time to time.
    #[serde(default)]
    pub practice: Practice,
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
        !self.folders.is_empty() && self.destinations.iter().any(Destination::is_ready)
    }

    pub fn destination(&self, id: &str) -> Option<&Destination> {
        self.destinations
            .iter()
            .find(|destination| destination.id == id)
    }
}
