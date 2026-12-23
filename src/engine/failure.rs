//! Why a copy, a check or a restore did not happen.

use super::cleaning::Obstacle;
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Failure {
    /// The disk is not plugged in, or the copies are no longer on it.
    DestinationAbsent,
    /// It was taken away while a task was under way.
    Unplugged,
    /// It is plugged in and not mounted, and mounting it takes a password.
    NotMounted,
    /// It is encrypted, and nobody opened it since it was plugged in.
    DiskLocked,
    /// The server that has the copies does not answer, or the line was cut.
    ServerAway {
        detail: String,
    },
    /// It answers, and the folder has no copies. Its own disk may be away.
    NotOnServer,
    /// The keyring is locked, as it is before the session opens.
    KeyringLocked,
    /// No keyring answers.
    KeyringUnavailable,
    /// Another program holds the repository.
    RepositoryBusy,
    /// The user stopped it.
    Stopped,
    /// The process ended before the work did: power cut, session closed, kill.
    Interrupted,
    /// On a new computer: the chosen folders are only in the copies yet.
    FoldersNotBack,

    ResticMissing,
    ResticTooOld {
        found: String,
    },
    /// The keyring answers and has no password for this destination.
    PasswordMissing,
    WrongPassword,
    /// The folder holds the copies of something else.
    WrongRepository,
    /// The disk that receives the files.
    DiskFull,
    /// A copy would start with less room than Providence keeps free there.
    NoReserve {
        free: u64,
        reserve: u64,
    },
    /// The disk of this computer, where Providence and restic keep their notes.
    HomeFull,
    ReadOnly,
    /// The disk is there and the system cannot mount it.
    CannotMount {
        detail: String,
    },
    /// The user may not write to the folder of the copies.
    NotAllowed {
        folder: String,
    },
    /// Making room would have removed every copy there is.
    NothingWouldStay,
    /// Old copies were to go, and something has to be cleared up first.
    NoneMayGo {
        why: Obstacle,
    },
    /// The server does not accept the key of this computer.
    KeyRefused {
        detail: String,
    },
    /// The server does not have the key the user recognised. It was installed again, or
    /// something else answers in its place.
    ServerChanged,
    /// The user may not write to this folder of the server.
    NotAllowedThere {
        folder: String,
    },
    /// Copies were there, or began to be, and what opens them is gone. restic creates none
    /// in such a folder.
    Leftovers {
        folder: String,
    },
    /// There is no `ssh` on this computer.
    SshMissing,
    /// None of the chosen folders exists.
    NothingToCopy,
    /// Files came back different from what they are on this computer. Only in
    /// the history of 0.1.0; now a test succeeds and names them.
    Different {
        files: Vec<String>,
    },
    /// Fewer files came back than the copy holds.
    Incomplete {
        expected: u64,
        found: u64,
    },
    /// The copies themselves are damaged.
    Damaged {
        detail: String,
    },
    /// Anything restic said that has no case above. A code Providence does not
    /// know lands here, never among the successes.
    Restic {
        code: Option<i32>,
        detail: String,
    },
    /// A file of Providence that exists and cannot be read.
    Unreadable {
        path: String,
        detail: String,
    },
    /// A file or folder of this computer that could not be used.
    File {
        detail: String,
    },
}

impl Failure {
    /// The next pass may well succeed without anyone doing anything, so this
    /// is a delay and not yet a failure. It becomes "late" with time.
    pub fn is_wait(&self) -> bool {
        matches!(
            self,
            Self::DestinationAbsent
                | Self::Unplugged
                | Self::NotMounted
                | Self::DiskLocked
                | Self::ServerAway { .. }
                | Self::NotOnServer
                | Self::KeyringLocked
                | Self::KeyringUnavailable
                | Self::RepositoryBusy
                | Self::Stopped
                | Self::Interrupted
                | Self::FoldersNotBack
        )
    }
}

impl Failure {
    /// The disk or the server was not there, or not open.
    pub fn is_about_absence(&self) -> bool {
        matches!(
            self,
            Self::DestinationAbsent
                | Self::Unplugged
                | Self::NotMounted
                | Self::DiskLocked
                | Self::ServerAway { .. }
                | Self::NotOnServer
        )
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            io::ErrorKind::ReadOnlyFilesystem => Self::ReadOnly,
            _ => Self::File {
                detail: error.to_string(),
            },
        }
    }
}
