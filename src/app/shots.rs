//! Pictures of every screen, to look at after a change:
//!
//! ```sh
//! PROVIDENCE_SHOTS=folder cargo test --lib -- --ignored draw_every_screen
//! ```
//!
//! With `PROVIDENCE_RENDERER=wgpu`, the graphics card draws them. With
//! `PROVIDENCE_ONLY=72,80b`, only those whose name starts like this.

use super::cleaning::{Cleaning, Found, Room};
use super::day::{Answer, DayMessage, Weight};
use super::driver::{Driver, with_globals};
use super::home::{HomeMessage, Listing, Panel, may_leave};
use super::practice::PracticeMessage;
use super::put_back::Comparison;
use super::rescue::{Doubt, Rescue};
use super::sample::{self, destination, entry, of_the_design, settings, status};
use super::server::{Meeting, Met, ServerForm, Stranger};
use super::setup::{Counting, Drive, Setup, Step};
use super::sheet::SheetMessage;
use super::trace::{Look, Seen, SeenContent, Versions};
use super::{App, Message, Notice, Page, outside, search};
use crate::engine::Failure;
use crate::engine::caches::{Scan, SkippedCache};
use crate::engine::cleaning::Agreed;
use crate::engine::difference::Change;
use crate::engine::disk::Space;
use crate::engine::due::State;
use crate::engine::exclusion::Exclusion;
use crate::engine::files::Stamp;
use crate::engine::history::{
    Copy, Different, Drop, FolderCount, History, Outcome, RestoreTest, Task,
};
use crate::engine::messages::Snapshot;
use crate::engine::outside::{Place, Subject, Why};
use crate::engine::presence::{Gone, Presence};
use crate::engine::progress::{Activity, Amount, Running};
use crate::engine::put_back::{Last, Summary};
use crate::engine::reach::Left;
use crate::engine::repository::NodeKind;
use crate::engine::restore::Restored;
use crate::engine::schedule::TimerState;
use crate::engine::settings::{DiskKind, KeptDay, Settings};
use crate::engine::setup::Spot;
use crate::engine::sheet::Sheet;
use crate::engine::ssh::{HostKey, Server};
use crate::engine::steam;
use crate::engine::udisks;
use crate::engine::unread::{Group, Reason, Unread};
use crate::engine::upheaval::Upheaval;
use crate::engine::volume::{Standing, Volume};
use crate::i18n::{Locale, set_locale};
use crate::view::COPIES;
use colony_ui::preferences::{Change as ThemeChange, StandardPreferences};
use colony_ui::{FontSize, TextSize};
use iced::keyboard::key::Named;
use iced::{Point, Size};
use std::collections::HashSet;
use std::path::PathBuf;

const DESIGN: Size = Size::new(1160.0, 560.0);

struct Shots {
    folder: PathBuf,
    /// The beginnings of the names to draw, all of them when empty.
    only: Vec<String>,
}

impl Shots {
    fn save(&self, name: &str, driver: &mut Driver) {
        if self.wants(name) {
            driver.save(&self.folder.join(format!("{name}.png")), 1.5);
        }
    }

    fn wants(&self, name: &str) -> bool {
        self.only.is_empty() || self.only.iter().any(|one| name.starts_with(one))
    }

    fn of(&self, name: &str, app: App) {
        self.save(name, &mut Driver::new(app, DESIGN));
    }

    fn sized(&self, name: &str, app: App, width: f32, height: f32) {
        self.save(name, &mut Driver::new(app, Size::new(width, height)));
    }
}

#[test]
#[ignore = "writes pictures into the folder PROVIDENCE_SHOTS"]
fn draw_every_screen() {
    let folder = std::env::var_os("PROVIDENCE_SHOTS").expect("PROVIDENCE_SHOTS names a folder");
    let shots = Shots {
        folder: folder.into(),
        only: std::env::var("PROVIDENCE_ONLY").map_or_else(
            |_| Vec::new(),
            |names| names.split(',').map(str::to_string).collect(),
        ),
    };
    with_globals(|| {
        set_locale(Locale::Fr);
        main_screen(&shots);
        looks(&shots);
        states(&shots);
        panels(&shots);
        past_answers(&shots);
        making_room(&shots);
        servers(&shots);
        first_run(&shots);
        preferences(&shots);
    });
}

fn main_screen(shots: &Shots) {
    shots.of("01-main-1160x560", of_the_design());
    shots.sized("02-main-1920x1080", of_the_design(), 1920.0, 1080.0);
    shots.sized("03-main-3440x1440", of_the_design(), 3440.0, 1440.0);
    shots.sized("04-main-520x760", of_the_design(), 520.0, 760.0);
    shots.sized("05-main-700x420", of_the_design(), 700.0, 420.0);

    let mut driver = Driver::new(of_the_design(), DESIGN);
    driver.point_at(Point::new(260.0, 250.0));
    shots.save("06-hover-card", &mut driver);
    driver.press(true);
    shots.save("07-pressed-card", &mut driver);
    let mut driver = Driver::new(of_the_design(), DESIGN);
    driver.point_at(Point::new(327.0, 460.0));
    shots.save("08-hover-day", &mut driver);
    let mut driver = Driver::new(of_the_design(), DESIGN);
    for (stop, name) in [
        (1, "09-focus-facts"),
        (3, "10-focus-copy-now"),
        (7, "11-focus-card"),
        (13, "12-focus-button"),
        (15, "12b-focus-in-place"),
        (16, "13-focus-timeline"),
    ] {
        while driver.stops().1.is_none_or(|on| on + 1 < stop) {
            driver.key(Named::Tab);
        }
        shots.save(name, &mut driver);
    }
}

/// One change of the preferences, drawn, then undone.
fn with(change: &[ThemeChange], draw: impl FnOnce()) {
    let mut prefs = crate::preferences::Prefs::default().standard;
    prefs.reduce_motion = true;
    for one in change {
        prefs.update(*one);
    }
    draw();
    StandardPreferences {
        reduce_motion: true,
        ..crate::preferences::Prefs::default().standard
    }
    .apply();
}

fn looks(shots: &Shots) {
    let theme = |family, variant| ThemeChange::Theme { family, variant };
    for (name, change) in [
        ("20-theme-enya", vec![theme("stellar_blade", "enya")]),
        ("21-theme-parchment", vec![theme("parchment", "light")]),
        ("22-theme-tachy", vec![theme("stellar_blade", "tachy")]),
        ("23-theme-tokyonight", vec![theme("tokyonight", "night")]),
        ("24-high-contrast", vec![ThemeChange::HighContrast(true)]),
        (
            "25-high-contrast-dark",
            vec![theme("gruvbox", "dark"), ThemeChange::HighContrast(true)],
        ),
        ("26-dyslexia", vec![ThemeChange::DyslexiaFont(true)]),
        (
            "27-text-168",
            vec![
                ThemeChange::FontSize(FontSize::Large),
                ThemeChange::TextSize(TextSize::XLarge),
            ],
        ),
    ] {
        with(&change, || shots.of(name, of_the_design()));
    }
    let open = || {
        let mut app = of_the_design();
        app.home.panel = Panel::Proof;
        app
    };
    for (name, change) in [
        ("77-facts-tokyonight", theme("tokyonight", "night")),
        ("77b-facts-parchment", theme("parchment", "light")),
        ("77c-facts-high-contrast", ThemeChange::HighContrast(true)),
        (
            "77d-facts-large-text",
            ThemeChange::TextSize(TextSize::XLarge),
        ),
        ("77e-facts-dyslexia", ThemeChange::DyslexiaFont(true)),
    ] {
        with(&[change], || shots.of(name, open()));
    }
    let largest = [
        ThemeChange::FontSize(FontSize::Large),
        ThemeChange::TextSize(TextSize::XLarge),
        ThemeChange::DyslexiaFont(true),
    ];
    with(&largest, || {
        shots.sized("28-text-168-dyslexia-1920", of_the_design(), 1920.0, 1080.0);
        shots.sized("29-text-168-dyslexia-520", of_the_design(), 520.0, 760.0);
    });
    set_locale(Locale::En);
    shots.of("30-english", of_the_design());
    shots.of("30b-english-facts", open());
    let mut app = of_the_design();
    app.home.panel = Panel::Outside;
    let mut driver = Driver::new(app, Size::new(1160.0, 700.0));
    driver.click_on("Téléchargements");
    shots.save("30c-english-outside", &mut driver);
    shots.of("30d-english-versions", sample::traced(sample::old_text()));
    shots.of("30e-english-search", sample::searched("rapport"));
    let mut app = setup(Step::Sheet, choose);
    app.sheet = Some(sample::sheet());
    let mut driver = Driver::new(app, Size::new(1160.0, 600.0));
    driver.send(SheetMessage::Show);
    driver.send(SheetMessage::Typed("7k2m-xqzr-9bmc-hw".into()));
    shots.save("31-english-sheet", &mut driver);
    set_locale(Locale::Fr);
}

/// The window with other settings and one more entry in the history.
fn after(settings: Settings, entries: impl IntoIterator<Item = Outcome>) -> App {
    let mut history = sample::history();
    let at = sample::now().timestamp();
    for outcome in entries {
        history.add(entry("games", Task::Copy, at, outcome));
    }
    sample::app(status(settings, history))
}

