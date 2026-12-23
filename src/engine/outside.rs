//! Everything that is not in the copies, and why: the folders nobody chose, the
//! rules, the caches, the links and the other disks. Also what could be left out
//! and is not.
//!
//! The list comes first, from one look at the home folder and the last walk of a
//! copy. Counting the sizes may take minutes, so it is done afterwards, on
//! another thread, and kept.

use super::caches::{self, Scan, measure_without};
use super::disk::{self, Space};
use super::due::days_since;
use super::exclusion::Exclusion;
use super::files;
use super::history::{History, Outcome};
use super::places::Places;
use super::rebuildable::Tool;
use super::repository::path_on_disk;
use super::restic::Cancel;
use super::settings::Settings;
use super::sources::Sources;
use super::steam::{self, Steam};
use jiff::{Timestamp, ZonedDateTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A size is counted again after this many days.
const GOOD_FOR: i32 = 7;

/// One thing that is not in the copies, or could stay out of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub subject: Subject,
    pub why: Why,
    pub size: Option<Size>,
    /// What a group holds.
    pub inside: Vec<Self>,
}

/// What a place is, which also tells it from the others.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    Folder(PathBuf),
    Rule(Exclusion),
    /// The saves of the games.
    Games,
    /// The hidden folders of the home folder.
    Hidden,
    /// The files that lie in the home folder itself.
    Loose,
    /// What games make again.
    GameCaches,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    NeverChosen,
    /// A folder inside it was chosen, and not the rest.
    PartlyChosen,
    /// It was chosen, or was in a folder that was. This is the last copy that has
    /// it.
    Removed(Timestamp),
    /// The same for a folder inside it.
    PartlyRemoved(Timestamp),
    /// A group, see [`Place::inside`].
    Group,
    /// Providence copies folders, not files alone.
    NotAFolder,
    OtherDisk,
    /// Another disk, with a chosen folder on it.
    PartOfDisk,
    /// This link, inside a chosen folder, leads to it.
    Linked(PathBuf),
    /// The same, for a file: its folder can be chosen, and not the file.
    LinkedFile(PathBuf),
    ByRule,
    Cache,
    /// It is in the copies, and this makes it again.
    Rebuildable(Tool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub files: u64,
    pub bytes: u64,
    pub at: Timestamp,
}

impl Place {
    fn new(subject: Subject, why: Why, size: Option<Size>) -> Self {
        Self {
            subject,
            why,
            size,
            inside: Vec::new(),
        }
    }

    fn is_folder(&self) -> bool {
        matches!(&self.subject, Subject::Folder(path) if path.is_dir())
    }

    /// A whole disk, whose size is what is used on it.
    pub fn is_disk(&self) -> bool {
        matches!(self.why, Why::OtherDisk | Why::PartOfDisk)
    }

    /// It is copied today.
    pub fn is_copied(&self) -> bool {
        matches!(self.why, Why::Rebuildable(_))
    }

    /// Can its name be written down in the settings?
    pub fn has_plain_name(&self) -> bool {
        match &self.subject {
            Subject::Folder(path) => files::has_plain_name(path),
            _ => true,
        }
    }

    /// Can a click bring it into the copies?
    pub fn can_be_protected(&self) -> bool {
        let is_a_group = matches!(
            self.subject,
            Subject::Hidden | Subject::Loose | Subject::GameCaches
        );
        !is_a_group
            && !matches!(self.why, Why::Rebuildable(_) | Why::LinkedFile(_))
            && self.has_plain_name()
    }

    /// Can a click bring it in, or leave it out?
    pub fn has_answer(&self) -> bool {
        self.can_be_protected() || (self.is_copied() && self.has_plain_name())
    }
}

/// What the list comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Total {
    /// How many places are not in the copies.
    pub places: usize,
    /// How much they hold, as far as that is known. `None` when nothing is.
    pub bytes: Option<u64>,
    /// Every size was counted.
    pub is_whole: bool,
}

