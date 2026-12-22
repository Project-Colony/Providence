//! The monthly proof that files come back: a few of them, drawn at random, are
//! restored into a temporary folder and compared with those on this computer.

use super::disk;
use super::failure::Failure;
use super::files;
use super::history::{Different, RestoreTest};
use super::messages::Snapshot;
use super::repository::{Node, NodeKind, Repository, is_inside, is_own_settings, path_on_disk};
use super::restic::Cancel;
use jiff::Timestamp;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{self, BufReader, Read};
use std::path::Path;

const FILES: usize = 20;
const BYTES: u64 = 200_000_000;
/// How many come from the oldest copy, whose data has been on the disk longest.
const FROM_OLDEST: usize = 2;
/// The size that lets each chosen folder have its file.
const SHARE: u64 = BYTES / FILES as u64;

/// What a test is about.
pub struct Plan<'a> {
    /// The copy to test, the last one.
    pub snapshot: &'a str,
    /// The chosen folders in it. Each one that holds a file gives one.
    pub folders: Vec<&'a str>,
    /// What the last test found different, looked at again.
    pub different: Vec<Different>,
    /// The changes the user finds normal, and when they said so.
    pub accepted: &'a BTreeMap<String, Timestamp>,
    pub now: Timestamp,
}

/// Restores the sample into `folder`, which is emptied before and after: the
/// files in it are not encrypted.
pub fn run(
    repository: &Repository,
    plan: &Plan<'_>,
    folder: &Path,
    cancel: &Cancel,
) -> Result<RestoreTest, Failure> {
    let room = folder.ancestors().find_map(disk::free_space);
    let sample = pick(repository, plan, room, cancel)?;
    if sample.is_empty() {
        return Ok(RestoreTest::default());
    }

    files::remove_tree(folder)?;
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    files::create_private_folder(folder)?;
    // The cache of restic holds the folders of the copies. With it, a disk that
    // lost them would still pass.
    let from_disk = Repository {
        cache: None,
        ..repository.clone()
    };
    let result = compare(&from_disk, plan, &sample, folder, cancel);
    files::remove_tree(folder)?;
    result
}

/// The files taken from one copy.
struct Drawn {
    snapshot: String,
    made: Timestamp,
    is_oldest: bool,
    files: Vec<Node>,
}

/// Up to [`FILES`] files, [`BYTES`] in all: those that differed the last time,
/// one from each chosen folder, two from the oldest copy, and then any. When all
/// are larger, the smallest one, if it fits in half of `room`.
fn pick(
    repository: &Repository,
    plan: &Plan<'_>,
    room: Option<u64>,
    cancel: &Cancel,
) -> Result<Vec<Drawn>, Failure> {
    let snapshots = repository.snapshots(cancel)?;
    let last = snapshots.iter().find(|one| one.is(plan.snapshot));
    let last_id = last.map_or(plan.snapshot, |one| one.id.as_str());
    let mut budget = Budget::new(FILES.max(plan.folders.len() + FROM_OLDEST));
    let mut sample: Vec<Drawn> = Vec::new();

    for (snapshot, paths) in by_copy(plan) {
        // Its copy may have been removed since.
        let Some(copy) = snapshots.iter().find(|one| one.is(&snapshot)) else {
            continue;
        };
        let mut files = Vec::new();
        repository.walk(&copy.id, &paths, cancel, |node| {
            if is_a_candidate(&node) && node.size <= BYTES {
                files.push(node);
            }
        })?;
        sample.push(Drawn {
            snapshot: copy.id.clone(),
            made: copy.time,
            is_oldest: false,
            files: budget.take(&copy.id, files),
        });
    }

    let mut any = Urn::new(FILES);
    let mut of_folders: Vec<Share> = plan.folders.iter().map(|_| Share::new(1)).collect();
    let mut smallest: Option<Node> = None;
    let mut luck = Ok(());
    // The list may hold a million files, so nothing more than the draw is kept.
    repository.walk(last_id, &[], cancel, |node| {
        if !is_a_candidate(&node) || luck.is_err() {
            return;
        }
        if node.size > BYTES {
            if smallest.as_ref().is_none_or(|least| node.size < least.size) {
                smallest = Some(node);
            }
            return;
        }
        for (folder, share) in plan.folders.iter().zip(&mut of_folders) {
            if luck.is_ok() && is_inside(&node.path, folder) {
                luck = share.offer(&node);
            }
        }
        if luck.is_ok() {
            luck = any.offer(node);
        }
    })?;
    luck?;

    let oldest = match last.and_then(|last| oldest(&snapshots, last)) {
        Some(snapshot) => {
            let mut share = Share::new(FROM_OLDEST);
            let mut luck = Ok(());
            repository.walk(&snapshot.id, &[], cancel, |node| {
                if is_a_candidate(&node) && node.size <= BYTES && luck.is_ok() {
                    luck = share.offer(&node);
                }
            })?;
            luck?;
            Some((snapshot, share))
        }
        None => None,
    };

    let shares = of_folders.into_iter().flat_map(Share::files).collect();
    let mut files = budget.take(last_id, shares);
    if let Some((snapshot, share)) = oldest {
        sample.push(Drawn {
            snapshot: snapshot.id.clone(),
            made: snapshot.time,
            is_oldest: true,
            files: budget.take(&snapshot.id, share.files()),
        });
    }
    files.extend(budget.take(last_id, any.drawn));
    if files.is_empty() {
        let fits = |node: &Node| room.is_some_and(|room| node.size < room / 2);
        files.extend(smallest.filter(fits));
    }
    sample.push(Drawn {
        snapshot: last_id.to_string(),
        made: last.map_or(plan.now, |one| one.time),
        is_oldest: false,
        files,
    });
    sample.retain(|one| !one.files.is_empty());
    Ok(sample)
}

