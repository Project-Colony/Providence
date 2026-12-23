//! One file through time: the versions the copies have of it. And one folder, which has
//! none: the last copy that has it.

use super::failure::Failure;
use super::messages::{FoundIn, Match, Snapshot};
use super::repository::{
    Node, NodeKind, Repository, is_inside, parent, path_in_copy, pattern_in_copy,
};
use super::restic::Cancel;
use jiff::Timestamp;
use std::collections::HashMap;

/// The same file in one copy, or in several in a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub size: u64,
    pub modified: Option<Timestamp>,
    /// Two versions with the same size and the same date differ by this one, as
    /// when a program set the date back.
    pub changed: Option<Timestamp>,
    /// Where it leads, when it is a symbolic link and holds nothing itself.
    pub link: Option<String>,
    /// The copies that hold it, by number, the oldest first. Never empty.
    pub copies: Vec<String>,
    /// The copy after the last of them does not have the file.
    pub is_deleted: bool,
}

/// What the copies have at an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    /// Never empty, the oldest first.
    File(Vec<Version>),
    /// The number of the last copy that has it.
    Folder(String),
    Nothing,
}

impl Version {
    fn is_like(&self, found: &Match) -> bool {
        (self.size, self.modified, self.changed) == (found.size, found.mtime, found.ctime)
    }

    /// The copy that saw it first.
    pub fn first(&self) -> &str {
        &self.copies[0]
    }

    /// The last copy that has it.
    pub fn last(&self) -> &str {
        &self.copies[self.copies.len() - 1]
    }
}

impl Repository {
    /// The versions of the file at `path` in the copies of `snapshots`, the
    /// oldest first. None when no copy has it, or when it is a folder.
    pub fn versions(
        &self,
        path: &str,
        snapshots: &[&Snapshot],
        cancel: &Cancel,
    ) -> Result<Vec<Version>, Failure> {
        let found: Vec<FoundIn> = self.document(&["find", &pattern_in_copy(path)], cancel)?;
        Ok(versions(path, &found, snapshots))
    }

    /// What was at `path`, also when it was deleted long ago. Its last copy tells
    /// whether it is a file or a folder.
    pub fn kept(
        &self,
        path: &str,
        snapshots: &[&Snapshot],
        cancel: &Cancel,
    ) -> Result<Kept, Failure> {
        let Some(newest) = snapshots.last() else {
            return Ok(Kept::Nothing);
        };
        // `find` names everything a folder holds, once for each copy. A folder that is
        // still there needs no such list. shortcut: the names of a deleted one are all held
        // in memory, look copy by copy if folders with 100 000 files ask for it.
        let around = self.list(&newest.id, parent(path).unwrap_or("/"), cancel)?;
        let is_it = |one: &Node| one.path == path && one.kind == NodeKind::Folder;
        if around.iter().any(is_it) {
            return Ok(Kept::Folder(newest.id.clone()));
        }
        let found: Vec<FoundIn> = self.document(&["find", &pattern_in_copy(path)], cancel)?;
        Ok(kept(path, &found, snapshots))
    }
}

fn kept(path: &str, found: &[FoundIn], snapshots: &[&Snapshot]) -> Kept {
    let kind_in = |copy: &Snapshot| {
        let of_it = found.iter().find(|one| one.snapshot == copy.id)?;
        let node = of_it.matches.iter().find(|one| one.path == path)?;
        Some((copy.id.clone(), node.kind == "dir"))
    };
    match snapshots.iter().rev().find_map(|copy| kind_in(copy)) {
        Some((copy, true)) => Kept::Folder(copy),
        Some((_, false)) => Kept::File(versions(path, found, snapshots)),
        None => Kept::Nothing,
    }
}

