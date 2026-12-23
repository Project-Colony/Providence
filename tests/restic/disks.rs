//! A disk that comes and goes, with a false udisks on a bus of its own. The
//! real system bus is never touched.

use super::*;
use providence::engine::reach::Left;
use providence::engine::reading::Reading;
use providence::engine::udisks::{self, Refusal};
use providence::engine::volume::Volume;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::sync::{Arc, Mutex, MutexGuard};
use zbus::names::OwnedInterfaceName;
use zbus::{DBusError, OwnedObjectPath, OwnedVariant, Variant, interface};

const ROOT: &str = "/org/freedesktop/UDisks2";
const BLOCK: &str = "/org/freedesktop/UDisks2/block_devices/sdb1";
/// The encrypted disk the file system is in.
const OUTER: &str = "/org/freedesktop/UDisks2/block_devices/sdb";
const DRIVE: &str = "/org/freedesktop/UDisks2/drives/Stick";
const UUID: &str = "AB12-CD34";

/// Runs a test of this file again, whose system bus is a new and empty one.
#[test]
fn disks_are_mounted_and_let_go() {
    let folder = tempfile::tempdir().unwrap();
    let config = folder.path().join("bus.conf");
    let text = format!(
        r#"<busconfig><type>system</type><listen>unix:path={}/bus</listen>
        <auth>EXTERNAL</auth><policy context="default"><allow user="*"/><allow own="*"/>
        <allow send_destination="*"/><allow receive_sender="*"/></policy></busconfig>"#,
        folder.path().display()
    );
    fs::write(&config, text).unwrap();
    let bus = Command::new("dbus-daemon")
        .args(["--nofork", "--print-address", "--config-file"])
        .arg(&config)
        .stdout(Stdio::piped())
        .spawn();
    let mut bus = match bus {
        Ok(bus) => bus,
        Err(error) if std::env::var_os("CI").is_none() => {
            eprintln!("SKIPPED: no dbus-daemon here: {error}");
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let mut address = String::new();
    let mut output = BufReader::new(bus.stdout.take().unwrap());
    output.read_line(&mut address).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "disks::on_a_private_bus",
            "--ignored",
            "--nocapture",
        ])
        .env("DBUS_SYSTEM_BUS_ADDRESS", address.trim())
        .status()
        .unwrap();
    bus.kill().unwrap();
    bus.wait().unwrap();
    assert!(status.success());
}

/// What the false service knows and does.
#[derive(Default)]
struct Stick {
    /// Where its files are while it is not mounted, and where they appear.
    away: PathBuf,
    point: PathBuf,
    is_mounted: bool,
    is_plugged: bool,
    is_locked: bool,
    is_encrypted: bool,
    /// The error the next calls end with.
    refuses: Option<&'static str>,
    calls: Vec<String>,
}

type Shared = Arc<Mutex<Stick>>;

fn look(stick: &Shared) -> MutexGuard<'_, Stick> {
    stick.lock().unwrap()
}

#[derive(Debug, DBusError)]
#[zbus(prefix = "org.freedesktop.UDisks2.Error")]
enum StickError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotAuthorizedCanObtain(String),
    DeviceBusy(String),
    Failed(String),
}

impl Stick {
    /// Writes a call down, and whether it lets a window open.
    fn called(
        &mut self,
        name: &str,
        options: &HashMap<String, OwnedVariant>,
    ) -> Result<(), StickError> {
        let is_quiet = options.contains_key("auth.no_user_interaction");
        let how = if is_quiet { "quietly" } else { "aloud" };
        self.calls.push(format!("{name} {how}"));
        let why = "made up".to_string();
        match self.refuses {
            None => Ok(()),
            Some("busy") => Err(StickError::DeviceBusy(why)),
            Some("password") => Err(StickError::NotAuthorizedCanObtain(why)),
            Some(_) => Err(StickError::Failed(why)),
        }
    }
}

struct Manager(Shared);

type Objects = HashMap<OwnedObjectPath, HashMap<OwnedInterfaceName, HashMap<String, OwnedVariant>>>;

