//! Copies on a server, over SFTP. restic talks to the server through the `ssh` of this
//! computer; Providence opens no connection of its own.
//!
//! The key and the list of known servers belong to Providence. Nothing here reads or
//! writes `~/.ssh`, so no setting there changes what a copy does, and no window ever
//! asks for a password.

use super::disk::Space;
use super::failure::Failure;
use super::files;
use super::patience;
use super::restic::{Cancel, hide_console};
use crate::NAME;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

/// The usual port of ssh.
pub const PORT: u16 = 22;
/// How long a server may take to answer, in seconds.
const TIMEOUT: &str = "15";
/// How long one of the programs of ssh may take in all.
const PATIENCE: Duration = Duration::from_secs(60);

/// A folder on a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    pub user: String,
    pub host: String,
    pub port: u16,
    /// From the folder of the user there, unless it starts with `/`.
    pub path: String,
}

/// Why an address cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadAddress {
    /// Not `user@server`.
    NoUser,
    /// A name `ssh` would read as an option or as several words.
    BadName,
    BadPort,
    BadPath,
}

impl Server {
    /// Reads what the user typed: `ada@nas.local`, with the port behind it or in a field
    /// of its own, and the folder.
    pub fn parse(address: &str, port: &str, path: &str) -> Result<Self, BadAddress> {
        let address = address.trim();
        let address = address.strip_prefix("sftp://").unwrap_or(address);
        let (user, rest) = address.split_once('@').ok_or(BadAddress::NoUser)?;
        // `[::1]:2222`, `::1`, `nas:2222` or `nas`.
        let (host, own_port) = match rest.strip_prefix('[') {
            Some(rest) => {
                let (host, after) = rest.split_once(']').ok_or(BadAddress::BadName)?;
                (
                    host,
                    after
                        .strip_prefix(':')
                        .or((!after.is_empty()).then_some("")),
                )
            }
            None if rest.matches(':').count() == 1 => rest
                .split_once(':')
                .map_or((rest, None), |(host, port)| (host, Some(port))),
            None => (rest, None),
        };
        // An option of ssh, two words, or something that ends the address in a URL.
        let is_name = |name: &str| {
            let is_odd =
                |c: char| c.is_whitespace() || c.is_control() || r#"/\@'"?#%,[]"#.contains(c);
            !name.is_empty() && !name.starts_with('-') && !name.contains(is_odd)
        };
        if !is_name(user) || user.contains(':') || !is_name(host) {
            return Err(BadAddress::BadName);
        }
        let port = match own_port.unwrap_or(port.trim()) {
            "" if own_port.is_none() => PORT,
            port => port
                .parse()
                .ok()
                .filter(|port| *port > 0)
                .ok_or(BadAddress::BadPort)?,
        };
        let path = path.trim();
        let path = path.strip_prefix("~/").unwrap_or(path);
        let is_root = path.chars().all(|c| c == '/' || c == '.');
        if is_root || path.starts_with('~') || path.contains(char::is_control) {
            return Err(BadAddress::BadPath);
        }
        Ok(Self {
            user: user.into(),
            host: host.into(),
            port,
            path: path.trim_end_matches('/').into(),
        })
    }

    /// `nas.local` or `[::1]`, for an address with something behind it.
    fn bracketed(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    /// The name of this server in a list of known ones.
    fn known_as(&self) -> String {
        if self.port == PORT {
            self.host.clone()
        } else {
            format!("[{}]:{}", self.host, self.port)
        }
    }

    /// Is it the same folder of the same server? The names of computers have no capitals.
    pub fn is_same(&self, other: &Self) -> bool {
        self.host.eq_ignore_ascii_case(&other.host)
            && (self.port, &self.user, &self.path) == (other.port, &other.user, &other.path)
    }
}

/// The address restic takes. The port is there only when it is not the usual one.
impl fmt::Display for Server {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "sftp://{}@{}", self.user, self.bracketed())?;
        if self.port != PORT {
            write!(formatter, ":{}", self.port)?;
        }
        formatter.write_str("/")?;
        for c in self.path.chars() {
            match c {
                '%' | '?' | '#' | ' ' | '"' | '\'' | '\\' => {
                    write!(formatter, "%{:02X}", c as u32)?
                }
                c => write!(formatter, "{c}")?,
            }
        }
        Ok(())
    }
}

