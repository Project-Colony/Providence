//! The files a copy could not read, and why.

use super::repository::path_on_disk;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Written")]
pub struct Unread {
    pub path: String,
    pub reason: Reason,
    /// The copy that could not read it first, of those that followed each other.
    /// Unknown for what 0.1.0 wrote.
    pub since: Option<Timestamp>,
}

/// Why a file could not be read, from the most to the least common.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NotAllowed,
    /// Another program holds it.
    InUse,
    /// The disk under it cannot read it.
    Damaged,
    /// It was deleted between the count and the copy.
    Vanished,
    /// The words of the system, empty when it said nothing.
    Other(String),
}

/// Version 0.1.0 wrote the path alone.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Path(String),
    Whole {
        path: String,
        reason: Reason,
        since: Option<Timestamp>,
    },
}

impl From<Written> for Unread {
    fn from(written: Written) -> Self {
        match written {
            Written::Path(path) => Self {
                path,
                reason: Reason::Other(String::new()),
                since: None,
            },
            Written::Whole {
                path,
                reason,
                since,
            } => Self {
                path,
                reason,
                since,
            },
        }
    }
}

impl Unread {
    /// The user said that this file cannot be read.
    pub fn is_accepted(&self, accepted: &BTreeMap<String, Timestamp>) -> bool {
        let at = accepted.get(&self.path);
        at.is_some_and(|at| self.since.is_none_or(|since| since <= *at))
    }
}

impl Reason {
    /// What restic said about the file at `path`. Version 0.17.0 names the file
    /// and says nothing, so this program then tries to read it.
    pub fn of(path: &str, said: &str) -> Self {
        if said.is_empty() {
            return Self::from_a_try(path);
        }
        let said = said.trim();
        let known = [
            ("permission denied", Self::NotAllowed),
            ("operation not permitted", Self::NotAllowed),
            ("access is denied", Self::NotAllowed),
            ("no such file or directory", Self::Vanished),
            ("cannot find the file", Self::Vanished),
            ("cannot find the path", Self::Vanished),
            ("input/output error", Self::Damaged),
            ("structure needs cleaning", Self::Damaged),
            ("cyclic redundancy check", Self::Damaged),
            ("being used by another process", Self::InUse),
            ("resource busy", Self::InUse),
            ("locked a portion of the file", Self::InUse),
        ];
        let lower = said.to_lowercase();
        let found = known.into_iter().find(|(words, _)| lower.contains(words));
        found.map_or_else(
            // The end is the reason, and what is before names the file.
            || Self::Other(said.rsplit(": ").next().unwrap_or(said).to_string()),
            |(_, reason)| reason,
        )
    }

    fn from_a_try(path: &str) -> Self {
        let file = path_on_disk(path);
        // Opening a pipe would wait for someone at its other end.
        let tried = fs::symlink_metadata(&file).and_then(|found| {
            if found.is_dir() {
                fs::read_dir(&file).map(drop)
            } else if found.is_file() {
                fs::File::open(&file).map(drop)
            } else {
                Ok(())
            }
        });
        match tried.map_err(|error| error.kind()) {
            Err(io::ErrorKind::PermissionDenied) => Self::NotAllowed,
            Err(io::ErrorKind::NotFound) => Self::Vanished,
            Err(io::ErrorKind::ResourceBusy) => Self::InUse,
            _ => Self::Other(String::new()),
        }
    }
}

/// The unread files by reason, the reason with the most files first.
pub fn by_reason(files: &[Unread]) -> Vec<(&Reason, Vec<&Unread>)> {
    let mut groups: BTreeMap<&Reason, Vec<&Unread>> = BTreeMap::new();
    for file in files {
        groups.entry(&file.reason).or_default().push(file);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, files)| std::cmp::Reverse(files.len()));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_restic_become_a_reason() {
        let of = |said: &str| Reason::of("/a/b", said);
        assert_eq!(of("/a/b: open b: permission denied"), Reason::NotAllowed);
        assert_eq!(of("open b: Access is denied."), Reason::NotAllowed);
        assert_eq!(of("lstat b: no such file or directory"), Reason::Vanished);
        assert_eq!(of("read b: input/output error"), Reason::Damaged);
        assert_eq!(
            of(
                "open b: The process cannot access the file because it is being used by another process."
            ),
            Reason::InUse
        );
        assert_eq!(
            of("open b: transport endpoint is not connected"),
            Reason::Other("transport endpoint is not connected".into())
        );
        assert_eq!(of(""), Reason::Vanished, "there is no such file here");
    }

    #[test]
    fn the_largest_group_comes_first() {
        let file = |path: &str, reason| Unread {
            path: path.into(),
            reason,
            since: None,
        };
        let files = [
            file("a", Reason::NotAllowed),
            file("b", Reason::InUse),
            file("c", Reason::InUse),
        ];
        let groups = by_reason(&files);
        assert_eq!(groups[0].0, &Reason::InUse);
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups.len(), 2);
    }

    #[test]
    fn a_path_alone_is_what_the_first_version_wrote() {
        let old: Vec<Unread> = serde_json::from_str(r#"["/a/locked"]"#).unwrap();
        assert_eq!(old[0].path, "/a/locked");
        let again = serde_json::to_string(&old).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Unread>>(&again).unwrap(), old);

        let at = "2026-12-05T18:00:00Z".parse().unwrap();
        let accepted = [("/a/locked".to_string(), at)].into();
        assert!(old[0].is_accepted(&accepted));
        let later = Unread {
            since: Some("2026-12-06T18:00:00Z".parse().unwrap()),
            ..old[0].clone()
        };
        assert!(!later.is_accepted(&accepted), "it happened again");
    }
}