#[interface(name = "org.freedesktop.DBus.ObjectManager")]
impl Manager {
    fn get_managed_objects(&self) -> Objects {
        let stick = look(&self.0);
        let value = |value: Variant<'_>| OwnedVariant::try_from(value).unwrap();
        let path = |path: &str| OwnedObjectPath::try_from(path).unwrap();
        let name = |name: &str| OwnedInterfaceName::try_from(name).unwrap();
        let mut objects = Objects::new();
        if !stick.is_plugged {
            return objects;
        }
        if stick.is_encrypted {
            let outer = HashMap::from([
                ("IdUUID".to_string(), value("outer".into())),
                ("Drive".to_string(), value(path(DRIVE).into())),
            ]);
            let all = HashMap::from([
                (name("org.freedesktop.UDisks2.Block"), outer),
                (name("org.freedesktop.UDisks2.Encrypted"), HashMap::new()),
            ]);
            objects.insert(path(OUTER), all);
        }
        let uuid = if stick.is_locked { "outer" } else { UUID };
        let block = HashMap::from([
            ("IdUUID".to_string(), value(uuid.into())),
            ("IdLabel".to_string(), value("Blue".into())),
            ("IdType".to_string(), value("ext4".into())),
            ("Size".to_string(), value(64_000_000_000u64.into())),
            ("HintSystem".to_string(), value(false.into())),
            ("Drive".to_string(), value(path(DRIVE).into())),
        ]);
        let mut all = HashMap::from([(name("org.freedesktop.UDisks2.Block"), block)]);
        if !stick.is_locked {
            let mut points: Vec<Vec<u8>> = Vec::new();
            if stick.is_mounted {
                let point = stick.point.display().to_string() + "\0";
                points.push(point.into_bytes());
            }
            let points = HashMap::from([("MountPoints".to_string(), value(points.into()))]);
            all.insert(name("org.freedesktop.UDisks2.Filesystem"), points);
        }
        objects.insert(path(BLOCK), all);
        let drive = HashMap::from([("CanPowerOff".to_string(), value(true.into()))]);
        let drive = HashMap::from([(name("org.freedesktop.UDisks2.Drive"), drive)]);
        objects.insert(path(DRIVE), drive);
        objects
    }
}

struct FileSystem(Shared);

#[interface(name = "org.freedesktop.UDisks2.Filesystem")]
impl FileSystem {
    fn mount(&self, options: HashMap<String, OwnedVariant>) -> Result<String, StickError> {
        let mut stick = look(&self.0);
        stick.called("mount", &options)?;
        fs::rename(&stick.away, &stick.point).unwrap();
        stick.is_mounted = true;
        Ok(stick.point.display().to_string())
    }

    fn unmount(&self, options: HashMap<String, OwnedVariant>) -> Result<(), StickError> {
        let mut stick = look(&self.0);
        stick.called("unmount", &options)?;
        // Pulled out, it is not there to be unmounted.
        let gone = |error: std::io::Error| StickError::Failed(error.to_string());
        fs::rename(&stick.point, &stick.away).map_err(gone)?;
        stick.is_mounted = false;
        Ok(())
    }
}

struct Encrypted(Shared);

#[interface(name = "org.freedesktop.UDisks2.Encrypted")]
impl Encrypted {
    fn lock(&self, options: HashMap<String, OwnedVariant>) -> Result<(), StickError> {
        look(&self.0).called("lock", &options)
    }
}

struct Drive(Shared);

#[interface(name = "org.freedesktop.UDisks2.Drive")]
impl Drive {
    fn power_off(&self, options: HashMap<String, OwnedVariant>) -> Result<(), StickError> {
        look(&self.0).called("power off", &options)
    }
}

/// Everything one test needs: the world, whose only disk is the stick.
struct Desk {
    world: World,
    stick: Shared,
}

impl Desk {
    fn new() -> Self {
        let mut world = World::ready();
        let point = world.path("disk");
        let destination = &mut world.settings.destinations[0];
        destination.disk = DiskKind::Removable;
        destination.volume = Some(Volume {
            uuid: UUID.into(),
            container: Some("outer".into()),
            inside: "copies".into(),
        });
        world.save();
        let stick = Stick {
            away: world.path("away"),
            point: point.clone(),
            is_plugged: true,
            ..Stick::default()
        };
        fs::rename(&stick.point, &stick.away).unwrap();
        Self {
            world,
            stick: Arc::new(Mutex::new(stick)),
        }
    }

