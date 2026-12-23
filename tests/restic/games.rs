//! The saves of Steam games, in a home folder of its own.

use super::*;
use std::process::ExitStatus;

/// Runs a test of this file again with `folder` as the home folder: Steam is
/// looked for there.
fn at_home(test: &str, folder: &Path) -> ExitStatus {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--ignored", "--nocapture"])
        .env("HOME", folder)
        .status()
        .unwrap()
}

#[test]
fn the_saves_follow_the_games() {
    let home = tempfile::tempdir().unwrap();
    assert!(at_home("games::saves", home.path()).success());
}

fn write(path: PathBuf, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn add_game(library: &Path, number: &str, name: &str, saves: usize) -> PathBuf {
    let apps = library.join("steamapps");
    let users = apps.join(format!("compatdata/{number}/pfx/drive_c/users"));
    for save in 0..saves {
        write(
            users.join(format!("steamuser/Saved Games/{save}.sav")),
            number,
        );
    }
    write(users.join("steamuser/AppData/Local/Temp/junk"), "temporary");
    let manifest = format!("\"AppState\" {{ \"appid\" \"{number}\" \"name\" \"{name}\" }}");
    write(apps.join(format!("appmanifest_{number}.acf")), &manifest);
    users
}

/// The names and the files of the games in a copy.
fn games(copy: &Copy) -> Vec<(&str, u64)> {
    let folders = copy.folders.iter();
    folders
        .filter_map(|one| Some((one.game.as_deref()?, one.files)))
        .collect()
}

#[test]
#[ignore = "started by the_saves_follow_the_games"]
fn saves() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let home = home.canonicalize().unwrap();
    let mut world = World::ready();
    let library = world.path("library").canonicalize();
    assert!(library.is_err(), "not there yet");
    let library = world.root.path().canonicalize().unwrap().join("library");
    let root = home.join(".local/share/Steam");
    let list = format!(
        "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
        root.display(),
        library.display()
    );
    write(root.join("steamapps/libraryfolders.vdf"), &list);
    let portal = add_game(&library, "400", "Portal", 5);
    // An old prefix shows the folders of the user through links.
    fs::create_dir(home.join("Documents")).unwrap();
    write(home.join("Documents/private"), "mine");
    symlink(home.join("Documents"), portal.join("steamuser/Documents")).unwrap();

    assert_eq!(games(&copied(world.copy())), [], "nobody asked for them");
    world.settings.game_saves = true;
    world.save();
    let copy = copied(world.copy());
    assert_eq!(games(&copy), [("Portal", 5)], "without the temporary files");
    assert_eq!(copy.folders[0].game, None);

    // A new game needs no click, and no copy of its own.
    add_game(&library, "620", "Portal 2", 3);
    assert_eq!(world.state(), State::UpToDate);
    let copy = copied(world.copy());
    assert_eq!(games(&copy), [("Portal", 5), ("Portal 2", 3)]);
    assert_eq!(copy.drops, []);

    // The saves come back under the number of their game.
    let saves: Vec<_> = copy
        .folders
        .iter()
        .filter(|one| one.game.is_some())
        .collect();
    let items = saves.iter().map(|one| one.path.clone()).collect();
    let taken = Order {
        items,
        ..order(&world, &copy.snapshot, &[])
    };
    fs::create_dir(world.path("back")).unwrap();
    let back = restore(&world.repository(), &taken, &Cancel::default(), |_| {}).unwrap();
    assert_eq!(back.files, 8);
    let first = back
        .folder
        .join("400/pfx/drive_c/users/steamuser/Saved Games/0.sav");
    assert_eq!(fs::read_to_string(first).unwrap(), "400");

    // One test out of many files is enough for all the games.
    assert!(matches!(world.test(), Outcome::Tested(test) if test.files > 0));

    // The disk of the library is not mounted.
    fs::rename(&library, world.path("away")).unwrap();
    let copy = copied(world.copy());
    assert_eq!(copy.drops.len(), 1, "one library and not every game");
    assert_eq!((copy.drops[0].before, copy.drops[0].after), (8, 0));
    assert_eq!(copy.drops[0].path, library.display().to_string());
    assert_eq!(copied(world.copy()).drops.len(), 1, "it does not fade");
    fs::rename(world.path("away"), &library).unwrap();
    assert_eq!(copied(world.copy()).drops, []);

    // Someone threw the prefix of one game away.
    fs::remove_dir_all(library.join("steamapps/compatdata/400")).unwrap();
    let copy = copied(world.copy());
    assert_eq!(copy.drops[0].game.as_deref(), Some("Portal"));
    let accepted = (copy.drops[0].path.clone(), jiff::Timestamp::now());
    world.settings.accepted_drops.extend([accepted]);
    world.save();
    assert_eq!(copied(world.copy()).drops, []);
}
