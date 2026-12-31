//! What Providence knows about the disk behind a folder.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The physical disk a folder is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    /// The name the system gives it, such as `nvme0n1`.
    pub name: String,
    /// Plugged through USB, or a card in a reader.
    pub removable: bool,
}

/// The size of a disk and what is left of it for this user, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

impl Space {
    /// What a copy leaves free: 2 GB or 2 percent, the larger one. A disk that
    /// is full to the last byte cannot even be cleaned, since restic writes
    /// before it removes. A small stick would be all reserve, so it is a tenth
    /// of the disk there.
    pub fn reserve(&self) -> u64 {
        const LEAST: u64 = 2_000_000_000;
        (self.total / 50).max(LEAST.min(self.total / 10))
    }

    /// The room for more copies.
    pub fn usable(&self) -> u64 {
        self.free.saturating_sub(self.reserve())
    }
}

/// The space on the disk of `folder`.
#[cfg(unix)]
pub fn space(folder: &Path) -> Option<Space> {
    let stats = rustix::fs::statvfs(folder).ok()?;
    Some(Space {
        free: stats.f_bavail.saturating_mul(stats.f_frsize),
        total: stats.f_blocks.saturating_mul(stats.f_frsize),
    })
}

/// Not known here; a disk that fills up is reported when it does.
#[cfg(not(unix))]
pub fn space(_folder: &Path) -> Option<Space> {
    None
}

/// The space left for this user on the disk of `folder`, in bytes.
pub fn free_space(folder: &Path) -> Option<u64> {
    space(folder).map(|space| space.free)
}

/// The disks mounted next to the system: where a session, a file manager or
/// `fstab` put the others.
#[cfg(target_os = "linux")]
pub fn mounted() -> Vec<PathBuf> {
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    others(&mounts)
}

#[cfg(target_os = "macos")]
pub fn mounted() -> Vec<PathBuf> {
    std::fs::read_dir("/Volumes")
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        // The disk of the system is there too, as a link.
        .filter(|path| !path.is_symlink())
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn mounted() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn others(mountinfo: &str) -> Vec<PathBuf> {
    let is_other = |mount: &Mount| {
        mount.source.starts_with("/dev/")
            && ["/mnt/", "/media/", "/run/media/"]
                .iter()
                .any(|root| mount.point.starts_with(root))
    };
    let mounts = Mount::parse(mountinfo).into_iter().filter(is_other);
    let mut points: Vec<PathBuf> = mounts.map(|mount| mount.point).collect();
    points.sort();
    points.dedup();
    points
}

/// Something mounted, from a line of `mountinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub point: PathBuf,
    /// The device, or whatever the file system calls itself.
    pub source: String,
}

impl Mount {
    /// Reads the text of `mountinfo`.
    pub fn parse(mountinfo: &str) -> Vec<Self> {
        let line = |line: &str| {
            let (left, right) = line.split_once(" - ")?;
            Some(Self {
                point: unescape(left.split(' ').nth(4)?).into(),
                source: unescape(right.split(' ').nth(1)?),
            })
        };
        mountinfo.lines().filter_map(line).collect()
    }

    /// The one that holds `folder`. The device number of a btrfs folder belongs
    /// to no disk, so the name of the device is the only way to its disk.
    pub fn around<'a>(mounts: &'a [Self], folder: &Path) -> Option<&'a Self> {
        mounts
            .iter()
            .filter(|mount| folder.starts_with(&mount.point))
            // The last of two mounts on the same point covers the first.
            .max_by_key(|mount| mount.point.components().count())
    }
}

/// `mountinfo` writes a space as `\040`.
fn unescape(text: &str) -> String {
    [
        ("\\040", " "),
        ("\\011", "\t"),
        ("\\012", "\n"),
        ("\\134", "\\"),
    ]
    .iter()
    .fold(text.to_string(), |text, (code, character)| {
        text.replace(code, character)
    })
}

/// The folders where something is mounted. Walking through one of them would
/// leave the disk of the folder around it.
#[cfg(target_os = "linux")]
pub fn mount_points() -> std::collections::HashSet<PathBuf> {
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let mounts = Mount::parse(&mounts).into_iter();
    mounts.map(|mount| mount.point).collect()
}

#[cfg(not(target_os = "linux"))]
pub fn mount_points() -> std::collections::HashSet<PathBuf> {
    std::collections::HashSet::new()
}

/// Finds the disk of `folder`. `None` for a network folder, a file system in
/// memory, or a system other than Linux: the user then says which kind it is.
#[cfg(target_os = "linux")]
pub fn of(folder: &Path) -> Option<Disk> {
    let folder = folder.canonicalize().ok()?;
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let mounts = Mount::parse(&mounts);
    let device = Path::new(&Mount::around(&mounts, &folder)?.source)
        .canonicalize()
        .ok()?;
    disk_of_device(&Path::new("/sys/class/block").join(device.file_name()?))
}

