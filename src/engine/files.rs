//! The JSON files Providence keeps, read and written the same way everywhere.

use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// Reads the file at `path`. A missing file is the default value; one that
/// cannot be read or parsed is an error, and is left as it is.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read(path) {
        Ok(json) => serde_json::from_slice(&json).map_err(io::Error::from),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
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

    let temporary = path.with_extension("json.tmp");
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

/// These files name the user's own, so other users cannot read them.
fn private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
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

/// Removes a file that may not be there.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
