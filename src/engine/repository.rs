//! One restic repository: what Providence asks of it, as plain functions.
//!
//! Nothing here deletes a copy, repairs a repository or creates one during a
//! scheduled pass.

use super::exclusion::{escape, literal};
use super::failure::Failure;
use super::history::{Copy, FolderCount};
use super::messages::{BackupLine, Config, ListLine, RestoreLine, Snapshot};
use super::password::Password;
use super::progress::Amount;
use super::restic::{Cancel, Ending, Restic};
use super::settings::Settings;
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The weekly read check covers one part in this many, so all of it is read
/// again in six months.
pub const PARTS: u8 = 26;

/// Marks the copies Providence made, next to any the user makes by hand.
const TAG: &str = "providence";

#[derive(Debug, Clone)]
pub struct Repository {
    pub restic: Restic,
    pub address: PathBuf,
    pub password: Password,
    /// The cache folder of restic.
    pub cache: PathBuf,
}

/// A file, a folder or something else inside a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// As restic writes it: `/` between folders, `/C/Users` on Windows.
    pub path: String,
    pub kind: NodeKind,
    pub size: u64,
    pub modified: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Folder,
    File,
    /// A symbolic link, a socket, a device.
    Other,
}

/// Is there a repository at this address? Looks at the folder only: an empty
/// mount point says no, and restic is never started on it.
pub fn is_present(address: &Path) -> bool {
    address.join("config").is_file() && address.join("keys").is_dir()
}

impl Repository {
    /// Creates the repository.
    pub fn create(&self, cancel: &Cancel) -> Result<(), Failure> {
        self.run(["init"], cancel, |_| {})?.check()
    }

    /// The number restic gave the repository when it was created. It never
    /// changes and no other repository has it. Checks the password on the way.
    pub fn id(&self, cancel: &Cancel) -> Result<String, Failure> {
        let config: Config = self.document(&["cat", "config"], cancel)?;
        Ok(config.id)
    }

    /// Copies the folders of `settings` that exist. Files that could not be
    /// read are part of the report, not a failure.
    pub fn copy(
        &self,
        settings: &Settings,
        cancel: &Cancel,
        mut on_progress: impl FnMut(Amount),
    ) -> Result<Copy, Failure> {
        let (present, missing): (Vec<_>, Vec<_>) =
            settings.folders.iter().partition(|folder| folder.is_dir());
        if present.is_empty() {
            return Err(Failure::NothingToCopy);
        }
        let present: Vec<_> = present.into_iter().map(|folder| resolve(folder)).collect();

        // Without this, a change in the list of folders makes restic compare
        // with nothing and read every file again.
        let mut arguments: Vec<OsString> = ["backup", "--tag", TAG, "--group-by", "host,tags"]
            .map(OsString::from)
            .into();
        if settings.skip_caches {
            arguments.push("--exclude-caches".into());
        }
        // The copies themselves are never copied, wherever they are.
        let own = settings
            .destinations
            .iter()
            .filter_map(|destination| destination.path.to_str())
            .map(literal);
        let chosen = settings.exclusions.iter().map(|rule| rule.pattern());
        for pattern in own.chain(chosen) {
            arguments.push("--exclude".into());
            arguments.push(pattern.into());
        }
        arguments.push("--".into());
        arguments.extend(present.iter().map(OsString::from));

        let mut summary = None;
        let ending = self.run_unlocking(&arguments, cancel, |line| {
            match serde_json::from_str(line) {
                Ok(BackupLine::Status {
                    percent_done,
                    total_files,
                    files_done,
                    total_bytes,
                    bytes_done,
                    seconds_remaining,
                }) => on_progress(Amount {
                    part: percent_done,
                    files: files_done,
                    files_total: total_files,
                    bytes: bytes_done,
                    bytes_total: total_bytes,
                    seconds_left: seconds_remaining,
                }),
                Ok(line @ BackupLine::Summary { .. }) => summary = Some(line),
                Ok(BackupLine::Other) | Err(_) => {}
            }
        })?;

        // 3: the copy is made, without the files listed among the errors.
        if !matches!(ending.code, Some(0 | 3)) {
            return Err(ending.failure());
        }
        let Some(BackupLine::Summary {
            files_new,
            files_changed,
            data_added,
            total_files_processed,
            total_bytes_processed,
            snapshot_id,
        }) = summary
        else {
            // A success without its summary was cut short or misunderstood.
            return Err(ending.failure());
        };

        let paths: Vec<_> = present.iter().map(|folder| path_in_copy(folder)).collect();
        let folders = self
            .count(&snapshot_id, &paths, cancel)
            .unwrap_or_else(|failure| {
                // The copy is made. Only the numbers next to it are missing.
                tracing::warn!("cannot count the copied files: {failure:?}");
                Vec::new()
            });

        Ok(Copy {
            snapshot: snapshot_id,
            files: total_files_processed,
            bytes: total_bytes_processed,
            changed_files: files_new + files_changed,
            added_bytes: data_added,
            // A folder that does not exist gives code 3 too, and is reported
            // on its own line below.
            unread_count: ending.errors.file_count,
            unread: ending.errors.files,
            missing: missing
                .iter()
                .map(|folder| folder.display().to_string())
                .collect(),
            folders,
            drops: Vec::new(),
        })
    }

