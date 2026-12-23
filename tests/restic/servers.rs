//! Copies on a server. Once with a false `ssh` that refuses, does not answer or hangs up,
//! and once with a real server of this computer, on the loopback.

use super::*;
use providence::engine::address::Address;
use providence::engine::ssh::{self, Server};
use std::net::TcpListener;

/// The program that answers at the other end of an SFTP connection.
fn sftp_server() -> Option<PathBuf> {
    let known = [
        "/usr/lib/ssh/sftp-server",
        "/usr/lib/openssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
    ];
    known
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

fn skip(what: &str) {
    // The machines of the CI have it all.
    assert!(std::env::var_os("CI").is_none(), "{what} is missing");
    eprintln!("SKIPPED: {what} is not on this computer");
}

fn script(path: &Path, text: &str) {
    fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// What the false programs say, by the word in the file `mode`.
const ANSWERS: &str = r#"
say() { echo "$1" >&2; exit 255; }
case $(cat "$HERE/mode") in
    refused) say "ada@nas.test: Permission denied (publickey).";;
    away) say "ssh: connect to host nas.test port 2222: Connection timed out";;
    changed) say "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @";;
esac
"#;

#[test]
fn a_server_that_answers_refuses_or_hangs_up() {
    let Some(server) = sftp_server() else {
        return skip("sftp-server");
    };
    let folder = tempfile::tempdir().unwrap();
    let here = folder.path().display();
    let server = server.display();
    // restic hangs up by closing the pipe, and the server then ends on its own. Some shells
    // give a program in the background an empty input, so it gets a copy.
    script(
        &folder.path().join("ssh"),
        &format!(
            r#"HERE='{here}'
echo "$@" >> "$HERE/calls"
{ANSWERS}
exec 3<&0
{server} <&3 & child=$!
while kill -0 $child 2>/dev/null; do
    [ -e "$HERE/cut" ] && {{ kill -9 $child; say "client_loop: send disconnect: Broken pipe"; }}
    sleep 0.05
done"#
        ),
    );
    script(
        &folder.path().join("sftp"),
        &format!("HERE='{here}'\n{ANSWERS}\nexec /usr/bin/sftp -D {server} -b -"),
    );
    let path = std::env::var("PATH").unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "servers::with_a_false_ssh",
            "--ignored",
            "--nocapture",
        ])
        .env("PATH", format!("{here}:{path}"))
        .env("PROVIDENCE_TEST_SSH", folder.path())
        .status()
        .unwrap();
    assert!(status.success());
}

/// Sets a server up as the only destination, as the window does.
fn on_server(world: &mut World, server: &Server) {
    let cancel = Cancel::default();
    let spot = setup::inspect_server(&world.places, &world.settings, server, &cancel).unwrap();
    assert!(!spot.existing && spot.space.is_some_and(|space| space.free > 0));
    let address = Address::from(server.clone());
    let kind = DiskKind::AlwaysPlugged;
    let mut destination = setup::destination("Server".into(), address, kind).unwrap();
    let number =
        setup::create_repository(&world.places, &world.settings, &destination, &cancel).unwrap();
    destination.repository = Some(number.clone());
    destination.sheet_confirmed = true;
    world.settings.destinations = vec![destination];
    world.save();

    // Asked again, as after an interruption: the same copies, and no new ones.
    let again =
        setup::create_repository(&world.places, &world.settings, world.destination(), &cancel);
    assert_eq!(again, Ok(number));
    let spot = setup::inspect_server(&world.places, &world.settings, server, &cancel).unwrap();
    assert!(spot.existing);
}

