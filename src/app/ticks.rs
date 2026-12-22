//! What the user ticked to take back: files and folders of one copy, wherever
//! they are in it.

use crate::engine::repository::{Node, NodeKind, is_inside};
use std::collections::BTreeMap;

/// Never a path and one of its parents together: ticking a folder takes
/// everything inside.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ticks(BTreeMap<String, NodeKind>);

/// How a path relates to what is ticked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Off,
    On,
    /// This many things inside it are ticked.
    Partly(usize),
}

impl Ticks {
    pub fn of(&self, path: &str) -> Tick {
        if self.holder(path).is_some() {
            return Tick::On;
        }
        match self.0.keys().filter(|one| is_inside(one, path)).count() {
            0 => Tick::Off,
            count => Tick::Partly(count),
        }
    }

    /// Ticks or unticks a path. Unticking something inside a ticked folder
    /// ticks its neighbours instead of the folder; `inside` gives what a folder
    /// holds, which is known since the user walked through it.
    pub fn toggle<'a>(
        &mut self,
        path: &str,
        kind: NodeKind,
        inside: impl Fn(&str) -> Option<&'a [Node]>,
    ) {
        let Some(holder) = self.holder(path).map(str::to_string) else {
            self.0.retain(|one, _| !is_inside(one, path));
            self.0.insert(path.to_string(), kind);
            return;
        };

        let mut neighbours = Vec::new();
        let mut folder = holder.as_str();
        while folder != path {
            let Some(nodes) = inside(folder) else {
                return;
            };
            let Some(next) = nodes.iter().find(|node| is_inside(path, &node.path)) else {
                return;
            };
            neighbours.extend(nodes.iter().filter(|node| node.path != next.path));
            folder = &next.path;
        }
        self.0.remove(&holder);
        self.0
            .extend(neighbours.iter().map(|node| (node.path.clone(), node.kind)));
    }

    /// How a group of folders relates to what is ticked, such as the saves of all
    /// the games.
    pub fn of_all<'a>(&self, paths: impl Iterator<Item = &'a str> + Clone) -> Tick {
        let count = |tick| paths.clone().filter(|path| self.of(path) == tick).count();
        let all = paths.clone().count();
        let ticked = count(Tick::On);
        let partly = all - ticked - count(Tick::Off);
        match ticked + partly {
            0 => Tick::Off,
            _ if ticked == all => Tick::On,
            some => Tick::Partly(some),
        }
    }

    /// Ticks a whole group, or unticks it when all of it was.
    pub fn toggle_all<'a>(&mut self, paths: impl Iterator<Item = &'a str> + Clone) {
        let was_on = self.of_all(paths.clone()) == Tick::On;
        for path in paths {
            self.0.retain(|one, _| !is_inside(one, path));
            if !was_on {
                self.0.insert(path.to_string(), NodeKind::Folder);
            }
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// What is ticked, all of one kind or not.
    pub fn kind(&self) -> Option<NodeKind> {
        let mut kinds = self.0.values();
        let first = *kinds.next()?;
        kinds.all(|kind| *kind == first).then_some(first)
    }

    pub fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    /// Keeps the ticks for which `keep` holds. `true` when some are lost.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) -> bool {
        let before = self.0.len();
        self.0.retain(|path, _| keep(path));
        self.0.len() < before
    }

    /// The ticked path that covers this one.
    fn holder(&self, path: &str) -> Option<&str> {
        self.0
            .keys()
            .find(|one| is_inside(path, one))
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(path: &str, kind: NodeKind) -> Node {
        Node {
            path: path.into(),
            kind,
            size: 1,
            modified: None,
            changed: None,
        }
    }

    #[test]
    fn unticking_inside_a_folder_keeps_its_neighbours() {
        let top = [
            node("/a/b", NodeKind::Folder),
            node("/a/c", NodeKind::Folder),
        ];
        let deep = [
            node("/a/b/1", NodeKind::File),
            node("/a/b/2", NodeKind::File),
        ];
        let inside = |path: &str| match path {
            "/a" => Some(&top[..]),
            "/a/b" => Some(&deep[..]),
            _ => None,
        };
        let mut ticks = Ticks::default();

        ticks.toggle("/a/b/1", NodeKind::File, inside);
        assert_eq!(ticks.of("/a"), Tick::Partly(1));
        ticks.toggle("/a", NodeKind::Folder, inside);
        assert_eq!(ticks.paths(), ["/a"], "the folder covers the file");
        assert_eq!(ticks.of("/a/b/2"), Tick::On);

        ticks.toggle("/a/b/2", NodeKind::File, inside);
        assert_eq!(ticks.paths(), ["/a/b/1", "/a/c"]);
        assert_eq!(ticks.kind(), None);
        assert_eq!(ticks.of("/a/b/2"), Tick::Off);
        assert_eq!(ticks.of("/ab"), Tick::Off);

        ticks.toggle("/a/c", NodeKind::Folder, inside);
        assert_eq!(ticks.paths(), ["/a/b/1"]);
        assert_eq!(ticks.kind(), Some(NodeKind::File));
    }

    #[test]
    fn a_group_is_ticked_whole() {
        let mut ticks = Ticks::default();
        let games = ["/g/1", "/g/2"];
        let all = || games.into_iter();
        assert_eq!(ticks.of_all(all()), Tick::Off);
        ticks.toggle("/g/1/save", NodeKind::File, |_| None);
        assert_eq!(ticks.of_all(all()), Tick::Partly(1));
        ticks.toggle_all(all());
        assert_eq!(ticks.paths(), games);
        assert_eq!(ticks.of_all(all()), Tick::On);
        ticks.toggle_all(all());
        assert!(ticks.is_empty());
    }

    #[test]
    fn a_folder_that_was_never_opened_stays_whole() {
        let mut ticks = Ticks::default();
        ticks.toggle("/a", NodeKind::Folder, |_| None);
        ticks.toggle("/a/b", NodeKind::File, |_| None);
        assert_eq!(ticks.paths(), ["/a"]);
    }
}
