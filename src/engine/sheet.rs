//! The recovery sheet: what to do the day this computer is gone. On paper, or
//! copied by hand. There is no way to save it to a file.

use super::failure::Failure;
use super::password::Password;
use super::restic::OLDEST;
use super::settings::Destination;
use super::ssh::Server;
use crate::i18n::{t, t_with};
use jiff::ZonedDateTime;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// The sheet of one destination.
#[derive(Debug, Clone)]
pub struct Sheet {
    pub name: String,
    /// Why it is worth keeping.
    pub intro: String,
    pub address: String,
    pub password: Password,
    /// The date on the sheet.
    pub written: String,
    pub steps: Vec<Step>,
}

/// One thing to do, and the command that does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub what: String,
    pub command: Option<String>,
}

impl Sheet {
    pub fn new(destination: &Destination, password: Password, now: &ZonedDateTime) -> Self {
        let address = destination.address.to_string();
        let repository = quote(&address);
        let step = |key: &str, command: Option<String>| Step {
            what: t(key).to_string(),
            command,
        };
        let (intro, reach) = match destination.address.server() {
            None => ("sheet_intro", vec![step("sheet_step_plug", None)]),
            Some(server) => ("sheet_intro_server", steps_to_server(server)),
        };
        let mut steps = vec![Step {
            what: t_with("sheet_step_install", &[("version", &OLDEST.to_string())]),
            command: None,
        }];
        steps.extend(reach);
        steps.extend([
            step(
                "sheet_step_list",
                Some(format!("restic -r {repository} snapshots")),
            ),
            step(
                "sheet_step_restore",
                Some(format!(
                    "restic -r {repository} restore latest --verify --target {}",
                    t("sheet_target")
                )),
            ),
        ]);
        Self {
            name: destination.name.clone(),
            intro: t(intro).to_string(),
            password,
            written: now.strftime("%Y-%m-%d").to_string(),
            steps,
            address,
        }
    }

    /// The same with the fingerprint of the server: ssh asks on a new computer whether it
    /// is the right one, and nothing else is left to compare it with.
    pub fn with_fingerprint(mut self, fingerprint: &str) -> Self {
        let check = t_with("sheet_step_fingerprint", &[("fingerprint", fingerprint)]);
        // The step about the server, before the first connection.
        if let Some(step) = self.steps.get_mut(1) {
            step.what = format!("{} {check}", step.what);
        }
        self
    }

    /// The sheet as plain text, for the printer.
    fn text(&self) -> String {
        let mut text = format!(
            "{}\n\n{}\n\n{}\n    {}\n\n{}\n    {}\n\n{}\n    {}\n",
            t_with("sheet_title", &[("name", &self.name)]),
            self.intro,
            t("sheet_address"),
            self.address,
            t("sheet_password"),
            self.password.reveal(),
            t("sheet_written"),
            self.written,
        );
        for (number, step) in (1..).zip(&self.steps) {
            text.push_str(&format!("\n{number}. {}\n", step.what));
            if let Some(command) = &step.command {
                text.push_str(&format!("    {command}\n"));
            }
        }
        wrap(&text)
    }

    /// Sends the sheet to the default printer, through a pipe.
    pub fn print(&self) -> Result<(), Failure> {
        self.print_with(Path::new("lp"))
    }

    fn print_with(&self, lp: &Path) -> Result<(), Failure> {
        // The title of the job stays in the printer's journal: no password.
        let mut child = Command::new(lp)
            .args(["-t", crate::NAME])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            // A printer that refuses the job closes the pipe; its message
            // below says more than this error.
            let _ = stdin.write_all(self.text().as_bytes());
        }
        let output = child.wait_with_output()?;
        if output.status.success() {
            return Ok(());
        }
        Err(Failure::File {
            detail: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        })
    }
}

/// A new computer has another key, and the server knows only the old one.
fn steps_to_server(server: &Server) -> Vec<Step> {
    let port = server.port.to_string();
    let vars = [
        ("host", server.host.as_str()),
        ("port", &port),
        ("user", &server.user),
    ];
    let place = quote(&format!("{}@{}", server.user, server.host));
    vec![
        Step {
            what: t_with("sheet_step_server", &vars),
            command: None,
        },
        Step {
            what: t("sheet_step_key").to_string(),
            command: Some(format!(
                "ssh-keygen -t ed25519 && ssh-copy-id -p {port} {place}"
            )),
        },
    ]
}

