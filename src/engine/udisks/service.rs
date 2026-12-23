//! The calls to udisks on the system bus.

use super::{Disk, Mounted, Refusal};
use crate::engine::patience;
use crate::engine::restic::Cancel;
use crate::engine::volume::Volume;
use iced::futures::executor::block_on;
use std::collections::HashMap;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;
use zbus::fdo::ManagedObjects;
use zbus::names::OwnedInterfaceName;
use zbus::{Connection, Message, OwnedObjectPath, OwnedVariant, Variant};

const SERVICE: &str = "org.freedesktop.UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILE_SYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";

/// The disks that are plugged in and not mounted, but those the system keeps
/// for itself. None when nobody can tell.
pub fn not_mounted() -> Vec<Disk> {
    const PATIENCE: Duration = Duration::from_secs(5);
    let found = within(PATIENCE, || async {
        Ok(Objects::read().await?.not_mounted())
    });
    found.unwrap_or_else(|refusal| {
        tracing::info!("cannot list the disks: {refusal:?}");
        Vec::new()
    })
}

/// Mounts the file system of a destination, or finds where it is mounted.
/// `ask` lets the system open a window for a password.
pub fn mount(volume: &Volume, ask: bool) -> Result<Mounted, Refusal> {
    // Someone may be typing a password.
    let patience = Duration::from_secs(if ask { 180 } else { 60 });
    let volume = volume.clone();
    within(patience, move || async move {
        let objects = Objects::read().await?;
        let file_system = objects.file_system(&volume)?;
        if let Some(point) = points(&objects.0[&file_system]).into_iter().next() {
            return Ok(Mounted {
                point,
                by_us: false,
            });
        }
        let answer = call(&file_system, FILE_SYSTEM, "Mount", ask).await?;
        let point: String = answer.body().deserialize().map_err(Refusal::from)?;
        Ok(Mounted {
            point: point.into(),
            by_us: true,
        })
    })
}

/// Unmounts it. Everything written is on the disk when this returns.
pub fn unmount(volume: &Volume) -> Result<(), Refusal> {
    // What was just written may still be on its way to a slow stick.
    const PATIENCE: Duration = Duration::from_secs(300);
    // A program that looks at every new file may hold one for a moment.
    const TRIES: u32 = 5;
    let volume = volume.clone();
    within(PATIENCE, move || async move {
        for left in (0..TRIES).rev() {
            let objects = Objects::read().await?;
            let file_system = objects.file_system(&volume)?;
            if points(&objects.0[&file_system]).is_empty() {
                return Ok(());
            }
            match call(&file_system, FILE_SYSTEM, "Unmount", false).await {
                Err(Refusal::Busy) if left > 0 => thread::sleep(Duration::from_secs(1)),
                Err(refusal) => return Err(refusal),
                // It may be mounted in a second folder.
                Ok(_) => {}
            }
        }
        Err(Refusal::Busy)
    })
}

/// Locks the encrypted disk around a file system that is unmounted. While it is
/// open, the drive counts as in use. Nothing to do when there is none.
pub fn lock(volume: &Volume) -> Result<(), Refusal> {
    const PATIENCE: Duration = Duration::from_secs(30);
    let Some(container) = volume.container.clone() else {
        return Ok(());
    };
    within(PATIENCE, move || async move {
        let objects = Objects::read().await?;
        let has_number = |all: &HashMap<String, Properties>| {
            text(all, BLOCK, "IdUUID").is_some_and(|found| found == container)
        };
        let mut all = objects.0.iter();
        let found = all.find(|(_, all)| all.contains_key(ENCRYPTED) && has_number(all));
        let (path, _) = found.ok_or(Refusal::Absent)?;
        call(path, ENCRYPTED, "Lock", false).await.map(drop)
    })
}

/// Switches the drive off, if it can be. A disk that stays on can be taken away
/// all the same once it is unmounted.
pub fn power_off(volume: &Volume) -> Result<(), Refusal> {
    const PATIENCE: Duration = Duration::from_secs(30);
    let volume = volume.clone();
    within(PATIENCE, move || async move {
        let objects = Objects::read().await?;
        let Some(drive) = objects.drive(&volume) else {
            return Ok(());
        };
        call(&drive, DRIVE, "PowerOff", false).await.map(drop)
    })
}

