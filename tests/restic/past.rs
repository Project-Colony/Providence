//! What the timeline answers: what changed, the versions of a file, the search over
//! all dates, and putting files back where they were.

use super::*;
use providence::engine::catalogue::{self, Catalogue};
use providence::engine::difference::Change;
use providence::engine::messages::Snapshot;
use providence::engine::preview::{Content, Side, Today, preview};
use providence::engine::put_back::{self, Choice, Step};
use providence::engine::versions::{Kept, Version};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

/// Names that restic, SQLite or a shell could read as something else.
const ODD: [&str; 7] = [
    "[Group] Title $1 *.cbz",
    "a\\b",
    "$HOME",
    "end ",
    "what?",
    "100% 'quoted' \"twice\"",
    "-n",
];

fn cancel() -> Cancel {
    Cancel::default()
}

fn snapshots(world: &World) -> Vec<Snapshot> {
    world.repository().snapshots(&cancel()).unwrap()
}

fn path(world: &World, name: &str) -> String {
    world.files().join(name).display().to_string()
}

/// Added, changed and removed files, by their names below the chosen folder.
fn difference(world: &World, before: &str, after: &str) -> [Vec<String>; 3] {
    let altered = world
        .repository()
        .difference(before, after, &cancel())
        .unwrap();
    [Change::Added, Change::Changed, Change::Removed].map(|change| {
        let of_it = altered.iter().filter(|one| one.change == change);
        let root = path(world, "");
        let mut names: Vec<_> = of_it
            .filter(|one| one.kind != NodeKind::Folder)
            .map(|one| one.path.strip_prefix(&root).unwrap().to_string())
            .collect();
        names.sort();
        names
    })
}

#[test]
fn what_changed_that_day() {
    let mut world = World::new();
    for name in ODD {
        world.write(name, "first");
    }
    world.write("sub/one", "1");
    world.write("sub/two", "2");
    world.write("becomes a folder", "x");
    world.write("kept", "x");
    symlink("kept", world.files().join("becomes a link")).unwrap();
    world.add_destination();
    let first = copied(world.copy()).snapshot;

    for name in &ODD[..3] {
        world.write(name, "second, and longer");
    }
    fs::remove_file(world.files().join(ODD[3])).unwrap();
    // A folder in the place of a file, and a file in the place of a folder: restic
    // says nothing about what they hold.
    fs::remove_file(world.files().join("becomes a folder")).unwrap();
    world.write("becomes a folder/inside/deep", "new");
    fs::remove_dir_all(world.files().join("sub")).unwrap();
    world.write("sub", "a file now");
    fs::remove_file(world.files().join("kept")).unwrap();
    symlink("sub", world.files().join("kept")).unwrap();
    world.write("large", vec![1; 70_000]);
    let second = copied(world.copy()).snapshot;

    let [added, changed, removed] = difference(&world, &first, &second);
    assert_eq!(added, ["becomes a folder/inside/deep", "large", "sub"]);
    let mut expected: Vec<&str> = ODD[..3].to_vec();
    expected.push("kept");
    expected.sort_unstable();
    assert_eq!(changed, expected);
    assert_eq!(removed, ["becomes a folder", "end ", "sub/one", "sub/two"]);

    let repository = world.repository();
    let mut altered = repository.difference(&first, &second, &cancel()).unwrap();
    altered.retain(|one| one.change != Change::Removed);
    repository
        .measure_altered(&second, &mut altered, &cancel())
        .unwrap();
    let of = |name: &str| {
        let path = path(&world, name);
        let one = altered.iter().find(|one| one.path == path).unwrap();
        (one.kind, one.size)
    };
    assert_eq!(of("large"), (NodeKind::File, Some(70_000)));
    assert_eq!(
        of("becomes a folder/inside/deep"),
        (NodeKind::File, Some(3))
    );
    assert_eq!(of("kept").0, NodeKind::Other);
    let nothing = difference(&world, &second, &second);
    assert!(nothing.iter().all(Vec::is_empty));
}