fn running(task: Task, part: f32) -> Activity {
    Activity::Running(Some(Running {
        destination: "games".into(),
        task: Some(task),
        started: sample::now().timestamp(),
        amount: Amount {
            part,
            files: 5213,
            files_total: 12_660,
            bytes: 20_100_000_000,
            bytes_total: 49_142_000_000,
            seconds_left: Some(430),
        },
    }))
}

fn states(shots: &Shots) {
    shots.of(
        "40-loading",
        App {
            now: sample::now(),
            ..App::default()
        },
    );
    shots.of(
        "41-unreadable",
        App {
            now: sample::now(),
            status: Some(Err(Failure::Unreadable {
                path: "/home/ada/.config/Colony/Providence/backup.json".into(),
                detail: "expected value at line 1 column 1".into(),
            })),
            ..App::default()
        },
    );
    let mut app = after(settings(), []);
    app.activity = running(Task::Copy, 0.41);
    shots.of("42-copying", app);
    let mut app = after(settings(), []);
    app.activity = running(Task::ReadCheck, 0.0);
    shots.of("43-checking", app);

    let mut new = settings();
    new.destinations[0].added = sample::now().timestamp();
    let first = sample::app(status(new.clone(), History::default()));
    shots.of("44-before-first-copy", first);
    let mut first = sample::app(status(new, History::default()));
    first.activity = running(Task::Copy, 0.2);
    shots.of("45-first-copy", first);

    let partial = Copy {
        snapshot: "partial".into(),
        files: 12_000,
        bytes: 40_000_000_000,
        folders: vec![],
        unread: (0..40)
            .map(|n| sample::unread(&format!("/home/ada/.config/base-{n}.sqlite-wal")))
            .collect(),
        unread_count: 40,
        missing: vec!["/mnt/Disque externe/Vidéos de famille".into()],
        drops: vec![Drop {
            path: "/home/ada/Photos".into(),
            before: 8911,
            after: 12,
            since: sample::now().timestamp(),
            game: None,
        }],
        ..Copy::default()
    };
    shots.of(
        "46-partial",
        after(settings(), [Outcome::Copied(partial.clone())]),
    );
    let mut app = after(settings(), [Outcome::Copied(partial)]);
    app.home.panel = Panel::Proof;
    shots.sized("47-partial-facts", app, 1160.0, 900.0);

    let damaged = Failure::Damaged {
        detail: "pack 3f2a: ciphertext verification failed".into(),
    };
    shots.of(
        "48-failed",
        after(settings(), [Outcome::Failed(damaged.clone())]),
    );
    let mut app = after(settings(), [Outcome::Failed(damaged)]);
    app.home.panel = Panel::Proof;
    shots.of("49-failed-facts", app);

    // Two disks, one of them forgotten in a drawer.
    let mut two = settings();
    let mut blue = destination(
        "blue",
        "Disque bleu",
        "/run/media/ada/Bleu/Providence",
        DiskKind::Removable,
    );
    blue.added = "2026-12-01T00:00:00Z".parse().unwrap();
    two.destinations.push(blue);
    shots.of("50-two-disks", after(two.clone(), []));
    shots.sized("50b-two-disks-520", after(two.clone(), []), 520.0, 760.0);
    let mut app = after(two.clone(), []);
    app.home.past.choose_first();
    shots.of("50c-two-disks-first-day", app);
    let mut app = after(two, []);
    app.home.panel = Panel::Proof;
    shots.sized("50d-two-disks-facts-520", app, 520.0, 760.0);
    shots.of("61-long-history", long_history());
    let mut driver = Driver::new(long_history(), DESIGN);
    driver.point_at(Point::new(1079.0, 466.0));
    shots.save("62-hover-failed-day", &mut driver);
    shots.sized("63-half-screen", long_history(), 960.0, 1080.0);

    let mut alone = settings();
    alone.destinations[0].disk = DiskKind::AlwaysPlugged;
    let mut history = History::default();
    history.add(entry(
        "games",
        Task::Copy,
        "2026-12-14T08:00:00Z".parse().unwrap(),
        Outcome::Copied(Copy {
            snapshot: "old".into(),
            files: 12,
            ..Copy::default()
        }),
    ));
    history.add(entry(
        "games",
        Task::Copy,
        sample::now().timestamp(),
        Outcome::Failed(Failure::DestinationAbsent),
    ));
    shots.of("51-late", sample::app(status(alone, history)));

    let mut app = of_the_design();
    sample::open_folder(&mut app);
    app.around.scan = scan();
    shots.of("52-inside-a-folder", app);
    let mut app = of_the_design();
    app.around.scan = scan();
    shots.of("53-left-out-card", app);
    for (name, listing) in [
        ("54-folder-opens", Listing::Loading),
        ("55-folder-empty", Listing::Ready(vec![])),
        ("56-folder-fails", Listing::Failed(Failure::KeyringLocked)),
    ] {
        let mut app = of_the_design();
        app.home
            .set_listing("/home/ada/Projets/Colony/src/engine", listing);
        shots.of(name, app);
    }

    let mut app = of_the_design();
    let amount = Amount {
        part: 0.43,
        ..Amount::default()
    };
    app.home.rescue = Rescue::Running(amount, Default::default());
    shots.of("57-taking-back", app);
    let mut app = of_the_design();
    let amount = Amount {
        part: 0.97,
        ..Amount::default()
    };
    app.home.rescue = Rescue::Running(amount, Default::default());
    shots.of("57b-almost-back", app);
    let mut app = of_the_design();
    let amount = Amount {
        part: 1.0,
        ..Amount::default()
    };
    app.home.rescue = Rescue::Running(amount, Default::default());
    shots.of("57c-reading-again", app);
    let mut app = of_the_design();
    app.home.ticks.clear();
    app.home.rescue = Rescue::Done(Restored {
        folder: "/home/ada/Téléchargements/Fichiers du 12 décembre".into(),
        files: 2516,
        bytes: 4_000_000_000,
    });
    shots.of("58-taken-back", app);
    let mut app = of_the_design();
    app.home.ticks.clear();
    app.notice = Some(Notice::failure(&Failure::DiskFull));
    shots.of("59-notice", app);

    let mut settings = settings();
    settings.folders = vec!["/a".into()];
    let mut history = History::default();
    let folders = [
        "/home/ada/Téléchargements",
        "/home/ada/Vidéos de vacances et de famille depuis 1998",
        "/home/ada/Projets",
        "/home/ada/supercalifragilisticexpialidocious",
        "/home/ada/日本語のフォルダ",
        "/home/ada/a",
        "/home/ada/b",
        "/home/ada/c",
        "/home/ada/d",
    ];
    history.add(entry(
        "games",
        Task::Copy,
        sample::now().timestamp(),
        Outcome::Copied(Copy {
            snapshot: "long".into(),
            folders: folders
                .iter()
                .map(|path| crate::engine::history::FolderCount {
                    path: (*path).into(),
                    files: 3_428_919,
                    bytes: 1,
                    game: None,
                })
                .collect(),
            ..Copy::default()
        }),
    ));
    let mut app = sample::app(status(settings, history));
    for path in [folders[1], folders[2]] {
        app.home
            .ticks
            .toggle(path, crate::engine::repository::NodeKind::Folder, |_| None);
    }
    shots.of("60-long-names", app);
    let mut app = after(settings_with_new(), []);
    app.home.asked = Some(iced::time::Instant::now());
    shots.of("64-asked", app);
}

/// A folder that is on no disk yet.
fn settings_with_new() -> Settings {
    let mut settings = settings();
    settings.folders.push("/home/ada/Vidéos".into());
    settings
}

/// Ten months of copies, with bad days.
fn long_history() -> App {
    let first = sample::date("2026-02-20");
    let mut history = History::default();
    for day in 0i64..306 {
        let date = first.saturating_add(jiff::ToSpan::days(day));
        let at = date.at(12, 0, 0, 0).in_tz("Europe/Brussels").unwrap();
        let outcome = match day {
            240 | 303 | 304 => Outcome::Failed(Failure::DiskFull),
            _ => Outcome::Copied(Copy {
                snapshot: format!("day{day}"),
                files: 100,
                added_bytes: 1 << (day % 13 + 10),
                changed_files: 20,
                unread_count: u64::from(day % 41 == 11) * 3,
                ..Copy::default()
            }),
        };
        history.add(entry("games", Task::Copy, at.timestamp(), outcome));
    }
    sample::app(status(settings(), history))
}

fn scan() -> Scan {
    let cache = |path: &str, files, bytes| SkippedCache {
        path: path.into(),
        files,
        bytes,
    };
    Scan {
        files: 12_660,
        bytes: 49_142_000_000,
        caches: vec![
            cache("/home/ada/Projets/Colony/target", 31_204, 14_800_000_000),
            cache(
                "/home/ada/.local/share/uv/tools/browser-use",
                8_120,
                412_000_000,
            ),
            cache(
                "/home/ada/Projets/un/chemin/vraiment/très/long/qui/ne/tient/pas/sur/une/ligne/du/tout/cache",
                3,
                12_000,
            ),
        ],
        ..Scan::default()
    }
}

