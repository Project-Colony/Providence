//! The saves of Steam games: where they are, worked out again at each copy, so
//! that a new game needs no click.
//!
//! A Windows game run by Proton keeps its saves in a prefix of its own, one per
//! game and per library, under `pfx/drive_c/users`. What Steam keeps itself is
//! in `userdata`. A game that saves anywhere else is not covered, and the window
//! says so.

use super::files;
use super::vdf::{self, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Stands for all the saves in a list of folders inside a copy. No path starts
/// like this.
pub const ALL: &str = "steam:";

/// Inside the `users` folder of a prefix, for each user: what games write there
/// and make again by themselves.
const REMADE: [&str; 6] = [
    "Temp",
    "D3DSCache",
    "NVIDIA/DXCache",
    "NVIDIA/GLCache",
    "AMD/DxCache",
    "AMD/DxcCache",
];

/// One folder of saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saves {
    /// Its real address.
    pub path: PathBuf,
    /// The name of the game, or its number when Steam does not tell.
    pub game: String,
    /// The Steam library it is in.
    pub library: PathBuf,
}

/// What Steam holds on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Steam {
    pub saves: Vec<Saves>,
    /// The libraries Steam knows and that are not there, such as those of a disk
    /// that is not mounted.
    pub missing: Vec<PathBuf>,
}

impl Steam {
    /// Looks in the home folder of this user. Empty without Steam, and on the
    /// systems where games have no prefix.
    pub fn of_user() -> Self {
        match dirs::home_dir().filter(|_| cfg!(target_os = "linux")) {
            Some(home) => Self::below(&home),
            None => Self::default(),
        }
    }

    pub fn below(home: &Path) -> Self {
        let mut steam = Self::default();
        let mut libraries: Vec<PathBuf> = Vec::new();
        for root in roots(home) {
            let listed = listed_libraries(&root);
            for library in std::iter::once(root.clone()).chain(listed) {
                match files::real_path(&library) {
                    Ok(real) if !libraries.contains(&real) => libraries.push(real),
                    Ok(_) => {}
                    Err(_) if !steam.missing.contains(&library) => steam.missing.push(library),
                    Err(_) => {}
                }
            }
            let userdata = root.join("userdata");
            if userdata.is_dir() {
                steam.saves.push(Saves {
                    path: userdata,
                    game: "Steam".into(),
                    library: root,
                });
            }
        }
        for library in &libraries {
            steam.saves.extend(prefixes(library, &libraries));
        }
        steam
    }
}

/// The folders Steam may be installed in: by a package, by Flatpak, by Snap.
/// Links lead several of them to the same place.
fn roots(home: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for place in [
        ".local/share/Steam",
        ".steam/steam",
        ".steam/root",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ".var/app/com.valvesoftware.Steam/data/Steam",
        "snap/steam/common/.local/share/Steam",
    ] {
        if let Ok(real) = files::real_path(&home.join(place))
            && real.join("steamapps").is_dir()
            && !roots.contains(&real)
        {
            roots.push(real);
        }
    }
    roots
}

/// The libraries named in the list of Steam. The older format has the path
/// where the newer one has a block.
fn listed_libraries(root: &Path) -> Vec<PathBuf> {
    let files = ["steamapps/libraryfolders.vdf", "config/libraryfolders.vdf"];
    let list = files
        .iter()
        .find_map(|file| vdf::parse(&fs::read(root.join(file)).ok()?));
    let Some(Value::Block(list)) = list.as_ref().and_then(|list| list.get("libraryfolders")) else {
        return Vec::new();
    };
    list.iter()
        .filter(|(number, _)| number.parse::<u32>().is_ok())
        .filter_map(|(_, library)| match library {
            Value::Text(path) => Some(path.as_str()),
            Value::Block(_) => library.text("path"),
        })
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .collect()
}