/// Other disks are not counted in the size, nor is what a link or a game keeps
/// there: a disk of films would hide everything else.
pub fn total(places: &[Place]) -> Total {
    let left_out = places.iter().filter(|one| !one.is_copied());
    let is_apart = |one: &Place| {
        one.is_disk()
            || one.subject == Subject::Games
            || matches!(one.why, Why::Linked(_) | Why::LinkedFile(_))
    };
    let sized = left_out.clone().filter(|one| !is_apart(one));
    let sizes: Vec<Option<Size>> = sized.map(|one| one.size).collect();
    // The files that lie in the home folder are known without counting.
    let known = |one: &&Place| one.size.is_some() && one.subject != Subject::Loose;
    let is_known = sizes.is_empty() || places.iter().any(|one| known(&one));
    Total {
        places: left_out.count(),
        bytes: is_known.then(|| sizes.iter().flatten().map(|size| size.bytes).sum()),
        is_whole: sizes.iter().all(Option::is_some),
    }
}

/// The sizes counted so far, by folder. The saves of games are under
/// [`steam::ALL`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Sizes(BTreeMap<PathBuf, Size>);

impl Sizes {
    /// They can be counted again, so a damaged file is no trouble.
    pub fn load(places: &Places) -> Self {
        files::load(&places.sizes()).unwrap_or_else(|error| {
            tracing::warn!("cannot read the sizes: {error}");
            Self::default()
        })
    }

    pub fn save(&self, places: &Places) -> io::Result<()> {
        files::save(&places.sizes(), self)
    }

    fn of(&self, folder: &Path) -> Option<Size> {
        self.0.get(folder).copied()
    }

    pub fn set(&mut self, folder: PathBuf, size: Size) {
        // Another name would keep the file from being written.
        if folder.to_str().is_some() {
            self.0.insert(folder, size);
        }
    }

    /// Forgets the folders that are on no list any more.
    pub fn keep(&mut self, folders: &[PathBuf]) {
        self.0.retain(|folder, _| folders.contains(folder));
    }
}

/// What this computer looks like from outside the chosen folders.
#[derive(Debug, Clone, Default)]
pub struct Surroundings {
    pub home: Option<PathBuf>,
    /// The other disks that are mounted.
    pub disks: Vec<(PathBuf, Space)>,
    pub steam: Steam,
    /// The folders of the copies made so far, with the last copy that has files in
    /// each. The saves of games are under [`steam::ALL`].
    pub held: BTreeMap<PathBuf, Timestamp>,
}

/// See [`Surroundings::held`].
fn held(history: &History) -> BTreeMap<PathBuf, Timestamp> {
    let mut held = BTreeMap::new();
    for entry in &history.entries {
        let Outcome::Copied(copy) = &entry.outcome else {
            continue;
        };
        for folder in copy.folders.iter().filter(|one| one.files > 0) {
            let is_game = folder.game.is_some() || folder.path == steam::ALL;
            let path = if is_game {
                steam::ALL.into()
            } else {
                path_on_disk(&folder.path)
            };
            let last = held.entry(path).or_insert(entry.started);
            *last = entry.started.max(*last);
        }
    }
    held
}

impl Surroundings {
    /// `history` without the copies that are gone.
    pub fn now(history: &History) -> Self {
        let disks = disk::mounted().into_iter();
        Self {
            home: dirs::home_dir().and_then(|home| files::real_path(&home).ok()),
            disks: disks
                .filter_map(|disk| Some((disk.clone(), disk::space(&disk)?)))
                .collect(),
            steam: Steam::of_user(),
            held: held(history),
        }
    }
}

