//! The window used as a person would: with the mouse, and with the keyboard
//! alone.

use super::driver::{Driver, key_pressed, with_globals};
use super::home::{Listing, Panel};
use super::sample::{self, date, of_the_design};
use super::*;
use crate::engine::history::Task as Job;
use crate::engine::history::{Copy, Outcome};
use crate::engine::progress::Amount;
use crate::engine::repository::{NodeKind, path_on_disk};
use crate::engine::request::Request;
use crate::engine::steam;
use colony_ui::{FontSize, TextSize};
use iced::keyboard::Modifiers;
use iced::{Point, Size, mouse};

const DESIGN: Size = Size::new(1160.0, 560.0);

fn chosen(driver: &Driver) -> String {
    driver.app.home.past.date().unwrap().to_string()
}

fn ctrl(driver: &mut Driver, letter: &str) {
    let modifiers = Modifiers::COMMAND;
    driver.key_with(Key::Character(letter.into()), modifiers, None);
}

/// Presses Tab until the control under `point` has the focus.
fn tab_to(driver: &mut Driver, words: &str) {
    let target = driver
        .find(words)
        .unwrap_or_else(|| panic!("{words:?} is not on the screen"))
        .center();
    for _ in 0..80 {
        driver.key(Named::Tab);
        let (stops, on) = driver.stops();
        if on.is_some_and(|on| stops[on].contains(target)) {
            return;
        }
    }
    panic!("Tab never reaches {words:?}");
}

#[test]
fn a_click_ticks_and_a_double_click_opens_without_ticking() {
    with_globals(|| {
        let mut app = of_the_design();
        app.home.ticks.clear();
        let mut driver = Driver::new(app, DESIGN);

        driver.click_on("Photos");
        assert_eq!(driver.app.home.ticks.paths(), ["/home/ada/Photos"]);
        assert!(driver.find("Restore 1 folder").is_some());

        driver.click_on("Musique");
        driver.click_on("Musique");
        assert_eq!(driver.app.home.folder.as_deref(), Some("/home/ada/Musique"));
        assert_eq!(driver.app.home.ticks.paths(), ["/home/ada/Photos"]);

        driver.click_on("Folders");
        assert_eq!(driver.app.home.folder, None, "the path leads back");
    });
}

#[test]
fn the_keyboard_alone_does_everything_on_the_main_screen() {
    with_globals(|| {
        let mut app = of_the_design();
        app.home.ticks.clear();
        sample::open_folder(&mut app);
        app.home.folder = None;
        let mut driver = Driver::new(app, DESIGN);

        tab_to(&mut driver, "Projets");
        driver.key(Named::Space);
        assert_eq!(driver.app.home.ticks.paths(), ["/home/ada/Projets"]);
        driver.key(Named::Space);
        assert!(driver.app.home.ticks.is_empty());

        driver.key(Named::Enter);
        assert_eq!(driver.app.home.folder.as_deref(), Some("/home/ada/Projets"));
        let (stops, on) = driver.stops();
        let first = driver.find("Colony").unwrap().center();
        assert!(
            on.is_some_and(|on| stops[on].contains(first)),
            "the keyboard goes on from the first card"
        );
        driver.key(Named::Space);
        assert_eq!(driver.app.home.ticks.paths(), ["/home/ada/Projets/Colony"]);
        driver.key(Named::Backspace);
        assert_eq!(driver.app.home.folder, None);

        tab_to(&mut driver, "Your files are safe");
        driver.key(Named::Enter);
        assert_eq!(driver.app.home.panel, Panel::Proof);
        assert!(driver.find("Test now").is_some());
        // The folders are drawn under it, and out of reach.
        assert!(driver.find("Projets").is_none());
        driver.key(Named::ArrowLeft);
        assert_eq!(chosen(&driver), "2026-12-12", "the timeline is covered");
        driver.key(Named::Escape);
        assert_eq!(driver.app.home.panel, Panel::None);
    });
}

#[test]
fn keys_walk_through_time() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), DESIGN);
        for (key, day) in [
            (Named::ArrowLeft, "2026-12-11"),
            (Named::ArrowRight, "2026-12-12"),
            (Named::PageUp, "2026-11-12"),
            (Named::Home, "2026-10-20"),
            (Named::End, "2026-12-22"),
        ] {
            driver.key(key);
            assert_eq!(chosen(&driver), day);
        }
        assert_eq!(
            driver.app.home.ticks.len(),
            2,
            "folders of the first level stay ticked at another date"
        );
        ctrl(&mut driver, ",");
        assert!(driver.app.preferences_open);
        driver.key(Named::ArrowLeft);
        assert_eq!(chosen(&driver), "2026-12-22");
    });
}

#[test]
fn the_handle_follows_the_pointer_and_stops_on_days_with_a_copy() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), DESIGN);
        // The knob of 12 December.
        driver.point_at(Point::new(938.0, 492.0));
        driver.press(true);
        driver.point_at(Point::new(327.0, 480.0));
        assert_eq!(chosen(&driver), "2026-11-05");
        // Out of the window, the drag goes on.
        driver.point_at(Point::new(-50.0, 300.0));
        driver.press(false);
        assert_eq!(chosen(&driver), "2026-10-20");
        driver.point_at(Point::new(600.0, 480.0));
        assert_eq!(chosen(&driver), "2026-10-20", "the button is up");
    });
}

#[test]
fn a_tick_inside_a_folder_is_dropped_with_a_word_when_the_date_changes() {
    with_globals(|| {
        let mut app = of_the_design();
        app.home.ticks.clear();
        sample::open_folder(&mut app);
        app.home
            .ticks
            .toggle("/home/ada/Projets/LICENSE", NodeKind::File, |_| None);
        let mut driver = Driver::new(app, DESIGN);

        driver.key(Named::ArrowLeft);
        assert!(driver.app.home.ticks.is_empty());
        assert!(driver.app.notice.is_some());
        assert_eq!(
            driver.app.home.folder.as_deref(),
            Some("/home/ada/Projets"),
            "the folder stays open, at the other date"
        );
        // Escape closes one thing at a time.
        driver.key(Named::Escape);
        assert!(driver.app.notice.is_none() && driver.app.home.folder.is_some());
        driver.key(Named::Escape);
        assert!(driver.app.home.folder.is_none());
    });
}

#[test]
fn the_name_opens_and_closes_preferences() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), DESIGN);
        driver.click_on("Providence");
        assert!(driver.app.preferences_open);
        driver.send(Message::Category(2));
        driver.click_on("Providence");
        assert!(!driver.app.preferences_open);
        driver.click_on("Providence");
        assert_eq!(
            driver.app.category,
            view::COPIES,
            "it reopens on the copies"
        );
        driver.key(Named::Escape);
        assert!(!driver.app.preferences_open);
    });
}

#[test]
fn the_keyboard_works_in_the_parts_colony_ui_draws() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), Size::new(1160.0, 760.0));
        driver.send(Message::TogglePreferences);

        // Five controls in the banner, five categories, six sections.
        assert_eq!(driver.stops().0.len(), 16);
        tab_to(&mut driver, "Accessibility");
        driver.key(Named::Enter);
        assert_eq!(driver.app.category, 2);
        tab_to(&mut driver, "Vision");
        driver.key(Named::Enter);
        tab_to(&mut driver, "High contrast");
        driver.key(Named::Space);
        assert!(driver.app.prefs.standard.high_contrast);

        // A drop-down list has no keyboard of its own.
        tab_to(&mut driver, "Reading");
        driver.key(Named::Enter);
        let before = driver.app.prefs.standard.text_size_a11y;
        tab_to(&mut driver, "Reading");
        driver.key(Named::Tab);
        driver.key(Named::ArrowDown);
        assert_ne!(driver.app.prefs.standard.text_size_a11y, before);
    });
}

/// Nothing may sit outside the window, whatever the size, the language and the
/// text size: a control out of reach is a control that does not exist.
#[test]
fn every_control_stays_inside_the_window() {
    with_globals(|| {
        for language in [i18n::Locale::En, i18n::Locale::Fr] {
            i18n::set_locale(language);
            for largest in [false, true] {
                let mut prefs = Prefs::default().standard;
                prefs.reduce_motion = true;
                if largest {
                    prefs.font_size = FontSize::Large;
                    prefs.text_size_a11y = TextSize::XLarge;
                    prefs.dyslexia_font = true;
                }
                prefs.apply();
                for (width, height) in [
                    (380.0, 320.0),
                    (520.0, 760.0),
                    (1160.0, 560.0),
                    (3440.0, 1440.0),
                ] {
                    let mut app = of_the_design();
                    sample::open_folder(&mut app);
                    let mut open = of_the_design();
                    open.home.panel = Panel::Proof;
                    let size = Size::new(width, height);
                    let mut stops = Driver::new(app, size).stops().0;
                    stops.extend(Driver::new(open, size).stops().0);
                    for stop in stops {
                        assert!(
                            stop.x >= -0.5 && stop.x + stop.width <= width + 0.5,
                            "{stop:?} in {width}x{height}, large text: {largest}"
                        );
                        assert!(
                            stop.width > 8.0 && stop.height > 8.0,
                            "{stop:?} is too small"
                        );
                    }
                }
            }
        }
    });
}