/// The saves of the games of one library. A prefix behind a link that leaves
/// every library is not followed: it could lead to the whole computer.
fn prefixes(library: &Path, libraries: &[PathBuf]) -> Vec<Saves> {
    let apps = library.join("steamapps");
    let mut names = None;
    let mut found: BTreeMap<PathBuf, Saves> = BTreeMap::new();
    let entries = fs::read_dir(apps.join("compatdata")).into_iter().flatten();
    for entry in entries.flatten() {
        let Some(number) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let users = entry.path().join("pfx/drive_c/users");
        let Ok(path) = files::real_path(&users) else {
            continue;
        };
        let is_inside = libraries.iter().any(|one| {
            let prefixes = one.join("steamapps/compatdata");
            files::real_path(&prefixes).is_ok_and(|prefixes| path.starts_with(prefixes))
        });
        if !path.is_dir() || !is_inside || path.to_str().is_none() {
            continue;
        }
        let names = names.get_or_insert_with(|| names_of(&apps));
        let game = names.get(&number).cloned();
        let saves = Saves {
            path: path.clone(),
            game: game.unwrap_or(number),
            library: library.to_path_buf(),
        };
        found.insert(path, saves);
    }
    found.into_values().collect()
}

/// The names of the installed games, by number.
fn names_of(apps: &Path) -> BTreeMap<String, String> {
    let entries = fs::read_dir(apps).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let name = entry.file_name();
            let number = name
                .to_str()?
                .strip_prefix("appmanifest_")?
                .strip_suffix(".acf")?;
            let manifest = vdf::parse(&fs::read(entry.path()).ok()?)?;
            let game = manifest.get("AppState")?.text("name")?.trim();
            (!game.is_empty()).then(|| (number.to_string(), game.to_string()))
        })
        .collect()
}

/// The folders of temporary files and shaders inside the saves of a game.
pub fn remade(users: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(users).into_iter().flatten().flatten();
    entries
        // The folder of the user may be a link to the one of this computer.
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .flat_map(|entry| {
            let local = entry.path().join("AppData/Local");
            REMADE.map(|name| local.join(name))
        })
        .filter(|folder| fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir()))
        .collect()
}

/// Are these the saves of a game, from their path inside a copy? The number of
/// the game, or `None` for what Steam keeps itself.
pub fn of_path(path: &str) -> Option<Option<&str>> {
    if path.ends_with("/Steam/userdata") {
        return Some(None);
    }
    let prefix = path.strip_suffix("/pfx/drive_c/users")?;
    let (library, number) = prefix.rsplit_once('/')?;
    library
        .ends_with("/steamapps/compatdata")
        .then_some(Some(number))
}

