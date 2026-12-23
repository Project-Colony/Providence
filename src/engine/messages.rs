//! The JSON lines restic prints, as described in its manual under "Scripting".
//! No behaviour lives here. Fields Providence does not use are left out, and
//! those that some restic version may lack have a default.

use jiff::Timestamp;
use serde::Deserialize;
use std::borrow::Cow;

/// Marks the copies Providence made, next to any the user makes by hand.
pub const TAG: &str = "providence";

/// A line of `restic backup`, on standard output.
#[derive(Debug, Deserialize)]
#[serde(tag = "message_type", rename_all = "snake_case")]
pub enum BackupLine {
    Status {
        #[serde(default)]
        percent_done: f32,
        #[serde(default)]
        total_files: u64,
        #[serde(default)]
        files_done: u64,
        #[serde(default)]
        total_bytes: u64,
        #[serde(default)]
        bytes_done: u64,
        #[serde(default)]
        seconds_remaining: Option<u64>,
    },
    Summary {
        files_new: u64,
        files_changed: u64,
        data_added: u64,
        /// The same after compression.
        #[serde(default)]
        data_added_packed: Option<u64>,
        total_files_processed: u64,
        total_bytes_processed: u64,
        snapshot_id: String,
    },
    #[serde(other)]
    Other,
}

/// A line of `restic restore`, on standard output.
#[derive(Debug, Deserialize)]
#[serde(tag = "message_type", rename_all = "snake_case")]
pub enum RestoreLine {
    Status {
        #[serde(default)]
        percent_done: f32,
        #[serde(default)]
        total_files: u64,
        #[serde(default)]
        files_restored: u64,
        #[serde(default)]
        total_bytes: u64,
        #[serde(default)]
        bytes_restored: u64,
        #[serde(default)]
        seconds_remaining: Option<u64>,
    },
    #[serde(other)]
    Other,
}

/// A line of `restic diff`. A path ends with `/` for a folder.
#[derive(Debug, Deserialize)]
#[serde(tag = "message_type", rename_all = "snake_case")]
pub enum DiffLine {
    Change {
        path: String,
        /// `+` added, `-` removed, `M` another content, `T` another kind.
        modifier: String,
    },
    #[serde(other)]
    Other,
}

/// A group of `restic forget`, for a rule.
#[derive(Debug, Deserialize)]
pub struct Thinned {
    /// `null` when the rule keeps everything.
    #[serde(default)]
    pub remove: Option<Vec<Snapshot>>,
}