/// The line is cut while restic makes a repository: its key is there, and nothing else.
fn what_a_cut_creation_left_is_cleared(world: &World, here: &Path) {
    let cancel = Cancel::default();
    let folder = world.path("server/cut [2] *");
    let server = Server::parse("ada@nas.test", "", &folder.display().to_string()).unwrap();
    let kind = DiskKind::AlwaysPlugged;
    let destination = setup::destination("Cut".into(), server.clone(), kind).unwrap();
    let create = || setup::create_repository(&world.places, &world.settings, &destination, &cancel);
    let first = create().unwrap();
    let keys = || names(&folder.join("keys"));
    let key = keys();
    fs::remove_file(folder.join("config")).unwrap();
    let second = create().unwrap();
    assert_ne!(first, second);
    assert!(keys().len() == 1 && keys() != key);

    // With data, the key may be the last way to it.
    let key = keys();
    fs::remove_file(folder.join("config")).unwrap();
    fs::write(folder.join("data/0a/pack"), "files").unwrap();
    let refused = create();
    assert!(
        matches!(refused, Err(Failure::Leftovers { .. })),
        "{refused:?}"
    );
    // So does something that cannot be listed.
    fs::remove_file(folder.join("data/0a/pack")).unwrap();
    let hidden = folder.join("data/0b");
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o000)).unwrap();
    let refused = create();
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o700)).unwrap();
    // Nothing is hidden from root.
    if !rustix::process::getuid().is_root() {
        assert!(
            matches!(refused, Err(Failure::Leftovers { .. })),
            "{refused:?}"
        );
        assert_eq!(keys(), key);
    }
    fs::remove_file(here.join("calls")).unwrap();
}

#[test]
#[ignore = "started by a_server_that_answers_refuses_or_hangs_up"]
fn with_a_false_ssh() {
    let here = PathBuf::from(std::env::var_os("PROVIDENCE_TEST_SSH").unwrap());
    let mode = |word: &str| fs::write(here.join("mode"), word).unwrap();
    mode("good");
    let mut world = World::ready();
    // A path with everything that a URL, a shell or ssh could read as something else.
    let folder = world.path("server/100% of l'été [1]/copies");
    let server = Server::parse("ada@nas.test:2222", "", &folder.display().to_string()).unwrap();
    what_a_cut_creation_left_is_cleared(&world, &here);
    // The folder is not there yet. The room is that of the disk it will be on, and not of
    // the one with the folder of the user.
    let elsewhere = Server::parse("ada@nas.test", "", "/dev/shm/none/copies").unwrap();
    let room = ssh::probe(&elsewhere, &world.places.ssh(), &Cancel::default()).unwrap();
    let there = disk::space(Path::new("/dev/shm")).unwrap();
    assert_eq!(room.map(|room| room.total), Some(there.total));

    on_server(&mut world, &server);
    assert!(folder.join("config").is_file());

    let calls = fs::read_to_string(here.join("calls")).unwrap();
    for option in [
        "nas.test ",
        "-p 2222",
        "-l ada",
        "-F none",
        "IdentityFile=\"",
        "UserKnownHostsFile=\"",
        "GlobalKnownHostsFile=/dev/null",
        "IdentitiesOnly=yes",
        "IdentityAgent=none",
        "BatchMode=yes",
        "StrictHostKeyChecking=yes",
        "ConnectTimeout=15",
        "ServerAliveInterval=60",
    ] {
        assert!(calls.contains(option), "{option} is not in {calls}");
    }

    // A copy, its test, its check and the way back.
    assert_eq!(world.pass(), Pass::Fine);
    let copy = copied(world.last(Task::Copy));
    assert_eq!(copy.files, 6);
    assert!(matches!(world.last(Task::RestoreTest), Outcome::Tested(test) if test.files > 0));
    assert_eq!(world.last(Task::ReadCheck), Outcome::Checked { part: 1 });
    assert_eq!(world.state(), State::UpToDate);
    let look = Presence::load(&world.places, &world.destination().id).unwrap();
    assert!(look.space.is_some());
    fs::create_dir(world.path("back")).unwrap();
    let order = order(&world, &copy.snapshot, &["letter.txt"]);
    let cancel = Cancel::default();
    assert_eq!(
        restore(&world.repository(), &order, &cancel, |_| {})
            .unwrap()
            .files,
        1
    );

    // Each answer has its own failure, and only silence is a wait.
    mode("refused");
    assert!(matches!(
        world.copy(),
        Outcome::Failed(Failure::KeyRefused { .. })
    ));
    assert_eq!(world.state(), State::Failed);
    mode("changed");
    assert_eq!(world.copy(), Outcome::Failed(Failure::ServerChanged));
    assert_eq!(world.state(), State::Failed);
    mode("away");
    assert!(matches!(
        world.copy(),
        Outcome::Failed(Failure::ServerAway { .. })
    ));
    assert_eq!(
        world.state(),
        State::UpToDate,
        "the last copy is from today"
    );
    let (id, now) = (world.destination().id.clone(), jiff::ZonedDateTime::now());
    for (days, state) in [(1, State::Waiting), (2, State::Waiting), (3, State::Late)] {
        let at = now.checked_add(jiff::ToSpan::days(days)).unwrap();
        let verdict = due::verdict(world.destination(), &world.history(), &[], &at);
        assert_eq!(verdict.state, state, "after {days} days");
    }
    mode("good");
    fs::rename(&folder, world.path("server/away")).unwrap();
    assert_eq!(world.copy(), Outcome::Failed(Failure::NotOnServer));
    assert!(
        !folder.exists(),
        "nothing is made in the place of what is away"
    );
    fs::rename(world.path("server/away"), &folder).unwrap();
    copied(world.copy());

    // The line is cut in the middle of a copy. The next one goes on from there.
    let mut noise = vec![0; 60_000_000];
    getrandom::fill(&mut noise).unwrap();
    world.write("large.bin", noise);
    world.wrap_restic(SLOW);
    std::thread::scope(|scope| {
        let pass = scope.spawn(|| world.copy());
        wait_for_a_copy(&world.places);
        fs::write(here.join("cut"), "").unwrap();
        let cut = pass.join().unwrap();
        assert!(
            matches!(cut, Outcome::Failed(Failure::ServerAway { .. })),
            "{cut:?}"
        );
    });
    fs::remove_file(here.join("cut")).unwrap();
    world.settings.restic = None;
    world.save();
    assert_eq!(copied(world.copy()).files, 7);
    let checked = world.perform(Task::ReadCheck);
    assert!(
        checked.is_success(),
        "the lock of the dead one is gone: {checked:?}"
    );

    // Another computer, with the password of the sheet.
    let password = world.password();
    let sheet = Sheet::new(world.destination(), password.clone(), &now);
    assert!(sheet.address.starts_with("sftp://ada@nas.test:2222//"));
    let (places, typed) = (&world.places, password.reveal());
    let opened = setup::try_sheet(places, &world.settings, world.destination(), typed, &cancel);
    assert_eq!(opened, Ok(()));
    let wrong = setup::try_sheet(places, &world.settings, world.destination(), "x", &cancel);
    assert_eq!(wrong, Err(Failure::WrongPassword));
    mode("refused");
    let refused = setup::try_sheet(places, &world.settings, world.destination(), "x", &cancel);
    assert!(
        matches!(refused, Err(Failure::KeyRefused { .. })),
        "not the password"
    );
    assert_eq!(world.history().last(&id, Task::Copy).unwrap().attempts, 1);
}

