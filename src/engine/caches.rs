//! A walk through the chosen folders before a copy: how much there is, what
//! restic will leave out, and what it will copy without need.
//!
//! restic says nothing about what it skips, and `CACHEDIR.TAG` proves little:
//! some tools put it in folders the user would want back. So the skipped
//! folders are always listed with their size.

use super::exclusion::Exclusion;
use super::files;
use super::places::Places;
use super::put_back::is_work_folder;
use super::rebuildable::{Known, Tool};
use super::repository::path_in_copy;
use super::restic::Cancel;
use super::settings::Settings;
use super::sources::{Source, Sources};
use super::steam;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const TAG_FILE: &str = "CACHEDIR.TAG";
/// The only content that makes the file a tag, <https://bford.info/cachedir/>.
/// restic checks it too.
const SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";
/// More links than this lead to the same few places.
const LINKS: usize = 100;

/// What the chosen folders hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scan {
    /// When it was made. Unknown for the scans of 0.1.0.
    pub at: Option<Timestamp>,
    /// What will be copied.
    pub files: u64,
    pub bytes: u64,
    /// What will not, the largest first.
    pub caches: Vec<SkippedCache>,
    /// What each rule of the user leaves out.
    pub rules: Vec<ByRule>,
    /// What games make again in the folders of their saves.
    pub games: Amount,
    /// The links that lead out of the chosen folders: restic copies the link and
    /// not what it shows.
    pub links: Vec<Link>,
    /// What is copied and could be made again.
    pub rebuildable: Vec<Rebuildable>,
}

/// What the user had asked to leave out when a copy was made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wishes {
    pub exclusions: Vec<Exclusion>,
    pub skip_caches: bool,
    pub kept_caches: Vec<PathBuf>,
}

impl Wishes {
    pub fn of(settings: &Settings) -> Self {
        Self {
            exclusions: settings.exclusions.clone(),
            skip_caches: settings.skip_caches,
            kept_caches: settings.kept_caches.clone(),
        }
    }
}

