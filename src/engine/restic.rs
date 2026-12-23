//! Finding restic, starting it, stopping it, and understanding how it ended.

use super::address::Address;
use super::disk;
use super::failure::Failure;
use super::messages::ErrorLine;
use super::password::Password;
use super::ssh::Keys;
use super::unread::{Reason, Unread};
use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// The first version with the exit codes 10 and 11 and with JSON errors.
pub const OLDEST: Version = Version(0, 17, 0);
/// The first version that says in numbers how much room old copies take.
pub const WEIGHS: Version = Version(0, 20, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The restic program of this computer, new enough to be used.
#[derive(Debug, Clone)]
pub struct Restic {
    pub program: PathBuf,
    pub version: Version,
}

/// The copies a command is about, and what opens them.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub address: &'a Address,
    pub keys: &'a Keys,
    pub password: &'a Password,
    /// The cache folder of restic. `None` reads everything from the copies.
    pub cache: Option<&'a Path>,
}

impl Restic {
    /// The program chosen in Preferences, or the one found on this computer.
    pub fn find(chosen: Option<&Path>) -> Result<Self, Failure> {
        let program = match chosen {
            Some(program) => program.to_path_buf(),
            None => search().ok_or(Failure::ResticMissing)?,
        };
        let version = read_version(&program).ok_or(Failure::ResticMissing)?;
        if version < OLDEST {
            return Err(Failure::ResticTooOld {
                found: version.to_string(),
            });
        }
        Ok(Self { program, version })
    }

    /// Runs one restic command on a repository and hands each line of its standard output
    /// to `on_line`. How it ended is an
    /// [`Ending`]; an `Err` means it could not run at all.
    pub fn run<S: AsRef<OsStr>>(
        &self,
        target: Target<'_>,
        arguments: impl IntoIterator<Item = S>,
        cancel: &Cancel,
        mut on_line: impl FnMut(&str),
    ) -> Result<Ending, Failure> {
        self.start(target, arguments, cancel, |stdout| {
            for_each_line(stdout, &mut on_line)
        })
    }

    /// [`Self::run`] for a command whose standard output is the content of a file.
    /// It ends early, without an error, when `on_bytes` says that it has seen
    /// enough.
    pub fn read<S: AsRef<OsStr>>(
        &self,
        target: Target<'_>,
        arguments: impl IntoIterator<Item = S>,
        cancel: &Cancel,
        mut on_bytes: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), Failure> {
        let mut is_enough = false;
        // Without `--quiet`, restic 0.17 writes a word about the password before
        // the file.
        let quiet = [OsString::from("--quiet")].into_iter();
        let arguments = quiet.chain(arguments.into_iter().map(|one| one.as_ref().into()));
        let ending = self.start(target, arguments, cancel, |mut stdout| {
            let mut buffer = vec![0; 128 * 1024];
            loop {
                match stdout.read(&mut buffer)? {
                    0 => return Ok(()),
                    read if on_bytes(&buffer[..read]) => {}
                    _ => {
                        is_enough = true;
                        cancel.interrupt();
                        return Ok(());
                    }
                }
            }
        })?;
        if is_enough {
            cancel.check()
        } else {
            ending.check()
        }
    }

    fn start<S: AsRef<OsStr>>(
        &self,
        target: Target<'_>,
        arguments: impl IntoIterator<Item = S>,
        cancel: &Cancel,
        read: impl FnOnce(ChildStdout) -> io::Result<()>,
    ) -> Result<Ending, Failure> {
        let mut command = Command::new(&self.program);
        // A RESTIC_ variable meant for the user's own copies would redirect
        // ours or change what they hold.
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().starts_with("RESTIC_") {
                command.env_remove(name);
            }
        }
        command
            .env("RESTIC_PROGRESS_FPS", "2")
            .arg("--json")
            .arg("--repo")
            .arg(target.address.for_restic())
            .args(cache_arguments(target.cache))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if target.address.server().is_some() {
            command.args(target.keys.of_restic());
        }
        command.args(arguments);
        hide_console(&mut command);

        let mut child = command.spawn().map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Failure::ResticMissing,
            _ => Failure::from(error),
        })?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            unreachable!("the three streams were just asked for");
        };
        cancel.watch(child);

        let errors = thread::spawn({
            let cancel = cancel.clone();
            move || read_errors(stderr, &cancel)
        });
        // An early end, such as an unknown repository, closes this pipe before
        // reading it. The exit code says why.
        let _ = send_password(stdin, target.password);
        let read = read(stdout);

        let code = cancel.finish()?;
        let errors = errors.join().unwrap_or_default();
        read?;

        Ok(Ending {
            address: target.address.clone(),
            code,
            errors,
            stopped: cancel.is_stopped(),
        })
    }
}

