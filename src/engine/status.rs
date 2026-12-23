//! Are the files safe? The answer for the window and for `providence status`.
//!
//! It is worked out from the history at the moment of asking, so a timer that
//! died still ends in "late" here, where no notification can come from it.

use super::cleaning::{Agreed, Leaving};
use super::due::{self, State, Verdict};
use super::failure::Failure;
use super::history::{Copy, Different, History, Task};
use super::places::Places;
use super::presence::{self, Gone, Presence};
use super::progress::{self, Activity};
use super::run::{Departure, Heartbeat};
use super::schedule::{Schedule, TimerState};
use super::settings::{Destination, Settings};
use super::sources;
use super::unread;
use super::uptime::Awake;
use super::volume::Devices;
use jiff::civil::Date;
use jiff::{Timestamp, ZonedDateTime};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

/// Everything at once, read from the disk.
#[derive(Debug, Clone)]
pub struct Status {
    pub settings: Settings,
    /// Without the copies that are no longer in their repository.
    pub history: History,
    pub activity: Activity,
    pub timer: TimerState,
    pub last_pass: Option<Timestamp>,
    /// The timer has missed its passes while this computer was on.
    pub silent: bool,
    /// One per ready destination, in the order of the settings.
    pub destinations: Vec<DestinationStatus>,
    /// The copies that wait for the end of a game, by destination.
    pub put_off: BTreeMap<String, Timestamp>,
    /// How each disk was left after its last copy.
    pub left: BTreeMap<String, Departure>,
    /// The copies the user agreed to remove, by destination.
    pub cleaning: BTreeMap<String, Agreed>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DestinationStatus {
    pub destination: Destination,
    pub verdict: Verdict,
    /// The last copy that was made, and when. Without the losses, the changes
    /// and the unread files the user accepted.
    pub last_copy: Option<(Timestamp, Copy)>,
    /// Copies were made there from here, even if none is left.
    pub had_copies: bool,
    /// `None` for a removable disk.
    pub next_copy: Option<Date>,
    pub last_restore_test: Option<Timestamp>,
    pub last_read_check: Option<Timestamp>,
    /// The last time the repository was opened, from here or by a pass.
    pub last_seen: Option<Timestamp>,
    /// The copies that disappeared from the disk. Not those the user knows
    /// about.
    pub gone: Vec<Gone>,
    /// The numbers of those Providence removed to make room.
    pub removed: HashSet<String>,
    /// The files whose content changed behind their dates. Not those the user
    /// finds normal.
    pub different: Vec<Different>,
}

impl DestinationStatus {
    /// One for each destination that receives copies, from what was done there
    /// and what was last seen there.
    pub fn all(
        settings: &Settings,
        history: &History,
        looks: &BTreeMap<String, Presence>,
        now: &ZonedDateTime,
    ) -> Vec<Self> {
        let folders = sources::expected(settings);
        let all = history;
        let history = presence::still_there(history, looks);
        settings
            .destinations
            .iter()
            .filter(|destination| destination.is_ready())
            .map(|one| {
                let look = looks.get(&one.id);
                Self {
                    had_copies: all.last_copy(&one.id).is_some(),
                    ..Self::new(one, &history, look, settings, &folders, now)
                }
            })
            .collect()
    }

    fn new(
        destination: &Destination,
        history: &History,
        look: Option<&Presence>,
        settings: &Settings,
        folders: &[String],
        now: &ZonedDateTime,
    ) -> Self {
        let id = &destination.id;
        let last = |task| history.last_success(id, task).map(|entry| entry.ended);
        // Each task opened the repository. Version 0.1.0 wrote nothing else.
        let worked = [
            Task::Copy,
            Task::RestoreTest,
            Task::ReadCheck,
            Task::Cleaning,
        ]
        .into_iter()
        .filter_map(last)
        .max();
        Self {
            last_seen: look.map(|look| look.seen).max(worked),
            gone: look.map_or_else(Vec::new, |look| look.news(settings)),
            removed: look
                .iter()
                .flat_map(|look| &look.gone)
                .filter(|one| one.by_us)
                .map(|one| one.snapshot.clone())
                .collect(),
            different: history
                .different(id)
                .iter()
                .filter(|one| !one.is_accepted(&settings.accepted_changes))
                .cloned()
                .collect(),
            verdict: due::verdict(destination, history, folders, now),
            last_copy: history.last_copy(id).map(|(at, copy)| {
                let mut copy = copy.clone();
                copy.drops
                    .retain(|drop| !drop.is_accepted(&settings.accepted_drops));
                copy.upheavals
                    .retain(|one| !one.is_accepted(&settings.accepted_upheavals));
                unread::settle(&mut copy, settings);
                (at, copy)
            }),
            had_copies: history.last_copy(id).is_some(),
            next_copy: due::next_copy(destination, history, folders, now),
            last_restore_test: last(Task::RestoreTest),
            last_read_check: last(Task::ReadCheck),
            destination: destination.clone(),
        }
    }

