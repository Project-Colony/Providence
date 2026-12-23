//! Putting files back where they were, among those that are there today.
//!
//! The files arrive in a hidden folder beside their place, are read again and
//! compared with the copy, and only then with what is there now. What is missing
//! moves in. What differs is a question, asked before anything is touched. What
//! exists only today is never touched. Everything can be undone until the next
//! time.

use super::bin::{self, Binned};
use super::disk;
use super::failure::Failure;
use super::files::{self, ExactPath};
use super::places::Places;
use super::progress::Amount;
use super::repository::{Repository, parent, path_on_disk};
use super::restic::Cancel;
use super::restore::{Unfinished, common_folder, count, first_free, flush, measure};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// What to put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub snapshot: String,
    /// Paths inside the copy, as [`super::repository::Node::path`] gives them.
    pub items: Vec<String>,
    /// Goes after the name of an old version kept beside the file of today, such
    /// as `(12 December)`.
    pub mark: String,
    /// The name of the folder for the files that could not be put back.
    pub rest: String,
}

/// What the user wants for a file that is not the same today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Choice {
    /// The old version gets a name of its own.
    #[default]
    KeepBoth,
    /// The file of today goes to the bin.
    Replace,
    /// The file of today stays alone.
    Skip,
}

/// Something that is in the copy and is another thing today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// Where it was, and where something else is.
    pub place: PathBuf,
    pub old: Face,
    pub today: Face,
    pub choice: Choice,
    /// It changed between the question and the answer.
    pub is_asked_again: bool,
    /// The old version, in the work folder.
    from: PathBuf,
    /// What stood there when the question was asked.
    seen: Mark,
}

#[cfg(test)]
impl Conflict {
    pub fn made_up(place: PathBuf, old: Face, today: Face) -> Self {
        Self {
            from: place.clone(),
            place,
            old,
            today,
            choice: Choice::default(),
            is_asked_again: false,
            seen: Mark {
                inode: 0,
                size: 0,
                modified: None,
                changed: None,
            },
        }
    }
}

/// What can be told about a file without opening it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Link,
}

/// Tells a file from another one, and from itself after a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    /// The number the file system gave it, 0 where there is none.
    inode: u64,
    size: u64,
    modified: Option<Timestamp>,
    /// Moves when it gets another name too.
    changed: Option<Timestamp>,
}

/// Files that are back on the disk, and not in their place yet.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub conflicts: Vec<Conflict>,
    order: Order,
    works: Vec<PathBuf>,
    /// From the work folder, to a place where nothing is.
    moves: Vec<(PathBuf, PathBuf)>,
    /// What could not be put back, still in its work folder.
    stuck: Vec<PathBuf>,
    done: Summary,
}

/// What became of the files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Files that were missing.
    pub came: u64,
    /// Things of today that went to the bin.
    pub replaced: u64,
    /// Old versions with a name of their own.
    pub beside: u64,
    /// Those of them that were to replace a file: this disk has no bin.
    pub without_bin: u64,
    /// Files that were already the same.
    pub same: u64,
    pub skipped: u64,
    /// What could not be put back, and why.
    pub failed: Vec<(PathBuf, String)>,
    /// The folder where these are now.
    pub rest: Option<PathBuf>,
    /// A folder that got files.
    pub folder: Option<PathBuf>,
    /// All of it was written down.
    pub can_undo: bool,
}

impl Summary {
    /// Did something change on the disk?
    pub fn has_acted(&self) -> bool {
        self.came + self.replaced + self.beside > 0
    }
}

/// What a round of work leads to.
#[derive(Debug, Clone)]
pub enum Step {
    /// These must be answered first, or once more.
    Ask(Box<Prepared>),
    Done(Summary),
}

/// What undoing did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Undone {
    pub files: u64,
    /// Changed since, or no longer in the bin: left as they are.
    pub refused: u64,
}

/// What is needed to undo, and to clean up after a power cut.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    /// The work folders that may still be there.
    works: Vec<ExactPath>,
    /// The swaps that were about to begin.
    swaps: Vec<Swap>,
    mark: String,
    came: Vec<(ExactPath, Mark)>,
    /// The folders that did not exist, the outer ones first.
    folders: Vec<ExactPath>,
    swapped: Vec<Swapped>,
}

/// The old version at `from` takes the place of something.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Swap {
    from: ExactPath,
    place: ExactPath,
    /// The number of what was there: seen at `from`, it is a file of the user.
    inode: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Swapped {
    place: ExactPath,
    /// Everything that is at `place` now.
    marks: Vec<(ExactPath, Mark)>,
    bin: Binned,
    /// What went there. Another file may have its name in the bin by now.
    old: Mark,
}

impl Journal {
    fn load(places: &Places) -> io::Result<Self> {
        files::load(&places.put_back())
    }

    fn save(&self, places: &Places) -> io::Result<()> {
        files::save(&places.put_back(), self)
    }