/// A number of files and their size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedCache {
    #[serde(serialize_with = "files::readable")]
    pub path: PathBuf,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByRule {
    pub rule: Exclusion,
    pub files: u64,
    pub bytes: u64,
    /// The files of each source it leaves something out of, by path inside a
    /// copy.
    #[serde(default)]
    pub by_source: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    #[serde(serialize_with = "files::readable")]
    pub path: PathBuf,
    /// Its real address.
    #[serde(serialize_with = "files::readable")]
    pub target: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rebuildable {
    #[serde(serialize_with = "files::readable")]
    pub path: PathBuf,
    pub tool: Tool,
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

    /// How many files stay out of the copies because of what the user asked since
    /// `before`, for each of the `sources`, by path inside a copy. They are no
    /// loss there, and explain nothing anywhere else.
    pub fn newly_left_out(&self, before: &Wishes, sources: &[PathBuf]) -> BTreeMap<String, u64> {
        let mut left_out: BTreeMap<String, u64> = BTreeMap::new();
        let rules = self.rules.iter();
        for one in rules.filter(|one| !before.exclusions.contains(&one.rule)) {
            for (source, files) in &one.by_source {
                *left_out.entry(source.clone()).or_default() += files;
            }
        }
        let was_kept = |cache: &&SkippedCache| {
            let mut kept = before.kept_caches.iter();
            !before.skip_caches || kept.any(|one| cache.path.starts_with(one))
        };
        for cache in self.caches.iter().filter(was_kept) {
            let around = sources.iter().filter(|one| cache.path.starts_with(one));
            for source in around {
                *left_out.entry(path_in_copy(source)).or_default() += cache.files;
            }
        }
        left_out
    }

    /// The skipped caches the user has not been told about yet.
    pub fn unseen<'a>(&'a self, settings: &'a Settings) -> impl Iterator<Item = &'a SkippedCache> {
        self.caches
            .iter()
            .filter(|cache| !settings.seen_caches.contains(&cache.path))
    }
}

impl ByRule {
    fn new(rule: &Exclusion) -> Self {
        Self {
            rule: rule.clone(),
            files: 0,
            bytes: 0,
            by_source: BTreeMap::new(),
        }
    }

    fn add(&mut self, source: &Source, amount: Amount) {
        self.files += amount.files;
        self.bytes += amount.bytes;
        *self
            .by_source
            .entry(path_in_copy(&source.path))
            .or_default() += amount.files;
    }
}

impl Amount {
    pub fn add(&mut self, other: Self) {
        self.files += other.files;
        self.bytes += other.bytes;
    }
}

/// Walks through the chosen folders. A folder that cannot be read counts for
/// nothing here; the copy itself reports it. `None` when cancelled.
pub fn scan(settings: &Settings, cancel: &Cancel, on_files: impl FnMut(u64)) -> Option<Scan> {
    let sources = Sources::of(settings);
    scan_with(settings, &sources, &Known::of_user(), cancel, on_files)
}

fn scan_with(
    settings: &Settings,
    sources: &Sources,
    known: &Known,
    cancel: &Cancel,
    mut on_files: impl FnMut(u64),
) -> Option<Scan> {
    let left_out = LeftOut::new(settings, &sources.present);
    let mut scan = Scan::default();
    let mut rules: Vec<ByRule> = settings.exclusions.iter().map(ByRule::new).collect();
    let mut links: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    let is_root = |folder: &PathBuf| sources.present.iter().any(|one| one.path == *folder);
    // Each folder with the source it is in.
    let roots = sources.present.iter();
    let mut folders: Vec<(PathBuf, &Source)> = roots.map(|one| (one.path.clone(), one)).collect();

    while let Some((folder, source)) = folders.pop() {
        if cancel.is_stopped() {
            return None;
        }
        if left_out.is_cache(&folder) {
            let Amount { files, bytes } = measure(&folder, cancel)?;
            // Without the tag itself, which restic keeps.
            let tag = fs::metadata(folder.join(TAG_FILE)).map_or(0, |tag| tag.len());
            scan.caches.push(SkippedCache {
                path: folder,
                files: files.saturating_sub(1),
                bytes: bytes.saturating_sub(tag),
            });
            continue;
        }
        let entries: Vec<_> = entries(&folder).collect();
        let names: Vec<_> = entries
            .iter()
            .filter_map(|(path, _)| path.file_name())
            .collect();
        // What the user chose by hand is not to be left out.
        if let Some(tool) = known.tool(&folder, &names).filter(|_| !is_root(&folder)) {
            // The few things in it that are left out count too: they are no
            // reason to walk through it twice.
            let amount = measure(&folder, cancel)?;
            scan.files += amount.files;
            scan.bytes += amount.bytes;
            scan.rebuildable.push(Rebuildable {
                path: folder,
                tool,
                files: amount.files,
                bytes: amount.bytes,
            });
            on_files(scan.files);
            continue;
        }
        for (path, metadata) in entries {
            if let Some(why) = left_out.why(&path) {
                let amount = if metadata.is_dir() {
                    measure(&path, cancel)?
                } else {
                    amount_of(&metadata)
                };
                match why {
                    Why::Rule(index) => rules[index].add(source, amount),
                    Why::Game => scan.games.add(amount),
                    Why::Own => {}
                }
            } else if metadata.is_dir() {
                folders.push((path, source));
            } else if metadata.is_file() {
                scan.files += 1;
                scan.bytes += metadata.len();
            } else if metadata.is_symlink()
                // Links in the prefix of a game lead to the home folder, by the
                // dozen.
                && source.game.is_none()
                && links.len() < LINKS
                && let Some(target) = left_out.leads_out(&path)
            {
                links.entry(target).or_insert(path);
            }
        }
        on_files(scan.files);
    }

    scan.at = Some(Timestamp::now());
    scan.caches
        .sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    scan.rebuildable
        .sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    // Two chosen folders, one inside the other, find the same cache twice.
    scan.caches.dedup();
    scan.rebuildable.dedup();
    scan.rules = rules;
    let links = links.into_iter();
    scan.links = links.map(|(target, path)| Link { path, target }).collect();
    Some(scan)
}

/// Is there a file to copy in `folder`? Stops at the first one.
pub fn holds_a_file(
    folder: &Path,
    settings: &Settings,
    sources: &[Source],
    cancel: &Cancel,
) -> bool {
    let left_out = LeftOut::new(settings, sources);
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if cancel.is_stopped() {
            return false;
        }
        if left_out.is_cache(&folder) {
            continue;
        }
        for (path, metadata) in entries(&folder) {
            if left_out.why(&path).is_some() {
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

/// What restic will not copy, worked out the way it does.
struct LeftOut<'a> {
    settings: &'a Settings,
    sources: &'a [Source],
    /// The folders of the copies themselves.
    own: Vec<PathBuf>,
    /// What games make again.
    remade: HashSet<PathBuf>,
}

enum Why {
    /// The rank of a rule of the user.
    Rule(usize),
    /// Made by Providence: the copies, and files on their way back.
    Own,
    Game,
}

impl<'a> LeftOut<'a> {
    fn new(settings: &'a Settings, sources: &'a [Source]) -> Self {
        Self {
            settings,
            sources,
            own: own_folders(settings),
            remade: remade(sources).into_iter().collect(),
        }
    }

    fn why(&self, path: &Path) -> Option<Why> {
        if self.own.iter().any(|one| one == path) || is_work_folder(path) {
            return Some(Why::Own);
        }
        if self.remade.contains(path) {
            return Some(Why::Game);
        }
        let mut rules = self.settings.exclusions.iter();
        rules.position(|rule| rule.covers(path)).map(Why::Rule)
    }

    fn is_cache(&self, folder: &Path) -> bool {
        let is_kept = || {
            let mut kept = self.settings.kept_caches.iter();
            kept.any(|one| folder.starts_with(one))
        };
        self.settings.skip_caches && is_cache(folder) && !is_kept()
    }

    /// Where a link leads, when that is something of this user that no chosen
    /// folder holds.
    fn leads_out(&self, link: &Path) -> Option<PathBuf> {
        let target = files::real_path(link).ok()?;
        let is_in = |folder: &PathBuf| target.starts_with(folder);
        let is_copied = self.sources.iter().any(|one| is_in(&one.path));
        (!is_copied && !self.own.iter().any(is_in) && is_mine(&target)).then_some(target)
    }
}

/// The files of the system belong to someone else.
#[cfg(unix)]
pub fn is_mine(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let user = rustix::process::getuid().as_raw();
    fs::metadata(path).is_ok_and(|found| found.uid() == user)
}

#[cfg(not(unix))]
pub fn is_mine(path: &Path) -> bool {
    dirs::home_dir().is_some_and(|home| path.starts_with(home))
}

/// The folders games make again in their saves.
pub fn remade(sources: &[Source]) -> Vec<PathBuf> {
    let games = sources.iter().filter(|one| one.game.is_some());
    games.flat_map(|one| steam::remade(&one.path)).collect()
}

/// The folders of the copies, which are never copied themselves.
pub fn own_folders(settings: &Settings) -> Vec<PathBuf> {
    settings
        .destinations
        .iter()
        .filter_map(|one| one.address.folder())
        .map(|folder| files::real_path(folder).unwrap_or_else(|_| folder.to_path_buf()))
        .collect()
}

fn amount_of(metadata: &fs::Metadata) -> Amount {
    Amount {
        files: u64::from(metadata.is_file()),
        bytes: if metadata.is_file() {
            metadata.len()
        } else {
            0
        },
    }
}

/// Everything in a folder.
fn measure(folder: &Path, cancel: &Cancel) -> Option<Amount> {
    measure_without(folder, &HashSet::new(), cancel, |_| {})
}

/// Everything in a folder, but the folders in `without`. Links are not followed.
/// `on_files` hears how many files there are so far. `None` when cancelled.
pub fn measure_without(
    folder: &Path,
    without: &HashSet<PathBuf>,
    cancel: &Cancel,
    mut on_files: impl FnMut(u64),
) -> Option<Amount> {
    let mut amount = Amount::default();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if cancel.is_stopped() {
            return None;
        }
        for (path, metadata) in entries(&folder) {
            if !metadata.is_dir() {
                amount.add(amount_of(&metadata));
            } else if !without.contains(&path) {
                folders.push(path);
            }
        }
        on_files(amount.files);
    }
    Some(amount)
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
        // As the settings have it. The temporary folder of Windows has a short name.
        let root = files::real_path(root.path()).unwrap();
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
        assert!(result.at.is_some());
        let by_rule: Vec<_> = result
            .rules
            .iter()
            .map(|one| (one.files, one.bytes))
            .collect();
        assert_eq!(by_rule, [(1, 100), (1, 1)]);
        let target = SkippedCache {
            path: root.join("project/target"),
            files: 1,
            bytes: 40,
        };
        assert_eq!(result.caches, std::slice::from_ref(&target));
        assert_eq!(result.unseen(&settings).count(), 1);
        settings.seen_caches.push(target.path);
        assert_eq!(result.unseen(&settings).count(), 0);

        // A cache the user wants all the same, with whatever is in it.
        write("project/target/inner/CACHEDIR.TAG", SIGNATURE);
        write("project/target/inner/y", &[0; 4]);
        settings.kept_caches.push(root.join("project/target"));
        let kept = scan(&settings, &Cancel::default(), |_| {}).unwrap();
        assert_eq!((kept.files, kept.caches.len()), (7, 0));
        fs::remove_dir_all(root.join("project/target/inner")).unwrap();

        settings.skip_caches = false;
        let everything = scan(&settings, &Cancel::default(), |_| {}).unwrap();
        assert_eq!((everything.files, everything.caches.len()), (5, 0));

        let cancel = Cancel::default();
        cancel.stop();
        assert_eq!(scan(&settings, &cancel, |_| {}), None);
    }

    /// A folder with everything a real one has.
    #[cfg(unix)]
    #[test]
    fn what_leaves_the_chosen_folders_is_told() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let root = files::real_path(root.path()).unwrap();
        let write = |path: &str, content: &[u8]| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write("docs/a.txt", b"hello");
        write("other/film", &[0; 50]);
        write("site/package.json", b"{}");
        write("site/yarn.lock", b"");
        write("site/node_modules/one/index.js", &[0; 30]);
        write("lab/env/pyvenv.cfg", b"");
        write("lab/env/lib/x.py", &[0; 7]);
        symlink(root.join("other"), root.join("docs/films")).unwrap();
        symlink(root.join("other"), root.join("docs/films again")).unwrap();
        symlink(root.join("docs/a.txt"), root.join("lab/inside")).unwrap();
        symlink(root.join("nowhere"), root.join("docs/broken")).unwrap();
        symlink("/usr/bin/env", root.join("docs/of the system")).unwrap();

        let settings = Settings {
            folders: ["docs", "site", "lab"].map(|name| root.join(name)).into(),
            ..Settings::default()
        };
        let result = scan(&settings, &Cancel::default(), |_| {}).unwrap();
        assert_eq!(result.links.len(), 1, "{:?}", result.links);
        assert_eq!(result.links[0].target, root.join("other"));
        let found: Vec<_> = result
            .rebuildable
            .iter()
            .map(|one| (one.path.strip_prefix(&root).unwrap(), one.tool, one.bytes))
            .collect();
        assert_eq!(
            found,
            [
                (Path::new("site/node_modules"), Tool::NodeModules, 30),
                (Path::new("lab/env"), Tool::PythonEnvironment, 7),
            ]
        );
        assert_eq!(result.files, 6, "they are copied until the user says no");
    }

    #[cfg(unix)]
    #[test]
    fn what_games_make_again_is_not_copied() {
        let root = tempfile::tempdir().unwrap();
        let root = files::real_path(root.path()).unwrap();
        let users = steam::tests::add_game(&root, "70", None);
        let sources = Sources {
            present: vec![Source {
                path: users,
                game: Some("70".into()),
            }],
            ..Sources::default()
        };
        let settings = Settings::default();
        let cancel = Cancel::default();
        let known = Known::default();
        let result = scan_with(&settings, &sources, &known, &cancel, |_| {}).unwrap();
        assert_eq!(result.files, 1);
        assert_eq!(result.games, Amount { files: 1, bytes: 9 });
    }

    #[test]
    fn what_the_user_has_just_left_out_is_counted() {
        let rule = |text: &str| Exclusion::parse(text).unwrap();
        let copied = |path: &str| path_in_copy(Path::new(path));
        let by_rule = |text: &str, source: &str, files| ByRule {
            files,
            by_source: [(copied(source), files)].into(),
            ..ByRule::new(&rule(text))
        };
        let cache = |path: &str, files| SkippedCache {
            path: path.into(),
            files,
            bytes: 0,
        };
        let scan = Scan {
            rules: vec![by_rule("*.iso", "/a", 1), by_rule("node_modules", "/b", 10)],
            caches: vec![cache("/a/target", 100), cache("/a/tools", 1000)],
            ..Scan::default()
        };
        let mut before = Wishes {
            exclusions: vec![rule("*.iso")],
            skip_caches: true,
            kept_caches: vec!["/a/tools".into()],
        };
        let sources = ["/a".into(), "/b".into(), "/c".into()];
        let left_out = |before: &Wishes| scan.newly_left_out(before, &sources);
        let of = |a, b| [(copied("/a"), a), (copied("/b"), b)].into();
        assert_eq!(left_out(&before), of(1000, 10));
        before.skip_caches = false;
        assert_eq!(left_out(&before), of(1100, 10));
    }

    #[test]
    fn a_scan_of_the_first_version_still_opens() {
        let old = r#"{"files":3,"bytes":9,"caches":[{"path":"/a","files":1,"bytes":2}]}"#;
        let scan: Scan = serde_json::from_str(old).unwrap();
        assert_eq!((scan.files, scan.caches.len(), scan.at), (3, 1, None));
    }
}
