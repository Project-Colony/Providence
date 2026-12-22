//! The systemd user timer that starts `providence run` every hour.
//!
//! Colony installs programs outside PATH and may move them, so the service
//! holds the full path of this program and [`Schedule::install`], called at
//! each launch, writes it again when it changed. Elsewhere than on Linux with
//! systemd there is no schedule, and [`Schedule::state`] says so.

use super::failure::Failure;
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

    /// Writes the two units if they are missing or different, and starts the
    /// timer. Does nothing that shows when all is well already.
    pub fn install(&self) -> Result<(), Failure> {
        if self.state() == TimerState::Active {
            return Ok(());
        }
        self.write()
    }

    /// Writes everything again and starts a pass now, for a timer that says it
    /// runs while nothing comes of it.
    pub fn repair(&self) -> Result<(), Failure> {
        self.write()?;
        self.systemctl(&["restart", TIMER])?;
        self.systemctl(&["start", "--no-block", SERVICE])
    }

    fn write(&self) -> Result<(), Failure> {
        fs::create_dir_all(&self.folder)?;
        fs::write(self.folder.join(SERVICE), self.service_text()?)?;
        fs::write(self.folder.join(TIMER), TIMER_TEXT)?;
        self.systemctl(&["daemon-reload"])?;
        // `reenable` and not `enable`, which keeps links that lead elsewhere.
        self.systemctl(&["reenable", "--now", TIMER])
    }

    /// Stops the timer and removes the units. A pass under way goes on.
    pub fn remove(&self) -> Result<(), Failure> {
        if !self.has_systemd() || self.state() == TimerState::Missing {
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
        let service = self.service_text().unwrap_or_default();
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

    fn service_text(&self) -> io::Result<String> {
        Ok(format!(
            "\
[Unit]
Description=Providence, encrypted copies of personal files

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
    use std::os::unix::fs::PermissionsExt;

    /// A systemctl that writes down its arguments. The timer is active, or
    /// enabled, while the file of that name exists.
    fn schedule(root: &Path) -> Schedule {
        let systemctl = root.join("systemctl");
        let text = format!(
            "#!/bin/sh\ncd '{}'\necho \"$*\" >> calls\ncase \"$2\" in\n\
             is-active) [ -e active ];;\nis-enabled) [ -e enabled ];;\n\
             reenable) touch active enabled;;\ndisable) rm -f active enabled;;\nesac\n",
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
        schedule.install().unwrap();
        assert_eq!(schedule.state(), TimerState::Active);
        assert!(service().contains("ExecStart=\"/opt/My $Apps/100%%/providence\" run\n"));
        assert!(calls().contains("--user daemon-reload\n--user reenable --now providence.timer\n"));

        // Installed again at each launch, it leaves a healthy timer alone.
        fs::remove_file(root.join("calls")).unwrap();
        schedule.install().unwrap();
        assert!(!calls().contains("reenable"));

        for file in ["active", "enabled"] {
            fs::remove_file(root.join(file)).unwrap();
            assert_eq!(schedule.state(), TimerState::Stopped, "not {file}");
            schedule.install().unwrap();
            assert_eq!(schedule.state(), TimerState::Active);
        }

        // The program moved.
        schedule.program = "/home/lin/providence".into();
        assert_eq!(schedule.state(), TimerState::Outdated);
        schedule.install().unwrap();
        assert!(service().contains("ExecStart=\"/home/lin/providence\" run\n"));
        assert!(schedule.start_now());
        assert!(calls().ends_with("--user start --no-block providence.service\n"));

        // Active, and silent all the same: the user asks for more than a look.
        fs::remove_file(root.join("calls")).unwrap();
        schedule.repair().unwrap();
        assert!(calls().contains("reenable --now providence.timer\n--user restart providence.timer\n--user start --no-block providence.service\n"));

        schedule.remove().unwrap();
        assert_eq!(schedule.state(), TimerState::Missing);
        assert_eq!(fs::read_dir(root.join("units")).unwrap().count(), 0);
        schedule.remove().unwrap();
    }

    #[test]
    fn a_path_systemd_refuses_is_an_error_and_not_a_dead_timer() {
        let root = tempfile::tempdir().unwrap();
        let schedule = Schedule {
            program: "/home/lin/it's here/providence".into(),
            ..schedule(root.path())
        };
        assert!(schedule.install().is_err());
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