#[test]
fn a_file_has_its_versions() {
    let mut world = World::new();
    for name in ODD {
        world.write(name, "first");
    }
    world.write("other/[Group] Title $1 x.cbz", "not this one");
    let odd = world.files().join(OsStr::from_bytes(b"caf\xe9"));
    fs::write(&odd, "bytes").unwrap();
    world.add_destination();
    world.copy();
    world.copy();
    for name in ODD {
        world.write(name, "second");
    }
    world.copy();
    fs::remove_file(world.files().join(ODD[0])).unwrap();
    world.copy();
    world.write(ODD[0], "third");
    world.copy();

    let all = snapshots(&world);
    let all: Vec<&Snapshot> = all.iter().collect();
    let repository = world.repository();
    let lives = |name: &str| {
        let versions = repository.versions(&path(&world, name), &all, &cancel());
        let versions = versions.unwrap().into_iter();
        versions
            .map(|one| (one.size, one.copies.len(), one.is_deleted))
            .collect::<Vec<_>>()
    };
    assert_eq!(lives(ODD[0]), [(5, 2, false), (6, 1, true), (5, 1, false)]);
    for name in &ODD[1..] {
        assert_eq!(lives(name), [(5, 2, false), (6, 3, false)], "{name}");
    }
    assert_eq!(lives("caf\u{fffd}"), [(5, 5, false)]);
    assert_eq!(lives("other"), [], "a folder has no versions");
    assert_eq!(lives("never"), []);

    // A folder shows with the last copy that has it, there or not, whatever is left
    // around it.
    let newest = &all[4].id;
    let kept = |name: &str, copies: &[&Snapshot]| {
        let path = path(&world, name);
        repository.kept(&path, copies, &cancel()).unwrap()
    };
    assert_eq!(kept("other", &all), Kept::Folder(newest.clone()));
    fs::remove_dir_all(world.files().join("other")).unwrap();
    copied(world.copy());
    let after = snapshots(&world);
    let after: Vec<&Snapshot> = after.iter().collect();
    let name = "other/[Group] Title $1 x.cbz";
    assert_eq!(kept("other", &after), Kept::Folder(newest.clone()));
    assert!(matches!(kept(name, &after), Kept::File(lives) if lives[0].is_deleted));
    assert_eq!(kept("other/never/there", &after), Kept::Nothing);
}

#[test]
fn an_old_version_is_read_without_touching_the_disk() {
    let mut world = World::new();
    world.write("notes.txt", "one\ntwo\nthree");
    world.write("-n", "no end of line");
    world.write("film.mkv", vec![7; 1_500_000]);
    world.write("empty", "");
    world.add_destination();
    let copy = copied(world.copy()).snapshot;
    let repository = world.repository();
    let look = |name: &str, size| {
        let version = Version {
            size,
            modified: None,
            changed: None,
            link: None,
            copies: vec![copy.clone()],
            is_deleted: false,
        };
        preview(&repository, &path(&world, name), &version, &cancel()).unwrap()
    };
    let before = tree(world.root.path()).len();

    world.write("notes.txt", "one\n2\nthree");
    let notes = look("notes.txt", 13);
    assert!(matches!(notes.today, Today::Different(_)));
    let Content::Text { lines, .. } = notes.content else {
        panic!("a text");
    };
    let told: Vec<_> = lines
        .iter()
        .map(|one| (one.side, one.text.as_str()))
        .collect();
    assert_eq!(
        told,
        [
            (Side::Both, "one"),
            (Side::Old, "two"),
            (Side::Today, "2"),
            (Side::Both, "three")
        ]
    );
    // Nothing but the file itself, with every version of restic.
    let same = look("-n", 14);
    assert_eq!(same.today, Today::Same);
    assert_eq!(
        look("empty", 0).content,
        Content::Text {
            lines: Vec::new(),
            is_cut: false
        }
    );

    assert_eq!(look("film.mkv", 1_500_000).today, Today::Same);
    let mut film = vec![7; 1_500_000];
    film[700_000] = 8;
    world.write("film.mkv", &film);
    assert!(matches!(
        look("film.mkv", 1_500_000).today,
        Today::Different(_)
    ));
    fs::remove_file(world.files().join("film.mkv")).unwrap();
    assert_eq!(look("film.mkv", 1_500_000).today, Today::Missing);
    assert_eq!(tree(world.root.path()).len(), before - 1);
}

