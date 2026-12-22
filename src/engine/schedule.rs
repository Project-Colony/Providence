//! The systemd user timer that starts `providence run` every hour.
//!
//! Colony installs programs outside PATH and may move them, so the service
//! holds the full path of this program and [`Schedule::install`], called at
//! each launch, writes it again when it changed. Elsewhere than on Linux with
//! systemd there is no schedule, and [`Schedule::state`] says so.
//!
//! A second service starts the same pass when a removable disk is plugged in.
//! systemd sees the device of each file system, and starts what that device
//! wants. The timer finds what this one misses.

use super::failure::Failure;
use super::settings::{DiskKind, Settings};
use crate::NAME;
use colony_ui::paths::locate;
use serde::Serialize;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SERVICE: &str = "providence.service";
const TIMER: &str = "providence.timer";
const DISK_SERVICE: &str = "providence-disk.service";

const SERVICE_NAME: &str = "Providence, encrypted copies of personal files";

/// The wall clock, not a delay since the last run: a computer that slept or
/// was off runs the missed pass as soon as it is back (`Persistent`).
const TIMER_TEXT: &str = "\
[Unit]
Description=Start Providence every hour

[Timer]
OnCalendar=hourly
Persistent=true

[Install]
WantedBy=timers.target
";

/// The state of the timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimerState {
    Active,
    /// Installed, but stopped or disabled by hand.
    Stopped,
    /// Installed for another program file, or by another version.
    Outdated,
    Missing,
    /// This system has no systemd session: only "copy now" copies.
    Unsupported,
}

#[derive(Debug, Clone)]
pub struct Schedule {
    /// The folder of the user's own units.
    folder: PathBuf,
    /// The program the service starts.
    pub program: PathBuf,
    systemctl: PathBuf,
}

impl Schedule {
    /// The schedule of this user, for the program that is running.
    pub fn of_user() -> io::Result<Self> {
        // `<config>/Colony/Providence`, two folders below the config root.
        let config = locate::config_dir(NAME)?;
        let root = config.ancestors().nth(2).unwrap_or(&config);
        Ok(Self {
            folder: root.join("systemd").join("user"),
            program: own_program()?,
            systemctl: "systemctl".into(),
        })
    }

    /// Writes the units if they are missing or different, and starts the timer.
    /// Does nothing that shows when all is well already.
    pub fn install(&self, settings: &Settings) -> Result<(), Failure> {
        if self.state() != TimerState::Active {
            self.write()?;
        }
        self.follow_disks(settings)
    }

    /// Writes everything again and starts a pass now, for a timer that says it
    /// runs while nothing comes of it.
    pub fn repair(&self, settings: &Settings) -> Result<(), Failure> {
        self.write()?;
        self.follow_disks(settings)?;
        self.systemctl(&["restart", TIMER])?;
        self.systemctl(&["start", "--no-block", SERVICE])
    }

    fn write(&self) -> Result<(), Failure> {
        fs::create_dir_all(&self.folder)?;
        fs::write(self.folder.join(SERVICE), self.service_text(SERVICE_NAME)?)?;
        fs::write(self.folder.join(TIMER), TIMER_TEXT)?;
        self.systemctl(&["daemon-reload"])?;
        // `reenable` and not `enable`, which keeps links that lead elsewhere.
        self.systemctl(&["reenable", "--now", TIMER])
    }

    /// Makes the second service follow the removable disks.
    fn follow_disks(&self, settings: &Settings) -> Result<(), Failure> {
        let removable = settings
            .destinations
            .iter()
            .filter(|one| one.is_ready() && one.disk == DiskKind::Removable);
        let mut devices: Vec<_> = removable
            .filter_map(|one| Some(device_unit(&one.volume.as_ref()?.uuid)))
            .collect();
        devices.sort();
        devices.dedup();
        if devices.is_empty() {
            return self.forget_disks();
        }
        let text = format!(
            "{}\n[Install]\nWantedBy={}\n",
            self.service_text("Providence, a copy to a disk that was just plugged in")?,
            devices.join(" ")
        );
        let unit = self.folder.join(DISK_SERVICE);
        let is_known = fs::read_to_string(&unit).is_ok_and(|found| found == text);
        if is_known && self.systemctl(&["is-enabled", DISK_SERVICE]).is_ok() {
            return Ok(());
        }
        fs::write(unit, text)?;
        self.systemctl(&["daemon-reload"])?;
        // Not `--now`: the disks that are there are the work of the timer.
        self.systemctl(&["reenable", DISK_SERVICE])
    }

    fn forget_disks(&self) -> Result<(), Failure> {
        let unit = self.folder.join(DISK_SERVICE);
        if !unit.exists() {
            return Ok(());
        }
        self.systemctl(&["disable", DISK_SERVICE])?;
        super::files::remove(&unit)?;
        self.systemctl(&["daemon-reload"])
    }

    /// Stops the timer and removes the units. A pass under way goes on.
    pub fn remove(&self) -> Result<(), Failure> {
        if !self.has_systemd() {
            return Ok(());
        }
        self.forget_disks()?;
        if self.state() == TimerState::Missing {
            return Ok(());
        }
        self.systemctl(&["disable", "--now", TIMER])?;
        for unit in [TIMER, SERVICE] {
            super::files::remove(&self.folder.join(unit))?;
        }
        self.systemctl(&["daemon-reload"])
    }