    fn can_undo(&self) -> bool {
        !self.came.is_empty() || !self.swapped.is_empty()
    }
}

/// Can the file of today give its place to an old version here?
pub fn can_replace() -> bool {
    cfg!(target_os = "linux")
}

/// Is there something to undo?
pub fn can_undo(places: &Places) -> bool {
    Journal::load(places).is_ok_and(|journal| journal.can_undo())
}

/// Brings the files of `order` back beside their place, and compares them with
/// what is there. Nothing of the user is touched.
pub fn prepare(
    places: &Places,
    repository: &Repository,
    order: &Order,
    cancel: &Cancel,
    mut on_progress: impl FnMut(Amount),
) -> Result<Prepared, Unfinished> {
    let mut prepared = Prepared {
        conflicts: Vec::new(),
        order: order.clone(),
        works: Vec::new(),
        moves: Vec::new(),
        stuck: Vec::new(),
        done: Summary::default(),
    };
    let result = prepared.fill(places, repository, cancel, &mut on_progress);
    match result {
        Ok(()) => Ok(prepared),
        Err(unfinished) => {
            prepared.abandon(places);
            Err(unfinished)
        }
    }
}

impl Prepared {
    fn fill(
        &mut self,
        places: &Places,
        repository: &Repository,
        cancel: &Cancel,
        on_progress: &mut impl FnMut(Amount),
    ) -> Result<(), Unfinished> {
        let mut journal = Journal::load(places).map_err(Failure::from)?;
        for (beside, items) in by_disk(&self.order.items) {
            let (files, bytes) = measure(repository, &self.order.snapshot, &items, cancel)?;
            if disk::free_space(&beside).is_some_and(|free| free < bytes) {
                return Err(Failure::DiskFull.into());
            }
            let work = work_folder(&beside).map_err(Failure::from)?;
            // Written before anything is in it.
            self.works.push(work.clone());
            journal.works.push(work.clone().into());
            journal.save(places).map_err(Failure::from)?;

            let root = common_folder(&items);
            let snapshot = &self.order.snapshot;
            let ending =
                repository.restore(snapshot, root, &items, &work, cancel, &mut *on_progress)?;
            if ending.code != Some(0) {
                let files = ending.errors.files.iter().map(|one| one.path.clone());
                return Err(Unfinished {
                    failure: ending.failure(),
                    kept: None,
                    files: files.collect(),
                });
            }
            let (found, found_bytes) = count(&work).map_err(Failure::from)?;
            if (found, found_bytes) != (files, bytes) {
                return Err(Failure::Incomplete {
                    expected: files,
                    found,
                }
                .into());
            }
            // After a power cut, a name in its place must not cover an empty file.
            flush(&work).map_err(Failure::from)?;
            self.compare_inside(&work, &path_on_disk(root), cancel)?;
        }
        Ok(())
    }

    /// Compares what came back into `from` with the folder it was in.
    fn compare_inside(
        &mut self,
        from: &Path,
        there: &Path,
        cancel: &Cancel,
    ) -> Result<(), Failure> {
        // It goes away with the work folder. In a copy it may forbid writing, and
        // then nothing could be taken out of it.
        allow(from)?;
        let mut names: Vec<_> = fs::read_dir(from)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<_>>()?;
        names.sort();
        for name in names {
            cancel.check()?;
            self.compare(&from.join(&name), &there.join(&name), false, cancel)?;
        }
        Ok(())
    }