#[test]
fn a_preference_change_is_saved_at_once() {
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("preferences").join("preferences.json");
        let mut app = App {
            prefs_path: Some(path.clone()),
            ..App::default()
        };

        let _ = app.update(Message::Preference(Change::FontSize(FontSize::Large)));
        assert_eq!(app.notice, None);
        let _ = app.update(Message::Preference(Change::Theme {
            family: "gruvbox",
            variant: "dark",
        }));
        assert!(app.notice.is_some(), "a theme change is confirmed");

        let saved = preferences::load(&path).unwrap();
        assert_eq!(saved, app.prefs);
        assert_eq!(saved.standard.font_size, FontSize::Large);
    });
}

/// Two disks: one copied every night, and a blue one twice.
fn two_disks() -> App {
    let mut settings = sample::settings();
    let disk = crate::engine::settings::DiskKind::Removable;
    let blue = sample::destination("blue", "Blue", "/mnt/blue", disk);
    settings.destinations.push(blue);
    let mut history = sample::history();
    for day in ["2026-12-01", "2026-12-20"] {
        let copy = Copy {
            snapshot: format!("blue {day}"),
            files: 1,
            ..Copy::default()
        };
        let at = sample::night(date(day)).checked_add(jiff::SignedDuration::from_hours(9));
        let outcome = Outcome::Copied(copy);
        history.add(sample::entry("blue", Job::Copy, at.unwrap(), outcome));
    }
    sample::app(sample::status(settings, history))
}

#[test]
fn a_disk_shows_its_copies_alone_then_all_come_back() {
    with_globals(|| {
        let mut driver = Driver::new(two_disks(), DESIGN);
        let shown = |driver: &Driver| driver.app.shown().unwrap().name.clone();
        assert_eq!(
            (shown(&driver), chosen(&driver)),
            ("Jeux".into(), "2026-12-22".into())
        );
        assert_eq!(driver.app.home.past.bars.len(), 64);

        driver.click_on("Blue");
        assert_eq!(
            (shown(&driver), chosen(&driver)),
            ("Blue".into(), "2026-12-20".into())
        );
        assert_eq!(driver.app.home.past.bars.len(), 22, "from its first copy");
        driver.key(Named::Home);
        assert_eq!(chosen(&driver), "2026-12-01");

        driver.click_on("Blue");
        assert_eq!(driver.app.home.only, None);
        assert_eq!(driver.app.home.past.bars.len(), 64);
        assert_eq!(chosen(&driver), "2026-12-01", "the date stays");
        assert_eq!(shown(&driver), "Blue");
        // The same day on the other disk.
        driver.key(Named::ArrowLeft);
        assert_eq!(
            (shown(&driver), chosen(&driver)),
            ("Jeux".into(), "2026-12-01".into())
        );
    });
}

/// A day with a copy on two disks, one of them in a drawer.
#[test]
fn a_day_opens_the_copy_that_is_there() {
    with_globals(|| {
        let mut app = two_disks();
        app.around.here = Some(["games".to_string()].into());
        let _ = app.refresh_past();
        let bar = app.home.past.bar_of(date("2026-12-20")).unwrap();
        app.home.past.choose_bar(bar);
        assert_eq!(app.shown().unwrap().id, "games");
        app.home.past.choose_bar(bar);
        assert_eq!(app.shown().unwrap().id, "blue", "a second click");
    });
}

#[test]
fn a_click_beside_the_open_banner_closes_it() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), Size::new(1160.0, 800.0));
        driver.click_on("Your files are safe");
        assert_eq!(driver.app.home.panel, Panel::Proof);
        let before = chosen(&driver);
        driver.click(Point::new(300.0, 780.0));
        assert_eq!(driver.app.home.panel, Panel::None);
        assert_eq!(chosen(&driver), before, "and does nothing else");
    });
}

/// The cards keep their place, and the timeline does not rise again.
#[test]
fn what_is_under_the_open_banner_stays_as_it_was() {
    with_globals(|| {
        let mut app = of_the_design();
        sample::open_folder(&mut app);
        let mut driver = Driver::new(app, DESIGN);
        driver.click_on("3 more");
        assert!(driver.app.home.at_end);
        let before = driver.picture(1.0).1;
        driver.send(HomeMessage::Panel(Panel::Proof));
        driver.send(Message::Escape);
        assert!(driver.picture(1.0).1 == before);
    });
}

#[test]
fn the_old_version_of_a_file_is_chosen_where_it_lies() {
    with_globals(|| {
        let mut driver = Driver::new(two_disks(), DESIGN);
        driver.app.home.only = Some("blue".into());
        driver.send(HomeMessage::TakeBack {
            destination: "games".into(),
            snapshot: "copy40".into(),
            path: "/home/ada/Projets/LICENSE".into(),
        });
        assert_eq!(chosen(&driver), "2026-11-29");
        assert_eq!(driver.app.shown().unwrap().id, "games");
        assert_eq!(driver.app.home.folder.as_deref(), Some("/home/ada/Projets"));
        assert_eq!(driver.app.home.ticks.paths(), ["/home/ada/Projets/LICENSE"]);

        // Never another version in its place.
        driver.send(HomeMessage::TakeBack {
            destination: "games".into(),
            snapshot: "never".into(),
            path: "/home/ada/Projets/LICENSE".into(),
        });
        assert!(driver.app.home.ticks.is_empty());
        assert!(driver.find("This copy is no longer there").is_some());
    });
}

/// The window of the design, whose settings are in a file.
fn with_settings(folder: &tempfile::TempDir) -> App {
    let places = Places::inside(folder.path().into());
    let mut app = of_the_design();
    app.settings().unwrap().save(&places).unwrap();
    app.places = Some(places);
    app
}

fn saved(driver: &Driver) -> Settings {
    Settings::load(driver.app.places.as_ref().unwrap()).unwrap()
}

#[cfg(unix)]
#[test]
fn the_last_card_shows_what_is_not_copied_and_answers() {
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let mut driver = Driver::new(with_settings(&folder), Size::new(1160.0, 1600.0));
        // What the page counts is this computer, and not the one of the test.
        driver.app.home.panel = Panel::Outside;
        driver.redraw();
        assert!(driver.find("Your rules").is_some());
        assert!(
            driver.find("Protect this place").is_none(),
            "nothing is chosen"
        );

        driver.click_on("Vidéos");
        driver.click_on("Téléchargements");
        assert!(driver.find("Protect 2 places").is_some());
        // One button cannot do two things.
        driver.click_on("node_modules");
        assert!(driver.find("Leave this one out").is_some());
        driver.click_on("Leave this one out");
        let rule = "/home/ada/Projets/site/node_modules";
        assert_eq!(saved(&driver).exclusions[0].as_str(), rule);
        assert!(driver.app.notice.is_some());

        for (card, check) in [
            ("Bureau", "/home/ada/Bureau"),
            ("target", "/home/ada/Projets/Colony/target"),
        ] {
            // The list was read again, from this computer.
            driver.app.around.outside = sample::outside();
            driver.app.notice = None;
            driver.redraw();
            driver.click_on(card);
            driver.click_on("Protect this place");
            let settings = saved(&driver);
            let all = settings.folders.iter().chain(&settings.kept_caches);
            assert_eq!(all.last().unwrap(), Path::new(check));
        }
        assert_eq!(driver.app.home.panel, Panel::Outside, "it stays open");
    });
}

/// A disk of projects has hundreds of them.
#[cfg(unix)]
#[test]
fn everything_that_can_be_made_again_is_chosen_with_one_click() {
    use crate::engine::outside::{Place, Subject};
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let mut app = with_settings(&folder);
        let modules = app.around.outside.iter().find(|one| one.is_copied());
        let modules = modules.unwrap().clone();
        let place = |number: u32| Place {
            subject: Subject::Folder(format!("/home/ada/{number}/node_modules").into()),
            ..modules.clone()
        };
        app.around.outside = (0..120).map(place).collect();
        app.home.panel = Panel::Outside;
        let mut driver = Driver::new(app, Size::new(1160.0, 3000.0));
        assert!(driver.find("in 49").is_some() && driver.find("in 50").is_none());
        driver.click_on("Show more (70 left)");
        assert!(driver.find("in 119").is_some());
        driver.click_on("Choose all");
        driver.click_on("Choose none");
        assert!(driver.app.outside.chosen.is_empty());
        driver.click_on("Choose all");
        driver.click_on("Leave 120 folders out");
        assert_eq!(saved(&driver).exclusions.len(), 120);
    });
}

/// Someone may want the saves of a game that was removed a year ago.
#[test]
fn an_old_copy_knows_its_games_without_counting_them() {
    with_globals(|| {
        let mut app = with_games();
        app.home.past.choose_first();
        let roots = app.roots();
        let games = roots.last().unwrap();
        assert_eq!((games.path.as_str(), games.files), (steam::ALL, Some(6)));

        let snapshot = crate::engine::messages::Snapshot {
            id: "copy0".into(),
            time: sample::night(date("2026-10-20")),
            paths: [
                "/home/ada/Photos",
                "/g/steamapps/compatdata/400/pfx/drive_c/users",
            ]
            .map(|path| path_on_disk(path).display().to_string())
            .into(),
            hostname: String::new(),
            tags: Vec::new(),
            original: None,
            summary: None,
        };
        app.home.set_listed("games", vec![snapshot]);
        let games = app.games();
        assert_eq!((games.len(), games[0].name.as_str()), (1, "Portal"));
        assert_eq!(games[0].files, None, "nobody asked the repository yet");
    });
}