fn panels(shots: &Shots) {
    let mut app = of_the_design();
    app.home.panel = Panel::Proof;
    shots.of("70-facts", app);
    let mut driver = Driver::new(of_the_design(), DESIGN);
    driver.click_on("Vos fichiers sont");
    driver.point_at(Point::new(300.0, 354.0));
    shots.save("70b-facts-hover-button", &mut driver);
    let mut app = of_the_design();
    app.home.panel = Panel::Proof;
    shots.sized("70c-facts-520", app, 520.0, 760.0);
    let mut app = of_the_design();
    app.home.panel = Panel::Proof;
    shots.sized("70d-facts-1920", app, 1920.0, 1080.0);
    let mut dead = status(settings(), sample::history());
    dead.timer = TimerState::Stopped;
    let mut app = sample::app(dead);
    app.home.panel = Panel::Proof;
    shots.of("71-timer-dead", app);
    let mut app = of_the_design();
    app.around.scan = scan();
    app.home.panel = Panel::Outside;
    shots.of("72-outside", app);
    what_is_outside(shots);
    games(shots);
    disks_that_come_and_go(shots);
    answers(shots);
    proof(shots);
    several_problems(shots);
    sheet_asked(shots);
    let mut app = of_the_design();
    app.home.panel = Panel::Sheet;
    app.sheet = Some(sample::sheet());
    shots.sized("73-sheet", app, 1160.0, 760.0);
    let mut app = of_the_design();
    app.home.panel = Panel::Sheet;
    let mut lost = sample::sheet();
    lost.sheet = Some(Err(Failure::PasswordMissing));
    app.sheet = Some(lost);
    shots.of("74-password-lost", app);
}

/// The page of what is not in the copies.
fn what_is_outside(shots: &Shots) {
    let page = |chosen: &[usize]| {
        let mut app = of_the_design();
        app.home.panel = Panel::Outside;
        let places = app.around.outside.iter();
        let all: Vec<_> = places.map(|place| place.subject.clone()).collect();
        app.outside.chosen = chosen.iter().map(|index| all[*index].clone()).collect();
        app
    };
    shots.sized("72b-outside-1920", page(&[1, 2]), 1920.0, 1080.0);
    shots.sized("72c-outside-520", page(&[3]), 520.0, 760.0);
    shots.of("72d-outside-games", {
        let mut app = page(&[0]);
        app.around.games_beside = Some("Jeux".into());
        app
    });
    shots.of("72e-outside-link", page(&[7]));
    shots.sized("72f-outside-rebuildable", page(&[11, 12]), 1160.0, 900.0);
    shots.of("72p-outside-removed", page(&[13]));
    // A disk of projects.
    let mut many = page(&[]);
    let modules = many.around.outside[11].clone();
    many.around.outside.retain(|one| !one.is_copied());
    many.around.outside.extend((0..340).map(|number| Place {
        subject: Subject::Folder(format!("/home/ada/Projets/{number}/node_modules").into()),
        ..modules.clone()
    }));
    many.outside.chosen = many.rebuildable();
    shots.sized("72q-outside-many", many, 1160.0, 2000.0);
    let mut hidden = page(&[]);
    hidden.outside.in_group = true;
    shots.of("72g-outside-hidden", hidden);
    let mut large = page(&[1]);
    let space = Space {
        free: 12_000_000_000,
        total: 500_000_000_000,
    };
    large.around.space.insert("games".into(), space);
    shots.of("72h-outside-too-large", large);
    let mut counting = page(&[]);
    for place in &mut counting.around.outside {
        if place.why == Why::NeverChosen {
            place.size = None;
        }
    }
    counting.outside.counting = Some(outside::Counting::made_up(4, 23, 81_204));
    shots.of("72i-outside-counting", counting);
    let mut empty = page(&[]);
    empty.around.outside.clear();
    shots.of("72j-outside-empty", empty);
    for (name, change) in [
        (
            "72k-outside-tokyonight",
            ThemeChange::Theme {
                family: "tokyonight",
                variant: "night",
            },
        ),
        ("72l-outside-high-contrast", ThemeChange::HighContrast(true)),
        (
            "72m-outside-large-text",
            ThemeChange::TextSize(TextSize::XLarge),
        ),
        ("72n-outside-dyslexia", ThemeChange::DyslexiaFont(true)),
    ] {
        with(&[change], || shots.of(name, page(&[1])));
    }
    let mut driver = Driver::new(page(&[]), DESIGN);
    driver.click_on("Vidéos");
    driver.point_at(Point::new(260.0, 260.0));
    shots.save("72o-outside-hover", &mut driver);

    // More folders than fit in one row: the last card becomes a line.
    let mut many = settings();
    many.folders.push("/home/ada/Vidéos".into());
    let mut history = sample::history();
    for entry in &mut history.entries {
        if let Outcome::Copied(copy) = &mut entry.outcome {
            for name in ["Vidéos", "Bureau"] {
                let mut one = copy.folders[0].clone();
                one.path = format!("/home/ada/{name}");
                copy.folders.push(one);
            }
        }
    }
    shots.of("53b-outside-line", sample::app(status(many, history)));
}

/// A copy with the saves of games in it.
fn with_games() -> App {
    let mut settings = settings();
    settings.game_saves = true;
    let mut history = sample::history();
    let saves = [
        ("620", "Portal 2", 4),
        ("1245620", "ELDEN RING", 12),
        ("367520", "Hollow Knight", 31),
        ("3405691582", "3405691582", 2),
        ("105600", "Terraria", 220),
    ];
    for entry in &mut history.entries {
        if let Outcome::Copied(copy) = &mut entry.outcome {
            copy.folders
                .extend(saves.map(|(number, name, files)| FolderCount {
                    path: format!(
                        "/mnt/Jeux/SteamLibrary/steamapps/compatdata/{number}/pfx/drive_c/users"
                    ),
                    files,
                    bytes: files * 90_000,
                    game: Some(name.into()),
                }));
        }
    }
    sample::app(status(settings, history))
}

fn games(shots: &Shots) {
    shots.of("78-games", with_games());
    let mut app = with_games();
    app.home.folder = Some(steam::ALL.into());
    app.around.games_beside = Some("Jeux".into());
    let mut driver = Driver::new(app, DESIGN);
    driver.click_on("Terraria");
    shots.save("78b-games-open", &mut driver);
    let inside = "/mnt/Jeux/SteamLibrary/steamapps/compatdata/620/pfx/drive_c/users/steamuser";
    let mut app = with_games();
    let nodes = [("Documents", "2026-12-20"), ("Saved Games", "2026-12-21")];
    let nodes = nodes
        .map(|(name, day)| sample::node(&format!("{inside}/{name}"), NodeKind::Folder, 0, day));
    app.home.set_listing(inside, Listing::Ready(nodes.into()));
    shots.of("78c-inside-a-game", app);

    let mut waiting = of_the_design();
    let status = waiting
        .status
        .as_mut()
        .and_then(|one| one.as_mut().ok())
        .unwrap();
    let since = sample::now().timestamp();
    status.put_off.insert("games".into(), since);
    shots.of("79-waits-for-game", waiting);
    let mut waiting = of_the_design();
    let status = waiting
        .status
        .as_mut()
        .and_then(|one| one.as_mut().ok())
        .unwrap();
    status.put_off.insert("games".into(), since);
    waiting.home.panel = Panel::Proof;
    shots.of("79b-waits-for-game-facts", waiting);
}

/// A removable disk, mounted, not mounted, locked, just ejected.
fn disks_that_come_and_go(shots: &Shots) {
    let with = |standing: Option<Standing>, panel| {
        let mut settings = settings();
        let mut blue = destination(
            "games",
            "Disque bleu",
            "/run/media/ada/Bleu/Providence",
            DiskKind::Removable,
        );
        blue.volume = Some(Volume {
            uuid: "AB12-CD34".into(),
            container: None,
            inside: "Providence".into(),
        });
        settings.destinations = vec![blue];
        let mut app = sample::app(status(settings, sample::history()));
        if let Some(standing) = standing {
            app.around.here = Some(Default::default());
            app.around.standing.insert("games".into(), standing);
        }
        app.home.panel = panel;
        app
    };
    shots.of("80-disk-here", with(None, Panel::Proof));
    let plugged = with(Some(Standing::Plugged), Panel::Proof);
    shots.of("80b-disk-to-mount", plugged);
    let locked = with(Some(Standing::Locked), Panel::Proof);
    shots.of("80c-disk-locked", locked);
    let mut free = with(Some(Standing::Plugged), Panel::None);
    free.notice = Some(may_leave("Disque bleu", Left::Free));
    shots.of("80d-ejected", free);
    let mut busy = with(None, Panel::None);
    busy.notice = Some(may_leave("Disque bleu", Left::Busy));
    shots.of("80e-busy", busy);
    let mut busy = with(None, Panel::None);
    busy.notice = Some(may_leave("Disque bleu", Left::Reading));
    let bar = busy.home.past.bar_of(sample::date("2026-10-25")).unwrap();
    busy.home.past.choose_bar(bar);
    shots.of("80g-busy-early-date", busy);
    let mut busy = with(None, Panel::None);
    busy.notice = Some(may_leave("Disque bleu", Left::Busy));
    shots.sized("80h-busy-520", busy, 520.0, 760.0);
    let mut busy = with(None, Panel::Proof);
    busy.notice = Some(may_leave("Disque bleu", Left::Busy));
    shots.of("80i-busy-facts", busy);
    let mut told = with(None, Panel::Outside);
    told.notice = Some(Notice::information(crate::i18n::t("now_copied_one")));
    shots.of("80j-told-outside", told);
    let mut pulled = with(Some(Standing::Away), Panel::None);
    let status = pulled
        .status
        .as_mut()
        .and_then(|one| one.as_mut().ok())
        .unwrap();
    status.destinations[0].verdict.state = State::Waiting;
    status.destinations[0].verdict.reason = Some(Failure::Unplugged);
    shots.of("80f-unplugged", pulled);
}

