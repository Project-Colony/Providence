//! Old copies are removed to make room: only those the user agreed to, and whatever
//! happens on the way, every copy that stays can be restored.

use super::*;
use jiff::{ToSpan, ZonedDateTime};
use providence::engine::cleaning::{self, Agreed, Facts};
use providence::engine::messages::Snapshot;
use providence::engine::restic::{Target, WEIGHS};
use providence::engine::settings::KeptDay;

/// The ages of old copies, in days. The rule keeps the oldest one and the last one of
/// each week and month. Five days in a row leave at least one to remove, on any date.
pub const OLD: [i64; 5] = [300, 299, 298, 297, 296];

/// What the folder of the user held at each copy.
pub type Trees = BTreeMap<String, BTreeMap<PathBuf, Vec<u8>>>;

/// A disk with copies of these ages, in days. Each one has a file of its own.
pub fn past(days: &[i64]) -> (World, Trees) {
    let mut world = World::ready();
    world.pass();
    let mut trees = Trees::new();
    for (index, age) in days.iter().enumerate() {
        let mut noise = vec![0; 300_000];
        getrandom::fill(&mut noise).unwrap();
        world.write("large.bin", noise);
        world.write("day.txt", format!("copy {index}"));
        let id = copy_made(&world, *age, &["--tag", "providence"]);
        trees.insert(id, tree(&world.files()));
    }
    sort(&mut world);
    (world, trees)
}

/// Makes a copy that is this old, and writes it down as a pass would have.
pub fn copy_made(world: &World, age: i64, options: &[&str]) -> String {
    let at = ZonedDateTime::now().checked_sub(age.days()).unwrap();
    let repository = world.repository();
    let folder = world.files().display().to_string();
    let time = at.strftime("%Y-%m-%d %H:%M:%S").to_string();
    let mut arguments = vec!["backup", "--group-by", "host,tags", "--time", &time];
    arguments.extend(options);
    arguments.push(&folder);
    let mut id = String::new();
    repository
        .restic
        .run(
            Target {
                cache: None,
                ..repository.target()
            },
            arguments,
            &Cancel::default(),
            |line| {
                let line: serde_json::Value = serde_json::from_str(line).unwrap_or_default();
                if let Some(number) = line["snapshot_id"].as_str() {
                    id = number.to_string();
                }
            },
        )
        .unwrap()
        .check()
        .unwrap();
    if options.contains(&"providence") && !options.contains(&"--host") {
        let mut history = world.history();
        history.entries.push(Entry {
            destination: world.destination().id.clone(),
            task: Task::Copy,
            started: at.timestamp(),
            ended: at.timestamp(),
            outcome: Outcome::Copied(Copy {
                snapshot: id.clone(),
                ..Copy::default()
            }),
            attempts: 1,
        });
        history.save(&world.places).unwrap();
    }
    id
}

/// The history is in the order of time, as if the copies had been made then.
pub fn sort(world: &mut World) {
    let mut history = world.history();
    history.entries.sort_by_key(|entry| entry.started);
    history.save(&world.places).unwrap();
}

pub fn listed(world: &World) -> Vec<Snapshot> {
    world.repository().snapshots(&Cancel::default()).unwrap()
}

fn going(world: &World) -> Vec<Snapshot> {
    let (listed, history) = (listed(world), world.history());
    let zone = jiff::tz::TimeZone::system();
    let facts = Facts {
        history: &history,
        destination: &world.destination().id,
        kept: &world.settings.kept_days,
        zone: &zone,
    };
    let host = cleaning::host(&listed, &facts).unwrap();
    let cancel = Cancel::default();
    let thinned = world.repository().thin(host, &cancel).unwrap();
    let going = cleaning::going(&listed, &thinned, &facts);
    going.into_iter().cloned().collect()
}

/// Says yes to what would go, and gives back the numbers.
pub fn agree(world: &World) -> Vec<String> {
    let going = going(world);
    let now = ZonedDateTime::now();
    let all: Vec<&Snapshot> = going.iter().collect();
    let agreed = Agreed::new(&all, 1, true, &now);
    agreed.save(&world.places, &world.destination().id).unwrap();
    going.into_iter().map(|one| one.id).collect()
}

fn agreed(world: &World) -> Option<Agreed> {
    Agreed::load(&world.places, &world.destination().id)
}

/// Restores each copy that is left and compares it with what it was made from.
fn all_come_back(world: &World, trees: &Trees) -> usize {
    let mut compared = 0;
    for copy in listed(world) {
        let Some(expected) = trees.get(&copy.id) else {
            continue;
        };
        let back = tempfile::tempdir_in(world.root.path()).unwrap();
        let ending = world.repository().restore(
            &copy.id,
            &world.root.path().display().to_string(),
            &[world.files().display().to_string()],
            back.path(),
            &Cancel::default(),
            |_| {},
        );
        ending.unwrap().check().unwrap();
        assert!(
            tree(&back.path().join("files")) == *expected,
            "{}",
            copy.time
        );
        compared += 1;
    }
    compared
}