    /// Runs a pass, and gives what udisks was asked and what the user was told.
    fn pass(&self) -> (Vec<String>, Vec<String>) {
        let (pass, notices) = pass_and_listen(&self.world);
        pass.unwrap();
        let told = notices.into_iter().map(|notice| notice.title).collect();
        (std::mem::take(&mut look(&self.stick).calls), told)
    }

    fn ask(&self, request: Request) {
        request::ask(&self.world.places, &self.world.destination().id, request).unwrap();
    }

    /// Yesterday's copy does not count for today.
    fn forget_today(&self) {
        fs::remove_file(self.world.places.history()).unwrap();
    }

    fn left(&self) -> Left {
        let heartbeat = Heartbeat::load(&self.world.places).unwrap();
        heartbeat.left[&self.world.destination().id].how
    }

    fn reason(&self) -> Option<Failure> {
        match self.world.last(Task::Copy) {
            Outcome::Failed(failure) => Some(failure),
            _ => None,
        }
    }
}

#[test]
#[ignore = "started by disks_are_mounted_and_let_go"]
fn on_a_private_bus() {
    // Never on the bus of this computer.
    let address = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").unwrap();
    let is_private = address.starts_with("unix:path=") && !address.contains("/run/dbus/");
    assert!(is_private, "{address}");

    let mut desk = Desk::new();
    let volume = desk.world.destination().volume.clone().unwrap();
    assert_eq!(udisks::mount(&volume, false), Err(Refusal::NoService));
    desk.pass();
    assert_eq!(desk.reason(), Some(Failure::NotMounted));
    desk.forget_today();

    let service = serve(&desk.stick);
    let blue = udisks::not_mounted();
    assert_eq!((blue.len(), blue[0].label.as_str()), (1, "Blue"));

    // Plugged in: mounted, copied, checked and let go, without a window.
    let (calls, told) = desk.pass();
    assert_eq!(calls, ["mount quietly", "unmount quietly"]);
    assert_eq!(
        told,
        ["Test disk: copy under way", "You can take Test disk away"]
    );
    assert_eq!(desk.left(), Left::Free);
    copied(desk.world.last(Task::Copy));
    assert_eq!(
        desk.world.last(Task::ReadCheck),
        Outcome::Checked { part: 1 }
    );
    assert!(!look(&desk.stick).is_mounted);
    let seen = Presence::load(&desk.world.places, &desk.world.destination().id).unwrap();
    assert!(
        seen.space.is_some(),
        "the room is known while it is unmounted"
    );
    let nothing: (Vec<String>, Vec<String>) = Default::default();
    assert_eq!(desk.pass(), nothing, "it is not due before tomorrow");

    // Mounted by someone else, it stays mounted.
    FileSystem(desk.stick.clone())
        .mount(HashMap::new())
        .unwrap();
    look(&desk.stick).calls.clear();
    desk.forget_today();
    let (calls, told) = desk.pass();
    assert_eq!(calls, Vec::<String>::new());
    assert_eq!(told[1], "Test disk: the copy is done");
    assert_eq!(desk.left(), Left::Mounted);

    // Unless the user wants to take it away.
    desk.ask(Request::CopyAndEject);
    let (calls, told) = desk.pass();
    assert_eq!(calls, ["unmount quietly", "power off quietly"]);
    assert_eq!(
        told,
        ["You can take Test disk away"],
        "the window said the rest"
    );

    late_requests(&mut desk);
    left_mounted(&mut desk);

    // Something still uses it.
    desk.ask(Request::CopyAndEject);
    let world = &mut desk.world;
    world.wrap_restic("exec \"$RESTIC\" \"$@\"");
    look(&desk.stick).refuses = None;
    let busy = desk.stick.clone();
    let blocker = std::thread::spawn(move || {
        while !look(&busy).is_mounted {
            std::thread::sleep(Duration::from_millis(5));
        }
        look(&busy).refuses = Some("busy");
    });
    let (calls, told) = desk.pass();
    blocker.join().unwrap();
    assert_eq!(calls.len(), 6, "it tries for a few seconds: {calls:?}");
    assert_eq!(told, ["Test disk: copied, do not take it away yet"]);
    assert_eq!(desk.left(), Left::Busy);
    assert!(look(&desk.stick).is_mounted);

    // The next pass has nothing to copy, and does not forget it.
    look(&desk.stick).refuses = None;
    let (calls, told) = desk.pass();
    assert_eq!(calls, ["unmount quietly"]);
    assert_eq!(told, ["You can take Test disk away"], "the wait is over");

    // Only the administrator may mount it.
    put_away(&desk.stick);
    look(&desk.stick).refuses = Some("password");
    desk.forget_today();
    let (calls, told) = desk.pass();
    assert_eq!(
        (calls.len(), told.len()),
        (1, 0),
        "one quiet try, and no alarm"
    );
    assert_eq!(desk.reason(), Some(Failure::NotMounted));
    assert_eq!(udisks::mount(&volume, true), Err(Refusal::NotAllowed));
    let asked = look(&desk.stick).calls.pop().unwrap();
    assert_eq!(asked, "mount aloud", "a click may open a window");
    look(&desk.stick).refuses = Some("broken");
    desk.pass();
    assert!(matches!(desk.reason(), Some(Failure::CannotMount { .. })));

    look(&desk.stick).refuses = None;
    look(&desk.stick).is_locked = true;
    desk.pass();
    assert_eq!(desk.reason(), Some(Failure::DiskLocked));
    look(&desk.stick).is_locked = false;

    // Something else is wrong: told once, and not at each hour.
    desk.world
        .wrap_restic("case \"$*\" in *backup*) exit 1;; esac\nexec \"$RESTIC\" \"$@\"");
    let started = "Test disk: copy under way".to_string();
    assert!(desk.pass().1.contains(&started));
    assert!(!desk.pass().1.contains(&started));
    let mut history = desk.world.history();
    history.entries.clear();
    history.save(&desk.world.places).unwrap();

    // Pulled out in the middle of a copy.
    let disk = desk.world.path("disk").display().to_string();
    let pull = format!(
        "case \"$*\" in *backup*) mv '{disk}' '{disk}.pulled'; echo gone >&2; exit 1;; esac\nexec \"$RESTIC\" \"$@\""
    );
    desk.world.wrap_restic(&pull);
    let (_, told) = desk.pass();
    assert_eq!(told[1], "Test disk was unplugged before the end");
    assert_eq!(desk.reason(), Some(Failure::Unplugged));
    assert_eq!(desk.left(), Left::Gone);
    look(&desk.stick).is_plugged = false;
    let (_, told) = desk.pass();
    assert_eq!(told, Vec::<String>::new(), "said once");

    // Back again, and out again under a restic that never gives up.
    let back = |desk: &Desk| {
        let mut stick = look(&desk.stick);
        fs::rename(format!("{disk}.pulled"), &stick.away).unwrap();
        stick.is_mounted = false;
        stick.is_plugged = true;
    };
    back(&desk);
    let status = r#"{"message_type":"status","percent_done":0.5}"#;
    let stubborn = format!(
        "case \"$*\" in *backup*) mv '{disk}' '{disk}.pulled'; while :; do echo '{status}'; sleep 0.2; done;; esac\nexec \"$RESTIC\" \"$@\""
    );
    desk.world.wrap_restic(&stubborn);
    let start = Instant::now();
    desk.pass();
    assert!(start.elapsed() < Duration::from_secs(20));
    assert_eq!(desk.reason(), Some(Failure::Unplugged));

    // The next pass goes on.
    back(&desk);
    desk.world.settings.restic = None;
    desk.world.save();
    desk.pass();
    copied(desk.world.last(Task::Copy));
    drop(service);
}