/// What the user can say about files that could not be read, and about a folder
/// whose files all changed.
fn answers(shots: &Shots) {
    let now = sample::now().timestamp();
    let unread = |path: String, reason| Unread {
        path,
        reason,
        since: Some(now),
    };
    let names = 0..140;
    let mut files: Vec<_> = names
        .map(|n| {
            unread(
                format!("/home/ada/Documents/base-{n}.sqlite-wal"),
                Reason::InUse,
            )
        })
        .collect();
    let of_root = "/home/ada/Projets/serveur/clés/privé.pem";
    files.push(unread(of_root.into(), Reason::NotAllowed));
    let cloud = "/home/ada/Documents/nuage/rapport.odt";
    let said = "transport endpoint is not connected";
    files.push(unread(cloud.into(), Reason::Other(said.into())));
    let copy = Copy {
        snapshot: "answers".into(),
        files: 12_000,
        unread_count: files.len() as u64,
        unread: files,
        upheavals: vec![Upheaval {
            path: "/home/ada/Photos".into(),
            changed: 8_600,
            files: 8_911,
            since: now,
            before: "copy60".into(),
            made: now,
            game: None,
        }],
        ..Copy::default()
    };
    let app = |panel| {
        let mut app = after(settings(), [Outcome::Copied(copy.clone())]);
        app.home.panel = panel;
        app
    };
    shots.of("47b-upheaval", app(Panel::None));
    shots.sized("47c-answers", app(Panel::Proof), 1160.0, 900.0);
    shots.sized("47d-answers-520", app(Panel::Proof), 520.0, 900.0);
    // More of them than a copy names.
    let mut many = copy.clone();
    many.upheavals.clear();
    let group = |reason, files| Group {
        reason,
        files,
        since: Some(now),
    };
    many.unread_groups = vec![group(Reason::NotAllowed, 48_210), group(Reason::InUse, 140)];
    many.unread.truncate(141);
    many.unread_count = 48_350;
    let mut app = after(settings(), [Outcome::Copied(many)]);
    app.home.panel = Panel::Proof;
    shots.sized("47e-answers-without-names", app, 1160.0, 900.0);
}

/// What the repositories themselves have to say.
fn proof(shots: &Shots) {
    let mut found = sample::history();
    found.add(entry(
        "games",
        Task::RestoreTest,
        sample::now().timestamp(),
        Outcome::Tested(RestoreTest {
            files: 20,
            bytes: 31_000_000,
            compared: 17,
            recent: 1,
            from_oldest: 2,
            different: vec![Different {
                path: "/home/ada/Documents/Contrat de location 2024.pdf".into(),
                snapshot: "copy60".into(),
                since: sample::now().timestamp(),
                seen: Stamp {
                    size: 180_000,
                    modified: None,
                    changed: None,
                },
            }],
        }),
    ));
    let changed = |panel| {
        let mut app = sample::app(status(settings(), found.clone()));
        app.home.panel = panel;
        app
    };
    shots.of("65-changed-file", changed(Panel::None));
    shots.of("65b-changed-file-facts", changed(Panel::Proof));

    let gone = |lost: std::ops::Range<usize>, panel| {
        let look = Presence {
            space: None,
            seen: sample::now().timestamp(),
            gone: lost
                .map(|index| Gone {
                    by_us: false,
                    snapshot: format!("copy{index}"),
                    made: sample::history().entries[index].started,
                    noticed: sample::now().timestamp(),
                })
                .collect(),
        };
        let looks = [("games".to_string(), look)].into();
        let mut app = sample::app(sample::seen(settings(), sample::history(), looks));
        app.home.panel = panel;
        app
    };
    shots.of("66-copies-gone", gone(40..42, Panel::None));
    shots.of("66b-copies-gone-facts", gone(40..42, Panel::Proof));
    shots.of("66c-all-gone", gone(0..64, Panel::None));

    // A blue disk that is up to date, and away.
    let two = || {
        let mut two = settings();
        two.destinations.push(destination(
            "blue",
            "Disque bleu",
            "/run/media/ada/Bleu/Providence",
            DiskKind::Removable,
        ));
        let mut history = sample::history();
        for day in ["2026-11-20", "2026-12-04", "2026-12-18"] {
            let at = sample::night(sample::date(day));
            let copy = Copy {
                snapshot: format!("blue {day}"),
                files: 12_512,
                bytes: 48_900_000_000,
                added_bytes: 900_000_000,
                folders: vec![FolderCount {
                    path: "/home/ada/Photos".into(),
                    files: 8811,
                    bytes: 35_000_000_000,
                    game: None,
                }],
                ..Copy::default()
            };
            history.add(entry("blue", Task::Copy, at, Outcome::Copied(copy)));
        }
        let mut app = sample::app(status(two, history));
        app.around.here = Some(["games".to_string()].into());
        app
    };
    shots.of("67-both-fine", two());
    let mut driver = Driver::new(two(), DESIGN);
    driver.click_on("Disque bleu");
    shots.save("67b-one-disk-only", &mut driver);
    let mut app = two();
    app.home.panel = Panel::Proof;
    shots.sized("67c-both-facts", app, 1160.0, 900.0);
    let mut app = two();
    let status = app.status.as_mut().and_then(|one| one.as_mut().ok());
    let status = status.unwrap();
    for (id, name) in [("a", "Un très long nom de disque"), ("b", "Bureau")] {
        let mut more = status.destinations[1].clone();
        more.destination.id = id.into();
        more.destination.name = name.into();
        status.destinations.push(more);
    }
    shots.of("67d-four-disks", app);

    // A disk that fills up, and one that is full.
    let nearly = |free, outcome: Option<Outcome>, panel| {
        let mut app = after(settings(), outcome);
        let space = Space {
            free,
            total: 1_000_000_000_000,
        };
        app.around.space.insert("games".into(), space);
        app.home.panel = panel;
        app
    };
    shots.of("68-filling", nearly(20_400_000_000, None, Panel::Proof));
    let full = Outcome::Failed(Failure::NoReserve {
        free: 1_400_000_000,
        reserve: 20_000_000_000,
    });
    let app = nearly(1_400_000_000, Some(full.clone()), Panel::Proof);
    shots.of("68b-full", app);
}

/// More than one thing is wrong, or the timer is dead as well.
fn several_problems(shots: &Shots) {
    let two = |games: Option<Outcome>, blue: Option<Outcome>| {
        let mut two = settings();
        let kind = DiskKind::AlwaysPlugged;
        let path = "/run/media/ada/Bleu/Providence";
        two.destinations
            .push(destination("blue", "Disque bleu", path, kind));
        let mut history = sample::history();
        let copied = Copy {
            snapshot: "blue".into(),
            ..Copy::default()
        };
        let old = sample::night(sample::date("2026-12-01"));
        history.add(entry("blue", Task::Copy, old, Outcome::Copied(copied)));
        let now = sample::now().timestamp();
        for (id, outcome) in [("games", games), ("blue", blue)] {
            if let Some(outcome) = outcome {
                history.add(entry(id, Task::Copy, now, outcome));
            }
        }
        status(two, history)
    };
    let lost = Outcome::Copied(Copy {
        snapshot: "lost".into(),
        files: 3761,
        drops: vec![Drop {
            path: "/home/ada/Photos".into(),
            before: 8911,
            after: 12,
            since: sample::now().timestamp(),
            game: None,
        }],
        ..Copy::default()
    });
    shots.of(
        "69-loss-and-late",
        sample::app(two(Some(lost.clone()), None)),
    );
    let narrow = sample::app(two(Some(lost), None));
    shots.sized("69b-loss-and-late-520", narrow, 520.0, 760.0);
    shots.of("69c-safe-on-one", sample::app(two(None, None)));
    let failed = |failure| Some(Outcome::Failed(failure));
    let both = two(failed(Failure::ReadOnly), failed(Failure::DiskFull));
    shots.of("69d-both-fail", sample::app(both));

    let mut history = sample::history();
    history.entries.truncate(58);
    let mut dead = status(settings(), history.clone());
    dead.timer = TimerState::Stopped;
    shots.of("71b-timer-dead-and-late", sample::app(dead));
    let mut new = settings();
    new.destinations[0].added = sample::now().timestamp();
    let mut waiting = status(new, History::default());
    waiting.destinations[0].verdict.reason = Some(Failure::FoldersNotBack);
    shots.of("44b-folders-not-back", sample::app(waiting));

    // Half way: the banner grows for a fifth of a second.
    colony_ui::set_reduced_motion(false);
    let mut driver = Driver::new(of_the_design(), DESIGN);
    // The bars of the timeline have risen by then.
    std::thread::sleep(std::time::Duration::from_secs(1));
    driver.redraw();
    driver.send(Message::Home(HomeMessage::Panel(Panel::Proof)));
    std::thread::sleep(std::time::Duration::from_millis(30));
    shots.save("70e-facts-half-open", &mut driver);
    colony_ui::set_reduced_motion(true);
}

