//! The notifications: late or failed, once a day at most. An alarm that rings
//! all the time ends up ignored.

use super::due::{State, Verdict, days_since};
use super::failure::Failure;
use super::history::Copy;
use super::settings::{Destination, DiskKind};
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

/// What to tell about a copy that was made and misses most of a folder. As soon
/// as it happens, then every week until the files are back or the user accepts
/// it: nobody opens the window every day.
pub fn for_losses(copy: &Copy, last: Option<Timestamp>, now: &ZonedDateTime) -> Option<Notice> {
    const AGAIN: i32 = 7;
    let is_new = copy
        .drops
        .iter()
        .any(|drop| last.is_none_or(|last| drop.since > last));
    let too_soon = |last| (0..AGAIN).contains(&days_since(last, now));
    if !is_new && last.is_some_and(too_soon) {
        return None;
    }
    let (title, body) = if let Some(drop) = copy.drops.first() {
        (wording::state::drop(drop), "drop_todo")
    } else {
        let folder = copy.nothing_from.first()?;
        (wording::state::nothing_from(folder), "nothing_from_todo")
    };
    Some(Notice {
        title,
        body: t(body).to_string(),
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
    Notification::new()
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

/// Scheduled passes exist on Linux only, and the window shows the rest.
#[cfg(not(target_os = "linux"))]
pub fn show(notice: &Notice) -> Result<(), String> {
    tracing::warn!("{}: {}", notice.title, notice.body);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::history::Drop;

    fn told(disk: DiskKind, state: State, days: i32, last: Option<&str>) -> Option<Notice> {
        let destination = Destination {
            id: "d".into(),
            name: "Blue disk".into(),
            path: "/mnt/disk".into(),
            disk,
            added: Timestamp::UNIX_EPOCH,
            repository: None,
            sheet_confirmed: true,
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

    #[test]
    fn lost_files_are_told_at_once_then_every_week() {
        let mut copy = Copy::default();
        let now = "2026-12-20T18:00[UTC]".parse().unwrap();
        let told =
            |copy: &Copy, last: &str| for_losses(copy, Some(last.parse().unwrap()), &now).is_some();
        assert_eq!(for_losses(&copy, None, &now), None);

        copy.drops.push(Drop {
            path: "/home/lin/Photos".into(),
            before: 8911,
            after: 12,
            since: "2026-12-15T03:00:00Z".parse().unwrap(),
        });
        let first = for_losses(&copy, None, &now).unwrap();
        assert!(first.title.contains("Photos") && first.title.contains("12"));
        assert!(told(&copy, "2026-12-15T02:00:00Z"), "a new loss");
        assert!(!told(&copy, "2026-12-15T03:01:00Z"));
        assert!(told(&copy, "2026-12-13T03:01:00Z"));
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