#[cfg(unix)]
#[test]
fn a_file_whose_name_is_no_text_is_not_said_to_be_left_out() {
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let mut driver = Driver::new(with_settings(&folder), DESIGN);
        let stand_in = "/home/ada/caf\u{fffd}".to_string();
        driver.send(CopiesMessage::ExcludeFiles(vec![stand_in]));
        let settings = saved(&driver);
        assert!(settings.exclusions.is_empty() && settings.accepted_unread.is_empty());
        assert!(driver.app.notice.is_some());
        let space = "/home/ada/report ".to_string();
        driver.send(CopiesMessage::ExcludeFiles(vec![space.clone()]));
        assert_eq!(saved(&driver).exclusions[0].as_str(), space);
    });
}

/// The button that answers must not end up under the answer.
#[test]
fn a_notice_hides_neither_the_folders_nor_the_date() {
    with_globals(|| {
        for (width, height) in [(1160.0, 560.0), (1920.0, 1080.0), (520.0, 760.0)] {
            for first in [true, false] {
                let mut app = of_the_design();
                if first {
                    app.home.past.choose_first();
                }
                app.notice = Some(Notice {
                    todo: Some("Close what is open on it, then eject it.".into()),
                    until: None,
                    left_out: Vec::new(),
                    ..Notice::information("A long word about the disk")
                });
                let mut driver = Driver::new(app, Size::new(width, height));
                let notice = driver.find("A long word").unwrap();
                for words in ["Your folders", "Projets", "Not in the copy", "Restore"] {
                    let other = driver.find(words).unwrap();
                    assert!(!notice.intersects(&other), "{words} at {width}, {first}");
                }
            }
        }
    });
}

#[test]
fn a_part_that_was_chosen_gives_way_to_the_whole() {
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let mut app = with_settings(&folder);
        let places = app.places.clone().unwrap();
        let mut settings = Settings::load(&places).unwrap();
        settings.folders = vec!["/home/ada/Bureau/travail".into(), "/home/ada/Photos".into()];
        settings.save(&places).unwrap();
        app.home.panel = Panel::Outside;
        let mut driver = Driver::new(app, Size::new(1160.0, 900.0));
        driver.click_on("Bureau");
        driver.click_on("Protect this place");
        let folders = saved(&driver).folders;
        assert_eq!(
            folders,
            [Path::new("/home/ada/Photos"), Path::new("/home/ada/Bureau")]
        );
    });
}

#[test]
fn the_hidden_folders_open_and_close_with_the_keyboard() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), DESIGN);
        tab_to(&mut driver, "Not in the copy");
        driver.key(Named::Enter);
        assert_eq!(driver.app.home.panel, Panel::Outside);
        tab_to(&mut driver, "Hidden");
        driver.key(Named::Enter);
        assert!(driver.find(".ssh").is_some());
        driver.key(Named::Backspace);
        assert!(driver.find(".ssh").is_none() && driver.find("Vidéos").is_some());
        driver.key(Named::Escape);
        assert_eq!(driver.app.home.panel, Panel::None);
    });
}

/// The saves of two games in every copy.
fn with_games() -> App {
    let mut history = crate::engine::history::History::default();
    for mut entry in sample::history().entries {
        if let Outcome::Copied(copy) = &mut entry.outcome {
            for (number, name) in [("400", "Portal"), ("620", "Portal 2")] {
                let mut saves = copy.folders[3].clone();
                saves.path = format!("/g/steamapps/compatdata/{number}/pfx/drive_c/users");
                saves.game = Some(name.into());
                copy.folders.push(saves);
            }
        }
        history.add(entry);
    }
    sample::app(sample::status(sample::settings(), history))
}

#[test]
fn the_games_are_one_card_that_opens() {
    with_globals(|| {
        let mut driver = Driver::new(with_games(), Size::new(2200.0, 700.0));
        driver.click_on("Game saves");
        assert_eq!(driver.app.home.ticks.len(), 2);
        assert!(driver.find("Restore 2 folders").is_some());
        driver.click_on("Game saves");
        driver.click_on("Game saves");
        assert!(driver.find("Portal 2").is_some(), "a double click opens it");
        driver.click_on("Portal 2");
        let users = "/g/steamapps/compatdata/620/pfx/drive_c/users";
        assert!(driver.app.home.ticks.paths().contains(&users.to_string()));
        driver.key(Named::ArrowLeft);
        assert!(
            driver.app.notice.is_none(),
            "it is there the day before too"
        );

        let inside = format!("{users}/steamuser");
        driver
            .app
            .home
            .set_listing(&inside, Listing::Ready(Vec::new()));
        driver.redraw();
        for folder in [Some(users), Some(steam::ALL), None] {
            driver.key(Named::Backspace);
            assert_eq!(driver.app.home.folder.as_deref(), folder);
        }
    });
}

#[test]
fn a_change_of_everything_leads_to_the_copy_before_it() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), DESIGN);
        driver.app.home.panel = Panel::Proof;
        driver.send(HomeMessage::See {
            destination: "games".into(),
            snapshot: "copy40".into(),
            folder: "/home/ada/Photos".into(),
        });
        assert_eq!(chosen(&driver), "2026-11-29");
        assert_eq!(driver.app.home.panel, Panel::None);
        assert_eq!(driver.app.home.folder.as_deref(), Some("/home/ada/Photos"));
        assert_eq!(driver.app.home.ticks.len(), 2, "nothing is taken back yet");
    });
}

/// Nobody mounts a disk on some desktops, and the pass does.
#[test]
fn a_disk_that_is_plugged_in_and_not_mounted_can_be_copied_to() {
    with_globals(|| {
        let stops = |standing| {
            let mut app = two_disks();
            app.around.here = Some(["games".to_string()].into());
            app.around.standing.insert("blue".into(), standing);
            app.home.panel = Panel::Proof;
            let mut driver = Driver::new(app, Size::new(1160.0, 1200.0));
            assert_eq!(
                driver.find("Mount").is_some(),
                standing == Standing::Plugged
            );
            driver.stops().0.len()
        };
        let away = stops(Standing::Away);
        assert_eq!(stops(Standing::Locked), away);
        assert_eq!(stops(Standing::Plugged), away + 4);
    });
}

/// A disk in a drawer: its buttons would do nothing, and say nothing.
#[test]
fn the_buttons_of_a_disk_that_is_away_are_off() {
    with_globals(|| {
        let stops = |here: &[&str]| {
            let mut app = two_disks();
            app.around.here = Some(here.iter().map(ToString::to_string).collect());
            app.home.panel = Panel::Proof;
            let mut driver = Driver::new(app, Size::new(1160.0, 1200.0));
            driver.stops().0.len()
        };
        let all = stops(&["games", "blue"]);
        assert_eq!(all - stops(&["games"]), 3);
        // Only one of the two has copies that could go.
        assert_eq!(all - stops(&[]), 7);
    });
}

/// The last copy is recent, so the banner stays green whatever happens to a
/// test the user asked for.
#[test]
fn a_task_that_could_not_run_answers_whoever_asked() {
    use crate::engine::history::Entry;
    with_globals(|| {
        let after = |failure: Option<Failure>, silent: bool| {
            let mut app = two_disks();
            let mut awaited =
                home::Awaited::new(vec!["blue".into()], Request::Do(Job::RestoreTest));
            awaited.silent = silent;
            app.home.awaited = Some(awaited);
            let mut history = sample::history();
            let now = jiff::Timestamp::now();
            history.entries.extend(failure.map(|failure| Entry {
                started: now,
                ..sample::entry("blue", Job::RestoreTest, now, Outcome::Failed(failure))
            }));
            let settings = app.settings().unwrap().clone();
            let read = Box::new(sample::status(settings, history));
            let mut driver = Driver::new(app, DESIGN);
            driver.send(Message::Read(Ok(read), Box::default()));
            (driver.app.home.awaited.is_some(), driver.app.notice)
        };
        let (waits, notice) = after(Some(Failure::KeyringLocked), false);
        let notice = notice.unwrap();
        assert!(!waits && notice.what.starts_with("Blue: "));
        assert_eq!(notice.todo.unwrap(), "Unlock it, then try again.");
        assert_eq!(notice.until, None);
        let stopped = after(Some(Failure::Stopped), false).1.unwrap();
        assert!(stopped.until.is_some(), "no news for whoever stopped it");

        assert_eq!(after(None, false), (true, None), "not written down yet");
        let nothing = after(None, true).1.unwrap();
        assert_eq!(nothing.what, "Nothing started.");
    });
}

/// It lies in a new folder, and the damaged one is still in its place.
#[test]
fn an_old_version_comes_back_with_what_to_do_next() {
    with_globals(|| {
        let mut driver = Driver::new(two_disks(), DESIGN);
        driver.send(HomeMessage::TakeBack {
            destination: "games".into(),
            snapshot: "copy40".into(),
            path: "/home/ada/Projets/LICENSE".into(),
        });
        // Without an engine the restore did not start.
        driver.app.home.rescue = rescue::Rescue::Counting(Default::default());
        let done = crate::engine::restore::Restored {
            folder: "/home/ada/back".into(),
            files: 1,
            bytes: 1,
        };
        driver.send(HomeMessage::Rescued(background::Event::Done(Ok(done))));
        let notice = driver.app.notice.unwrap();
        assert!(notice.what.contains("LICENSE") && notice.until.is_none());
        let folder = std::path::Path::new("/home/ada/Projets")
            .display()
            .to_string();
        assert!(cfg!(windows) || notice.todo.unwrap().contains(&folder));
    });
}

