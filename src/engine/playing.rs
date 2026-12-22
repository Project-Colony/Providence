//! Is a game running? An automatic copy reads whole folders, which a game feels.

#[cfg(target_os = "linux")]
use std::{fs, path::Path};

/// Looks at the processes of this user. A game without a copy for a day is worse
/// than one that stutters, so no answer means no game.
#[cfg(target_os = "linux")]
pub fn is_playing() -> bool {
    any_game(Path::new("/proc"), rustix::process::getuid().as_raw())
}

/// Nothing is copied on a schedule elsewhere, so nothing has to wait.
#[cfg(not(target_os = "linux"))]
pub fn is_playing() -> bool {
    false
}

/// Steam starts each game through a program that gets its number. Every Windows
/// game has a `wineserver`, whoever started it.
#[cfg(target_os = "linux")]
fn any_game(processes: &Path, user: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let entries = fs::read_dir(processes).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_name().to_string_lossy().parse::<u32>().is_ok())
        .filter(|entry| entry.metadata().is_ok_and(|found| found.uid() == user))
        .filter_map(|entry| fs::read(entry.path().join("cmdline")).ok())
        .any(|line| is_game(&line))
}

/// Reads a command line as the system keeps it, a zero after each argument.
#[cfg(target_os = "linux")]
fn is_game(line: &[u8]) -> bool {
    let mut arguments = line.split(|byte| *byte == 0);
    let program = arguments.next().unwrap_or_default();
    let name = program.rsplit(|byte| *byte == b'/').next();
    if matches!(name, Some(b"wineserver" | b"wineserver64")) {
        return true;
    }
    let mut follows = false;
    arguments.any(|argument| {
        let found = follows && argument.starts_with(b"AppId=");
        follows = argument == b"SteamLaunch";
        found
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn games_are_known_by_what_started_them() {
        for line in [
            "/home/ada/.local/share/Steam/ubuntu12_32/reaper\0SteamLaunch\0AppId=70\0--\0game\0",
            "/opt/proton/files/bin/wineserver\0",
            "wineserver64\0-w\0",
        ] {
            assert!(is_game(line.as_bytes()), "{line:?}");
        }
        for line in [
            "",
            "/usr/lib/steam/steam\0-silent\0",
            "vim\0wineserver\0",
            "grep\0AppId=70\0SteamLaunch\0",
            "/usr/bin/wineserver-doc\0",
        ] {
            assert!(!is_game(line.as_bytes()), "{line:?}");
        }
    }

    #[test]
    fn only_the_processes_of_this_user_count() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let user = root.metadata().unwrap().uid();
        let process = |name: &str, line: &str| {
            fs::create_dir(root.join(name)).unwrap();
            fs::write(root.join(name).join("cmdline"), line).unwrap();
        };
        process("12", "bash\0");
        process("self", "wineserver\0");
        // Gone between the list and the look.
        fs::create_dir(root.join("13")).unwrap();
        assert!(!any_game(root, user));
        process("14", "wineserver\0");
        assert!(any_game(root, user));
        assert!(!any_game(root, user + 1));
        assert!(!any_game(&root.join("none"), user));
    }
}