    /// The last copy is recent, and nothing is wrong with what it holds or with
    /// the copies before it.
    pub fn is_safe(&self) -> bool {
        self.verdict.state == State::UpToDate && !self.needs_attention()
    }

    /// The last copy was made but calls for a look: files that could not be
    /// read, a folder that is gone or lost most of its files, older copies that
    /// disappeared, files that changed behind their dates.
    pub fn needs_attention(&self) -> bool {
        let is_partial =
            |copy: &Copy| copy.is_partial() || !copy.drops.is_empty() || !copy.upheavals.is_empty();
        !self.gone.is_empty()
            || !self.different.is_empty()
            || self
                .last_copy
                .as_ref()
                .is_some_and(|(_, copy)| is_partial(copy))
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
        let mut settings = Settings::load(places)?;
        Devices::default().follow(&mut settings);
        let mut history: History = super::files::read(&places.history())?;
        let activity = progress::activity(places);
        if let Activity::CutShort(running) = &activity
            && let Some(entry) = running.clone().cut_short()
        {
            history.add(entry);
        }
        let looks = presence::of_all(places, &settings);
        let destinations = DestinationStatus::all(&settings, &history, &looks, now);
        // The next pass writes a new one if this one is damaged.
        let heartbeat = Heartbeat::load(places).unwrap_or_default();

        Ok(Self {
            // A first copy may take half a day, and is one pass.
            silent: !matches!(activity, Activity::Running(_))
                && heartbeat.is_silent(now.timestamp(), Awake::now().as_ref()),
            last_pass: heartbeat.last_pass,
            cleaning: settings
                .destinations
                .iter()
                .filter_map(|one| Some((one.id.clone(), Agreed::load(places, &one.id)?)))
                .collect(),
            put_off: heartbeat.put_off,
            left: heartbeat.left,
            history: presence::still_there(&history, &looks),
            settings,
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

    /// What the user agreed to remove, disk by disk.
    pub fn agreed(&self) -> impl Iterator<Item = (&Destination, &Agreed)> {
        let all = self.destinations.iter().map(|one| &one.destination);
        all.filter_map(|one| Some((one, self.cleaning.get(&one.id)?)))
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
                        path: status.destination.address.to_string(),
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
                        folders_changed_at_once: copy
                            .iter()
                            .flat_map(|(_, copy)| &copy.upheavals)
                            .map(|one| one.path.as_str())
                            .collect(),
                        waits_for_game: self.put_off.contains_key(&status.destination.id),
                        last_restore_test: status.last_restore_test,
                        last_read_check: status.last_read_check,
                        last_seen: status.last_seen,
                        copies_to_remove: self.cleaning.get(&status.destination.id).map_or(
                            0,
                            |agreed| {
                                let is_left =
                                    |one: &&Leaving| !status.removed.contains(&one.snapshot);
                                agreed.copies.iter().filter(is_left).count() as u64
                            },
                        ),
                        missing_copies: status.gone.len() as u64,
                        files_changed_behind_their_dates: status
                            .different
                            .iter()
                            .map(|one| one.path.as_str())
                            .collect(),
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
    folders_changed_at_once: Vec<&'a str>,
    waits_for_game: bool,
    last_restore_test: Option<Timestamp>,
    last_read_check: Option<Timestamp>,
    last_seen: Option<Timestamp>,
    missing_copies: u64,
    copies_to_remove: u64,
    files_changed_behind_their_dates: Vec<&'a str>,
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
            address: "/mnt/disk".into(),
            disk: DiskKind::AlwaysPlugged,
            added: "2026-12-01T00:00:00Z".parse().unwrap(),
            repository: Some("r".into()),
            sheet_confirmed: true,
            practice: Default::default(),
            volume: None,
        };
        let settings = Settings {
            folders: vec!["/home/ada/Docs".into()],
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
                    path: "/home/ada/Docs".into(),
                    before: 10,
                    after: 1,
                    since: "2026-12-10T08:00:00Z".parse().unwrap(),
                    game: None,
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
            "/home/ada/Docs"
        );
        assert_eq!(json["destinations"][1]["state"], "late");

        // What the user accepted is no news any more.
        let drops = [("/home/ada/Docs".to_string(), now.timestamp())];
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
                address: "/mnt/disk".into(),
                disk: DiskKind::AlwaysPlugged,
                added: "2026-12-10T00:00:00Z".parse().unwrap(),
                repository: Some("r".into()),
                sheet_confirmed: true,
                practice: Default::default(),
                volume: None,
            }],
            ..Settings::default()
        }
        .save(&places)
        .unwrap();
        let started = "2026-12-10T08:00:00Z".parse().unwrap();
        let _killed = Reporter::start(&places, "d", Some(Task::Copy), started);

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

