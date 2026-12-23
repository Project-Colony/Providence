//! The bin of the desktop, for a file that an old version takes the place of.
//!
//! Written here and not taken from a library: the old file reaches the bin from
//! another folder than the one it was in, and the bin must know the real one, or
//! its "put back" would lead nowhere. Undoing also needs to know exactly where the
//! file went.

use super::disk;
use super::files::{self, ExactPath};
use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Something in the bin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binned {
    /// The file itself, under the name the bin gave it.
    pub file: ExactPath,
    /// The note that says where it was.
    note: ExactPath,
}

impl Binned {
    /// It left the bin.
    pub fn forget(&self) -> io::Result<()> {
        files::remove(&self.note)
    }
}

/// Moves `file` to the bin as if it had been at `place`. An error when the disk it
/// is on has no bin, and the file is then still where it was. `home` is the bin of
/// the home folder.
pub fn send(home: &Path, file: &Path, place: &Path) -> io::Result<Binned> {
    /// Thousands of files may have the same name, such as `index.html`. Trying one
    /// number after the other would take longer for each of them.
    const TRIED: u32 = 50;
    let device = fs::symlink_metadata(file)?.dev();
    let (bin, written) = if device_of(home)? == device {
        (home.to_path_buf(), place.to_path_buf())
    } else {
        // Every other disk has its own, and the paths in it start at its root.
        let root = root_of(file, device)?;
        let bin = bin_of_disk(&root)?;
        let written = place.strip_prefix(&root).unwrap_or(place);
        (bin, written.to_path_buf())
    };
    for folder in [&bin, &bin.join("files"), &bin.join("info")] {
        match files::create_private_folder(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(folder)?;
                fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
            }
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
    }

    let name = place.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut number: u32 = 1;
    let binned = loop {
        // The note comes first: it reserves the name.
        let mut taken = name.to_os_string();
        match number {
            1 => {}
            2..=TRIED => taken.push(format!(".{number}")),
            _ => {
                let any = getrandom::u32().map_err(io::Error::other)?;
                taken.push(format!(".{any}"));
            }
        }
        let mut note = taken.clone();
        note.push(".trashinfo");
        let binned = Binned {
            file: bin.join("files").join(taken).into(),
            note: bin.join("info").join(note).into(),
        };
        let created =
            files::open_private(File::options().create_new(true).write(true), &binned.note);
        match created {
            Ok(mut note) => {
                let when = ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S");
                let text = format!(
                    "[Trash Info]\nPath={}\nDeletionDate={when}\n",
                    escaped(&written)
                );
                if let Err(error) = note
                    .write_all(text.as_bytes())
                    .and_then(|()| note.sync_all())
                {
                    let _ = binned.forget();
                    return Err(error);
                }
                break binned;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && number < 2 * TRIED => {
                number += 1;
            }
            Err(error) => return Err(error),
        }
    };
    let moved = files::move_new(file, &binned.file);
    if moved.is_err() {
        let _ = binned.forget();
    }
    moved.map(|()| binned)
}

/// The disk of a folder, or of the closest one above it that exists.
fn device_of(folder: &Path) -> io::Result<u64> {
    let there = folder.ancestors().find_map(|one| fs::metadata(one).ok());
    there
        .map(|metadata| metadata.dev())
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// The folder a disk is mounted on.
fn root_of(file: &Path, device: u64) -> io::Result<PathBuf> {
    let points = disk::mount_points();
    let is_root = |one: &&Path| {
        points.contains(*one) && fs::metadata(one).is_ok_and(|there| there.dev() == device)
    };
    let root = file.ancestors().skip(1).find(is_root);
    root.map(Path::to_path_buf)
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// The folder shared by all users if the administrator made one, as long as nobody
/// can play with it, or the one of this user.
fn bin_of_disk(root: &Path) -> io::Result<PathBuf> {
    const STICKY: u32 = 0o1000;
    let user = rustix::process::getuid().as_raw();
    let shared = root.join(".Trash");
    let is_safe = fs::symlink_metadata(&shared)
        .is_ok_and(|one| one.is_dir() && one.permissions().mode() & STICKY != 0);
    if is_safe {
        return Ok(shared.join(user.to_string()));
    }
    let own = root.join(format!(".Trash-{user}"));
    match fs::symlink_metadata(&own) {
        Ok(there) if !there.is_dir() || there.uid() != user => {
            Err(io::ErrorKind::PermissionDenied.into())
        }
        _ => Ok(own),
    }
}

/// A path as the notes of the bin write it.
fn escaped(path: &Path) -> String {
    let mut escaped = String::new();
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(byte) {
            escaped.push(char::from(*byte));
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bin_knows_where_a_file_was() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let home = root.join("data/Trash");
        for content in ["first", "second"] {
            fs::write(root.join("swapped"), content).unwrap();
            let place = Path::new("/home/ada/été 100%.txt");
            let binned = send(&home, &root.join("swapped"), place).unwrap();
            assert_eq!(fs::read_to_string(&binned.file).unwrap(), content);
            let note = fs::read_to_string(&binned.note).unwrap();
            assert!(
                note.starts_with(
                    "[Trash Info]\nPath=/home/ada/%C3%A9t%C3%A9%20100%25.txt\nDeletionDate=2"
                ),
                "{note}"
            );
        }
        let names = |folder: &str| {
            let mut names: Vec<_> = fs::read_dir(home.join(folder))
                .unwrap()
                .map(|one| one.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names("files"), ["été 100%.txt", "été 100%.txt.2"]);
        assert_eq!(
            names("info"),
            ["été 100%.txt.2.trashinfo", "été 100%.txt.trashinfo"]
        );
        let mode = fs::metadata(home.join("files"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn there_is_a_place_for_any_number_of_files_of_one_name() {
        let root = tempfile::tempdir().unwrap();
        let (home, file) = (root.path().join("Trash"), root.path().join("index.html"));
        for _ in 0..70 {
            fs::write(&file, "x").unwrap();
            send(&home, &file, &file).unwrap();
        }
        let all = fs::read_dir(home.join("files")).unwrap().count();
        assert_eq!(all, 70);
    }

    #[test]
    fn a_file_that_cannot_go_there_stays() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::write(root.join("kept"), "mine").unwrap();
        fs::write(root.join("Trash"), "not a folder").unwrap();
        assert!(send(&root.join("Trash"), &root.join("kept"), Path::new("/a")).is_err());
        assert_eq!(fs::read_to_string(root.join("kept")).unwrap(), "mine");
    }
}