/// Lists the places, without counting anything. The largest known ones first,
/// then by name.
pub fn list(
    settings: &Settings,
    around: &Surroundings,
    scan: &Scan,
    sizes: &Sizes,
    now: Timestamp,
) -> Vec<Place> {
    let chosen: Vec<PathBuf> = settings
        .folders
        .iter()
        .map(|folder| files::real_path(folder).unwrap_or_else(|_| folder.clone()))
        .collect();
    let own = caches::own_folders(settings);
    let view = View {
        chosen: &chosen,
        own: &own,
        held: &around.held,
        sizes,
    };

    let mut places = Vec::new();
    if !settings.game_saves && !around.steam.saves.is_empty() {
        let size = sizes.of(Path::new(steam::ALL));
        let why = around.held.get(Path::new(steam::ALL));
        let why = why.map_or(Why::NeverChosen, |at| Why::Removed(*at));
        places.push(Place::new(Subject::Games, why, size));
    }
    if let Some(home) = &around.home {
        places.extend(view.of_home(home, now));
    }
    places.extend(view.of_disks(&around.disks, now));
    places.extend(view.of_scan(settings, scan));
    places
}

struct View<'a> {
    chosen: &'a [PathBuf],
    own: &'a [PathBuf],
    held: &'a BTreeMap<PathBuf, Timestamp>,
    sizes: &'a Sizes,
}

impl View<'_> {
    fn is_chosen(&self, path: &Path) -> bool {
        self.chosen.iter().any(|folder| path.starts_with(folder))
    }

    /// The last copy that has `path`, or something in it.
    fn last_copy(&self, path: &Path) -> Option<Why> {
        let last = |is_it: &dyn Fn(&Path) -> bool| {
            let held = self.held.iter().filter(|(folder, _)| is_it(folder));
            held.map(|(_, at)| *at).max()
        };
        let whole = last(&|folder| path.starts_with(folder)).map(Why::Removed);
        whole.or_else(|| last(&|folder| folder.starts_with(path)).map(Why::PartlyRemoved))
    }

    /// A folder that the next copy does not take, or only in part.
    fn folder(&self, path: PathBuf) -> Option<Place> {
        if self.is_chosen(&path) || self.own.iter().any(|own| path.starts_with(own)) {
            return None;
        }
        let why = if self.chosen.iter().any(|folder| folder.starts_with(&path)) {
            Why::PartlyChosen
        } else {
            self.last_copy(&path).unwrap_or(Why::NeverChosen)
        };
        let size = self.sizes.of(&path);
        Some(Place::new(Subject::Folder(path), why, size))
    }

    /// The first level of the home folder. The hidden folders are together, or
    /// they would hide the others.
    fn of_home(&self, home: &Path, now: Timestamp) -> Vec<Place> {
        if self.is_chosen(home) {
            return Vec::new();
        }
        let (mut shown, mut hidden) = (Vec::new(), Vec::new());
        let mut loose = Size {
            files: 0,
            bytes: 0,
            at: now,
        };
        let entries = fs::read_dir(home).into_iter().flatten().flatten();
        for entry in entries {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
            // A link to a folder is one as far as the user can see.
            let real = if metadata.is_symlink() {
                match files::real_path(&entry.path()) {
                    // One to the whole computer would bring all of it in.
                    Ok(real)
                        if !real.starts_with(home)
                            && !home.starts_with(&real)
                            && caches::is_mine(&real) =>
                    {
                        real
                    }
                    _ => continue,
                }
            } else {
                entry.path()
            };
            if metadata.is_file() {
                loose.files += 1;
                loose.bytes += metadata.len();
            } else if real.is_dir() {
                let group = if is_hidden { &mut hidden } else { &mut shown };
                group.extend(self.folder(real));
            }
        }
        sort(&mut shown);
        sort(&mut hidden);
        if !hidden.is_empty() {
            let size = sum(&hidden);
            shown.push(Place {
                inside: hidden,
                ..Place::new(Subject::Hidden, Why::Group, size)
            });
        }
        if loose.files > 0 {
            shown.push(Place::new(Subject::Loose, Why::NotAFolder, Some(loose)));
        }
        shown
    }

    /// The other disks. What they hold is known without counting.
    fn of_disks(&self, disks: &[(PathBuf, Space)], now: Timestamp) -> Vec<Place> {
        let of_disk = |(point, space): &(PathBuf, Space)| {
            let mut place = self.folder(point.clone())?;
            place.why = match place.why {
                Why::PartlyChosen => Why::PartOfDisk,
                _ => Why::OtherDisk,
            };
            place.size = Some(Size {
                files: 0,
                bytes: space.total.saturating_sub(space.free),
                at: now,
            });
            Some(place)
        };
        disks.iter().filter_map(of_disk).collect()
    }

    /// What the last walk through the chosen folders met.
    fn of_scan(&self, settings: &Settings, scan: &Scan) -> Vec<Place> {
        let size = |files, bytes| {
            Some(Size {
                files,
                bytes,
                at: scan.at?,
            })
        };
        let links = scan.links.iter().filter_map(|link| {
            let mut place = self.folder(link.target.clone())?;
            let link = link.path.clone();
            place.why = if place.is_folder() {
                Why::Linked(link)
            } else {
                Why::LinkedFile(link)
            };
            Some(place)
        });
        let rules = settings.exclusions.iter().map(|rule| {
            let known = scan.rules.iter().find(|one| one.rule == *rule);
            let size = known.and_then(|one| size(one.files, one.bytes));
            Place::new(Subject::Rule(rule.clone()), Why::ByRule, size)
        });
        let mut rules: Vec<_> = rules.collect();
        rules.sort_by_key(|rule| std::cmp::Reverse(rule.size.map(|size| size.bytes)));
        let is_kept = |path: &Path| {
            let mut kept = settings.kept_caches.iter();
            !settings.skip_caches || kept.any(|one| path.starts_with(one))
        };
        let caches = scan
            .caches
            .iter()
            .filter(|cache| self.is_chosen(&cache.path) && !is_kept(&cache.path))
            .map(|cache| {
                let subject = Subject::Folder(cache.path.clone());
                Place::new(subject, Why::Cache, size(cache.files, cache.bytes))
            });
        let games = (settings.game_saves && scan.games.files > 0).then(|| {
            let size = size(scan.games.files, scan.games.bytes);
            Place::new(Subject::GameCaches, Why::Cache, size)
        });
        let is_out = |path: &Path| settings.exclusions.iter().any(|rule| rule.covers(path));
        let rebuildable = scan
            .rebuildable
            .iter()
            .filter(|one| self.is_chosen(&one.path) && !is_out(&one.path))
            .map(|one| {
                let subject = Subject::Folder(one.path.clone());
                Place::new(
                    subject,
                    Why::Rebuildable(one.tool),
                    size(one.files, one.bytes),
                )
            });
        links
            .chain(rules)
            .chain(caches)
            .chain(games)
            .chain(rebuildable)
            .collect()
    }
}