/// The question about the recovery sheet, two months later.
fn sheet_asked(shots: &Shots) {
    let asked = || {
        let mut old = settings();
        old.destinations[0].practice = Default::default();
        sample::app(status(old, sample::history()))
    };
    shots.of("75-sheet-asked", asked());
    shots.sized("75b-sheet-asked-520", asked(), 520.0, 760.0);
    let mut driver = Driver::new(asked(), DESIGN);
    driver.click_on("La vérifier");
    shots.save("76-practice", &mut driver);
    driver.send(PracticeMessage::Typed("7k2m-xqzr-9bna-hw4t-pc6e".into()));
    driver.send(PracticeMessage::Tried(Err(Failure::WrongPassword)));
    shots.save("76b-practice-wrong", &mut driver);
    driver.send(PracticeMessage::Pasted);
    shots.save("76c-practice-pasted", &mut driver);
    driver.resize(Size::new(520.0, 760.0));
    shots.save("76d-practice-520", &mut driver);
}

fn drive(path: &str, free: u64) -> Drive {
    Drive {
        path: path.into(),
        free: Some(free),
        has_copies: false,
    }
}

fn setup(step: Step, change: impl FnOnce(&mut Setup)) -> App {
    let mut app = sample::app(status(Settings::default(), History::default()));
    let mut setup = Setup::new(Settings::default());
    setup.step = step;
    setup.restic = Some(Ok(()));
    setup.usual = ["Documents", "Images", "Musique", "Vidéos", "Projets"]
        .iter()
        .map(|name| PathBuf::from("/home/ada").join(name))
        .collect();
    setup.disks = vec![
        drive("/mnt/Jeux", 145_000_000_000),
        drive("/run/media/ada/Bleu", 1_800_000_000_000),
    ];
    if step >= Step::Folders {
        change(&mut setup);
    }
    app.page = Page::Setup(Box::new(setup));
    app
}

fn choose(setup: &mut Setup) {
    setup.draft.folders = vec!["/home/ada/Documents".into(), "/home/ada/Projets".into()];
    let mut all = scan();
    all.files = 412;
    all.bytes = 640_000_000;
    setup
        .scans
        .insert("/home/ada/Documents".into(), Counting::Done(all));
    setup.scans.insert(
        "/home/ada/Projets".into(),
        Counting::Done(Scan {
            files: 2104,
            bytes: 3_400_000_000,
            ..Scan::default()
        }),
    );
}

fn place(existing: bool) -> super::setup::Place {
    super::setup::Place {
        spot: Spot {
            address: "/mnt/Jeux/Providence".into(),
            existing,
            disk: DiskKind::AlwaysPlugged,
            same_disk: false,
            space: Some(Space {
                free: 145_000_000_000,
                total: 2_000_000_000_000,
            }),
        },
        name: "Jeux".into(),
        disk: DiskKind::AlwaysPlugged,
        password: String::new(),
    }
}

fn first_run(shots: &Shots) {
    shots.of("80-setup-empty", setup(Step::Folders, |_| {}));
    shots.of("81-setup-folders", setup(Step::Folders, choose));
    shots.of(
        "82-setup-counting",
        setup(Step::Folders, |setup| {
            choose(setup);
            setup.scans.insert(
                "/home/ada/Projets".into(),
                Counting::Running(1500, Default::default()),
            );
            setup.caches_open = true;
            setup.refusal = Some(crate::i18n::t("refusal_not_a_folder"));
        }),
    );
    shots.of("83-setup-disk", setup(Step::Disk, choose));
    let games = |setup: &mut Setup| {
        choose(setup);
        setup.has_games = true;
        setup.draft.game_saves = true;
        let count = Scan {
            files: 9_410,
            bytes: 8_700_000_000,
            ..Scan::default()
        };
        setup.scans.insert(steam::ALL.into(), Counting::Done(count));
    };
    shots.of("81b-setup-games", setup(Step::Folders, games));
    shots.of(
        "83b-setup-disk-to-mount",
        setup(Step::Disk, |setup| {
            choose(setup);
            let disk = |uuid: &str, label: &str, size| udisks::Disk {
                uuid: uuid.into(),
                label: label.into(),
                kind: "ntfs".into(),
                size,
                internal: true,
            };
            setup.unmounted = vec![
                disk("a", "Archives", 1_800_000_000_000),
                disk("b", "", 2_700_000_000_000),
            ];
            setup.mounting = Some("b".into());
        }),
    );
    shots.of(
        "84-setup-disk-chosen",
        setup(Step::Disk, |setup| {
            choose(setup);
            setup.place = Some(place(false));
        }),
    );
    shots.of(
        "85-setup-disk-existing",
        setup(Step::Disk, |setup| {
            choose(setup);
            let mut place = place(true);
            place.spot.same_disk = true;
            setup.place = Some(place);
            setup.problem = Some(Failure::WrongPassword);
        }),
    );
    shots.of(
        "85b-setup-disk-working",
        setup(Step::Disk, |setup| {
            choose(setup);
            setup.place = Some(place(false));
            setup.working = Some(Default::default());
        }),
    );
    shots.of(
        "85c-setup-disk-fails",
        setup(Step::Disk, |setup| {
            choose(setup);
            setup.place = Some(place(false));
            setup.problem = Some(Failure::ReadOnly);
        }),
    );
    shots.of(
        "85g-setup-disk-not-allowed",
        setup(Step::Disk, |setup| {
            choose(setup);
            setup.place = Some(place(false));
            setup.problem = Some(Failure::NotAllowed {
                folder: "/run/media/ada/Bleu/Providence".into(),
            });
        }),
    );
    shots.of(
        "85h-setup-disk-unknown-error",
        setup(Step::Disk, |setup| {
            choose(setup);
            setup.place = Some(place(false));
            setup.problem = Some(Failure::Restic {
                code: Some(1),
                detail: "Fatal: create key in repository at /mnt/Jeux/Providence failed: \
                         write /mnt/Jeux/Providence/keys: input/output error"
                    .into(),
            });
        }),
    );
    shots.of(
        "85d-setup-disk-refused",
        setup(Step::Disk, |setup| {
            choose(setup);
            setup.place = Some(place(false));
            setup.refusal = Some(crate::i18n::t("refusal_used"));
        }),
    );
    shots.of(
        "85e-setup-no-disk",
        setup(Step::Disk, |setup| {
            choose(setup);
            setup.disks.clear();
        }),
    );
    shots.of(
        "85f-setup-folder-refused",
        setup(Step::Folders, |setup| {
            choose(setup);
            setup.refusal = Some(crate::i18n::t("refusal_copied"));
        }),
    );
    copies_from_before(shots);
    let mut app = setup(Step::Sheet, choose);
    app.sheet = Some(sample::sheet());
    let mut driver = Driver::new(app, DESIGN);
    shots.save("86-setup-sheet", &mut driver);
    driver.send(SheetMessage::Show);
    driver.send(SheetMessage::Typed(
        "7K2M XQZR 9BNA HW4T PC6E 3VUJ D8GF".into(),
    ));
    shots.save("86b-setup-sheet-right", &mut driver);
    driver.send(SheetMessage::Typed("7k2m-xqzr-9bmc-hw".into()));
    shots.save("86c-setup-sheet-wrong", &mut driver);
    driver.send(SheetMessage::Pasted);
    shots.save("86d-setup-sheet-pasted", &mut driver);
    driver.resize(Size::new(1160.0, 1000.0));
    shots.save("87-setup-sheet-typed", &mut driver);
    for (name, failure) in [
        ("88-restic-missing", Failure::ResticMissing),
        (
            "89-restic-old",
            Failure::ResticTooOld {
                found: "0.16.4".into(),
            },
        ),
    ] {
        let app = setup(Step::Folders, |setup| setup.restic = Some(Err(failure)));
        shots.of(name, app);
    }
    shots.sized(
        "90-setup-520x760",
        setup(Step::Folders, choose),
        520.0,
        760.0,
    );
    let largest = [
        ThemeChange::FontSize(FontSize::Large),
        ThemeChange::TextSize(TextSize::XLarge),
    ];
    with(&largest, || {
        shots.of("91-setup-text-168", setup(Step::Folders, choose));
    });
    with(
        &[ThemeChange::Theme {
            family: "stellar_blade",
            variant: "tachy",
        }],
        || shots.of("92-setup-tachy", setup(Step::Folders, choose)),
    );
}