/// The key a server showed, before anyone said that it is the right one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    /// As it goes into the list of known servers.
    line: String,
    /// `SHA256:…`, the same that the server gives for itself.
    pub fingerprint: String,
    /// The word in the name of its file on the server: `ed25519`, `ecdsa` or `rsa`.
    pub kind: String,
}

#[cfg(test)]
impl HostKey {
    pub fn sample(fingerprint: &str) -> Self {
        Self {
            line: String::new(),
            fingerprint: fingerprint.into(),
            kind: "ed25519".into(),
        }
    }
}

/// The files of Providence for ssh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    folder: PathBuf,
}

impl Keys {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn key(&self) -> PathBuf {
        self.folder.join("key")
    }

    fn known_servers(&self) -> PathBuf {
        self.folder.join("known_hosts")
    }

    /// The line to add to `~/.ssh/authorized_keys` on the server. It opens SFTP and
    /// nothing else: no terminal, no program. Makes the key of this computer the first
    /// time.
    pub fn line_for_server(&self) -> Result<String, Failure> {
        let key = self.key();
        if !key.is_file() {
            if !self.folder.is_dir() {
                if let Some(above) = self.folder.parent() {
                    fs::create_dir_all(above)?;
                }
                files::create_private_folder(&self.folder)?;
            }
            // Under another name first: a key that was cut short would never open anything.
            let new = self.folder.join("key.new");
            files::remove(&new)?;
            let mut keygen = program("ssh-keygen");
            keygen.args(["-q", "-t", "ed25519", "-N", "", "-C", NAME, "-f"]);
            check(output(keygen.arg(&new), "", &Cancel::default())?)?;
            files::remove(&new.with_extension("new.pub"))?;
            fs::rename(&new, &key)?;
        }
        let mut keygen = program("ssh-keygen");
        let public = check(output(
            keygen.args(["-y", "-f"]).arg(&key),
            "",
            &Cancel::default(),
        )?)?;
        // Its comment comes back too with recent versions.
        let public: Vec<&str> = public.split_whitespace().take(2).collect();
        if public.len() < 2 {
            return Err(Failure::File {
                detail: format!("{}: no public key", key.display()),
            });
        }
        let public = public.join(" ");
        Ok(format!(
            r#"restrict,command="internal-sftp" {public} {NAME}"#
        ))
    }

    /// The key this server had when the user recognised it.
    pub fn known(&self, server: &Server) -> Option<String> {
        let all = fs::read_to_string(self.known_servers()).ok()?;
        let name = server.known_as();
        let line = all.lines().find(|line| is_about(line, &name))?.to_string();
        fingerprint(&line, &Cancel::default())
            .ok()
            .map(|key| key.fingerprint)
    }

    /// Takes this key for the one of the server from now on, in the place of any other.
    pub fn trust(&self, server: &Server, key: &HostKey) -> io::Result<()> {
        let path = self.known_servers();
        let all = match fs::read_to_string(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            all => all?,
        };
        let name = server.known_as();
        let others = all.lines().filter(|line| !is_about(line, &name));
        let lines: Vec<&str> = others.chain([key.line.as_str()]).collect();
        files::write(&path, format!("{}\n", lines.join("\n")).as_bytes(), true)
    }

    /// What every connection is made with: the files of Providence and no others, no
    /// question to anybody, and no change to what is known of the server.
    fn options(&self) -> Vec<String> {
        const NOTHING: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
        // ssh reads `%` and quotes in a path.
        let path = |path: PathBuf| {
            let path = path.display().to_string();
            let path = path
                .replace('%', "%%")
                .replace('\\', r"\\")
                .replace('"', "\\\"");
            format!("\"{path}\"")
        };
        vec![
            format!("IdentityFile={}", path(self.key())),
            format!("UserKnownHostsFile={}", path(self.known_servers())),
            format!("GlobalKnownHostsFile={NOTHING}"),
            "IdentitiesOnly=yes".into(),
            "IdentityAgent=none".into(),
            "BatchMode=yes".into(),
            "StrictHostKeyChecking=yes".into(),
            "UpdateHostKeys=no".into(),
            format!("ConnectTimeout={TIMEOUT}"),
            "ServerAliveInterval=60".into(),
        ]
    }