    pub fn state(&self) -> TimerState {
        if !self.has_systemd() {
            return TimerState::Unsupported;
        }
        let holds = |unit: &str, text: &str| {
            fs::read_to_string(self.folder.join(unit)).map(|found| found == text)
        };
        let service = self.service_text(SERVICE_NAME).unwrap_or_default();
        // One that runs without being enabled is gone at the next login.
        let runs = || {
            ["is-active", "is-enabled"]
                .iter()
                .all(|question| self.systemctl(&[question, TIMER]).is_ok())
        };
        match (holds(SERVICE, &service), holds(TIMER, TIMER_TEXT)) {
            (Ok(true), Ok(true)) if runs() => TimerState::Active,
            (Ok(true), Ok(true)) => TimerState::Stopped,
            (Ok(_), Ok(_)) => TimerState::Outdated,
            _ => TimerState::Missing,
        }
    }

    /// Starts the service now, if it is installed. `false` when it is not.
    pub fn start_now(&self) -> bool {
        matches!(self.state(), TimerState::Active | TimerState::Stopped)
            && self.systemctl(&["start", "--no-block", SERVICE]).is_ok()
    }

    fn has_systemd(&self) -> bool {
        cfg!(target_os = "linux") && self.systemctl(&["show", "--property=Version"]).is_ok()
    }

    fn systemctl(&self, arguments: &[&str]) -> Result<(), Failure> {
        let output = Command::new(&self.systemctl)
            .arg("--user")
            .args(arguments)
            .stdin(Stdio::null())
            .output()?;
        if output.status.success() {
            return Ok(());
        }
        Err(Failure::File {
            detail: format!(
                "systemctl --user {}: {}",
                arguments.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        })
    }

    fn service_text(&self, description: &str) -> io::Result<String> {
        Ok(format!(
            "\
[Unit]
Description={description}

[Service]
Type=oneshot
ExecStart={} run
Nice=10
IOSchedulingClass=best-effort
IOSchedulingPriority=7
",
            quote(&self.program)?
        ))
    }
}

/// The unit systemd gives to the file system with this number, once it is
/// plugged in. The same as `systemd-escape --path --suffix=device`.
fn device_unit(uuid: &str) -> String {
    let mut name = String::from("dev-disk-by\\x2duuid-");
    for byte in uuid.bytes() {
        if byte.is_ascii_alphanumeric() || b":_.".contains(&byte) {
            name.push(char::from(byte));
        } else {
            name.push_str(&format!("\\x{byte:02x}"));
        }
    }
    name + ".device"
}

/// Quotes a path for ExecStart. `%` starts a specifier there; `$` is safe, as
/// systemd expands no variable in the name of the program. It refuses the
/// characters below whatever the quoting.
fn quote(program: &Path) -> io::Result<String> {
    program
        .to_str()
        .filter(|text| !text.contains(['\'', '"', '\\', '*', '?', '[', '\n']))
        .map(|text| format!("\"{}\"", text.replace('%', "%%")))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "systemd cannot start a program with such a path: {}",
                    program.display()
                ),
            )
        })
}

