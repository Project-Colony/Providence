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

/// Asks for a task, due or not. The pass under way, or the next one, does it.
pub fn ask(places: &Places, destination: &str, task: Task) -> io::Result<()> {
    fs::create_dir_all(places.requests())?;
    fs::File::create(places.requests().join(file_name(destination, task))).map(drop)
}

/// Asks for a task and starts a pass for it now. Closing the window does not
/// stop that pass.
pub fn start(places: &Places, destination: &str, task: Task) -> Result<(), Failure> {
    ask(places, destination, task)?;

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

/// The requests made since the last call, as (destination, task).
pub fn take(places: &Places) -> io::Result<Vec<(String, Task)>> {
    let folder = match fs::read_dir(places.requests()) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        folder => folder?,
    };
    let mut requests = Vec::new();
    for entry in folder {
        let entry = entry?;
        if let Some(request) = parse(&entry.file_name().to_string_lossy()) {
            requests.push(request);
        }
        files::remove(&entry.path())?;
    }
    Ok(requests)
}

fn word(task: Task) -> &'static str {
    match task {
        Task::Copy => "copy",
        Task::RestoreTest => "restore-test",
        Task::ReadCheck => "read-check",
    }
}

fn file_name(destination: &str, task: Task) -> String {
    format!("{destination}.{}", word(task))
}

fn parse(file_name: &str) -> Option<(String, Task)> {
    let (destination, asked) = file_name.split_once('.')?;
    let task = [Task::Copy, Task::RestoreTest, Task::ReadCheck]
        .into_iter()
        .find(|task| word(*task) == asked)?;
    Some((destination.to_string(), task))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_taken_once() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        assert_eq!(take(&places).unwrap(), []);

        ask(&places, "ab12", Task::ReadCheck).unwrap();
        fs::write(places.requests().join("ab12.nonsense"), "").unwrap();
        assert_eq!(
            take(&places).unwrap(),
            [("ab12".to_string(), Task::ReadCheck)]
        );
        assert_eq!(take(&places).unwrap(), []);
    }
}