fn sort(places: &mut [Place]) {
    places.sort_by_cached_key(|place| {
        let name = match &place.subject {
            Subject::Folder(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().to_lowercase()),
            _ => None,
        };
        (std::cmp::Reverse(place.size.map(|size| size.bytes)), name)
    });
}

/// The size of a group, once all of it was counted. As old as its oldest part.
fn sum(places: &[Place]) -> Option<Size> {
    let sizes: Option<Vec<Size>> = places.iter().map(|place| place.size).collect();
    let sizes = sizes?;
    Some(Size {
        files: sizes.iter().map(|size| size.files).sum(),
        bytes: sizes.iter().map(|size| size.bytes).sum(),
        at: sizes.iter().map(|size| size.at).min()?,
    })
}

/// What of these has a size that must be counted: the folders, those of the
/// groups too, and [`steam::ALL`].
pub fn countable(places: &[Place]) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for place in places {
        let is_known = matches!(
            place.why,
            Why::OtherDisk
                | Why::PartOfDisk
                | Why::Cache
                | Why::Rebuildable(_)
                | Why::ByRule
                | Why::NotAFolder
        );
        match &place.subject {
            _ if is_known => {}
            Subject::Folder(path) => folders.push(path.clone()),
            Subject::Games => folders.push(steam::ALL.into()),
            _ => folders.extend(countable(&place.inside)),
        }
    }
    folders.dedup();
    folders
}

/// Those whose size is unknown or old.
pub fn to_count(places: &[Place], sizes: &Sizes, now: &ZonedDateTime) -> Vec<PathBuf> {
    let mut folders = countable(places);
    folders.retain(|folder| is_old(sizes.of(folder).map(|size| size.at), now));
    folders
}

