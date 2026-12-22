//! Adding a destination: looking at the chosen folder, creating the repository
//! or opening the one that is there, and keeping its password.
//!
//! This is the only place that creates a repository. A scheduled pass never
//! does: an unplugged disk must not end with a new empty repository inside its
//! mount point.

use super::disk;
use super::failure::Failure;
use super::keyring;
use super::password::Password;
use super::places::Places;
use super::repository::{self, Repository};
use super::restic::{Cancel, Restic};
use super::settings::{Destination, DiskKind, Settings};
use crate::NAME;
use jiff::Timestamp;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// What a folder chosen for the copies turns out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    /// Where the copies go: the folder, or a new one inside it when it already
    /// holds something else.
    pub path: PathBuf,
    /// Copies are there already, and their password will be asked for.
    pub existing: bool,
    /// A guess the user can change.
    pub disk: DiskKind,
    /// The copies would die with the files, on the same disk.
    pub same_disk: bool,
    pub free: Option<u64>,
}

/// Why a folder cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// It does not exist, or it is a file.
    NotAFolder,
    /// Its name holds characters that cannot be written down.
    UnreadableName,
    /// It is a destination already.
    AlreadyUsed,
    /// A chosen folder contains the other, or is the same.
    AlreadyCopied,
}

/// Looks at a folder for the copies. Writes nothing.
pub fn inspect(folder: &Path, settings: &Settings) -> Result<Spot, Refusal> {
    let folder = plain_folder(folder)?;
    let inside = folder.join(NAME);
    let is_empty = fs::read_dir(&folder).is_ok_and(|mut entries| entries.next().is_none());

    let (path, existing) = if repository::is_present(&folder) {
        (folder, true)
    } else if repository::is_present(&inside) {
        (inside, true)
    } else if is_empty {
        (folder, false)
    } else {
        (inside, false)
    };
    if settings.destinations.iter().any(|other| other.path == path) {
        return Err(Refusal::AlreadyUsed);
    }

    let nearest = path.ancestors().find(|folder| folder.is_dir());
    let of_copies = nearest.and_then(disk::of);
    let same_disk = of_copies.as_ref().is_some_and(|of_copies| {
        settings
            .folders
            .iter()
            .filter_map(|folder| disk::of(folder))
            .any(|of_files| of_files.name == of_copies.name)
    });
    Ok(Spot {
        disk: match &of_copies {
            Some(disk) if disk.removable => DiskKind::Removable,
            _ => DiskKind::AlwaysPlugged,
        },
        same_disk,
        free: nearest.and_then(disk::free_space),
        path,
        existing,
    })
}

/// Checks a folder to protect, and gives back the path to keep.
pub fn folder_to_copy(folder: &Path, settings: &Settings) -> Result<PathBuf, Refusal> {
    let folder = plain_folder(folder)?;
    let overlaps = |other: &PathBuf| other.starts_with(&folder) || folder.starts_with(other);
    if settings.folders.iter().any(overlaps) {
        return Err(Refusal::AlreadyCopied);
    }
    Ok(folder)
}

/// A folder that exists, with its real path: restic copies a symbolic link and
/// not what is behind it.
fn plain_folder(folder: &Path) -> Result<PathBuf, Refusal> {
    let folder = if folder.is_symlink() {
        folder.canonicalize().map_err(|_| Refusal::NotAFolder)?
    } else {
        folder.to_path_buf()
    };
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Refusal::NotAFolder);
    }
    if folder.to_str().is_none_or(|text| text.contains('\n')) {
        return Err(Refusal::UnreadableName);
    }
    Ok(folder)
}

/// A new entry for the settings. It receives no copy before
/// [`create_repository`] or [`open_repository`], and before the user confirmed
/// the recovery sheet.
pub fn destination(name: String, path: PathBuf, disk: DiskKind) -> io::Result<Destination> {
    let id = getrandom::u64().map_err(io::Error::other)?;
    Ok(Destination {
        id: format!("{id:016x}"),
        name,
        path,
        disk,
        added: Timestamp::now(),
        repository: None,
        sheet_confirmed: false,
    })
}

