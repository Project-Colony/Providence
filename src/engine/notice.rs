//! The notifications: late or failed, once a day at most. An alarm that rings
//! all the time ends up ignored.

use super::cleaning::Obstacle;
use super::due::{State, Verdict, days_since};
use super::failure::Failure;
use super::history::{Entry, Outcome};
use super::reach::Left;
use super::room;
use super::settings::{Destination, DiskKind};
use super::status::DestinationStatus;
use crate::i18n::{t, t_with};
use crate::wording;
use jiff::{Timestamp, ZonedDateTime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// Stays on the screen until it is closed.
    pub urgent: bool,
}

/// What to tell the user about a destination now, given when they were last
/// told something about it.
pub fn for_verdict(
    destination: &Destination,
    verdict: &Verdict,
    last: Option<Timestamp>,
    now: &ZonedDateTime,
) -> Option<Notice> {
    let removable = destination.disk == DiskKind::Removable;
    let title = match verdict.state {
        State::UpToDate => return None,
        // A disk in a drawer is only worth a reminder; anything else that
        // waits is tried again within the hour.
        State::Waiting if removable && verdict.days >= 7 => "notice_reminder",
        State::Waiting => return None,
        State::Late if verdict.days < 0 => "notice_unknown_date",
        State::Late => "notice_late",
        State::Failed => "notice_failed",
    };

    let pause = match verdict.state {
        State::Failed => 1,
        _ if removable => 7,
        _ => 1,
    };
    // A last time in the future comes from a clock that was wrong.
    let too_soon = |last| (0..pause).contains(&days_since(last, now));
    if last.is_some_and(too_soon) {
        return None;
    }

    // The name is the user's own text. It goes in the title, because the body
    // may be read as markup.
    let days = verdict.days.to_string();
    Some(Notice {
        title: t_with(title, &[("name", &destination.name), ("days", &days)]),
        body: match &verdict.reason {
            Some(failure) => wording::sentence(failure),
            None if removable => t("notice_plug_in").to_string(),
            None => t("notice_open").to_string(),
        },
        urgent: verdict.state == State::Failed,
    })
}

/// What to tell about a copy that was made and calls for a look: copies that
/// disappeared, a folder that lost most of its files, files that changed behind
/// their dates, a folder that gives nothing. As soon as it happens, then every
/// week until it is settled: nobody opens the window every day.
pub fn for_losses(
    status: &DestinationStatus,
    last: Option<Timestamp>,
    now: &ZonedDateTime,
) -> Option<Notice> {
    const AGAIN: i32 = 7;
    let news = losses(status);
    let is_new =
        |since: &Option<Timestamp>| since.is_some_and(|since| last.is_none_or(|last| since > last));
    let too_soon = |last| (0..AGAIN).contains(&days_since(last, now));
    // The newest thing is what the user does not know yet.
    let told = news.iter().find(|(since, ..)| is_new(since));
    if told.is_none() && last.is_some_and(too_soon) {
        return None;
    }
    let (_, title, todo) = told.or(news.first())?;
    Some(Notice {
        title: title.clone(),
        body: t(todo).to_string(),
        urgent: false,
    })
}

/// Each loss with the moment it was noticed, its title and what to do, the
/// worst first.
fn losses(status: &DestinationStatus) -> Vec<(Option<Timestamp>, String, &'static str)> {
    let mut news = Vec::new();
    if let Some(noticed) = status.gone.iter().map(|one| one.noticed).max() {
        let title = wording::state::gone(status.gone.len());
        news.push((Some(noticed), title, "gone_todo"));
    }
    let copy = status.last_copy.as_ref().map(|(_, copy)| copy);
    for drop in copy.iter().flat_map(|copy| &copy.drops) {
        let title = wording::state::drop(drop);
        news.push((Some(drop.since), title, "drop_todo"));
    }
    for one in copy.iter().flat_map(|copy| &copy.upheavals) {
        let title = wording::state::upheaval(one);
        news.push((Some(one.since), title, "upheaval_todo"));
    }
    for one in &status.different {
        let title = wording::state::different(&one.path);
        news.push((Some(one.since), title, "different_todo"));
    }
    for folder in copy.iter().flat_map(|copy| &copy.nothing_from) {
        let game = copy.and_then(|copy| copy.game_at(folder));
        let title = wording::state::nothing_from(folder, game);
        news.push((None, title, "nothing_from_todo"));
    }
    news
}

/// What to tell when a copy starts because a disk was plugged in.
pub fn for_start(destination: &Destination) -> Notice {
    Notice {
        title: t_with("notice_started", &[("name", &destination.name)]),
        body: t("notice_started_todo").to_string(),
        urgent: false,
    }
}