    /// The options of restic for these connections.
    pub(super) fn of_restic(&self) -> [OsString; 2] {
        // restic cuts this into words where quotes and spaces are, and leaves alone a
        // quote that follows a backslash. ssh takes that backslash away.
        let words = self.options().into_iter().map(|option| {
            let option = option.replace('\'', r"\'");
            format!("-o '{option}'")
        });
        let words: Vec<String> = ["-F none".to_string()].into_iter().chain(words).collect();
        let option = format!("sftp.args={}", words.join(" "));
        // And before that, it reads the option as a line of CSV.
        let option = format!("\"{}\"", option.replace('"', "\"\""));
        ["-o".into(), option.into()]
    }
}

/// Is this line of a list of known servers about this one?
fn is_about(line: &str, name: &str) -> bool {
    let first = line.split_whitespace().next();
    first.is_some_and(|first| first.eq_ignore_ascii_case(name))
}

/// Asks a server for its key. Whoever answers may not be the right one: the user compares
/// the fingerprint with what the server says of itself.
pub fn scan(server: &Server, cancel: &Cancel) -> Result<HostKey, Failure> {
    let mut keyscan = program("ssh-keyscan");
    keyscan.args(["-T", TIMEOUT, "-t", "ed25519,ecdsa,rsa", "-p"]);
    keyscan.args([&server.port.to_string(), "--", &server.host]);
    let answer = output(&mut keyscan, "", cancel)?;
    let lines = String::from_utf8_lossy(&answer.stdout).into_owned();
    let of_kind = |kind: &str| {
        let mut lines = lines.lines().filter(|line| !line.starts_with('#'));
        lines.find(|line| {
            line.split_whitespace()
                .nth(1)
                .is_some_and(|word| word.contains(kind))
        })
    };
    // The one ssh prefers. The others are not kept: nobody compared them.
    let best = ["ed25519", "ecdsa", "rsa"].into_iter().find_map(of_kind);
    let line = best.ok_or_else(|| Failure::ServerAway {
        detail: last_lines(&String::from_utf8_lossy(&answer.stderr)),
    })?;
    fingerprint(line, cancel)
}

fn fingerprint(line: &str, cancel: &Cancel) -> Result<HostKey, Failure> {
    let mut keygen = program("ssh-keygen");
    let answer = check(output(keygen.args(["-l", "-f", "-"]), line, cancel)?)?;
    let word = answer
        .split_whitespace()
        .find(|word| word.starts_with("SHA256:"));
    let kind = line.split_whitespace().nth(1).unwrap_or_default();
    let kinds = ["ed25519", "ecdsa", "rsa"];
    Ok(HostKey {
        line: line.to_string(),
        fingerprint: word.unwrap_or_default().to_string(),
        kind: kinds
            .into_iter()
            .find(|one| kind.contains(one))
            .unwrap_or("rsa")
            .to_string(),
    })
}

/// Connects to a server and leaves. The room on its disk, when it tells.
pub fn probe(server: &Server, keys: &Keys, cancel: &Cancel) -> Result<Option<Space>, Failure> {
    // The folder does not exist before the first copy.
    let asked = format!("-df {}\ndf .\n", quote(&server.path));
    let mut sftp = program("sftp");
    sftp.args(["-b", "-", "-F", "none", "-P", &server.port.to_string()]);
    for option in keys.options() {
        sftp.args(["-o", &option]);
    }
    let user = format!("User={}", server.user);
    sftp.args(["-o", &user, "--", &server.bracketed()]);
    let answer = output(&mut sftp, &asked, cancel)?;
    // Any other code comes from the questions, and so from inside the connection.
    if matches!(answer.status.code(), None | Some(255)) {
        return Err(refusal(&String::from_utf8_lossy(&answer.stderr)));
    }
    Ok(room(&String::from_utf8_lossy(&answer.stdout)))
}

