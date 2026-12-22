//! A made-up computer for the tests and the pictures: the one of the design,
//! with 64 days of copies.

use super::App;
use super::home::Listing;
use super::sheet::SheetView;
use crate::engine::disk::Space;
use crate::engine::history::{Copy, Entry, FolderCount, History, Outcome, RestoreTest, Task};
use crate::engine::password::Password;
use crate::engine::practice::Practice;
use crate::engine::presence::{self, Presence};
use crate::engine::progress::Activity;
use crate::engine::repository::{Node, NodeKind};
use crate::engine::schedule::TimerState;
use crate::engine::settings::{Destination, DiskKind, Settings};
use crate::engine::sheet::Sheet;
use crate::engine::status::{DestinationStatus, Status};
use jiff::civil::Date;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use std::collections::BTreeMap;

/// The heights of the bars in the design.
const BARS: [u8; 64] = [
    16, 24, 32, 40, 53, 27, 35, 43, 22, 30, 38, 17, 25, 33, 41, 54, 28, 36, 44, 23, 31, 39, 18, 26,
    34, 42, 55, 29, 37, 16, 24, 32, 40, 19, 27, 35, 43, 56, 30, 38, 17, 25, 33, 41, 20, 28, 36, 44,
    57, 31, 39, 18, 26, 34, 42, 21, 29, 37, 16, 58, 32, 40, 19, 27,
];

const FOLDERS: [(&str, u64, u64); 5] = [
    ("/home/ada/Projets", 2104, 3_400_000_000),
    ("/home/ada/Photos", 8911, 36_000_000_000),
    ("/home/ada/Musique", 1230, 9_100_000_000),
    ("/home/ada/Coffre", 3, 2_000_000),
    ("/home/ada/Documents", 412, 640_000_000),
];

pub fn now() -> ZonedDateTime {
    "2026-12-22T09:10[Europe/Brussels]".parse().unwrap()
}

pub fn date(text: &str) -> Date {
    text.parse().unwrap()
}

/// A quarter past two at night, on this day.
pub fn night(day: Date) -> Timestamp {
    day.at(2, 14, 0, 0)
        .to_zoned_datetime(now().time_zone().clone())
        .unwrap()
        .timestamp()
}

pub fn destination(id: &str, name: &str, path: &str, disk: DiskKind) -> Destination {
    Destination {
        id: id.into(),
        name: name.into(),
        path: path.into(),
        disk,
        added: "2026-10-20T00:00:00Z".parse().unwrap(),
        repository: Some("number".into()),
        sheet_confirmed: true,
        practice: Practice {
            passed: Some("2026-11-30T18:00:00Z".parse().unwrap()),
            ..Practice::default()
        },
    }
}

/// The recovery sheet of the first disk, ready to be typed back.
pub fn sheet() -> SheetView {
    let destination = settings().destinations.remove(0);
    let password = Password::typed("7k2m-xqzr-9bna-hw4t-pc6e-3vuj-d8gf").unwrap();
    let mut view = SheetView::new(destination.clone());
    view.sheet = Some(Ok(Sheet::new(&destination, password, &now())));
    view
}

pub fn entry(id: &str, task: Task, at: Timestamp, outcome: Outcome) -> Entry {
    Entry {
        destination: id.into(),
        task,
        started: at,
        ended: at,
        outcome,
        attempts: 1,
    }
}

pub fn settings() -> Settings {
    Settings {
        folders: FOLDERS.iter().map(|(path, ..)| path.into()).collect(),
        destinations: vec![destination(
            "games",
            "Jeux",
            "/mnt/Jeux/Providence",
            DiskKind::AlwaysPlugged,
        )],
        ..Settings::default()
    }
}