/// restic replaces what is not UTF-8 in a name, so such a file cannot be asked
/// for. The settings of Providence are not a file of the user.
fn is_a_candidate(node: &Node) -> bool {
    node.kind == NodeKind::File
        && !node.path.contains(char::REPLACEMENT_CHARACTER)
        && !is_own_settings(&node.path)
}

/// What differed the last time and is still a question, by copy.
fn by_copy(plan: &Plan<'_>) -> BTreeMap<String, Vec<String>> {
    let mut copies: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for one in &plan.different {
        if !one.is_accepted(plan.accepted) {
            let paths = copies.entry(one.snapshot.clone()).or_default();
            paths.push(one.path.clone());
        }
    }
    copies
}

/// The oldest copy Providence made on the computer that made the last one.
fn oldest<'a>(snapshots: &'a [Snapshot], last: &Snapshot) -> Option<&'a Snapshot> {
    snapshots
        .iter()
        .find(|one| one.hostname == last.hostname && one.is_ours())
        .filter(|one| one.id != last.id)
}

/// The files and the bytes a test may still take.
struct Budget {
    files: usize,
    bytes: u64,
    /// Each file once from each copy.
    taken: HashSet<(String, String)>,
}

impl Budget {
    fn new(files: usize) -> Self {
        Self {
            files,
            bytes: BYTES,
            taken: HashSet::new(),
        }
    }

    /// Those of `nodes` that still fit.
    fn take(&mut self, snapshot: &str, nodes: Vec<Node>) -> Vec<Node> {
        let mut kept = Vec::new();
        for node in nodes {
            let name = (snapshot.to_string(), node.path.clone());
            if self.files > 0 && node.size <= self.bytes && self.taken.insert(name) {
                self.files -= 1;
                self.bytes -= node.size;
                kept.push(node);
            }
        }
        kept
    }
}

/// A draw where each file offered is as likely as another, however many come.
struct Urn {
    size: usize,
    offered: u64,
    drawn: Vec<Node>,
}

impl Urn {
    fn new(size: usize) -> Self {
        Self {
            size,
            offered: 0,
            drawn: Vec::new(),
        }
    }

    fn offer(&mut self, node: Node) -> io::Result<()> {
        self.offered += 1;
        if self.drawn.len() < self.size {
            self.drawn.push(node);
            return Ok(());
        }
        let index = random_below(self.offered)?;
        if let Some(place) = usize::try_from(index)
            .ok()
            .and_then(|index| self.drawn.get_mut(index))
        {
            *place = node;
        }
        Ok(())
    }
}