/// `sshd` of this computer, for one user, until it is dropped.
struct RealServer {
    folder: PathBuf,
    port: u16,
    child: Child,
}

impl Drop for RealServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl RealServer {
    fn start(folder: &Path, sshd: &Path) -> Self {
        fs::create_dir_all(folder).unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        for key in ["host", "other"] {
            let path = folder.join(key);
            if !path.exists() {
                let status = Command::new("ssh-keygen")
                    .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                    .arg(path)
                    .status();
                assert!(status.unwrap().success());
            }
        }
        fs::write(folder.join("authorized"), "").unwrap();
        Self::with_key(folder, sshd, port, "host")
    }

    fn with_key(folder: &Path, sshd: &Path, port: u16, key: &str) -> Self {
        let here = folder.display();
        let config = format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey \"{here}/{key}\"\n\
             AuthorizedKeysFile \"{here}/authorized\"\nStrictModes no\nPidFile none\n\
             UsePAM no\nPasswordAuthentication no\nSubsystem sftp internal-sftp\n"
        );
        fs::write(folder.join("config"), config).unwrap();
        let child = Command::new(sshd)
            .args(["-D", "-e", "-f"])
            .arg(folder.join("config"))
            .stderr(fs::File::create(folder.join("log")).unwrap())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "sshd does not start"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        Self {
            folder: folder.into(),
            port,
            child,
        }
    }
}