/// restic refuses to read a link. Where it leads is all there is to say.
#[test]
fn the_versions_of_a_link_say_where_it_leads() {
    let mut world = World::new();
    world.write("target", "x");
    let link = world.files().join("link");
    symlink("target", &link).unwrap();
    world.add_destination();
    world.copy();
    fs::remove_file(&link).unwrap();
    symlink("elsewhere", &link).unwrap();
    world.copy();

    let all = snapshots(&world);
    let all: Vec<&Snapshot> = all.iter().collect();
    let (repository, path) = (world.repository(), path(&world, "link"));
    let versions = repository.versions(&path, &all, &cancel()).unwrap();
    let looks: Vec<_> = versions
        .iter()
        .map(|version| preview(&repository, &path, version, &cancel()).unwrap())
        .collect();
    assert_eq!(looks.len(), 2);
    assert_eq!(looks[0].content, Content::Link("target".into()));
    assert!(matches!(looks[0].today, Today::Different(_)));
    assert_eq!(looks[1].content, Content::Link("elsewhere".into()));
    assert_eq!(looks[1].today, Today::Same);
}

/// A stream of numbers that is the same at each run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % limit
    }
}

/// The names of a copy as restic lists them, and as the catalogue has them.
fn listed(world: &World, copy: &Snapshot) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let root = path(world, "");
    let on_node = |node: repository::Node| {
        names.extend(node.path.strip_prefix(&root).map(str::to_string));
    };
    world
        .repository()
        .walk(&copy.id, &[], &cancel(), on_node)
        .unwrap();
    names
}

fn catalogued(world: &World, copy: &Snapshot, letters: &str) -> BTreeSet<String> {
    let number = world.destination().repository.as_deref().unwrap();
    let catalogue = Catalogue::read(&world.places, number).unwrap();
    let root = path(world, "");
    let results = catalogue.search(letters, 10_000).unwrap();
    let there = results
        .found
        .iter()
        .filter(|one| one.copies.iter().any(|(_, number)| *number == copy.id));
    there
        .filter_map(|one| Some(one.path.strip_prefix(&root)?.to_string()))
        .collect()
}

#[test]
fn the_catalogue_says_what_full_lists_say() {
    let mut world = World::new();
    world.write("n0", "x");
    world.write("odd/n [1] $HOME *", "x");
    world.write("odd/n\\ ", "x");
    world.add_destination();
    let mut dice = Dice(20_261_223);
    let places = ["", "a/", "a/b/", "c/", "n-folder/"];
    for round in 0..8 {
        for _ in 0..8 {
            let name = format!("{}n{}", places[dice.below(places.len())], dice.below(12));
            let file = world.files().join(&name);
            match dice.below(5) {
                0 if file.is_dir() => fs::remove_dir_all(&file).unwrap(),
                0 | 1 if file.is_file() => fs::remove_file(&file).unwrap(),
                2 if !file.exists() => world.write(&format!("{name}/n inside"), "deep"),
                _ if !file.is_dir() => world.write(&name, format!("{round}")),
                _ => {}
            }
        }
        world.copy();
    }
    let all = snapshots(&world);
    assert_eq!(all.len(), 8);
    let listed: BTreeMap<&str, BTreeSet<String>> = all
        .iter()
        .map(|copy| {
            let mut names = listed(&world, copy);
            names.retain(|path| path.rsplit('/').next().unwrap().contains('n'));
            (copy.id.as_str(), names)
        })
        .collect();
    let check = |copies: &[Snapshot]| {
        for copy in copies {
            assert_eq!(catalogued(&world, copy, "n"), listed[copy.id.as_str()]);
        }
    };
    check(&all);

    // Some copies leave the repository, the newest one among them.
    let number = world.destination().repository.clone().unwrap();
    let kept: Vec<Snapshot> = [0, 2, 3, 5].map(|index| all[index].clone()).into();
    let update = |snapshots: &[Snapshot]| {
        let mut catalogue = Catalogue::open(&world.places, &number).unwrap();
        let now = jiff::Timestamp::now();
        let patience = Duration::from_secs(60);
        catalogue
            .update(&world.repository(), snapshots, now, patience, &cancel())
            .unwrap()
    };
    assert!(update(&kept));
    check(&kept);
    let number = &number;
    let coverage = Catalogue::read(&world.places, number).unwrap().coverage();
    assert_eq!(coverage.copies, 4);
    // And come back.
    assert!(update(&all));
    check(&kept);
    check(&all[6..]);

    // Without time, one copy after the other and nothing is lost.
    catalogue::remove(&world.places, number).unwrap();
    let mut catalogue = Catalogue::open(&world.places, number).unwrap();
    let now = jiff::Timestamp::now();
    let done = catalogue.update(&world.repository(), &all, now, Duration::ZERO, &cancel());
    assert!(!done.unwrap());
    assert!(catalogue.is_behind(None, now));
    drop(catalogue);
    assert!(update(&all));
    check(&all);
}