/// Quotes a path for the commands of `sftp`.
fn quote(path: &str) -> String {
    format!("\"{}\"", path.replace('\\', r"\\").replace('"', "\\\""))
}

/// The first answer of `df`: `Size Used Avail (root) %Capacity`, in kilobytes.
fn room(answer: &str) -> Option<Space> {
    let numbers = |line: &str| -> Option<Vec<u64>> {
        let words = line.split_whitespace().take(4);
        words.map(|word| word.parse().ok()).collect()
    };
    let line = answer
        .lines()
        .filter_map(numbers)
        .find(|line| line.len() == 4)?;
    Some(Space {
        total: line[0].saturating_mul(1024),
        free: line[2].saturating_mul(1024),
    })
}

/// Why ssh gave up, from its words. They are the same in every language.
pub(super) fn refusal(said: &str) -> Failure {
    let words = said.to_lowercase();
    let has = |one: &&str| words.contains(*one);
    let changed = [
        "remote host identification has changed",
        "host key verification failed",
        "host key is known for",
    ];
    if changed.iter().any(has) {
        return Failure::ServerChanged;
    }
    let detail = last_lines(said);
    if ["permission denied (", "too many authentication failures"]
        .iter()
        .any(has)
    {
        return Failure::KeyRefused { detail };
    }
    Failure::ServerAway { detail }
}

fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(5)..].join("\n")
}

/// One of the programs of ssh. The variables that would have it ask in a window are not
/// for a copy that nobody watches.
fn program(name: &str) -> Command {
    let mut command = Command::new(name);
    command
        .env_remove("SSH_ASKPASS")
        .env_remove("SSH_AUTH_SOCK");
    command
}

/// Runs a program to its end, with `input` on its standard input.
fn output(command: &mut Command, input: &str, cancel: &Cancel) -> Result<Output, Failure> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(command);
    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Failure::SshMissing,
        _ => error.into(),
    })?;
    let input = input.to_string();
    let run = move || {
        if let Some(mut stdin) = child.stdin.take() {
            // One that ends early says why on its own.
            let _ = stdin.write_all(input.as_bytes());
        }
        child.wait_with_output()
    };
    match patience::within(PATIENCE, cancel, run) {
        Some(output) => Ok(output?),
        None if cancel.is_stopped() => Err(Failure::Stopped),
        None => Err(Failure::ServerAway {
            detail: String::new(),
        }),
    }
}

/// The answer of a program that has no reason to fail.
fn check(output: Output) -> Result<String, Failure> {
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(Failure::File {
        detail: last_lines(&String::from_utf8_lossy(&output.stderr)),
    })
}