/// The cache makes reading faster, and a full disk under it makes restic fail.
/// The copies on another disk must not end there, so restic then does without.
fn cache_arguments(cache: Option<&Path>) -> Vec<OsString> {
    const LEAST: u64 = 100_000_000;
    let Some(cache) = cache else {
        return vec!["--no-cache".into()];
    };
    let place = cache.ancestors().find(|folder| folder.is_dir());
    if place
        .and_then(disk::free_space)
        .is_some_and(|free| free < LEAST)
    {
        return vec!["--no-cache".into()];
    }
    vec!["--cache-dir".into(), cache.into()]
}

fn send_password(mut stdin: ChildStdin, password: &Password) -> io::Result<()> {
    writeln!(stdin, "{}", password.reveal())
}

/// Lines are split by hand: restic writes the names it cannot represent in
/// UTF-8 with a replacement character, but a plain-text line may hold anything.
fn for_each_line(stream: impl Read, mut on_line: impl FnMut(&str)) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? > 0 {
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end();
        if !text.is_empty() {
            on_line(text);
        }
        line.clear();
    }
    Ok(())
}

/// How many unreadable files are kept by name. A mistaken permission can
/// touch a million of them, and nobody reads that list.
const NAMED_FILES: usize = 1000;
/// How many lines of plain text are kept: the end of the story is enough.
const KEPT_LINES: usize = 20;

/// What restic wrote on standard error.
#[derive(Debug, Default)]
pub struct Errors {
    /// The files it could not read or write, the first [`NAMED_FILES`].
    pub files: Vec<Unread>,
    /// How many there were in all, for each reason.
    pub by_reason: BTreeMap<Reason, u64>,
    /// Everything else, one line each, the last [`KEPT_LINES`].
    lines: Vec<String>,
}

fn read_errors(stderr: ChildStderr, cancel: &Cancel) -> Errors {
    let mut errors = Errors::default();
    let read = for_each_line(stderr, |line| {
        errors.add(line);
        if is_hopeless(line) {
            cancel.interrupt();
        }
    });
    if let Err(error) = read {
        tracing::warn!("cannot read the errors of restic: {error}");
    }
    errors
}

/// A disk without room for a part of the copy. restic 0.18 says so and then
/// often goes on for a quarter of an hour, although nothing can come of it.
fn is_hopeless(line: &str) -> bool {
    line.starts_with("Save(") && is_about_room(line)
}

fn is_about_room(line: &str) -> bool {
    let line = line.to_lowercase();
    [
        "no space left on device",
        "disk quota exceeded",
        "not enough space on the disk",
    ]
    .iter()
    .any(|reason| line.contains(reason))
}

impl Errors {
    fn add(&mut self, line: &str) {
        let text = match serde_json::from_str(line) {
            Ok(ErrorLine::Error { during, .. }) if during == "scan" => return,
            Ok(ErrorLine::Error { error, item, .. }) if !item.is_empty() => {
                let reason = Reason::of(&item, &error.message);
                self.count(reason.clone());
                if self.files.len() < NAMED_FILES {
                    self.files.push(Unread {
                        reason,
                        path: item,
                        since: None,
                    });
                }
                error.message
            }
            Ok(ErrorLine::Error { error, .. }) => error.message,
            Ok(ErrorLine::ExitError { message }) => message,
            Ok(ErrorLine::Other) | Err(_) => line.to_string(),
        };
        if self.lines.len() == KEPT_LINES {
            self.lines.remove(0);
        }
        self.lines.push(text.trim().to_string());
    }

    /// The words of an unknown error may hold a number that is never the same.
    fn count(&mut self, reason: Reason) {
        const REASONS: usize = 20;
        let is_new = !self.by_reason.contains_key(&reason);
        let reason = match reason {
            Reason::Other(_) if is_new && self.by_reason.len() >= REASONS => {
                Reason::Other(String::new())
            }
            reason => reason,
        };
        *self.by_reason.entry(reason).or_default() += 1;
    }

    fn mention(&self, needle: &str) -> bool {
        self.lines
            .iter()
            .any(|line| line.to_lowercase().contains(needle))
    }