    fn compare(
        &mut self,
        from: &Path,
        place: &Path,
        is_asked_again: bool,
        cancel: &Cancel,
    ) -> Result<(), Failure> {
        let old = fs::symlink_metadata(from)?;
        let today = match fs::symlink_metadata(place) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.moves.push((from.to_path_buf(), place.to_path_buf()));
                return Ok(());
            }
            Err(error) => {
                self.fail(from, place, &error);
                return Ok(());
            }
            Ok(today) => today,
        };
        // A folder the user moved elsewhere and left a link to is still that
        // folder.
        if old.is_dir() && place.is_dir() {
            return self.compare_inside(from, place, cancel);
        }
        if is_same(from, &old, place, &today, cancel)? {
            self.done.same += 1;
            return Ok(());
        }
        self.conflicts.push(Conflict {
            place: place.to_path_buf(),
            old: Face::of(&old),
            today: Face::of(&today),
            choice: Choice::default(),
            is_asked_again,
            from: from.to_path_buf(),
            seen: Mark::of(&today),
        });
        Ok(())
    }

    fn fail(&mut self, from: &Path, place: &Path, error: &io::Error) {
        self.stuck.push(from.to_path_buf());
        tracing::warn!("cannot put {} back: {error}", place.display());
        self.done
            .failed
            .push((place.to_path_buf(), error.to_string()));
    }

    /// The choice for everything that is still a question.
    pub fn choose_all(&mut self, choice: Choice) {
        for one in &mut self.conflicts {
            one.choice = choice;
        }
    }

    /// Does what was chosen. What changed on the disk since the question is asked
    /// once more; everything else is done.
    pub fn carry_out(mut self, places: &Places) -> Result<Step, Failure> {
        let is_first = !self.done.has_acted();
        let mut journal = Journal::load(places)?;
        if is_first {
            // The last time can no longer be undone.
            journal = Journal {
                works: journal.works,
                ..Journal::default()
            };
        }
        journal.mark.clone_from(&self.order.mark);
        let conflicts = std::mem::take(&mut self.conflicts);
        let wants_swap = |one: &&Conflict| one.choice == Choice::Replace;
        journal.swaps = conflicts
            .iter()
            .filter(wants_swap)
            .map(|one| Swap {
                from: one.from.clone().into(),
                place: one.place.clone().into(),
                inode: one.seen.inode,
            })
            .collect();
        // The swaps are known before the first one begins.
        journal.save(places)?;

        for (from, place) in std::mem::take(&mut self.moves) {
            self.move_in(&from, &place, &mut journal);
        }
        for one in conflicts {
            match one.choice {
                Choice::Skip => self.done.skipped += 1,
                Choice::KeepBoth => self.keep_beside(&one, &mut journal),
                Choice::Replace => self.replace(places, &one, &mut journal),
            }
        }
        journal.swaps.clear();
        if self.conflicts.is_empty() && self.moves.is_empty() {
            self.set_the_rest_aside();
            self.remove_works();
            journal.works.clear();
            // What was done is done, even when nothing more can be written.
            let saved = journal.save(places);
            self.done.can_undo = saved.is_ok() && journal.can_undo();
            if let Err(error) = saved {
                tracing::warn!("cannot save the journal: {error}");
            }
            return Ok(Step::Done(self.done));
        }
        journal.save(places)?;
        Ok(Step::Ask(Box::new(self)))
    }

    /// Something for a place where nothing was.
    fn move_in(&mut self, from: &Path, place: &Path, journal: &mut Journal) {
        let moved = make_folders(place, journal).and_then(|()| move_new(from, place));
        match moved {
            Ok(()) => {
                let (marks, folders) = marks(place);
                self.done.came += marks.len() as u64;
                self.done.folder = place.parent().map(Path::to_path_buf);
                journal.came.extend(marks);
                journal.folders.extend(folders.into_iter().map(ExactPath));
            }
            // Something came there in the meantime.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                self.ask_again(from, place)
            }
            Err(error) => self.fail(from, place, &error),
        }
    }

    fn ask_again(&mut self, from: &Path, place: &Path) {
        if let Err(failure) = self.compare(from, place, true, &Cancel::default()) {
            let error = io::Error::other(format!("{failure:?}"));
            self.fail(from, place, &error);
        }
    }

    /// The old version gets the name of the file with the date of its copy.
    fn keep_beside(&mut self, one: &Conflict, journal: &mut Journal) {
        match beside(&one.from, &one.place, &self.order.mark) {
            Ok(path) => {
                let (marks, folders) = marks(&path);
                self.done.beside += 1;
                self.done.folder = path.parent().map(Path::to_path_buf);
                journal.came.extend(marks);
                journal.folders.extend(folders.into_iter().map(ExactPath));
            }
            Err(error) => self.fail(&one.from, &one.place, &error),
        }
    }

    /// The two versions change places in one step, and then the file of today goes
    /// to the bin. Both are kept where one of these is not possible.
    fn replace(&mut self, places: &Places, one: &Conflict, journal: &mut Journal) {
        let (from, place) = (&one.from, &one.place);
        if !one.seen.is_still_at(place) {
            self.ask_again(from, place);
            return;
        }
        if let Err(error) = files::swap(from, place) {
            tracing::info!("no swap at {}: {error}", place.display());
            self.done.without_bin += 1;
            self.keep_beside(one, journal);
            return;
        }
        // It may have been saved in the instant before the swap.
        if !one.seen.is_the_one_at(from) {
            match files::swap(from, place) {
                Ok(()) => self.ask_again(from, place),
                Err(error) => self.fail(from, place, &error),
            }
            return;
        }
        match bin::send(places.bin(), from, place) {
            Ok(bin) => {
                self.done.replaced += 1;
                self.done.folder = place.parent().map(Path::to_path_buf);
                journal.swapped.push(Swapped {
                    place: place.clone().into(),
                    marks: marks(place).0,
                    bin,
                    old: one.seen,
                });
            }
            Err(error) => {
                tracing::info!("no bin for {}: {error}", place.display());
                match files::swap(from, place) {
                    Ok(()) => {
                        self.done.without_bin += 1;
                        self.keep_beside(one, journal);
                    }
                    Err(error) => self.fail(from, place, &error),
                }
            }
        }
    }

    /// What could not be put back goes to a folder the user can see, on the same
    /// disk.
    fn set_the_rest_aside(&mut self) {
        for work in std::mem::take(&mut self.works) {
            let of_it: Vec<_> = self
                .stuck
                .iter()
                .filter(|one| one.starts_with(&work))
                .collect();
            let Some(beside) = work.parent().filter(|_| !of_it.is_empty()) else {
                self.works.push(work);
                continue;
            };
            let rest = first_free(beside, &self.order.rest, files::create_private_folder);
            let kept = rest.and_then(|rest| {
                for one in of_it {
                    let name = one.file_name().unwrap_or_default().to_string_lossy();
                    first_free(&rest, &name, |path| move_new(one, path))?;
                }
                Ok(rest)
            });
            match kept {
                Ok(rest) => {
                    self.done.rest = Some(rest);
                    self.works.push(work);
                }
                // Not removed then, whatever is in it.
                Err(error) => {
                    tracing::warn!("cannot make a folder for the rest: {error}");
                    self.done.rest = Some(work);
                }
            }
        }
    }

    fn remove_works(&self) {
        for work in &self.works {
            if let Err(error) = files::remove_tree(work) {
                tracing::warn!("cannot remove {}: {error}", work.display());
            }
        }
    }

    /// The user gave up: what came back and has no place yet is removed.
    pub fn abandon(&self, places: &Places) {
        self.remove_works();
        let cleared = Journal::load(places).and_then(|mut journal| {
            journal.works.retain(|work| !self.works.contains(&work.0));
            journal.save(places)
        });
        if let Err(error) = cleared {
            tracing::warn!("cannot save the journal: {error}");
        }
    }

    /// The user gave up after a second question: what was done stays, and can be
    /// undone.
    pub fn stop_here(mut self, places: &Places) -> Option<Summary> {
        self.abandon(places);
        self.done.skipped += self.conflicts.len() as u64;
        self.done.can_undo = can_undo(places);
        self.done.has_acted().then_some(self.done)
    }

    #[cfg(test)]
    pub fn with(conflicts: Vec<Conflict>) -> Self {
        let order = Order {
            snapshot: String::new(),
            items: Vec::new(),
            mark: String::new(),
            rest: String::new(),
        };
        Self {
            conflicts,
            ..Self::made_up(order, Vec::new())
        }
    }

    #[cfg(test)]
    fn made_up(order: Order, works: Vec<PathBuf>) -> Self {
        Self {
            conflicts: Vec::new(),
            order,
            works,
            moves: Vec::new(),
            stuck: Vec::new(),
            done: Summary::default(),
        }
    }
}

