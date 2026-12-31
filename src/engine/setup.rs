//! Adding a destination: looking at the chosen folder, creating the repository
//! or opening the one that is there, and keeping its password.
//!
//! This is the only place that creates a repository. A scheduled pass never
//! does: an unplugged disk must not end with a new empty repository inside its
//! mount point.

use super::address::Address;
use super::disk::{self, Space};
use super::exclusion::Exclusion;
use super::failure::Failure;
use super::files;
use super::keyring;
use super::password::Password;
use super::places::Places;
use super::repository::{self, Repository};
use super::restic::{Cancel, Restic};
use super::settings::{Destination, DiskKind, Settings};
use super::ssh::{self, Server};
use crate::NAME;
use jiff::Timestamp;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// What a folder chosen for the copies turns out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    /// Where the copies go: on a server, in the folder, or in a new one inside it when it
    /// already holds something else.
    pub address: Address,
    /// Copies are there already, and their password will be asked for.
    pub existing: bool,
    /// A guess the user can change.
    pub disk: DiskKind,
    /// The copies would die with the files, on the same disk.
    pub same_disk: bool,
    pub space: Option<Space>,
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
    /// Not something that can be left out: neither an address nor a name.
    NotARule,
    /// A folder to leave out, with a chosen folder in it.
    HoldsAChosenFolder,
}

/// Are there copies in this folder, or where Providence puts them inside it?
pub fn has_copies(folder: &Path) -> bool {
    repository::is_present(folder) || repository::is_present(&folder.join(NAME))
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
    let is_it = |other: &Destination| other.address.folder() == Some(path.as_path());
    if settings.destinations.iter().any(is_it) {
        return Err(Refusal::AlreadyUsed);
    }

    let nearest = path.ancestors().find(|folder| folder.is_dir());
    let of_copies = nearest.and_then(disk::of);
    let same_disk = nearest.is_some_and(|nearest| {
        let mut folders = settings.folders.iter();
        folders.any(|folder| disk::is_shared(nearest, folder))
    });
    Ok(Spot {
        disk: match &of_copies {
            Some(disk) if disk.removable => DiskKind::Removable,
            _ => DiskKind::AlwaysPlugged,
        },
        same_disk,
        space: nearest.and_then(disk::space),
        address: path.into(),
        existing,
    })
}

/// Looks at a folder of a server the user recognised. Writes nothing, neither there nor
/// here.
pub fn inspect_server(
    places: &Places,
    settings: &Settings,
    server: &Server,
    cancel: &Cancel,
) -> Result<Spot, Failure> {
    let space = ssh::probe(server, &places.ssh(), cancel)?;
    // Any password says whether there is something to open.
    let restic = Restic::find(settings.restic.as_deref())?;
    let address = Address::from(server.clone());
    let password = Password::generate()?;
    let existing = match Repository::new(places, restic, &address, password).id(cancel) {
        Err(Failure::NotOnServer) => false,
        Ok(_) | Err(Failure::WrongPassword) => true,
        Err(failure) => return Err(failure),
    };
    Ok(Spot {
        address,
        existing,
        disk: DiskKind::AlwaysPlugged,
        same_disk: false,
        space,
    })
}

/// Is this folder of a server a destination already?
pub fn is_used(server: &Server, settings: &Settings) -> bool {
    let mut servers = settings
        .destinations
        .iter()
        .filter_map(|one| one.address.server());
    servers.any(|other| other.is_same(server))
}

/// Checks a folder to protect, and gives back the path to keep.
pub fn folder_to_copy(folder: &Path, settings: &Settings) -> Result<PathBuf, Refusal> {
    let folder = plain_folder(folder)?;
    let overlaps = |other: &PathBuf| other.starts_with(&folder) || folder.starts_with(other);
    if settings.folders.iter().any(overlaps) {
        return Err(Refusal::AlreadyCopied);
    }
    let of_copies = |other: &Destination| {
        let copies = other.address.folder();
        copies.is_some_and(|copies| folder.starts_with(copies))
    };
    if settings.destinations.iter().any(of_copies) {
        return Err(Refusal::AlreadyUsed);
    }
    Ok(folder)
}

/// Checks something typed to be left out, and gives back the rule to keep.
pub fn rule_to_leave_out(text: &str, settings: &Settings) -> Result<Exclusion, Refusal> {
    let path = Path::new(text.trim());
    if path.is_absolute() {
        return path_to_leave_out(path, settings);
    }
    Exclusion::parse(text).ok_or(Refusal::NotARule)
}

