//! A made-up computer for the tests and the pictures: the one of the design,
//! with 64 days of copies.

use super::App;
use super::cleaning::{Cleaning, CleaningMessage, Found, Room};
use super::day::{Answer, Changes};
use super::home::Listing;
use super::search::{self, Hit};
use super::sheet::SheetView;
use super::trace::{Seen, SeenContent, SeenPicture, Trace};
use crate::engine::difference::{Altered, Change};
use crate::engine::disk::Space;
use crate::engine::files::Stamp;
use crate::engine::history::{Copy, Entry, FolderCount, History, Outcome, RestoreTest, Task};
use crate::engine::messages::Snapshot;
use crate::engine::outside::{Place, Size, Subject, Why};
use crate::engine::password::Password;
use crate::engine::practice::Practice;
use crate::engine::presence::{self, Presence};
use crate::engine::preview::{Line, Side, Today};
use crate::engine::progress::Activity;
use crate::engine::put_back::{Conflict, Face, Kind, Prepared};
use crate::engine::rebuildable::Tool;
use crate::engine::repository::{Node, NodeKind};
use crate::engine::schedule::TimerState;
use crate::engine::settings::{Destination, DiskKind, Settings};
use crate::engine::sheet::Sheet;
use crate::engine::status::{DestinationStatus, Status};
use crate::engine::unread::{Reason, Unread};
use crate::engine::versions::Version;
use iced::widget::image::Handle;
use jiff::civil::Date;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use std::collections::{BTreeMap, HashSet};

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
        address: path.into(),
        disk,
        added: "2026-10-20T00:00:00Z".parse().unwrap(),
        repository: Some("number".into()),
        sheet_confirmed: true,
        practice: Practice {
            passed: Some("2026-11-30T18:00:00Z".parse().unwrap()),
            ..Practice::default()
        },
        volume: None,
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

/// A file another program holds.
pub fn unread(path: &str) -> Unread {
    Unread {
        path: path.into(),
        reason: Reason::InUse,
        since: None,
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
        let held = u64::from(day == date("2026-11-05")) * 3;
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
                    game: None,
                })
                .collect(),
            unread: (0..held)
                .map(|index| unread(&format!("/home/ada/Documents/base-{index}.sqlite-wal")))
                .collect(),
            unread_count: held,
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
        put_off: BTreeMap::new(),
        left: BTreeMap::new(),
        cleaning: BTreeMap::new(),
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
    app.around.outside = outside();
    app.status = Some(Ok(Box::new(status)));
    let _ = app.refresh_past();
    app
}