/// Waits for an answer, and no longer than that: a pass holds the lock.
fn within<T, F>(patience: Duration, work: impl FnOnce() -> F + Send + 'static) -> Result<T, Refusal>
where
    T: Send + 'static,
    F: Future<Output = Result<T, Refusal>>,
{
    patience::within(patience, &Cancel::default(), move || block_on(work()))
        .unwrap_or(Err(Refusal::NoService))
}

async fn call(
    path: &OwnedObjectPath,
    interface: &str,
    method: &str,
    ask: bool,
) -> Result<Message, Refusal> {
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    if !ask {
        options.insert("auth.no_user_interaction", true.into());
    }
    let system = Connection::system().await?;
    let options = (options,);
    let answer = system.call_method(Some(SERVICE), path, Some(interface), method, &options);
    Ok(answer.await?)
}

impl From<zbus::Error> for Refusal {
    fn from(error: zbus::Error) -> Self {
        let name = match &error {
            zbus::Error::MethodError(name, ..) => name.as_str(),
            zbus::Error::FDO(_) | zbus::Error::InputOutput(_) | zbus::Error::Address(_) => {
                return Self::NoService;
            }
            _ => "",
        };
        match name.strip_prefix("org.freedesktop.UDisks2.Error.") {
            Some("NotAuthorized" | "NotAuthorizedCanObtain" | "NotAuthorizedDismissed") => {
                Self::NotAllowed
            }
            Some("DeviceBusy") => Self::Busy,
            _ => Self::Other(error.to_string()),
        }
    }
}

type Properties = HashMap<String, OwnedVariant>;

/// Everything udisks knows, read at once.
struct Objects(HashMap<OwnedObjectPath, HashMap<String, Properties>>);

impl Objects {
    async fn read() -> Result<Self, Refusal> {
        let system = Connection::system().await?;
        let manager = Some("org.freedesktop.DBus.ObjectManager");
        let path = "/org/freedesktop/UDisks2";
        let method = "GetManagedObjects";
        let answer = system.call_method(Some(SERVICE), path, manager, method, &());
        let answer = answer.await?;
        let objects: ManagedObjects = answer.body().deserialize()?;
        let by_name =
            |(name, properties): (OwnedInterfaceName, Properties)| (name.to_string(), properties);
        Ok(Self(
            objects
                .into_iter()
                .map(|(path, all)| (path, all.into_iter().map(by_name).collect()))
                .collect(),
        ))
    }

    /// The object of a file system, or why there is none.
    fn file_system(&self, volume: &Volume) -> Result<OwnedObjectPath, Refusal> {
        let has = |all: &HashMap<String, Properties>, uuid: &str| {
            text(all, BLOCK, "IdUUID").is_some_and(|found| found == uuid)
        };
        let found = self
            .0
            .iter()
            .find(|(_, all)| all.contains_key(FILE_SYSTEM) && has(all, &volume.uuid));
        if let Some((path, _)) = found {
            return Ok(path.clone());
        }
        let container = volume.container.as_ref();
        let is_locked = container.is_some_and(|uuid| self.0.values().any(|all| has(all, uuid)));
        Err(if is_locked {
            Refusal::Locked
        } else {
            Refusal::Absent
        })
    }

    /// The drive a volume is on, if it can be switched off. An encrypted one is
    /// on the drive of its container.
    fn drive(&self, volume: &Volume) -> Option<OwnedObjectPath> {
        let with = |uuid: &String| {
            let mut all = self.0.values();
            all.find(|all| text(all, BLOCK, "IdUUID").is_some_and(|found| found == *uuid))
        };
        let numbers = volume.container.iter().chain([&volume.uuid]);
        let block = numbers.into_iter().find_map(with)?;
        let drive: OwnedObjectPath = property(block, BLOCK, "Drive")?;
        let can = property(self.0.get(&drive)?, DRIVE, "CanPowerOff");
        can.unwrap_or(false).then_some(drive)
    }

    fn not_mounted(&self) -> Vec<Disk> {
        let mut disks: Vec<_> = self
            .0
            .values()
            .filter(|all| all.contains_key(FILE_SYSTEM) && points(all).is_empty())
            .filter(|all| !property(all, BLOCK, "HintIgnore").unwrap_or(false))
            .filter_map(|all| {
                Some(Disk {
                    uuid: text(all, BLOCK, "IdUUID").filter(|uuid| !uuid.is_empty())?,
                    label: text(all, BLOCK, "IdLabel").unwrap_or_default(),
                    kind: text(all, BLOCK, "IdType").unwrap_or_default(),
                    size: property(all, BLOCK, "Size").unwrap_or(0),
                    internal: property(all, BLOCK, "HintSystem").unwrap_or(false),
                })
            })
            // The partitions a system starts from, and the ones that repair it.
            .filter(|disk| disk.size >= SMALLEST)
            .collect();
        disks.sort_by(|a, b| (&a.label, &a.uuid).cmp(&(&b.label, &b.uuid)));
        disks.dedup_by(|a, b| a.uuid == b.uuid);
        disks
    }
}

/// Nobody keeps copies on less.
const SMALLEST: u64 = 2_000_000_000;

fn property<T: TryFrom<OwnedVariant>>(
    all: &HashMap<String, Properties>,
    interface: &str,
    name: &str,
) -> Option<T> {
    all.get(interface)?.get(name)?.clone().try_into().ok()
}

fn text(all: &HashMap<String, Properties>, interface: &str, name: &str) -> Option<String> {
    property(all, interface, name)
}

/// The folders a file system is mounted in, which D-Bus gives as bytes with a
/// zero at the end.
fn points(all: &HashMap<String, Properties>) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let points: Vec<Vec<u8>> = property(all, FILE_SYSTEM, "MountPoints").unwrap_or_default();
    points
        .into_iter()
        .map(|mut point| {
            point.retain(|byte| *byte != 0);
            std::ffi::OsString::from_vec(point).into()
        })
        .collect()
}