fn versions(path: &str, found: &[FoundIn], snapshots: &[&Snapshot]) -> Vec<Version> {
    // A folder of this name comes with everything inside it.
    let is_it = |one: &&Match| one.path == path && one.kind != "dir";
    let by_copy: HashMap<&str, &Match> = found
        .iter()
        .filter_map(|copy| Some((copy.snapshot.as_str(), copy.matches.iter().find(is_it)?)))
        .collect();
    let mut versions: Vec<Version> = Vec::new();
    for copy in snapshots {
        let last = versions.last_mut();
        match (by_copy.get(copy.id.as_str()), last) {
            (Some(file), Some(last)) if !last.is_deleted && last.is_like(file) => {
                last.copies.push(copy.id.clone());
            }
            (Some(file), _) => versions.push(Version {
                size: file.size,
                modified: file.mtime,
                changed: file.ctime,
                link: file.linktarget.clone(),
                copies: vec![copy.id.clone()],
                is_deleted: false,
            }),
            // A copy that never took this folder proves nothing.
            (None, Some(last)) if covers(copy, path) => last.is_deleted = true,
            (None, _) => {}
        }
    }
    versions
}

/// Did this copy take the folder that holds `path`?
pub fn covers(copy: &Snapshot, path: &str) -> bool {
    let mut folders = copy.paths.iter();
    folders.any(|folder| is_inside(path, &path_in_copy(folder.as_ref())))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn copies(ids: &[(&str, &str)]) -> Vec<Snapshot> {
        let json = |(id, path): &(&str, &str)| {
            format!(r#"{{"id":"{id}","time":"2026-12-01T10:00:00Z","paths":["{path}"]}}"#)
        };
        let all: Vec<String> = ids.iter().map(json).collect();
        serde_json::from_str(&format!("[{}]", all.join(","))).unwrap()
    }

    /// The answer of restic 0.20.0, cut to what is read here. The newest copy
    /// comes first.
    const FOUND: &str = r#"[
        {"matches":[{"path":"/home/a/x","permissions":"-rw-r--r--","type":"file","mode":420,"mtime":"2026-12-04T10:00:00+01:00","ctime":"2026-12-04T10:00:00+01:00","size":9,"links":1}],"hits":1,"snapshot":"5"},
        {"matches":[{"path":"/home/a/x","type":"dir","mtime":"2026-12-03T10:00:00+01:00"},{"path":"/home/a/x/y","type":"file","size":3}],"hits":2,"snapshot":"4"},
        {"matches":[{"path":"/home/a/x","type":"file","mtime":"2026-12-02T10:00:00+01:00","ctime":"2026-12-02T10:00:00+01:00","size":8}],"hits":1,"snapshot":"2"},
        {"matches":[{"path":"/home/a/x","type":"file","mtime":"2026-12-02T10:00:00+01:00","ctime":"2026-12-02T10:00:00+01:00","size":8}],"hits":1,"snapshot":"1"}]"#;

    #[test]
    fn a_file_that_was_deleted_and_came_back_has_two_lives() {
        let found: Vec<FoundIn> = serde_json::from_str(FOUND).unwrap();
        let all = copies(&[
            ("0", "/home/a"),
            ("1", "/home/a"),
            ("2", "/home/a"),
            ("3", "/home/b"),
            ("4", "/home/a"),
            ("5", "/home/a"),
        ]);
        let all: Vec<_> = all.iter().collect();
        let lives = versions("/home/a/x", &found, &all);
        let told: Vec<_> = lives
            .iter()
            .map(|one| (one.size, one.first(), one.last(), one.is_deleted))
            .collect();
        // The third copy never took this folder. The fourth has a folder there.
        assert_eq!(told, [(8, "1", "2", true), (9, "5", "5", false)]);

        assert_eq!(versions("/home/a/z", &found, &all), []);

        // The last copy that has something there decides, whatever came before.
        let of = |path: &str, copies: &[&Snapshot]| kept(path, &found, copies);
        assert_eq!(of("/home/a/x", &all), Kept::File(lives));
        assert_eq!(of("/home/a/x", &all[..5]), Kept::Folder("4".into()));
        assert_eq!(of("/home/a/x", &all[..1]), Kept::Nothing);
        assert_eq!(of("/home/a/z", &all), Kept::Nothing);
        let without_the_fourth: Vec<_> = all[..4].to_vec();
        let lives = versions("/home/a/x", &found, &without_the_fourth);
        assert!(!lives[0].is_deleted, "nothing says so");
    }
}