#[test]
fn a_pass_keeps_the_search_ready() {
    let mut world = World::ready();
    let number = world.destination().repository.clone().unwrap();
    let covered =
        |world: &World| Catalogue::read(&world.places, &number).map(|one| one.coverage().copies);
    assert_eq!(covered(&world), None);
    world.pass();
    assert_eq!(covered(&world), Some(1));
    world.copy();
    assert_eq!(covered(&world), Some(2));

    // Nothing is due, and the list is gone: this pass makes it again.
    catalogue::remove(&world.places, &number).unwrap();
    no_restore_test_today(&world);
    world.pass();
    assert_eq!(covered(&world), Some(2));
    assert_eq!(progress::activity(&world.places), Activity::Idle);

    // A very large folder is compared once a week, unless someone asks.
    let list = world.places.catalogues().join(format!("{number}.sqlite"));
    let slow = rusqlite::Connection::open(list).unwrap();
    slow.execute("UPDATE notes SET slow = 1", []).unwrap();
    drop(slow);
    world.copy();
    world.pass();
    assert_eq!(covered(&world), Some(2));
    request::ask(&world.places, &world.destination().id, Request::Names).unwrap();
    world.pass();
    assert_eq!(covered(&world), Some(3));

    world.settings.search = false;
    world.save();
    world.copy();
    assert_eq!(covered(&world), None);
    assert!(!world.places.catalogues().exists());
}

/// A disk that is about to be taken away must not wait for a list that has no end.
#[test]
fn a_list_of_names_ends_with_its_time() {
    let mut world = World::ready();
    world.copy();
    let number = world.destination().repository.clone().unwrap();
    catalogue::remove(&world.places, &number).unwrap();
    let all = snapshots(&world);
    let update = |world: &World, seconds| {
        let mut catalogue = Catalogue::open(&world.places, &number).unwrap();
        let (now, patience) = (jiff::Timestamp::now(), Duration::from_secs(seconds));
        let start = Instant::now();
        let is_whole = catalogue.update(&world.repository(), &all, now, patience, &cancel());
        (is_whole.unwrap(), start.elapsed().as_secs())
    };
    world.wrap_restic(
        r#"case "$*" in *" ls "*) exec sleep 60;; esac
exec "$RESTIC" "$@""#,
    );
    assert_eq!(update(&world, 1), (false, 1));
    assert_eq!(
        update(&world, 1),
        (false, 2),
        "more time after a try in vain"
    );
    world.settings.restic = None;
    assert!(update(&world, 60).0);
    assert_eq!(
        catalogued(&world, &all[0], "letter"),
        BTreeSet::from(["letter.txt".to_string()])
    );
}

fn put_back_order(world: &World, snapshot: &str, items: &[&str]) -> put_back::Order {
    put_back::Order {
        snapshot: snapshot.into(),
        items: items.iter().map(|item| path(world, item)).collect(),
        mark: "(old)".into(),
        rest: "Rest".into(),
    }
}

