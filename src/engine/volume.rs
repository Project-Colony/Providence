//! The file system behind a destination: how to know it again when it is plugged
//! in, whatever the folder it is mounted in, and whether it is mounted at all.

use super::disk::Mount;
use super::repository;
use super::settings::{Destination, Settings};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// The file system a destination is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
    /// Its number, as the system writes it in `/dev/disk/by-uuid`.
    pub uuid: String,
    /// The number of the encrypted disk around it, which is all there is to see
    /// while that one is locked.
    #[serde(default)]
    pub container: Option<String>,
    /// The folder of the copies, from where the file system is mounted.
    pub inside: PathBuf,
}

/// Where the file system of a destination stands, while its copies are out of
/// reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Mounted, and the copies are not in it.
    Mounted,
    /// Plugged in, and not mounted.
    Plugged,
    /// Plugged in, encrypted, and nobody gave its password yet.
    Locked,
    Away,
}

/// Where the system describes its disks. The tests have their own.
#[derive(Debug, Clone)]
pub struct Devices {
    by_uuid: PathBuf,
    blocks: PathBuf,
    mounts: PathBuf,
}

impl Default for Devices {
    fn default() -> Self {
        Self {
            by_uuid: "/dev/disk/by-uuid".into(),
            blocks: "/sys/class/block".into(),
            mounts: "/proc/self/mountinfo".into(),
        }
    }
}

impl Volume {
    /// Is it the same file system? The folder may be another one.
    pub fn is_same(&self, other: &Self) -> bool {
        self.uuid == other.uuid && self.container == other.container
    }
}

impl Devices {
    /// The file system `folder` is on. `None` for a network folder, one in
    /// memory, and on the systems that describe their disks another way.
    pub fn volume_of(&self, folder: &Path) -> Option<Volume> {
        let folder = folder.canonicalize().ok()?;
        let mounts = self.mounted();
        let mount = Mount::around(&mounts, &folder)?;
        let device = Path::new(&mount.source).canonicalize().ok()?;
        Some(Volume {
            uuid: self.uuid_of(&device)?,
            container: self
                .device_under(&device)
                .and_then(|one| self.uuid_of(&one)),
            inside: folder.strip_prefix(&mount.point).ok()?.to_path_buf(),
        })
    }

    /// Where a volume is, for a destination whose folder does not answer.
    pub fn standing(&self, volume: &Volume) -> Standing {
        if !self.points(volume).is_empty() {
            Standing::Mounted
        } else if self.device(&volume.uuid).is_some() {
            Standing::Plugged
        } else if volume
            .container
            .as_ref()
            .is_some_and(|one| self.device(one).is_some())
        {
            Standing::Locked
        } else {
            Standing::Away
        }
    }

    /// A disk is not always mounted in the same folder: `Blue`, then `Blue1`.
    /// Leads each destination to where its copies are now.
    pub fn follow(&self, settings: &mut Settings) {
        for one in &mut settings.destinations {
            if let Some(path) = self.elsewhere(one) {
                tracing::info!("{} is now at {}", one.name, path.display());
                one.address = path.into();
            }
        }
    }

    /// The folder of the copies when it is no longer where it was.
    fn elsewhere(&self, destination: &Destination) -> Option<PathBuf> {
        let volume = destination.volume.as_ref()?;
        if destination.address.is_there() {
            return None;
        }
        self.points(volume)
            .into_iter()
            .map(|point| volume.at(&point))
            .find(|path| repository::is_present(path))
    }

    /// The folders a volume is mounted in.
    fn points(&self, volume: &Volume) -> Vec<PathBuf> {
        let Some(device) = self.device(&volume.uuid) else {
            return Vec::new();
        };
        let is_it = |mount: &Mount| {
            let source = Path::new(&mount.source).canonicalize();
            source.is_ok_and(|source| source == device)
        };
        let mounts = self.mounted().into_iter().filter(is_it);
        mounts.map(|mount| mount.point).collect()
    }

    fn mounted(&self) -> Vec<Mount> {
        Mount::parse(&fs::read_to_string(&self.mounts).unwrap_or_default())
    }

    fn device(&self, uuid: &str) -> Option<PathBuf> {
        self.by_uuid.join(uuid).canonicalize().ok()
    }

    fn uuid_of(&self, device: &Path) -> Option<String> {
        let links = fs::read_dir(&self.by_uuid).ok()?.flatten();
        links
            .filter(|link| link.path().canonicalize().is_ok_and(|one| one == device))
            .find_map(|link| link.file_name().into_string().ok())
    }

    /// The disk an encrypted or logical volume is on.
    fn device_under(&self, device: &Path) -> Option<PathBuf> {
        let below = self.blocks.join(device.file_name()?).join("slaves");
        let name = fs::read_dir(below).ok()?.flatten().next()?.file_name();
        Some(device.with_file_name(name))
    }
}