/// A new computer, and a disk with copies.
fn copies_from_before(shots: &Shots) {
    let with_copies = |setup: &mut Setup| {
        setup.has_copies = true;
        setup.disks[1].has_copies = true;
    };
    shots.of("93-copies-where", setup(Step::Disk, with_copies));
    let mut blue = place(true);
    blue.spot.address = "/run/media/ada/Bleu/Providence".into();
    blue.name = "Bleu".into();
    shots.of(
        "93b-copies-found",
        setup(Step::Disk, |setup| {
            with_copies(setup);
            setup.place = Some(blue);
        }),
    );
    shots.of(
        "93c-no-copies-there",
        setup(Step::Disk, |setup| {
            with_copies(setup);
            setup.place = Some(place(false));
        }),
    );
    shots.of(
        "93d-folders-found",
        setup(Step::Folders, |setup| {
            choose(setup);
            setup.has_copies = true;
            setup.found = ["Documents", "Projets", "Photos", "Coffre"]
                .iter()
                .map(|name| PathBuf::from("/home/ada").join(name))
                .collect();
            let absent = setup.found[2..].to_vec();
            setup.draft.folders.push(absent[0].clone());
            setup.absent = absent.into_iter().collect();
            setup.draft.exclusions = ["*.iso", "node_modules"]
                .iter()
                .filter_map(|text| crate::engine::exclusion::Exclusion::parse(text))
                .collect();
        }),
    );
    shots.of(
        "84b-setup-disk-small",
        setup(Step::Disk, |setup| {
            choose(setup);
            let mut place = place(false);
            place.spot.space = Some(Space {
                free: 24_000_000_000,
                total: 1_000_000_000_000,
            });
            setup.place = Some(place);
        }),
    );
}

fn preferences(shots: &Shots) {
    let open = |category: usize, sections: &[&'static str]| {
        let mut app = of_the_design();
        app.around.scan = scan();
        app.around.games = [("/g".to_string(), "Portal".to_string())].into();
        let settings = app.settings().unwrap().clone();
        app.status = Some(Ok(Box::new(status(
            Settings {
                exclusions: ["node_modules", "*.iso"]
                    .iter()
                    .filter_map(|text| crate::engine::exclusion::Exclusion::parse(text))
                    .collect(),
                kept_caches: vec!["/home/ada/Projets/outils".into()],
                ..settings
            },
            sample::history(),
        ))));
        let mut driver = Driver::new(app, Size::new(1160.0, 760.0));
        driver.send(Message::TogglePreferences);
        driver.send(Message::Category(category));
        for section in sections {
            driver.send(Message::ToggleSection(section));
        }
        driver
    };
    shots.save("95-preferences", &mut open(0, &["language"]));
    shots.save("96-preferences-appearance", &mut open(1, &["theme"]));
    shots.save(
        "97-preferences-copies",
        &mut open(COPIES, &["folders", "left_out"]),
    );
    let mut driver = open(COPIES, &["folders", "left_out"]);
    driver.resize(Size::new(1160.0, 1300.0));
    shots.save("97c-preferences-left-out", &mut driver);
    shots.save(
        "98-preferences-disks",
        &mut open(COPIES, &["destinations", "schedule", "restic"]),
    );
    let mut driver = open(COPIES, &["search"]);
    driver.app.around.names_size = 38_000_000;
    shots.save("98b-preferences-search", &mut driver);
    let mut driver = open(COPIES, &["folders", "left_out"]);
    driver.resize(Size::new(520.0, 760.0));
    shots.save("97b-preferences-520", &mut driver);
    shots.save("94-about", &mut open(COPIES + 1, &[]));
    let mut driver = open(COPIES, &[]);
    for _ in 0..6 {
        driver.key(Named::Tab);
    }
    shots.save("99-preferences-focus", &mut driver);
}

/// The answers of the timeline.
fn past_answers(shots: &Shots) {
    let day = || {
        let mut app = of_the_design();
        app.home.ticks.clear();
        sample::know_the_day(&mut app);
        app
    };
    shots.of("100-day", day());
    let mut app = day();
    app.home.day.know("copy53", Answer::Asking);
    shots.of("100b-day-asks", app);
    let mut app = day();
    app.home.day.know("copy53", Answer::First);
    shots.of("100c-day-first", app);
    let mut app = day();
    app.home
        .day
        .know("copy53", Answer::Failed(Failure::DestinationAbsent));
    shots.of("100d-day-away", app);
    shots.sized("100e-day-520", day(), 520.0, 760.0);
    shots.sized("100f-day-1920", day(), 1920.0, 1080.0);
    shots.sized("100g-day-870", day(), 870.0, 1000.0);

    let sifted = |change, folder: Option<&str>| {
        let mut driver = Driver::new(day(), DESIGN);
        driver.send(DayMessage::Filter(change));
        if let Some(folder) = folder {
            driver.send(HomeMessage::GoTo(Some(folder.into())));
        }
        driver
    };
    shots.save("101-added", &mut sifted(Change::Added, None));
    let mut driver = sifted(Change::Added, Some("/home/ada/Projets"));
    driver.click_on("vm.qcow2");
    shots.save("101b-added-inside", &mut driver);
    let mut driver = sifted(Change::Added, Some("/home/ada/Projets"));
    driver.click_on("site");
    shots.save("101d-folder-of-a-day", &mut driver);
    driver.click_on("Exclure à l’avenir");
    driver.app.home.rescue = Rescue::Unsure(Doubt::LeaveOut {
        rules: vec![Exclusion::parse("/home/ada/Projets/site").unwrap()],
        folders: vec!["site".into()],
        files: Weight::Known(512),
    });
    shots.save("101e-whole-folder", &mut driver);
    driver.resize(Size::new(520.0, 760.0));
    shots.save("101g-whole-folder-520", &mut driver);
    driver.resize(DESIGN);
    driver.click_on("Ne plus copier");
    shots.save("101f-folder-left-out", &mut driver);
    shots.save(
        "101c-removed",
        &mut sifted(Change::Removed, Some("/home/ada/Documents")),
    );

    let text = || sample::traced(sample::old_text());
    shots.of("102-versions", text());
    shots.sized("102b-versions-520", text(), 520.0, 760.0);
    shots.sized("102c-versions-1920", text(), 1920.0, 1080.0);
    let mut app = text();
    app.home.panel = Panel::Look;
    shots.of("102d-version-large", app);
    let mut app = text();
    app.home.past.choose_first();
    shots.of("102e-version-loads", app);
    shots.of("102f-pictures", sample::traced(sample::old_picture()));
    let mut app = sample::traced(sample::old_picture());
    app.home.panel = Panel::Look;
    shots.of("102g-pictures-large", app);
    shots.of("102h-same", sample::traced(sample::same_file()));
    let link = Seen {
        content: SeenContent::Link("../Partage/notes.md".into()),
        ..sample::same_file()
    };
    shots.of("102j-link", sample::traced(link));
    let mut app = text();
    if let Some(trace) = &mut app.home.trace {
        trace.versions = Versions::Loading;
    }
    shots.of("102i-versions-load", app);

    let search = |text: &str| sample::searched(text);
    let gap = |name: &str, until: Option<&str>| search::Gap {
        id: "games".into(),
        name: name.into(),
        until: until.map(|day| format!("{day}T03:00:00Z").parse().unwrap()),
    };
    shots.of("103-search", search("rapport"));
    let mut driver = Driver::new(search("rapport"), DESIGN);
    driver.click_on("rapport final.odt");
    shots.save("103b-search-chosen", &mut driver);
    shots.of("103c-search-none", search("zzz"));
    shots.of("103d-search-empty", search(""));
    let behind = |text: &str, gaps: Vec<search::Gap>, away: bool| {
        let mut app = search(text);
        if let Some(Ok(status)) = &app.status {
            let here = status.destinations.iter();
            let here = here.map(|one| one.destination.id.clone()).collect();
            app.around.here = Some(if away { HashSet::default() } else { here });
        }
        if let Some(answer) = app.home.search.as_mut().and_then(|one| one.answer.as_mut()) {
            answer.gaps = gaps;
        }
        app
    };
    let late = || vec![gap("Jeux", Some("2026-11-20"))];
    let two = || vec![gap("Jeux", Some("2026-11-20")), gap("Serveur", None)];
    shots.of("103h-search-behind", behind("zzz", late(), false));
    shots.of("103i-search-two-behind", behind("zzz", two(), false));
    shots.of("103j-search-behind-away", behind("zzz", late(), true));
    shots.of("103k-search-found-behind", behind("rapport", late(), false));
    shots.of("103l-search-without", behind("rapport", two(), false));
    shots.sized(
        "103m-search-behind-520",
        behind("zzz", two(), false),
        520.0,
        760.0,
    );
    shots.sized(
        "103n-search-found-behind-520",
        behind("rapport", late(), false),
        520.0,
        760.0,
    );
    let mut app = search("rapport");
    if let Some(search) = &mut app.home.search {
        search.answer = Some(search::Answer {
            is_empty_handed: true,
            gaps: vec![gap("Jeux", None)],
            ..search::Answer::default()
        });
    }
    shots.of("103e-search-prepares", app);
    let mut app = search("rapport");
    if let Some(Ok(status)) = &mut app.status {
        status.settings.search = false;
    }
    shots.of("103f-search-off", app);
    let mut driver = Driver::new(search("rapport"), Size::new(520.0, 760.0));
    driver.click_on("rapport final.odt");
    shots.save("103g-search-520", &mut driver);

    let mut driver = Driver::new(of_the_design(), DESIGN);
    driver.click_on("à leur place");
    shots.save("104-in-place", &mut driver);
    let asking = |number, width, height| {
        let mut app = of_the_design();
        app.home.rescue = Rescue::Asking(Box::new(sample::question(number)));
        Driver::new(app, Size::new(width, height))
    };
    shots.save("104b-question", &mut asking(3, 1160.0, 560.0));
    shots.save("104c-question-one", &mut asking(1, 1160.0, 560.0));
    shots.save("104d-question-many-520", &mut asking(60, 520.0, 760.0));
    let compared = |width, height| {
        let mut driver = asking(3, width, height);
        driver.app.home.comparison = Some(Comparison {
            rank: 1,
            look: Look::Ready(Box::new(sample::old_text())),
        });
        driver
    };
    shots.save("104j-comparison", &mut compared(1160.0, 560.0));
    shots.save("104k-comparison-520", &mut compared(520.0, 760.0));
    let mut app = of_the_design();
    app.home.ticks.clear();
    let last = Last {
        files: 13,
        at: "2026-12-03T10:00:00Z".parse().ok(),
    };
    app.home.undo = Some(last);
    app.home.rescue = Rescue::Placed(Summary {
        came: 12,
        replaced: 1,
        beside: 2,
        same: 214,
        folder: Some("/home/ada/Documents".into()),
        ..Summary::default()
    });
    shots.of("104e-put-back", app);
    let mut app = of_the_design();
    app.home.ticks.clear();
    app.home.undo = Some(last);
    let mut driver = Driver::new(app, DESIGN);
    shots.save("104f-undo-later", &mut driver);
    driver.click_on("Annuler la dernière");
    shots.save("104h-undo-sure", &mut driver);
    driver.resize(Size::new(520.0, 760.0));
    shots.save("104i-undo-sure-520", &mut driver);
    shots.sized("104g-in-place-520", of_the_design(), 520.0, 760.0);

    let look = Change::Added;
    let theme = |family, variant| ThemeChange::Theme { family, variant };
    let largest = [
        ThemeChange::FontSize(FontSize::Large),
        ThemeChange::TextSize(TextSize::XLarge),
        ThemeChange::DyslexiaFont(true),
    ];
    for (name, change) in [
        ("tokyonight", vec![theme("tokyonight", "night")]),
        ("parchment", vec![theme("parchment", "light")]),
        ("high-contrast", vec![ThemeChange::HighContrast(true)]),
        ("largest", largest.into()),
    ] {
        with(&change, || {
            shots.save(&format!("105-day-{name}"), &mut sifted(look, None));
            shots.of(&format!("105b-versions-{name}"), text());
            let mut driver = Driver::new(search("rapport"), DESIGN);
            driver.click_on("rapport final.odt");
            shots.save(&format!("105c-search-{name}"), &mut driver);
            let mut app = of_the_design();
            app.home.rescue = Rescue::Unsure(Doubt::LeaveOut {
                rules: Vec::new(),
                folders: vec!["Projets".into()],
                files: Weight::Known(2104),
            });
            shots.of(&format!("105e-whole-folder-{name}"), app);
            shots.save(
                &format!("105d-question-{name}"),
                &mut asking(3, 1160.0, 560.0),
            );
        });
    }
}

