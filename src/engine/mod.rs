//! Everything Providence does without a window: copying, restoring, checking,
//! and knowing whether the copies are up to date.
//!
//! The copying itself is the work of restic, an external program. `providence
//! run` (see [`run`]) does what is due and is the only writer of the history;
//! the window and `providence status` read what it left (see [`status`]).

pub mod address;
#[cfg_attr(not(target_os = "linux"), path = "no_bin.rs")]
pub mod bin;
pub mod caches;
pub mod catalogue;
pub mod cleaning;
pub mod difference;
pub mod disk;
pub mod due;
pub mod exclusion;
pub mod failure;
pub mod files;
pub mod history;
pub mod keyring;
pub mod messages;
pub mod notice;
pub mod outside;
pub mod password;
pub mod patience;
pub mod places;
pub mod playing;
pub mod practice;
pub mod presence;
pub mod preview;
pub mod progress;
pub mod put_back;
pub mod reach;
pub mod reading;
pub mod rebuildable;
pub mod repository;
pub mod request;
pub mod restic;
pub mod restore;
pub mod restore_test;
pub mod room;
pub mod run;
pub mod schedule;
pub mod secret_clipboard;
pub mod settings;
pub mod setup;
pub mod sheet;
pub mod sources;
pub mod ssh;
pub mod status;
pub mod steam;
pub mod timeline;
pub mod udisks;
pub mod unread;
pub mod upheaval;
pub mod uptime;
mod vdf;
pub mod versions;
pub mod volume;

pub use failure::Failure;
pub use places::Places;
