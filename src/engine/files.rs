//! The JSON files Providence keeps, read and written the same way everywhere.

use super::failure::Failure;
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize, Serializer};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Reads the file at `path`. A missing file is the default value; one that
/// cannot be read or parsed is an error, and is left as it is.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read(path) {
        Ok(json) => serde_json::from_slice(&json).map_err(io::Error::from),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
}

/// [`load`], with an error that names the file.
pub fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T, Failure> {
    load(path).map_err(|error| Failure::Unreadable {
        path: path.display().to_string(),
        detail: error.to_string(),
    })
}

/// Writes `value` to `path` without ever leaving a truncated file: the JSON
/// goes to a temporary file in the same folder, reaches the disk, then
/// replaces the old file in one rename.
pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write(path, value, true)
}

/// [`save`] without waiting for the disk, for a file that is worth nothing
/// after a power cut and is written several times a minute.
pub fn save_volatile<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write(path, value, false)
}

fn write<T: Serialize>(path: &Path, value: &T, sync: bool) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(value)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }

    // Two processes never write to the same temporary file.
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = private_file(&temporary)?;
        file.write_all(&json)?;
        if sync {
            file.sync_all()?;
        }
        fs::rename(&temporary, path)
    })();

    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Writes a path for the eyes only. One name that is not text would otherwise
/// keep the whole file from being written.
pub fn readable<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&path.to_string_lossy())
}

/// Can this path be written in the settings and found again there?
pub fn has_plain_name(path: &Path) -> bool {
    path.to_str().is_some_and(|text| {
        // What stands for bytes that are no text leads nowhere.
        let is_a_stand_in = text.contains(char::REPLACEMENT_CHARACTER);
        !text.contains('\n') && (!is_a_stand_in || path.symlink_metadata().is_ok())
    })
}

/// These files name the user's own, so other users cannot read them.
fn private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.write(true).create(true).truncate(true);
    open_private(&mut options, path)
}

/// Opens a file that other users cannot read, if this creates it.
pub fn open_private(options: &mut fs::OpenOptions, path: &Path) -> io::Result<fs::File> {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options.open(path)
}

/// Creates one folder that other users cannot open. An error if it exists.
pub fn create_private_folder(path: &Path) -> io::Result<()> {
    #[cfg_attr(not(unix), expect(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// The size and the dates of a file, which tell whether it is still the one that
/// was looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub size: u64,
    pub modified: Option<Timestamp>,
    /// Some files keep their size and their date when they change, such as the
    /// container of an encrypted disk. This date moves all the same. Unix only.
    pub changed: Option<Timestamp>,
}

impl Stamp {
    /// `None` when there is no such file.
    pub fn of(file: &Path) -> Option<Self> {
        let metadata = fs::metadata(file).ok()?;
        Some(Self {
            size: metadata.len(),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| Timestamp::try_from(time).ok()),
            changed: changed(&metadata),
        })
    }
}

#[cfg(unix)]
fn changed(metadata: &fs::Metadata) -> Option<Timestamp> {
    use std::os::unix::fs::MetadataExt;
    let nanoseconds = i32::try_from(metadata.ctime_nsec()).ok()?;
    Timestamp::new(metadata.ctime(), nanoseconds).ok()
}

#[cfg(not(unix))]
fn changed(_metadata: &fs::Metadata) -> Option<Timestamp> {
    None
}

/// Removes a file that may not be there.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Removes a folder with everything in it, even folders that forbid writing,
/// such as those of a Go module cache. A missing folder is fine.
pub fn remove_tree(folder: &Path) -> io::Result<()> {
    let removed = match fs::remove_dir_all(folder) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            allow_writing(folder)?;
            fs::remove_dir_all(folder)
        }
        result => result,
    };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(unix)]
fn allow_writing(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        // Not through a link, whose target is none of our business.
        if entry.file_type()?.is_dir() {
            allow_writing(&entry.path())?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn allow_writing(_folder: &Path) -> io::Result<()> {
    Ok(())
}

/// The one real address of something that exists: no symbolic link, no `..`,
/// no slash at the end. Two spellings of one folder then compare as equal.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    let real = path.canonicalize()?;
    // Windows answers `\\?\C:\Users`, which few programs understand.
    if cfg!(windows)
        && let Some(plain) = real.to_str().and_then(|text| text.strip_prefix(r"\\?\"))
        && !plain.starts_with("UNC")
    {
        return Ok(plain.into());
    }
    Ok(real)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn folders_that_forbid_writing_are_removed_too() {
        let root = tempfile::tempdir().unwrap();
        let kept = root.path().join("kept");
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("file"), "mine").unwrap();
        let folder = root.path().join("cache");
        fs::create_dir_all(folder.join("mod/v1")).unwrap();
        fs::write(folder.join("mod/v1/go.mod"), "x").unwrap();
        symlink(&kept, folder.join("mod/link")).unwrap();
        for part in ["mod/v1", "mod"] {
            fs::set_permissions(folder.join(part), fs::Permissions::from_mode(0o555)).unwrap();
        }

        remove_tree(&folder).unwrap();
        assert!(!folder.exists());
        assert!(kept.join("file").exists(), "a link is not followed");
        remove_tree(&folder).unwrap();
    }
}