#[cfg(all(test, unix))]
pub mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    pub fn write(path: PathBuf, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// Steam in `home`, with a second library in `other`.
    pub fn install(home: &Path, other: &Path) {
        let root = home.join(".local/share/Steam");
        let list = format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\
             \t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t\t\"70\"\t\t\"1\"\n\
             \t\t}}\n\t}}\n\t\"2\"\n\t{{\n\t\t\"path\"\t\t\"/no/such/disk/Steam\"\n\t}}\n}}\n",
            root.display(),
            other.display()
        );
        write(root.join("steamapps/libraryfolders.vdf"), &list);
        fs::create_dir_all(root.join("userdata/42/70/remote")).unwrap();
        fs::create_dir_all(home.join(".steam")).unwrap();
        symlink(&root, home.join(".steam/steam")).unwrap();
        add_game(other, "70", Some("Half-Life"));
        add_game(other, "3405691582", None);
    }

    pub fn add_game(library: &Path, number: &str, name: Option<&str>) -> PathBuf {
        let apps = library.join("steamapps");
        let user = apps.join(format!("compatdata/{number}/pfx/drive_c/users/steamuser"));
        write(user.join("Saved Games/slot1.sav"), "progress");
        write(user.join("AppData/Local/Temp/junk"), "temporary");
        if let Some(name) = name {
            let manifest = format!(
                "\"AppState\"\n{{\n\t\"appid\"\t\t\"{number}\"\n\t\"name\"\t\t\"{name}\"\n}}\n"
            );
            write(apps.join(format!("appmanifest_{number}.acf")), &manifest);
        }
        user.parent().unwrap().to_path_buf()
    }

    fn games(steam: &Steam) -> Vec<&str> {
        steam.saves.iter().map(|one| one.game.as_str()).collect()
    }

    #[test]
    fn every_library_gives_its_games_once() {
        let folder = tempfile::tempdir().unwrap();
        let root = files::real_path(folder.path()).unwrap();
        let (home, other) = (root.join("home"), root.join("games"));
        fs::create_dir_all(&home).unwrap();
        assert_eq!(Steam::below(&home), Steam::default());

        install(&home, &other);
        let steam = Steam::below(&home);
        assert_eq!(games(&steam), ["Steam", "3405691582", "Half-Life"]);
        assert_eq!(steam.missing, [Path::new("/no/such/disk/Steam")]);
        assert_eq!(steam.saves[2].library, other);

        // A new game needs nothing but its prefix.
        let users = add_game(&other, "400", Some("Portal"));
        assert!(
            Steam::below(&home)
                .saves
                .iter()
                .any(|one| one.path == users)
        );

        // The folder of prefixes of one library may live in another one.
        let third = root.join("windows");
        fs::create_dir_all(third.join("steamapps")).unwrap();
        symlink(
            other.join("steamapps/compatdata"),
            third.join("steamapps/compatdata"),
        )
        .unwrap();
        let list = home.join(".local/share/Steam/steamapps/libraryfolders.vdf");
        let old = format!(
            "\"LibraryFolders\"\n{{\n\"TimeNextStatsReport\" \"1\"\n\"1\" \"{}\"\n\"2\" \"{}\"\n}}",
            other.display(),
            third.display()
        );
        fs::write(&list, old.replace("LibraryFolders", "libraryfolders")).unwrap();
        let steam = Steam::below(&home);
        let mut paths: Vec<_> = steam.saves.iter().map(|one| &one.path).collect();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), 4, "Steam and three games: {steam:?}");
    }

    #[test]
    fn a_prefix_that_leads_out_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let root = files::real_path(folder.path()).unwrap();
        let (home, other) = (root.join("home"), root.join("games"));
        install(&home, &other);
        let private = root.join("private");
        write(private.join("drive_c/users/ada/letter"), "mine");
        let prefix = other.join("steamapps/compatdata/9");
        fs::create_dir_all(&prefix).unwrap();
        symlink(&private, prefix.join("pfx")).unwrap();
        let steam = Steam::below(&home);
        assert!(!steam.saves.iter().any(|one| one.path.starts_with(&private)));
    }

    /// Steam rewrites these files while it runs.
    #[test]
    fn a_list_that_is_cut_or_strange_loses_no_known_library() {
        let folder = tempfile::tempdir().unwrap();
        let root = files::real_path(folder.path()).unwrap();
        let (home, other) = (root.join("home"), root.join("games"));
        install(&home, &other);
        let own = add_game(&home.join(".local/share/Steam"), "10", None);
        let list = home.join(".local/share/Steam/steamapps/libraryfolders.vdf");
        let whole = fs::read(&list).unwrap();
        for text in [&whole[..whole.len() / 2], b"\xff\xfe\"{", b"", b"{}}}\"a\""] {
            fs::write(&list, text).unwrap();
            let steam = Steam::below(&home);
            assert!(steam.saves.iter().any(|one| one.path == own), "{text:?}");
        }
        let manifest = other.join("steamapps/appmanifest_70.acf");
        fs::write(&list, &whole).unwrap();
        fs::write(manifest, "\"AppState\" { \"name\" \"Half").unwrap();
        assert!(games(&Steam::below(&home)).contains(&"70"), "its number");
    }

    #[test]
    fn what_games_make_again_is_known() {
        let folder = tempfile::tempdir().unwrap();
        let users = add_game(folder.path(), "70", None);
        assert_eq!(remade(&users), [users.join("steamuser/AppData/Local/Temp")]);
    }

    #[test]
    fn saves_are_recognised_in_a_copy() {
        let path = "/mnt/Games/SteamLibrary/steamapps/compatdata/70/pfx/drive_c/users";
        assert_eq!(of_path(path), Some(Some("70")));
        let own = "/home/ada/.local/share/Steam/userdata";
        assert_eq!(of_path(own), Some(None));
        for other in ["/home/ada/users", "/pfx/drive_c/users", "/home/userdata"] {
            assert_eq!(of_path(other), None, "{other}");
        }
    }
}