const TWO_YEARS: [i64; 15] = [
    800, 770, 500, 499, 498, 300, 299, 298, 200, 199, 100, 99, 40, 20, 5,
];

#[test]
fn old_copies_go_and_every_copy_that_stays_comes_back_whole() {
    let (mut world, trees) = past(&TWO_YEARS);
    let other = copy_made(&world, 299, &["--tag", "providence", "--host", "desktop"]);
    let by_hand = copy_made(&world, 298, &["--tag", "mine"]);
    let made_at = |id: &str| listed(&world).iter().find(|one| one.id == id).unwrap().time;

    let before = going(&world);
    assert!(before.len() > 3, "{}", before.len());
    let month_ago = ZonedDateTime::now().checked_sub(30.days()).unwrap();
    assert!(before.iter().all(|one| one.time < month_ago.timestamp()));
    let numbers: Vec<String> = before.iter().map(|one| one.id.clone()).collect();
    assert!(!numbers.contains(&other) && !numbers.contains(&by_hand));
    let oldest = trees.keys().min_by_key(|id| made_at(id)).unwrap();
    assert!(!numbers.contains(oldest));

    let cancel = Cancel::default();
    let repository = world.repository();
    let weighed = repository.weigh(&numbers, false, &cancel);
    if repository.restic.version < WEIGHS {
        assert!(weighed.is_err(), "the window asks for a newer one");
    } else {
        let room = 300_000 * numbers.len() as u64;
        assert!((room..room + room / 10).contains(&weighed.unwrap()));
        assert_eq!(repository.weigh(&[], false, &cancel), Ok(0));
        assert_eq!(repository.weigh(&[], true, &cancel), Ok(0));
    }
    assert_eq!(repository.thin("nobody", &cancel), Ok(Default::default()));

    // A day the user keeps.
    let kept = before[2].clone();
    let zone = jiff::tz::TimeZone::system();
    let day = kept.time.to_zoned_datetime(zone.clone()).date();
    world.settings.kept_days = vec![KeptDay::new(day, &zone)];
    world.save();
    let agreed_to = agree(&world);
    assert_eq!(agreed_to.len(), before.len() - 1);

    assert_eq!(world.pass(), Pass::Fine);
    let Outcome::Cleaned { copies, bytes } = world.last(Task::Cleaning) else {
        panic!("{:?}", world.history().entries.last());
    };
    assert_eq!(copies, agreed_to.len() as u64);
    let is_weighed = world.repository().restic.version >= WEIGHS;
    assert_eq!(bytes.is_some_and(|bytes| bytes > 900_000), is_weighed);
    assert_eq!(agreed(&world), None);
    let left = listed(&world);
    assert!(left.iter().all(|one| !agreed_to.contains(&one.id)));
    for stays in [&other, &by_hand, &kept.id, oldest] {
        assert!(left.iter().any(|one| one.id == *stays));
    }
    assert_eq!(all_come_back(&world, &trees), trees.len() - agreed_to.len());

    // Checked before and after, and nothing to be alarmed about.
    let checks = world.history();
    let checks = checks
        .entries
        .iter()
        .filter(|one| one.task == Task::ReadCheck);
    assert!(checks.count() >= 2);
    let status = seen(&world);
    assert!(status.is_safe(), "{status:?}");
    assert!(status.gone.is_empty());
    // Another program takes one: that is news.
    let victim = left.iter().find(|one| one.id == *oldest).unwrap();
    fs::remove_file(world.path("disk/copies/snapshots").join(&victim.id)).unwrap();
    world.copy();
    assert_eq!(seen(&world).gone.len(), 1);

    // The rule is stable: what is left has little to lose.
    assert!(going(&world).len() <= 1);
}

#[test]
fn nothing_goes_when_the_user_changed_their_mind_or_must_answer_first() {
    let (mut world, _) = past(&OLD);
    let before = listed(&world).len();
    let id = world.destination().id.clone();

    // Agreed, for next week.
    let going = going(&world);
    let all: Vec<&Snapshot> = going.iter().collect();
    let later = Agreed::new(&all, 1, false, &ZonedDateTime::now());
    later.save(&world.places, &id).unwrap();
    world.pass();
    assert_eq!(listed(&world).len(), before);
    assert_eq!(agreed(&world), Some(later));

    // A folder lost its files in the meantime: the old copies may be the good ones.
    agree(&world);
    fs::remove_dir_all(world.files().join("notes")).unwrap();
    fs::remove_file(world.files().join("letter.txt")).unwrap();
    world.copy();
    assert!(seen(&world).needs_attention());
    let copies = listed(&world).len();
    assert_eq!(copies, before + 1, "and none of them went");
    assert!(agreed(&world).is_some());

    // Answered.
    let now = jiff::Timestamp::now();
    let folder = world.files().display().to_string();
    world.settings.accepted_drops.insert(folder, now);
    world.save();
    // The user takes it back, and then says yes again.
    Agreed::remove(&world.places, &id).unwrap();
    world.pass();
    assert_eq!(listed(&world).len(), copies);
    let gone = agree(&world);
    world.pass();
    assert_eq!(listed(&world).len(), copies - gone.len());
}

