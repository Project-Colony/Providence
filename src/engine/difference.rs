//! What changed between two copies: the files that came, those that went and
//! those whose content is another one.

use super::failure::Failure;
use super::messages::{DiffLine, Snapshot};
use super::put_back::is_in_work_folder;
use super::repository::{NodeKind, Repository, askable, is_own_settings, parent};
use super::restic::Cancel;
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Change {
    Added,
    Changed,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Altered {
    pub path: String,
    pub change: Change,
    /// A link passes for a file until [`Repository::measure_altered`].
    pub kind: NodeKind,
    /// In the copy that has it. The newer one for a file that changed.
    pub size: Option<u64>,
}

impl Altered {
    fn new(path: &str, change: Change, is_folder: bool) -> Self {
        Self {
            path: path.to_string(),
            change,
            kind: if is_folder {
                NodeKind::Folder
            } else {
                NodeKind::File
            },
            size: None,
        }
    }
}

/// The copy to compare one with: the last one before it that the same computer
/// made the same way.
pub fn previous<'a>(snapshots: &'a [Snapshot], number: &str) -> Option<&'a Snapshot> {
    let at = snapshots.iter().position(|one| one.id == number)?;
    let one = &snapshots[at];
    snapshots[..at]
        .iter()
        .rfind(|other| other.hostname == one.hostname && other.is_ours() == one.is_ours())
}

impl Repository {
    /// Everything that differs between two copies, folders included.
    pub fn difference(
        &self,
        before: &str,
        after: &str,
        cancel: &Cancel,
    ) -> Result<Vec<Altered>, Failure> {
        let mut altered = Vec::new();
        let mut replaced = Vec::new();
        self.diff(before, after, cancel, |line| {
            let DiffLine::Change { path, modifier } = line else {
                return;
            };
            let is_folder = path.len() > 1 && path.ends_with('/');
            let path = path.strip_suffix('/').filter(|_| is_folder).unwrap_or(path);
            // The settings of Providence are not a file of the user, and what waits to
            // be put back is one a second time.
            if is_own_settings(path) || is_in_work_folder(path) {
                return;
            }
            // Several letters when several things changed.
            if modifier.contains('T') {
                replaced.push(path.to_string());
            } else if modifier.contains('+') {
                altered.push(Altered::new(path, Change::Added, is_folder));
            } else if modifier.contains('-') {
                altered.push(Altered::new(path, Change::Removed, is_folder));
            } else if modifier.contains('M') {
                altered.push(Altered::new(path, Change::Changed, is_folder));
            }
        })?;
        if replaced.is_empty() {
            return Ok(altered);
        }

        // Something of another kind has the same name: a folder where there was a
        // file. restic then says nothing about what that folder holds.
        let mut both = Vec::new();
        for (snapshot, change) in [(before, Change::Removed), (after, Change::Added)] {
            let mut nodes: HashMap<String, bool> = HashMap::new();
            self.walk(snapshot, &replaced, cancel, |node| {
                nodes.insert(node.path, node.kind == NodeKind::Folder);
            })?;
            both.push((nodes, change));
        }
        for path in &replaced {
            // A link in the place of a file.
            if both
                .iter()
                .all(|(nodes, _)| nodes.get(path) == Some(&false))
            {
                both.iter_mut().for_each(|(nodes, _)| {
                    nodes.remove(path);
                });
                altered.push(Altered::new(path, Change::Changed, false));
            }
        }
        for (nodes, change) in both {
            let nodes = nodes.into_iter();
            altered.extend(nodes.map(|(path, folder)| Altered::new(&path, change, folder)));
        }
        Ok(altered)
    }

    /// Fills in what [`Self::difference`] does not say about the files that
    /// `snapshot` has: their size, and which ones are links.
    pub fn measure_altered(
        &self,
        snapshot: &str,
        altered: &mut [Altered],
        cancel: &Cancel,
    ) -> Result<(), Failure> {
        /// More folders than this, and it is faster to list all of them.
        const FOLDERS: usize = 200;
        let mut wanted: HashMap<String, &mut Altered> = altered
            .iter_mut()
            .filter(|one| one.kind != NodeKind::Folder)
            .map(|one| (one.path.clone(), one))
            .collect();
        if wanted.is_empty() {
            return Ok(());
        }
        let folders: BTreeSet<&str> = wanted.keys().filter_map(|path| parent(path)).collect();
        let is_plain = |folder: &&str| askable(folder) == *folder;
        let arguments: Vec<String> = if folders.len() <= FOLDERS && folders.iter().all(is_plain) {
            let folders = folders.into_iter().map(str::to_string);
            [snapshot.to_string()].into_iter().chain(folders).collect()
        } else {
            vec!["--recursive".into(), snapshot.into()]
        };
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        self.for_each_node(&arguments, cancel, |node| {
            if let Some(one) = wanted.get_mut(&node.path) {
                one.kind = node.kind;
                one.size = Some(node.size);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_compared_with_the_one_of_the_same_computer() {
        let one = |id: &str, host: &str, tag: &str| {
            let json = format!(
                r#"{{"id":"{id}","time":"2026-12-01T10:00:00Z","paths":[],"hostname":"{host}","tags":["{tag}"]}}"#
            );
            serde_json::from_str::<Snapshot>(&json).unwrap()
        };
        let all = [
            one("a", "desk", "providence"),
            one("b", "laptop", "providence"),
            one("c", "desk", "by-hand"),
            one("d", "desk", "providence"),
        ];
        let before = |id| previous(&all, id).map(|one| one.id.as_str());
        assert_eq!(before("d"), Some("a"));
        assert_eq!(
            [before("a"), before("b"), before("c"), before("x")],
            [None; 4]
        );
    }
}