    /// Every copy in the repository, the oldest first.
    pub fn snapshots(&self, cancel: &Cancel) -> Result<Vec<Snapshot>, Failure> {
        let mut snapshots: Vec<Snapshot> = self.document(&["snapshots"], cancel)?;
        snapshots.sort_by_key(|snapshot| snapshot.time);
        Ok(snapshots)
    }

    /// What `folder` holds in a copy, folders first, then by name.
    pub fn list(
        &self,
        snapshot: &str,
        folder: &str,
        cancel: &Cancel,
    ) -> Result<Vec<Node>, Failure> {
        let mut nodes = Vec::new();
        self.for_each_node(&[snapshot, folder], cancel, |node| {
            // restic lists the folder itself, and its parents, too.
            if parent(&node.path) == Some(folder) {
                nodes.push(node);
            }
        })?;
        nodes.sort_by_cached_key(|node| (node.kind != NodeKind::Folder, node.path.to_lowercase()));
        Ok(nodes)
    }

    /// Hands `items` and everything inside them to `on_node`, or the whole copy
    /// when there is no item.
    pub fn walk(
        &self,
        snapshot: &str,
        items: &[String],
        cancel: &Cancel,
        on_node: impl FnMut(Node),
    ) -> Result<(), Failure> {
        let mut arguments = vec!["--recursive", snapshot];
        arguments.extend(items.iter().map(String::as_str));
        self.for_each_node(&arguments, cancel, on_node)
    }

    /// How many files, and how many bytes, a copy holds in each of `folders`.
    pub fn count(
        &self,
        snapshot: &str,
        folders: &[String],
        cancel: &Cancel,
    ) -> Result<Vec<FolderCount>, Failure> {
        let mut counts: Vec<_> = folders
            .iter()
            .map(|path| FolderCount {
                path: path.clone(),
                files: 0,
                bytes: 0,
            })
            .collect();
        self.walk(snapshot, folders, cancel, |node| {
            if node.kind == NodeKind::File {
                for count in &mut counts {
                    if is_inside(&node.path, &count.path) {
                        count.files += 1;
                        count.bytes += node.size;
                    }
                }
            }
        })?;
        Ok(counts)
    }

    /// Restores `items`, all inside `root`, into `target`, then reads every
    /// restored file again and compares it with the copy. The [`Ending`] names
    /// the files that failed.
    pub fn restore(
        &self,
        snapshot: &str,
        root: &str,
        items: &[String],
        target: &Path,
        cancel: &Cancel,
        mut on_progress: impl FnMut(Amount),
    ) -> Result<Ending, Failure> {
        let source = match root {
            "/" => snapshot.to_string(),
            _ => format!("{snapshot}:{root}"),
        };
        let mut arguments: Vec<OsString> =
            ["--no-lock", "restore", &source, "--verify", "--target"]
                .map(OsString::from)
                .into();
        arguments.push(target.into());
        for item in items {
            let inside = item
                .strip_prefix(root.trim_end_matches('/'))
                .unwrap_or(item);
            arguments.push("--include".into());
            arguments.push(pattern_in_copy(inside).into());
        }

        self.run(&arguments, cancel, |line| {
            if let Ok(RestoreLine::Status {
                percent_done,
                total_files,
                files_restored,
                total_bytes,
                bytes_restored,
                seconds_remaining,
            }) = serde_json::from_str(line)
            {
                on_progress(Amount {
                    part: percent_done,
                    files: files_restored,
                    files_total: total_files,
                    bytes: bytes_restored,
                    bytes_total: total_bytes,
                    seconds_left: seconds_remaining,
                });
            }
        })
    }

    /// Checks the structure of the repository, and reads and decrypts one of
    /// its [`PARTS`] parts, counted from 1.
    pub fn check(&self, part: u8, cancel: &Cancel) -> Result<(), Failure> {
        let subset = format!("--read-data-subset={part}/{PARTS}");
        let ending = self.run_unlocking(&["check", &subset], cancel, |_| {})?;
        match ending.check() {
            Err(Failure::Restic {
                code: Some(1),
                detail,
            }) => Err(Failure::Damaged { detail }),
            result => result,
        }
    }

    /// Runs a command that prints a single JSON document.
    fn document<T: DeserializeOwned>(
        &self,
        arguments: &[&str],
        cancel: &Cancel,
    ) -> Result<T, Failure> {
        let mut json = String::new();
        self.run(["--no-lock"].iter().chain(arguments), cancel, |line| {
            if !json.is_empty() || is_json(line) {
                json.push_str(line);
            }
        })?
        .check()?;
        serde_json::from_str(&json).map_err(unreadable)
    }