/// A pass that dies at each step of the work. The next one takes it up again, and no
/// copy that stays is ever harmed.
#[test]
fn a_cleaning_that_is_killed_goes_on_at_the_next_pass() {
    // What restic does around the kill, for the command that is killed.
    let steps = [
        ("forget", "kill -9 $PPID; exit 1"),
        ("forget", r#""$RESTIC" "$@"; kill -9 $PPID"#),
        ("prune", "kill -9 $PPID; exit 1"),
        (
            "prune",
            r#""$RESTIC" "$@" & sleep 0.55; kill -9 $! $PPID; wait"#,
        ),
        ("prune", r#""$RESTIC" "$@"; kill -9 $PPID"#),
    ];
    let try_step = |(command, script): (&str, &str)| {
        let (mut world, trees) = past(&OLD);
        let gone = agree(&world);
        assert!(!gone.is_empty());
        world.wrap_restic(&format!(
            "for word in \"$@\"; do\n  [ \"$word\" = {command} ] && {{ {}; exit 1; }}\ndone\nexec \"$RESTIC\" \"$@\"",
            script.replace("--dry-run", "")
        ));
        // Not what the rule asks.
        let text = fs::read_to_string(world.path("restic")).unwrap();
        let text = text.replacen(
            "for word",
            "case \"$*\" in *--dry-run*) exec \"$RESTIC\" \"$@\";; esac\nfor word",
            1,
        );
        fs::write(world.path("restic.new"), text).unwrap();
        fs::set_permissions(world.path("restic.new"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(world.path("restic.new"), world.path("restic")).unwrap();

        let ended = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "pass_in_another_process", "--ignored"])
            .env("PROVIDENCE_TEST_PLACES", world.path("providence"))
            .env("PROVIDENCE_TEST_PASSWORD", world.password().reveal())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(ended.code(), None, "it was killed at {command}");
        assert!(agreed(&world).is_some());

        world.settings.restic = None;
        world.save();
        world.pass();
        assert!(
            matches!(world.last(Task::Cleaning), Outcome::Cleaned { copies, .. }
            if copies == gone.len() as u64)
        );
        assert_eq!(agreed(&world), None);
        let left = listed(&world);
        assert!(left.iter().all(|one| !gone.contains(&one.id)));
        assert_eq!(all_come_back(&world, &trees), trees.len() - gone.len());
        assert!(seen(&world).gone.is_empty(), "nobody else took them");
        assert!(matches!(
            world.last(Task::ReadCheck),
            Outcome::Checked { .. }
        ));
        // Nothing is left that no copy needs.
        if world.repository().restic.version >= WEIGHS {
            assert_eq!(
                world.repository().weigh(&[], false, &Cancel::default()),
                Ok(0)
            );
        }
    };
    std::thread::scope(|scope| {
        for step in steps {
            scope.spawn(move || try_step(step));
        }
    });
}

#[test]
fn a_disk_without_room_is_cleaned_and_gets_its_copy() {
    on_a_small_disk("cleaning::room_on_a_small_disk", 24);
}

#[test]
#[ignore = "started by a_disk_without_room_is_cleaned_and_gets_its_copy"]
fn room_on_a_small_disk() {
    let disk = PathBuf::from(std::env::var_os("PROVIDENCE_TEST_DISK").unwrap());
    let mut world = World::ready();
    let mut destination =
        setup::destination("Small".into(), disk.join("copies"), DiskKind::AlwaysPlugged).unwrap();
    let cancel = Cancel::default();
    destination.repository = Some(
        setup::create_repository(&world.places, &world.settings, &destination, &cancel).unwrap(),
    );
    destination.sheet_confirmed = true;
    world.settings.destinations = vec![destination];
    world.save();
    no_restore_test_today(&world);
    let has_room = || disk::space(&disk).unwrap().usable() > 0;
    let mut age = 300;
    while has_room() {
        let mut noise = vec![0; 3_000_000];
        getrandom::fill(&mut noise).unwrap();
        world.write("large.bin", noise);
        copy_made(&world, age, &["--tag", "providence"]);
        age -= 1;
    }
    copy_made(&world, 1, &["--tag", "providence"]);
    sort(&mut world);

    // The copy of today has no room.
    world.pass();
    let refused = world.last(Task::Copy);
    assert!(
        matches!(refused, Outcome::Failed(Failure::NoReserve { .. })),
        "{refused:?}"
    );
    let gone = agree(&world);
    assert!(!gone.is_empty());
    world.pass();
    assert!(matches!(
        world.last(Task::Cleaning),
        Outcome::Cleaned { .. }
    ));
    copied(world.last(Task::Copy));
    assert_eq!(world.state(), State::UpToDate);
    assert!(has_room());
}