/// A draw of small files, so that every folder has its turn, and the smallest
/// one where all are large.
struct Share {
    small: Urn,
    smallest: Option<Node>,
}

impl Share {
    fn new(size: usize) -> Self {
        Self {
            small: Urn::new(size),
            smallest: None,
        }
    }

    fn offer(&mut self, node: &Node) -> io::Result<()> {
        if node.size <= SHARE {
            return self.small.offer(node.clone());
        }
        let is_less = |least: &Node| node.size < least.size;
        if self.smallest.as_ref().is_none_or(is_less) {
            self.smallest = Some(node.clone());
        }
        Ok(())
    }

    fn files(self) -> Vec<Node> {
        if self.small.drawn.is_empty() {
            self.smallest.into_iter().collect()
        } else {
            self.small.drawn
        }
    }
}

/// A number under `limit`. The bias of the remainder is about 1 in 10^13 for a
/// million files.
fn random_below(limit: u64) -> io::Result<u64> {
    getrandom::u64()
        .map(|number| number % limit)
        .map_err(io::Error::other)
}

/// restic checks each file it writes against the copy. What is left to compare
/// is the file on this computer.
fn compare(
    repository: &Repository,
    plan: &Plan<'_>,
    sample: &[Drawn],
    folder: &Path,
    cancel: &Cancel,
) -> Result<RestoreTest, Failure> {
    let expected: usize = sample.iter().map(|one| one.files.len()).sum();
    let mut test = RestoreTest::default();
    for (number, drawn) in sample.iter().enumerate() {
        let folder = folder.join(number.to_string());
        fs::create_dir(&folder)?;
        let items: Vec<_> = drawn.files.iter().map(|node| node.path.clone()).collect();
        repository
            .restore(&drawn.snapshot, "/", &items, &folder, cancel, |_| {})?
            .check()?;

        for node in &drawn.files {
            cancel.check()?;
            let restored = folder.join(node.path.trim_start_matches('/'));
            let Ok(metadata) = fs::metadata(&restored) else {
                return Err(Failure::Incomplete {
                    expected: expected as u64,
                    found: test.files,
                });
            };
            test.files += 1;
            test.bytes += metadata.len();
            test.from_oldest += u64::from(drawn.is_oldest);

            // The user knows that this file left its old content behind.
            let known = plan.accepted.get(&node.path);
            if known.is_some_and(|at| drawn.made <= *at) {
                continue;
            }
            match is_same(node, &restored) {
                Some(true) => test.compared += 1,
                Some(false) if test.different.iter().all(|one| one.path != node.path) => {
                    test.different.push(Different {
                        path: node.path.clone(),
                        snapshot: drawn.snapshot.clone(),
                        since: first_seen(plan, &node.path),
                    });
                }
                _ => {}
            }
        }
    }
    Ok(test)
}

fn first_seen(plan: &Plan<'_>, path: &str) -> Timestamp {
    plan.different
        .iter()
        .find(|one| one.path == path && !one.is_accepted(plan.accepted))
        .map_or(plan.now, |one| one.since)
}

/// Is the file on this computer the one that came back? `None` when there is
/// nothing to compare with: it changed, moved or was deleted since the copy.
fn is_same(node: &Node, restored: &Path) -> Option<bool> {
    let original = path_on_disk(&node.path);
    let unchanged = || fs::metadata(&original).is_ok_and(|now| is_unchanged(node, &now));
    if !unchanged() {
        return None;
    }
    match same_content(&original, restored) {
        // Changed while it was being read.
        Ok(false) if !unchanged() => None,
        Ok(same) => Some(same),
        Err(error) => {
            tracing::warn!("cannot compare {}: {error}", original.display());
            None
        }
    }
}

/// Do the size and both dates say that nothing happened since the copy?
fn is_unchanged(node: &Node, now: &Metadata) -> bool {
    now.len() == node.size
        && now
            .modified()
            .is_ok_and(|time| Timestamp::try_from(time).ok() == node.modified)
        && changed(now).is_none_or(|time| Some(time) == node.changed)
}