#[test]
fn the_sheet_is_asked_for_and_can_wait() {
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let mut old = sample::settings();
        old.destinations[0].practice = Default::default();
        old.save(&places).unwrap();
        let app = || {
            let mut app = sample::app(sample::status(old.clone(), sample::history()));
            app.places = Some(places.clone());
            app
        };
        let ask = "Do you still have the recovery sheet of Jeux?";
        let mut driver = Driver::new(app(), DESIGN);
        assert!(driver.find(ask).is_some());
        driver.click_on("Later");
        let saved = Settings::load(&places).unwrap();
        assert_eq!(saved.destinations[0].practice.delays, 1);

        // The disk is in a drawer: nothing could be opened with the password.
        let mut away = app();
        away.around.here = Some(HashSet::new());
        assert!(Driver::new(away, DESIGN).find(ask).is_none());

        old.save(&places).unwrap();
        let mut driver = Driver::new(app(), DESIGN);
        driver.click_on("Check it");
        assert_eq!(driver.app.home.panel, Panel::Practice);
        driver.key_with(Key::Character("7".into()), Modifiers::empty(), Some("7"));
        let typed = |driver: &Driver| driver.app.practice.as_ref().unwrap().typed.clone();
        assert_eq!(typed(&driver), "7", "the keyboard is in the field");
        ctrl(&mut driver, "v");
        assert_eq!(typed(&driver), "7", "a paste proves nothing");
        driver.send(PracticeMessage::Tried(Err(Failure::WrongPassword)));
        assert!(driver.find("Compare it with the sheet").is_some());
        driver.send(PracticeMessage::Tried(Ok(())));
        assert_eq!(driver.app.home.panel, Panel::None);
        let saved = Settings::load(&places).unwrap();
        assert!(saved.destinations[0].practice.passed.is_some());
    });
}

/// Another window, or a hand, may have written the file since it was read.
#[test]
fn a_change_keeps_what_the_file_has_learned_since() {
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        sample::settings().save(&places).unwrap();
        let mut app = of_the_design();
        app.places = Some(places.clone());

        let mut newer = sample::settings();
        newer.destinations.push(sample::destination(
            "blue",
            "Blue",
            "/mnt/blue",
            crate::engine::settings::DiskKind::Removable,
        ));
        newer.save(&places).unwrap();
        let _ = app.update(CopiesMessage::SkipCaches(false).into());

        let saved = Settings::load(&places).unwrap();
        assert_eq!(saved.destinations.len(), 2);
        assert!(!saved.skip_caches);
    });
}

/// The answer to a click must be in sight: next to the button, whatever the
/// size of the question on its left.
#[test]
fn the_setup_answers_next_to_its_button() {
    use setup::{Setup, SetupMessage, Step};
    with_globals(|| {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let file = root.join("file");
        std::fs::write(&file, "x").unwrap();
        let mut app = of_the_design();
        let mut setup = Setup::new(Settings::default());
        setup.restic = Some(Ok(()));
        setup.step = Step::Disk;
        app.page = Page::Setup(Box::new(setup));
        let mut driver = Driver::new(app, DESIGN);
        let seen = |driver: &mut Driver, words: &str| {
            let bounds = driver.find(words).unwrap_or_else(|| panic!("no {words:?}"));
            assert!(
                bounds.y + bounds.height < DESIGN.height,
                "{words}: {bounds:?}"
            );
        };

        driver.send(SetupMessage::DiskPicked(Some(root.clone())));
        driver.send(SetupMessage::DiskPicked(Some(file)));
        seen(&mut driver, "This is not a folder.");
        driver.send(SetupMessage::DiskPicked(Some(root)));
        assert!(driver.find("This is not a folder.").is_none());
        driver.send(SetupMessage::Repository(Err(Failure::ReadOnly)));
        seen(&mut driver, "The disk cannot be written to.");
        // The command is on the screen, and not only in the clipboard.
        driver.send(SetupMessage::Repository(Err(Failure::NotAllowed {
            folder: "/mnt/disk".into(),
        })));
        seen(&mut driver, "You are not allowed to write to this disk.");
        #[cfg(unix)]
        seen(&mut driver, "sudo mkdir -p /mnt/disk && sudo chown -R");
        let Page::Setup(setup) = &mut driver.app.page else {
            unreachable!()
        };
        setup.working = Some(Default::default());
        seen(&mut driver, "Preparing the copies");
    });
}

/// Windows, macOS and a Linux without systemd: the setup must not promise it. Nor that
/// copies on the disk of the files survive it.
#[test]
fn the_setup_promises_no_copies_on_their_own_where_nothing_starts_them() {
    use crate::engine::schedule::TimerState;
    use crate::engine::settings::DiskKind;
    use crate::engine::setup::Spot;
    with_globals(|| {
        let place = |same_disk| setup::Place {
            spot: Spot {
                address: "/mnt/Jeux/Providence".into(),
                existing: false,
                disk: DiskKind::AlwaysPlugged,
                same_disk,
                space: None,
            },
            name: "Jeux".into(),
            disk: DiskKind::AlwaysPlugged,
            password: String::new(),
        };
        let promises = |timer: TimerState, same_disk| {
            let mut app = of_the_design();
            app.status = app.status.map(|status| {
                status.map(|mut status| {
                    status.timer = timer;
                    status
                })
            });
            let mut setup = setup::Setup::new(Settings::default());
            setup.restic = Some(Ok(()));
            setup.step = setup::Step::Disk;
            setup.place = Some(place(same_disk));
            app.page = Page::Setup(Box::new(setup));
            let mut driver = Driver::new(app, DESIGN);
            [
                "Three steps, then the copies are made without you",
                "A copy every day. It protects from a disk that fails",
            ]
            .map(|words| driver.find(words).is_some())
        };
        assert_eq!(promises(TimerState::Active, false), [true, true]);
        assert_eq!(promises(TimerState::Unsupported, false), [false, false]);
        // A disk that fails takes these copies with it.
        assert_eq!(promises(TimerState::Active, true), [true, false]);
    });
}

/// Pasting the password would confirm a sheet nobody wrote down.
#[test]
fn the_password_of_the_sheet_is_typed_and_not_pasted() {
    use setup::{Setup, Step};
    with_globals(|| {
        let mut app = of_the_design();
        let mut setup = Setup::new(Settings::default());
        setup.restic = Some(Ok(()));
        setup.step = Step::Sheet;
        app.page = Page::Setup(Box::new(setup));
        app.sheet = Some(sample::sheet());
        let mut driver = Driver::new(app, DESIGN);
        let typed = |driver: &Driver| driver.app.sheet.as_ref().unwrap().typed.clone();
        let field = driver.find("Now type the password").unwrap();

        driver.click(Point::new(field.x + 20.0, field.y + field.height + 20.0));
        driver.key_with(Key::Character("7".into()), Modifiers::empty(), Some("7"));
        assert_eq!(typed(&driver), "7");
        ctrl(&mut driver, "v");
        assert_eq!(typed(&driver), "7");
        assert!(driver.find("Type it instead of pasting it").is_some());
        driver.key_with(Key::Character("k".into()), Modifiers::empty(), Some("k"));
        assert_eq!(typed(&driver), "7k");
        assert!(driver.find("Type it instead of pasting it").is_none());
    });
}

/// A disk plugged in for ten minutes must not wait for the next hour.
#[test]
fn a_disk_that_appears_is_copied_to_once_a_day() {
    with_globals(|| {
        let here = |ids: &[&str]| Around {
            here: Some(ids.iter().map(ToString::to_string).collect()),
            ..Around::default()
        };
        let mut app = of_the_design();
        let id = app.status().unwrap().destinations[0].destination.id.clone();
        app.around = here(&[&id]);
        let tomorrow = app.now.saturating_add(jiff::Span::new().days(1));

        assert!(app.arrived(&here(&[])).is_empty(), "copied today already");
        app.now = tomorrow;
        assert_eq!(app.arrived(&here(&[])), [id.as_str()]);
        assert!(app.arrived(&here(&[&id])).is_empty(), "it was there before");
        assert!(app.arrived(&Around::default()).is_empty(), "first reading");
        app.around = here(&[]);
        assert!(app.arrived(&here(&[&id])).is_empty(), "it went away");
    });
}

#[test]
fn a_ticked_folder_out_of_sight_is_counted() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), Size::new(520.0, 690.0));
        assert!(driver.find("3 more folders, 1 ticked").is_some());
    });
}

#[test]
fn only_whole_rows_of_folders_are_shown() {
    with_globals(|| {
        let mut app = of_the_design();
        sample::open_folder(&mut app);
        let mut driver = Driver::new(app, DESIGN);
        // Eight things, five to a row.
        assert!(driver.find("3 more").is_some());
        driver.click_on("3 more");
        assert!(driver.app.home.at_end);
        assert!(driver.find("3 more").is_none());

        driver.resize(Size::new(1160.0, 700.0));
        assert!(driver.find("3 more").is_none(), "both rows fit");
    });
}

#[test]
fn a_confirmation_leaves_and_an_error_stays() {
    with_globals(|| {
        let mut app = of_the_design();
        let mut notice = Notice::information("done");
        notice.until = Some(Instant::now());
        app.notice = Some(notice);
        let _ = app.update(Message::Look);
        assert_eq!(app.notice, None);
        app.notice = Some(Notice::failure(&Failure::DiskFull));
        let _ = app.update(Message::Look);
        assert!(app.notice.is_some());
    });
}

#[test]
fn a_date_without_the_open_folder_says_so() {
    with_globals(|| {
        let mut app = of_the_design();
        app.home
            .set_listing("/home/ada/Projets/new", Listing::Ready(Vec::new()));
        let mut driver = Driver::new(app, DESIGN);
        assert!(driver.find("Nothing here on this date.").is_some());
        assert_eq!(driver.app.home.past.date(), Some(date("2026-12-12")));
    });
}