    /// The last line is the reason why restic gave up. The ones before it may be
    /// about files of the user that nobody can read.
    fn end_with_a_denial(&self) -> bool {
        self.lines.last().is_some_and(|line| {
            let line = line.to_lowercase();
            let words = [
                "permission denied",
                "access is denied",
                // Some servers give no better reason.
                "ssh_fx_failure",
            ];
            words.iter().any(|word| line.contains(word))
        })
    }

    /// The connection to a server could not be made, or was lost.
    fn is_about_the_line(&self) -> bool {
        let words = [
            "unable to start the sftp session",
            "ssh command exited",
            "connection lost",
            "connection reset",
            "broken pipe",
            "file already closed",
        ];
        words.iter().any(|word| self.mention(word))
    }
}

/// How a restic command ended.
#[derive(Debug)]
pub struct Ending {
    /// The repository it ran on.
    address: Address,
    /// `None` when a signal ended it.
    pub code: Option<i32>,
    pub errors: Errors,
    stopped: bool,
}

impl Ending {
    /// `Ok` for exit code 0 only.
    pub fn check(self) -> Result<(), Failure> {
        match self.code {
            Some(0) => Ok(()),
            _ => Err(self.failure()),
        }
    }

    /// What went wrong, from the exit code first and the text second.
    pub fn failure(&self) -> Failure {
        if self.stopped {
            return Failure::Stopped;
        }
        let is_away = self.address.server().is_some() && self.errors.is_about_the_line();
        match self.code {
            Some(10) if self.address.server().is_some() => Failure::NotOnServer,
            Some(10) => Failure::DestinationAbsent,
            Some(11) => Failure::RepositoryBusy,
            Some(12) => Failure::WrongPassword,
            _ if self.errors.lines.iter().any(|line| is_about_room(line)) => Failure::DiskFull,
            Some(130) => Failure::Interrupted,
            _ if is_away => super::ssh::refusal(&self.detail()),
            // 0.17.0 has no code of its own for this.
            _ if self.errors.mention("wrong password or no key found") => Failure::WrongPassword,
            _ if self.errors.mention("read-only file system") => Failure::ReadOnly,
            _ if self.errors.end_with_a_denial() => match self.address.server() {
                Some(server) => Failure::NotAllowedThere {
                    folder: server.path.clone(),
                },
                None => Failure::NotAllowed {
                    folder: self.address.to_string(),
                },
            },
            _ if self.errors.mention("ciphertext verification failed")
                || self.errors.mention("repository contains errors") =>
            {
                Failure::Damaged {
                    detail: self.detail(),
                }
            }
            code => Failure::Restic {
                code,
                detail: self.detail(),
            },
        }
    }

    fn detail(&self) -> String {
        self.errors.lines.join("\n")
    }
}

/// Stops the restic command it was given to, from any thread. Once stopped,
/// it stays so: a sequence of commands ends with the current one.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    stopped: AtomicBool,
    child: Mutex<Option<Child>>,
}

impl Cancel {
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
        if let Some(child) = self.child().as_mut() {
            interrupt(child);
        }
    }

    /// Ends the current command and no other. It reports that it was
    /// interrupted.
    pub fn interrupt(&self) {
        if let Some(child) = self.child().as_mut() {
            interrupt(child);
        }
    }

    /// Ends the current command at once, when the disk it writes to is gone: it
    /// would try again for a quarter of an hour.
    pub fn abandon(&self) {
        if let Some(child) = self.child().as_mut()
            && let Err(error) = child.kill()
        {
            tracing::warn!("cannot end restic: {error}");
        }
    }

    /// Hands `work` a [`Cancel`] of its own, which stops with this one, and also after
    /// `patience`.
    pub fn within<T>(&self, patience: Duration, work: impl FnOnce(&Self) -> T) -> T {
        const PACE: Duration = Duration::from_millis(200);
        let limited = Self::default();
        let start = Instant::now();
        let (done, wait) = mpsc::channel::<()>();
        thread::scope(|scope| {
            let limited = &limited;
            scope.spawn(move || {
                loop {
                    let left = patience.saturating_sub(start.elapsed());
                    if left.is_zero() || self.is_stopped() {
                        return limited.stop();
                    }
                    if wait.recv_timeout(left.min(PACE)) != Err(RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            });
            let result = work(limited);
            drop(done);
            result
        })
    }

    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::SeqCst)
    }

    /// `Err(Failure::Stopped)` once stopped, for the steps between commands.
    pub fn check(&self) -> Result<(), Failure> {
        if self.is_stopped() {
            Err(Failure::Stopped)
        } else {
            Ok(())
        }
    }

    fn child(&self) -> MutexGuard<'_, Option<Child>> {
        self.0.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn watch(&self, mut child: Child) {
        let mut slot = self.child();
        // Under the lock, so a stop that came before the start is not lost.
        if self.is_stopped() {
            interrupt(&mut child);
        }
        *slot = Some(child);
    }

    /// Waits for the end of the command, whose output is already closed.
    fn finish(&self) -> io::Result<Option<i32>> {
        let child = self.child().take();
        match child {
            Some(mut child) => Ok(child.wait()?.code()),
            None => Err(io::Error::other("no command to wait for")),
        }
    }
}