/// Some files keep their size and their date when they change, such as the
/// container of an encrypted disk. This date moves all the same.
#[cfg(unix)]
fn changed(metadata: &Metadata) -> Option<Timestamp> {
    use std::os::unix::fs::MetadataExt;
    let nanoseconds = i32::try_from(metadata.ctime_nsec()).ok()?;
    Timestamp::new(metadata.ctime(), nanoseconds).ok()
}

#[cfg(not(unix))]
fn changed(_metadata: &Metadata) -> Option<Timestamp> {
    None
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let mut a = BufReader::new(File::open(a)?).bytes();
    let mut b = BufReader::new(File::open(b)?).bytes();
    loop {
        match (a.next().transpose()?, b.next().transpose()?) {
            (None, None) => return Ok(true),
            (left, right) if left != right => return Ok(false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64) -> Node {
        Node {
            path: path.into(),
            kind: NodeKind::File,
            size,
            modified: None,
            changed: None,
        }
    }

    /// Each file drawn once out of a hundred would be the first ones only with
    /// a careless draw.
    #[test]
    fn any_file_can_be_drawn() {
        let mut drawn = HashSet::new();
        for _ in 0..300 {
            let mut urn = Urn::new(2);
            for number in 0..10 {
                urn.offer(file(&format!("/{number}"), 1)).unwrap();
            }
            assert_eq!(urn.drawn.len(), 2);
            drawn.extend(urn.drawn.into_iter().map(|node| node.path));
        }
        assert_eq!(drawn.len(), 10);
    }

    #[test]
    fn a_folder_of_large_files_gives_its_smallest() {
        let mut share = Share::new(1);
        for (path, size) in [("/film", 90_000_000), ("/clip", 30_000_000)] {
            share.offer(&file(path, size)).unwrap();
        }
        assert_eq!(share.files()[0].path, "/clip");
    }

    #[test]
    fn the_budget_counts_files_and_bytes_and_takes_each_once() {
        let mut budget = Budget::new(3);
        let first = budget.take("s", vec![file("/a", BYTES - 10), file("/b", 20)]);
        assert_eq!(first.len(), 1);
        let again = vec![file("/a", 1), file("/c", 5), file("/d", 5), file("/e", 0)];
        let second = budget.take("s", again);
        let paths: Vec<_> = second.iter().map(|node| node.path.as_str()).collect();
        assert_eq!(paths, ["/c", "/d"]);
    }

    #[test]
    fn the_oldest_copy_is_one_of_ours_from_this_computer() {
        let snapshots: Vec<Snapshot> = serde_json::from_str(
            r#"[{"id":"hand","hostname":"a","time":"2026-01-01T00:00:00Z","paths":[]},
                {"id":"far","hostname":"b","tags":["providence"],"time":"2026-01-02T00:00:00Z","paths":[]},
                {"id":"one","hostname":"a","tags":["providence"],"time":"2026-01-03T00:00:00Z","paths":[]},
                {"id":"two","hostname":"a","tags":["providence"],"time":"2026-01-04T00:00:00Z","paths":[]}]"#,
        )
        .unwrap();
        assert_eq!(oldest(&snapshots, &snapshots[3]).unwrap().id, "one");
        assert_eq!(oldest(&snapshots, &snapshots[2]), None, "the only one");
    }

    /// No program can leave these three as they were and change the content.
    /// A disk that rots does, and the copy then has the good one.
    #[cfg(unix)]
    #[test]
    fn another_content_behind_the_same_dates_is_seen() {
        let root = tempfile::tempdir().unwrap();
        let (here, back) = (root.path().join("here"), root.path().join("back"));
        fs::write(&here, "rotten").unwrap();
        fs::write(&back, "gooood").unwrap();
        let now = fs::metadata(&here).unwrap();
        let mut node = Node {
            path: here.display().to_string(),
            kind: NodeKind::File,
            size: 6,
            modified: Timestamp::try_from(now.modified().unwrap()).ok(),
            changed: changed(&now),
        };
        assert_eq!(is_same(&node, &back), Some(false));
        fs::write(&back, "rotten").unwrap();
        assert_eq!(is_same(&node, &back), Some(true));

        node.changed = Some(Timestamp::UNIX_EPOCH);
        assert_eq!(is_same(&node, &back), None, "a program changed it");
    }
}