/// What to tell when the work on a removable disk is over. Nothing when the copy
/// failed: that is told once a day, with its reason.
pub fn for_end(destination: &Destination, outcome: &Outcome, how: Left) -> Option<Notice> {
    let vars = [("name", destination.name.as_str())];
    let notice = |title: &str, body: &str| {
        Some(Notice {
            title: t_with(title, &vars),
            body: t(body).to_string(),
            urgent: false,
        })
    };
    match (outcome, how) {
        (Outcome::Failed(Failure::Unplugged), _) => notice("notice_unplugged", "unplugged_todo"),
        (Outcome::Copied(_), Left::Free) => notice("notice_free", "notice_free_what"),
        (Outcome::Copied(_), Left::Mounted) => notice("notice_done", "notice_done_todo"),
        (Outcome::Copied(_), Left::Busy) => notice("notice_busy", "notice_busy_todo"),
        (Outcome::Copied(_), Left::Reading) => notice("notice_busy", "notice_reading_todo"),
        _ => None,
    }
}

/// What to tell about a disk that will be full in `days`, if that is soon.
pub fn for_room(destination: &Destination, days: Option<u32>) -> Option<Notice> {
    let days = days.filter(|days| *days < room::SOON)?;
    let vars = [("name", destination.name.as_str())];
    Some(Notice {
        title: if days == 0 {
            t_with("notice_no_room", &vars)
        } else {
            let left = wording::amount::count("notice_room", u64::from(days));
            wording::about(&destination.name, &left)
        },
        body: t("notice_room_todo").to_string(),
        urgent: false,
    })
}

/// What to tell when the copies the user let go could not be removed. Nothing for what
/// the next pass takes up again, nor for what has a notification of its own, and a wrong
/// date is told once: it may take days to pass.
pub fn for_room_not_made(
    destination: &Destination,
    last: &Entry,
    before: Option<&Entry>,
) -> Option<Notice> {
    let Outcome::Failed(failure) = &last.outcome else {
        return None;
    };
    let is_news = match failure {
        Failure::NoneMayGo { why } => {
            let is_told = before.is_some_and(|before| before.outcome == last.outcome);
            *why == Obstacle::Clock && last.attempts == 1 && !is_told
        }
        failure => !failure.is_wait(),
    };
    is_news.then(|| Notice {
        title: t_with("notice_not_cleaned", &[("name", &destination.name)]),
        body: wording::sentence(failure),
        urgent: false,
    })
}

/// What to tell when a pass cannot do its work at all.
pub fn for_trouble(failure: &Failure) -> Notice {
    Notice {
        title: t("notice_trouble").to_string(),
        body: wording::sentence(failure),
        urgent: true,
    }
}

/// Shows a notification. A service that does not answer is given up: the pass
/// that waits for it holds the lock, and no copy would be made any more.
#[cfg(target_os = "linux")]
pub fn show(notice: &Notice) -> Result<(), String> {
    use super::{patience, restic::Cancel};
    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);
    let notice = notice.clone();
    patience::within(PATIENCE, &Cancel::default(), move || send(&notice))
        .unwrap_or_else(|| Err("the notification service does not answer".into()))
}

#[cfg(target_os = "linux")]
fn send(notice: &Notice) -> Result<(), String> {
    use notify_rust::{Notification, Urgency};
    let mut notification = Notification::new();
    if let Some(icon) = icon_file() {
        notification.icon(&icon);
    }
    notification
        .appname(crate::NAME)
        .summary(&notice.title)
        .body(&notice.body)
        .urgency(if notice.urgent {
            Urgency::Critical
        } else {
            Urgency::Normal
        })
        .show()
        .map(drop)
        .map_err(|error| error.to_string())
}

/// The icon, which the service reads from a file. A notification comes without one when
/// it cannot be written, on a full disk for instance.
#[cfg(target_os = "linux")]
fn icon_file() -> Option<String> {
    let file = super::Places::of_user().ok()?.icon();
    super::files::write(&file, crate::icon::PNG, false).ok()?;
    file.into_os_string().into_string().ok()
}

