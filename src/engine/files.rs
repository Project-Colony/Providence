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
    write(path, &serde_json::to_vec_pretty(value)?, true)
}

/// [`save`] without the spaces, for a file that may name a hundred thousand others.
pub fn save_compact<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write(path, &serde_json::to_vec(value)?, true)
}

/// [`save`] without waiting for the disk, for a file that is worth nothing
/// after a power cut and is written several times a minute.
pub fn save_volatile<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write(path, &serde_json::to_vec_pretty(value)?, false)
}

/// Writes a file that only the user can read, whole or not at all. `sync` waits until it
/// has reached the disk.
pub fn write(path: &Path, content: &[u8], sync: bool) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }

    // Two processes never write to the same temporary file.
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = private_file(&temporary)?;
        file.write_all(content)?;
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

/// A path that is written exactly, for a file only a program reads. A name on Linux
/// is any bytes, and JSON holds text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactPath(pub PathBuf);

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Written {
    Text(String),
    Bytes(Vec<u8>),
}

impl std::ops::Deref for ExactPath {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for ExactPath {
    fn as_ref(&self) -> &Path {
        self
    }
}

impl From<PathBuf> for ExactPath {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl Serialize for ExactPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[cfg(unix)]
        if self.0.to_str().is_none() {
            use std::os::unix::ffi::OsStrExt;
            let bytes = self.0.as_os_str().as_bytes().to_vec();
            return Written::Bytes(bytes).serialize(serializer);
        }
        Written::Text(self.0.to_string_lossy().into_owned()).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ExactPath {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(match Written::deserialize(deserializer)? {
            Written::Text(text) => text.into(),
            #[cfg(unix)]
            Written::Bytes(bytes) => {
                use std::os::unix::ffi::OsStringExt;
                std::ffi::OsString::from_vec(bytes).into()
            }
            #[cfg(not(unix))]
            Written::Bytes(bytes) => String::from_utf8_lossy(&bytes).into_owned().into(),
        }))
    }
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

/// Opens a plain file to read it. Anything else is an error, and at once: opening a
/// named pipe would wait for someone at its other end.
pub fn open_plain(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        let flags = rustix::fs::OFlags::NONBLOCK.bits();
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, flags.cast_signed());
    }
    let file = options.open(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::ErrorKind::InvalidInput.into())
    }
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
        Some(Self::from(&fs::metadata(file).ok()?))
    }
}

impl From<&fs::Metadata> for Stamp {
    fn from(metadata: &fs::Metadata) -> Self {
        Self {
            size: metadata.len(),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| Timestamp::try_from(time).ok()),
            changed: changed(metadata),
        }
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

/// Gives something another name, only if nothing has that name.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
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

/// [`rename_new`], for folders that forbid writing too: going to another folder is a
/// change to them.
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    match rename_new(from, to) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            let there = fs::symlink_metadata(from)?;
            if !there.is_dir() {
                return Err(error);
            }
            allow(from)?;
            let moved = rename_new(from, to);
            fs::set_permissions(if moved.is_ok() { to } else { from }, there.permissions())?;
            moved
        }
        moved => moved,
    }
}

/// Lets this user do everything in a folder.
#[cfg(unix)]
pub fn allow(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(folder)?.permissions().mode();
    fs::set_permissions(folder, fs::Permissions::from_mode(mode | 0o700))
}

#[cfg(not(unix))]
pub fn allow(_folder: &Path) -> io::Result<()> {
    Ok(())
}

/// Can this user make something new in a folder?
#[cfg(unix)]
pub fn may_write_in(folder: &Path) -> bool {
    use rustix::fs::{Access, access};
    access(folder, Access::WRITE_OK | Access::EXEC_OK).is_ok()
}

/// The rights of Windows are not that simple: trying is the only way to know.
#[cfg(not(unix))]
pub fn may_write_in(_folder: &Path) -> bool {
    true
}

/// Puts each of two files, folders or links in the place of the other, in one step:
/// at no moment is one of the two places empty. An error where the file system
/// cannot do that.
#[cfg(target_os = "linux")]
pub fn swap(one: &Path, other: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, one, CWD, other, RenameFlags::EXCHANGE)?)
}

#[cfg(not(target_os = "linux"))]
pub fn swap(_one: &Path, _other: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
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
    fn any_name_survives_a_trip_through_json() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        for name in [b"/a/plain ".as_slice(), b"/a/caf\xe9\xff\n"] {
            let path = ExactPath(Path::new(OsStr::from_bytes(name)).into());
            let json = serde_json::to_string(&path).unwrap();
            assert_eq!(serde_json::from_str::<ExactPath>(&json).unwrap(), path);
        }
    }

    #[test]
    fn a_named_pipe_is_not_waited_for() {
        let root = tempfile::tempdir().unwrap();
        let pipe = root.path().join("notes.txt");
        // Without anyone at its other end, a plain `open` never returns.
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        assert!(open_plain(&pipe).is_err());
        assert!(open_plain(root.path()).is_err(), "a folder");
        fs::write(root.path().join("file"), "x").unwrap();
        symlink("file", root.path().join("link")).unwrap();
        assert!(open_plain(&root.path().join("link")).is_ok());
    }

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