/// [`rule_to_leave_out`] for a file or a folder that was picked.
pub fn path_to_leave_out(path: &Path, settings: &Settings) -> Result<Exclusion, Refusal> {
    // The folders are kept under their real address, so this one must be too.
    // Not further than its parent: a link is left out, not what it leads to.
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Refusal::NotARule);
    };
    let parent = files::real_path(parent).unwrap_or_else(|_| parent.to_path_buf());
    let rule = Exclusion::of_path(&parent.join(name)).ok_or(Refusal::UnreadableName)?;
    if settings.folders.iter().any(|folder| rule.holds(folder)) {
        return Err(Refusal::HoldsAChosenFolder);
    }
    Ok(rule)
}

/// A folder that exists, under its real address: restic copies a symbolic link
/// and not what is behind it.
fn plain_folder(folder: &Path) -> Result<PathBuf, Refusal> {
    if !folder.is_absolute() {
        return Err(Refusal::NotAFolder);
    }
    let folder = files::real_path(folder).map_err(|_| Refusal::NotAFolder)?;
    if !folder.is_dir() {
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
pub fn destination(
    name: String,
    address: impl Into<Address>,
    disk: DiskKind,
) -> io::Result<Destination> {
    let id = getrandom::u64().map_err(io::Error::other)?;
    Ok(Destination {
        id: format!("{id:016x}"),
        name,
        address: address.into(),
        disk,
        added: Timestamp::now(),
        repository: None,
        sheet_confirmed: false,
        practice: Default::default(),
        volume: None,
    })
}

/// Creates the repository of a new destination with a password of its own,
/// and gives back the number to save in [`Destination::repository`].
///
/// The password is in the keyring, and read back, before the repository
/// exists: there is never a repository that nobody can open. Called again
/// after an interruption, it picks up where it was: with the same password,
/// and with a new repository if the first one never got further than its key.
pub fn create_repository(
    places: &Places,
    settings: &Settings,
    destination: &Destination,
    cancel: &Cancel,
) -> Result<String, Failure> {
    let restic = Restic::find(settings.restic.as_deref())?;
    let password = match keyring::load(&destination.id, cancel) {
        Err(Failure::PasswordMissing) => {
            let password = Password::generate()?;
            keyring::store(&destination.id, &password)?;
            password
        }
        password => password?,
    };
    let repository = Repository::new(places, restic, &destination.address, password);
    match destination.address.folder() {
        Some(folder) if repository::is_present(folder) => {}
        Some(folder) => {
            repository::clear_unborn(folder)?;
            repository.create(cancel)?;
        }
        None => match (repository.id(cancel), destination.address.server()) {
            (Err(Failure::NotOnServer), Some(server)) => {
                ssh::clear_unborn(server, &repository.keys, cancel)?;
                repository.create(cancel)?;
            }
            (number, _) => return number,
        },
    }
    repository.id(cancel)
}

/// Copies that were there already, once their password opened them.
#[derive(Debug, Clone)]
pub struct Opened {
    /// The number to save in [`Destination::repository`].
    pub number: String,
    /// The settings of the computer that made them, when they were asked for.
    pub settings: Option<Settings>,
}

/// Opens copies that exist already, made by this program on another computer
/// or by restic itself, with the password the user typed. The password goes to
/// the keyring once it works. Also the way back when the keyring lost it.
///
/// `is_new_here` looks for the settings in the copies too.
pub fn open_repository(
    places: &Places,
    settings: &Settings,
    destination: &Destination,
    typed: &str,
    is_new_here: bool,
    cancel: &Cancel,
) -> Result<Opened, Failure> {
    let (repository, number) = open_with(places, settings, destination, typed, cancel)?;
    keyring::store(&destination.id, &repository.password)?;
    let found = if is_new_here {
        repository.settings(cancel).unwrap_or_else(|failure| {
            // They are a help. The copies are open without them.
            tracing::warn!("cannot look for settings in the copies: {failure:?}");
            None
        })
    } else {
        None
    };
    Ok(Opened {
        number,
        settings: found,
    })
}

/// Does the password on the sheet still open the copies? The keyring takes no
/// part in it: only the disk can tell.
pub fn try_sheet(
    places: &Places,
    settings: &Settings,
    destination: &Destination,
    typed: &str,
    cancel: &Cancel,
) -> Result<(), Failure> {
    open_with(places, settings, destination, typed, cancel).map(drop)
}

/// The repository, opened with what the user typed, and its number.
fn open_with(
    places: &Places,
    settings: &Settings,
    destination: &Destination,
    typed: &str,
    cancel: &Cancel,
) -> Result<(Repository, String), Failure> {
    if !destination.address.is_there() {
        return Err(Failure::DestinationAbsent);
    }
    let restic = Restic::find(settings.restic.as_deref())?;
    if let Some(server) = destination.address.server() {
        // Before the password: it would not be to blame.
        ssh::probe(server, &places.ssh(), cancel)?;
    }
    for password in Password::readings(typed) {
        let repository = Repository::new(places, restic.clone(), &destination.address, password);
        let number = match repository.id(cancel) {
            Err(Failure::WrongPassword) => continue,
            number => number?,
        };
        let known = destination.repository.as_ref();
        if known.is_some_and(|known| *known != number) {
            return Err(Failure::WrongRepository);
        }
        return Ok((repository, number));
    }
    Err(Failure::WrongPassword)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_holds_something_gets_a_folder_inside() {
        let root = tempfile::tempdir().unwrap();
        let root = files::real_path(root.path()).unwrap();
        let settings = Settings::default();
        let spot = |folder: &Path| inspect(folder, &settings).unwrap();

        let disk = root.join("disk");
        fs::create_dir(&disk).unwrap();
        assert_eq!(
            (spot(&disk).address, spot(&disk).existing),
            (disk.clone().into(), false)
        );

        fs::write(disk.join("photo.jpg"), "x").unwrap();
        let inside = disk.join(NAME);
        assert_eq!(
            (spot(&disk).address, spot(&disk).existing),
            (inside.clone().into(), false)
        );

        fs::create_dir_all(inside.join("keys")).unwrap();
        fs::write(inside.join("config"), "x").unwrap();
        assert_eq!(
            (spot(&disk).address, spot(&disk).existing),
            (inside.clone().into(), true)
        );
        assert_eq!(spot(&inside).address, inside.clone().into());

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

    /// On every system, also where nothing tells one disk from another.
    #[test]
    fn copies_beside_the_files_are_seen() {
        let root = tempfile::tempdir().unwrap();
        let root = files::real_path(root.path()).unwrap();
        let (files, copies) = (root.join("files"), root.join("copies"));
        fs::create_dir(&files).unwrap();
        fs::create_dir(&copies).unwrap();
        let mut settings = Settings::default();
        assert!(!inspect(&copies, &settings).unwrap().same_disk);
        settings.folders = vec![root.join("gone")];
        assert!(!inspect(&copies, &settings).unwrap().same_disk);
        settings.folders.push(files);
        assert!(inspect(&copies, &settings).unwrap().same_disk);
    }

    #[test]
    fn folders_do_not_overlap() {
        let root = tempfile::tempdir().unwrap();
        let root = files::real_path(root.path()).unwrap();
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

    /// `is_symlink` follows a link whose name ends with a slash, and restic then
    /// copied the link alone.
    #[cfg(unix)]
    #[test]
    fn one_folder_has_one_address_however_it_is_typed() {
        let root = tempfile::tempdir().unwrap();
        let root = files::real_path(root.path()).unwrap();
        fs::create_dir_all(root.join("files/a")).unwrap();
        std::os::unix::fs::symlink(root.join("files"), root.join("link")).unwrap();
        let settings = Settings::default();

        for typed in [
            "files",
            "files/",
            "files/a/..",
            "link",
            "link/",
            "./files//",
        ] {
            let typed = format!("{}/{typed}", root.display());
            let folder = folder_to_copy(Path::new(&typed), &settings).unwrap();
            assert_eq!(
                folder.as_os_str(),
                root.join("files").as_os_str(),
                "{typed}"
            );
            let spot = inspect(Path::new(&typed), &settings).unwrap();
            assert_eq!(
                spot.address,
                root.join("files").join(NAME).into(),
                "{typed}"
            );
        }
        assert_eq!(
            folder_to_copy(Path::new("files"), &settings),
            Err(Refusal::NotAFolder)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_rule_never_covers_a_chosen_folder() {
        let root = tempfile::tempdir().unwrap();
        let root = files::real_path(root.path()).unwrap();
        fs::create_dir_all(root.join("files/build/docs")).unwrap();
        std::os::unix::fs::symlink(root.join("files"), root.join("link")).unwrap();
        let mut settings = Settings {
            folders: vec![root.join("files/build")],
            ..Settings::default()
        };
        let rule = |path: &str, settings: &Settings| {
            let text = format!("{}/{path}", root.display());
            rule_to_leave_out(&text, settings).map(|rule| rule.as_str().to_string())
        };

        for around in ["files/build", "files/build/", "files", "link/build"] {
            assert_eq!(rule(around, &settings), Err(Refusal::HoldsAChosenFolder));
        }
        let docs = root.join("files/build/docs").display().to_string();
        assert_eq!(rule("link/build/docs/", &settings), Ok(docs));
        assert_eq!(
            rule_to_leave_out("build", &settings).unwrap().as_str(),
            "build"
        );
        assert_eq!(rule_to_leave_out("a/b", &settings), Err(Refusal::NotARule));

        let copies = destination("d".into(), root.join("files"), DiskKind::Removable);
        settings.folders.clear();
        settings.destinations = vec![copies.unwrap()];
        assert_eq!(
            folder_to_copy(&root.join("files/build"), &settings),
            Err(Refusal::AlreadyUsed)
        );
    }
}
