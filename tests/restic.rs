//! The engine against the real restic, on folders of its own. Linux only, and
//! restic 0.17 or newer must be in PATH.
//!
//! The keyring is an in-memory one, and nothing here talks to systemd or shows
//! a notification.
#![cfg(target_os = "linux")]

use providence::engine::due::State;
use providence::engine::exclusion::Exclusion;
use providence::engine::history::{Copy, Entry, History, Outcome, RestoreTest, Task};
use providence::engine::password::Password;
use providence::engine::progress::{self, Activity};
use providence::engine::repository::NodeKind;
use providence::engine::restic::Cancel;
use providence::engine::restore::{Order, restore};
use providence::engine::run::{self, Pass};
use providence::engine::settings::{Destination, DiskKind, Settings};
use providence::engine::sheet::Sheet;
use providence::engine::{Failure, Places, caches::Scan, due, keyring, request, setup};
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
        run::run(&self.places, &|_| Ok(())).unwrap()
    }

    /// Asks for a copy, due or not, and returns how it went.
    fn copy(&self) -> Outcome {
        self.perform(Task::Copy)
    }

    fn perform(&self, task: Task) -> Outcome {
        request::ask(&self.places, &self.destination().id, task).unwrap();
        self.pass();
        self.last(task)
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
        due::verdict(self.destination(), &self.history(), &now).state
    }

    fn repository(&self) -> providence::engine::repository::Repository {
        let cancel = Cancel::default();
        run::open(&self.places, &self.settings, self.destination(), &cancel).unwrap()
    }

    fn password(&self) -> Password {
        keyring::load(&self.destination().id).unwrap()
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
    assert_eq!(copy.unread, [secret.display().to_string()]);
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

    assert_eq!(check, Outcome::Failed(Failure::DestinationAbsent));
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
    let open = |password| {
        let cancel = Cancel::default();
        setup::open_repository(
            &world.places,
            &world.settings,
            destination,
            password,
            &cancel,
        )
    };

    keyring::forget(&destination.id).unwrap();
    assert_eq!(world.copy(), Outcome::Failed(Failure::PasswordMissing));

    let wrong = Password::typed("not-the-one").unwrap();
    assert_eq!(open(wrong), Err(Failure::WrongPassword));
    assert_eq!(
        keyring::load(&destination.id),
        Err(Failure::PasswordMissing)
    );

    assert_eq!(
        open(good).as_ref(),
        Ok(destination.repository.as_ref().unwrap())
    );
    copied(world.copy());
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
    run::run(&places, &|_| Ok(())).unwrap();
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
    // The user namespace knows a single user, so restic cannot give `/tmp` back
    // to root there. A restore test made today is not due again.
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
    let first = copied(world.copy());

    let mut noise = vec![0; 40_000_000];
    getrandom::fill(&mut noise).unwrap();
    world.write("large.bin", &noise);
    assert_eq!(world.copy(), Outcome::Failed(Failure::DiskFull));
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

    // Room is made: back to normal, without any repair.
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
    let heard = |notice: &providence::engine::notice::Notice| {
        notices.borrow_mut().push(notice.clone());
        Ok(())
    };

    assert_eq!(run::run(&world.places, &deaf).unwrap(), Pass::Failed);
    for _ in 0..3 {
        assert_eq!(run::run(&world.places, &heard).unwrap(), Pass::Failed);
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

    request::ask(&world.places, &world.destination().id, Task::Copy).unwrap();
    assert_eq!(world.pass(), Pass::Fine);

    assert_eq!(world.history(), History::default());
    assert_eq!(
        names(&world.path("disk/copies/snapshots")),
        Vec::<String>::new()
    );
}
