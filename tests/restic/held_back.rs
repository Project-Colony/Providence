//! What stops a cleaning the user agreed to: copies that were lost meanwhile, a wrong
//! date, a repository in use, a change of mind.

use super::cleaning::{agree, copy_made, listed, past};
use super::*;
use providence::engine::cleaning::{Agreed, Obstacle};
use providence::engine::messages::Snapshot;

/// The five of [`super::cleaning::OLD`], and two that stay.
const AGES: [i64; 7] = [300, 299, 298, 297, 296, 60, 20];

fn tries(world: &World, task: Task) -> u32 {
    let history = world.history();
    let all = history.entries.iter().filter(|one| one.task == task);
    all.map(|one| one.attempts).sum()
}

fn held_by(why: Obstacle) -> Outcome {
    Outcome::Failed(Failure::NoneMayGo { why })
}

/// The file of a copy in the repository. Without it the copy is lost, and its data is
/// still there until something frees the room.
fn file_of(world: &World, id: &str) -> PathBuf {
    world.path("disk/copies/snapshots").join(id)
}

/// The last copy but one, which is not to go and which no other copy stays in place of.
fn bystander(world: &World, going: &[String]) -> Snapshot {
    let mut all = listed(world);
    all.pop();
    let stays = |one: &Snapshot| !going.contains(&one.id);
    all.into_iter().rfind(stays).unwrap()
}

/// Runs `script` around the first of these commands that is not a rehearsal.
fn around(world: &mut World, command: &str, script: &str) {
    world.wrap_restic(&format!(
        "case \"$*\" in *--dry-run*) exec \"$RESTIC\" \"$@\";; *' {command}'*) {script};; esac\n\
         exec \"$RESTIC\" \"$@\""
    ));
}

/// The pass of another process, which something kills.
fn killed_pass(world: &World) {
    let ended = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pass_in_another_process", "--ignored"])
        .env("PROVIDENCE_TEST_PLACES", world.path("providence"))
        .env("PROVIDENCE_TEST_PASSWORD", world.password().reveal())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(ended.code(), None, "it was killed");
}

#[test]
fn a_copy_lost_since_the_last_look_stops_the_cleaning_before_its_data_goes() {
    let (mut world, _) = past(&AGES);
    world.copy();
    assert!(seen(&world).gone.is_empty());
    let going = agree(&world);
    let lost = bystander(&world, &going);
    let file = file_of(&world, &lost.id);
    fs::rename(&file, world.path("lost")).unwrap();
    let before = listed(&world).len();

    world.pass();
    assert_eq!(world.last(Task::Cleaning), held_by(Obstacle::Gone));
    assert_eq!(listed(&world).len(), before, "nothing went");
    let one = seen(&world);
    assert_eq!(one.gone.len(), 1);
    assert_eq!(one.gone[0].snapshot, lost.id);
    // Until the user has answered, the disk is not even opened for this.
    let tried = tries(&world, Task::Cleaning);
    world.pass();
    assert_eq!(tries(&world, Task::Cleaning), tried);

    // It comes back whole, as after `restic recover`.
    fs::rename(world.path("lost"), &file).unwrap();
    let checked = Command::new(which("restic"))
        .args(["check", "--read-data", "--no-cache", "-r"])
        .arg(world.path("disk/copies"))
        .env("RESTIC_PASSWORD", world.password().reveal())
        .output()
        .unwrap();
    assert!(checked.status.success(), "{checked:?}");

    // Lost for good, and that was on purpose: the rest may go, the same day.
    fs::remove_file(&file).unwrap();
    world.settings.known_gone.insert(lost.id.clone());
    world.save();
    world.pass();
    let Outcome::Cleaned { copies, .. } = world.last(Task::Cleaning) else {
        panic!("{:?}", world.last(Task::Cleaning));
    };
    assert_eq!(copies, going.len() as u64);
}

/// The copies are out of the list and their room is not free yet, when another copy is
/// lost.
#[test]
fn a_copy_lost_on_the_way_stops_the_cleaning_too() {
    let (mut world, _) = past(&AGES);
    let going = agree(&world);
    let lost = bystander(&world, &going);
    let file = file_of(&world, &lost.id);
    let script = format!(
        "\"$RESTIC\" \"$@\"; code=$?; rm -f '{}'; exit $code",
        file.display()
    );
    around(&mut world, "forget", &script);
    world.pass();
    assert_eq!(world.last(Task::Cleaning), held_by(Obstacle::Gone));
    assert!(listed(&world).iter().all(|one| !going.contains(&one.id)));
    let one = seen(&world);
    assert_eq!(one.gone.len(), 1, "only the one nobody agreed to");
    assert_eq!(one.removed.len(), going.len());
    assert!(Agreed::load(&world.places, &world.destination().id).is_some());

    // The same when a pass is killed there, and the next one takes it up.
    let (mut world, _) = past(&AGES);
    let going = agree(&world);
    around(
        &mut world,
        "forget",
        "\"$RESTIC\" \"$@\"; kill -9 $PPID; exit 1",
    );
    killed_pass(&world);
    world.settings.restic = None;
    world.save();
    fs::remove_file(file_of(&world, &bystander(&world, &going).id)).unwrap();
    world.pass();
    assert_eq!(world.last(Task::Cleaning), held_by(Obstacle::Gone));
    assert_eq!(seen(&world).gone.len(), 1);
}

