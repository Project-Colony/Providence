//! Are the files safe? The answer for the window and for `providence status`.
//!
//! It is worked out from the history at the moment of asking, so a timer that
//! died still ends in "late" here, where no notification can come from it.

use super::due::{self, State, Verdict};
use super::failure::Failure;
use super::history::{Copy, History, Task};
use super::places::Places;
use super::progress::{self, Activity};
use super::repository;
use super::run::Heartbeat;
use super::schedule::{Schedule, TimerState};
use super::settings::{Destination, Settings};
use jiff::civil::Date;
use jiff::{Timestamp, ZonedDateTime};
use serde::Serialize;

/// Everything at once, read from the disk.
#[derive(Debug, Clone)]
pub struct Status {
    pub settings: Settings,
    pub history: History,
    pub activity: Activity,
    pub timer: TimerState,
    pub last_pass: Option<Timestamp>,
    /// One per ready destination, in the order of the settings.
    pub destinations: Vec<DestinationStatus>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DestinationStatus {
    pub destination: Destination,
    pub verdict: Verdict,
    /// The last copy that was made, and when. Without the losses of files the
    /// user accepted.
    pub last_copy: Option<(Timestamp, Copy)>,
    /// `None` for a removable disk.
    pub next_copy: Option<Date>,
    pub last_restore_test: Option<Timestamp>,
    pub last_read_check: Option<Timestamp>,
}

impl DestinationStatus {
    /// One for each destination that receives copies.
    pub fn all(settings: &Settings, history: &History, now: &ZonedDateTime) -> Vec<Self> {
        let folders = repository::expected(settings);
        settings
            .destinations
            .iter()
            .filter(|destination| destination.is_ready())
            .map(|one| Self::new(one, history, settings, &folders, now))
            .collect()
    }

    fn new(
        destination: &Destination,
        history: &History,
        settings: &Settings,
        folders: &[String],
        now: &ZonedDateTime,
    ) -> Self {
        let id = &destination.id;
        let last = |task| history.last_success(id, task).map(|entry| entry.ended);
        Self {
            verdict: due::verdict(destination, history, folders, now),
            last_copy: history.last_copy(id).map(|(at, copy)| {
                let mut copy = copy.clone();
                copy.drops
                    .retain(|drop| !drop.is_accepted(&settings.accepted_drops));
                (at, copy)
            }),
            next_copy: due::next_copy(destination, history, folders, now),
            last_restore_test: last(Task::RestoreTest),
            last_read_check: last(Task::ReadCheck),
            destination: destination.clone(),
        }
    }

    /// The last copy was made but calls for a look: files that could not be
    /// read, a folder that is gone or lost most of its files.
    pub fn needs_attention(&self) -> bool {
        self.last_copy
            .as_ref()
            .is_some_and(|(_, copy)| copy.is_partial() || !copy.drops.is_empty())
    }
}

impl Status {
    /// Writes nothing. An error means that the settings or the history exist
    /// and cannot be read.
    pub fn read(places: &Places, now: &ZonedDateTime) -> Result<Self, Failure> {
        let timer = Schedule::of_user()?.state();
        Self::with_timer(places, now, timer)
    }

    fn with_timer(
        places: &Places,
        now: &ZonedDateTime,
        timer: TimerState,
    ) -> Result<Self, Failure> {
        let settings = Settings::load(places)?;
        let mut history: History = super::files::read(&places.history())?;
        let activity = progress::activity(places);
        if let Activity::CutShort(running) = &activity {
            history.add(running.clone().cut_short());
        }
        let destinations = DestinationStatus::all(&settings, &history, now);

        Ok(Self {
            // The next pass writes a new one if this one is damaged.
            last_pass: Heartbeat::load(places).unwrap_or_default().last_pass,
            settings,
            history,
            activity,
            timer,
            destinations,
        })
    }

    /// The worst state of all destinations. `None` before the setup is done.
    pub fn state(&self) -> Option<State> {
        if !self.settings.is_ready() {
            return None;
        }
        self.destinations
            .iter()
            .map(|status| status.verdict.state)
            .max()
    }

    /// Does the last copy of a destination call for a look?
    pub fn needs_attention(&self) -> bool {
        self.destinations
            .iter()
            .any(DestinationStatus::needs_attention)
    }

    /// What `providence status` prints.
    pub fn report(&self) -> Report<'_> {
        Report {
            state: self
                .state()
                .map_or(ReportState::NotSetUp, ReportState::Known),
            needs_attention: self.needs_attention(),
            copying: matches!(self.activity, Activity::Running(_)),
            timer: self.timer,
            last_pass: self.last_pass,
            destinations: self
                .destinations
                .iter()
                .map(|status| {
                    let copy = status.last_copy.as_ref();
                    ReportDestination {
                        name: &status.destination.name,
                        path: status.destination.path.display().to_string(),
                        state: status.verdict.state,
                        reason: status.verdict.reason.as_ref(),
                        last_copy: copy.map(|(at, _)| *at),
                        next_copy: status.next_copy,
                        files: copy.map_or(0, |(_, copy)| copy.files),
                        unread_files: copy.map_or(0, |(_, copy)| copy.unread_count),
                        missing_folders: copy.map_or(&[], |(_, copy)| &copy.missing),
                        folders_not_copied: copy
                            .iter()
                            .flat_map(|(_, copy)| &copy.nothing_from)
                            .chain(&status.verdict.not_copied)
                            .map(String::as_str)
                            .collect(),
                        folders_that_shrank: copy
                            .iter()
                            .flat_map(|(_, copy)| &copy.drops)
                            .map(|drop| drop.path.as_str())
                            .collect(),
                        last_restore_test: status.last_restore_test,
                        last_read_check: status.last_read_check,
                    }
                })
                .collect(),
        }
    }
}

