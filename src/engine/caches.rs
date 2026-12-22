//! A walk through the chosen folders before a copy: how much there is, and
//! which cache folders restic will leave out.
//!
//! restic says nothing about what it skips, and `CACHEDIR.TAG` proves little:
//! some tools put it in folders the user would want back. So the skipped
//! folders are always listed with their size.

use super::files;
use super::places::Places;
use super::restic::Cancel;
use super::settings::Settings;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const TAG_FILE: &str = "CACHEDIR.TAG";
/// The only content that makes the file a tag, <https://bford.info/cachedir/>.
/// restic checks it too.
const SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

/// What the chosen folders hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scan {
    /// What will be copied.
    pub files: u64,
    pub bytes: u64,
    /// What will not, the largest first.
    pub caches: Vec<SkippedCache>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedCache {
    pub path: PathBuf,
    pub files: u64,
    pub bytes: u64,
}

impl Scan {
    /// The result of the last scan, empty before the first one.
    pub fn load(places: &Places) -> io::Result<Self> {
        files::load(&places.scan())
    }

    pub fn save(&self, places: &Places) -> io::Result<()> {
        files::save(&places.scan(), self)
    }

    /// The skipped caches the user has not been told about yet.
    pub fn unseen<'a>(&'a self, settings: &'a Settings) -> impl Iterator<Item = &'a SkippedCache> {
        self.caches
            .iter()
            .filter(|cache| !settings.seen_caches.contains(&cache.path))
    }
}

/// Walks through the chosen folders. A folder that cannot be read counts for
/// nothing here; the copy itself reports it. `None` when cancelled.
pub fn scan(settings: &Settings, cancel: &Cancel, mut on_files: impl FnMut(u64)) -> Option<Scan> {
    let mut scan = Scan::default();
    let mut folders: Vec<PathBuf> = settings.folders.clone();
    let own = own_folders(settings);

    while let Some(folder) = folders.pop() {
        if cancel.is_stopped() {
            return None;
        }
        if settings.skip_caches && is_cache(&folder) {
            scan.caches.push(measure(folder, cancel)?);
            continue;
        }
        for (path, metadata) in entries(&folder) {
            if is_left_out(settings, &own, &path) {
                continue;
            }
            if metadata.is_dir() {
                folders.push(path);
            } else if metadata.is_file() {
                scan.files += 1;
                scan.bytes += metadata.len();
            }
        }
        on_files(scan.files);
    }

    scan.caches
        .sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    // Two chosen folders, one inside the other, find the same cache twice.
    scan.caches.dedup();
    Some(scan)
}

/// Is there a file to copy in `folder`? Stops at the first one.
pub fn holds_a_file(folder: &Path, settings: &Settings, cancel: &Cancel) -> bool {
    let own = own_folders(settings);
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if cancel.is_stopped() {
            return false;
        }
        if settings.skip_caches && is_cache(&folder) {
            continue;
        }
        for (path, metadata) in entries(&folder) {
            if is_left_out(settings, &own, &path) {
                continue;
            }
            if metadata.is_file() {
                return true;
            }
            if metadata.is_dir() {
                folders.push(path);
            }
        }
    }
    false
}

/// The folders of the copies, which are never copied themselves.
pub fn own_folders(settings: &Settings) -> Vec<PathBuf> {
    settings
        .destinations
        .iter()
        .map(|one| files::real_path(&one.path).unwrap_or_else(|_| one.path.clone()))
        .collect()
}

fn is_left_out(settings: &Settings, own: &[PathBuf], path: &Path) -> bool {
    settings.exclusions.iter().any(|rule| rule.covers(path)) || own.iter().any(|one| one == path)
}

/// The size of a skipped folder, without the tag itself, which restic keeps.
fn measure(cache: PathBuf, cancel: &Cancel) -> Option<SkippedCache> {
    let (mut files, mut bytes) = (0, 0);
    let mut folders = vec![cache.clone()];
    while let Some(folder) = folders.pop() {
        if cancel.is_stopped() {
            return None;
        }
        for (path, metadata) in entries(&folder) {
            if metadata.is_dir() {
                folders.push(path);
            } else if metadata.is_file() && path != cache.join(TAG_FILE) {
                files += 1;
                bytes += metadata.len();
            }
        }
    }
    Some(SkippedCache {
        path: cache,
        files,
        bytes,
    })
}

/// The entries of a folder that can be read. Symbolic links are never followed.
fn entries(folder: &Path) -> impl Iterator<Item = (PathBuf, fs::Metadata)> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
}

fn is_cache(folder: &Path) -> bool {
    let mut start = [0; SIGNATURE.len()];
    let tag = folder.join(TAG_FILE);
    // A named pipe called CACHEDIR.TAG would block the walk for ever.
    fs::symlink_metadata(&tag).is_ok_and(|metadata| metadata.is_file())
        && File::open(tag).is_ok_and(|mut file| file.read_exact(&mut start).is_ok())
        && start == SIGNATURE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::exclusion::Exclusion;

    #[test]
    fn caches_are_listed_with_their_size() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let write = |path: &str, content: &[u8]| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write("docs/a.txt", b"hello");
        write("docs/big.iso", &[0; 100]);
        write("docs/old/b.txt", b"b");
        write("project/target/CACHEDIR.TAG", SIGNATURE);
        write("project/target/debug/x", &[0; 40]);
        write("project/main.rs", b"fn");
        write("project/fake/CACHEDIR.TAG", b"not a tag");

        let mut settings = Settings {
            folders: vec![root.join("docs"), root.join("project")],
            exclusions: vec![
                Exclusion::parse("*.iso").unwrap(),
                Exclusion::parse(root.join("docs/old").to_str().unwrap()).unwrap(),
            ],
            ..Settings::default()
        };
        let result = scan(&settings, &Cancel::default(), |_| {}).unwrap();

        assert_eq!((result.files, result.bytes), (3, 5 + 2 + 9));
        let target = SkippedCache {
            path: root.join("project/target"),
            files: 1,
            bytes: 40,
        };
        assert_eq!(result.caches, std::slice::from_ref(&target));
        assert_eq!(result.unseen(&settings).count(), 1);
        settings.seen_caches.push(target.path);
        assert_eq!(result.unseen(&settings).count(), 0);

        settings.skip_caches = false;
        let everything = scan(&settings, &Cancel::default(), |_| {}).unwrap();
        assert_eq!((everything.files, everything.caches.len()), (5, 0));

        let cancel = Cancel::default();
        cancel.stop();
        assert_eq!(scan(&settings, &cancel, |_| {}), None);
    }
}