/// Old copies that could go from a disk.
fn making_room(shots: &Shots) {
    let known = || sample::old_copies(Room::Known(41_300_000_000));
    shots.of("110-room", known());
    let mut driver = Driver::new(known(), DESIGN);
    driver.send(HomeMessage::Month(false));
    shots.save("110b-room-back", &mut driver);
    shots.of("110c-room-weighs", sample::old_copies(Room::Asking));
    let old = Failure::ResticTooOld {
        found: "0.18.1".into(),
    };
    shots.of("110d-room-unknown", sample::old_copies(Room::Unknown(old)));
    shots.sized("110e-room-520", known(), 520.0, 760.0);
    shots.sized("110f-room-1920", known(), 1920.0, 1080.0);
    for (name, width, height) in [
        ("110j-room-at-once", 1160.0, 560.0),
        ("110k-room-at-once-520", 520.0, 760.0),
    ] {
        let mut driver = Driver::new(known(), Size::new(width, height));
        driver.send(crate::app::cleaning::CleaningMessage::AtOnce(true));
        shots.save(name, &mut driver);
    }
    let mut app = known();
    app.home.cleaning = Some(Cleaning::sample("games", None, Room::Asking));
    shots.of("110g-room-reads", app);
    let nothing = |bytes| {
        let mut app = of_the_design();
        let found = Found {
            listed: Vec::new(),
            thinned: Default::default(),
        };
        app.home.cleaning = Some(Cleaning::sample("games", Some(found), Room::Known(bytes)));
        app
    };
    shots.of("110h-room-nothing", nothing(0));
    shots.of("110i-room-leftovers", nothing(3_100_000_000));

    // Days that are kept for ever.
    let keep = |app: &mut App| {
        if let Some(Ok(status)) = &mut app.status {
            let zone = sample::now().time_zone().clone();
            let days = ["2026-10-09", "2026-10-21", "2026-11-05"];
            let days = days.map(|day| KeptDay::new(sample::date(day), &zone));
            status.settings.kept_days = days.into();
        }
        let _ = app.work_out();
    };
    let mut app = known();
    keep(&mut app);
    shots.of("111-room-kept", app);
    let mut app = of_the_design();
    keep(&mut app);
    app.home.ticks.clear();
    sample::know_the_day(&mut app);
    let mut driver = Driver::new(app, DESIGN);
    shots.save("111b-keep-this-day", &mut driver);

    // What was agreed, until it is done.
    let agreed = |due: &str, change: &dyn Fn(&mut Agreed)| {
        let mut app = known();
        let going: Vec<Snapshot> = app.home.cleaning.take().unwrap().going.clone();
        let going: Vec<&Snapshot> = going.iter().collect();
        let mut agreed = Agreed::new(&going, 41_300_000_000, false, &sample::now());
        agreed.due = due.parse().unwrap();
        change(&mut agreed);
        if let Some(Ok(status)) = &mut app.status {
            status.cleaning.insert("games".into(), agreed);
        }
        app
    };
    let later = "2026-12-29T08:10:00Z";
    shots.of("112-room-agreed", agreed(later, &|_| {}));
    shots.sized("112b-room-agreed-520", agreed(later, &|_| {}), 520.0, 760.0);
    let mut app = agreed(later, &|_| {});
    app.home.panel = Panel::Proof;
    shots.of("112c-room-agreed-facts", app);
    // Two disks: a line for both, and one for each among the facts.
    let both = |panel| {
        let mut app = agreed(later, &|_| {});
        let status = app.status.as_mut().unwrap().as_mut().unwrap();
        let cleaning = std::mem::take(&mut status.cleaning);
        let mut settings = settings();
        let blue = destination("blue", "Bleu", "/mnt/blue", DiskKind::Removable);
        settings.destinations.push(blue);
        **status = sample::status(settings, status.history.clone());
        let mut soon = cleaning["games"].clone();
        soon.due = "2026-12-20T08:10:00Z".parse().unwrap();
        status.cleaning = cleaning;
        status.cleaning.insert("blue".into(), soon);
        app.home.panel = panel;
        app
    };
    shots.of("112g-room-two-places", both(Panel::None));
    shots.sized(
        "112h-room-two-places-facts",
        both(Panel::Proof),
        1160.0,
        900.0,
    );
    let mut app = of_the_design();
    let held = Failure::NoneMayGo {
        why: crate::engine::cleaning::Obstacle::Clock,
    };
    app.notice = Some(Notice {
        mood: crate::wording::state::Mood::Warning,
        ..Notice::failure(&held)
    });
    shots.of("112i-room-none-may-go", app);
    // A pass that was cut short, after some of the copies and after all of them.
    for (name, left) in [("112d-room-goes-on", 0), ("112f-room-begun", 30)] {
        let mut app = agreed("2026-12-20T08:10:00Z", &|_| {});
        let status = app.status.as_mut().unwrap().as_mut().unwrap();
        let copies = &status.cleaning["games"].copies;
        let gone = copies.iter().skip(left).map(|one| one.snapshot.clone());
        status.destinations[0].removed = gone.collect();
        shots.of(name, app);
    }
    let mut app = agreed("2026-12-20T08:10:00Z", &|_| {});
    let lost = Copy {
        drops: vec![Drop {
            path: "/home/ada/Photos".into(),
            before: 8911,
            after: 12,
            since: sample::now().timestamp(),
            game: None,
        }],
        ..Copy::default()
    };
    if let Some(Ok(status)) = &mut app.status {
        let at = sample::now().timestamp();
        let mut history = status.history.clone();
        history.add(entry("games", Task::Copy, at, Outcome::Copied(lost)));
        let cleaning = std::mem::take(&mut status.cleaning);
        **status = sample::status(settings(), history);
        status.cleaning = cleaning;
    }
    shots.of("112e-room-held", app);
    let mut history = sample::history();
    let at = sample::now().timestamp();
    let cleaned = Outcome::Cleaned {
        copies: 338,
        bytes: Some(41_300_000_000),
    };
    history.add(entry("games", Task::Cleaning, at, cleaned));
    let mut app = sample::app(status(settings(), history));
    app.home.panel = Panel::Proof;
    shots.of("113b-room-made", app);
    let mut app = of_the_design();
    app.activity = running(Task::Cleaning, 0.0);
    shots.of("113-room-runs", app);

    let theme = |family, variant| ThemeChange::Theme { family, variant };
    let largest = [
        ThemeChange::FontSize(FontSize::Large),
        ThemeChange::TextSize(TextSize::XLarge),
        ThemeChange::DyslexiaFont(true),
    ];
    for (name, change) in [
        ("tokyonight", vec![theme("tokyonight", "night")]),
        ("high-contrast", vec![ThemeChange::HighContrast(true)]),
        ("largest", largest.into()),
    ] {
        with(&change, || {
            let mut app = known();
            keep(&mut app);
            shots.of(&format!("114-room-{name}"), app);
            shots.of(&format!("114b-agreed-{name}"), agreed(later, &|_| {}));
        });
    }
    set_locale(Locale::En);
    shots.of("115-english-room", known());
    shots.of("115b-english-agreed", agreed(later, &|_| {}));
    set_locale(Locale::Fr);
}