pub fn history() -> History {
    let mut history = History::default();
    let first = date("2026-10-20");
    for (index, bar) in (0i64..).zip(BARS) {
        let day = first.saturating_add(index.days());
        let part = (f32::from(bar) / 58.0 - 0.28) / 0.72;
        let unread = u64::from(day == date("2026-11-05")) * 3;
        let copy = Copy {
            snapshot: format!("copy{index}"),
            files: 12_660,
            bytes: 49_142_000_000,
            changed_files: u64::from(bar) * 7,
            added_bytes: (1e6 * (part.max(0.0) * 8.0).exp()) as u64,
            folders: FOLDERS
                .iter()
                .map(|(path, files, bytes)| FolderCount {
                    path: (*path).into(),
                    files: *files,
                    bytes: *bytes,
                })
                .collect(),
            unread: (0..unread)
                .map(|index| format!("/home/ada/Documents/base-{index}.sqlite-wal"))
                .collect(),
            unread_count: unread,
            ..Copy::default()
        };
        history.add(entry(
            "games",
            Task::Copy,
            night(day),
            Outcome::Copied(copy),
        ));
    }
    history.add(entry(
        "games",
        Task::RestoreTest,
        night(date("2026-12-13")),
        Outcome::Tested(RestoreTest {
            files: 20,
            bytes: 31_000_000,
            compared: 18,
            from_oldest: 2,
            different: Vec::new(),
            recent: 0,
        }),
    ));
    for part in 1u8..=8 {
        let day = date("2026-12-19").saturating_sub(i64::from(8 - part).weeks());
        let checked = Outcome::Checked { part };
        history.add(entry("games", Task::ReadCheck, night(day), checked));
    }
    history
}

pub fn status(settings: Settings, history: History) -> Status {
    seen(settings, history, BTreeMap::new())
}

/// [`status`], with what the last look at each repository found.
pub fn seen(settings: Settings, history: History, looks: BTreeMap<String, Presence>) -> Status {
    let now = now();
    Status {
        destinations: DestinationStatus::all(&settings, &history, &looks, &now),
        history: presence::still_there(&history, &looks),
        settings,
        activity: Activity::Idle,
        timer: TimerState::Active,
        last_pass: Some(now.saturating_sub(10.minutes()).timestamp()),
        silent: false,
    }
}

/// The window once it has read `status`. No engine: nothing here can touch the
/// computer the tests run on.
pub fn app(status: Status) -> App {
    let mut app = App {
        now: now(),
        ..App::default()
    };
    let ids = status
        .destinations
        .iter()
        .map(|one| one.destination.id.clone());
    app.around.here = Some(ids.collect());
    let space = Space {
        free: 145_000_000_000,
        total: 2_000_000_000_000,
    };
    app.around.space.insert("games".into(), space);
    app.status = Some(Ok(Box::new(status)));
    let _ = app.refresh_past();
    app
}

/// The window of the design: 12 December, two folders chosen.
pub fn of_the_design() -> App {
    let mut app = app(status(settings(), history()));
    let bar = app.home.past.bar_of(date("2026-12-12")).unwrap();
    app.home.past.choose_bar(bar);
    for folder in ["/home/ada/Projets", "/home/ada/Documents"] {
        app.home.ticks.toggle(folder, NodeKind::Folder, |_| None);
    }
    app
}

pub fn node(path: &str, kind: NodeKind, size: u64, day: &str) -> Node {
    Node {
        path: path.into(),
        kind,
        size,
        modified: Some(night(date(day))),
        changed: None,
    }
}

/// An open folder with the names one meets for real.
pub fn open_folder(app: &mut App) {
    use NodeKind::{File, Folder, Other};
    let nodes = [
        ("Colony", Folder, 0, "2026-12-11"),
        ("Grape", Folder, 0, "2026-12-02"),
        (
            "Un très long nom de dossier avec des accents",
            Folder,
            0,
            "2025-06-30",
        ),
        ("LICENSE", File, 35_149, "2026-10-20"),
        ("notes de réunion.md", File, 2_100, "2026-12-10"),
        (
            "[Groupe] Sauvegarde complète du 12 décembre 2026 (version finale).tar.zst",
            File,
            4_300_000_000,
            "2026-12-12",
        ),
        ("raccourci", Other, 0, "2026-03-01"),
        ("supercalifragilisticexpialidocious", File, 12, "2026-12-01"),
    ]
    .into_iter()
    .map(|(name, kind, size, day)| node(&format!("/home/ada/Projets/{name}"), kind, size, day))
    .collect();
    app.home
        .set_listing("/home/ada/Projets", Listing::Ready(nodes));
}
