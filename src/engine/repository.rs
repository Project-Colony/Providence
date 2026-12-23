//! One restic repository: what Providence asks of it, as plain functions.
//!
//! Nothing here repairs a repository or creates one during a scheduled pass. Copies are
//! deleted by [`Repository::forget`] and [`Repository::prune`] alone, which only
//! [`super::run`] calls, for the copies the user agreed to: see [`super::cleaning`].

use super::address::Address;
use super::caches::{self, Wishes};
use super::disk::{self, Space};
use super::exclusion::{below_each, escape, literal};
use super::failure::Failure;
use super::files;
use super::history::{Copy, FolderCount};
use super::messages::{
    BackupLine, Config, DiffLine, ListLine, PruneLine, RestoreLine, Snapshot, TAG, Thinned,
};
use super::password::Password;
use super::places::{Places, SETTINGS_FILE};
use super::progress::Amount;
use super::put_back;
use super::restic::{Cancel, Ending, Restic, Target};
use super::settings::Settings;
use super::sources::Sources;
use super::ssh::{self, Keys};
use super::unread::{Group, Reason};
use crate::NAME;
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

/// The weekly read check covers one part in this many, so all of it is read
/// again in six months.
pub const PARTS: u8 = 26;

#[derive(Debug, Clone)]
pub struct Repository {
    pub restic: Restic,
    pub address: Address,
    /// What opens the server, when it is on one.
    pub keys: Keys,
    pub password: Password,
    /// The cache folder of restic. `None` reads everything from the disk.
    pub cache: Option<PathBuf>,
}