/// The file of the running program. Linux adds " (deleted)" once an update
/// replaced it; the new version is then at the same place.
fn own_program() -> io::Result<PathBuf> {
    let program = env::current_exe()?;
    if !program.exists()
        && let Some(replaced) = program
            .to_str()
            .and_then(|text| text.strip_suffix(" (deleted)"))
    {
        return Ok(replaced.into());
    }
    Ok(program)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::engine::setup;
    use crate::engine::volume::Volume;
    use std::os::unix::fs::PermissionsExt;

    /// A systemctl that writes down its arguments. The timer is active, or
    /// enabled, while the file of that name exists.
    fn schedule(root: &Path) -> Schedule {
        let systemctl = root.join("systemctl");
        let text = format!(
            "#!/bin/sh\ncd '{}'\necho \"$*\" >> calls\ncase \"$2\" in\n\
             is-active) [ -e active ];;\nis-enabled) [ -e enabled ];;\n\
             reenable) case \"$*\" in *timer) touch active enabled;; esac;;\n\
             disable) case \"$*\" in *timer) rm -f active enabled;; esac;;\nesac\n",
            root.display()
        );
        fs::write(&systemctl, text).unwrap();
        fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755)).unwrap();
        Schedule {
            folder: root.join("units"),
            program: "/opt/My $Apps/100%/providence".into(),
            systemctl,
        }
    }

    #[test]
    fn units_are_written_repaired_and_removed() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let mut schedule = schedule(root);
        let service = || fs::read_to_string(root.join("units").join(SERVICE)).unwrap();
        let calls = || fs::read_to_string(root.join("calls")).unwrap();

        assert_eq!(schedule.state(), TimerState::Missing);
        assert!(!schedule.start_now());
        let settings = Settings::default();
        schedule.install(&settings).unwrap();
        assert_eq!(schedule.state(), TimerState::Active);
        assert!(service().contains("ExecStart=\"/opt/My $Apps/100%%/providence\" run\n"));
        assert!(calls().contains("--user daemon-reload\n--user reenable --now providence.timer\n"));

        // Installed again at each launch, it leaves a healthy timer alone.
        fs::remove_file(root.join("calls")).unwrap();
        schedule.install(&settings).unwrap();
        assert!(!calls().contains("reenable"));

        for file in ["active", "enabled"] {
            fs::remove_file(root.join(file)).unwrap();
            assert_eq!(schedule.state(), TimerState::Stopped, "not {file}");
            schedule.install(&settings).unwrap();
            assert_eq!(schedule.state(), TimerState::Active);
        }

        // The program moved.
        schedule.program = "/home/ada/providence".into();
        assert_eq!(schedule.state(), TimerState::Outdated);
        schedule.install(&settings).unwrap();
        assert!(service().contains("ExecStart=\"/home/ada/providence\" run\n"));
        assert!(schedule.start_now());
        assert!(calls().ends_with("--user start --no-block providence.service\n"));

        // Active, and silent all the same: the user asks for more than a look.
        fs::remove_file(root.join("calls")).unwrap();
        schedule.repair(&settings).unwrap();
        assert!(calls().contains("reenable --now providence.timer\n--user restart providence.timer\n--user start --no-block providence.service\n"));

        schedule.remove().unwrap();
        assert_eq!(schedule.state(), TimerState::Missing);
        assert_eq!(fs::read_dir(root.join("units")).unwrap().count(), 0);
        schedule.remove().unwrap();
    }

    #[test]
    fn a_disk_that_is_plugged_in_starts_a_pass() {
        let root = tempfile::tempdir().unwrap();
        let schedule = schedule(root.path());
        let unit = root.path().join("units").join(DISK_SERVICE);
        let calls = || fs::read_to_string(root.path().join("calls")).unwrap();
        let disk = |uuid: &str, kind| {
            let mut one = setup::destination("d".into(), "/mnt/d".into(), kind).unwrap();
            one.repository = Some("r".into());
            one.sheet_confirmed = true;
            one.volume = Some(Volume {
                uuid: uuid.into(),
                container: None,
                inside: PathBuf::new(),
            });
            one
        };
        let mut settings = Settings {
            destinations: vec![disk("fixed", DiskKind::AlwaysPlugged)],
            ..Settings::default()
        };
        schedule.install(&settings).unwrap();
        assert!(!unit.exists(), "the timer is enough for this one");

        settings
            .destinations
            .push(disk("AB12-CD34", DiskKind::Removable));
        schedule.install(&settings).unwrap();
        let text = fs::read_to_string(&unit).unwrap();
        assert!(text.contains("ExecStart=\"/opt/My $Apps/100%%/providence\" run\n"));
        let wanted = "WantedBy=dev-disk-by\\x2duuid-AB12\\x2dCD34.device\n";
        assert!(text.ends_with(wanted), "{text}");
        assert!(calls().ends_with("reenable providence-disk.service\n"));

        fs::remove_file(root.path().join("calls")).unwrap();
        fs::write(root.path().join("enabled"), "").unwrap();
        schedule.install(&settings).unwrap();
        assert!(!calls().contains("reenable"), "nothing changed");

        settings.destinations.truncate(1);
        schedule.install(&settings).unwrap();
        assert!(!unit.exists());
        settings
            .destinations
            .push(disk("AB12-CD34", DiskKind::Removable));
        schedule.install(&settings).unwrap();
        schedule.remove().unwrap();
        assert_eq!(fs::read_dir(root.path().join("units")).unwrap().count(), 0);
    }

    /// What `systemd-escape --path --suffix=device` answers.
    #[test]
    fn the_unit_of_a_device_is_escaped_like_systemd_does() {
        for (uuid, unit) in [
            (
                "1c2f7e5a-1111-2222",
                r"dev-disk-by\x2duuid-1c2f7e5a\x2d1111\x2d2222.device",
            ),
            (r"A\x20B", r"dev-disk-by\x2duuid-A\x5cx20B.device"),
            ("é%1", r"dev-disk-by\x2duuid-\xc3\xa9\x251.device"),
        ] {
            assert_eq!(device_unit(uuid), unit);
        }
    }

    #[test]
    fn a_path_systemd_refuses_is_an_error_and_not_a_dead_timer() {
        let root = tempfile::tempdir().unwrap();
        let schedule = Schedule {
            program: "/home/ada/it's here/providence".into(),
            ..schedule(root.path())
        };
        assert!(schedule.install(&Settings::default()).is_err());
        assert_ne!(schedule.state(), TimerState::Active);
    }

    #[test]
    fn without_systemd_nothing_is_written() {
        let root = tempfile::tempdir().unwrap();
        let schedule = Schedule {
            systemctl: root.path().join("no-systemctl"),
            ..schedule(root.path())
        };

        assert_eq!(schedule.state(), TimerState::Unsupported);
        assert!(!schedule.start_now());
        schedule.remove().unwrap();
    }
}