#[test]
fn closing_the_window_stops_a_restore_first() {
    with_globals(|| {
        let mut app = of_the_design();
        let cancel = crate::engine::restic::Cancel::default();
        app.home.rescue = rescue::Rescue::Counting(cancel.clone());
        let mut driver = Driver::new(app, DESIGN);

        // As behind a fast mouse, see below.
        let mut events = thousands_of_moves();
        events.push(Event::Window(window::Event::CloseRequested));
        driver.events(&events);
        assert!(cancel.is_stopped());
        assert!(driver.app.home.is_rescuing(), "it waits for the cleaning");
    });
}

/// The button of a restore fills from the left, up to its round end.
#[test]
fn the_button_of_a_restore_is_full_at_the_end() {
    with_globals(|| {
        let filled = |part: f32| {
            let mut app = of_the_design();
            let amount = Amount {
                part,
                ..Amount::default()
            };
            app.home.rescue = rescue::Rescue::Running(amount, Default::default());
            let mut driver = Driver::new(app, DESIGN);
            let words = driver.find("Stop").unwrap().center();
            let (size, pixels) = driver.picture(1.0);
            // Above "Stop", near the four corners of the button.
            let corners = [(-95.0, -58.0), (-95.0, -22.0), (95.0, -58.0), (95.0, -22.0)];
            corners.map(|(x, y)| {
                let at = words + iced::Vector::new(x, y);
                let start = (at.y as u32 * size.width + at.x as u32) as usize * 4;
                <[u8; 4]>::try_from(&pixels[start..start + 4]).unwrap()
            })
        };
        let [full, empty] = [filled(1.0)[0], filled(0.1)[2]];
        assert_ne!(full, empty);
        assert_eq!(filled(0.5), [full, full, empty, empty]);
        assert_eq!(filled(0.97), [full; 4]);
        assert_eq!(filled(1.0), [full; 4]);
    });
}

/// What a fast mouse, which moves a thousand times a second, sends during three seconds
/// without an answer.
fn thousands_of_moves() -> Vec<Event> {
    let moved = |step: u16| {
        let position = Point::new(f32::from(step % 600), 300.0);
        Event::Mouse(mouse::Event::CursorMoved { position })
    };
    (0..3000).map(moved).collect()
}

/// All of it comes at once then. The key behind it was lost.
#[test]
fn a_key_behind_thousands_of_moves_is_heard() {
    with_globals(|| {
        let mut driver = Driver::new(of_the_design(), DESIGN);
        let mut events = thousands_of_moves();
        events.push(key_pressed(
            Key::Named(Named::Home),
            Modifiers::empty(),
            None,
        ));
        driver.events(&events);
        assert_eq!(chosen(&driver), "2026-10-20", "the first copy");
    });
}

fn type_letter(driver: &mut Driver, letter: &str) {
    let key = Key::Character(letter.into());
    driver.key_with(key, Modifiers::empty(), Some(letter));
}

#[test]
fn a_letter_begins_a_search_and_escape_ends_it() {
    with_globals(|| {
        let mut app = of_the_design();
        app.home.ticks.clear();
        let mut driver = Driver::new(app, DESIGN);
        let text = |driver: &Driver| driver.app.home.search.as_ref().map(|one| one.text.clone());
        type_letter(&mut driver, "h");
        type_letter(&mut driver, "é");
        assert_eq!(
            text(&driver).as_deref(),
            Some("hé"),
            "the field has the focus"
        );
        driver.key(Named::Escape);
        assert_eq!(text(&driver), None, "at once, and not after a second one");

        // With one file chosen, H is about its versions.
        let mut app = sample::searched("rapport");
        app.home.past.choose_last();
        let mut driver = Driver::new(app, DESIGN);
        driver.key(Named::ArrowDown);
        driver.key(Named::Space);
        assert_eq!(chosen(&driver), "2026-12-11", "the last day it existed");
        assert_eq!(
            driver.app.ticked_file().as_deref(),
            Some("/home/ada/Documents/rapport final.odt")
        );
        let lit = driver.app.lit_days().unwrap();
        assert_eq!(lit.iter().filter(|day| **day).count(), 33);
        // On a day without it, it cannot be taken back.
        driver.key(Named::End);
        assert!(driver.app.home.ticks.is_empty());
        driver.key(Named::Home);
        driver.click_on("rapport.odt");
        assert_eq!(chosen(&driver), "2026-10-20", "it existed on this day");

        ctrl(&mut driver, ",");
        type_letter(&mut driver, "x");
        assert_eq!(
            text(&driver).as_deref(),
            Some("rapport"),
            "Preferences are in front"
        );
    });
}

#[test]
fn what_a_day_changed_filters_the_folders() {
    with_globals(|| {
        let mut app = of_the_design();
        app.home.ticks.clear();
        sample::know_the_day(&mut app);
        app.home.day.is_open = false;
        let mut driver = Driver::new(app, DESIGN);
        assert!(driver.find("2 removed").is_none());
        // The bar of the day itself, then the line under it.
        driver.click(Point::new(938.0, 470.0));
        driver.send(Message::Day(DayMessage::Ask));
        driver.click_on("7 files added");
        assert!(driver.find("Added on 12 December").is_some());
        assert!(driver.find("Musique").is_none(), "nothing was added there");
        driver.click_on("Projets");
        driver.click_on("Projets");
        let large = driver.find("vm.qcow2").unwrap();
        assert!(
            large.x < driver.find("site").unwrap().x,
            "the largest first"
        );
        driver.click_on("vm.qcow2");
        assert!(driver.find("Leave out from now on").is_some());

        // What went is in the copy of the day before.
        driver.click_on("2 removed");
        assert!(driver.app.home.ticks.is_empty());
        let source = driver.app.source().unwrap();
        assert_eq!(
            (source.0.as_str(), source.1),
            ("copy52", date("2026-12-11"))
        );
        driver.key(Named::Escape);
        assert!(driver.find("Musique").is_some());
        assert!(driver.find("2 removed").is_some());
        // A day can be kept in a window of any width.
        assert!(driver.find("Keep for ever").is_some());
        for width in [520.0, 700.0] {
            driver.resize(Size::new(width, 900.0));
            assert!(driver.find("Keep").is_some(), "{width}");
        }
        driver.resize(DESIGN);
        driver.key(Named::Escape);
        assert!(driver.find("2 removed").is_none());
    });
}

#[test]
fn the_question_is_answered_with_the_keyboard() {
    with_globals(|| {
        use crate::engine::put_back::{Choice, can_replace};
        let mut app = of_the_design();
        app.home.rescue = rescue::Rescue::Asking(Box::new(sample::question(3)));
        let mut driver = Driver::new(app, DESIGN);
        let choices = |driver: &Driver| match &driver.app.home.rescue {
            rescue::Rescue::Asking(prepared) => prepared
                .conflicts
                .iter()
                .map(|one| one.choice)
                .collect::<Vec<_>>(),
            other => panic!("the question is over: {other:?}"),
        };
        assert_eq!(
            choices(&driver),
            [Choice::KeepBoth; 3],
            "the careful answer"
        );
        // Nothing is replaced on a system whose bin Providence does not know.
        let (word, choice) = if can_replace() {
            ("Replace", Choice::Replace)
        } else {
            ("Skip", Choice::Skip)
        };
        tab_to(&mut driver, word);
        driver.key(Named::Space);
        assert_eq!(choices(&driver), [choice; 3]);
        driver.send(PutBackMessage::Choose(1, Choice::KeepBoth));
        assert_eq!(choices(&driver), [choice, Choice::KeepBoth, choice]);
        driver.key(Named::ArrowLeft);
        assert_eq!(
            chosen(&driver),
            "2026-12-12",
            "the date waits for the answer"
        );
    });
}

/// Files that were put back must not go because of a key that was meant for something
/// else, days later.
#[test]
fn only_what_is_on_the_screen_is_undone_by_a_key() {
    use crate::engine::put_back::{Last, Summary};
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let app = |search: bool, placed: bool| {
            let mut app = if search {
                sample::searched("rapport")
            } else {
                of_the_design()
            };
            app.places = Some(Places::inside(folder.path().into()));
            app.home.ticks.clear();
            app.home.undo = Some(Last {
                files: 13,
                at: "2026-12-03T10:00:00Z".parse().ok(),
            });
            if placed {
                app.home.rescue = rescue::Rescue::Placed(Summary::default());
            }
            Driver::new(app, DESIGN)
        };
        let is_undone = |driver: &Driver| driver.app.home.undo.is_none();

        let mut later = app(false, false);
        ctrl(&mut later, "z");
        assert!(!is_undone(&later), "days later");
        let mut searching = app(true, true);
        ctrl(&mut searching, "z");
        assert!(
            !is_undone(&searching),
            "it is about the word that was typed"
        );
        let mut elsewhere = app(false, true);
        ctrl(&mut elsewhere, ",");
        ctrl(&mut elsewhere, "z");
        assert!(!is_undone(&elsewhere), "Preferences are in front");
        let mut now = app(false, true);
        ctrl(&mut now, "z");
        assert!(is_undone(&now));

        later.click_on("Undo the last files put back");
        assert!(later.find("Take 13 files away").is_some());
        assert!(later.find("What was put back on 3 December").is_some());
        assert!(!is_undone(&later), "not without an answer");
        ctrl(&mut later, "z");
        later.key(Named::Escape);
        assert!(!is_undone(&later) && later.find("Take 13").is_none());
        later.click_on("Undo the last files put back");
        later.click_on("Take 13 files away");
        assert!(is_undone(&later));
    });
}