/// Requests that come while the copy is made belong to the same visit: the user
/// has just heard that the disk can go.
fn late_requests(desk: &mut Desk) {
    put_away(&desk.stick);
    let (requests, id) = (
        desk.world.places.requests(),
        desk.world.destination().id.clone(),
    );
    let ask = |what: &str| {
        let (folder, file) = (requests.display(), format!("{id}.{what}"));
        format!("mkdir -p '{folder}'; touch '{folder}/{file}'")
    };
    let copies = |desk: &Desk| {
        let entries = desk.world.history().entries;
        entries.iter().filter(|one| one.task == Task::Copy).count()
    };
    let during = |script: String| {
        format!("case \"$*\" in *backup*) {script};; esac\nexec \"$RESTIC\" \"$@\"")
    };
    let gone = "You can take Test disk away";

    desk.world.wrap_restic(&during(ask("copy")));
    desk.forget_today();
    let (calls, told) = desk.pass();
    assert_eq!(calls, ["mount quietly", "unmount quietly"]);
    assert_eq!(told, ["Test disk: copy under way", gone]);
    assert_eq!(copies(desk), 1, "it was the copy that was asked for");

    let script = format!("{}; {}", ask("eject"), ask("read-check"));
    desk.world.wrap_restic(&during(script));
    look(&desk.stick).is_encrypted = true;
    desk.forget_today();
    let (calls, told) = desk.pass();
    let visit = [
        "mount quietly",
        "unmount quietly",
        "lock quietly",
        "power off quietly",
    ];
    assert_eq!(calls, visit);
    assert_eq!(told, ["Test disk: copy under way", gone]);
    assert_eq!(copies(desk), 1);
    let checks = desk.world.history().entries;
    let checks = checks.iter().filter(|one| one.task == Task::ReadCheck);
    assert_eq!(checks.count(), 1);
    look(&desk.stick).is_encrypted = false;
    desk.world.settings.restic = None;
    desk.world.save();
}