    /// Byte for byte what 0.1.0 wrote.
    #[test]
    fn the_files_of_the_first_version_still_open() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let write = |path: std::path::PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            places.settings(),
            r#"{"folders":["/home/ada/Docs"],"exclusions":["*.iso"],"skip_caches":true,
                "seen_caches":[],"accepted_drops":{"/home/ada/Docs":"2026-12-05T10:00:00Z"},
                "destinations":[{"id":"d","name":"Disk","path":"/mnt/disk/Providence",
                "disk":"always_plugged","added":"2026-12-01T00:00:00Z","repository":"r",
                "sheet_confirmed":true}],"restic":null,"automatic":true}"#,
        );
        write(
            places.history(),
            r#"[{"destination":"d","task":"copy","started":"2026-12-09T08:00:00Z",
                "ended":"2026-12-09T08:01:00Z","outcome":{"copied":{"snapshot":"s","files":4,
                "bytes":10,"changed_files":1,"added_bytes":5,
                "folders":[{"path":"/home/ada/Docs","files":4,"bytes":10}],"unread":["/home/ada/Docs/lock"],
                "unread_count":1,"missing":[],"nothing_from":[],"drops":[]}},"attempts":1},
                {"destination":"d","task":"restore_test","started":"2026-12-10T08:00:00Z",
                "ended":"2026-12-10T08:01:00Z","outcome":{"tested":{"files":4,"bytes":10,
                "compared":4}},"attempts":1},
                {"destination":"d","task":"read_check","started":"2026-12-10T08:02:00Z",
                "ended":"2026-12-10T08:03:00Z","outcome":{"checked":{"part":1}},"attempts":1},
                {"destination":"d","task":"restore_test","started":"2026-12-10T09:00:00Z",
                "ended":"2026-12-10T09:01:00Z","outcome":{"failed":{"kind":"different",
                "files":["/home/ada/Docs/a"]}},"attempts":1}]"#,
        );
        write(
            places.heartbeat(),
            r#"{"last_pass":"2026-12-10T11:30:00Z","notified":{"d":"2026-12-10T09:01:00Z"},"warned":{}}"#,
        );

        let now: ZonedDateTime = "2026-12-10T12:00[UTC]".parse().unwrap();
        let status = Status::with_timer(&places, &now, TimerState::Active).unwrap();
        let one = &status.destinations[0];
        assert_eq!(one.last_copy.as_ref().unwrap().1.taken_on_disk(), 5);
        let seen = one.last_seen.unwrap().to_string();
        assert_eq!(seen, "2026-12-10T08:03:00Z", "the last success there");
        assert_eq!(
            one.last_copy.as_ref().unwrap().1.unread[0].path,
            "/home/ada/Docs/lock"
        );
        assert!(one.gone.is_empty() && one.different.is_empty() && !status.silent);
        assert_eq!(one.destination.practice, Default::default());
        // Red until the test is made again, which is at once.
        assert_eq!(status.state(), Some(State::Failed));
        assert!(due::check_is_due(
            Task::RestoreTest,
            "d",
            &status.history,
            &now
        ));

        status.settings.save(&places).unwrap();
        assert_eq!(Settings::load(&places).unwrap(), status.settings);
    }
}
