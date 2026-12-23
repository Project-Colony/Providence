//! The files a copy could not read, and why.

use super::history::Copy;
use super::repository::path_on_disk;
use super::settings::Settings;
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

/// The files that could not be read for one reason. Only some of them have a name
/// in a [`super::history::Copy`]; all of them count here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub reason: Reason,
    pub files: u64,
    /// The first of the copies that followed each other and met this reason.
    pub since: Option<Timestamp>,
}

/// The user said that this many files cannot be read for this reason, and that
/// it is normal. It covers the ones without a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptedGroup {
    pub reason: Reason,
    pub files: u64,
    pub at: Timestamp,
}

impl Group {
    /// One file more is news.
    fn is_accepted(&self, accepted: &[AcceptedGroup]) -> bool {
        accepted.iter().any(|one| {
            one.reason == self.reason
                && self.files <= one.files
                && self.since.is_none_or(|since| since <= one.at)
        })
    }
}

/// Takes what the user accepted out of the last copy.
pub fn settle(copy: &mut Copy, settings: &Settings) {
    let groups = std::mem::take(&mut copy.unread_groups);
    let (accepted, mut open): (Vec<_>, Vec<_>) = groups
        .into_iter()
        .partition(|group| group.is_accepted(&settings.accepted_unread_groups));
    for group in accepted {
        copy.unread.retain(|one| one.reason != group.reason);
        copy.unread_count = copy.unread_count.saturating_sub(group.files);
    }
    copy.unread.retain(|one| {
        let is_open = !one.is_accepted(&settings.accepted_unread);
        if !is_open {
            copy.unread_count = copy.unread_count.saturating_sub(1);
            let group = open.iter_mut().find(|group| group.reason == one.reason);
            if let Some(group) = group {
                group.files = group.files.saturating_sub(1);
            }
        }
        is_open
    });
    open.retain(|group| group.files > 0);
    copy.unread_groups = open;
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
    /// Version 0.1.0 wrote this one down, without a reason.
    pub fn has_no_reason(&self) -> bool {
        self.since.is_none() && self.reason == Reason::Other(String::new())
    }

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

/// The unread files of one reason, for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByReason<'a> {
    pub reason: &'a Reason,
    pub named: Vec<&'a Unread>,
    /// How many there are, with or without a name.
    pub files: u64,
}

impl ByReason<'_> {
    pub fn without_name(&self) -> u64 {
        self.files.saturating_sub(self.named.len() as u64)
    }
}

/// The unread files of a copy by reason, the reason with the most files first.
pub fn by_reason(copy: &Copy) -> Vec<ByReason<'_>> {
    let mut named: BTreeMap<&Reason, Vec<&Unread>> = BTreeMap::new();
    for file in &copy.unread {
        named.entry(&file.reason).or_default().push(file);
    }
    for group in &copy.unread_groups {
        named.entry(&group.reason).or_default();
    }
    let mut groups: Vec<_> = named
        .into_iter()
        .map(|(reason, named)| {
            let group = copy.unread_groups.iter().find(|one| one.reason == *reason);
            // Version 0.1.0 counted no groups.
            let files = group.map_or(0, |group| group.files).max(named.len() as u64);
            ByReason {
                reason,
                named,
                files,
            }
        })
        .collect();
    groups.sort_by_key(|group| std::cmp::Reverse(group.files));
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
        let group = Group {
            reason: Reason::NotAllowed,
            files: 2000,
            since: None,
        };
        let mut copy = Copy {
            unread: files.into(),
            ..Copy::default()
        };
        let numbers = |copy: &Copy| -> Vec<_> {
            let groups = by_reason(copy);
            let of = |one: &ByReason<'_>| (one.reason.clone(), one.files, one.without_name());
            groups.iter().map(of).collect()
        };
        assert_eq!(
            numbers(&copy),
            [(Reason::InUse, 2, 0), (Reason::NotAllowed, 1, 0)]
        );
        copy.unread_groups.push(group);
        assert_eq!(numbers(&copy)[0], (Reason::NotAllowed, 2000, 1999));
    }

    /// The names of the first thousand are no use to accept the others.
    #[test]
    fn a_group_too_large_for_its_names_is_accepted_whole() {
        let at = |text: &str| -> Timestamp { text.parse().unwrap() };
        let first = at("2026-12-05T18:00:00Z");
        let copy = |files: u64, reason: Reason, since| {
            let mut copy = Copy {
                unread: vec![Unread {
                    path: "/a/locked".into(),
                    reason: reason.clone(),
                    since: Some(since),
                }],
                unread_count: files + 1,
                ..Copy::default()
            };
            let group = |reason, files| Group {
                reason,
                files,
                since: Some(since),
            };
            copy.unread_groups = vec![group(reason, files), group(Reason::InUse, 1)];
            copy
        };
        let settings = Settings {
            accepted_unread_groups: vec![AcceptedGroup {
                reason: Reason::NotAllowed,
                files: 1500,
                at: first,
            }],
            ..Settings::default()
        };
        let left = |mut copy: Copy| {
            settle(&mut copy, &settings);
            copy.unread_count
        };
        assert_eq!(left(copy(1500, Reason::NotAllowed, first)), 1);
        assert_eq!(left(copy(1400, Reason::NotAllowed, first)), 1);
        assert_eq!(left(copy(1501, Reason::NotAllowed, first)), 1502);
        assert_eq!(left(copy(1500, Reason::Damaged, first)), 1501);
        let later = at("2026-12-08T18:00:00Z");
        assert_eq!(left(copy(1500, Reason::NotAllowed, later)), 1501);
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