#[test]
fn a_folder_of_a_day_stands_for_the_files_it_shows() {
    with_globals(|| {
        let mut app = of_the_design();
        app.home.ticks.clear();
        sample::know_the_day(&mut app);
        let mut driver = Driver::new(app, DESIGN);
        driver.click_on("7 files added");
        driver.click_on("Projets");
        assert!(driver.find("Restore 4 files").is_some());
        driver.send(HomeMessage::GoTo(Some("/home/ada/Projets".into())));
        driver.click_on("site");
        // Unticked in a ticked folder: its neighbours stay.
        let wanted = |driver: &Driver| {
            let paths = driver.app.wanted().into_iter();
            let name = |path: String| path.trim_start_matches("/home/ada/Projets/").to_string();
            paths.map(name).collect::<Vec<_>>()
        };
        assert_eq!(wanted(&driver), ["notes de réunion.md", "vm.qcow2"]);
        driver.click_on("vm.qcow2");
        driver.click_on("notes de réunion.md");
        driver.click_on("site");
        assert_eq!(wanted(&driver), ["site/index.html", "site/public/film.mp4"]);
        assert!(driver.find("Restore 2 files").is_some());
    });
}

#[test]
fn a_word_keeps_its_first_letter() {
    with_globals(|| {
        let text = |driver: &Driver| driver.app.home.search.as_ref().map(|one| one.text.clone());
        let mut app = of_the_design();
        sample::open_folder(&mut app);
        app.home.ticks.clear();
        let mut driver = Driver::new(app, DESIGN);
        driver.click_on("LICENSE");
        for letter in ["h", "t", "m", "l"] {
            type_letter(&mut driver, letter);
        }
        assert_eq!(text(&driver).as_deref(), Some("html"));

        // A word after a result is a new one, and not the end of the last one.
        let mut driver = Driver::new(sample::searched("rapport"), DESIGN);
        driver.click_on("rapport.odt");
        assert!(driver.find("/home/ada/Documents/rapport.odt").is_some());
        type_letter(&mut driver, "b");
        assert_eq!(text(&driver).as_deref(), Some("b"));
        type_letter(&mut driver, "u");
        assert_eq!(text(&driver).as_deref(), Some("bu"));
    });
}

/// From an empty computer to files taken back, with the real restic.
#[cfg(target_os = "linux")]
mod with_restic {
    use super::*;
    use crate::engine::run::{self, Pass, Session};
    use crate::engine::settings::DiskKind;
    use setup::Step;
    use std::fs;

    fn step(driver: &Driver) -> Step {
        match &driver.app.page {
            Page::Setup(setup) => setup.step,
            Page::Home => panic!("the setup is over"),
        }
    }

    #[test]
    fn three_questions_lead_to_files_that_come_back() {
        crate::engine::keyring::in_memory();
        with_globals(|| {
            let root = tempfile::tempdir().unwrap();
            let root = root.path().canonicalize().unwrap();
            let files = root.join("Letters");
            fs::create_dir_all(files.join("2026")).unwrap();
            fs::write(files.join("2026/dear.txt"), "dear reader").unwrap();
            fs::write(files.join("list.txt"), "bread").unwrap();
            fs::create_dir(root.join("disk")).unwrap();
            let places = Places::inside(root.join("providence"));
            let app = App {
                places: Some(places.clone()),
                ..App::default()
            };
            let mut driver = Driver::new(app, DESIGN);

            // The first reading finds nothing, and asks the first question.
            driver.send(Message::Minute);
            assert_eq!(step(&driver), Step::Folders);
            driver.send(SetupMessage::FolderPicked(Some(files.clone())));
            driver.send(SetupMessage::FolderPicked(Some(files.join("2026"))));
            assert!(
                driver.find("This folder is already in the list").is_some(),
                "a folder inside another one is refused"
            );
            assert!(driver.find("2 files").is_some());
            driver.click_on("Continue");

            assert_eq!(step(&driver), Step::Disk);
            driver.send(SetupMessage::DiskPicked(Some(root.join("disk"))));
            driver.send(SetupMessage::Name("Blue".into()));
            driver.send(SetupMessage::Disk(DiskKind::Removable));
            driver.click_on("Continue");

            assert_eq!(step(&driver), Step::Sheet);
            let sheet = driver.app.sheet.as_ref().and_then(SheetView::ready);
            let password = sheet.unwrap().password.reveal().to_string();
            assert!(driver.find(&password).is_none(), "hidden until asked for");
            driver.click_on("Show the password");
            assert!(driver.find(&password).is_some());
            driver.send(SetupMessage::Finish);
            assert_eq!(step(&driver), Step::Sheet, "the sheet comes first");
            let settings = Settings::load(&places).unwrap();
            assert!(!settings.is_ready());

            // "Start the first copy" would start this very program. The pass
            // runs here instead, on what the button saves.
            let mut settings = settings;
            settings.destinations[0].sheet_confirmed = true;
            settings.save(&places).unwrap();
            let session = Session {
                notify: &|_| Ok(()),
                is_playing: &|| false,
            };
            assert_eq!(run::run(&places, session).unwrap(), Pass::Fine);
            driver.app.page = Page::Home;
            driver.app.sheet = None;
            driver.send(Message::Again);

            assert!(driver.find("Your files are safe").is_some());
            assert!(driver.find("2 files").is_some());
            driver.click_on("Letters");
            driver.click_on("Letters");
            assert!(driver.find("list.txt").is_some());
            driver.click_on("list.txt");
            driver.send(HomeMessage::Into(Some(root.clone())));
            driver.click_on("Restore 1 file");
            assert!(driver.find("1 file back and read again").is_some());
            let rescue::Rescue::Done(done) = &driver.app.home.rescue else {
                panic!("the restore did not finish");
            };
            let back = fs::read_to_string(done.folder.join("list.txt")).unwrap();
            assert_eq!(back, "bread");

            // Another computer, where the same folder does not exist. The disk
            // and the password are enough.
            let new = App {
                places: Some(Places::inside(root.join("another computer"))),
                ..App::default()
            };
            fs::rename(&files, root.join("moved")).unwrap();
            let mut other = Driver::new(new, Size::new(1160.0, 700.0));
            other.send(Message::Minute);
            // A folder chosen first must not hide the list of the old computer.
            let ticked = root.join("Here");
            fs::create_dir(&ticked).unwrap();
            fs::write(ticked.join("new.txt"), "new").unwrap();
            other.send(SetupMessage::FolderPicked(Some(ticked.clone())));
            other.click_on("I already have a copy");
            assert_eq!(step(&other), Step::Disk);
            other.send(SetupMessage::DiskPicked(Some(root.join("moved"))));
            assert!(other.find("There is no copy made by Providence").is_some());
            other.send(SetupMessage::DiskPicked(Some(root.join("disk"))));
            other.send(SetupMessage::Password("not this one".into()));
            other.click_on("Continue");
            assert_eq!(step(&other), Step::Disk);
            let saved = Settings::load(other.app.places.as_ref().unwrap()).unwrap();
            assert!(saved.destinations.is_empty(), "nothing is half done");
            other.send(SetupMessage::Password(password.replace('-', " ")));
            other.click_on("Continue");
            assert_eq!(step(&other), Step::Folders);
            assert!(other.find("This is what these copies protected").is_some());
            assert!(other.find("Letters").is_some() && other.find("not here").is_some());
            let Page::Setup(setup) = &other.app.page else {
                panic!("the setup is over");
            };
            assert_eq!(setup.draft.folders, [files.clone(), ticked.clone()]);
            other.send(SetupMessage::Toggle(ticked));
            other.click_on("Continue");
            assert_eq!(step(&other), Step::Sheet);
            assert!(other.find("That is the one").is_some());
            assert!(other.find("See my copies").is_some());
            // Without a timer to touch, this starts no program.
            other.click_on("See my copies");
            other.send(Message::Again);
            assert_eq!(other.app.home.asked, None);
            assert_eq!(other.app.home.past.copy().map(|copy| copy.here), Some(true));
            assert!(other.find("Letters").is_some());
            fs::rename(root.join("moved"), &files).unwrap();

            // The disk goes away: what is known stays, and nothing is claimed.
            fs::rename(root.join("disk"), root.join("gone")).unwrap();
            driver.send(HomeMessage::Open(
                files.join("2026").to_string_lossy().into_owned(),
            ));
            assert!(driver.find("The disk is not there").is_some());
        });
    }

    /// A disk that is set up, and the folder it receives.
    fn set_up(root: &std::path::Path) -> (Places, PathBuf) {
        use crate::engine::restic::Cancel;
        use crate::engine::setup;
        let places = Places::inside(root.join("providence"));
        let files = root.join("Letters");
        fs::create_dir(root.join("disk")).unwrap();
        let mut settings = Settings {
            folders: vec![files.clone()],
            ..Settings::default()
        };
        let disk = DiskKind::AlwaysPlugged;
        let mut one = setup::destination("Blue".into(), root.join("disk/copies"), disk).unwrap();
        let number = setup::create_repository(&places, &settings, &one, &Cancel::default());
        one.repository = Some(number.unwrap());
        one.sheet_confirmed = true;
        settings.destinations.push(one);
        settings.save(&places).unwrap();
        (places, files)
    }

    fn copy(places: &Places) {
        use crate::engine::request;
        let settings = Settings::load(places).unwrap();
        let id = &settings.destinations[0].id;
        request::ask(places, id, Request::Do(Job::Copy)).unwrap();
        let session = Session {
            notify: &|_| Ok(()),
            is_playing: &|| false,
        };
        run::run(places, session).unwrap();
    }