/// Must what was counted then be counted again?
pub fn is_old(at: Option<Timestamp>, now: &ZonedDateTime) -> bool {
    at.is_none_or(|at| !(0..GOOD_FOR).contains(&days_since(at, now)))
}

/// Writes a new size on the place it belongs to, and on the group around it.
pub fn set_size(places: &mut [Place], folder: &Path, size: Size) {
    for place in places {
        let is_it = match &place.subject {
            Subject::Folder(path) => path == folder && !place.is_disk(),
            Subject::Games => folder == Path::new(steam::ALL),
            _ => false,
        };
        if is_it {
            place.size = Some(size);
        } else if !place.inside.is_empty() {
            set_size(&mut place.inside, folder, size);
            place.size = sum(&place.inside);
        }
    }
}

/// Counts one of the folders of [`to_count`], without what is copied in it, the
/// copies themselves and other disks. `on_files` hears how many files there are
/// so far. `None` when cancelled.
pub fn count(
    folder: &Path,
    settings: &Settings,
    cancel: &Cancel,
    mut on_files: impl FnMut(u64),
) -> Option<Size> {
    let amount = if folder == Path::new(steam::ALL) {
        let wanted = Settings {
            game_saves: true,
            ..Settings::default()
        };
        let sources = Sources::of(&wanted);
        let without: HashSet<PathBuf> = caches::remade(&sources.present).into_iter().collect();
        let mut all = caches::Amount::default();
        for one in &sources.present {
            let before = all.files;
            let on_files = |files| on_files(before + files);
            all.add(measure_without(&one.path, &without, cancel, on_files)?);
        }
        all
    } else {
        let mut without = disk::mount_points();
        without.extend(caches::own_folders(settings));
        without.extend(settings.folders.iter().cloned());
        measure_without(folder, &without, cancel, on_files)?
    };
    Some(Size {
        files: amount.files,
        bytes: amount.bytes,
        at: Timestamp::now(),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::engine::caches::{ByRule, Link, Rebuildable, SkippedCache};
    use crate::engine::history::Task;
    use crate::engine::history::tests::{copy_of, entry};
    use crate::engine::settings::DiskKind;
    use crate::engine::setup;
    use std::os::unix::fs::symlink;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    struct Home {
        _root: tempfile::TempDir,
        path: PathBuf,
        around: Surroundings,
    }

    /// A home folder with what one finds in a real one.
    fn home() -> Home {
        let root = tempfile::tempdir().unwrap();
        let real = files::real_path(root.path()).unwrap();
        let path = real.join("ada");
        let write = |path: &str, bytes: usize| {
            let path = real.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![0; bytes]).unwrap();
        };
        write("ada/Documents/work/report", 10);
        write("ada/Documents/old/letter", 5);
        write("ada/Photos/one.jpg", 100);
        write("ada/Downloads/film", 1000);
        write("ada/.config/app/settings", 3);
        write("ada/.ssh/key", 4);
        write("ada/notes.txt", 7);
        write("ada/Copies/config", 9);
        write("music/song", 50);
        symlink(real.join("music"), path.join("Music")).unwrap();
        symlink(path.join("Photos"), path.join("Pictures")).unwrap();
        symlink(real.join("nowhere"), path.join("broken")).unwrap();
        symlink("/", path.join("computer")).unwrap();
        symlink("/usr", path.join("system")).unwrap();
        symlink(&real, path.join("above")).unwrap();
        let space = Space {
            free: 20,
            total: 100,
        };
        Home {
            _root: root,
            around: Surroundings {
                home: Some(path.clone()),
                disks: vec![(real.join("disk"), space)],
                ..Surroundings::default()
            },
            path,
        }
    }

    fn settings(home: &Home) -> Settings {
        let copies = home.path.join("Copies");
        let copies = setup::destination("d".into(), copies, DiskKind::AlwaysPlugged).unwrap();
        Settings {
            folders: vec![home.path.join("Documents/work"), home.path.join("Photos")],
            destinations: vec![copies],
            ..Settings::default()
        }
    }

    fn names(places: &[Place]) -> Vec<String> {
        places
            .iter()
            .map(|place| match &place.subject {
                Subject::Folder(path) => path.file_name().unwrap().to_string_lossy().into_owned(),
                Subject::Rule(rule) => rule.as_str().to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_first_level_is_listed_before_any_size() {
        let home = home();
        let mut settings = settings(&home);
        let now = at("2026-12-20T08:00:00Z");
        let list = |settings: &Settings, sizes: &Sizes| {
            super::list(settings, &home.around, &Scan::default(), sizes, now)
        };
        let mut sizes = Sizes::default();
        let places = list(&settings, &sizes);
        assert_eq!(
            names(&places),
            ["Documents", "Downloads", "music", "Hidden", "Loose", "disk"]
        );
        assert_eq!(places[0].why, Why::PartlyChosen);
        assert_eq!(names(&places[3].inside), [".config", ".ssh"]);
        assert!(places[..4].iter().all(|place| place.size.is_none()));
        assert_eq!(places[4].size.unwrap().bytes, 7);
        assert_eq!(places[5].size.unwrap().bytes, 80);
        assert!(!places[3].can_be_protected() && places[1].can_be_protected());

        assert!(
            total(&places[..5]).bytes.is_none(),
            "not a word before the count"
        );

        let zoned = now.to_zoned_datetime(jiff::tz::TimeZone::UTC);
        let all = to_count(&places, &sizes, &zoned);
        assert_eq!(all.len(), 5);
        for folder in all {
            let mut files = 0;
            let on_files = |so_far| files = so_far;
            let mut size = count(&folder, &settings, &Cancel::default(), on_files).unwrap();
            assert_eq!(size.files, files);
            size.at = now;
            sizes.set(folder, size);
        }
        let mut before = places;
        for (folder, size) in &sizes.0 {
            set_size(&mut before, folder, *size);
        }
        assert_eq!(before[3].size.unwrap().bytes, 7, "the group follows");
        let places = list(&settings, &sizes);
        assert_eq!(names(&places)[..3], ["Downloads", "music", "Documents"]);
        assert_eq!(places[2].size.unwrap().bytes, 5, "without what is copied");
        assert_eq!(places[3].size.unwrap().files, 2);
        let whole = Total {
            places: 6,
            bytes: Some(1000 + 50 + 5 + 7 + 7),
            is_whole: true,
        };
        assert_eq!(total(&places), whole);
        assert_eq!(to_count(&places, &sizes, &zoned), Vec::<PathBuf>::new());
        let later = at("2026-12-28T08:00:00Z").to_zoned_datetime(jiff::tz::TimeZone::UTC);
        assert_eq!(to_count(&places, &sizes, &later).len(), 5);

        settings.folders = vec![home.path.clone()];
        assert_eq!(names(&list(&settings, &sizes)), ["disk"]);
        let cancel = Cancel::default();
        cancel.stop();
        assert_eq!(count(&home.path, &settings, &cancel, |_| {}), None);
    }

    /// Someone who lost a folder must not read that no copy has it.
    #[test]
    fn a_folder_removed_from_the_list_is_still_in_the_older_copies() {
        let mut home = home();
        let settings = settings(&home);
        let path = |path: &str| home.path.join(path).display().to_string();
        let (music, documents) = (path("Downloads"), path(".config/app"));
        let mut history = History::default();
        for (day, files) in [("01", 5), ("03", 5), ("04", 0)] {
            let mut copy = copy_of(&[(&music, files), (&documents, files), ("/g", files)]);
            copy.folders[2].game = Some("Portal".into());
            let made = format!("2026-12-{day}T12:00:00Z");
            history.add(entry(&made, Task::Copy, Outcome::Copied(copy)));
        }
        home.around.held = held(&history);
        steam::tests::install(&home.path, &home.path.join("Games"));
        home.around.steam = Steam::below(&home.path);
        let now = at("2026-12-20T08:00:00Z");
        let (scan, sizes) = (Scan::default(), Sizes::default());
        let places = list(&settings, &home.around, &scan, &sizes, now);
        let why = |places: &[Place], name: &str| {
            let index = names(places).iter().position(|one| one == name);
            places[index.unwrap()].why.clone()
        };
        let last = at("2026-12-03T12:00:00Z");
        assert_eq!(why(&places, "Downloads"), Why::Removed(last));
        assert_eq!(why(&places, "Games"), Why::Removed(last));
        assert_eq!(why(&places, "music"), Why::NeverChosen);
        assert_eq!(why(&places, "Documents"), Why::PartlyChosen);
        let hidden = places.iter().find(|one| one.subject == Subject::Hidden);
        let hidden = &hidden.unwrap().inside;
        assert_eq!(why(hidden, ".config"), Why::PartlyRemoved(last));
        assert_eq!(why(hidden, ".ssh"), Why::NeverChosen);
    }

    #[test]
    fn what_a_copy_met_is_listed_with_its_reason() {
        let home = home();
        let mut settings = settings(&home);
        let photos = home.path.join("Photos");
        let iso = Exclusion::parse("*.iso").unwrap();
        settings.exclusions = vec![iso.clone(), Exclusion::parse("*.tmp").unwrap()];
        let scan = Scan {
            at: Some(at("2026-12-19T08:00:00Z")),
            rules: vec![ByRule {
                rule: iso,
                files: 2,
                bytes: 30,
                by_source: BTreeMap::new(),
            }],
            caches: vec![
                SkippedCache {
                    path: photos.join("cache"),
                    files: 1,
                    bytes: 8,
                },
                SkippedCache {
                    path: "/removed/from/the/list".into(),
                    files: 1,
                    bytes: 8,
                },
            ],
            links: vec![
                Link {
                    path: photos.join("films"),
                    target: "/srv/films".into(),
                },
                Link {
                    path: photos.join("work"),
                    target: home.path.join("Documents/work/x"),
                },
            ],
            rebuildable: vec![Rebuildable {
                path: photos.join("site/node_modules"),
                tool: Tool::NodeModules,
                files: 9,
                bytes: 90,
            }],
            ..Scan::default()
        };
        let sizes = Sizes::default();
        let now = at("2026-12-20T08:00:00Z");
        let nowhere = Surroundings::default();
        let list = |settings: &Settings| super::list(settings, &nowhere, &scan, &sizes, now);
        let places = list(&settings);
        assert_eq!(
            names(&places),
            ["films", "*.iso", "*.tmp", "cache", "node_modules"]
        );
        assert_eq!(places[1].size.unwrap().bytes, 30);
        assert_eq!(places[2].size, None, "a rule made since");
        assert!(places[4].is_copied());
        let known = total(&places);
        assert_eq!((known.places, known.bytes), (4, Some(38)));
        assert!(!known.is_whole, "one rule was made since");

        // Each answer takes its card away.
        settings.kept_caches.push(photos.join("cache"));
        settings.exclusions.clear();
        let modules = photos.join("site/node_modules");
        let rule = Exclusion::parse(modules.to_str().unwrap()).unwrap();
        settings.exclusions.push(rule);
        settings.folders.push("/srv".into());
        assert_eq!(list(&settings).len(), 1, "the new rule alone");
    }

    #[test]
    fn the_saves_of_games_are_offered_once() {
        let home = home();
        steam::tests::install(&home.path, &home.path.join("Games"));
        let mut settings = settings(&home);
        let around = Surroundings {
            home: None,
            steam: Steam::below(&home.path),
            ..Surroundings::default()
        };
        let now = at("2026-12-20T08:00:00Z");
        let (scan, sizes) = (Scan::default(), Sizes::default());
        let list = |settings: &Settings| super::list(settings, &around, &scan, &sizes, now);
        assert_eq!(names(&list(&settings)), ["Games"]);
        assert_eq!(countable(&list(&settings)), [Path::new(steam::ALL)]);
        settings.game_saves = true;
        assert_eq!(list(&settings), []);
    }
}
