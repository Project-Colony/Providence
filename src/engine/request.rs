//! What the window asks of the process that copies: do this now, or stop.
//!
//! systemd starts a service without arguments, so the request waits in a
//! folder where the next pass finds it, one empty file per request.

use super::failure::Failure;
use super::files;
use super::history::Task;
use super::places::Places;
use super::schedule::Schedule;
use std::fs;
use std::io;
use std::process::{Command, Stdio};
use std::thread;

/// Something to do at one destination, due or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Do(Task),
    /// A copy, and then the disk may be taken away.
    CopyAndEject,
}

/// Everything that was asked for since the last look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    requests: Vec<(String, Request)>,
    /// Another pass wanted to start: something changed.
    again: bool,
}

impl Asked {
    pub fn is_empty(&self) -> bool {
        self.requests.is_empty() && !self.again
    }

    pub fn has(&self, destination: &str, task: Task) -> bool {
        self.contains(destination, Request::Do(task))
            || (task == Task::Copy && self.must_eject(destination))
    }

    pub fn must_eject(&self, destination: &str) -> bool {
        self.contains(destination, Request::CopyAndEject)
    }

    fn contains(&self, destination: &str, request: Request) -> bool {
        let mut all = self.requests.iter();
        all.any(|(other, asked)| other == destination && *asked == request)
    }
}

/// The file that asks for one more pass.
const AGAIN: &str = "again";

/// Asks for something. The pass under way, or the next one, does it.
pub fn ask(places: &Places, destination: &str, request: Request) -> io::Result<()> {
    leave(places, &file_name(destination, request))
}

/// Asks the pass under way to look once more at what is due when it has ended.
/// It may be past the disk that was just plugged in.
pub fn ask_again(places: &Places) -> io::Result<()> {
    leave(places, AGAIN)
}

fn leave(places: &Places, name: &str) -> io::Result<()> {
    fs::create_dir_all(places.requests())?;
    fs::File::create(places.requests().join(name)).map(drop)
}

/// Asks for something and starts a pass for it now. Closing the window does not
/// stop that pass.
pub fn start(places: &Places, destination: &str, request: Request) -> Result<(), Failure> {
    ask(places, destination, request)?;

    let schedule = Schedule::of_user()?;
    if schedule.start_now() {
        return Ok(());
    }
    // No systemd, or the schedule is off: the same command without it.
    let mut pass = Command::new(schedule.program)
        .arg("run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::spawn(move || pass.wait());
    Ok(())
}

/// Asks the running pass to stop. What restic already sent is kept, and the
/// next copy goes on from there.
pub fn stop(places: &Places) -> io::Result<()> {
    fs::File::create(places.stop()).map(drop)
}

/// The requests made since the last call.
pub fn take(places: &Places) -> io::Result<Asked> {
    let folder = match fs::read_dir(places.requests()) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Asked::default()),
        folder => folder?,
    };
    let mut asked = Asked::default();
    for entry in folder {
        let entry = entry?;
        let name = entry.file_name();
        asked.again |= name == AGAIN;
        asked.requests.extend(parse(&name.to_string_lossy()));
        files::remove(&entry.path())?;
    }
    Ok(asked)
}

const ALL: [Request; 4] = [
    Request::Do(Task::Copy),
    Request::Do(Task::RestoreTest),
    Request::Do(Task::ReadCheck),
    Request::CopyAndEject,
];

fn word(request: Request) -> &'static str {
    match request {
        Request::Do(Task::Copy) => "copy",
        Request::Do(Task::RestoreTest) => "restore-test",
        Request::Do(Task::ReadCheck) => "read-check",
        Request::CopyAndEject => "eject",
    }
}

fn file_name(destination: &str, request: Request) -> String {
    format!("{destination}.{}", word(request))
}

fn parse(file_name: &str) -> Option<(String, Request)> {
    let (destination, asked) = file_name.split_once('.')?;
    let request = ALL.into_iter().find(|one| word(*one) == asked)?;
    Some((destination.to_string(), request))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_taken_once() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        assert!(take(&places).unwrap().is_empty());

        ask(&places, "ab12", Request::Do(Task::ReadCheck)).unwrap();
        ask(&places, "cd34", Request::CopyAndEject).unwrap();
        fs::write(places.requests().join("ab12.nonsense"), "").unwrap();
        let asked = take(&places).unwrap();
        assert!(asked.has("ab12", Task::ReadCheck) && !asked.has("ab12", Task::Copy));
        assert!(asked.has("cd34", Task::Copy) && asked.must_eject("cd34"));
        assert_eq!((asked.requests.len(), asked.again), (2, false));
        assert!(take(&places).unwrap().is_empty());

        ask_again(&places).unwrap();
        let asked = take(&places).unwrap();
        assert!(!asked.is_empty() && !asked.has("ab12", Task::Copy));
    }
}