/// Copies on a server: the questions, and what can go wrong with one.
fn servers(shots: &Shots) {
    let met = || Met {
        before: None,
        server: nas(),
        key: HostKey::sample("SHA256:57U+/5R4OBxwm/VQ0WRuNJVkWBVLtjHd5Wtj2aPCfOA"),
        line: "restrict,command=\"internal-sftp\" ssh-ed25519 \
               AAAAC3NzaC1lZDI1NTE5AAAAIC/TpM8crLXpPEMrAyCZ3IZ4dG3sqGa/0rWpYZ7k/TvI Providence"
            .into(),
    };
    let asked = |step: Meeting, change: &dyn Fn(&mut Setup)| {
        setup(Step::Disk, |setup| {
            choose(setup);
            let mut form = ServerForm::new();
            form.address = "ada@nas.local".into();
            form.step = step;
            setup.server = Some(form);
            change(setup);
        })
    };
    let on_server = |setup: &mut Setup, existing: bool, space: Option<Space>| {
        let mut place = place(existing);
        place.spot.address = nas().into();
        place.spot.space = space;
        place.name = "nas.local".into();
        setup.place = Some(place);
    };
    let space = Some(Space {
        free: 2_400_000_000_000,
        total: 4_000_000_000_000,
    });
    shots.of("120-server-card", setup(Step::Disk, choose));
    let mut empty = asked(Meeting::Typing, &|setup| {
        if let Some(form) = &mut setup.server {
            form.address.clear();
        }
    });
    empty.notice = None;
    shots.of("120b-server-typing", empty);
    let refused = |setup: &mut Setup| {
        let bad = crate::engine::ssh::BadAddress::NoUser;
        setup.refusal = Some(crate::wording::bad_address(bad));
    };
    shots.of("120c-server-refused", asked(Meeting::Typing, &refused));
    shots.of(
        "121-server-calls",
        asked(Meeting::Calling(Default::default()), &|_| {}),
    );
    let silent = |setup: &mut Setup| {
        setup.problem = Some(Failure::ServerAway {
            detail: "nas.local: No route to host".into(),
        });
    };
    shots.of("121b-server-silent", asked(Meeting::Typing, &silent));
    shots.of("122-server-met", asked(Meeting::Met(met()), &|_| {}));
    let mut driver = Driver::new(
        asked(Meeting::Met(met()), &|_| {}),
        Size::new(1160.0, 900.0),
    );
    shots.save("122b-server-met-900", &mut driver);
    driver.resize(Size::new(520.0, 900.0));
    shots.save("122c-server-met-520", &mut driver);
    let refused = |setup: &mut Setup| {
        setup.problem = Some(Failure::KeyRefused {
            detail: "ada@nas.local: Permission denied (publickey).".into(),
        });
    };
    shots.of("122d-server-refuses", asked(Meeting::Met(met()), &refused));
    let other = "SHA256:OfpWxGjDmIBZqP8/9zCVSiGvqgDIbA3J8rMLw9H2dX4";
    for (name, before) in [
        ("122f-server-known", met().key.fingerprint.as_str()),
        ("122g-server-other-key", other),
    ] {
        let met = Met {
            before: Some(before.into()),
            ..met()
        };
        shots.of(name, asked(Meeting::Met(met), &|_| {}));
    }
    let trying = Meeting::Trying(met(), Default::default());
    shots.of("122e-server-tries", asked(trying, &|_| {}));
    let ready = |setup: &mut Setup| on_server(setup, false, space);
    shots.of("123-server-ready", asked(Meeting::Met(met()), &ready));
    let mute = |setup: &mut Setup| on_server(setup, false, None);
    shots.of(
        "123b-server-without-room",
        asked(Meeting::Met(met()), &mute),
    );
    let existing = |setup: &mut Setup| on_server(setup, true, space);
    shots.of(
        "123c-server-with-copies",
        asked(Meeting::Met(met()), &existing),
    );

    // In use.
    let mut two = settings();
    let kind = DiskKind::AlwaysPlugged;
    let mut server = destination("nas", "Serveur", "", kind);
    server.address = nas().into();
    two.destinations.push(server.clone());
    let with = |outcome: Option<Outcome>| {
        let mut history = sample::history();
        for day in ["2026-12-20", "2026-12-21", "2026-12-22"] {
            let copy = Copy {
                snapshot: format!("nas{day}"),
                files: 12_660,
                bytes: 49_142_000_000,
                ..Copy::default()
            };
            let at = sample::night(sample::date(day));
            history.add(entry("nas", Task::Copy, at, Outcome::Copied(copy)));
        }
        let at = sample::now().timestamp();
        history
            .entries
            .extend(outcome.map(|one| entry("nas", Task::Copy, at, one)));
        sample::app(status(two.clone(), history))
    };
    shots.of("124-server-in-use", with(None));
    let mut app = with(None);
    app.home.panel = Panel::Proof;
    app.around
        .space
        .extend(space.map(|one| ("nas".into(), one)));
    shots.sized("124b-server-facts", app, 1160.0, 760.0);
    let key = Failure::KeyRefused {
        detail: "ada@nas.local: Permission denied (publickey).".into(),
    };
    let mut app = with(Some(Outcome::Failed(key)));
    app.home.panel = Panel::Proof;
    shots.sized("125-server-key", app, 1160.0, 860.0);
    let changed = || {
        let mut app = with(Some(Outcome::Failed(Failure::ServerChanged)));
        app.home.panel = Panel::Proof;
        app
    };
    shots.of(
        "125b-server-changed",
        with(Some(Outcome::Failed(Failure::ServerChanged))),
    );
    shots.sized("125c-server-changed-facts", changed(), 1160.0, 860.0);
    let mut app = changed();
    app.home.stranger = Some(Stranger {
        id: "nas".into(),
        before: Some(met().key.fingerprint),
        now: Some(HostKey::sample(
            "SHA256:OfpWxGjDmIBZqP8/9zCVSiGvqgDIbA3J8rMLw9H2dX4",
        )),
    });
    shots.sized("125d-server-compared", app, 1160.0, 1060.0);
    let away = Failure::ServerAway {
        detail: "ssh: connect to host nas.local port 22: Connection timed out".into(),
    };
    let mut app = with(Some(Outcome::Failed(away)));
    app.home.silent.insert("nas".into());
    app.home.panel = Panel::Proof;
    shots.sized("125e-server-away", app, 1160.0, 860.0);
    let mut app = with(None);
    let mut view = sample::sheet();
    let password = view.ready().unwrap().password.clone();
    let sheet = Sheet::new(&server, password, &sample::now());
    view.sheet = Some(Ok(sheet.with_fingerprint(&met().key.fingerprint)));
    view.destination = server;
    view.shown = true;
    app.sheet = Some(view);
    app.home.panel = Panel::Sheet;
    shots.sized("126-server-sheet", app, 1160.0, 860.0);
    let theme = ThemeChange::Theme {
        family: "tokyonight",
        variant: "night",
    };
    self::with(&[theme], || {
        shots.sized(
            "127-server-tokyonight",
            asked(Meeting::Met(met()), &|_| {}),
            1160.0,
            900.0,
        );
    });
    set_locale(Locale::En);
    shots.sized(
        "128-english-server",
        asked(Meeting::Met(met()), &|_| {}),
        1160.0,
        900.0,
    );
    set_locale(Locale::Fr);
}

fn nas() -> Server {
    Server::parse("ada@nas.local", "", "Providence").unwrap()
}
