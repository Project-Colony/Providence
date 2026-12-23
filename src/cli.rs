//! The command line: `providence run`, `providence status` and the options.

use crate::engine::due::State;
use crate::engine::run::{self, Pass, Session};
use crate::engine::status::Status;
use crate::engine::{Failure, Places, keyring, notice, playing};
use crate::i18n::{self, t_with};
use crate::{NAME, logging, preferences, wording};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Command {
    Window,
    /// The window, on the versions of a file or on a folder.
    Show(PathBuf),
    Run,
    Status,
    Version,
    Help,
    Unknown(String),
}

fn parse(mut arguments: impl Iterator<Item = OsString>) -> Command {
    let Some(first) = arguments.next() else {
        return Command::Window;
    };
    if first == "show" {
        // The path may be any bytes, and may begin with a dash.
        return match (arguments.next(), arguments.next()) {
            (Some(path), None) if !path.is_empty() => Command::Show(path.into()),
            (Some(_), Some(extra)) => Command::Unknown(extra.to_string_lossy().into_owned()),
            _ => Command::Unknown("show".to_string()),
        };
    }
    let command = match first.to_str() {
        Some("run") => Command::Run,
        Some("status") => Command::Status,
        Some("-V" | "--version") => return Command::Version,
        Some("-h" | "--help") => return Command::Help,
        _ => return Command::Unknown(first.to_string_lossy().into_owned()),
    };
    match arguments.next() {
        Some(extra) => Command::Unknown(extra.to_string_lossy().into_owned()),
        None => command,
    }
}

/// Exactly `<binary> X.Y.Z`: the release workflow smoke-tests it.
pub const VERSION_LINE: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"));

fn usage() -> String {
    t_with("usage", &[("bin", env!("CARGO_PKG_NAME")), ("name", NAME)])
}

/// What is left to do once the arguments were read.
pub enum Answer {
    Done(ExitCode),
    /// Open the window, and show this file in it.
    Window(Option<PathBuf>),
}

/// Does what the arguments ask, except for the window.
pub fn answer(arguments: impl Iterator<Item = OsString>) -> Answer {
    let command = parse(arguments);
    #[cfg(windows)]
    if !matches!(command, Command::Window | Command::Show(_)) {
        attach_parent_console();
    }
    Answer::Done(match command {
        Command::Window => return Answer::Window(None),
        Command::Show(path) => {
            // The window may belong to another process, in another folder.
            let path = std::path::absolute(&path).unwrap_or(path);
            return Answer::Window(Some(path));
        }
        Command::Run => {
            speak_the_chosen_language();
            logging::init(logging::Log::Run);
            exit_code_of_run(run())
        }
        Command::Status => {
            speak_the_chosen_language();
            status().unwrap_or_else(|failure| {
                eprintln!("{}", describe(&failure));
                ExitCode::FAILURE
            })
        }
        Command::Version => {
            println!("{VERSION_LINE}");
            ExitCode::SUCCESS
        }
        Command::Help => {
            println!("{VERSION_LINE}\n\n{}", usage());
            ExitCode::SUCCESS
        }
        Command::Unknown(argument) => {
            eprintln!(
                "{}\n\n{}",
                t_with("unknown_argument", &[("arg", &argument)]),
                usage()
            );
            ExitCode::from(2)
        }
    })
}

/// The notifications and the messages follow Preferences, like the window.
fn speak_the_chosen_language() {
    if let Some(Ok(prefs)) = preferences::file_path().map(|path| preferences::load(&path)) {
        i18n::set_locale(prefs.language.locale());
    }
}

fn run() -> Result<Pass, Failure> {
    keyring::connect();
    let session = Session {
        notify: &notice::show,
        is_playing: &playing::is_playing,
    };
    run::run(&Places::of_user()?, session)
}

fn exit_code_of_run(result: Result<Pass, Failure>) -> ExitCode {
    match result {
        Ok(Pass::Fine | Pass::AlreadyRunning) => ExitCode::SUCCESS,
        Ok(Pass::Failed) => ExitCode::FAILURE,
        Err(failure) => {
            tracing::error!("{}", describe(&failure));
            ExitCode::FAILURE
        }
    }
}

/// Prints the state as JSON. The exit code tells it to a script that reads
/// nothing else; 1 and 2 keep their usual meaning of an error.
fn status() -> Result<ExitCode, Failure> {
    let status = Status::read(&Places::of_user()?, &jiff::ZonedDateTime::now())?;
    let json = serde_json::to_string_pretty(&status.report()).map_err(|error| Failure::File {
        detail: error.to_string(),
    })?;
    println!("{json}");
    Ok(ExitCode::from(code_of(
        status.state(),
        status.needs_attention(),
    )))
}

fn code_of(state: Option<State>, needs_attention: bool) -> u8 {
    match state {
        // The copy is made, without all the files.
        Some(State::UpToDate) if needs_attention => 14,
        Some(State::UpToDate) => 0,
        Some(State::Waiting) => 10,
        Some(State::Late) => 11,
        Some(State::Failed) => 12,
        None => 13,
    }
}

fn describe(failure: &Failure) -> String {
    let explanation = wording::explain(failure);
    let detail = explanation.detail.map(|detail| format!("\n{detail}"));
    format!(
        "{} {}{}",
        explanation.what,
        explanation.todo,
        detail.unwrap_or_default()
    )
}

/// A windowed build starts with no console, so the text of `--version`,
/// `--help` or an error would show nowhere even when a terminal started it.
/// This borrows that terminal's console. Output redirected to a file or a pipe
/// still goes there. Not for a normal launch: a process attached to a console
/// ends with it.
#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;

    // SAFETY: AttachConsole takes a process ID and touches nothing in this
    // process's memory. Its only failure, no console to attach to, is ignored
    // on purpose.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(arguments: &[&str]) -> Command {
        parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn a_copy_without_all_the_files_is_not_a_plain_success() {
        assert_eq!(code_of(Some(State::UpToDate), false), 0);
        assert_eq!(code_of(Some(State::UpToDate), true), 14);
        assert_eq!(code_of(Some(State::Failed), true), 12, "the worst one");
    }

    #[test]
    fn only_the_known_arguments_are_accepted() {
        assert_eq!(read(&[]), Command::Window);
        assert_eq!(read(&["run"]), Command::Run);
        assert_eq!(read(&["status"]), Command::Status);
        assert_eq!(read(&["--version"]), Command::Version);
        assert_eq!(read(&["-V"]), Command::Version);
        assert_eq!(read(&["--help"]), Command::Help);
        assert_eq!(read(&["-h"]), Command::Help);
        assert_eq!(read(&["--nope"]), Command::Unknown("--nope".into()));
        assert_eq!(read(&["run", "now"]), Command::Unknown("now".into()));
        assert_eq!(
            read(&["file.txt", "--version"]),
            Command::Unknown("file.txt".into())
        );
        assert_eq!(read(&[""]), Command::Unknown(String::new()));
        assert_eq!(read(&["show", "-n"]), Command::Show("-n".into()));
        for wrong in [&["show"][..], &["show", ""], &["show", "a", "b"]] {
            assert!(matches!(read(wrong), Command::Unknown(_)), "{wrong:?}");
        }
    }
}