/// The disk that holds a block device, given its folder in `/sys/class/block`.
#[cfg(target_os = "linux")]
fn disk_of_device(block: &Path) -> Option<Disk> {
    let mut block = block.canonicalize().ok()?;
    // An encrypted or logical volume sits on another device.
    while let Some(under) = std::fs::read_dir(block.join("slaves"))
        .ok()
        .and_then(|mut slaves| slaves.next()?.ok())
    {
        block = under.path().canonicalize().ok()?;
    }
    // A partition is a folder inside its disk.
    if block.join("partition").exists() {
        block.pop();
    }

    let marked = std::fs::read_to_string(block.join("removable"));
    let through_usb = block
        .components()
        .any(|part| part.as_os_str().to_string_lossy().starts_with("usb"));
    Some(Disk {
        name: block.file_name()?.to_string_lossy().into_owned(),
        removable: through_usb || marked.is_ok_and(|text| text.trim() == "1"),
    })
}

#[cfg(not(target_os = "linux"))]
pub fn of(_folder: &Path) -> Option<Disk> {
    None
}

/// Would these two folders be lost with the same disk? Where the system does not name its
/// disks, being on the same volume is enough to say so.
pub fn is_shared(one: &Path, other: &Path) -> bool {
    match (of(one), of(other)) {
        (Some(one), Some(other)) => one.name == other.name,
        _ => volume(one).is_some_and(|one| volume(other) == Some(one)),
    }
}

#[cfg(unix)]
fn volume(folder: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(folder.metadata().ok()?.dev())
}

/// The start of the real address, such as `\\?\C:`.
#[cfg(not(unix))]
fn volume(folder: &Path) -> Option<std::ffi::OsString> {
    let folder = folder.canonicalize().ok()?;
    let start = folder.components().next()?;
    Some(start.as_os_str().to_ascii_uppercase())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn the_closest_mount_gives_the_device() {
        let mounts = "\
22 1 0:20 /@ / rw,relatime shared:1 - btrfs /dev/nvme0n1p2 rw,subvol=/@
30 22 0:21 /@home /home rw,relatime shared:2 - btrfs /dev/nvme0n1p2 rw
31 22 8:1 / /run/media/ada/My\\040Disk rw,nosuid - ext4 /dev/sdb1 rw
32 22 0:40 / /tmp rw - tmpfs tmpfs rw
";
        let mounts = Mount::parse(mounts);
        let source = |folder: &str| {
            let mount = Mount::around(&mounts, Path::new(folder)).unwrap();
            mount.source.as_str()
        };

        assert_eq!(source("/home/ada"), "/dev/nvme0n1p2");
        assert_eq!(source("/run/media/ada/My Disk/copies"), "/dev/sdb1");
        assert_eq!(source("/run/media/ada/My Disk2"), "/dev/nvme0n1p2");
        assert_eq!(source("/tmp/x"), "tmpfs");
    }

    #[test]
    fn only_the_other_disks_are_offered() {
        let mounts = "\
22 1 0:20 /@ / rw shared:1 - btrfs /dev/nvme0n1p2 rw
23 22 0:20 /@home /home rw shared:1 - btrfs /dev/nvme0n1p2 rw
31 22 8:1 / /run/media/ada/My\\040Disk rw - ext4 /dev/sdb1 rw
32 22 8:2 / /mnt/Games rw - btrfs /dev/nvme1n1p1 rw
33 22 8:2 / /mnt/Games rw - btrfs /dev/nvme1n1p1 rw
34 22 0:50 / /mnt/nas rw - cifs //nas/share rw
35 22 0:40 / /tmp rw - tmpfs tmpfs rw
";
        let found = others(mounts);
        assert_eq!(
            found,
            [Path::new("/mnt/Games"), Path::new("/run/media/ada/My Disk")]
        );
    }

    #[test]
    fn partitions_and_encrypted_volumes_lead_to_their_disk() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let nvme = root.join("devices/pci0/nvme/nvme0n1");
        let usb = root.join("devices/pci0/usb2/2-1/block/sdb");
        for (disk, partition) in [(&nvme, "nvme0n1p2"), (&usb, "sdb1")] {
            fs::create_dir_all(disk.join(partition)).unwrap();
            fs::write(disk.join("removable"), "0\n").unwrap();
            fs::write(disk.join(partition).join("partition"), "1\n").unwrap();
        }
        let volume = root.join("devices/virtual/block/dm-0");
        fs::create_dir_all(volume.join("slaves")).unwrap();
        symlink(nvme.join("nvme0n1p2"), volume.join("slaves/nvme0n1p2")).unwrap();

        let internal = Disk {
            name: "nvme0n1".into(),
            removable: false,
        };
        assert_eq!(
            disk_of_device(&nvme.join("nvme0n1p2")),
            Some(internal.clone())
        );
        assert_eq!(disk_of_device(&volume), Some(internal));
        let external = Disk {
            name: "sdb".into(),
            removable: true,
        };
        assert_eq!(disk_of_device(&usb.join("sdb1")), Some(external));
        assert_eq!(disk_of_device(&root.join("none")), None);
    }

    #[test]
    fn the_reserve_follows_the_size_of_the_disk() {
        let reserve = |total| Space { free: total, total }.reserve();
        assert_eq!(reserve(2_000_000_000_000), 40_000_000_000);
        assert_eq!(reserve(50_000_000_000), 2_000_000_000);
        assert_eq!(reserve(8_000_000_000), 800_000_000);
        let nearly_full = Space {
            free: 1_000,
            total: 50_000_000_000,
        };
        assert_eq!(nearly_full.usable(), 0);
    }

    #[test]
    fn free_space_is_known() {
        assert!(free_space(Path::new("/")).is_some());
        assert_eq!(free_space(Path::new("/no/such/folder")), None);
    }
}
