//! What is told about a copy that was made, and what the user can answer.

use super::*;

fn needs_attention(world: &World) -> bool {
    seen(world).needs_attention()
}

#[test]
fn files_that_change_all_at_once_are_told() {
    let mut world = World::ready();
    for number in 0..700 {
        world.write(&format!("photos/{number}.jpg"), format!("photo {number}"));
    }
    let first = copied(world.copy());
    assert_eq!(first.upheavals, []);

    // What a program that asks for a ransom does: another content for some, and
    // another name for the others.
    let photos = world.files().join("photos");
    for number in 0..700 {
        let photo = photos.join(format!("{number}.jpg"));
        if number % 2 == 0 {
            fs::write(photo, format!("encrypted {number}")).unwrap();
        } else {
            fs::rename(&photo, photos.join(format!("{number}.jpg.locked"))).unwrap();
        }
    }
    let copy = copied(world.copy());
    assert_eq!(copy.drops, [], "a count shows nothing");
    let upheaval = &copy.upheavals[0];
    assert_eq!((upheaval.changed, upheaval.files), (700, 706));
    assert_eq!(upheaval.before, first.snapshot);
    assert!(needs_attention(&world));
    let next = copied(world.copy());
    assert_eq!(next.upheavals, copy.upheavals, "it does not fade");

    let accepted = (upheaval.path.clone(), jiff::Timestamp::now());
    world.settings.accepted_upheavals.extend([accepted]);
    world.save();
    assert!(!needs_attention(&world));
    assert_eq!(copied(world.copy()).upheavals, []);
}