/// A file, a folder or something else inside a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// As restic writes it: `/` between folders, `/C/Users` on Windows.
    pub path: String,
    pub kind: NodeKind,
    pub size: u64,
    pub modified: Option<Timestamp>,
    /// When its content, its name or its rights last changed. No program can
    /// set this one back.
    pub changed: Option<Timestamp>,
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
    /// The one of a destination, with this password. Opens nothing.
    pub fn new(places: &Places, restic: Restic, address: &Address, password: Password) -> Self {
        Self {
            restic,
            address: address.clone(),
            keys: places.ssh(),
            password,
            cache: Some(places.restic_cache()),
        }
    }

    /// The room on the disk it is on. For a server this makes a connection, which says
    /// better than restic why there is none.
    pub fn space(&self, cancel: &Cancel) -> Result<Option<Space>, Failure> {
        match &self.address {
            Address::Folder { path } => Ok(disk::space(path)),
            Address::Server { server } => ssh::probe(server, &self.keys, cancel),
        }
    }

    pub fn target(&self) -> Target<'_> {
        Target {
            address: &self.address,
            keys: &self.keys,
            password: &self.password,
            cache: self.cache.as_deref(),
        }
    }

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

    /// Copies the `sources`, and the file these settings are kept in. Files that
    /// could not be read are part of the report, not a failure.
    pub fn copy(
        &self,
        settings: &Settings,
        sources: &Sources,
        extras: Extras<'_>,
        cancel: &Cancel,
        mut on_progress: impl FnMut(Amount),
    ) -> Result<Copy, Failure> {
        let present = sources.paths();
        if present.is_empty() {
            return Err(Failure::NothingToCopy);
        }

        // Without this, a change in the list of folders makes restic compare
        // with nothing and read every file again.
        let mut arguments: Vec<OsString> = ["backup", "--tag", TAG, "--group-by", "host,tags"]
            .map(OsString::from)
            .into();
        let literals = |folders: &[PathBuf]| -> Vec<String> {
            let paths = folders.iter().filter_map(|folder| folder.to_str());
            paths.map(literal).collect()
        };
        let mut skipped = Vec::new();
        match extras.caches {
            _ if !settings.skip_caches => {}
            // restic leaves out all of them or none. The empty folder stays, as
            // it does when restic chooses.
            Some(caches) if !settings.kept_caches.is_empty() => {
                skipped = literals(caches);
                let separator = std::path::MAIN_SEPARATOR;
                skipped
                    .iter_mut()
                    .for_each(|one| one.extend([separator, '*']));
            }
            _ => arguments.push("--exclude-caches".into()),
        }
        skipped.extend(literals(&caches::remade(&sources.present)));
        if extras.read_all {
            arguments.push("--force".into());
        }
        // The copies themselves are never copied, wherever they are.
        let own = caches::own_folders(settings)
            .into_iter()
            .filter_map(|folder| folder.to_str().map(literal));
        let chosen = settings
            .exclusions
            .iter()
            .flat_map(|rule| rule.patterns(&present));
        // Files on their way back to their place, until the user has answered.
        let work = put_back::work_pattern();
        let waiting = below_each(&present, &work);
        for pattern in own.chain(chosen).chain(skipped).chain(waiting) {
            arguments.push("--exclude".into());
            arguments.push(pattern.into());
        }
        // The one file a rule of the user must not leave out: it brings these
        // rules back on another computer. The last pattern wins.
        let own_settings = files::real_path(extras.settings_file)
            .ok()
            .filter(|path| is_own_settings(&path_in_copy(path)));
        if let Some(path) = own_settings.as_ref().and_then(|path| path.to_str()) {
            arguments.push("--exclude".into());
            arguments.push(format!("!{}", literal(path)).into());
        }
        arguments.push("--".into());
        arguments.extend(present.iter().map(OsString::from));
        arguments.extend(own_settings.iter().map(OsString::from));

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
            data_added_packed,
            total_files_processed,
            total_bytes_processed,
            snapshot_id,
        }) = summary
        else {
            // A success without its summary was cut short or misunderstood.
            return Err(ending.failure());
        };

        let paths: Vec<_> = present.iter().map(|folder| path_in_copy(folder)).collect();
        let mut folders = self
            .count(&snapshot_id, &paths, cancel)
            .unwrap_or_else(|failure| {
                // The copy is made. Only the numbers next to it are missing.
                tracing::warn!("cannot count the copied files: {failure:?}");
                Vec::new()
            });
        for (count, source) in folders.iter_mut().zip(&sources.present) {
            count.game.clone_from(&source.game);
        }
        // A file that was deleted while restic walked through its folder is not
        // missing from the copy.
        let (mut unread, mut by_reason) = (ending.errors.files, ending.errors.by_reason);
        let named = unread.len();
        unread.retain(|one| {
            one.reason != Reason::Vanished || path_on_disk(&one.path).symlink_metadata().is_ok()
        });
        if let Some(vanished) = by_reason.get_mut(&Reason::Vanished) {
            *vanished -= (named - unread.len()) as u64;
        }
        let nothing_from = folders
            .iter()
            .zip(&present)
            .filter(|(count, folder)| {
                count.files == 0
                    && (unread.iter().any(|one| one.path == count.path)
                        || caches::holds_a_file(folder, settings, &sources.present, cancel))
            })
            .map(|(count, _)| count.path.clone())
            .collect();

        // The numbers are about the files of the user.
        let is_apart = |path: &PathBuf| !present.iter().any(|folder| path.starts_with(folder));
        let own_files = u64::from(own_settings.as_ref().is_some_and(is_apart));

        Ok(Copy {
            snapshot: snapshot_id,
            files: total_files_processed.saturating_sub(own_files),
            bytes: total_bytes_processed,
            changed_files: files_new + files_changed,
            added_bytes: data_added,
            packed_bytes: data_added_packed,
            // A folder that does not exist gives code 3 too, and is reported
            // on its own line below.
            unread_count: by_reason.values().sum(),
            unread_groups: by_reason
                .into_iter()
                .filter(|(_, files)| *files > 0)
                .map(|(reason, files)| Group {
                    reason,
                    files,
                    since: None,
                })
                .collect(),
            unread,
            missing: sources
                .missing
                .iter()
                .map(|folder| folder.display().to_string())
                .collect(),
            nothing_from,
            folders,
            drops: Vec::new(),
            upheavals: Vec::new(),
            wishes: Some(Box::new(Wishes::of(settings))),
            removed: false,
        })
    }

    /// Hands every difference between two copies to `on_line`.
    pub fn diff(
        &self,
        before: &str,
        after: &str,
        cancel: &Cancel,
        mut on_line: impl FnMut(&DiffLine),
    ) -> Result<(), Failure> {
        self.run(["--no-lock", "diff", before, after], cancel, |line| {
            if let Ok(line) = serde_json::from_str(line) {
                on_line(&line);
            }
        })?
        .check()
    }

    /// Hands the content of a file to `on_bytes`, piece by piece, until it says
    /// that it has seen enough.
    pub fn dump(
        &self,
        snapshot: &str,
        path: &str,
        cancel: &Cancel,
        on_bytes: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), Failure> {
        self.restic.read(
            self.target(),
            ["--no-lock", "dump", snapshot, path],
            cancel,
            on_bytes,
        )
    }

    /// Every copy in the repository, the oldest first.
    pub fn snapshots(&self, cancel: &Cancel) -> Result<Vec<Snapshot>, Failure> {
        let mut snapshots: Vec<Snapshot> = self.document(&["snapshots"], cancel)?;
        snapshots.sort_by_key(|snapshot| snapshot.time);
        Ok(snapshots)
    }

    /// The settings of Providence found in the newest copy that has them, to
    /// start again on another computer.
    pub fn settings(&self, cancel: &Cancel) -> Result<Option<Settings>, Failure> {
        for snapshot in self.snapshots(cancel)?.iter().rev() {
            let paths = snapshot.paths.iter();
            let found = paths
                .map(|path| path_in_copy(path.as_ref()))
                .find(|path| is_own_settings(path));
            let Some(path) = found else {
                continue;
            };
            match self.document(&["dump", &snapshot.id, &path], cancel) {
                Ok(settings) => return Ok(Some(settings)),
                Err(Failure::Stopped) => return Err(Failure::Stopped),
                // An older copy may have a file that can be read.
                Err(failure) => tracing::warn!("settings of an old copy: {failure:?}"),
            }
        }
        Ok(None)
    }

    /// What `folder` holds in a copy, folders first, then by name.
    pub fn list(
        &self,
        snapshot: &str,
        folder: &str,
        cancel: &Cancel,
    ) -> Result<Vec<Node>, Failure> {
        let mut nodes = Vec::new();
        let asked = askable(folder);
        let deep = (asked != folder).then_some("--recursive");
        let arguments: Vec<_> = deep.into_iter().chain([snapshot, asked]).collect();
        self.for_each_node(&arguments, cancel, |node| {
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
        mut on_node: impl FnMut(Node),
    ) -> Result<(), Failure> {
        /// More than this, and the command line could become too long.
        const NAMED: usize = 500;
        let mut arguments = vec!["--recursive", snapshot];
        if items.len() <= NAMED {
            arguments.extend(items.iter().map(|item| askable(item)));
        }
        let wanted: HashSet<&str> = items.iter().map(String::as_str).collect();
        self.for_each_node(&arguments, cancel, |node| {
            let mut around = std::iter::successors(Some(node.path.as_str()), |path| parent(path));
            if items.is_empty() || around.any(|path| wanted.contains(path)) {
                on_node(node);
            }
        })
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
                game: None,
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
        /// More than this, and the command line could become too long.
        const NAMED: usize = 1000;
        let source = match root {
            "/" => snapshot.to_string(),
            _ => format!("{snapshot}:{root}"),
        };
        let mut done = 0;
        loop {
            let end = items.len().min(done + NAMED);
            let mut arguments: Vec<OsString> =
                ["--no-lock", "restore", &source, "--verify", "--target"]
                    .map(OsString::from)
                    .into();
            arguments.push(target.into());
            for item in &items[done..end] {
                let inside = item
                    .strip_prefix(root.trim_end_matches('/'))
                    .unwrap_or(item);
                arguments.push("--include".into());
                arguments.push(pattern_in_copy(inside).into());
            }
            let part_of_all = |part: f32| {
                let all = items.len().max(1) as f32;
                (done as f32 + part * (end - done) as f32) / all
            };

            let ending = self.run(&arguments, cancel, |line| {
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
                        part: part_of_all(percent_done),
                        files: files_restored,
                        files_total: total_files,
                        bytes: bytes_restored,
                        bytes_total: total_bytes,
                        seconds_left: seconds_remaining,
                    });
                }
            })?;
            if end == items.len() || ending.code != Some(0) {
                return Ok(ending);
            }
            done = end;
        }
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

    /// The copies a rule lets go, by number, among those Providence made on the computer
    /// `host`: everything stays for 30 days, then one copy a week for a year, then one a
    /// month for ever. Removes nothing.
    pub fn thin(&self, host: &str, cancel: &Cancel) -> Result<HashSet<String>, Failure> {
        const RULE: [&str; 6] = [
            "--keep-within=30d",
            "--keep-within-weekly=1y",
            "--keep-monthly=unlimited",
            "--group-by=host,tags",
            "--dry-run",
            "--no-lock",
        ];
        let (host, tag) = (format!("--host={host}"), format!("--tag={TAG}"));
        let arguments = ["forget", &host, &tag].into_iter().chain(RULE);
        let mut json = String::new();
        self.run(arguments, cancel, |line| {
            if !json.is_empty() || is_json(line) {
                json.push_str(line);
            }
        })?
        .check()?;
        // Not a word when there is no such copy.
        if json.is_empty() {
            return Ok(HashSet::new());
        }
        let groups: Vec<Thinned> = serde_json::from_str(&json).map_err(unreadable)?;
        let removed = groups.into_iter().filter_map(|group| group.remove);
        Ok(removed.flatten().map(|one| one.id).collect())
    }

    /// How many bytes would be free without these copies, and without what copies that
    /// were cut short left behind. Removes nothing. Needs restic [`super::restic::WEIGHS`].
    ///
    /// shortcut: Windows refuses more than about 480 copies on one command line. Ask in
    /// several times when someone has that many there.
    pub fn weigh(&self, copies: &[String], tight: bool, cancel: &Cancel) -> Result<u64, Failure> {
        let mut arguments = Vec::new();
        if !copies.is_empty() {
            arguments.push("forget");
            arguments.extend(copies.iter().map(String::as_str));
            arguments.push("--prune");
        } else {
            arguments.push("prune");
        }
        arguments.extend(["--dry-run", "--no-lock"]);
        let freed = self.freed(&arguments, tight, cancel)?;
        freed.ok_or_else(|| Failure::Restic {
            code: Some(0),
            detail: "no summary".into(),
        })
    }

    /// Removes these copies from the list, by their full numbers. The room they take is
    /// free after [`Self::prune`]. restic would remove all there are without a word: the
    /// caller makes sure that some stay.
    pub fn forget(&self, copies: &[String], cancel: &Cancel) -> Result<(), Failure> {
        /// More than this, and the command line could become too long.
        const NAMED: usize = 100;
        for some in copies.chunks(NAMED) {
            let numbers = some.iter().map(String::as_str);
            let arguments: Vec<&str> = ["forget"].into_iter().chain(numbers).collect();
            self.run_unlocking(&arguments, cancel, |_| {})?.check()?;
        }
        Ok(())
    }

    /// Frees the room of whatever no copy needs, and gives back how much that is when
    /// restic says it. `tight` is for a disk without room to rewrite anything.
    pub fn prune(&self, tight: bool, cancel: &Cancel) -> Result<Option<u64>, Failure> {
        self.freed(&["prune"], tight, cancel)
    }

    /// The answer comes before the work. The exit code alone says that it was done.
    fn freed(
        &self,
        arguments: &[&str],
        tight: bool,
        cancel: &Cancel,
    ) -> Result<Option<u64>, Failure> {
        let no_room = ["--max-repack-size", "0"].iter().filter(|_| tight);
        let arguments: Vec<&str> = arguments.iter().chain(no_room).copied().collect();
        let mut freed = None;
        self.run_unlocking(&arguments, cancel, |line| {
            if let Ok(PruneLine::Summary { bytes }) = serde_json::from_str(line) {
                freed = Some(bytes.remove_total);
            }
        })?
        .check()?;
        Ok(freed)
    }

    /// Runs a command that prints a single JSON document.
    pub(super) fn document<T: DeserializeOwned>(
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

    pub(super) fn for_each_node(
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
                    ctime,
                }) => on_node(Node {
                    path: path.into_owned(),
                    kind: match &*kind {
                        "dir" => NodeKind::Folder,
                        "file" => NodeKind::File,
                        _ => NodeKind::Other,
                    },
                    size,
                    modified: mtime,
                    changed: ctime,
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
        self.restic.run(self.target(), arguments, cancel, on_line)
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

/// What a copy takes besides the folders of the user.
#[derive(Debug, Clone, Copy)]
pub struct Extras<'a> {
    /// The file with [`Settings`]. It never holds a password.
    pub settings_file: &'a Path,
    /// Read every file again, even those whose dates did not change.
    pub read_all: bool,
    /// The caches found a moment ago, needed when the user wants some of them.
    pub caches: Option<&'a [PathBuf]>,
}

/// Is this the settings file of Providence, inside a copy of any computer?
pub fn is_own_settings(path: &str) -> bool {
    path.strip_suffix(SETTINGS_FILE)
        .and_then(|folder| folder.strip_suffix('/')?.rsplit('/').next())
        == Some(NAME)
}

/// restic replaces what is not UTF-8 in a name, and then does not know the name
/// it gave. This is the closest folder around it that can be asked for.
pub fn askable(path: &str) -> &str {
    let mut path = path;
    while path.contains(char::REPLACEMENT_CHARACTER) {
        path = parent(path).unwrap_or("/");
    }
    path
}

/// Removes what an interrupted creation left at `address`: a key and no
/// repository, which restic refuses to create again. Only when nothing but keys
/// is there, so that no copy can ever be lost here.
pub fn clear_unborn(address: &Path) -> Result<(), Failure> {
    if is_present(address) || !address.join("keys").is_dir() {
        return Ok(());
    }
    let keys = address.join("keys");
    if fs::read_dir(&keys)?.next().is_none() {
        return Ok(());
    }
    let mut folders = vec![address.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
            } else if folder != keys {
                return Err(Failure::Leftovers {
                    folder: address.display().to_string(),
                });
            }
        }
    }
    for key in fs::read_dir(keys)? {
        fs::remove_file(key?.path())?;
    }
    Ok(())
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
/// between folders on every system, so a `\` is part of a name. Where restic
/// put a replacement character, a set of that one character matches what the
/// name really holds; the character alone does not.
pub(super) fn pattern_in_copy(path: &str) -> String {
    escape(path, &['*', '?', '[', '\\']).replace(char::REPLACEMENT_CHARACTER, "[\u{fffd}]")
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

        assert_eq!(askable("/home/a"), "/home/a");
        assert_eq!(askable("/home/b\u{fffd}/c"), "/home");
        assert_eq!(askable("/\u{fffd}"), "/");
    }

    #[test]
    fn only_a_repository_that_was_never_born_is_cleared() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        for folder in ["keys", "data/00", "snapshots"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(root.join("keys/one"), "key").unwrap();
        fs::write(root.join("data/00/pack"), "files").unwrap();

        let refused = clear_unborn(root);
        assert!(matches!(refused, Err(Failure::Leftovers { .. })));
        assert!(root.join("keys/one").exists(), "there is data to save");

        fs::remove_file(root.join("data/00/pack")).unwrap();
        fs::write(root.join("config"), "x").unwrap();
        clear_unborn(root).unwrap();
        assert!(root.join("keys/one").exists(), "it is a repository");

        fs::remove_file(root.join("config")).unwrap();
        clear_unborn(root).unwrap();
        assert!(!root.join("keys/one").exists());
    }

    #[test]
    fn the_settings_are_recognised_in_a_copy_of_any_computer() {
        for path in [
            "/home/ada/.config/Colony/Providence/backup.json",
            "/C/Users/Ada/AppData/Local/Colony/Providence/backup.json",
        ] {
            assert!(is_own_settings(path), "{path}");
        }
        for path in ["/home/ada/backup.json", "/a/MyProvidence/backup.json", "/"] {
            assert!(!is_own_settings(path), "{path}");
        }
    }

    #[test]
    fn a_path_survives_the_trip_into_a_copy() {
        let path = if cfg!(windows) {
            r"C:\Users\Ada\Mes: notes"
        } else {
            r"/home/ada/a\b: notes"
        };
        assert_eq!(
            path_on_disk(&path_in_copy(Path::new(path))),
            Path::new(path)
        );
    }
}