/// SIGINT lets restic keep what it already sent and release its lock.
#[cfg(unix)]
fn interrupt(child: &mut Child) {
    use rustix::process::{Pid, Signal, kill_process};
    let pid = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    if let Some(pid) = pid
        && let Err(error) = kill_process(pid, Signal::INT)
    {
        tracing::warn!("cannot stop restic: {error}");
    }
}

#[cfg(not(unix))]
fn interrupt(child: &mut Child) {
    if let Err(error) = child.kill() {
        tracing::warn!("cannot stop restic: {error}");
    }
}

/// Without this, each command flashes a console window: Providence has none
/// to share.
#[cfg(windows)]
pub(super) fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(super) fn hide_console(_command: &mut Command) {}

/// Looks in PATH, then where people put programs by hand: a systemd service
/// does not get the PATH of the terminal.
fn search() -> Option<PathBuf> {
    let name = format!("restic{}", env::consts::EXE_SUFFIX);
    let path = env::var_os("PATH").unwrap_or_default();
    let home = env::home_dir().map(|home| home.join(".local/bin"));
    let usual = ["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from);

    env::split_paths(&path)
        .chain(home)
        .chain(usual)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .find(|program| program.is_file())
}

fn read_version(program: &Path) -> Option<Version> {
    let mut command = Command::new(program);
    command.arg("version").stdin(Stdio::null());
    hide_console(&mut command);
    let output = command.output().ok()?;
    parse_version(&String::from_utf8_lossy(&output.stdout))
}

/// Reads `restic 0.20.0 compiled with ...`. A build from source adds a suffix
/// such as `-dev`, which counts as the version it is built on.
fn parse_version(text: &str) -> Option<Version> {
    let version = text.strip_prefix("restic ")?.split_whitespace().next()?;
    let mut numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .map(|number| number.parse().ok());
    Some(Version(
        numbers.next()??,
        numbers.next()??,
        numbers.next()??,
    ))
}

/// The command that installs restic, for the system this runs on. `None` when
/// the system is not one Providence knows.
pub fn install_command() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("brew install restic")
    } else if cfg!(windows) {
        Some("winget install --exact --id restic.restic")
    } else {
        let release = std::fs::read_to_string("/etc/os-release").ok()?;
        install_command_for(&release)
    }
}