#[test]
fn a_file_nobody_can_read_is_accepted_until_it_changes() {
    let mut world = World::ready();
    let secret = world.files().join("secret");
    let allow = |mode| {
        fs::write(&secret, "hidden").ok();
        fs::set_permissions(&secret, fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(0o000);
    let first = copied(world.copy()).unread.remove(0);
    let again = copied(world.copy()).unread.remove(0);
    assert_eq!(first, again, "since the same day");
    assert!(needs_attention(&world));

    let accepted = (first.path.clone(), jiff::Timestamp::now());
    world.settings.accepted_unread.extend([accepted]);
    world.save();
    assert!(!needs_attention(&world));
    world.copy();
    assert!(!needs_attention(&world));

    // It could be read for a while, and then not any more.
    allow(0o600);
    assert_eq!(copied(world.copy()).unread_count, 0);
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    world.copy();
    assert!(needs_attention(&world));

    let rule = Exclusion::parse(secret.to_str().unwrap()).unwrap();
    world.settings.exclusions.push(rule);
    world.save();
    assert_eq!(copied(world.copy()).unread_count, 0);
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
}

/// The page of what is not in the copies proposes it, and the next copy must not
/// cry wolf.
#[test]
fn what_the_user_leaves_out_is_not_a_loss() {
    let mut world = World::ready();
    for number in 0..50 {
        world.write(&format!("site/node_modules/{number}.js"), "made again");
    }
    world.write("site/package.json", "{}");
    world.write("site/yarn.lock", "");
    world.copy();
    let found = Scan::load(&world.places).unwrap().rebuildable.remove(0);
    assert_eq!(
        (found.path.clone(), found.files),
        (world.files().join("site/node_modules"), 50)
    );
    let rule = Exclusion::parse(found.path.to_str().unwrap()).unwrap();
    world.settings.exclusions.push(rule);
    world.save();
    let copy = copied(world.copy());
    assert_eq!((copy.files, copy.drops.len()), (8, 0));
    let rules = Scan::load(&world.places).unwrap().rules;
    assert_eq!(rules[0].files, 50);
}

/// restic names it, and nothing is missing from the copy.
#[test]
fn a_file_deleted_during_the_copy_is_no_loss() {
    let mut world = World::ready();
    let gone = world.files().join("gone").display().to_string();
    let error = format!(
        r#"{{"message_type":"error","error":{{"message":"open {gone}: no such file or directory"}},"during":"archival","item":"{gone}"}}"#
    );
    world.wrap_restic(&format!(
        "case \"$*\" in *backup*) \"$RESTIC\" \"$@\"; echo '{error}' >&2; exit 3;; esac\nexec \"$RESTIC\" \"$@\""
    ));
    let copy = copied(world.copy());
    assert_eq!((copy.unread_count, copy.unread.len()), (0, 0));
    assert!(!needs_attention(&world));
}

#[test]
fn one_cache_can_be_copied_without_the_others() {
    let mut world = World::ready();
    for cache in ["tools", "build [1]"] {
        world.write(&format!("{cache}/CACHEDIR.TAG"), TAG);
        world.write(&format!("{cache}/inside/big"), "made again");
    }
    let files = copied(world.copy()).files;
    world.settings.kept_caches = vec![world.files().join("tools")];
    world.save();
    // The tag of the one that stays out is a file like another now.
    let copy = copied(world.copy());
    assert_eq!(copy.files, files, "one file more, and one tag less");
    let folder = world.files().display().to_string();
    let mut paths = Vec::new();
    let keep = |node: repository::Node| paths.push(node.path);
    let repository = world.repository();
    repository
        .walk(&copy.snapshot, &[folder], &Cancel::default(), keep)
        .unwrap();
    assert!(paths.iter().any(|path| path.ends_with("tools/inside/big")));
    assert!(!paths.iter().any(|path| path.contains("build [1]/")));
}

#[test]
fn an_automatic_copy_waits_for_the_end_of_a_game() {
    let world = World::ready();
    let pass = |is_playing: bool| {
        let session = Session {
            notify: &|_| Ok(()),
            is_playing: &|| is_playing,
        };
        run::run(&world.places, session).unwrap()
    };
    let copies = || {
        let entries = world.history().entries;
        entries.iter().filter(|one| one.task == Task::Copy).count()
    };
    pass(true);
    assert_eq!(world.history().entries.len(), 0, "nor a check");
    let mut heartbeat = Heartbeat::load(&world.places).unwrap();
    let id = world.destination().id.clone();
    let since = heartbeat.put_off[&id];
    pass(true);
    let same = Heartbeat::load(&world.places).unwrap().put_off[&id];
    assert_eq!(same, since, "counted from the first time");

    // The user asks for it.
    let ask = Request::Do(Task::Copy);
    request::ask(&world.places, &id, ask).unwrap();
    pass(true);
    assert_eq!(copies(), 1);

    // Another evening, and a game that lasts.
    fs::remove_file(world.places.history()).unwrap();
    let long_ago = since
        .saturating_sub(jiff::SignedDuration::from_hours(7))
        .unwrap();
    heartbeat.put_off.insert(id.clone(), long_ago);
    let json = serde_json::to_vec(&heartbeat).unwrap();
    fs::write(world.places.heartbeat(), json).unwrap();
    pass(true);
    assert_eq!(copies(), 1, "six hours at most");
    pass(false);
    let heartbeat = Heartbeat::load(&world.places).unwrap();
    assert!(heartbeat.put_off.is_empty(), "nothing waits any more");
}

/// The folder without the exclusion is the one that loses its files.
#[test]
fn what_one_folder_leaves_out_hides_no_loss_in_another() {
    let mut world = World::ready();
    let photos = world.path("photos");
    fs::create_dir(&photos).unwrap();
    for number in 0..80 {
        fs::write(photos.join(format!("{number}.jpg")), "photo").unwrap();
        world.write(&format!("site/node_modules/{number}.js"), "made again");
    }
    world.settings.folders.push(photos.clone());
    world.save();
    world.copy();

    let modules = world.files().join("site/node_modules");
    let rule = Exclusion::of_path(&modules).unwrap();
    world.settings.exclusions.push(rule);
    world.save();
    for number in 1..80 {
        fs::remove_file(photos.join(format!("{number}.jpg"))).unwrap();
    }
    for _ in 0..2 {
        let drops = copied(world.copy()).drops;
        let drops: Vec<_> = drops.iter().map(|one| (one.before, one.after)).collect();
        assert_eq!(drops, [(80, 1)]);
        assert!(needs_attention(&world));
    }
}

#[test]
fn an_accepted_file_comes_back_when_its_disk_fails() {
    let mut world = World::ready();
    let name = world.files().join("report").display().to_string();
    let fail = |world: &mut World, why: &str| {
        let error = format!(
            r#"{{"message_type":"error","error":{{"message":"read {name}: {why}"}},"during":"archival","item":"{name}"}}"#
        );
        world.wrap_restic(&format!(
            "case \"$*\" in *backup*) \"$RESTIC\" \"$@\"; echo '{error}' >&2; exit 3;; esac\nexec \"$RESTIC\" \"$@\""
        ));
        copied(world.copy())
    };
    let copy = fail(&mut world, "permission denied");
    let accepted = (copy.unread[0].path.clone(), jiff::Timestamp::now());
    world.settings.accepted_unread.extend([accepted]);
    world.save();
    fail(&mut world, "permission denied");
    assert!(!needs_attention(&world));
    fail(&mut world, "input/output error");
    assert!(needs_attention(&world));
}

/// restic gets the name as it is, and copies the other file.
#[test]
fn a_name_that_ends_with_a_space_is_left_out_alone() {
    let mut world = World::ready();
    world.write("report", "keep");
    world.write("report ", "leave out");
    let rule = Exclusion::of_path(&world.files().join("report ")).unwrap();
    world.settings.exclusions.push(rule);
    world.save();
    let copy = copied(world.copy());
    assert_eq!(copy.files, 7);
    let mut paths = Vec::new();
    let folder = world.files().display().to_string();
    let keep = |node: repository::Node| paths.push(node.path);
    let repository = world.repository();
    repository
        .walk(&copy.snapshot, &[folder], &Cancel::default(), keep)
        .unwrap();
    assert!(paths.iter().any(|path| path.ends_with("/report")));
    assert!(!paths.iter().any(|path| path.ends_with("/report ")));
}
