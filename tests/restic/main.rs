//! The engine against the real restic, on folders of its own. Linux only, and
//! restic 0.17 or newer must be in PATH.
//!
//! The keyring is an in-memory one, and nothing here talks to systemd or shows
//! a notification.
#![cfg(target_os = "linux")]

mod answers;
mod cleaning;
mod disks;
mod games;
mod held_back;
mod past;
mod servers;

use providence::engine::due::State;
use providence::engine::exclusion::Exclusion;
use providence::engine::history::{Copy, Entry, History, Outcome, RestoreTest, Task};
use providence::engine::notice::Notice;
use providence::engine::password::Password;
use providence::engine::presence::{self, Presence};
use providence::engine::progress::{self, Activity};
use providence::engine::repository::{self, NodeKind};
use providence::engine::request::{self, Request};
use providence::engine::restic::Cancel;
use providence::engine::restore::{Order, restore};
use providence::engine::restore_test::{self, Plan};
use providence::engine::run::{self, Heartbeat, Pass, Session};
use providence::engine::settings::{Destination, DiskKind, Settings};
use providence::engine::sheet::Sheet;
use providence::engine::status::{DestinationStatus, Status};
use providence::engine::unread::Reason;
use providence::engine::{Failure, Places, caches::Scan, disk, due, keyring, setup, sources};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Nobody plays during the tests, whatever runs on this computer.
fn session<'a>(notify: &'a dyn Fn(&Notice) -> Result<(), String>) -> Session<'a> {
    Session {
        notify,
        is_playing: &|| false,
    }
}

/// A user with files, a disk and Providence set up.
struct World {
    root: TempDir,
    places: Places,
    settings: Settings,
}

impl World {
    fn new() -> Self {
        static KEYRING: Once = Once::new();
        KEYRING.call_once(|| {
            keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());
        });

        let root = tempfile::tempdir().unwrap();
        let world = Self {
            places: Places::inside(root.path().join("providence")),
            settings: Settings {
                folders: vec![root.path().join("files")],
                ..Settings::default()
            },
            root,
        };
        fs::create_dir(world.files()).unwrap();
        fs::create_dir(world.path("disk")).unwrap();
        world
    }

    /// [`Self::new`], with a few files and a destination ready for a copy.
    fn ready() -> Self {
        let mut world = Self::new();
        for number in 0..5 {
            world.write(&format!("notes/{number}.txt"), format!("note {number}"));
        }
        world.write("letter.txt", "dear reader");
        world.add_destination();
        world
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.path().join(path)
    }

    fn files(&self) -> PathBuf {
        self.path("files")
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.files().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn add_destination(&mut self) {
        let mut destination = setup::destination(
            "Test disk".into(),
            self.path("disk/copies"),
            DiskKind::AlwaysPlugged,
        )
        .unwrap();
        let id = setup::create_repository(
            &self.places,
            &self.settings,
            &destination,
            &Cancel::default(),
        );
        destination.repository = Some(id.unwrap());
        destination.sheet_confirmed = true;
        self.settings.destinations.push(destination);
        self.save();
    }

    fn save(&self) {
        self.settings.save(&self.places).unwrap();
    }

    fn destination(&self) -> &Destination {
        &self.settings.destinations[0]
    }

    fn pass(&self) -> Pass {
        run::run(&self.places, session(&|_| Ok(()))).unwrap()
    }

    /// Asks for a copy, due or not, and returns how it went.
    fn copy(&self) -> Outcome {
        self.perform(Task::Copy)
    }

    fn perform(&self, task: Task) -> Outcome {
        request::ask(&self.places, &self.destination().id, Request::Do(task)).unwrap();
        self.pass();
        self.last(task)
    }

    /// A restore test that compares what was written a moment ago. The real one
    /// leaves such files alone, see [`Plan::quiet`].
    fn test(&self) -> Outcome {
        let (mut history, now) = (self.history(), jiff::Timestamp::now());
        let id = &self.destination().id;
        let (_, copy) = history.last_copy(id).unwrap();
        let plan = Plan {
            quiet: jiff::SignedDuration::from_hours(-1),
            ..Plan::new(&history, &self.settings, id, copy, now)
        };
        let folder = self.places.restore_test();
        let test = restore_test::run(&self.repository(), &plan, &folder, &Cancel::default());
        let outcome = test.map_or_else(Outcome::Failed, Outcome::Tested);
        history.add(Entry {
            destination: id.clone(),
            task: Task::RestoreTest,
            started: now,
            ended: jiff::Timestamp::now(),
            outcome: outcome.clone(),
            attempts: 1,
        });
        history.save(&self.places).unwrap();
        outcome
    }

    fn history(&self) -> History {
        History::open(&self.places).unwrap()
    }

    fn last(&self, task: Task) -> Outcome {
        let history = self.history();
        history
            .last(&self.destination().id, task)
            .unwrap()
            .outcome
            .clone()
    }

    fn state(&self) -> State {
        let now = jiff::ZonedDateTime::now();
        let folders = sources::expected(&self.settings);
        due::verdict(self.destination(), &self.history(), &folders, &now).state
    }

    fn repository(&self) -> repository::Repository {
        let cancel = Cancel::default();
        run::open(&self.places, &self.settings, self.destination(), &cancel).unwrap()
    }

    fn password(&self) -> Password {
        keyring::load(&self.destination().id, &Cancel::default()).unwrap()
    }

    /// Uses a restic that is a shell script around the real one, `$RESTIC`.
    fn wrap_restic(&mut self, script: &str) {
        let real = which("restic");
        let path = self.path("restic");
        let text = format!("#!/bin/sh\nRESTIC='{}'\n{script}\n", real.display());
        // Written under another name first: a file open for writing by one
        // thread cannot be run by another.
        fs::write(self.path("restic.new"), text).unwrap();
        fs::set_permissions(self.path("restic.new"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(self.path("restic.new"), &path).unwrap();
        self.settings.restic = Some(path);
        self.save();
    }
}

fn which(program: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|folder| folder.join(program))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("{program} is not in PATH"))
}

fn copied(outcome: Outcome) -> Copy {
    match outcome {
        Outcome::Copied(copy) => copy,
        other => panic!("no copy was made: {other:?}"),
    }
}

/// Every file, link and folder under `root`, with its content.
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut tree = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let content = if path.is_symlink() {
                format!("link to {}", fs::read_link(&path).unwrap().display()).into_bytes()
            } else if path.is_dir() {
                folders.push(path.clone());
                b"folder".into()
            } else {
                fs::read(&path).unwrap()
            };
            tree.insert(path.strip_prefix(root).unwrap().into(), content);
        }
    }
    tree
}