/// A pass that was killed leaves the disk it mounted, and the window may read it.
fn left_mounted(desk: &mut Desk) {
    // What the pass wrote down before it mounted, seen from the middle of it.
    let places = desk.world.places.clone();
    let seen = desk.world.path("seen.json");
    let script = format!("cp '{}' '{}'", places.heartbeat().display(), seen.display());
    let script = format!("case \"$*\" in *backup*) {script};; esac\nexec \"$RESTIC\" \"$@\"");
    desk.world.wrap_restic(&script);
    desk.forget_today();
    desk.pass();
    let id = desk.world.destination().id.clone();
    let of_the_dead: Heartbeat = serde_json::from_slice(&fs::read(&seen).unwrap()).unwrap();
    assert_eq!(of_the_dead.mounted[&id].uuid, UUID);
    assert!(Heartbeat::load(&places).unwrap().mounted.is_empty());

    let killed = || {
        fs::copy(&seen, places.heartbeat()).unwrap();
        FileSystem(desk.stick.clone())
            .mount(HashMap::new())
            .unwrap();
        look(&desk.stick).calls.clear();
    };
    killed();
    let (calls, told) = desk.pass();
    assert_eq!(calls, ["unmount quietly"], "nothing is due any more");
    assert_eq!(told, Vec::<String>::new());

    killed();
    desk.forget_today();
    let reading = Reading::start(&places, &id).unwrap();
    let (calls, told) = desk.pass();
    assert_eq!(calls, Vec::<String>::new(), "not under the window");
    assert_eq!(told[1], "Test disk: copied, do not take it away yet");
    assert_eq!(desk.left(), Left::Reading);
    drop(reading);
    let (calls, told) = desk.pass();
    assert_eq!(calls, ["unmount quietly"]);
    assert_eq!(told, ["You can take Test disk away"]);
}

/// Another program unmounted it, or nobody will.
fn put_away(stick: &Shared) {
    let mut stick = look(stick);
    if stick.is_mounted {
        fs::rename(&stick.point, &stick.away).unwrap();
        stick.is_mounted = false;
    }
    stick.calls.clear();
}

/// Puts the false service on the bus.
fn serve(stick: &Shared) -> zbus::Connection {
    let connection = async {
        zbus::connection::Builder::system()
            .serve_at(ROOT, Manager(stick.clone()))
            .serve_at(BLOCK, FileSystem(stick.clone()))
            .serve_at(OUTER, Encrypted(stick.clone()))
            .serve_at(DRIVE, Drive(stick.clone()))
            .name("org.freedesktop.UDisks2")
            .build()
            .await
    };
    iced::futures::executor::block_on(connection).unwrap()
}