#[test]
fn files_go_back_where_they_were() {
    let mut world = World::new();
    for name in ODD {
        world.write(&format!("odd/{name}"), "first");
    }
    world.write("docs/deep/er/letter.txt", "dear");
    world.write("docs/same.txt", "same");
    world.write("docs/other.txt", "not asked for");
    symlink("same.txt", world.files().join("docs/link")).unwrap();
    let bytes = OsStr::from_bytes(b"docs/caf\xe9");
    fs::write(world.files().join(bytes), "bytes").unwrap();
    world.add_destination();
    let copy = copied(world.copy()).snapshot;
    let expected = tree(&world.files());

    fs::remove_dir_all(world.files().join("docs/deep")).unwrap();
    fs::remove_file(world.files().join("docs/link")).unwrap();
    fs::remove_file(world.files().join(bytes)).unwrap();
    for name in ODD {
        world.write(&format!("odd/{name}"), "today");
    }
    world.write("odd/only today", "mine");
    let today = tree(&world.files());

    let order = put_back_order(&world, &copy, &["docs", "odd"]);
    let repository = world.repository();
    let prepared =
        put_back::prepare(&world.places, &repository, &order, &cancel(), |_| {}).unwrap();
    assert_eq!(prepared.conflicts.len(), ODD.len());
    let mut prepared = prepared;
    prepared.choose_all(Choice::Replace);
    let Step::Done(summary) = prepared.carry_out(&world.places).unwrap() else {
        panic!("nothing changed since");
    };
    assert_eq!((summary.came, summary.replaced, summary.same), (3, 7, 2));
    let mut after = tree(&world.files());
    assert_eq!(after.remove(Path::new("odd/only today")).unwrap(), b"mine");
    assert_eq!(after, expected);

    let undone = put_back::undo(&world.places).unwrap();
    assert_eq!((undone.files, undone.refused), (10, 0));
    let bin = world.places.bin().join("files");
    let in_bin = fs::read_dir(&bin).unwrap().count();
    assert_eq!(in_bin, 10, "what came back can still be found");
    assert!(bin.join("deep/er/letter.txt").exists(), "in one piece");
    assert_eq!(tree(&world.files()), today);

    // One file, into a folder that is gone.
    fs::remove_dir_all(world.files().join("docs")).unwrap();
    let order = put_back_order(&world, &copy, &["docs/deep/er/letter.txt"]);
    let prepared = put_back::prepare(&world.places, &repository, &order, &cancel(), |_| {});
    let Step::Done(summary) = prepared.unwrap().carry_out(&world.places).unwrap() else {
        panic!("nothing is there");
    };
    assert_eq!(summary.came, 1);
    assert_eq!(names(&world.files().join("docs")), ["deep"]);
    put_back::undo(&world.places).unwrap();
    assert!(
        !world.files().join("docs").exists(),
        "the folders it made too"
    );

    // Cancelled, or asked for something no copy has: nothing stays.
    let stopped = cancel();
    stopped.stop();
    put_back::prepare(&world.places, &repository, &order, &stopped, |_| {}).unwrap_err();
    let order = put_back_order(&world, &copy, &["never"]);
    let failed = put_back::prepare(&world.places, &repository, &order, &cancel(), |_| {});
    assert!(matches!(
        failed.unwrap_err().failure,
        Failure::Incomplete { .. }
    ));
    assert_eq!(names(&world.files()), ["odd"]);
}