/// Cleans up after a put back that was cut short, by a power cut for instance. A
/// file of today that was on its way to the bin goes there.
pub fn recover(places: &Places) -> io::Result<()> {
    let mut journal = Journal::load(places)?;
    if journal.works.is_empty() {
        return Ok(());
    }
    for swap in std::mem::take(&mut journal.swaps) {
        let Ok(there) = fs::symlink_metadata(&swap.from) else {
            continue;
        };
        if inode(&there) != swap.inode {
            continue;
        }
        let sent = bin::send(places.bin(), &swap.from, &swap.place).map(drop);
        if let Err(error) = sent {
            tracing::warn!("cannot reach the bin: {error}");
            // Never lost, whatever happens.
            beside(&swap.from, &swap.place, &journal.mark)?;
        }
    }
    for work in std::mem::take(&mut journal.works) {
        // Made by Providence, with nothing left in it but files from a copy.
        if is_work_folder(&work) {
            files::remove_tree(&work)?;
        }
    }
    journal.save(places)
}

/// Takes the last put back away: what came goes, and what went to the bin comes
/// back. A file that changed since is left alone.
pub fn undo(places: &Places) -> Result<Undone, Failure> {
    let mut journal = Journal::load(places)?;
    let mut undone = Undone::default();
    for one in std::mem::take(&mut journal.swapped) {
        let is_untouched = marks(&one.place).0 == one.marks && one.old.is_the_one_at(&one.bin.file);
        let result = if is_untouched {
            files::swap(&one.bin.file, &one.place)
        } else {
            Err(io::ErrorKind::Other.into())
        };
        match result {
            Ok(()) => {
                undone.files += 1;
                // The old version, which is still in the copies.
                if let Err(error) = remove(&one.bin.file).and_then(|()| one.bin.forget()) {
                    tracing::warn!("something is left in the bin: {error}");
                }
            }
            Err(error) => {
                tracing::info!("{} stays: {error}", one.place.display());
                undone.refused += 1;
            }
        }
    }
    for (path, mark) in std::mem::take(&mut journal.came) {
        let is_untouched = fs::symlink_metadata(&path).is_ok_and(|there| Mark::of(&there) == mark);
        if is_untouched && fs::remove_file(&path).is_ok() {
            undone.files += 1;
        } else if path.symlink_metadata().is_ok() {
            undone.refused += 1;
        }
    }
    for folder in std::mem::take(&mut journal.folders).iter().rev() {
        // One that got something else since is not empty, and stays.
        let _ = fs::remove_dir(folder);
    }
    journal.save(places)?;
    Ok(undone)
}

