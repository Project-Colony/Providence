//! What the engine reports, in plain words: what happened, and what to do.

pub mod amount;
pub mod date;
pub mod state;

use crate::engine::failure::Failure;
use crate::engine::restic::OLDEST;
use crate::engine::schedule::TimerState;
use crate::engine::setup::Refusal;
use crate::i18n::{t, t_with};

/// A problem and the way out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explanation {
    pub what: String,
    pub todo: String,
    /// The words of restic or of the system, for whoever wants them.
    pub detail: Option<String>,
}

pub fn explain(failure: &Failure) -> Explanation {
    let oldest = OLDEST.to_string();
    let mut detail = None;
    let (what, todo) = match failure {
        Failure::DestinationAbsent => ("failure_absent", "failure_absent_todo"),
        Failure::KeyringLocked => ("failure_keyring_locked", "failure_keyring_locked_todo"),
        Failure::KeyringUnavailable => ("failure_keyring_none", "failure_keyring_none_todo"),
        Failure::RepositoryBusy => ("failure_busy", "failure_busy_todo"),
        Failure::Stopped => ("failure_stopped", "failure_stopped_todo"),
        Failure::Interrupted => ("failure_interrupted", "failure_interrupted_todo"),
        Failure::ResticMissing => ("failure_restic_missing", "failure_restic_missing_todo"),
        Failure::ResticTooOld { found } => {
            let vars = [("found", found.as_str()), ("version", &oldest)];
            return Explanation {
                what: t_with("failure_restic_old", &vars),
                todo: t_with("failure_restic_old_todo", &vars),
                detail,
            };
        }
        Failure::PasswordMissing => ("failure_no_password", "failure_no_password_todo"),
        Failure::WrongPassword => ("failure_wrong_password", "failure_wrong_password_todo"),
        Failure::WrongRepository => ("failure_wrong_disk", "failure_wrong_disk_todo"),
        Failure::DiskFull => ("failure_full", "failure_full_todo"),
        Failure::ReadOnly => ("failure_read_only", "failure_read_only_todo"),
        Failure::NothingToCopy => ("failure_no_folder", "failure_no_folder_todo"),
        Failure::Different { files } => {
            detail = Some(files.join("\n"));
            ("failure_different", "failure_different_todo")
        }
        Failure::Incomplete { expected, found } => {
            let (expected, found) = (expected.to_string(), found.to_string());
            let vars = [("expected", expected.as_str()), ("found", &found)];
            return Explanation {
                what: t_with("failure_incomplete", &vars),
                todo: t("failure_incomplete_todo").to_string(),
                detail,
            };
        }
        Failure::Damaged { detail: text } => {
            detail = Some(text.clone());
            ("failure_damaged", "failure_damaged_todo")
        }
        Failure::Restic { code, detail: text } => {
            let code = code.map_or_else(|| "-".to_string(), |code| code.to_string());
            return Explanation {
                what: t_with("failure_restic", &[("code", &code)]),
                todo: t("failure_restic_todo").to_string(),
                detail: Some(text.clone()),
            };
        }
        Failure::File { detail: text } => {
            detail = Some(text.clone());
            ("failure_file", "failure_file_todo")
        }
    };
    Explanation {
        what: t(what).to_string(),
        todo: t(todo).to_string(),
        detail,
    }
}

/// The problem and the way out in one line, for a notification.
pub fn sentence(failure: &Failure) -> String {
    let explanation = explain(failure);
    format!("{} {}", explanation.what, explanation.todo)
}

/// Why a folder was not accepted.
pub fn refusal(refusal: &Refusal) -> &'static str {
    t(match refusal {
        Refusal::NotAFolder => "refusal_not_a_folder",
        Refusal::UnreadableName => "refusal_name",
        Refusal::AlreadyUsed => "refusal_used",
        Refusal::AlreadyCopied => "refusal_copied",
    })
}

/// Why the timer does not do its work. `None` when it does, or when the user
/// switched it off.
pub fn timer(timer: TimerState, automatic: bool) -> Option<&'static str> {
    if !automatic {
        return None;
    }
    match timer {
        TimerState::Active => None,
        TimerState::Unsupported => Some(t("timer_unsupported")),
        TimerState::Stopped | TimerState::Outdated | TimerState::Missing => Some(t("timer_dead")),
    }
}