fn install_command_for(os_release: &str) -> Option<&'static str> {
    let value = |key: &str| {
        os_release
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .map(|value| value.trim_matches(['"', '\'']))
            .unwrap_or_default()
    };
    // The system itself first, then the ones it derives from.
    std::iter::once(value("ID"))
        .chain(value("ID_LIKE").split_whitespace())
        .find_map(|id| match id {
            "arch" => Some("sudo pacman -S restic"),
            "debian" | "ubuntu" => Some("sudo apt install restic"),
            "fedora" => Some("sudo dnf install restic"),
            "suse" | "opensuse" => Some("sudo zypper install restic"),
            "alpine" => Some("sudo apk add restic"),
            "void" => Some("sudo xbps-install restic"),
            "nixos" => Some("nix profile install nixpkgs#restic"),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_ends_when_its_time_is_over() {
        let whole = Cancel::default();
        let wait = |limited: &Cancel| {
            let start = Instant::now();
            while !limited.is_stopped() && start.elapsed() < Duration::from_secs(20) {
                thread::sleep(Duration::from_millis(5));
            }
            limited.is_stopped()
        };
        assert!(whole.within(Duration::from_millis(30), wait));
        assert!(!whole.is_stopped(), "the rest goes on");
        assert!(!whole.within(Duration::from_secs(60), Cancel::is_stopped));
        whole.stop();
        assert!(whole.within(Duration::from_secs(60), wait));
    }

    #[test]
    fn versions_are_read_and_compared() {
        let read = |text| parse_version(text);

        assert_eq!(
            read("restic 0.20.0 compiled with go1.27.5 on linux/amd64"),
            Some(Version(0, 20, 0))
        );
        assert_eq!(
            read("restic 0.18.1-dev (compiled)"),
            Some(Version(0, 18, 1))
        );
        assert_eq!(read("rustic 0.9.0"), None);
        assert_eq!(read("restic unknown"), None);
        assert!(read("restic 0.9.6 x").unwrap() < OLDEST);
        assert!(read("restic 0.17.0 x").unwrap() >= OLDEST);
        assert!(read("restic 1.0.0 x").unwrap() >= OLDEST);
    }

    #[test]
    fn the_install_command_follows_the_distribution() {
        let command = |text| install_command_for(text);

        assert_eq!(
            command("NAME=\"Arch Linux\"\nID=arch\n"),
            Some("sudo pacman -S restic")
        );
        assert_eq!(
            command("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n"),
            Some("sudo apt install restic")
        );
        assert_eq!(
            command("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n"),
            Some("sudo zypper install restic")
        );
        assert_eq!(command("ID=plan9\n"), None);
        assert_eq!(command(""), None);
    }

    fn ending(code: Option<i32>, lines: &[&str]) -> Ending {
        let mut errors = Errors::default();
        for line in lines {
            errors.add(line);
        }
        Ending {
            address: "/mnt/disk/Providence".into(),
            code,
            errors,
            stopped: false,
        }
    }

    #[test]
    fn only_code_zero_is_a_success() {
        assert_eq!(ending(Some(0), &[]).check(), Ok(()));
        for code in [Some(1), Some(2), Some(3), Some(10), Some(77), None] {
            assert!(ending(code, &[]).check().is_err(), "{code:?}");
        }
        assert_eq!(ending(Some(12), &[]).failure(), Failure::WrongPassword);
        assert_eq!(
            ending(Some(77), &["what"]).failure(),
            Failure::Restic {
                code: Some(77),
                detail: "what".into()
            }
        );
    }

    #[test]
    fn a_full_disk_is_recognised_in_the_text() {
        let line = r#"{"message_type":"exit_error","code":1,"message":"Fatal: unable to save snapshot: write /mnt/x: no space left on device"}"#;
        assert_eq!(ending(Some(1), &[line]).failure(), Failure::DiskFull);

        let save = "Save(<data/3f2a>) failed: write /mnt/x: no space left on device";
        assert!(is_hopeless(save));
        // Interrupted by us, and the reason is the disk.
        assert_eq!(ending(Some(130), &[save]).failure(), Failure::DiskFull);
        assert_eq!(ending(Some(130), &[]).failure(), Failure::Interrupted);
        assert!(!is_hopeless("unable to cache: no space left on device"));
        assert!(!is_hopeless(
            "Save(<data/3f2a>) returned error, retrying after 1s: EOF"
        ));
    }

    #[test]
    fn a_disk_of_someone_else_is_not_mistaken_for_a_file_of_someone_else() {
        let file = r#"{"message_type":"error","error":{"message":"open /a: permission denied"},"during":"archival","item":"/a"}"#;
        let init = r#"{"message_type":"exit_error","code":1,"message":"Fatal: create repository at /mnt/disk/Providence failed: mkdir /mnt/disk/Providence: permission denied"}"#;

        assert_eq!(
            ending(Some(1), &[file, init]).failure(),
            Failure::NotAllowed {
                folder: "/mnt/disk/Providence".into()
            }
        );
        assert!(matches!(
            ending(Some(1), &[file, "something else"]).failure(),
            Failure::Restic { .. }
        ));
    }

    #[test]
    fn unreadable_files_are_named_up_to_a_limit() {
        let mut errors = Errors::default();
        for number in 0..NAMED_FILES + 5 {
            errors.add(&format!(
                r#"{{"message_type":"error","error":{{"message":"open: permission denied"}},"during":"archival","item":"/f{number}"}}"#
            ));
        }
        // Met a first time while restic counted.
        errors.add(r#"{"message_type":"error","error":{"message":"open: permission denied"},"during":"scan","item":"/f1"}"#);
        errors.add("a truncated {\"line");

        assert_eq!(errors.files.len(), NAMED_FILES);
        let count: u64 = errors.by_reason.values().sum();
        assert_eq!(count, NAMED_FILES as u64 + 5);
        assert_eq!(errors.lines.len(), KEPT_LINES);
        assert_eq!(errors.lines.last().unwrap(), "a truncated {\"line");
    }
}