/// The JSON of `providence status`. Scripts read it: fields may be added, not
/// renamed.
#[derive(Debug, Serialize)]
pub struct Report<'a> {
    state: ReportState,
    /// Something is missing from the last copy, even if it is up to date.
    needs_attention: bool,
    copying: bool,
    timer: TimerState,
    last_pass: Option<Timestamp>,
    destinations: Vec<ReportDestination<'a>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum ReportState {
    NotSetUp,
    #[serde(untagged)]
    Known(State),
}

#[derive(Debug, Serialize)]
struct ReportDestination<'a> {
    name: &'a str,
    path: String,
    state: State,
    reason: Option<&'a Failure>,
    last_copy: Option<Timestamp>,
    next_copy: Option<Date>,
    files: u64,
    unread_files: u64,
    missing_folders: &'a [String],
    folders_not_copied: Vec<&'a str>,
    folders_that_shrank: Vec<&'a str>,
    last_restore_test: Option<Timestamp>,
    last_read_check: Option<Timestamp>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::history::tests::entry;
    use crate::engine::history::{Drop, Outcome};
    use crate::engine::progress::Reporter;
    use crate::engine::settings::DiskKind;

    #[test]
    fn the_report_has_the_worst_state_and_the_details() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let now: ZonedDateTime = "2026-12-10T12:00[UTC]".parse().unwrap();
        let report = || {
            let status = Status::with_timer(&places, &now, TimerState::Active).unwrap();
            serde_json::to_value(status.report()).unwrap()
        };
        assert_eq!(report()["state"], "not_set_up");

        let destination = |id: &str| Destination {
            id: id.into(),
            name: id.into(),
            path: "/mnt/disk".into(),
            disk: DiskKind::AlwaysPlugged,
            added: "2026-12-01T00:00:00Z".parse().unwrap(),
            repository: Some("r".into()),
            sheet_confirmed: true,
        };
        let settings = Settings {
            folders: vec!["/home/lin/Docs".into()],
            destinations: vec![destination("d"), destination("never")],
            ..Settings::default()
        };
        settings.save(&places).unwrap();
        let mut history = History::default();
        history.add(entry(
            "2026-12-10T08:00:00Z",
            Task::Copy,
            Outcome::Copied(Copy {
                unread_count: 3,
                drops: vec![Drop {
                    path: "/home/lin/Docs".into(),
                    before: 10,
                    after: 1,
                    since: "2026-12-10T08:00:00Z".parse().unwrap(),
                }],
                ..Copy::default()
            }),
        ));
        history.save(&places).unwrap();

        let json = report();
        assert_eq!(json["state"], "late");
        assert_eq!(json["needs_attention"], true);
        assert_eq!(json["timer"], "active");
        assert_eq!(json["destinations"][0]["state"], "up_to_date");
        assert_eq!(json["destinations"][0]["unread_files"], 3);
        assert_eq!(json["destinations"][0]["next_copy"], "2026-12-11");
        assert_eq!(
            json["destinations"][0]["folders_that_shrank"][0],
            "/home/lin/Docs"
        );
        assert_eq!(json["destinations"][1]["state"], "late");

        // What the user accepted is no news any more.
        let drops = [("/home/lin/Docs".to_string(), now.timestamp())];
        Settings {
            accepted_drops: drops.into(),
            ..settings
        }
        .save(&places)
        .unwrap();
        let shrank = report()["destinations"][0]["folders_that_shrank"].clone();
        assert_eq!(shrank, serde_json::json!([]));
    }

    #[test]
    fn a_task_whose_process_vanished_is_reported() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        Settings {
            folders: vec!["/a".into()],
            destinations: vec![Destination {
                id: "d".into(),
                name: "d".into(),
                path: "/mnt/disk".into(),
                disk: DiskKind::AlwaysPlugged,
                added: "2026-12-10T00:00:00Z".parse().unwrap(),
                repository: Some("r".into()),
                sheet_confirmed: true,
            }],
            ..Settings::default()
        }
        .save(&places)
        .unwrap();
        let started = "2026-12-10T08:00:00Z".parse().unwrap();
        let _killed = Reporter::start(&places, "d", Task::Copy, started);

        let now = "2026-12-10T12:00[UTC]".parse().unwrap();
        let status = Status::with_timer(&places, &now, TimerState::Active).unwrap();

        assert!(matches!(status.activity, Activity::CutShort(_)));
        assert_eq!(status.state(), Some(State::Waiting));
        assert_eq!(
            status.destinations[0].verdict.reason,
            Some(Failure::Interrupted)
        );
        assert!(!places.history().exists(), "reading writes nothing");
    }
}