/// The question may wait for hours, and the hourly pass does not.
#[test]
fn files_that_wait_for_an_answer_are_in_no_copy() {
    let mut world = World::new();
    world.write("docs/a.txt", "old");
    world.write("docs/b.txt", "old b");
    world.add_destination();
    let first = copied(world.copy()).snapshot;
    world.write("docs/a.txt", "today");
    fs::remove_file(world.files().join("docs/b.txt")).unwrap();

    let order = put_back_order(&world, &first, &["docs/a.txt", "docs/b.txt"]);
    let repository = world.repository();
    let prepare =
        || put_back::prepare(&world.places, &repository, &order, &cancel(), |_| {}).unwrap();
    let prepared = prepare();
    let docs = world.files().join("docs");
    assert_eq!(names(&docs).len(), 2, "a.txt and the work folder");
    let second = copied(world.copy());
    assert_eq!((second.files, second.changed_files), (1, 1));
    assert_eq!(Scan::load(&world.places).unwrap().files, 1);
    let copies = snapshots(&world);
    assert_eq!(
        listed(&world, &copies[1]),
        BTreeSet::from(["docs".into(), "docs/a.txt".into()])
    );
    assert_eq!(catalogued(&world, &copies[1], "txt").len(), 1);
    assert_eq!(names(&docs).len(), 2, "the window still needs it");
    let old = prepared.conflicts[0].old_file();
    assert_eq!(fs::read(old).unwrap(), b"old");

    // The window is killed: nothing holds the folder any more, and the next pass
    // removes it.
    drop(prepared);
    world.pass();
    assert_eq!(names(&docs), ["a.txt"]);

    // Someone may have a copy that took such a folder before.
    let left = docs.join(".providence-6d5d4bc356b977d2");
    fs::create_dir(&left).unwrap();
    fs::write(left.join("a.txt"), "old").unwrap();
    let by_hand = Command::new(which("restic"))
        .args(["backup", "--tag", "providence", "--quiet", "--repo"])
        .arg(world.destination().address.to_string())
        .arg(world.files())
        .env("RESTIC_PASSWORD", world.password().reveal())
        .status();
    assert!(by_hand.unwrap().success());
    fs::remove_dir_all(&left).unwrap();
    world.copy();
    let copies = snapshots(&world);
    assert!(listed(&world, &copies[2]).len() > 3, "restic took it");
    assert_eq!(catalogued(&world, &copies[2], "txt").len(), 1);
    let nothing = difference(&world, &copies[2].id, &copies[3].id);
    assert!(nothing.iter().all(Vec::is_empty), "{nothing:?}");
}

/// More names than one command line should hold.
#[test]
fn a_thousand_files_among_others_come_back() {
    let mut world = World::new();
    for number in 0..2300 {
        world.write(&format!("many/{number}"), number.to_string());
    }
    world.add_destination();
    let copy = copied(world.copy()).snapshot;
    let wanted: Vec<String> = (0..2300).step_by(2).map(|n| format!("many/{n}")).collect();
    for name in &wanted {
        fs::remove_file(world.files().join(name)).unwrap();
    }
    let items: Vec<&str> = wanted.iter().map(String::as_str).collect();
    let order = put_back_order(&world, &copy, &items);
    let repository = world.repository();
    let mut parts = Vec::new();
    let prepared = put_back::prepare(&world.places, &repository, &order, &cancel(), |amount| {
        parts.push(amount.part);
    });
    assert!(parts.is_sorted(), "{parts:?}");
    let Step::Done(summary) = prepared.unwrap().carry_out(&world.places).unwrap() else {
        panic!("nothing is there");
    };
    assert_eq!((summary.came, summary.same), (1150, 0));
    assert_eq!(names(&world.files().join("many")).len(), 2300);
}

#[test]
fn a_full_disk_puts_nothing_back() {
    on_a_small_disk("past::put_back_on_a_small_disk", 40);
}

#[test]
#[ignore = "started by a_full_disk_puts_nothing_back"]
fn put_back_on_a_small_disk() {
    let mut world = World::new();
    let small = PathBuf::from(std::env::var_os("PROVIDENCE_TEST_DISK").unwrap());
    let folder = small.join("files");
    fs::create_dir(&folder).unwrap();
    let large: Vec<u8> = (0..15_000_000u32)
        .map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes()[3])
        .collect();
    fs::write(folder.join("large"), &large).unwrap();
    world.settings.folders = vec![folder.clone()];
    world.add_destination();
    let copy = copied(world.copy()).snapshot;
    fs::write(folder.join("large"), "today").unwrap();
    fs::write(folder.join("filler"), vec![1; 28_000_000]).unwrap();

    let order = put_back::Order {
        items: vec![folder.join("large").display().to_string()],
        ..put_back_order(&world, &copy, &[])
    };
    let failed = put_back::prepare(
        &world.places,
        &world.repository(),
        &order,
        &cancel(),
        |_| {},
    );
    assert_eq!(failed.unwrap_err().failure, Failure::DiskFull);
    assert_eq!(names(&folder), ["filler", "large"]);
    assert_eq!(fs::read(folder.join("large")).unwrap(), b"today");
}
