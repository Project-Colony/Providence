//! Mounting, unmounting and switching off a disk through udisks, the service
//! that does it for every Linux desktop. Elsewhere the system mounts what is
//! plugged in, and nothing here is needed.
//!
//! A scheduled pass always asks without a window for a password: it runs every
//! hour, and nobody may be there. Only a click may open one.

#[cfg(target_os = "linux")]
mod service;

use super::failure::Failure;
use std::path::PathBuf;

#[cfg(target_os = "linux")]
pub use service::{lock, mount, not_mounted, power_off, unmount};
#[cfg(not(target_os = "linux"))]
pub use without::{lock, mount, not_mounted, power_off, unmount};

/// A file system that can be mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    pub uuid: String,
    pub label: String,
    /// Such as `ext4` or `ntfs`.
    pub kind: String,
    pub size: u64,
    /// It is part of this computer: mounting it asks for the password of the
    /// administrator.
    pub internal: bool,
}

/// Why udisks did not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No such disk is plugged in.
    Absent,
    Locked,
    /// Only the administrator may, or whoever types their password.
    NotAllowed,
    /// A program still uses it.
    Busy,
    /// There is no udisks on this computer, or it does not answer.
    NoService,
    Other(String),
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Absent => Self::DestinationAbsent,
            Refusal::Locked => Self::DiskLocked,
            Refusal::NotAllowed | Refusal::NoService => Self::NotMounted,
            Refusal::Busy => Self::RepositoryBusy,
            Refusal::Other(detail) => Self::CannotMount { detail },
        }
    }
}

/// A disk that is mounted now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mounted {
    pub point: PathBuf,
    /// It was not before this call.
    pub by_us: bool,
}

#[cfg(not(target_os = "linux"))]
mod without {
    use super::{Disk, Mounted, Refusal};
    use crate::engine::volume::Volume;

    pub fn not_mounted() -> Vec<Disk> {
        Vec::new()
    }

    pub fn mount(_volume: &Volume, _ask: bool) -> Result<Mounted, Refusal> {
        Err(Refusal::Absent)
    }

    pub fn unmount(_volume: &Volume) -> Result<(), Refusal> {
        Err(Refusal::NoService)
    }

    pub fn lock(_volume: &Volume) -> Result<(), Refusal> {
        Err(Refusal::NoService)
    }

    pub fn power_off(_volume: &Volume) -> Result<(), Refusal> {
        Err(Refusal::NoService)
    }
}
