//! The monthly proof that files come back: a few of them, drawn at random, are
//! restored into a temporary folder and compared with those on this computer.

use super::disk;
use super::failure::Failure;
use super::files;
use super::history::RestoreTest;
use super::repository::{Node, NodeKind, Repository, path_on_disk};
use super::restic::Cancel;
use jiff::Timestamp;
use std::fs::{self, File, Metadata};
use std::io::{self, BufReader, Read};
use std::path::Path;

const FILES: usize = 20;
const BYTES: u64 = 200_000_000;

/// Restores the sample into `folder`, which is emptied before and after: the
/// files in it are not encrypted.
pub fn run(
    repository: &Repository,
    snapshot: &str,
    folder: &Path,
    cancel: &Cancel,
) -> Result<RestoreTest, Failure> {
    let room = folder.ancestors().find_map(disk::free_space);
    let sample = pick(repository, snapshot, room, cancel)?;
    if sample.is_empty() {
        return Ok(RestoreTest::default());
    }

    files::remove_tree(folder)?;
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    files::create_private_folder(folder)?;
    let result = compare(repository, snapshot, &sample, folder, cancel);
    files::remove_tree(folder)?;
    result
}

/// Up to [`FILES`] files, [`BYTES`] in all, each file as likely as another.
/// When all are larger, the smallest one, if it fits in half of `room`.
fn pick(
    repository: &Repository,
    snapshot: &str,
    room: Option<u64>,
    cancel: &Cancel,
) -> Result<Vec<Node>, Failure> {
    let mut drawn: Vec<Node> = Vec::new();
    let mut smallest: Option<Node> = None;
    let mut seen = 0;
    let mut no_luck = Ok(());

    // Reservoir sampling: the list may hold a million files.
    repository.walk(snapshot, &[], cancel, |node| {
        // restic replaces what is not UTF-8 in a name, so such a file cannot
        // be asked for.
        let named = !node.path.contains(char::REPLACEMENT_CHARACTER);
        if node.kind != NodeKind::File || !named || no_luck.is_err() {
            return;
        }
        if node.size > BYTES {
            if smallest.as_ref().is_none_or(|least| node.size < least.size) {
                smallest = Some(node);
            }
            return;
        }
        seen += 1;
        if drawn.len() < FILES {
            drawn.push(node);
            return;
        }
        match random_below(seen) {
            Ok(index) if index < FILES as u64 => drawn[index as usize] = node,
            Ok(_) => {}
            Err(error) => no_luck = Err(error),
        }
    })?;
    no_luck?;
    if drawn.is_empty() {
        let fits = |node: &Node| room.is_some_and(|room| node.size < room / 2);
        return Ok(smallest.filter(fits).into_iter().collect());
    }

    let mut total = 0;
    drawn.retain(|node| {
        let fits = total + node.size <= BYTES;
        if fits {
            total += node.size;
        }
        fits
    });
    Ok(drawn)
}

/// A number under `limit`. The bias of the remainder is about 1 in 10^13 for a
/// million files.
fn random_below(limit: u64) -> io::Result<u64> {
    getrandom::u64()
        .map(|number| number % limit)
        .map_err(io::Error::other)
}

fn compare(
    repository: &Repository,
    snapshot: &str,
    sample: &[Node],
    folder: &Path,
    cancel: &Cancel,
) -> Result<RestoreTest, Failure> {
    let items: Vec<_> = sample.iter().map(|node| node.path.clone()).collect();
    repository
        .restore(snapshot, "/", &items, folder, cancel, |_| {})?
        .check()?;

    let mut test = RestoreTest::default();
    let mut different = Vec::new();
    for node in sample {
        cancel.check()?;
        let restored = folder.join(node.path.trim_start_matches('/'));
        let Ok(metadata) = fs::metadata(&restored) else {
            return Err(Failure::Incomplete {
                expected: sample.len() as u64,
                found: test.files,
            });
        };
        test.files += 1;
        test.bytes += metadata.len();

        let original = path_on_disk(&node.path);
        let unchanged = |metadata: Metadata| {
            metadata.len() == node.size
                && metadata
                    .modified()
                    .is_ok_and(|time| Timestamp::try_from(time).ok() == node.modified)
                && changed(&metadata).is_none_or(|time| Some(time) == node.changed)
        };
        // Changed, moved or deleted since the copy: nothing to compare with.
        if !fs::metadata(&original).is_ok_and(unchanged) {
            continue;
        }
        match same_content(&original, &restored) {
            Ok(true) => test.compared += 1,
            // Changed while it was being read.
            _ if !fs::metadata(&original).is_ok_and(unchanged) => {}
            Ok(false) => different.push(node.path.clone()),
            Err(error) => tracing::warn!("cannot compare {}: {error}", original.display()),
        }
    }

    if different.is_empty() {
        Ok(test)
    } else {
        Err(Failure::Different { files: different })
    }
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