    /// The button was drawn from an older look at the disk.
    #[test]
    fn a_copy_that_has_just_disappeared_is_the_first_question() {
        crate::engine::keyring::in_memory();
        with_globals(|| {
            let root = tempfile::tempdir().unwrap();
            let root = root.path().canonicalize().unwrap();
            let (places, files) = set_up(&root);
            fs::create_dir(&files).unwrap();
            for number in 0..3 {
                fs::write(files.join("dear.txt"), format!("{number}")).unwrap();
                copy(&places);
            }
            let id = Settings::load(&places).unwrap().destinations[0].id.clone();
            let app = App {
                places: Some(places.clone()),
                ..App::default()
            };
            let mut driver = Driver::new(app, Size::new(1160.0, 760.0));
            driver.send(Message::Minute);
            assert_eq!(driver.app.obstacle(&id), None);

            let history = driver.app.status().unwrap().history.clone();
            let Outcome::Copied(second) = &history.entries.iter().rev().nth(1).unwrap().outcome
            else {
                panic!("{history:?}");
            };
            let lost = root.join("disk/copies/snapshots").join(&second.snapshot);
            fs::remove_file(lost).unwrap();
            driver.send(CleaningMessage::Look(id.clone()));
            assert!(driver.app.home.cleaning.is_none());
            assert!(driver.find("Copies have disappeared.").is_some());
            let look = Presence::load(&places, &id).unwrap();
            assert_eq!(look.gone.len(), 1);
            // The question is on the page.
            driver.send(HomeMessage::Panel(Panel::Proof));
            assert!(driver.find("That was on purpose").is_some());
        });
    }

    #[test]
    fn the_timeline_answers_and_files_go_back_in_place() {
        crate::engine::keyring::in_memory();
        with_globals(|| {
            let root = tempfile::tempdir().unwrap();
            let root = root.path().canonicalize().unwrap();
            let files = root.join("Letters");
            fs::create_dir_all(files.join("old")).unwrap();
            let write = |name: &str, text: &str| fs::write(files.join(name), text).unwrap();
            let read = |name: &str| fs::read_to_string(files.join(name)).unwrap();
            write("dear.txt", "dear reader\nfirst line\n");
            write("old/lost.txt", "do not lose me");
            write("old/kept.txt", "kept");
            fs::create_dir(files.join("new")).unwrap();
            write("new/first.txt", "1");
            let (places, _) = set_up(&root);
            copy(&places);
            write("dear.txt", "dear reader\nsecond line, longer\n");
            fs::remove_file(files.join("old/lost.txt")).unwrap();
            write("film.mkv", &"x".repeat(5000));
            write("new/second.txt", "2");
            copy(&places);
            write("dear.txt", "today");
            write("old/kept.txt", "worked on today");

            let app = App {
                places: Some(places.clone()),
                ..App::default()
            };
            let mut driver = Driver::new(app, Size::new(1160.0, 760.0));
            driver.send(Message::Minute);

            // What the last copy changed.
            driver.send(DayMessage::Ask);
            assert!(driver.find("2 files added").is_some());
            driver.click_on("1 removed");
            driver.click_on("Letters");
            driver.click_on("Letters");
            // The folder stands for the one file its card shows: no question about the
            // other one, which is not the same today.
            driver.click_on("old");
            driver.click_on("in its place");
            driver.click_on("Restore 1 file");
            assert!(driver.find("1 file back in its place").is_some());
            assert_eq!(read("old/lost.txt"), "do not lose me");
            assert_eq!(read("old/kept.txt"), "worked on today");
            ctrl(&mut driver, "z");
            assert!(!files.join("old/lost.txt").exists());
            assert!(driver.find("1 file is as it was before").is_some());
            let bin = places.bin().join("files");
            let lost = fs::read_to_string(bin.join("lost.txt")).unwrap();
            assert_eq!(lost, "do not lose me", "the copies may be gone by now");

            // A whole folder is another matter than the file of this day.
            let rules = || Settings::load(&places).unwrap().exclusions;
            driver.click_on("2 files added");
            driver.click_on("Letters");
            driver.click_on("Letters");
            driver.click_on("new");
            driver.click_on("Leave out from now on");
            assert!(driver.find("The whole folder new (2 files)").is_some());
            assert!(rules().is_empty(), "not without an answer");
            driver.click_on("Stop copying");
            assert!(rules()[0].covers(&files.join("new")));
            driver.click_on("Undo");
            assert!(rules().is_empty());

            // The large film leaves the copies to come.
            driver.click_on("film.mkv");
            driver.click_on("Leave out from now on");
            assert!(rules()[0].covers(&files.join("film.mkv")));
            driver.send(DayMessage::Close);

            // The search finds the lost file, and its versions follow.
            for letter in ["l", "o", "s", "t"] {
                type_letter(&mut driver, letter);
            }
            driver.click_on("lost.txt");
            assert!(driver.app.chosen_result().is_some_and(|hit| hit.is_gone));
            driver.send(TraceMessage::Open);
            assert!(driver.find("lost.txt, 1 version").is_some());
            assert!(driver.find("do not lose me").is_some());
            driver.key(Named::Escape);
            driver.key(Named::Escape);
            assert!(driver.app.home.search.is_none(), "{:?}", driver.app.notice);

            // providence show, from another program.
            driver.app.to_show = Some(files.join("dear.txt"));
            let shown = driver.app.show_file();
            driver.carry_out(shown);
            assert!(driver.find("dear.txt, 2 versions").is_some());
            assert!(driver.find("second line, longer").is_some());
            driver.key(Named::ArrowLeft);
            assert!(driver.find("first line").is_some());
            let bars = &driver.app.home.past.bars;
            assert_eq!(bars.iter().filter(|day| day.height.is_some()).count(), 1);

            // Its first version, while the file of today is another one.
            driver.click_on("Restore 1 file");
            assert!(driver.find("1 file is not the same today").is_some());
            assert_eq!(read("dear.txt"), "today", "nothing before the answer");
            driver.click_on("Compare");
            assert!(driver.find("first line").is_some());
            assert!(driver.find("today").is_some());
            driver.key(Named::Escape);
            assert!(driver.find("1 file is not the same today").is_some());
            driver.click_on("Replace");
            driver.click_on("Continue");
            assert_eq!(read("dear.txt"), "dear reader\nfirst line\n");
            let bin = places.bin().join("files/dear.txt");
            assert_eq!(fs::read_to_string(&bin).unwrap(), "today");
            driver.click_on("Undo");
            assert_eq!(read("dear.txt"), "today");
            let notes = fs::read_dir(places.bin().join("info")).unwrap();
            assert_eq!(notes.count(), 2, "lost.txt, and the old dear.txt");

            // Giving up leaves no trace.
            driver.send(TraceMessage::Close);
            driver.send(HomeMessage::GoTo(None));
            driver.click_on("Letters");
            driver.click_on("Restore 1 folder");
            driver.click_on("Put nothing back");
            assert!(driver.find("Nothing was put back").is_some());
            assert!(fs::read_dir(&root).unwrap().all(|one| {
                let name = one.unwrap().file_name();
                !name.to_string_lossy().starts_with(".providence")
            }));

            // A file no copy has, with the reason.
            driver.app.to_show = Some(files.join("film.mkv.part"));
            let shown = driver.app.show_file();
            driver.carry_out(shown);
            let notice = driver.app.notice.as_ref().unwrap();
            assert_eq!(notice.what, "No copy has film.mkv.part");
            assert!(
                notice
                    .todo
                    .as_ref()
                    .is_some_and(|why| why.contains("newer"))
            );

            // A folder that is gone, and that two of the copies have.
            fs::remove_dir_all(files.join("old")).unwrap();
            copy(&places);
            driver.key(Named::F5);
            driver.app.to_show = Some(files.join("old"));
            let shown = driver.app.show_file();
            driver.carry_out(shown);
            assert!(driver.find("kept.txt").is_some(), "{:?}", driver.app.notice);
            assert!(
                driver.find("lost.txt").is_none(),
                "the last copy that has it"
            );

            // The list of names is a copy behind. The last one may have what is looked for.
            let status = driver.app.status.as_mut().unwrap().as_mut().unwrap();
            let one = &mut status.destinations[0];
            let next = Timestamp::now() + jiff::SignedDuration::from_hours(1);
            one.last_copy.as_mut().unwrap().0 = next;
            let name = one.destination.name.clone();
            driver.send(HomeMessage::GoTo(None));
            type_letter(&mut driver, "zzz");
            assert!(driver.find("In the copies listed so far").is_some());
            let listed = format!("{name}: listed up to the copy of");
            assert!(driver.find(&listed).is_some());
            assert!(driver.find("Complete the list").is_some());
            driver.send(SearchMessage::Typed("dear".into()));
            assert!(driver.find("1 name found, up to the copy of").is_some());
            driver.send(SearchMessage::Close);

            // Without the search, no list stays on the disk.
            assert!(places.catalogues().exists());
            driver.send(CopiesMessage::Search(false));
            assert!(!places.catalogues().exists());
            type_letter(&mut driver, "a");
            assert!(driver.find("The search is switched off").is_some());
        });
    }
}