impl Mark {
    fn of(metadata: &Metadata) -> Self {
        let stamp = files::Stamp::from(metadata);
        Self {
            inode: inode(metadata),
            size: stamp.size,
            modified: stamp.modified,
            changed: stamp.changed,
        }
    }

    fn is_still_at(&self, path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|there| Self::of(&there) == *self)
    }

    /// The same, for something that has just got another name.
    fn is_the_one_at(&self, path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|there| {
            let there = Self::of(&there);
            let changed = self.changed;
            Self { changed, ..there } == *self
        })
    }
}

impl Face {
    fn of(metadata: &Metadata) -> Self {
        let stamp = files::Stamp::from(metadata);
        Self {
            kind: if metadata.is_dir() {
                Kind::Folder
            } else if metadata.is_symlink() {
                Kind::Link
            } else {
                Kind::File
            },
            size: stamp.size,
            modified: stamp.modified,
        }
    }
}

#[cfg(unix)]
fn inode(metadata: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(metadata)
}

#[cfg(not(unix))]
fn inode(_metadata: &Metadata) -> u64 {
    0
}

/// The items on each disk, with an existing folder of that disk to work in.
/// Nothing can be moved from one disk to another in one step.
fn by_disk(items: &[String]) -> Vec<(PathBuf, Vec<String>)> {
    let mut disks: Vec<(Option<u64>, PathBuf, Vec<String>)> = Vec::new();
    for item in items {
        let folder = path_on_disk(parent(item).unwrap_or("/"));
        let there = folder.ancestors().find(|one| one.is_dir());
        let there = there.unwrap_or(&folder).to_path_buf();
        let device = fs::metadata(&there).ok().and_then(|one| device(&one));
        match disks.iter_mut().find(|(other, ..)| *other == device) {
            Some((.., items)) => items.push(item.clone()),
            None => disks.push((device, there, vec![item.clone()])),
        }
    }
    let disks = disks.into_iter();
    disks.map(|(_, there, items)| (there, items)).collect()
}

#[cfg(unix)]
fn device(metadata: &Metadata) -> Option<u64> {
    Some(std::os::unix::fs::MetadataExt::dev(metadata))
}

#[cfg(not(unix))]
fn device(_metadata: &Metadata) -> Option<u64> {
    None
}

const WORK: &str = ".providence-";

fn work_folder(beside: &Path) -> io::Result<PathBuf> {
    let number = getrandom::u64().map_err(io::Error::other)?;
    let work = beside.join(format!("{WORK}{number:016x}"));
    files::create_private_folder(&work)?;
    Ok(work)
}

fn is_work_folder(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with(WORK))
}

/// [`files::rename_new`], for folders that forbid writing too: going to another
/// folder is a change to them.
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    match files::rename_new(from, to) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            let there = fs::symlink_metadata(from)?;
            if !there.is_dir() {
                return Err(error);
            }
            allow(from)?;
            let moved = files::rename_new(from, to);
            fs::set_permissions(if moved.is_ok() { to } else { from }, there.permissions())?;
            moved
        }
        moved => moved,
    }
}

/// Lets this user do everything in a folder.
#[cfg(unix)]
fn allow(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(folder)?.permissions().mode();
    fs::set_permissions(folder, fs::Permissions::from_mode(mode | 0o700))
}

#[cfg(not(unix))]
fn allow(_folder: &Path) -> io::Result<()> {
    Ok(())
}

/// Makes the folders around `place` that do not exist, and writes them down.
fn make_folders(place: &Path, journal: &mut Journal) -> io::Result<()> {
    let missing: Vec<&Path> = place
        .ancestors()
        .skip(1)
        .take_while(|folder| !folder.exists())
        .collect();
    for folder in missing.into_iter().rev() {
        fs::create_dir(folder)?;
        journal.folders.push(folder.to_path_buf().into());
    }
    Ok(())
}

/// Everything at `path`, itself or what it holds, and the folders apart.
fn marks(path: &Path) -> (Vec<(ExactPath, Mark)>, Vec<PathBuf>) {
    let mut marks: Vec<(ExactPath, Mark)> = Vec::new();
    let mut folders = Vec::new();
    let mut paths = vec![path.to_path_buf()];
    while let Some(path) = paths.pop() {
        let Ok(there) = fs::symlink_metadata(&path) else {
            continue;
        };
        if there.is_dir() {
            let inside = fs::read_dir(&path).into_iter().flatten().flatten();
            paths.extend(inside.map(|entry| entry.path()));
            folders.push(path);
        } else {
            marks.push((path.into(), Mark::of(&there)));
        }
    }
    marks.sort_by(|one, other| one.0.0.cmp(&other.0.0));
    (marks, folders)
}

