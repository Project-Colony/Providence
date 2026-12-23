//! Where the copies of a destination are: in a folder of a disk, or on a server that is
//! reached over SFTP.

use super::repository;
use super::ssh::Server;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

/// Written among the fields of a destination. Version 0.1.0 knew folders only, under
/// the same name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Address {
    Folder { path: PathBuf },
    Server { server: Server },
}

impl Address {
    pub fn folder(&self) -> Option<&Path> {
        match self {
            Self::Folder { path } => Some(path),
            Self::Server { .. } => None,
        }
    }

    pub fn server(&self) -> Option<&Server> {
        match self {
            Self::Folder { .. } => None,
            Self::Server { server } => Some(server),
        }
    }

    pub(super) fn for_restic(&self) -> OsString {
        match self {
            Self::Folder { path } => path.into(),
            Self::Server { server } => server.to_string().into(),
        }
    }

    /// Is it worth trying to open the copies? A folder answers at once. For a server the
    /// answer is always yes: only a connection can tell.
    pub fn is_there(&self) -> bool {
        self.folder().is_none_or(repository::is_present)
    }
}

/// As restic writes it.
impl fmt::Display for Address {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder { path } => path.display().fmt(formatter),
            Self::Server { server } => server.fmt(formatter),
        }
    }
}

impl<T: Into<PathBuf>> From<T> for Address {
    fn from(path: T) -> Self {
        Self::Folder { path: path.into() }
    }
}

impl From<Server> for Address {
    fn from(server: Server) -> Self {
        Self::Server { server }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.1.0 wrote `path` beside the name of a disk, and must still find it there.
    #[test]
    fn a_folder_is_written_as_the_first_version_did() {
        let folder = Address::from("/mnt/disk/Providence");
        let json = serde_json::to_value(&folder).unwrap();
        assert_eq!(json, serde_json::json!({"path": "/mnt/disk/Providence"}));
        assert_eq!(serde_json::from_value::<Address>(json).unwrap(), folder);

        let server = Address::from(Server::parse("ada@nas:2222", "", "/srv/a b").unwrap());
        let json = serde_json::to_value(&server).unwrap();
        assert_eq!(json["server"]["path"], "/srv/a b");
        assert_eq!(serde_json::from_value::<Address>(json).unwrap(), server);
        // A folder of this computer with the same name is another place.
        assert_eq!(server.folder(), None);
    }
}