/// Cuts the sentences at 76 columns, which fits a page in the font of `lp`.
/// Indented lines are the address, the password and the commands: cutting
/// those would change them.
fn wrap(text: &str) -> String {
    const WIDTH: usize = 76;
    let mut wrapped = String::new();
    for line in text.lines() {
        let mut width = 0;
        for word in line.split_inclusive(' ') {
            let length = word.chars().count();
            if width > 0
                && width + word.trim_end().chars().count() > WIDTH
                && !line.starts_with(' ')
            {
                wrapped.truncate(wrapped.trim_end().len());
                wrapped.push('\n');
                width = 0;
            }
            wrapped.push_str(word);
            width += length;
        }
        wrapped.push('\n');
    }
    wrapped
}

/// Quotes an address for a shell, when it needs it.
pub fn quote(address: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+:@".contains(c);
    if address.chars().all(plain) {
        address.to_string()
    } else if cfg!(windows) {
        format!("\"{address}\"")
    } else {
        format!("'{}'", address.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::address::Address;
    use crate::engine::settings::DiskKind;

    fn sheet(address: impl Into<Address>) -> Sheet {
        let destination = Destination {
            id: "d".into(),
            name: "Blue disk".into(),
            address: address.into(),
            disk: DiskKind::Removable,
            added: jiff::Timestamp::UNIX_EPOCH,
            repository: None,
            sheet_confirmed: false,
            practice: Default::default(),
            volume: None,
        };
        let password = Password::typed("ab2c-de3f").unwrap();
        Sheet::new(
            &destination,
            password,
            &"2026-12-22T18:00[UTC]".parse().unwrap(),
        )
    }

    #[test]
    fn the_text_has_the_address_the_password_and_the_commands() {
        let text = sheet("/mnt/disk/Providence").text();

        assert!(text.contains("\n    /mnt/disk/Providence\n"));
        assert!(text.contains("\n    ab2c-de3f\n"));
        assert!(text.contains("    restic -r /mnt/disk/Providence snapshots\n"));
        assert!(text.contains("restore latest --verify --target "));
        assert!(text.contains("2026-12-22"));
        assert!(
            text.lines()
                .all(|line| line.starts_with(' ') || line.chars().count() <= 76)
        );
    }

    /// ssh asks about it at the first connection, which is the one with this command.
    #[test]
    fn the_fingerprint_of_a_server_comes_before_the_first_connection() {
        let server = Server::parse("ada@nas:2222", "", "copies").unwrap();
        let fingerprint = "SHA256:57U+/5R4OBxwm/VQ0WRuNJVkWBVLtjHd5Wtj2aPCfOA";
        let text = sheet(server).with_fingerprint(fingerprint).text();
        let at = |words: &str| text.find(words).unwrap();
        assert!(at(fingerprint) < at("ssh-copy-id -p 2222"));
    }

    #[cfg(unix)]
    #[test]
    fn an_address_with_spaces_and_quotes_is_quoted() {
        let step = &sheet("/run/media/ada/Ada's disk/x").steps[2];
        assert_eq!(
            step.command.as_deref(),
            Some(r"restic -r '/run/media/ada/Ada'\''s disk/x' snapshots")
        );
    }

    #[cfg(unix)]
    #[test]
    fn printing_goes_through_a_pipe_and_reports_a_refusal() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let path = folder.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let out = folder.path().join("printed");
        let good = script(
            "lp",
            &format!("echo \"$@\" > '{0}'; cat >> '{0}'", out.display()),
        );
        let bad = script("lp-bad", "echo 'lp: no default destination' >&2; exit 1");

        sheet("/mnt/x").print_with(&good).unwrap();
        let printed = std::fs::read_to_string(out).unwrap();
        assert!(printed.starts_with("-t Providence\n"));
        assert!(printed.contains("ab2c-de3f"));

        assert_eq!(
            sheet("/mnt/x").print_with(&bad),
            Err(Failure::File {
                detail: "lp: no default destination".into()
            })
        );
    }
}