    fn for_each_node(
        &self,
        arguments: &[&str],
        cancel: &Cancel,
        mut on_node: impl FnMut(Node),
    ) -> Result<(), Failure> {
        let mut damaged = None;
        self.run(
            ["--no-lock", "ls"].iter().chain(arguments),
            cancel,
            |line| match serde_json::from_str::<ListLine>(line) {
                _ if !is_json(line) => {}
                Ok(ListLine {
                    path: Some(path),
                    kind,
                    size,
                    mtime,
                }) => on_node(Node {
                    path: path.into_owned(),
                    kind: match &*kind {
                        "dir" => NodeKind::Folder,
                        "file" => NodeKind::File,
                        _ => NodeKind::Other,
                    },
                    size,
                    modified: mtime,
                }),
                // The line that describes the copy itself.
                Ok(ListLine { path: None, .. }) => {}
                Err(error) => damaged = Some(error),
            },
        )?
        .check()?;
        damaged.map_or(Ok(()), |error| Err(unreadable(error)))
    }

    fn run<S: AsRef<OsStr>>(
        &self,
        arguments: impl IntoIterator<Item = S>,
        cancel: &Cancel,
        on_line: impl FnMut(&str),
    ) -> Result<Ending, Failure> {
        self.restic.run(
            &self.address,
            &self.cache,
            &self.password,
            arguments,
            cancel,
            on_line,
        )
    }

    /// [`Self::run`] for a command that needs the lock. A killed restic leaves
    /// its lock behind; `unlock` removes such dead locks and only those, so a
    /// repository in use stays locked and the second attempt says so.
    fn run_unlocking<S: AsRef<OsStr>>(
        &self,
        arguments: &[S],
        cancel: &Cancel,
        mut on_line: impl FnMut(&str),
    ) -> Result<Ending, Failure> {
        let ending = self.run(arguments, cancel, &mut on_line)?;
        if ending.code != Some(LOCKED) {
            return Ok(ending);
        }
        tracing::info!("the repository is locked: removing dead locks");
        self.run(["unlock"], cancel, |_| {})?.check()?;
        self.run(arguments, cancel, on_line)
    }
}

/// A chosen folder that is a symbolic link: restic would copy the link and
/// nothing behind it.
fn resolve(folder: &Path) -> PathBuf {
    if folder.is_symlink() {
        folder.canonicalize().unwrap_or_else(|_| folder.into())
    } else {
        folder.into()
    }
}

/// The exit code of restic for a repository locked by another process.
const LOCKED: i32 = 11;

/// restic 0.18 and older announce in plain text that they read the password.
fn is_json(line: &str) -> bool {
    line.starts_with(['{', '['])
}

fn unreadable(error: serde_json::Error) -> Failure {
    Failure::Restic {
        code: Some(0),
        detail: error.to_string(),
    }
}

/// The restic pattern that matches exactly `path`, a path inside a copy: `/`
/// between folders on every system, so a `\` is part of a name.
fn pattern_in_copy(path: &str) -> String {
    escape(path, &['*', '?', '[', '\\'])
}

/// The folder that holds `path`, inside a copy.
pub fn parent(path: &str) -> Option<&str> {
    match path.rfind('/')? {
        0 if path.len() > 1 => Some("/"),
        0 => None,
        end => Some(&path[..end]),
    }
}

/// Is `path` this folder, or inside it?
pub fn is_inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder.trim_end_matches('/'))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// How restic writes a path of this computer inside a copy.
pub fn path_in_copy(path: &Path) -> String {
    let path = path.display().to_string();
    if cfg!(windows) {
        // `C:\Users` is kept as `/C/Users`.
        format!("/{}", path.replacen(':', "", 1).replace('\\', "/"))
    } else {
        path
    }
}

/// The reverse of [`path_in_copy`].
pub fn path_on_disk(path: &str) -> PathBuf {
    if cfg!(windows)
        && let Some((drive, rest)) = path.trim_start_matches('/').split_once('/')
    {
        return PathBuf::from(format!("{drive}:\\{}", rest.replace('/', "\\")));
    }
    PathBuf::from(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_inside_a_copy() {
        assert_eq!(parent("/home/a"), Some("/home"));
        assert_eq!(parent("/home"), Some("/"));
        assert_eq!(parent("/"), None);

        assert!(is_inside("/home/a/b", "/home/a"));
        assert!(is_inside("/home/a", "/home/a"));
        assert!(is_inside("/home", "/"));
        assert!(!is_inside("/home/ab", "/home/a"));
    }

    #[test]
    fn a_path_survives_the_trip_into_a_copy() {
        let path = if cfg!(windows) {
            r"C:\Users\Lin\Mes: notes"
        } else {
            r"/home/lin/a\b: notes"
        };
        assert_eq!(
            path_on_disk(&path_in_copy(Path::new(path))),
            Path::new(path)
        );
    }
}
