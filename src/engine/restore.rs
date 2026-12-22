//! Taking files back from a copy, into a new folder.
//!
//! Nothing is ever written over an existing file. The files arrive in a folder
//! whose name says it is not finished, are read again and compared with the
//! copy, and the folder gets its final name last.

use super::disk;
use super::failure::Failure;
use super::files;
use super::progress::Amount;
use super::repository::{Node, NodeKind, Repository, askable, is_inside, parent};
use super::restic::Cancel;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// What to take back, and where to put it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub snapshot: String,
    /// Paths inside the copy, as [`Node::path`] gives them.
    pub items: Vec<String>,
    /// The folder that will hold the new one.
    pub into: PathBuf,
    /// The name of the new folder. A number is added when it is taken.
    pub name: String,
    /// Follows the name until the end, such as `(being restored)`.
    pub unfinished: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    pub folder: PathBuf,
    pub files: u64,
    pub bytes: u64,
}

/// A restore that did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfinished {
    pub failure: Failure,
    /// What did come back, still under its unfinished name. Not after a
    /// cancellation, which removes it.
    pub kept: Option<PathBuf>,
    /// The files that could not be restored, as far as restic named them.
    pub files: Vec<String>,
}

impl From<Failure> for Unfinished {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            kept: None,
            files: Vec::new(),
        }
    }
}

/// How much `items` hold, with everything inside them. Fails when one of them
/// is not in the copy: what was asked for must not come back as nothing.
pub fn measure(
    repository: &Repository,
    snapshot: &str,
    items: &[String],
    cancel: &Cancel,
) -> Result<(u64, u64), Failure> {
    let (mut files, mut bytes) = (0, 0);
    let mut found = HashSet::new();
    repository.walk(snapshot, items, cancel, |node: Node| {
        if node.kind == NodeKind::File {
            files += 1;
            bytes += node.size;
        }
        if items.contains(&node.path) {
            found.insert(node.path);
        }
    })?;
    if found.len() < items.len() {
        return Err(Failure::Incomplete {
            expected: items.len() as u64,
            found: found.len() as u64,
        });
    }
    Ok((files, bytes))
}

pub fn restore(
    repository: &Repository,
    order: &Order,
    cancel: &Cancel,
    on_progress: impl FnMut(Amount),
) -> Result<Restored, Unfinished> {
    let (files, bytes) = measure(repository, &order.snapshot, &order.items, cancel)?;
    if disk::free_space(&order.into).is_some_and(|free| free < bytes) {
        return Err(Failure::DiskFull.into());
    }

    let unfinished = create_folder(&order.into, &format!("{} {}", order.name, order.unfinished))
        .map_err(Failure::from)?;
    let ending = repository.restore(
        &order.snapshot,
        common_folder(&order.items),
        &order.items,
        &unfinished,
        cancel,
        on_progress,
    );

    let (failure, files_failed) = match ending {
        Ok(ending) if ending.code == Some(0) => match count(&unfinished) {
            Ok(found) if found == (files, bytes) => {
                let folder = finish(&unfinished, &order.into, &order.name);
                return folder
                    .map(|folder| Restored {
                        folder,
                        files,
                        bytes,
                    })
                    .map_err(|error| Unfinished {
                        failure: error.into(),
                        kept: Some(unfinished.clone()),
                        files: Vec::new(),
                    });
            }
            Ok((found, _)) => (
                Failure::Incomplete {
                    expected: files,
                    found,
                },
                Vec::new(),
            ),
            Err(error) => (error.into(), Vec::new()),
        },
        Ok(ending) => {
            let files = ending.errors.files.iter().map(|one| one.path.clone());
            (ending.failure(), files.collect())
        }
        Err(failure) => (failure, Vec::new()),
    };

    // An empty folder is worth nothing to anyone, and a cancelled restore is
    // not wanted. The folder was created above: it holds restored files only.
    let empty = fs::read_dir(&unfinished).is_ok_and(|mut entries| entries.next().is_none());
    let removed = (failure == Failure::Stopped || empty)
        && files::remove_tree(&unfinished)
            .inspect_err(|error| tracing::warn!("cannot remove {}: {error}", unfinished.display()))
            .is_ok();
    Err(Unfinished {
        failure,
        kept: (!removed).then_some(unfinished),
        files: files_failed,
    })
}

