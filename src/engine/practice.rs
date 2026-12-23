//! Can the recovery sheet still be read, and does its password still open the
//! copies? The user is asked every two months: a sheet that was lost is worth
//! replacing while the keyring still has the password.

use super::settings::Destination;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use serde::{Deserialize, Serialize};

const EVERY_MONTHS: i32 = 2;
/// How many times in a row "later" means a week. Then it means a month.
const SHORT_DELAYS: u8 = 2;

/// What is known about the sheet of one destination.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Practice {
    /// The last time the password of the sheet opened the copies.
    pub passed: Option<Timestamp>,
    /// Not to be asked before.
    pub later: Option<Timestamp>,
    /// How many times the user said "later" since the last success.
    pub delays: u8,
}

impl Practice {
    pub fn pass(&mut self, now: Timestamp) {
        *self = Self {
            passed: Some(now),
            ..Self::default()
        };
    }

    pub fn postpone(&mut self, now: &ZonedDateTime) {
        let delay = if self.delays < SHORT_DELAYS {
            1.week()
        } else {
            1.month()
        };
        self.later = Some(now.saturating_add(delay).timestamp());
        self.delays = self.delays.saturating_add(1);
    }
}

/// When the sheet was last proven: the user typed the password back from it
/// before the first copy.
pub fn last_proof(destination: &Destination) -> Timestamp {
    destination.practice.passed.unwrap_or(destination.added)
}

/// Is it time to ask for the password on the sheet?
pub fn is_due(destination: &Destination, now: &ZonedDateTime) -> bool {
    let next = last_proof(destination)
        .to_zoned_datetime(now.time_zone().clone())
        .saturating_add(EVERY_MONTHS.months());
    let is_later = destination
        .practice
        .later
        .is_some_and(|later| now.timestamp() < later);
    destination.is_ready() && *now >= next && !is_later
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::settings::DiskKind;

    #[test]
    fn the_question_comes_every_two_months_and_can_wait() {
        let mut disk = Destination {
            id: "d".into(),
            name: "Disk".into(),
            address: "/mnt/disk".into(),
            disk: DiskKind::AlwaysPlugged,
            added: "2026-10-22T18:00:00Z".parse().unwrap(),
            repository: Some("r".into()),
            sheet_confirmed: true,
            practice: Practice::default(),
            volume: None,
        };
        let at = |text: &str| -> ZonedDateTime { format!("{text}T18:00[UTC]").parse().unwrap() };
        assert!(!is_due(&disk, &at("2026-12-21")));
        assert!(is_due(&disk, &at("2026-12-22")));

        for (asked, silent, again) in [
            ("2026-12-22", "2026-12-28", "2026-12-29"),
            ("2026-12-29", "2027-01-04", "2027-01-05"),
            ("2027-01-05", "2027-02-04", "2027-02-05"),
            ("2027-02-05", "2027-03-04", "2027-03-05"),
        ] {
            disk.practice.postpone(&at(asked));
            assert!(!is_due(&disk, &at(silent)), "{asked}");
            assert!(is_due(&disk, &at(again)), "{asked}");
        }

        disk.practice.pass(at("2027-03-05").timestamp());
        assert_eq!(disk.practice.delays, 0);
        assert!(!is_due(&disk, &at("2027-05-04")));
        assert!(is_due(&disk, &at("2027-05-05")));
        disk.sheet_confirmed = false;
        assert!(!is_due(&disk, &at("2027-05-05")), "no sheet yet");
    }
}