impl Volume {
    /// The folder of the copies once the file system is mounted at `point`.
    pub fn at(&self, point: &Path) -> PathBuf {
        // Joining nothing would add a slash at the end.
        if self.inside.as_os_str().is_empty() {
            return point.to_path_buf();
        }
        point.join(&self.inside)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::engine::settings::DiskKind;
    use crate::engine::setup;
    use std::os::unix::fs::symlink;

    /// A computer with an internal disk, a stick and an encrypted disk.
    struct Computer {
        root: tempfile::TempDir,
        devices: Devices,
    }

    impl Computer {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let at = root.path().canonicalize().unwrap();
            for folder in ["dev/by-uuid", "dev/mapper", "sys/dm-0/slaves/sdc1", "media"] {
                fs::create_dir_all(at.join(folder)).unwrap();
            }
            let computer = Self {
                devices: Devices {
                    by_uuid: at.join("dev/by-uuid"),
                    blocks: at.join("sys"),
                    mounts: at.join("mountinfo"),
                },
                root,
            };
            computer.plug("sdb1", "AB12-CD34");
            computer.mount(&[]);
            computer
        }

        fn path(&self, path: &str) -> PathBuf {
            self.root.path().canonicalize().unwrap().join(path)
        }

        fn plug(&self, device: &str, uuid: &str) {
            fs::write(self.path("dev").join(device), "").unwrap();
            symlink(
                self.path("dev").join(device),
                self.devices.by_uuid.join(uuid),
            )
            .unwrap();
        }

        fn mount(&self, mounts: &[(&str, &str)]) {
            let lines = mounts.iter().map(|(device, point)| {
                let (device, point) = (self.path(device), self.path(point));
                fs::create_dir_all(&point).unwrap();
                let point = point.display().to_string().replace(' ', "\\040");
                format!("31 22 8:1 / {point} rw - ext4 {} rw\n", device.display())
            });
            fs::write(&self.devices.mounts, lines.collect::<String>()).unwrap();
        }

        fn copies_at(&self, folder: &str) -> PathBuf {
            let folder = self.path(folder);
            fs::create_dir_all(folder.join("keys")).unwrap();
            fs::write(folder.join("config"), "x").unwrap();
            folder
        }
    }

    #[test]
    fn a_disk_is_known_again_in_another_folder() {
        let computer = Computer::new();
        let devices = &computer.devices;
        computer.mount(&[("dev/sdb1", "media/Blue disk")]);
        let copies = computer.copies_at("media/Blue disk/Providence");
        let volume = devices.volume_of(&copies).unwrap();
        assert_eq!(
            volume,
            Volume {
                uuid: "AB12-CD34".into(),
                container: None,
                inside: "Providence".into(),
            }
        );
        let of_disk = devices.volume_of(copies.parent().unwrap()).unwrap();
        assert_eq!(of_disk.at(Path::new("/x")).as_os_str(), "/x");
        assert_eq!(devices.standing(&volume), Standing::Mounted);

        let mut one =
            setup::destination("Blue".into(), copies.clone(), DiskKind::Removable).unwrap();
        one.volume = Some(volume.clone());
        let mut settings = Settings {
            destinations: vec![one],
            ..Settings::default()
        };
        devices.follow(&mut settings);
        assert_eq!(
            settings.destinations[0].address,
            copies.clone().into(),
            "nothing moved"
        );

        // Taken away, and back under another name.
        fs::remove_dir_all(copies.parent().unwrap()).unwrap();
        computer.mount(&[]);
        assert_eq!(devices.standing(&volume), Standing::Plugged);
        devices.follow(&mut settings);
        assert_eq!(settings.destinations[0].address, copies.clone().into());
        computer.mount(&[("dev/sdb1", "media/Blue disk1")]);
        devices.follow(&mut settings);
        assert_eq!(
            settings.destinations[0].address,
            copies.clone().into(),
            "no copies there"
        );
        let moved = computer.copies_at("media/Blue disk1/Providence");
        devices.follow(&mut settings);
        assert_eq!(settings.destinations[0].address, moved.clone().into());

        computer.mount(&[]);
        fs::remove_file(devices.by_uuid.join("AB12-CD34")).unwrap();
        assert_eq!(devices.standing(&volume), Standing::Away);
    }

    #[test]
    fn a_locked_disk_is_there_and_closed() {
        let computer = Computer::new();
        let devices = &computer.devices;
        computer.plug("sdc1", "outer");
        computer.plug("dm-0", "inner");
        symlink(
            computer.path("dev/dm-0"),
            computer.path("dev/mapper/luks-outer"),
        )
        .unwrap();
        computer.mount(&[("dev/mapper/luks-outer", "media/Vault")]);
        let volume = devices.volume_of(&computer.path("media/Vault")).unwrap();
        assert_eq!(volume.uuid, "inner");
        assert_eq!(volume.container.as_deref(), Some("outer"));

        computer.mount(&[]);
        assert_eq!(devices.standing(&volume), Standing::Plugged);
        fs::remove_file(devices.by_uuid.join("inner")).unwrap();
        assert_eq!(devices.standing(&volume), Standing::Locked);
        assert_eq!(devices.volume_of(&computer.path("media")), None);
    }
}