/// Scheduled passes exist on Linux only, and the window shows the rest.
#[cfg(not(target_os = "linux"))]
pub fn show(notice: &Notice) -> Result<(), String> {
    tracing::warn!("{}: {}", notice.title, notice.body);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::files::Stamp;
    use crate::engine::history::tests::entry;
    use crate::engine::history::{Copy, Different, Drop, History, Outcome, Task};
    use crate::engine::settings::Settings;
    use std::collections::BTreeMap;

    fn told(disk: DiskKind, state: State, days: i32, last: Option<&str>) -> Option<Notice> {
        let destination = Destination {
            id: "d".into(),
            name: "Blue disk".into(),
            address: "/mnt/disk".into(),
            disk,
            added: Timestamp::UNIX_EPOCH,
            repository: None,
            sheet_confirmed: true,
            practice: Default::default(),
            volume: None,
        };
        let verdict = Verdict {
            state,
            days,
            reason: Some(Failure::DestinationAbsent),
            not_copied: Vec::new(),
        };
        let last = last.map(|at| at.parse().unwrap());
        let now = "2026-12-20T18:00[UTC]".parse().unwrap();
        for_verdict(&destination, &verdict, last, &now)
    }

    #[test]
    fn late_or_failed_is_told_once_a_day() {
        let fixed = DiskKind::AlwaysPlugged;
        assert_eq!(told(fixed, State::UpToDate, 0, None), None);
        assert_eq!(told(fixed, State::Waiting, 2, None), None);

        let late = told(fixed, State::Late, 4, None).unwrap();
        assert!(late.title.contains("Blue disk") && late.title.contains('4'));
        assert!(!late.urgent);

        let today = Some("2026-12-20T03:00:00Z");
        let yesterday = Some("2026-12-19T23:00:00Z");
        let future = Some("2030-01-01T00:00:00Z");
        for state in [State::Late, State::Failed] {
            assert_eq!(told(fixed, state, 4, today), None);
            assert!(told(fixed, state, 4, yesterday).is_some());
            assert!(told(fixed, state, 4, future).is_some());
        }
    }

    fn status() -> DestinationStatus {
        let destination = Destination {
            id: "d".into(),
            name: "Blue disk".into(),
            address: "/mnt/disk".into(),
            disk: DiskKind::AlwaysPlugged,
            added: Timestamp::UNIX_EPOCH,
            repository: Some("r".into()),
            sheet_confirmed: true,
            practice: Default::default(),
            volume: None,
        };
        let settings = Settings {
            destinations: vec![destination],
            ..Settings::default()
        };
        let mut history = History::default();
        let copied = Outcome::Copied(Copy::default());
        history.add(entry("2026-12-20T08:00:00Z", Task::Copy, copied));
        let now = "2026-12-20T18:00[UTC]".parse().unwrap();
        DestinationStatus::all(&settings, &history, &BTreeMap::new(), &now).remove(0)
    }

    #[test]
    fn lost_files_are_told_at_once_then_every_week() {
        let mut status = status();
        let now = "2026-12-20T18:00[UTC]".parse().unwrap();
        let told = |status: &DestinationStatus, last: &str| {
            for_losses(status, Some(last.parse().unwrap()), &now).map(|notice| notice.title)
        };
        assert_eq!(for_losses(&status, None, &now), None);

        let (_, copy) = status.last_copy.as_mut().unwrap();
        copy.drops.push(Drop {
            path: "/home/ada/Photos".into(),
            before: 8911,
            after: 12,
            since: "2026-12-15T03:00:00Z".parse().unwrap(),
            game: None,
        });
        let first = for_losses(&status, None, &now).unwrap();
        assert!(first.title.contains("Photos") && first.title.contains("12"));
        assert!(told(&status, "2026-12-15T02:00:00Z").is_some());
        assert_eq!(told(&status, "2026-12-15T03:01:00Z"), None);
        assert!(told(&status, "2026-12-13T03:01:00Z").is_some());

        // Something else happens the next day, and is what the user hears.
        status.different.push(Different {
            path: "/home/ada/letter.odt".into(),
            snapshot: "a".into(),
            since: "2026-12-16T03:00:00Z".parse().unwrap(),
            seen: Stamp {
                size: 1,
                modified: None,
                changed: None,
            },
        });
        let news = told(&status, "2026-12-15T03:01:00Z").unwrap();
        assert!(news.contains("letter.odt"), "{news}");
    }

    #[test]
    fn a_disk_that_fills_up_is_told_in_time() {
        let disk = status().destination;
        assert_eq!(for_room(&disk, None), None);
        assert_eq!(for_room(&disk, Some(room::SOON)), None);
        let soon = for_room(&disk, Some(59)).unwrap();
        assert!(soon.title.contains("Blue disk") && soon.title.contains("59"));
        assert!(
            for_room(&disk, Some(0))
                .unwrap()
                .title
                .contains("Blue disk")
        );
    }

    #[test]
    fn a_disk_that_may_leave_says_so() {
        let disk = status().destination;
        let copied = Outcome::Copied(Copy::default());
        let title = |outcome: &Outcome, how| for_end(&disk, outcome, how).map(|one| one.title);
        let all = [Left::Free, Left::Mounted, Left::Busy].map(|how| title(&copied, how).unwrap());
        assert!(all.iter().all(|title| title.contains("Blue disk")));
        assert!(all[0] != all[1] && all[1] != all[2]);
        let pulled = Outcome::Failed(Failure::Unplugged);
        assert!(title(&pulled, Left::Gone).is_some());
        let failed = Outcome::Failed(Failure::ReadOnly);
        assert_eq!(title(&failed, Left::Free), None, "said once a day");
    }

    #[test]
    fn a_disk_in_a_drawer_is_a_weekly_reminder() {
        let removable = DiskKind::Removable;
        assert_eq!(told(removable, State::Waiting, 1, None), None);
        assert!(told(removable, State::Waiting, 7, None).is_some());
        assert_eq!(
            told(removable, State::Late, 16, Some("2026-12-14T00:00:00Z")),
            None
        );
        assert!(told(removable, State::Late, 16, Some("2026-12-13T00:00:00Z")).is_some());
        assert!(told(removable, State::Failed, 0, Some("2026-12-19T00:00:00Z")).is_some());
    }
}