/// The answer of `restic prune`, before it does the work. Only its exit code tells how
/// that ended. Versions before 0.20 answer in plain text.
#[derive(Debug, Deserialize)]
#[serde(tag = "message_type", rename_all = "snake_case")]
pub enum PruneLine {
    Summary {
        bytes: Pruned,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
pub struct Pruned {
    pub remove_total: u64,
}

/// An element of `restic find`: what one copy has under the path that was asked
/// for. Copies without it are not listed.
#[derive(Debug, Deserialize)]
pub struct FoundIn {
    pub snapshot: String,
    pub matches: Vec<Match>,
}

#[derive(Debug, Deserialize)]
pub struct Match {
    pub path: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime: Option<Timestamp>,
    #[serde(default)]
    pub ctime: Option<Timestamp>,
    /// Where a symbolic link leads.
    #[serde(default)]
    pub linktarget: Option<String>,
}

/// A line of any command, on standard error. Some are plain text instead.
#[derive(Debug, Deserialize)]
#[serde(tag = "message_type", rename_all = "snake_case")]
pub enum ErrorLine {
    /// One file could not be read or written; `item` is its path. A copy meets
    /// it twice, `during` its count and the copy itself.
    Error {
        error: ErrorDetail,
        #[serde(default)]
        during: String,
        #[serde(default)]
        item: String,
    },
    /// Why restic gave up.
    ExitError { message: String },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
pub struct ErrorDetail {
    #[serde(default)]
    pub message: String,
}

/// `restic cat config`.
#[derive(Debug, Deserialize)]
pub struct Config {
    pub id: String,
}

/// An element of `restic snapshots`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub time: Timestamp,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The number it had before someone changed its tags or its content.
    #[serde(default)]
    pub original: Option<String>,
    pub paths: Vec<String>,
    /// Absent from the copies made by restic 0.16 and older.
    #[serde(default)]
    pub summary: Option<SnapshotSummary>,
}

impl Snapshot {
    /// Is this the copy that was given this number when it was made?
    pub fn is(&self, number: &str) -> bool {
        self.id == number || self.original.as_deref() == Some(number)
    }

    /// The numbers it has and had.
    pub fn numbers(&self) -> impl Iterator<Item = &str> {
        [Some(self.id.as_str()), self.original.as_deref()]
            .into_iter()
            .flatten()
    }

    /// Was it made by Providence, and not by hand?
    pub fn is_ours(&self) -> bool {
        self.tags.iter().any(|tag| tag == TAG)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct SnapshotSummary {
    pub files_new: u64,
    pub files_changed: u64,
    pub data_added: u64,
    pub total_files_processed: u64,
    pub total_bytes_processed: u64,
}

/// A line of `restic ls`. The first one describes the snapshot and has no
/// `path`; every other is a file, a folder or something else on the disk.
#[derive(Debug, Deserialize)]
pub struct ListLine<'a> {
    #[serde(default, borrow)]
    pub path: Option<Cow<'a, str>>,
    #[serde(default, borrow, rename = "type")]
    pub kind: Cow<'a, str>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime: Option<Timestamp>,
    #[serde(default)]
    pub ctime: Option<Timestamp>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What restic 0.20.0 answered about a small folder. 0.17.0 and 0.18.1 say the
    /// same.
    #[test]
    fn recorded_answers_are_understood() {
        let diff = include_str!("../../tests/data/restic-diff.jsonl");
        let changes: Vec<_> = diff
            .lines()
            .filter_map(|line| match serde_json::from_str(line).unwrap() {
                DiffLine::Change { path, modifier } => Some((path, modifier)),
                DiffLine::Other => None,
            })
            .collect();
        let has = |path: &str, modifier: &str| {
            changes.contains(&(format!("/home/ada/{path}"), modifier.to_string()))
        };
        assert_eq!(changes.len(), 8);
        assert!(has("docs/a.txt", "M") && has("docs/bb", "-") && has("fresh/deep/", "+"));
        // A folder that became a file: not a word about what was in it.
        assert!(has("docs/sub", "T") && !diff.contains("docs/sub/"));

        let list = include_str!("../../tests/data/restic-ls.jsonl");
        let list: Vec<ListLine> = list
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(list[0].path.is_none(), "the copy itself");
        let odd = list.iter().find(|one| {
            let path = one.path.as_deref();
            path == Some("/home/ada/docs/[b] *?.txt")
        });
        assert_eq!(odd.map(|one| (&*one.kind, one.size)), Some(("file", 2)));

        let found = include_str!("../../tests/data/restic-find.json");
        let found: Vec<FoundIn> = serde_json::from_str(found).unwrap();
        let kinds: Vec<_> = found
            .iter()
            .map(|one| one.matches[0].kind.as_str())
            .collect();
        assert_eq!(kinds, ["file", "dir", "dir"], "the newest copy first");
        assert_eq!(found[1].matches.len(), 2, "with what the folder holds");
    }
    /// What restic 0.20.0 answered about old copies.
    #[test]
    fn the_answers_about_old_copies_are_understood() {
        let groups = include_str!("../../tests/data/restic-forget.json");
        let groups: Vec<Thinned> = serde_json::from_str(groups).unwrap();
        let removed: Vec<_> = groups
            .iter()
            .map(|one| one.remove.as_ref().map(Vec::len))
            .collect();
        assert_eq!(removed, [None, Some(1)], "`null` when nothing goes");

        let prune = include_str!("../../tests/data/restic-prune.jsonl");
        let PruneLine::Summary { bytes } = serde_json::from_str(prune).unwrap() else {
            panic!("not the summary");
        };
        assert_eq!(bytes.remove_total, 6_001_913);
    }
}