/// The deepest folder that holds every item. The new folder then starts with
/// the items themselves and not with `home/ada/Documents`.
fn common_folder(items: &[String]) -> &str {
    let mut folder = items.first().and_then(|item| parent(item)).unwrap_or("/");
    while !items
        .iter()
        .all(|item| is_inside(item, folder) && item != folder)
    {
        folder = parent(folder).unwrap_or("/");
        if folder == "/" {
            break;
        }
    }
    askable(folder)
}

/// Creates `name` in `into`, or `name 2`, `name 3`... when it exists. Closed to
/// other users, like the home folder the files may come from.
fn create_folder(into: &Path, name: &str) -> io::Result<PathBuf> {
    first_free(into, name, files::create_private_folder)
}

/// Gives the folder its final name, once its files are on the disk: after a
/// power cut, a finished name must not cover empty files.
fn finish(unfinished: &Path, into: &Path, name: &str) -> io::Result<PathBuf> {
    flush(unfinished)?;
    let folder = first_free(into, name, |path| rename_new(unfinished, path))?;
    if cfg!(unix) {
        File::open(into)?.sync_all()?;
    }
    Ok(folder)
}

fn first_free(
    into: &Path,
    name: &str,
    take: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let mut number = 1;
    loop {
        let path = match number {
            1 => into.join(name),
            _ => into.join(format!("{name} {number}")),
        };
        match take(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && number < 1000 => {
                number += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Renames a folder, only if nothing has the new name.
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;
        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            // Some file systems do not know this flag.
            Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {}
            Err(error) => return Err(error.into()),
        }
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// Waits until everything written to the disk of `folder` is really there.
#[cfg(target_os = "linux")]
fn flush(folder: &Path) -> io::Result<()> {
    Ok(rustix::fs::syncfs(File::open(folder)?)?)
}

/// No call does this for one disk elsewhere. The files were read back and
/// compared, which a power cut in the next seconds can still undo.
#[cfg(not(target_os = "linux"))]
fn flush(_folder: &Path) -> io::Result<()> {
    Ok(())
}

/// The files of a folder and their size, links left aside.
fn count(folder: &Path) -> io::Result<(u64, u64)> {
    let (mut files, mut bytes) = (0, 0);
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                folders.push(entry.path());
            } else if metadata.is_file() {
                files += 1;
                bytes += metadata.len();
            }
        }
    }
    Ok((files, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_folder_starts_at_the_items() {
        let common = |items: &[&str]| {
            let items: Vec<_> = items.iter().map(|item| item.to_string()).collect();
            common_folder(&items).to_string()
        };

        assert_eq!(common(&["/home/ada/Docs"]), "/home/ada");
        assert_eq!(
            common(&["/home/ada/Docs", "/home/ada/Pictures/a.png"]),
            "/home/ada"
        );
        assert_eq!(common(&["/home/ada/Docs", "/mnt/disk/x"]), "/");
        assert_eq!(common(&["/home/ada", "/home/ada/Docs"]), "/home");
        assert_eq!(common(&["/home"]), "/");
        assert_eq!(common(&["/home/ab/x", "/home/a/y"]), "/home");
        assert_eq!(common(&["/home/b\u{fffd}/x"]), "/home");
    }

    #[test]
    fn an_existing_name_is_never_taken() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::create_dir(root.join("Files")).unwrap();
        fs::write(root.join("Files 2"), "mine").unwrap();
        let unfinished = create_folder(root, "Files (being restored)").unwrap();
        fs::write(unfinished.join("a"), "restored").unwrap();

        let folder = finish(&unfinished, root, "Files").unwrap();

        assert_eq!(folder, root.join("Files 3"));
        assert_eq!(fs::read_to_string(folder.join("a")).unwrap(), "restored");
        assert_eq!(fs::read_to_string(root.join("Files 2")).unwrap(), "mine");
        assert_eq!(fs::read_dir(root.join("Files")).unwrap().count(), 0);
        assert!(!unfinished.exists());
    }
}