/// The days that would go are hollow, a click on one keeps it, and nothing is written
/// down before the button is pressed.
#[test]
fn old_copies_go_only_with_a_yes_and_a_click_keeps_a_day() {
    use super::cleaning::Room;
    use crate::engine::cleaning::Agreed;
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let mut app = sample::old_copies(Room::Known(41_000_000_000));
        app.settings().unwrap().save(&places).unwrap();
        let history = app.status().unwrap().history.clone();
        history.save(&places).unwrap();
        app.places = Some(places.clone());
        let mut driver = Driver::new(app, DESIGN);
        let going = |driver: &Driver| driver.app.home.cleaning.as_ref().unwrap().going.len();
        let hollow = |driver: &Driver| {
            let days = driver.app.hollow_days();
            days.into_iter().filter(|is| *is).count()
        };
        let all = going(&driver);
        assert_eq!(hollow(&driver), all);
        assert!(driver.find(&format!("Remove {all} copies")).is_some());

        // A full bar is only looked at.
        driver.click(Point::new(150.0, 460.0));
        assert_eq!(going(&driver), all);
        // Passing over many bars keeps none of them.
        driver.point_at(Point::new(65.0, 470.0));
        driver.press(true);
        for x in [100.0, 150.0, 200.0] {
            driver.point_at(Point::new(x, 470.0));
        }
        driver.press(false);
        assert_eq!(going(&driver), all);
        assert!(Settings::load(&places).unwrap().kept_days.is_empty());
        // From here on the window reads the clock of this computer.
        driver.click(Point::new(65.0, 470.0));
        assert_eq!(going(&driver), all - 1);
        assert_eq!(Settings::load(&places).unwrap().kept_days.len(), 1);
        let marked = |driver: &Driver| driver.app.kept_days().iter().position(|is| *is);
        let bar = marked(&driver).unwrap();
        // The same day again: it may go after all.
        driver.send(CleaningMessage::Press(bar));
        assert_eq!((going(&driver), marked(&driver)), (all, None));

        // Letters start no search here, and the room must be known first.
        driver.key_with(Key::Character("a".into()), Modifiers::empty(), Some("a"));
        assert!(driver.app.home.search.is_none());
        driver.send(CleaningMessage::Agree);
        assert_eq!(Agreed::load(&places, "games"), None);
        let cleaning = driver.app.home.cleaning.as_ref().unwrap();
        let numbers = cleaning.going.iter().map(|one| one.id.clone()).collect();
        driver.send(CleaningMessage::Weighed(numbers, Ok(41_000_000_000)));
        driver.click_on("Remove");
        let agreed = Agreed::load(&places, "games").unwrap();
        assert_eq!(agreed.copies.len(), all);
        assert!(agreed.due > agreed.at);
        assert!(driver.app.home.cleaning.is_none());
        // The banner says it until the day comes, and the bars show it.
        assert!(
            driver
                .find(&format!("Jeux: {all} copies to be removed"))
                .is_some()
        );
        assert_eq!(hollow(&driver), all);
        driver.click_on("Cancel");
        assert_eq!(Agreed::load(&places, "games"), None);
        assert_eq!(hollow(&driver), 0);

        // Escape is a no.
        driver.app = sample::old_copies(Room::Known(1));
        driver.redraw();
        driver.key(Named::Escape);
        assert!(driver.app.home.cleaning.is_none());
    });
}

/// Two disks were agreed to. Each one can be stopped, and hurried.
#[test]
fn what_was_agreed_for_a_second_disk_can_be_cancelled_too() {
    use super::cleaning::Room;
    use crate::engine::cleaning::Agreed;
    with_globals(|| {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        let mut app = sample::old_copies(Room::Known(1));
        let going = app.home.cleaning.take().unwrap().going.clone();
        let going: Vec<_> = going.iter().collect();
        let blue = two_disks().settings().unwrap().destinations[1].clone();
        let mut status = app.status().unwrap().clone();
        status.settings.destinations.push(blue);
        status.settings.save(&places).unwrap();
        status.history.save(&places).unwrap();
        let now = ZonedDateTime::now();
        for id in ["games", "blue"] {
            let agreed = Agreed::new(&going, 1, false, &now);
            agreed.save(&places, id).unwrap();
        }
        app.places = Some(places.clone());
        let mut driver = Driver::new(app, Size::new(1160.0, 1500.0));
        driver.send(Message::Minute);
        assert!(
            driver
                .find("Copies are to be removed in 2 places")
                .is_some()
        );
        driver.click_on("See when");
        assert_eq!(driver.app.home.panel, Panel::Proof);
        assert!(driver.find("Make room: ").is_some());
        // The first one on the page is that of Jeux.
        driver.click_on("Cancel");
        let is_agreed = |id: &str| Agreed::load(&places, id).is_some();
        assert_eq!((is_agreed("games"), is_agreed("blue")), (false, true));
        // One is left: the banner has its line, over the facts.
        assert!(driver.find("Blue: ").is_some());
        driver.click_on("Cancel");
        assert!(!is_agreed("blue"));
    });
}

/// The banner says what has really gone, and not that a pass had begun.
#[test]
fn the_rest_of_a_cleaning_can_be_cancelled_until_all_is_gone() {
    use super::cleaning::Room;
    use crate::engine::cleaning::Agreed;
    with_globals(|| {
        let mut app = sample::old_copies(Room::Known(1));
        let going = app.home.cleaning.take().unwrap().going.clone();
        let going: Vec<_> = going.iter().collect();
        let all = going.len();
        let agreed = Agreed::new(&going, 1, true, &sample::now());
        let status = app.status.as_mut().unwrap().as_mut().unwrap();
        status.cleaning.insert("games".into(), agreed);
        let numbers: Vec<String> = going.iter().map(|one| one.id.clone()).collect();
        let mut driver = Driver::new(app, DESIGN);
        let mut with_gone = |gone: usize| {
            let status = driver.app.status.as_mut().unwrap().as_mut().unwrap();
            status.destinations[0].removed = numbers[..gone].iter().cloned().collect();
            driver.redraw();
            let hollow = driver.app.hollow_days().iter().filter(|is| **is).count();
            let says = |driver: &mut Driver, words: &str| driver.find(words).is_some();
            let cancel = says(&mut driver, "Cancel");
            let some = says(&mut driver, "Jeux: 3 copies are gone, ");
            let over = says(&mut driver, "Jeux: the old copies are gone, ");
            (hollow, cancel, some, over)
        };
        assert_eq!(with_gone(0), (all, true, false, false));
        assert_eq!(with_gone(3), (all - 3, true, true, false));
        assert_eq!(with_gone(all), (0, false, false, true));
    });
}

/// Nothing is sent anywhere before the user has compared the fingerprint.
#[test]
fn a_server_is_recognised_before_it_gets_anything() {
    use super::server::{Meeting, Met};
    use super::setup::{Setup, Step};
    use crate::engine::ssh::{HostKey, Server};
    with_globals(|| {
        let mut app = sample::app(sample::status(
            Settings::default(),
            crate::engine::history::History::default(),
        ));
        let mut setup = Setup::new(Settings::default());
        setup.step = Step::Disk;
        setup.restic = Some(Ok(()));
        app.page = Page::Setup(Box::new(setup));
        let mut driver = Driver::new(app, Size::new(1160.0, 900.0));
        let form = |driver: &Driver, is: &dyn Fn(&Setup) -> bool| match &driver.app.page {
            Page::Setup(setup) => is(setup),
            Page::Home => panic!("the setup is over"),
        };
        driver.click_on("On a server");
        // The keyboard is in the first field.
        for letter in "nas.local".chars() {
            let letter = letter.to_string();
            driver.key_with(
                Key::Character(letter.as_str().into()),
                Modifiers::empty(),
                Some(&letter),
            );
        }
        driver.click_on("Look for this server");
        assert!(driver.find("Type the user and the server").is_some());
        assert!(form(&driver, &|setup| setup.problem.is_none()
            && matches!(
                setup.server.as_ref().unwrap().step,
                Meeting::Typing
            )));

        driver.send(ServerMessage::Address("ada@nas.local".into()));
        assert!(driver.find("Type the user and the server").is_none());
        let met = Met {
            server: Server::parse("ada@nas.local", "", "c").unwrap(),
            key: HostKey::sample("SHA256:abc"),
            line: "restrict ssh-ed25519 AAAA Providence".into(),
            before: None,
        };
        driver.send(ServerMessage::Met(Ok(met.clone())));
        assert!(driver.find("SHA256:abc").is_some());
        assert!(driver.find("Continue").is_none(), "only a yes goes on");
        // Back to the address, and not to the folders.
        driver.click_on("Back");
        assert!(form(&driver, &|setup| setup.step == Step::Disk
            && setup.server.is_some()));
        assert!(driver.find("SHA256:abc").is_none());

        // A server that has copies already, and another key than then. Going on takes a
        // yes to that, and not to a connection.
        let changed = Met {
            before: Some("SHA256:old".into()),
            ..met.clone()
        };
        driver.send(ServerMessage::Met(Ok(changed)));
        assert!(driver.find("Before, it was SHA256:old").is_some());
        assert!(driver.find("This is another one.").is_some());
        assert!(driver.find("Connect").is_none());
        assert!(driver.find("It is my server").is_some());
        let same = Met {
            before: Some(met.key.fingerprint.clone()),
            ..met.clone()
        };
        driver.send(ServerMessage::Met(Ok(same)));
        assert!(
            driver
                .find("You have already recognised this one.")
                .is_some()
        );
        assert!(driver.find("Connect").is_some());

        // Another address is another server.
        driver.send(ServerMessage::Met(Ok(met)));
        driver.send(ServerMessage::Address("ada@other.local".into()));
        assert!(form(&driver, &|setup| setup
            .server
            .as_ref()
            .unwrap()
            .met()
            .is_none()));
    });
}