/// What such a computer leaves out of its copies.
pub fn outside() -> Vec<Place> {
    let place = |subject, why, files, bytes: u64| Place {
        subject,
        why,
        size: Some(Size {
            files,
            bytes,
            at: night(date("2026-12-21")),
        }),
        inside: Vec::new(),
    };
    let folder = |path: &str| Subject::Folder(path.into());
    // Not parsed: on Windows, these are no paths.
    let rule = |text: &str| Subject::Rule(serde_json::from_value(text.into()).unwrap());
    let hidden = [
        (".local", 214_033, 38_200_000_000),
        (".cache", 90_112, 11_400_000_000),
        (".config", 8_204, 912_000_000),
        (".mozilla", 5_120, 640_000_000),
        (".ssh", 6, 14_000),
    ]
    .map(|(name, files, bytes)| {
        let path = format!("/home/ada/{name}");
        place(folder(&path), Why::NeverChosen, files, bytes)
    });
    let link = "/home/ada/Photos/Vacances";
    let modules = "/home/ada/Projets/site/node_modules";
    vec![
        place(Subject::Games, Why::NeverChosen, 9_410, 8_700_000_000),
        place(
            folder("/home/ada/Téléchargements"),
            Why::NeverChosen,
            1_204,
            31_000_000_000,
        ),
        place(
            folder("/home/ada/Vidéos"),
            Why::NeverChosen,
            88,
            12_000_000_000,
        ),
        place(
            folder("/home/ada/Bureau"),
            Why::PartlyChosen,
            14,
            45_000_000,
        ),
        Place {
            inside: hidden.into(),
            ..place(Subject::Hidden, Why::Group, 317_475, 51_152_000_000)
        },
        place(Subject::Loose, Why::NotAFolder, 9, 210_000),
        place(folder("/mnt/Jeux"), Why::OtherDisk, 0, 728_000_000_000),
        place(
            folder("/mnt/Archives/Vacances"),
            Why::Linked(link.into()),
            4_010,
            22_000_000_000,
        ),
        place(rule("*.iso"), Why::ByRule, 3, 9_100_000_000),
        place(
            rule("/home/ada/Projets/essais"),
            Why::ByRule,
            310,
            88_000_000,
        ),
        place(
            folder("/home/ada/Projets/Colony/target"),
            Why::Cache,
            31_204,
            14_800_000_000,
        ),
        place(
            folder(modules),
            Why::Rebuildable(Tool::NodeModules),
            48_000,
            1_200_000_000,
        ),
        place(
            folder("/home/ada/Projets/labo/env"),
            Why::Rebuildable(Tool::PythonEnvironment),
            9_800,
            640_000_000,
        ),
        place(
            folder("/home/ada/Archives"),
            Why::Removed(night(date("2026-12-03"))),
            2_040,
            5_300_000_000,
        ),
    ]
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

/// What 12 December changed.
pub fn know_the_day(app: &mut App) {
    let of = |change, files: &[(&str, u64)]| -> Vec<Altered> {
        let files = files.iter().map(|(path, size)| Altered {
            path: format!("/home/ada/{path}"),
            change,
            kind: NodeKind::File,
            size: Some(*size),
        });
        files.collect()
    };
    let mut altered = of(
        Change::Added,
        &[
            ("Projets/vm.qcow2", 21_000_000_000),
            ("Projets/site/public/film.mp4", 1_400_000_000),
            ("Projets/site/index.html", 4_100),
            ("Projets/notes de réunion.md", 2_100),
            ("Photos/2026/DSC_0412.jpg", 8_400_000),
            ("Photos/2026/DSC_0413.jpg", 7_900_000),
            ("Documents/facture.pdf", 210_000),
        ],
    );
    altered.extend(of(
        Change::Changed,
        &[
            ("Projets/Colony/src/main.rs", 12_000),
            ("Documents/budget.ods", 48_000),
        ],
    ));
    altered.extend(of(
        Change::Removed,
        &[
            ("Documents/rapport final.odt", 310_000),
            ("Documents/ancien/devis.pdf", 90_000),
        ],
    ));
    let changes = Changes::new("copy52".into(), date("2026-12-11"), altered, true);
    app.home.day.know("copy53", Answer::Ready(changes));
}

/// The versions of one file on the timeline, the last one under the handle.
pub fn traced(seen: Seen) -> App {
    let mut app = of_the_design();
    app.home.ticks.clear();
    app.home.folder = Some("/home/ada/Projets".into());
    let is_picture = matches!(seen.content, SeenContent::Pictures { .. });
    let name = if is_picture {
        "maquette.png"
    } else {
        "notes de réunion.md"
    };
    let path = format!("/home/ada/Projets/{name}");
    app.home.ticks.toggle(&path, NodeKind::File, |_| None);
    let version = |copies: std::ops::Range<usize>, size, day: &str| Version {
        size,
        modified: Some(night(date(day))),
        changed: None,
        link: None,
        copies: copies.map(|copy| format!("copy{copy}")).collect(),
        is_deleted: false,
    };
    let versions = vec![
        version(12..31, 900, "2026-11-01"),
        version(31..32, 1_400, "2026-11-20"),
        version(32..50, 1_700, "2026-11-21"),
        version(50..64, 2_100, "2026-12-09"),
    ];
    let mut trace = Trace::new(path, "games".into(), app.home.folder.clone());
    trace.know(versions, seen);
    app.home.trace = Some(trace);
    let _ = app.go_to_version();
    app
}

fn today(size: u64) -> Today {
    Today::Different(Stamp {
        size,
        modified: Some(night(date("2026-12-20"))),
        changed: None,
    })
}

pub fn old_text() -> Seen {
    let lines = [
        (Side::Both, "# Réunion du 8 décembre"),
        (Side::Both, ""),
        (Side::Old, "Présents : Ada, Grace, Alan"),
        (Side::Today, "Présents : Ada, Grace"),
        (Side::Both, ""),
        (Side::Both, "- La maquette est validée."),
        (Side::Old, "- Livraison le 15 janvier, si le budget suit."),
        (Side::Old, "- Demander un devis pour l’hébergement."),
        (Side::Today, "- Livraison le 30 janvier."),
        (Side::Both, "- Prochaine réunion le 22."),
        (Side::Skipped(41), ""),
        (Side::Both, "Relu par Grace."),
    ];
    let lines = lines.map(|(side, text)| Line {
        side,
        text: text.into(),
    });
    Seen {
        today: today(1_900),
        content: SeenContent::Text {
            lines: lines.into(),
            is_cut: false,
        },
    }
}

pub fn old_picture() -> Seen {
    // A sky over a field, with a sun that moved.
    let picture = |sun: (u32, u32)| {
        let (width, height) = (600u32, 400u32);
        let point = |at: u32| {
            let (x, y) = (at % width, at / width);
            let near = x.abs_diff(sun.0).pow(2) + y.abs_diff(sun.1).pow(2) < 45 * 45;
            match (near, y > 270) {
                (true, _) => [250, 214, 90, 255],
                (_, true) => [74, 140, 82, 255],
                _ => [150, 196, 232, 255],
            }
        };
        let pixels: Vec<u8> = (0..width * height).flat_map(point).collect();
        SeenPicture {
            handle: Handle::from_rgba(width, height, pixels),
            width,
            height,
            full: (3000, 2000),
        }
    };
    Seen {
        today: today(9_400_000),
        content: SeenContent::Pictures {
            old: picture((130, 110)),
            today: Some(picture((450, 90))),
        },
    }
}

pub fn same_file() -> Seen {
    Seen {
        today: Today::Same,
        content: SeenContent::Unknown,
    }
}

/// A search over the 64 copies.
pub fn searched(text: &str) -> App {
    let mut app = of_the_design();
    app.home.ticks.clear();
    let hit = |path: &str, kind, is_gone, copies: std::ops::Range<i64>| {
        let copies = copies.map(|copy| {
            let day = date("2026-10-20").saturating_add(copy.days());
            ("games".to_string(), night(day), format!("copy{copy}"))
        });
        let copies: Vec<_> = copies.collect();
        Hit {
            path: format!("/home/ada/{path}"),
            kind,
            is_gone,
            last_seen: copies.last().unwrap().1,
            copies,
        }
    };
    let results = if text == "rapport" {
        vec![
            hit("Documents/rapport final.odt", NodeKind::File, true, 20..53),
            hit("Documents/rapport.odt", NodeKind::File, true, 0..12),
            hit(
                "Projets/labo/rapport de stage (brouillon).docx",
                NodeKind::File,
                true,
                30..41,
            ),
            hit("Documents/Rapports", NodeKind::Folder, false, 0..64),
            hit(
                "Documents/Rapports/rapport 2026.pdf",
                NodeKind::File,
                false,
                40..64,
            ),
        ]
    } else {
        Vec::new()
    };
    let covered = night(date("2026-12-22"));
    app.home.search = Some(search::made_up(text, results, covered));
    app
}

/// Files that are another thing today.
pub fn question(number: usize) -> Prepared {
    let files = [
        ("Documents/budget.ods", Kind::File, Kind::File),
        ("Projets/notes de réunion.md", Kind::File, Kind::File),
        ("Projets/labo", Kind::Folder, Kind::Link),
    ];
    let conflicts = (0..number).map(|rank| {
        let (path, old, today) = files[rank % files.len()];
        let face = |kind, size, day| Face {
            kind,
            size,
            modified: Some(night(date(day))),
        };
        Conflict::made_up(
            format!("/home/ada/{path}").into(),
            face(old, 48_000, "2026-12-03"),
            face(today, 51_300, "2026-12-20"),
        )
    });
    Prepared::with(conflicts.collect())
}

/// Fourteen months of copies on one disk, and what the rule lets go of them.
pub fn old_copies(room: Room) -> App {
    let first = date("2025-10-20");
    let last = now().date();
    let mut history = History::default();
    let mut listed: Vec<Snapshot> = Vec::new();
    let mut thinned = HashSet::new();
    let (mut weeks, mut months) = (HashSet::new(), HashSet::new());
    let days = last.duration_since(first).as_hours() / 24;
    for ago in 0..=days {
        let day = last.saturating_sub(ago.days());
        let id = format!("day{ago}");
        let week = day.iso_week_date();
        let is_first = weeks.insert((week.year(), week.week()));
        if !(months.insert((day.year(), day.month())) || ago < 30 || (is_first && ago < 365)) {
            thinned.insert(id.clone());
        }
        listed.push(Snapshot {
            id,
            time: night(day),
            hostname: "laptop".into(),
            tags: vec!["providence".into()],
            original: None,
            paths: FOLDERS.iter().map(|(path, ..)| (*path).into()).collect(),
            summary: None,
        });
    }
    listed.reverse();
    for (index, one) in listed.iter().enumerate() {
        let copy = Copy {
            snapshot: one.id.clone(),
            files: 12_660,
            bytes: 49_142_000_000,
            added_bytes: 1 << (index % 13 + 10),
            changed_files: 20,
            ..Copy::default()
        };
        history.add(entry("games", Task::Copy, one.time, Outcome::Copied(copy)));
    }
    let checked = Outcome::Checked { part: 3 };
    history.add(entry("games", Task::ReadCheck, night(last), checked));
    let mut app = app(status(settings(), history));
    app.home.cleaning = Some(Cleaning::sample("games", None, Room::Asking));
    // As when the disk answers.
    let seen = Box::new(app.status().unwrap().clone());
    let found = Found { listed, thinned };
    let _ = app.update_cleaning(CleaningMessage::Found(Ok((found, seen))));
    let numbers = app.home.cleaning.iter().flat_map(|one| &one.going);
    let numbers = numbers.map(|one| one.id.clone()).collect();
    let weighed = match room {
        Room::Asking => return app,
        Room::Known(bytes) => Ok(bytes),
        Room::Unknown(failure) => Err(failure),
    };
    let _ = app.update_cleaning(CleaningMessage::Weighed(numbers, weighed));
    app
}