fn order(world: &World, snapshot: &str, items: &[&str]) -> Order {
    let files = world.files();
    Order {
        snapshot: snapshot.into(),
        items: items
            .iter()
            .map(|item| files.join(item).display().to_string())
            .collect(),
        into: world.path("back"),
        name: "Files".into(),
        unfinished: "(unfinished)".into(),
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

const TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55";

#[test]
fn everything_comes_back_with_restic_alone_and_the_recovery_sheet() {
    let mut world = World::new();
    world.write("letters/été [final] *.txt", "à bientôt");
    world.write("letters/a\\b $HOME.txt", "odd");
    world.write("empty.txt", "");
    world.write("photo.raw", vec![7; 3_000_000]);
    fs::create_dir(world.files().join("empty folder")).unwrap();
    symlink("empty.txt", world.files().join("link")).unwrap();
    let expected = tree(&world.files());

    world.write("disk.iso", "left out by its name");
    world.write("!odd/x", "left out by a name restic could misread");
    world.write("old [1]/x", "left out by its path");
    world.write("target/big", "a cache");
    world.write("target/CACHEDIR.TAG", TAG);
    let old = world.files().join("old [1]").display().to_string();
    world.settings.exclusions = ["*.iso", "!odd", &old]
        .map(|text| Exclusion::parse(text).unwrap())
        .into();
    world.add_destination();

    assert_eq!(world.pass(), Pass::Fine);

    let copy = copied(world.last(Task::Copy));
    assert_eq!(
        (copy.files, copy.unread_count),
        (5, 0),
        "4 files and the tag"
    );
    assert_eq!(copy.folders.len(), 1);
    assert_eq!(copy.folders[0].files, 5);
    assert_eq!(world.state(), State::UpToDate);
    let skipped = Scan::load(&world.places).unwrap();
    assert_eq!(skipped.caches.len(), 1);
    assert_eq!((skipped.caches[0].files, skipped.caches[0].bytes), (1, 7));

    // Now without Providence: the commands as they are on the sheet.
    let now = jiff::ZonedDateTime::now();
    let sheet = Sheet::new(world.destination(), world.password(), &now);
    let elsewhere = world.path("another computer");
    fs::create_dir(&elsewhere).unwrap();
    for command in sheet.steps.iter().filter_map(|step| step.command.as_ref()) {
        let mut shell = Command::new("sh")
            .args(["-c", command])
            .current_dir(&elsewhere)
            .env("HOME", &elsewhere)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        writeln!(shell.stdin.take().unwrap(), "{}", sheet.password.reveal()).unwrap();
        assert!(shell.wait().unwrap().success(), "{command}");
    }

    let target = elsewhere.join(
        names(&elsewhere)
            .into_iter()
            .find(|n| !n.starts_with('.'))
            .unwrap(),
    );
    let mut found = tree(&target.join(world.files().strip_prefix("/").unwrap()));
    // restic keeps the tag of the cache it leaves out.
    found.remove(Path::new("target")).unwrap();
    found.remove(Path::new("target/CACHEDIR.TAG")).unwrap();
    assert_eq!(found, expected);
}

#[test]
fn a_selection_comes_back_as_it_was_that_day() {
    let world = World::ready();
    let first = copied(world.copy());
    world.write("letter.txt", "rewritten");
    fs::remove_dir_all(world.files().join("notes")).unwrap();
    let second = copied(world.copy());
    let repository = world.repository();
    let cancel = Cancel::default();

    let snapshots = repository.snapshots(&cancel).unwrap();
    let ids: Vec<_> = snapshots.iter().map(|snapshot| &snapshot.id).collect();
    assert_eq!(ids, [&first.snapshot, &second.snapshot]);

    let files = world.files().display().to_string();
    let nodes = repository.list(&first.snapshot, &files, &cancel).unwrap();
    let listed: Vec<_> = nodes
        .iter()
        .map(|node| {
            (
                node.path.strip_prefix(&files).unwrap(),
                node.kind,
                node.size,
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("/notes", NodeKind::Folder, 0),
            ("/letter.txt", NodeKind::File, 11)
        ]
    );

    fs::create_dir(world.path("back")).unwrap();
    let order = order(&world, &first.snapshot, &["notes/1.txt", "letter.txt"]);
    let mut amounts = 0;
    let restored = restore(&repository, &order, &cancel, |_| amounts += 1).unwrap();
    assert_eq!((restored.files, restored.bytes), (2, 17));
    assert_eq!(restored.folder, world.path("back/Files"));
    let back = tree(&restored.folder);
    assert_eq!(back[Path::new("letter.txt")], b"dear reader");
    assert_eq!(back[Path::new("notes/1.txt")], b"note 1");
    assert_eq!(back.len(), 3, "nothing else came along");

    // Again: the first folder is not touched.
    let again = restore(&repository, &order, &cancel, |_| {}).unwrap();
    assert_eq!(again.folder, world.path("back/Files 2"));
    assert_eq!(names(&world.path("back")), ["Files", "Files 2"]);
}

#[test]
fn unreadable_and_missing_files_are_told_and_the_rest_is_copied() {
    let mut world = World::ready();
    let secret = world.files().join("notes/2.txt");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&secret).is_ok() {
        panic!("run this test as an ordinary user: root can read everything");
    }
    let gone = world.path("gone");
    world.settings.folders.push(gone.clone());
    world.save();

    assert_eq!(world.pass(), Pass::Fine);

    let copy = copied(world.last(Task::Copy));
    assert_eq!(copy.files, 5);
    assert_eq!(copy.unread.len(), 1);
    assert_eq!(copy.unread[0].path, secret.display().to_string());
    assert_eq!(copy.unread[0].reason, Reason::NotAllowed);
    assert!(copy.unread[0].since.is_some());
    assert_eq!(copy.unread_count, 1);
    assert_eq!(copy.missing, [gone.display().to_string()]);
    assert!(copy.is_partial());

    // Nothing left at all is a failure, not an empty success.
    fs::rename(world.files(), world.path("moved")).unwrap();
    assert_eq!(world.copy(), Outcome::Failed(Failure::NothingToCopy));
    assert_eq!(world.state(), State::Failed);
}

#[test]
fn a_folder_that_lost_its_files_is_told() {
    let world = World::ready();
    world.copy();
    fs::remove_dir_all(world.files().join("notes")).unwrap();

    let copy = copied(world.copy());

    assert_eq!(copy.drops.len(), 1);
    assert_eq!((copy.drops[0].before, copy.drops[0].after), (6, 1));
}

#[test]
fn copies_inside_a_copied_folder_do_not_copy_themselves() {
    let mut world = World::ready();
    world.settings.folders = vec![world.root.path().into()];
    world.save();

    world.copy();
    let copy = copied(world.copy());

    let repository = world.repository();
    let mut inside = 0;
    let disk = world.path("disk").display().to_string();
    repository
        .walk(&copy.snapshot, &[disk], &Cancel::default(), |_| inside += 1)
        .unwrap();
    assert_eq!(
        inside, 1,
        "the folder that holds the copies, and nothing in it"
    );
}

#[test]
fn an_absent_disk_waits_and_receives_nothing() {
    let world = World::ready();
    world.copy();
    // The mount point stays, empty, as it does for a disk in fstab.
    fs::rename(world.path("disk"), world.path("drawer")).unwrap();
    fs::create_dir(world.path("disk")).unwrap();

    assert_eq!(world.copy(), Outcome::Failed(Failure::DestinationAbsent));
    assert_eq!(world.copy(), Outcome::Failed(Failure::DestinationAbsent));
    assert_eq!(names(&world.path("disk")), Vec::<String>::new());
    assert_eq!(world.state(), State::UpToDate, "copied today");
    let history = world.history();
    assert_eq!(
        history
            .last(&world.destination().id, Task::Copy)
            .unwrap()
            .attempts,
        2
    );

    fs::remove_dir(world.path("disk")).unwrap();
    fs::rename(world.path("drawer"), world.path("disk")).unwrap();
    copied(world.copy());
}

#[test]
fn a_disk_unplugged_during_a_check_is_absent_and_not_damaged() {
    let mut world = World::ready();
    world.copy();
    let (disk, drawer) = (world.path("disk"), world.path("drawer"));
    world.wrap_restic(&format!(
        "case \"$*\" in *' check '*) mv '{}' '{}'; exit 1;; esac\nexec \"$RESTIC\" \"$@\"",
        disk.display(),
        drawer.display()
    ));

    let check = world.perform(Task::ReadCheck);

    assert_eq!(check, Outcome::Failed(Failure::Unplugged));
    assert_eq!(world.state(), State::UpToDate);
}

#[test]
fn another_disk_at_the_same_place_is_refused() {
    let world = World::ready();
    let mut other = World::ready();
    let copies = world.path("disk/copies");
    fs::rename(&copies, world.path("mine")).unwrap();
    fs::rename(other.path("disk/copies"), &copies).unwrap();
    let before = names(&copies.join("snapshots"));

    // Other copies, another password.
    assert_eq!(world.copy(), Outcome::Failed(Failure::WrongPassword));
    // Other copies, same password.
    keyring::store(&world.destination().id, &other.password()).unwrap();
    assert_eq!(world.copy(), Outcome::Failed(Failure::WrongRepository));
    assert_eq!(world.state(), State::Failed);
    assert_eq!(names(&copies.join("snapshots")), before);
    other.settings.destinations.clear();
}

#[test]
fn a_lost_password_is_typed_again_from_the_sheet() {
    let world = World::ready();
    let good = world.password();
    let destination = world.destination();
    let open = |typed: &str| {
        let cancel = Cancel::default();
        let (places, settings) = (&world.places, &world.settings);
        setup::open_repository(places, settings, destination, typed, false, &cancel)
            .map(|opened| opened.number)
    };

    keyring::forget(&destination.id).unwrap();
    assert_eq!(world.copy(), Outcome::Failed(Failure::PasswordMissing));

    assert_eq!(open("not-the-one"), Err(Failure::WrongPassword));
    assert_eq!(
        keyring::load(&destination.id, &Cancel::default()),
        Err(Failure::PasswordMissing)
    );

    // Without its dashes and in capitals, as one writes on paper.
    let typed = good.reveal().replace('-', " ").to_uppercase();
    assert_eq!(open(&typed).ok(), destination.repository);
    copied(world.copy());
}

/// The sheet is tried on the copies, and not against the keyring.
#[test]
fn the_password_on_the_sheet_is_tried_on_the_copies() {
    let world = World::ready();
    let good = world.password();
    let destination = world.destination();
    keyring::forget(&destination.id).unwrap();
    let try_it = |typed: &str| {
        let cancel = Cancel::default();
        setup::try_sheet(&world.places, &world.settings, destination, typed, &cancel)
    };

    assert_eq!(try_it(good.reveal()), Ok(()));
    assert_eq!(try_it("7k2m"), Err(Failure::WrongPassword));
    assert_eq!(
        keyring::load(&destination.id, &Cancel::default()),
        Err(Failure::PasswordMissing),
        "a try changes nothing"
    );
    fs::rename(world.path("disk"), world.path("away")).unwrap();
    assert_eq!(try_it(good.reveal()), Err(Failure::DestinationAbsent));
}

/// Slows restic down, so there is time to interrupt it.
const SLOW: &str = r#"exec "$RESTIC" --limit-upload 2000 "$@""#;

fn wait_for_a_copy(places: &Places) {
    let start = Instant::now();
    loop {
        if let Activity::Running(Some(running)) = progress::activity(places)
            && running.amount.bytes > 0
        {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the copy never started"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn large_and_slow() -> World {
    let mut world = World::ready();
    let mut noise = vec![0; 60_000_000];
    getrandom::fill(&mut noise).unwrap();
    world.write("large.bin", noise);
    world.wrap_restic(SLOW);
    world
}

#[test]
fn a_stopped_copy_leaves_no_lock_and_goes_on_later() {
    let mut world = large_and_slow();
    std::thread::scope(|scope| {
        let pass = scope.spawn(|| world.pass());
        wait_for_a_copy(&world.places);
        assert_eq!(world.pass(), Pass::AlreadyRunning);
        request::stop(&world.places).unwrap();
        assert_eq!(pass.join().unwrap(), Pass::Fine);
    });

    assert_eq!(world.last(Task::Copy), Outcome::Failed(Failure::Stopped));
    assert_eq!(world.state(), State::Waiting);
    assert_eq!(progress::activity(&world.places), Activity::Idle);
    assert_eq!(
        names(&world.path("disk/copies/locks")),
        Vec::<String>::new()
    );

    world.settings.restic = None;
    world.save();
    assert_eq!(world.pass(), Pass::Fine);
    copied(world.last(Task::Copy));
}

/// The other half of the next test, in a process that gets killed.
#[test]
#[ignore = "started by a_killed_pass_is_noticed_and_repaired"]
fn pass_in_another_process() {
    let world = World::new();
    let places = Places::inside(std::env::var_os("PROVIDENCE_TEST_PLACES").unwrap().into());
    let settings = Settings::load(&places).unwrap();
    let password = Password::typed(&std::env::var("PROVIDENCE_TEST_PASSWORD").unwrap()).unwrap();
    keyring::store(&settings.destinations[0].id, &password).unwrap();
    drop(world);
    run::run(&places, session(&|_| Ok(()))).unwrap();
}

#[test]
fn a_killed_pass_is_noticed_and_repaired() {
    let mut world = large_and_slow();
    let mut killed: Child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pass_in_another_process", "--ignored"])
        .env("PROVIDENCE_TEST_PLACES", world.path("providence"))
        .env("PROVIDENCE_TEST_PASSWORD", world.password().reveal())
        .stdout(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    wait_for_a_copy(&world.places);
    // The whole group: restic dies with the pass, as in a power cut.
    let group = rustix::process::Pid::from_child(&killed);
    rustix::process::kill_process_group(group, rustix::process::Signal::KILL).unwrap();
    killed.wait().unwrap();

    assert!(matches!(
        progress::activity(&world.places),
        Activity::CutShort(_)
    ));
    assert_eq!(
        names(&world.path("disk/copies/locks")).len(),
        1,
        "a dead lock"
    );

    world.settings.restic = None;
    world.save();
    assert_eq!(world.pass(), Pass::Fine);

    let entries: Vec<Entry> = world.history().entries;
    assert_eq!(entries[0].outcome, Outcome::Failed(Failure::Interrupted));
    assert_eq!(copied(entries[1].outcome.clone()).files, 7);
    // The read check takes the exclusive lock: the dead one is gone.
    assert_eq!(world.last(Task::ReadCheck), Outcome::Checked { part: 1 });
    assert_eq!(world.state(), State::UpToDate);
}

/// Runs a test of this file again, in a user namespace where `folder` is a
/// disk of `megabytes`.
fn on_a_small_disk(test: &str, megabytes: u32) {
    let folder = tempfile::tempdir().unwrap();
    let status = Command::new("unshare")
        .args([
            "--user",
            "--map-current-user",
            "--keep-caps",
            "--mount",
            "sh",
            "-c",
        ])
        .arg(r#"mount -t tmpfs -o "size=$1m" tmpfs "$2" || exit 77; shift 2; exec "$@""#)
        .arg("sh")
        .arg(megabytes.to_string())
        .arg(folder.path())
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--ignored", "--nocapture"])
        .env("PROVIDENCE_TEST_DISK", folder.path())
        .status()
        .unwrap();
    if matches!(status.code(), Some(1 | 77)) && std::env::var_os("CI").is_none() {
        // 1 is unshare itself, refused; a failed test exits with 101.
        eprintln!("SKIPPED: this system does not let a user mount a small disk");
        return;
    }
    assert!(status.success());
}

/// The user namespace of a small disk knows a single user, so restic cannot give
/// `/tmp` back to root there. A restore test made today is not due again.
fn no_restore_test_today(world: &World) {
    let mut history = world.history();
    history.add(Entry {
        destination: world.destination().id.clone(),
        task: Task::RestoreTest,
        started: jiff::Timestamp::now(),
        ended: jiff::Timestamp::now(),
        outcome: Outcome::Tested(RestoreTest::default()),
        attempts: 1,
    });
    history.save(&world.places).unwrap();
}

#[test]
fn a_full_disk_is_red_and_the_older_copies_stay() {
    on_a_small_disk("full_disk", 24);
}

#[test]
#[ignore = "started by a_full_disk_is_red_and_the_older_copies_stay"]
fn full_disk() {
    let disk = PathBuf::from(std::env::var_os("PROVIDENCE_TEST_DISK").unwrap());
    let mut world = World::ready();
    let mut destination =
        setup::destination("Small".into(), disk.join("copies"), DiskKind::Removable).unwrap();
    let cancel = Cancel::default();
    destination.repository = Some(
        setup::create_repository(&world.places, &world.settings, &destination, &cancel).unwrap(),
    );
    destination.sheet_confirmed = true;
    world.settings.destinations = vec![destination];
    world.save();
    no_restore_test_today(&world);
    let first = copied(world.copy());
    // Something else of the user, removed later to make room.
    fs::write(disk.join("film"), vec![7; 8_000_000]).unwrap();

    let mut noise = vec![0; 40_000_000];
    getrandom::fill(&mut noise).unwrap();
    world.write("large.bin", &noise);
    // Stopped by Providence or by the disk, whichever comes first.
    let full = world.copy();
    assert!(
        matches!(
            full,
            Outcome::Failed(Failure::DiskFull | Failure::NoReserve { .. })
        ),
        "{full:?}"
    );
    assert_eq!(world.state(), State::Failed);

    // What was there can still be read, without room to write a lock.
    let repository = world.repository();
    assert_eq!(repository.snapshots(&cancel).unwrap().len(), 1);
    fs::create_dir(world.path("back")).unwrap();
    let order = order(&world, &first.snapshot, &["letter.txt"]);
    assert_eq!(
        restore(&repository, &order, &cancel, |_| {}).unwrap().files,
        1
    );

    // With nearly nothing left, the next one does not even start.
    let left = || disk::free_space(&disk).unwrap();
    fs::write(
        disk.join("song"),
        vec![7; (left() as usize).saturating_sub(1_000_000)],
    )
    .unwrap();
    let refused = world.copy();
    assert!(
        matches!(refused, Outcome::Failed(Failure::NoReserve { free, reserve }) if free < reserve),
        "{refused:?}"
    );

    // The copies that are there are still read again when it is time.
    let mut history = world.history();
    let old = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(40 * 24);
    for entry in &mut history.entries {
        if entry.task == Task::ReadCheck {
            entry.ended = old;
        }
    }
    history.save(&world.places).unwrap();
    world.pass();
    let history = world.history();
    let id = &world.destination().id;
    let last = history.last(id, Task::ReadCheck).unwrap();
    assert!(last.outcome.is_success() && last.ended > old, "{last:?}");
    assert_eq!(world.state(), State::Failed, "and the disk is still full");

    // Room is made: back to normal, without any repair.
    fs::remove_file(disk.join("film")).unwrap();
    fs::remove_file(disk.join("song")).unwrap();
    fs::remove_file(world.files().join("large.bin")).unwrap();
    copied(world.copy());
    assert_eq!(world.state(), State::UpToDate, "{:?}", world.history());
}

#[test]
fn a_restore_larger_than_the_disk_does_not_start() {
    on_a_small_disk("restore_on_a_small_disk", 8);
}

#[test]
#[ignore = "started by a_restore_larger_than_the_disk_does_not_start"]
fn restore_on_a_small_disk() {
    let disk = PathBuf::from(std::env::var_os("PROVIDENCE_TEST_DISK").unwrap());
    let world = World::ready();
    world.write("large.bin", vec![1; 20_000_000]);
    let copy = copied(world.copy());

    let order = Order {
        into: disk.clone(),
        ..order(&world, &copy.snapshot, &["large.bin"])
    };
    let error = restore(&world.repository(), &order, &Cancel::default(), |_| {}).unwrap_err();

    assert_eq!((error.failure, error.kept), (Failure::DiskFull, None));
    assert_eq!(names(&disk), Vec::<String>::new());
}

#[test]
fn a_damaged_repository_never_looks_healthy() {
    let world = World::ready();
    let copy = copied(world.copy());
    for (path, mut content) in tree(&world.path("disk/copies/data")) {
        if content != b"folder" {
            let middle = content.len() / 2;
            content[middle] ^= 1;
            content[5] ^= 1;
            let path = world.path("disk/copies/data").join(path);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            fs::write(&path, content).unwrap();
        }
    }

    let test = world.perform(Task::RestoreTest);
    assert!(
        matches!(test, Outcome::Failed(Failure::Damaged { .. })),
        "{test:?}"
    );
    assert_eq!(world.state(), State::Failed);
    assert!(
        !world.places.restore_test().exists(),
        "nothing readable is left"
    );

    fs::create_dir(world.path("back")).unwrap();
    let order = order(&world, &copy.snapshot, &["notes", "letter.txt"]);
    let error = restore(&world.repository(), &order, &Cancel::default(), |_| {}).unwrap_err();
    assert!(
        matches!(error.failure, Failure::Damaged { .. }),
        "{error:?}"
    );
    assert_ne!(names(&world.path("back")), ["Files"]);
}

/// restic keeps the lists of files in its cache. A test that read them from
/// there would pass on a disk that lost them.
#[test]
fn damage_behind_the_cache_is_found_by_the_test() {
    let world = World::ready();
    let copy = copied(world.copy());
    // The packs restic keeps a copy of hold the folders, not the files.
    let cached = tree(&world.places.restic_cache());
    let packs: Vec<_> = cached
        .iter()
        .filter(|(path, content)| {
            path.to_string_lossy().contains("/data/") && *content != b"folder"
        })
        .map(|(path, _)| path.file_name().unwrap().to_str().unwrap().to_string())
        .collect();
    assert!(!packs.is_empty(), "the cache is warm");
    for pack in packs {
        let path = world.path("disk/copies/data").join(&pack[..2]).join(&pack);
        let mut content = fs::read(&path).unwrap();
        for byte in content.iter_mut().step_by(16) {
            *byte ^= 1;
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(&path, content).unwrap();
    }

    fs::create_dir(world.path("back")).unwrap();
    let order = order(&world, &copy.snapshot, &["letter.txt"]);
    let from_cache = restore(&world.repository(), &order, &Cancel::default(), |_| {});
    assert!(from_cache.is_ok(), "the cache hides it: {from_cache:?}");

    let test = world.perform(Task::RestoreTest);
    assert!(matches!(test, Outcome::Failed(_)), "{test:?}");
    assert_eq!(world.state(), State::Failed);
}

/// What the window and `providence status` make of the last look at a disk.
fn seen(world: &World) -> DestinationStatus {
    let looks = presence::of_all(&world.places, &world.settings);
    let now = jiff::ZonedDateTime::now();
    DestinationStatus::all(&world.settings, &world.history(), &looks, &now).remove(0)
}

#[test]
fn copies_removed_behind_our_back_are_missed() {
    let mut world = World::ready();
    let copies: Vec<_> = (0..3)
        .map(|number| {
            world.write("day.txt", format!("day {number}"));
            copied(world.copy()).snapshot
        })
        .collect();
    assert!(!seen(&world).needs_attention());
    let remove = |number: &str| {
        let path = world.path("disk/copies/snapshots").join(number);
        fs::remove_file(path).unwrap();
    };
    remove(&copies[0]);
    remove(&copies[2]);
    world.copy();

    let status = seen(&world);
    let gone: Vec<_> = status.gone.iter().map(|one| &one.snapshot).collect();
    assert_eq!(gone, [&copies[0], &copies[2]]);
    assert_eq!(status.verdict.state, State::UpToDate, "there is a new copy");
    assert!(status.needs_attention());
    assert!(status.last_seen.is_some());

    // The newest ones go too: what is left decides, and a pass copies again.
    let newest = status.last_copy.unwrap().1.snapshot;
    remove(&newest);
    let history = world.history();
    let snapshots = world.repository().snapshots(&Cancel::default()).unwrap();
    let id = world.destination().id.clone();
    let now = jiff::Timestamp::now();
    Presence::take(&history, &id, &snapshots, None, now)
        .save(&world.places, &id)
        .unwrap();
    assert_eq!(seen(&world).last_copy.unwrap().1.snapshot, copies[1]);

    // The user says that they removed them.
    let numbers = seen(&world).gone.into_iter().map(|one| one.snapshot);
    world.settings.known_gone.extend(numbers);
    world.save();
    assert!(!seen(&world).needs_attention());
}

/// A test takes files from the oldest copy too, and notices a file whose
/// content changed while its size and both its dates stayed the same.
#[test]
fn a_file_changed_behind_its_dates_is_told_until_it_is_settled() {
    let mut world = World::ready();
    let first = copied(world.copy());
    world.copy();
    let test = world.perform(Task::RestoreTest);
    assert!(
        matches!(&test, Outcome::Tested(test) if test.from_oldest == 2
            && test.files == 8
            && (test.compared, test.recent) == (0, 8)),
        "nothing is said of files written a moment ago: {test:?}"
    );

    // Nothing can put the change time back, so restic is made to report the
    // new one: this is what a disk that rots looks like.
    let letter = world.files().join("letter.txt");
    let date = fs::metadata(&letter).unwrap().modified().unwrap();
    fs::write(&letter, "dear writer").unwrap();
    let file = fs::File::options().write(true).open(&letter).unwrap();
    file.set_modified(date).unwrap();
    let changed = {
        use std::os::unix::fs::MetadataExt;
        let now = fs::metadata(&letter).unwrap();
        let nanoseconds = i32::try_from(now.ctime_nsec()).unwrap();
        jiff::Timestamp::new(now.ctime(), nanoseconds).unwrap()
    };
    world.wrap_restic(&format!(
        r#"echo "$*" >> {log}
case "$*" in
*" ls "*) "$RESTIC" "$@" | sed '/letter.txt/s/"ctime":"[^"]*"/"ctime":"{changed}"/';;
*) exec "$RESTIC" "$@";;
esac"#,
        log = world.path("log").display()
    ));
    let different = |outcome: &Outcome| match outcome {
        Outcome::Tested(test) => test.different.clone(),
        other => panic!("{other:?}"),
    };
    let found = different(&world.test());
    let path = letter.display().to_string();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, path);
    let status = seen(&world);
    assert_eq!(status.verdict.state, State::UpToDate, "the copies are good");
    assert!(status.needs_attention());

    // Still there the next time, since the same day.
    assert_eq!(different(&world.test()), found);

    // The old content can be taken back.
    fs::create_dir(world.path("back")).unwrap();
    let order = order(&world, &found[0].snapshot, &["letter.txt"]);
    let back = restore(&world.repository(), &order, &Cancel::default(), |_| {}).unwrap();
    let old = fs::read_to_string(back.folder.join("letter.txt")).unwrap();
    assert_eq!(old, "dear reader");

    // Someone puts it in place of the other one. Only the content tells: the
    // date is the one of the copy, as after any restore.
    let before = world.history();
    let bad = world.path("bad.txt");
    fs::rename(&letter, &bad).unwrap();
    fs::copy(back.folder.join("letter.txt"), &letter).unwrap();
    let file = fs::File::options().write(true).open(&letter).unwrap();
    file.set_modified(date).unwrap();
    let id = world.destination().id.clone();
    let is_due = |world: &World| {
        let now = jiff::ZonedDateTime::now();
        due::check_is_due(Task::RestoreTest, &id, &world.history(), &now)
    };
    assert!(is_due(&world), "the next pass looks again");
    assert_eq!(different(&world.test()), []);
    assert!(!is_due(&world) && !seen(&world).needs_attention());

    // Moving the bad one around settles nothing.
    before.save(&world.places).unwrap();
    fs::rename(&bad, &letter).unwrap();
    assert_eq!(different(&world.test()).len(), 1);

    // Or the new one is right: the next copy reads every file again.
    let now = jiff::Timestamp::now();
    world.settings.accepted_changes.insert(path, now);
    world.save();
    assert!(!seen(&world).needs_attention());
    let copy = copied(world.copy());
    let log = fs::read_to_string(world.path("log")).unwrap();
    assert_eq!(log.matches(" --force ").count(), 1);
    world.copy();
    let log = fs::read_to_string(world.path("log")).unwrap();
    assert_eq!(log.matches(" --force ").count(), 1, "once is enough");
    assert_eq!(different(&world.test()), []);
    let new = Order {
        name: "New".into(),
        ..self::order(&world, &copy.snapshot, &["letter.txt"])
    };
    let back = restore(&world.repository(), &new, &Cancel::default(), |_| {}).unwrap();
    let new = fs::read_to_string(back.folder.join("letter.txt")).unwrap();
    assert_eq!(new, "dear writer");
    assert_ne!(copy.snapshot, first.snapshot);
}

/// Each chosen folder has its file in the test, the smallest one too.
#[test]
fn every_folder_takes_part_in_the_test() {
    let mut world = World::ready();
    for number in 0..60 {
        world.write(&format!("many/{number}"), format!("{number}"));
    }
    let small = world.path("small");
    fs::create_dir(&small).unwrap();
    fs::write(small.join("one.txt"), "one").unwrap();
    world.settings.folders.push(small.clone());
    world.save();
    world.copy();
    // Read by nobody else, and changed: a test that takes it does not compare
    // it.
    fs::write(small.join("one.txt"), "two").unwrap();

    for _ in 0..3 {
        let Outcome::Tested(test) = world.test() else {
            panic!("the test failed");
        };
        assert_eq!((test.files, test.compared), (20, 19));
        assert_eq!(test.changed_since(), 1);
    }
}

/// On a new computer, the copies bring back what was chosen.
#[test]
fn the_settings_are_in_the_copies() {
    let mut world = World::new();
    world.write("letter.txt", "dear reader");
    world.settings.exclusions = ["*.json", "Providence", "*.iso"]
        .map(|text| Exclusion::parse(text).unwrap())
        .into();
    world.add_destination();
    let password = world.password();

    let copy = copied(world.copy());
    assert_eq!(copy.files, 1, "the files of the user, and no other");
    assert_eq!(copy.folders.len(), 1);
    let snapshots = world.repository().snapshots(&Cancel::default()).unwrap();
    assert_eq!(snapshots[0].paths.len(), 2);

    let places = Places::inside(world.path("another computer"));
    let new = setup::destination(
        "Disk".into(),
        world.path("disk/copies"),
        DiskKind::AlwaysPlugged,
    )
    .unwrap();
    let open = |settings: &Settings, is_new_here: bool| {
        let (cancel, typed) = (Cancel::default(), password.reveal());
        setup::open_repository(&places, settings, &new, typed, is_new_here, &cancel).unwrap()
    };
    // Someone may choose a folder before saying that there are copies.
    let ticked = Settings {
        folders: vec![world.path("ticked")],
        ..Settings::default()
    };
    let opened = open(&ticked, true);
    let found = opened.settings.expect("the settings are in the copy");
    assert_eq!(found.folders, world.settings.folders);
    assert_eq!(found.exclusions, world.settings.exclusions);
    let text = serde_json::to_string(&found).unwrap();
    assert!(!text.contains(password.reveal()));
    // A computer that has its own list keeps it.
    assert!(open(&world.settings, false).settings.is_none());
}

/// Some keep their settings in one folder, with links to it.
#[test]
fn settings_behind_a_link_are_in_the_copies_too() {
    let world = World::ready();
    let settings = world.places.settings();
    let folder = settings.parent().unwrap();
    fs::rename(folder, world.path("dotfiles")).unwrap();
    symlink(world.path("dotfiles"), folder).unwrap();

    let copy = copied(world.copy());
    assert_eq!((copy.files, copy.folders.len()), (6, 1), "{copy:?}");
    let found = world.repository().settings(&Cancel::default()).unwrap();
    assert_eq!(found.as_ref(), Some(&world.settings));
}

/// The setup of a new computer ends before the folders are back.
#[test]
fn a_new_computer_waits_for_its_folders() {
    let mut world = World::ready();
    let away = |world: &World| fs::rename(world.files(), world.path("lost")).unwrap();
    // The first computer never made a copy: that is a mistake in the list.
    away(&world);
    assert_eq!(world.copy(), Outcome::Failed(Failure::NothingToCopy));
    fs::rename(world.path("lost"), world.files()).unwrap();
    copied(world.copy());
    away(&world);
    assert_eq!(world.copy(), Outcome::Failed(Failure::NothingToCopy));

    world.places = Places::inside(world.path("another computer"));
    world.save();
    world.pass();
    assert_eq!(
        world.last(Task::Copy),
        Outcome::Failed(Failure::FoldersNotBack)
    );
    assert_eq!(world.state(), State::Waiting);
    // They come back, and the first copy is made.
    fs::rename(world.path("lost"), world.files()).unwrap();
    world.pass();
    assert_eq!(world.state(), State::UpToDate);
}

/// A bar of the desktop asks every minute: no window that unlocks the keyring,
/// and no restic.
#[test]
fn the_status_is_read_without_the_password() {
    let mut world = World::ready();
    world.copy();
    let called = world.path("called");
    world.wrap_restic(&format!("touch '{}'; exit 1", called.display()));
    let entry = keyring_core::Entry::new("Providence", &world.destination().id).unwrap();
    let mock: &keyring_core::mock::Cred = entry.as_any().downcast_ref().unwrap();
    mock.set_error(keyring_core::Error::NoStorageAccess("locked".into()));

    let now = jiff::ZonedDateTime::now();
    let status = Status::read(&world.places, &now).unwrap();
    let json = serde_json::to_value(status.report()).unwrap();
    assert_eq!(json["destinations"][0]["state"], "up_to_date");
    assert_eq!(json["destinations"][0]["missing_copies"], 0);
    assert!(json["destinations"][0]["last_seen"].is_string());

    assert!(!called.exists());
    let answer = keyring::load(&world.destination().id, &Cancel::default());
    assert_eq!(answer, Err(Failure::KeyringLocked), "nobody asked before");
}

#[test]
fn a_cancelled_restore_leaves_nothing() {
    let mut world = World::ready();
    let copy = copied(world.copy());
    world.wrap_restic(
        r#"case "$*" in *" restore "*) exec sleep 30;; *) exec "$RESTIC" "$@";; esac"#,
    );
    fs::create_dir(world.path("back")).unwrap();
    let repository = world.repository();
    let order = order(&world, &copy.snapshot, &["notes"]);
    let cancel = Cancel::default();

    let start = Instant::now();
    let error = std::thread::scope(|scope| {
        let restoring = scope.spawn(|| restore(&repository, &order, &cancel, |_| {}));
        while names(&world.path("back")).is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(names(&world.path("back")), ["Files (unfinished)"]);
        std::thread::sleep(Duration::from_millis(200));
        cancel.stop();
        restoring.join().unwrap().unwrap_err()
    });

    assert!(start.elapsed() < Duration::from_secs(20));
    assert_eq!((error.failure, error.kept), (Failure::Stopped, None));
    assert_eq!(names(&world.path("back")), Vec::<String>::new());
}

/// Whatever restic answers, only a complete copy is a copy.
#[test]
fn strange_answers_are_failures() {
    let mut world = World::ready();
    let summary = r#"{"message_type":"summary","files_new":1,"files_changed":0,"data_added":1,"total_files_processed":1,"total_bytes_processed":1,"snapshot_id":"ab"}"#;
    for (answer, code, expected) in [
        ("", 1, None),
        ("", 2, None),
        (summary, 10, Some(Failure::DestinationAbsent)),
        (summary, 11, Some(Failure::RepositoryBusy)),
        (summary, 12, Some(Failure::WrongPassword)),
        (summary, 130, Some(Failure::Interrupted)),
        (summary, 42, None),
        // Said to have worked, but the answer is cut or empty.
        (&summary[..60], 0, None),
        ("", 0, None),
        ("", 3, None),
    ] {
        world.wrap_restic(&format!(
            "case \"$*\" in *' backup '*) echo '{answer}'; exit {code};; esac\nexec \"$RESTIC\" \"$@\""
        ));
        let Outcome::Failed(failure) = world.copy() else {
            panic!("code {code} with {answer:?} is a success");
        };
        match expected {
            Some(expected) => assert_eq!(failure, expected),
            None => {
                assert!(
                    matches!(&failure, Failure::Restic { code: found, .. } if *found == Some(code))
                );
                assert_eq!(world.state(), State::Failed);
            }
        }
        assert_ne!(world.state(), State::UpToDate);
    }

    world.wrap_restic("echo 'restic 0.16.5 compiled with go'");
    let found = "0.16.5".to_string();
    assert_eq!(
        world.copy(),
        Outcome::Failed(Failure::ResticTooOld { found })
    );
    world.settings.restic = Some(world.path("no-such-program"));
    world.save();
    assert_eq!(world.copy(), Outcome::Failed(Failure::ResticMissing));
}

#[test]
fn the_password_goes_through_the_pipe_and_nowhere_else() {
    let mut world = World::ready();
    let seen = world.path("seen");
    world.wrap_restic(&format!(
        "{{ echo \"$@\"; env; }} >> '{}'\nexec \"$RESTIC\" \"$@\"",
        seen.display()
    ));
    world.pass();
    copied(world.last(Task::Copy));

    let password = world.password();
    assert!(
        fs::read_to_string(&seen)
            .unwrap()
            .contains("--exclude-caches")
    );
    for (path, content) in tree(world.root.path()) {
        let text = String::from_utf8_lossy(&content);
        assert!(
            !text.contains(password.reveal()),
            "found in {}",
            path.display()
        );
    }
}

#[test]
fn a_failure_is_told_once_a_day() {
    let mut world = World::ready();
    world.wrap_restic("case \"$*\" in *' backup '*) exit 1;; esac\nexec \"$RESTIC\" \"$@\"");
    let notices = RefCell::new(Vec::new());
    let deaf = |_: &_| Err("nobody shows notifications".to_string());
    let heard = |notice: &Notice| {
        notices.borrow_mut().push(notice.clone());
        Ok(())
    };

    assert_eq!(
        run::run(&world.places, session(&deaf)).unwrap(),
        Pass::Failed
    );
    for _ in 0..3 {
        assert_eq!(
            run::run(&world.places, session(&heard)).unwrap(),
            Pass::Failed
        );
    }

    let notices = notices.into_inner();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].title.contains("Test disk"));
}

#[test]
fn nothing_is_copied_before_the_sheet_is_confirmed() {
    let mut world = World::ready();
    world.settings.destinations[0].sheet_confirmed = false;
    world.save();

    request::ask(
        &world.places,
        &world.destination().id,
        Request::Do(Task::Copy),
    )
    .unwrap();
    assert_eq!(world.pass(), Pass::Fine);

    assert_eq!(world.history(), History::default());
    assert_eq!(
        names(&world.path("disk/copies/snapshots")),
        Vec::<String>::new()
    );
}

/// Runs a pass that remembers what it told the user.
fn pass_and_listen(world: &World) -> (Result<Pass, Failure>, Vec<Notice>) {
    let notices = RefCell::new(Vec::new());
    let listen = |notice: &Notice| {
        notices.borrow_mut().push(notice.clone());
        Ok(())
    };
    let pass = run::run(&world.places, session(&listen));
    (pass, notices.into_inner())
}

/// restic looks for a bare name in the parents of a folder too, and then
/// leaves out all of it.
#[test]
fn a_rule_never_empties_a_chosen_folder() {
    let mut world = World::new();
    world.write("build/docs/a.txt", "a");
    world.write("build/docs/build/b.o", "left out");
    world.write("build/docs/deep/build/c.o", "left out too");
    let docs = world.files().join("build/docs");
    let around = world.files().display().to_string();
    world.settings.folders = vec![docs.clone()];
    world.settings.exclusions = ["build", &docs.display().to_string(), &around]
        .map(|text| Exclusion::parse(text).unwrap())
        .into();
    world.add_destination();

    let copy = copied(world.copy());

    assert_eq!(copy.files, 1);
    assert_eq!(copy.nothing_from, Vec::<String>::new());
    assert_eq!(Scan::load(&world.places).unwrap().files, 1);
}

#[test]
fn a_folder_that_gives_nothing_is_told() {
    let world = World::ready();
    world.copy();
    fs::set_permissions(world.files(), fs::Permissions::from_mode(0o000)).unwrap();
    let copy = copied(world.copy());
    fs::set_permissions(world.files(), fs::Permissions::from_mode(0o755)).unwrap();

    let files = world.files().display().to_string();
    assert_eq!(copy.nothing_from, std::slice::from_ref(&files));
    assert_eq!(
        (copy.unread_count, copy.unread[0].path.as_str()),
        (1, files.as_str())
    );
    assert_eq!((copy.drops[0].before, copy.drops[0].after), (6, 0));
}

#[test]
fn a_folder_behind_a_link_is_copied_and_can_be_opened() {
    let mut world = World::ready();
    symlink(world.files(), world.path("link")).unwrap();
    symlink(world.path("disk"), world.path("drive")).unwrap();
    let typed = |path: &str| PathBuf::from(format!("{}/{path}", world.root.path().display()));
    for folder in ["link/", "files/", "files/notes/.."] {
        world.settings.folders = vec![typed(folder)];
        world.save();
        let copy = copied(world.copy());
        assert_eq!(copy.files, 6, "{folder}");
        let inside = world
            .repository()
            .list(&copy.snapshot, &copy.folders[0].path, &Cancel::default())
            .unwrap();
        assert_eq!(inside.len(), 2, "{folder}");
        assert_eq!(world.state(), State::UpToDate, "{folder}");
    }

    // The copies, known by another address, do not copy themselves.
    world.settings.folders = vec![world.root.path().into()];
    world.settings.destinations[0].address = typed("drive/copies").into();
    world.save();
    let copy = copied(world.copy());
    let mut inside = 0;
    let copies = world.path("disk/copies").display().to_string();
    let count = |_| inside += 1;
    world
        .repository()
        .walk(&copy.snapshot, &[copies], &Cancel::default(), count)
        .unwrap();
    assert_eq!(inside, 0);
}

/// The Go module cache is made of such folders.
#[test]
fn folders_that_forbid_writing_do_not_break_the_tests() {
    let world = World::ready();
    let notes = world.files().join("notes");
    fs::set_permissions(&notes, fs::Permissions::from_mode(0o555)).unwrap();
    world.copy();

    for _ in 0..2 {
        let test = world.perform(Task::RestoreTest);
        assert!(
            matches!(&test, Outcome::Tested(test) if test.files == 6),
            "{test:?}"
        );
        assert!(!world.places.restore_test().exists());
    }
    fs::set_permissions(&notes, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_full_home_does_not_stop_the_copies_elsewhere() {
    on_a_small_disk("full_home", 6);
}

#[test]
#[ignore = "started by a_full_home_does_not_stop_the_copies_elsewhere"]
fn full_home() {
    let home = PathBuf::from(std::env::var_os("PROVIDENCE_TEST_DISK").unwrap());
    let mut world = World::ready();
    world.places = Places::inside(home.join("providence"));
    world.save();
    no_restore_test_today(&world);
    world.copy();
    let copies = |world: &World| {
        let snapshots = world.repository().snapshots(&Cancel::default());
        snapshots.unwrap().len()
    };
    let before = copies(&world);
    let mut full = fs::File::create(home.join("film")).unwrap();
    while full.write_all(&[7; 4096]).is_ok() {}
    while full.write_all(&[7]).is_ok() {}
    world.write("new.txt", "today");

    let mut told = Vec::new();
    for _ in 0..3 {
        request::ask(
            &world.places,
            &world.destination().id,
            Request::Do(Task::Copy),
        )
        .unwrap();
        let (pass, notices) = pass_and_listen(&world);
        assert_eq!(pass, Err(Failure::HomeFull));
        told.extend(notices);
    }

    assert_eq!(copies(&world), before + 3, "the other disk has room");
    assert_eq!(told.len(), 1, "once a day: {told:?}");
    assert!(told[0].urgent);

    drop(full);
    fs::remove_file(home.join("film")).unwrap();
    assert_eq!(world.pass(), Pass::Fine);
}

#[test]
fn settings_that_cannot_be_read_are_told_and_kept() {
    let world = World::ready();
    fs::write(world.places.settings(), "{ not json").unwrap();

    let (pass, first) = pass_and_listen(&world);
    let (_, second) = pass_and_listen(&world);

    assert!(matches!(pass, Err(Failure::Unreadable { .. })), "{pass:?}");
    assert_eq!((first.len(), second.len()), (1, 0));
    let path = world.places.settings().display().to_string();
    assert!(first[0].body.contains(&path), "{first:?}");
    let kept = fs::read_to_string(world.places.settings()).unwrap();
    assert_eq!(kept, "{ not json");

    // Told again the day it comes back after having worked.
    world.save();
    world.pass();
    fs::write(world.places.settings(), "").unwrap();
    assert_eq!(pass_and_listen(&world).1.len(), 1);
}

#[test]
fn a_loss_of_files_is_told_and_does_not_fade() {
    let mut world = World::ready();
    world.copy();
    fs::remove_dir_all(world.files().join("notes")).unwrap();
    let ask = || {
        request::ask(
            &world.places,
            &world.destination().id,
            Request::Do(Task::Copy),
        )
        .unwrap()
    };

    ask();
    let (_, first) = pass_and_listen(&world);
    ask();
    let (_, second) = pass_and_listen(&world);

    assert_eq!((first.len(), second.len()), (1, 0));
    let drops = copied(world.last(Task::Copy)).drops;
    assert_eq!((drops[0].before, drops[0].after), (6, 1), "still there");

    let accepted = (drops[0].path.clone(), jiff::Timestamp::now());
    world.settings.accepted_drops = [accepted].into();
    world.save();
    assert_eq!(copied(world.copy()).drops, []);
}

#[test]
fn a_name_that_is_not_utf8_comes_back_too() {
    use std::os::unix::ffi::OsStrExt;
    let world = World::ready();
    let odd = std::ffi::OsStr::from_bytes(b"bad\xff");
    let folder = world.files().join(odd);
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("in.txt"), "inside").unwrap();
    fs::write(world.files().join(odd).with_extension("txt"), "odd").unwrap();
    // Taken for the odd one by a careless pattern.
    world.write("badx.txt", "neighbour");
    let copy = copied(world.copy());
    let (repository, cancel) = (world.repository(), Cancel::default());
    fs::create_dir(world.path("back")).unwrap();

    let files = world.files().display().to_string();
    let listed = repository.list(&copy.snapshot, &files, &cancel).unwrap();
    let names: Vec<_> = listed.iter().map(|node| node.path.as_str()).collect();
    let (odd_file, odd_folder) = (
        format!("{files}/bad\u{fffd}.txt"),
        format!("{files}/bad\u{fffd}"),
    );
    assert!(names.contains(&odd_file.as_str()) && names.contains(&odd_folder.as_str()));
    let inside = repository.list(&copy.snapshot, &odd_folder, &cancel);
    assert_eq!(inside.unwrap().len(), 1);

    let take = |item: &str| {
        let order = Order {
            items: vec![item.to_string()],
            ..order(&world, &copy.snapshot, &[])
        };
        restore(&repository, &order, &cancel, |_| {})
    };
    let back = take(&odd_file).unwrap();
    assert_eq!(back.files, 1);
    let file = back.folder.join(odd).with_extension("txt");
    assert_eq!(fs::read_to_string(file).unwrap(), "odd");
    let back = take(&format!("{odd_folder}/in.txt")).unwrap();
    assert_eq!(back.files, 1);
    let back = take(&odd_folder).unwrap();
    assert_eq!(tree(&back.folder).len(), 2);

    // What is not in the copy is a failure, not an empty success.
    let error = take(&format!("{files}/never.txt")).unwrap_err();
    let nothing = Failure::Incomplete {
        expected: 1,
        found: 0,
    };
    assert_eq!((error.failure, error.kept), (nothing, None));
}

#[test]
fn a_restore_test_without_a_file_proves_nothing() {
    let mut world = World::new();
    world.add_destination();
    fs::create_dir(world.files().join("empty")).unwrap();
    world.copy();
    let test = world.perform(Task::RestoreTest);
    assert_eq!(test, Outcome::Tested(RestoreTest::default()));
    let tested = |world: &World| {
        let id = &world.destination().id;
        world
            .history()
            .last_success(id, Task::RestoreTest)
            .is_some()
    };
    assert!(!tested(&world));

    // One file, larger than what a test usually takes.
    let film = fs::File::create(world.files().join("film")).unwrap();
    film.set_len(200_000_001).unwrap();
    world.copy();
    let test = world.test();
    assert!(
        matches!(&test, Outcome::Tested(test) if (test.files, test.compared) == (1, 1)),
        "{test:?}"
    );
    assert!(tested(&world));
}

/// A container of an encrypted disk keeps its size and its date.
#[test]
fn a_file_changed_behind_its_date_is_not_a_damaged_copy() {
    let world = World::ready();
    let letter = world.files().join("letter.txt");
    world.copy();
    let date = fs::metadata(&letter).unwrap().modified().unwrap();
    fs::write(&letter, "dear writer").unwrap();
    let file = fs::File::options().write(true).open(&letter).unwrap();
    file.set_modified(date).unwrap();

    let test = world.test();
    assert!(
        matches!(&test, Outcome::Tested(test) if (test.files, test.compared) == (6, 5)),
        "{test:?}"
    );
}

#[test]
fn a_folder_added_after_the_copy_of_the_day_is_copied_the_same_day() {
    let mut world = World::ready();
    world.pass();
    let new = world.path("new");
    fs::create_dir(&new).unwrap();
    fs::write(new.join("a"), "a").unwrap();
    world.settings.folders.push(new);
    world.save();
    assert_eq!(world.state(), State::Waiting);

    world.pass();
    assert_eq!(copied(world.last(Task::Copy)).folders.len(), 2);
    assert_eq!(world.state(), State::UpToDate);
    let copies = world.history().entries.len();
    world.pass();
    assert_eq!(world.history().entries.len(), copies, "and only once");
}

#[test]
fn a_creation_that_was_cut_short_starts_again() {
    let mut world = World::ready();
    let copies = world.path("disk/copies");
    // As restic leaves it between the key and the end.
    fs::remove_file(copies.join("config")).unwrap();
    let destination = world.settings.destinations.remove(0);

    let cancel = Cancel::default();
    let number =
        setup::create_repository(&world.places, &world.settings, &destination, &cancel).unwrap();
    assert_ne!(Some(number), destination.repository);
    assert_eq!(names(&copies.join("keys")).len(), 1);
}

/// A disk formatted a moment ago belongs to root.
#[test]
fn a_disk_the_user_may_not_write_to_is_named() {
    let mut world = World::new();
    let rights = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let disk = world.path("disk");
    let copies = disk.join("copies");
    let refused = Failure::NotAllowed {
        folder: copies.display().to_string(),
    };
    let destination =
        setup::destination("Test disk".into(), copies.clone(), DiskKind::AlwaysPlugged);
    rights(&disk, 0o555);
    let created = setup::create_repository(
        &world.places,
        &world.settings,
        &destination.unwrap(),
        &Cancel::default(),
    );
    assert_eq!(created, Err(refused.clone()));

    // The same, once the copies are there.
    rights(&disk, 0o755);
    world.write("letter.txt", "dear reader");
    world.add_destination();
    let locks = copies.join("locks");
    rights(&locks, 0o555);
    let outcome = world.copy();
    rights(&locks, 0o755);
    assert_eq!(outcome, Outcome::Failed(refused));
}
