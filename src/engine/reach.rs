//! Getting to a disk before a pass works on it, and letting go of it after.
//!
//! A disk that is unmounted most of the time is out of reach of a program that
//! destroys files, and can be pulled out without harm. So whatever a pass
//! mounted, it unmounts. What was mounted before stays, unless the user asked to
//! eject it.

use super::failure::Failure;
use super::settings::Destination;
use super::udisks::{self, Refusal};
use super::volume::{Devices, Standing};
use serde::{Deserialize, Serialize};

/// Why the copies of a destination do not answer.
pub fn why_absent(destination: &Destination) -> Failure {
    if destination.address.server().is_some() {
        return Failure::ServerAway {
            detail: String::new(),
        };
    }
    let volume = destination.volume.as_ref();
    match volume.map(|volume| Devices::default().standing(volume)) {
        Some(Standing::Plugged) => Failure::NotMounted,
        Some(Standing::Locked) => Failure::DiskLocked,
        _ => Failure::DestinationAbsent,
    }
}

/// A destination, where its copies are now.
#[derive(Debug)]
pub struct Reached {
    pub destination: Destination,
    /// Mounted for this pass, or by one that never came to its end.
    pub by_us: bool,
    /// Why the disk is out of reach.
    pub refusal: Option<Failure>,
}

/// How a disk was left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Left {
    /// Unmounted: it can be taken away.
    Free,
    /// Mounted, as it was before.
    Mounted,
    /// A program still uses it, so it could not be unmounted.
    Busy,
    /// The window of Providence reads the copies.
    Reading,
    /// It is not there any more.
    Gone,
}

impl Left {
    /// It is still mounted, and should not be.
    pub fn is_held(self) -> bool {
        matches!(self, Self::Busy | Self::Reading)
    }
}

impl Reached {
    pub fn new(destination: &Destination) -> Self {
        Self {
            destination: destination.clone(),
            by_us: false,
            refusal: None,
        }
    }

    /// Mounts the disk if it is plugged in and nobody did.
    pub fn mount(&mut self) {
        let Some(volume) = self.destination.volume.clone() else {
            return;
        };
        let name = &self.destination.name;
        match udisks::mount(&volume, false) {
            Ok(mounted) => {
                tracing::info!("{name} is at {}", mounted.point.display());
                self.destination.address = volume.at(&mounted.point).into();
                self.by_us = mounted.by_us;
            }
            Err(Refusal::Absent) => {}
            Err(refusal) => {
                tracing::info!("cannot mount {name}: {refusal:?}");
                self.refusal = Some(refusal.into());
            }
        }
    }

    pub fn is_there(&self) -> bool {
        self.destination.address.is_there()
    }

    /// Unmounts the disk if this pass mounted it, or if it must be ejected.
    pub fn leave(self, eject: bool) -> Left {
        let is_there = self.is_there();
        let volume = self.destination.volume.as_ref();
        let Some(volume) = volume.filter(|_| self.by_us || eject) else {
            return if is_there { Left::Mounted } else { Left::Gone };
        };
        match udisks::unmount(volume) {
            Ok(()) => {
                if eject {
                    // It is unmounted all the same.
                    if let Err(refusal) = udisks::lock(volume) {
                        tracing::warn!("the disk stays unlocked: {refusal:?}");
                    }
                    if let Err(refusal) = udisks::power_off(volume) {
                        tracing::info!("the drive stays on: {refusal:?}");
                    }
                }
                Left::Free
            }
            Err(_) if !is_there => Left::Gone,
            Err(refusal) => {
                tracing::warn!("cannot unmount {}: {refusal:?}", self.destination.name);
                Left::Busy
            }
        }
    }
}