/// Gives the old version at `from` a name beside `place`, with the mark before the
/// extension: `report (12 December).odt`.
fn beside(from: &Path, place: &Path, mark: &str) -> io::Result<PathBuf> {
    let folder = place.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let is_folder = fs::symlink_metadata(from)?.is_dir();
    let (stem, extension) = match (place.file_stem(), place.extension()) {
        (Some(stem), Some(extension)) if !is_folder => (stem, Some(extension)),
        _ => (place.file_name().unwrap_or_default(), None),
    };
    let mut number = 1;
    loop {
        let mut name = stem.to_os_string();
        name.push(format!(" {mark}"));
        if number > 1 {
            name.push(format!(" {number}"));
        }
        if let Some(extension) = extension {
            name.push(".");
            name.push(extension);
        }
        let path = folder.join(name);
        match move_new(from, &path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && number < 1000 => {
                number += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// The same content, or the same link.
fn is_same(
    old: &Path,
    old_data: &Metadata,
    today: &Path,
    today_data: &Metadata,
    cancel: &Cancel,
) -> Result<bool, Failure> {
    if old_data.is_symlink() && today_data.is_symlink() {
        return Ok(fs::read_link(old)? == fs::read_link(today)?);
    }
    if !old_data.is_file() || !today_data.is_file() || old_data.len() != today_data.len() {
        return Ok(false);
    }
    // A file that cannot be read is another one, for lack of a proof.
    let Ok(mut today) = File::open(today) else {
        return Ok(false);
    };
    let mut old = File::open(old)?;
    let (mut one, mut other) = (vec![0; 128 * 1024], vec![0; 128 * 1024]);
    loop {
        cancel.check()?;
        let read = old.read(&mut one)?;
        if read == 0 {
            return Ok(true);
        }
        if today.read_exact(&mut other[..read]).is_err() || one[..read] != other[..read] {
            return Ok(false);
        }
    }
}

fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        files::remove_tree(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use tempfile::TempDir;

    /// A home folder, and files that have just come back from a copy.
    struct World {
        root: TempDir,
        places: Places,
        work: PathBuf,
    }

    impl World {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let places = Places::inside(root.path().join("providence"));
            let home = root.path().join("home");
            fs::create_dir(&home).unwrap();
            let work = work_folder(&home).unwrap();
            Self { root, places, work }
        }

        fn home(&self, path: &str) -> PathBuf {
            self.root.path().join("home").join(path)
        }

        fn write(&self, path: &str, today: Option<&str>, old: Option<&str>) {
            for (path, content) in [(self.home(path), today), (self.work.join(path), old)] {
                if let Some(content) = content {
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(path, content).unwrap();
                }
            }
        }

        fn prepared(&self) -> Prepared {
            let order = Order {
                snapshot: "copy".into(),
                items: Vec::new(),
                mark: "(12 December)".into(),
                rest: "Files of 12 December".into(),
            };
            let journal = Journal {
                works: vec![self.work.clone().into()],
                ..Journal::load(&self.places).unwrap()
            };
            journal.save(&self.places).unwrap();
            let mut prepared = Prepared::made_up(order, vec![self.work.clone()]);
            let home = self.home("");
            prepared
                .compare_inside(&self.work, &home, &Cancel::default())
                .unwrap();
            prepared
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.home(path)).unwrap_or_else(|error| format!("{error}"))
        }

        fn names(&self, folder: &str) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.home(folder))
                .unwrap()
                .map(|one| one.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn in_bin(&self) -> Vec<String> {
            let files = fs::read_dir(self.places.bin().join("files"));
            let names = files.into_iter().flatten().flatten();
            names
                .map(|one| fs::read_to_string(one.path()).unwrap())
                .collect()
        }
    }

    fn done(step: Step) -> Summary {
        match step {
            Step::Done(summary) => summary,
            Step::Ask(again) => panic!("asked again: {:?}", again.conflicts),
        }
    }

    #[test]
    fn what_is_missing_comes_back_and_the_rest_is_a_question() {
        let world = World::new();
        world.write("docs/missing/deep.txt", None, Some("deep"));
        world.write("docs/same.txt", Some("same"), Some("same"));
        world.write("docs/both.tar.gz", Some("today"), Some("old"));
        world.write("docs/gone.txt", Some("today 2"), Some("old 2"));
        world.write("docs/skip.txt", Some("today 3"), Some("old 3"));
        world.write("docs/only today.txt", Some("mine"), None);
        let mut prepared = world.prepared();
        let places: Vec<_> = prepared
            .conflicts
            .iter()
            .map(|one| one.place.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(places, ["both.tar.gz", "gone.txt", "skip.txt"]);
        // Nothing was touched before the answer.
        assert_eq!(world.names("docs").len(), 5);

        prepared.conflicts[1].choice = Choice::Replace;
        prepared.conflicts[2].choice = Choice::Skip;
        let summary = done(prepared.carry_out(&world.places).unwrap());
        assert_eq!(
            (
                summary.came,
                summary.beside,
                summary.replaced,
                summary.same,
                summary.skipped
            ),
            (1, 1, 1, 1, 1)
        );
        assert_eq!(
            world.names("docs"),
            [
                "both.tar (12 December).gz",
                "both.tar.gz",
                "gone.txt",
                "missing",
                "only today.txt",
                "same.txt",
                "skip.txt"
            ]
        );
        assert_eq!(world.read("docs/both.tar.gz"), "today");
        assert_eq!(world.read("docs/both.tar (12 December).gz"), "old");
        assert_eq!(world.read("docs/gone.txt"), "old 2");
        assert_eq!(world.read("docs/skip.txt"), "today 3");
        assert_eq!(world.in_bin(), ["today 2"]);
        assert_eq!(world.names(""), ["docs"], "the work folder is gone");

        assert!(can_undo(&world.places));
        let undone = undo(&world.places).unwrap();
        assert_eq!((undone.files, undone.refused), (3, 0));
        assert_eq!(
            world.names("docs"),
            [
                "both.tar.gz",
                "gone.txt",
                "only today.txt",
                "same.txt",
                "skip.txt"
            ]
        );
        assert_eq!(world.read("docs/gone.txt"), "today 2");
        assert_eq!(world.in_bin(), Vec::<String>::new());
        assert_eq!(
            fs::read_dir(world.places.bin().join("info"))
                .unwrap()
                .count(),
            0
        );
        assert!(!can_undo(&world.places));
    }

    #[test]
    fn a_file_that_changed_since_is_not_undone() {
        let world = World::new();
        world.write("a", None, Some("old a"));
        world.write("b", Some("today b"), Some("old b"));
        world.write("folder/c", None, Some("old c"));
        world.write("d", Some("today d"), Some("old d"));
        let mut prepared = world.prepared();
        prepared.choose_all(Choice::Replace);
        done(prepared.carry_out(&world.places).unwrap());

        fs::write(world.home("a"), "worked on").unwrap();
        fs::write(world.home("b"), "worked on").unwrap();
        fs::write(world.home("folder/new"), "mine").unwrap();
        // The user emptied the bin, and threw another file of this name away.
        let bin = world.places.bin().join("files/d");
        fs::write(world.home("other"), "another d").unwrap();
        fs::remove_file(&bin).unwrap();
        fs::rename(world.home("other"), bin).unwrap();
        let undone = undo(&world.places).unwrap();
        assert_eq!((undone.files, undone.refused), (1, 3));
        assert_eq!(world.read("a"), "worked on");
        assert_eq!(world.read("b"), "worked on");
        assert_eq!(world.names("folder"), ["new"]);
        assert_eq!(world.read("d"), "old d");
        let mut in_bin = world.in_bin();
        in_bin.sort();
        assert_eq!(in_bin, ["another d", "today b"], "still there to be found");
    }

    #[test]
    fn a_file_saved_after_the_question_is_asked_again() {
        let world = World::new();
        world.write("a", Some("today"), Some("old"));
        world.write("b", None, Some("old b"));
        let mut prepared = world.prepared();
        prepared.choose_all(Choice::Replace);
        fs::write(world.home("a"), "saved a second ago").unwrap();
        fs::write(world.home("b"), "new").unwrap();

        let Step::Ask(mut again) = prepared.carry_out(&world.places).unwrap() else {
            panic!("it changed");
        };
        let asked: Vec<_> = again
            .conflicts
            .iter()
            .map(|one| one.is_asked_again)
            .collect();
        assert_eq!(asked, [true, true]);
        assert_eq!(world.read("a"), "saved a second ago");
        assert_eq!(world.read("b"), "new");
        again.choose_all(Choice::Replace);
        let summary = done(again.carry_out(&world.places).unwrap());
        assert_eq!(summary.replaced, 2);
        assert_eq!(world.read("a"), "old");
        assert_eq!(undo(&world.places).unwrap().files, 2);
        assert_eq!(world.read("a"), "saved a second ago");
    }

    #[test]
    fn links_and_folders_of_the_same_name() {
        let world = World::new();
        // A file where there is a link, a link where there is a folder, a folder
        // where there is a file.
        fs::write(world.home("target"), "far").unwrap();
        world.write("one", None, Some("a file"));
        symlink("target", world.home("one")).unwrap();
        world.write("two/inside", Some("today"), None);
        symlink("target", world.work.join("two")).unwrap();
        world.write("three", Some("today"), None);
        world.write("three/inside", None, None);
        fs::create_dir(world.work.join("three")).unwrap();
        fs::write(world.work.join("three/inside"), "old").unwrap();
        // The same link on both sides, and a folder that was moved elsewhere.
        for folder in [world.home("same"), world.work.join("same")] {
            symlink("target", folder).unwrap();
        }
        world.write("moved/new", None, Some("old"));
        fs::create_dir(world.home("elsewhere")).unwrap();
        symlink("elsewhere", world.home("moved")).unwrap();

        let mut prepared = world.prepared();
        let kinds: Vec<_> = prepared
            .conflicts
            .iter()
            .map(|one| {
                (
                    one.place.file_name().unwrap().to_str().unwrap(),
                    one.old.kind,
                    one.today.kind,
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("one", Kind::File, Kind::Link),
                ("three", Kind::Folder, Kind::File),
                ("two", Kind::Link, Kind::Folder),
            ]
        );
        prepared.choose_all(Choice::Replace);
        let summary = done(prepared.carry_out(&world.places).unwrap());
        assert_eq!((summary.replaced, summary.same, summary.came), (3, 1, 1));
        assert_eq!(world.read("one"), "a file");
        assert_eq!(world.read("target"), "far", "never written through a link");
        assert_eq!(world.read("three/inside"), "old");
        assert_eq!(world.read("elsewhere/new"), "old");

        assert_eq!(
            undo(&world.places).unwrap(),
            Undone {
                files: 4,
                refused: 0
            }
        );
        assert_eq!(
            fs::read_link(world.home("one")).unwrap(),
            Path::new("target")
        );
        assert_eq!(world.read("two/inside"), "today");
        assert_eq!(world.read("three"), "today");
        assert_eq!(world.names("elsewhere"), Vec::<String>::new());
    }

    /// The power went out after the two files changed places.
    #[test]
    fn a_file_on_its_way_to_the_bin_is_not_lost() {
        let world = World::new();
        world.write("a", Some("today"), Some("old"));
        world.write("b", Some("today b"), Some("old b"));
        let prepared = world.prepared();
        let swaps = prepared.conflicts.iter().map(|one| Swap {
            from: one.from.clone().into(),
            place: one.place.clone().into(),
            inode: one.seen.inode,
        });
        let mut journal = Journal::load(&world.places).unwrap();
        journal.swaps = swaps.collect();
        journal.save(&world.places).unwrap();
        files::swap(&world.work.join("a"), &world.home("a")).unwrap();

        recover(&world.places).unwrap();
        assert_eq!(world.read("a"), "old");
        assert_eq!(world.in_bin(), ["today"]);
        assert_eq!(world.read("b"), "today b", "its turn had not come");
        assert_eq!(world.names(""), ["a", "b"]);
        assert_eq!(Journal::load(&world.places).unwrap(), Journal::default());
        recover(&world.places).unwrap();
    }

    #[test]
    fn a_disk_without_a_bin_keeps_both() {
        let world = World::new();
        world.write("a", Some("today"), Some("old"));
        fs::create_dir_all(world.places.bin().parent().unwrap()).unwrap();
        fs::write(world.places.bin(), "not a folder").unwrap();
        let mut prepared = world.prepared();
        prepared.choose_all(Choice::Replace);
        let summary = done(prepared.carry_out(&world.places).unwrap());
        assert_eq!(
            (summary.replaced, summary.beside, summary.without_bin),
            (0, 1, 1)
        );
        assert_eq!(world.read("a"), "today");
        assert_eq!(world.read("a (12 December)"), "old");
    }

    #[test]
    fn what_cannot_be_put_back_is_kept_aside() {
        let world = World::new();
        world.write("locked/other", Some("today"), None);
        world.write("locked/new", None, Some("old"));
        world.write("fine", None, Some("fine"));
        let locked = world.home("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        // A read-only folder of the copy moves all the same.
        world.write("modules/file", None, Some("x"));
        let modules = world.work.join("modules");
        fs::set_permissions(&modules, fs::Permissions::from_mode(0o555)).unwrap();

        let summary = done(world.prepared().carry_out(&world.places).unwrap());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0].0, world.home("locked/new"));
        assert_eq!(summary.rest, Some(world.home("Files of 12 December")));
        assert_eq!(world.read("Files of 12 December/new"), "old");
        assert_eq!(world.read("fine"), "fine");
        assert_eq!(world.read("modules/file"), "x");
        let mode = fs::metadata(world.home("modules"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o555);
    }

    #[test]
    fn giving_up_leaves_nothing_behind() {
        let world = World::new();
        world.write("a", Some("today"), Some("old"));
        world.write("b", None, Some("old"));
        let prepared = world.prepared();
        assert_eq!(prepared.stop_here(&world.places), None);
        assert_eq!(world.names(""), ["a"]);
        assert!(!can_undo(&world.places));
    }
}