/// Is there an `ssh` on this computer?
pub fn is_installed() -> bool {
    output(program("ssh").arg("-V"), "", &Cancel::default()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(address: &str, port: &str, path: &str) -> Result<String, BadAddress> {
        Server::parse(address, port, path).map(|server| server.to_string())
    }

    #[test]
    fn an_address_is_read_the_way_people_type_it() {
        let ok = |address, port, path| parse(address, port, path).unwrap();
        assert_eq!(
            ok("ada@nas.local", "", "copies"),
            "sftp://ada@nas.local/copies"
        );
        assert_eq!(ok(" ada@nas ", "22", "~/copies/"), "sftp://ada@nas/copies");
        assert_eq!(
            ok("ada@nas:2222", "", "/srv/a b"),
            "sftp://ada@nas:2222//srv/a%20b"
        );
        assert_eq!(
            ok("sftp://ada@nas", "2222", "100% [x]?"),
            "sftp://ada@nas:2222/100%25%20[x]%3F"
        );
        assert_eq!(ok("ada@::1", "", "c"), "sftp://ada@[::1]/c");
        assert_eq!(ok("ada@[::1]:2222", "9", "c"), "sftp://ada@[::1]:2222/c");

        assert_eq!(parse("nas.local", "", "c"), Err(BadAddress::NoUser));
        for name in [
            "ada@-oProxyCommand=touch x",
            "-oProxyCommand=x@nas",
            "ada@na s",
            "ada@nas\n",
            "ada@nas\tb",
            "ada@",
            "@nas",
            "a:b@nas",
            "ada@nas/x",
            "ada@nas'",
        ] {
            // What stands around it is not part of a name.
            let read = parse(name, "", "c");
            assert!(
                read == Err(BadAddress::BadName) || read.as_deref() == Ok("sftp://ada@nas/c"),
                "{name}: {read:?}"
            );
        }
        for port in ["0", "65536", "-1", "x", "22 22"] {
            assert_eq!(
                parse("ada@nas", port, "c"),
                Err(BadAddress::BadPort),
                "{port}"
            );
        }
        for address in ["ada@nas:", "ada@[::1]:", "ada@[::1]x"] {
            assert_eq!(
                parse(address, "", "c"),
                Err(BadAddress::BadPort),
                "{address}"
            );
        }
        // The whole disk of a server, another user, or two lines.
        for path in ["", "/", "~/", "..", "~bob/c", "a\nb"] {
            assert_eq!(
                parse("ada@nas", "", path),
                Err(BadAddress::BadPath),
                "{path:?}"
            );
        }
    }

    #[test]
    fn two_spellings_of_one_folder_are_one() {
        let server = |address, path| Server::parse(address, "", path).unwrap();
        let one = server("ada@nas", "copies");
        assert!(one.is_same(&server("ada@NAS:22", "~/copies/")));
        assert!(!one.is_same(&server("ada@nas", "/copies")));
        assert!(!one.is_same(&server("bob@nas", "copies")));
    }

    #[test]
    fn a_new_key_takes_the_place_of_the_old_one_and_of_no_other() {
        let folder = tempfile::tempdir().unwrap();
        let keys = Keys::new(folder.path().join("ssh"));
        let server = |address| Server::parse(address, "", "c").unwrap();
        let key = |line: &str| HostKey {
            line: line.into(),
            fingerprint: String::new(),
            kind: String::new(),
        };
        let (nas, other_port) = (server("ada@nas"), server("ada@nas:2222"));
        keys.trust(&nas, &key("nas ssh-ed25519 OLD")).unwrap();
        keys.trust(&other_port, &key("[nas]:2222 ssh-ed25519 B"))
            .unwrap();
        keys.trust(&nas, &key("nas ssh-ed25519 NEW")).unwrap();
        let all = fs::read_to_string(keys.known_servers()).unwrap();
        assert_eq!(all, "[nas]:2222 ssh-ed25519 B\nnas ssh-ed25519 NEW\n");
    }

    #[test]
    fn the_words_of_ssh_tell_a_refusal_from_a_silence() {
        let refused = "ada@nas: Permission denied (publickey).";
        assert!(matches!(refusal(refused), Failure::KeyRefused { detail } if detail == refused));
        for changed in [
            "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @",
            "No ED25519 host key is known for nas and you have requested strict checking.",
            "Host key verification failed.",
        ] {
            assert_eq!(refusal(changed), Failure::ServerChanged);
        }
        let away = "ssh: connect to host nas port 22: No route to host";
        assert!(matches!(refusal(away), Failure::ServerAway { .. }));
        assert!(matches!(refusal(""), Failure::ServerAway { .. }));
    }

    #[test]
    fn the_room_of_a_server_is_the_one_it_gives_to_this_user() {
        let answer = "sftp> -df \"copies\"\nsftp> df .\n        Size         Used        Avail       \
                      (root)    %Capacity\n   975711232    708645940    260445036    267065292          72%\n";
        let space = room(answer).unwrap();
        assert_eq!(
            (space.total, space.free),
            (975_711_232 * 1024, 260_445_036 * 1024)
        );
        assert_eq!(room("sftp> df .\n"), None, "a server that does not know");
    }
}