/// Creates the repository of a new destination with a password of its own,
/// and gives back the number to save in [`Destination::repository`].
///
/// The password is in the keyring, and read back, before the repository
/// exists: there is never a repository that nobody can open. Called again
/// after an interruption, it picks up where it was.
pub fn create_repository(
    places: &Places,
    settings: &Settings,
    destination: &Destination,
    cancel: &Cancel,
) -> Result<String, Failure> {
    let restic = Restic::find(settings.restic.as_deref())?;
    let password = match keyring::load(&destination.id) {
        Err(Failure::PasswordMissing) => {
            let password = Password::generate()?;
            keyring::store(&destination.id, &password)?;
            password
        }
        password => password?,
    };
    let repository = Repository {
        restic,
        address: destination.path.clone(),
        password,
        cache: places.restic_cache(),
    };
    if !repository::is_present(&destination.path) {
        repository.create(cancel)?;
    }
    repository.id(cancel)
}

/// Opens copies that exist already, made by this program on another computer
/// or by restic itself, with the password the user typed. The password goes to
/// the keyring once it works. Also the way back when the keyring lost it.
pub fn open_repository(
    places: &Places,
    settings: &Settings,
    destination: &Destination,
    password: Password,
    cancel: &Cancel,
) -> Result<String, Failure> {
    if !repository::is_present(&destination.path) {
        return Err(Failure::DestinationAbsent);
    }
    let repository = Repository {
        restic: Restic::find(settings.restic.as_deref())?,
        address: destination.path.clone(),
        password,
        cache: places.restic_cache(),
    };
    let id = repository.id(cancel)?;
    if destination
        .repository
        .as_ref()
        .is_some_and(|known| *known != id)
    {
        return Err(Failure::WrongRepository);
    }
    keyring::store(&destination.id, &repository.password)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_holds_something_gets_a_folder_inside() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let settings = Settings::default();
        let spot = |folder: &Path| inspect(folder, &settings).unwrap();

        let disk = root.join("disk");
        fs::create_dir(&disk).unwrap();
        assert_eq!(
            (spot(&disk).path, spot(&disk).existing),
            (disk.clone(), false)
        );

        fs::write(disk.join("photo.jpg"), "x").unwrap();
        let inside = disk.join(NAME);
        assert_eq!(
            (spot(&disk).path, spot(&disk).existing),
            (inside.clone(), false)
        );

        fs::create_dir_all(inside.join("keys")).unwrap();
        fs::write(inside.join("config"), "x").unwrap();
        assert_eq!(
            (spot(&disk).path, spot(&disk).existing),
            (inside.clone(), true)
        );
        assert_eq!(spot(&inside).path, inside);

        let used = Settings {
            destinations: vec![destination("a".into(), inside, DiskKind::AlwaysPlugged).unwrap()],
            ..Settings::default()
        };
        assert_eq!(inspect(&disk, &used), Err(Refusal::AlreadyUsed));
        assert_eq!(
            inspect(&root.join("none"), &settings),
            Err(Refusal::NotAFolder)
        );
        assert_eq!(
            inspect(&disk.join("photo.jpg"), &settings),
            Err(Refusal::NotAFolder)
        );
    }

    #[test]
    fn folders_do_not_overlap() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        for name in ["a/b", "ab"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let settings = Settings {
            folders: vec![root.join("a")],
            ..Settings::default()
        };

        let chosen = |name| folder_to_copy(&root.join(name), &settings);
        assert_eq!(chosen("a"), Err(Refusal::AlreadyCopied));
        assert_eq!(chosen("a/b"), Err(Refusal::AlreadyCopied));
        assert_eq!(chosen(""), Err(Refusal::AlreadyCopied));
        assert_eq!(chosen("ab"), Ok(root.join("ab")));
    }
}