#[test]
fn a_real_server_gets_copies_once_it_knows_this_computer() {
    let mut known = ["/usr/bin/sshd", "/usr/sbin/sshd"]
        .into_iter()
        .map(PathBuf::from);
    let Some(sshd) = known.find(|path| path.is_file()) else {
        return skip("sshd");
    };
    let mut world = World::ready();
    // A space and a quote in the folder of Providence, as on macOS.
    world.places = Places::inside(world.path("Application Support/l'été 50%"));
    let real = RealServer::start(&world.path("sshd"), &sshd);
    let user = rustix::process::getuid().as_raw().to_string();
    let names = fs::read_to_string("/etc/passwd").unwrap();
    let user = names
        .lines()
        .map(|line| line.split(':').collect::<Vec<_>>())
        .find(|line| line.get(2) == Some(&user.as_str()))
        .map(|line| line[0].to_string())
        .unwrap();
    let folder = world.path("on the server").display().to_string();
    let port = real.port.to_string();
    let server = Server::parse(&format!("{user}@127.0.0.1"), &port, &folder).unwrap();
    let (keys, cancel) = (world.places.ssh(), Cancel::default());

    // Nobody has recognised it yet, and it does not know this computer.
    let line = keys.line_for_server().unwrap();
    assert!(line.starts_with("restrict,command=\"internal-sftp\" ssh-ed25519 "));
    assert_eq!(keys.line_for_server().unwrap(), line, "one key, made once");
    let key = world.places.ssh();
    assert_eq!(
        ssh::probe(&server, &key, &cancel),
        Err(Failure::ServerChanged)
    );
    let shown = ssh::scan(&server, &cancel).unwrap();
    let own = Command::new("ssh-keygen")
        .arg("-lf")
        .arg(real.folder.join("host.pub"))
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&own.stdout).contains(&shown.fingerprint));
    assert_eq!(
        (shown.fingerprint.len(), shown.kind.as_str()),
        (50, "ed25519")
    );
    keys.trust(&server, &shown).unwrap();
    assert_eq!(keys.known(&server), Some(shown.fingerprint));
    let refused = ssh::probe(&server, &keys, &cancel);
    assert!(
        matches!(refused, Err(Failure::KeyRefused { .. })),
        "{refused:?}"
    );
    fs::write(real.folder.join("authorized"), format!("{line}\n")).unwrap();

    on_server(&mut world, &server);
    assert_eq!(world.pass(), Pass::Fine);
    assert_eq!(copied(world.last(Task::Copy)).files, 6);
    assert_eq!(world.state(), State::UpToDate);
    let secret = world.path("Application Support/l'été 50%/data/Providence/ssh");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&secret), mode(&secret.join("key"))), (0o700, 0o600));

    // Old copies go there as they do on a disk.
    let mut old = Vec::new();
    for age in [300, 299, 298] {
        world.write("day.txt", format!("{age} days ago"));
        old.push(cleaning::copy_made(&world, age, &["--tag", "providence"]));
    }
    cleaning::sort(&mut world);
    let gone = cleaning::agree(&world);
    assert!(!gone.is_empty() && gone.iter().all(|one| old.contains(one)));
    world.pass();
    assert!(
        matches!(world.last(Task::Cleaning), Outcome::Cleaned { copies, .. }
        if copies == gone.len() as u64)
    );
    let left = cleaning::listed(&world);
    assert!(left.iter().all(|one| !gone.contains(&one.id)));

    // Another server answers at the same address. No try changes that, only a yes.
    let RealServer { folder, port, .. } = &real;
    let (folder, port) = (folder.clone(), *port);
    drop(real);
    let silent = world.copy();
    assert!(
        matches!(silent, Outcome::Failed(Failure::ServerAway { .. })),
        "{silent:?}"
    );
    let _other = RealServer::with_key(&folder, &sshd, port, "other");
    for _ in 0..2 {
        assert_eq!(world.copy(), Outcome::Failed(Failure::ServerChanged));
    }
    let new = ssh::scan(&server, &cancel).unwrap();
    assert_ne!(keys.known(&server), Some(new.fingerprint.clone()));
    keys.trust(&server, &new).unwrap();
    copied(world.copy());
}