#[test]
fn what_puts_a_cleaning_off_does_not_read_the_disk_again_and_again() {
    // Another computer, whose clock is ahead. Only the list tells.
    let (world, _) = past(&AGES);
    agree(&world);
    copy_made(&world, -3, &["--tag", "providence", "--host", "desktop"]);
    let (before, checks) = (listed(&world).len(), tries(&world, Task::ReadCheck));
    let told = RefCell::new(0);
    for _ in 0..4 {
        let notify = |_: &Notice| {
            *told.borrow_mut() += 1;
            Ok(())
        };
        run::run(&world.places, session(&notify)).unwrap();
    }
    assert_eq!(world.last(Task::Cleaning), held_by(Obstacle::Clock));
    assert_eq!(tries(&world, Task::Cleaning), 1, "once a day");
    assert_eq!(tries(&world, Task::ReadCheck), checks);
    assert_eq!(*told.borrow(), 1);
    assert_eq!(listed(&world).len(), before);

    // Another program holds the repository. That is tried again every hour.
    let (mut world, _) = past(&AGES);
    agree(&world);
    let (before, checks) = (listed(&world).len(), tries(&world, Task::ReadCheck));
    around(
        &mut world,
        "forget",
        "echo 'Fatal: repository is already locked' >&2; exit 11",
    );
    for _ in 0..4 {
        world.pass();
    }
    assert_eq!(
        world.last(Task::Cleaning),
        Outcome::Failed(Failure::RepositoryBusy)
    );
    assert_eq!(tries(&world, Task::Cleaning), 4);
    assert_eq!(tries(&world, Task::ReadCheck), checks);
    assert_eq!(listed(&world).len(), before);
    // Nothing went, and nothing says that it did.
    let id = world.destination().id.clone();
    assert!(!world.history().has_doomed(&id));
    assert!(seen(&world).removed.is_empty());
}

#[test]
fn a_check_older_than_a_day_is_made_again_before_anything_goes() {
    let (world, _) = past(&AGES);
    agree(&world);
    let mut history = world.history();
    let entry = history.entries.iter_mut();
    let check = entry.rev().find(|one| one.task == Task::ReadCheck).unwrap();
    let old = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(25);
    (check.started, check.ended) = (old, old);
    history.save(&world.places).unwrap();
    let checks = tries(&world, Task::ReadCheck);
    world.pass();
    assert!(world.last(Task::Cleaning).is_success());
    assert_eq!(tries(&world, Task::ReadCheck), checks + 2);
}

/// The pass dies just before the copies go, and the user changes their mind.
#[test]
fn a_copy_that_was_spared_is_missed_when_it_disappears_later() {
    let (mut world, _) = past(&AGES);
    let id = world.destination().id.clone();
    let going = agree(&world);
    let before = listed(&world).len();
    around(&mut world, "forget", "kill -9 $PPID; exit 1");
    killed_pass(&world);
    world.settings.restic = None;
    world.save();
    assert_eq!(listed(&world).len(), before);
    assert!(seen(&world).removed.is_empty(), "the banner says so");

    Agreed::remove(&world.places, &id).unwrap();
    assert!(world.history().has_doomed(&id));
    world.pass();
    assert!(!world.history().has_doomed(&id));
    assert_eq!(listed(&world).len(), before);

    fs::remove_file(file_of(&world, &going[0])).unwrap();
    world.copy();
    assert_eq!(seen(&world).gone.len(), 1);
}

/// Every copy of this computer was removed by hand, and the user says that it is fine.
#[test]
fn nothing_goes_when_the_copy_to_keep_is_gone() {
    let (mut world, _) = past(&AGES);
    agree(&world);
    for copy in listed(&world) {
        fs::remove_file(file_of(&world, &copy.id)).unwrap();
        world.settings.known_gone.insert(copy.id);
    }
    world.save();
    copy_made(&world, 0, &["--tag", "mine"]);
    world.pass();
    // Not that the chosen folders do not exist, which is about a copy.
    assert_eq!(world.last(Task::Cleaning), held_by(Obstacle::NoCopy));
    assert_eq!(listed(&world).len(), 1);
}
