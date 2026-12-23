//! What the engine reports, in plain words: what happened, and what to do.

pub mod amount;
pub mod date;
pub mod state;

use crate::engine::cleaning::Obstacle;
use crate::engine::failure::Failure;
use crate::engine::places::SETTINGS_FILE;
use crate::engine::restic::OLDEST;
use crate::engine::schedule::TimerState;
use crate::engine::setup::Refusal;
use crate::engine::sheet::quote;
use crate::engine::ssh::BadAddress;
use crate::i18n::{t, t_with};

/// `Jeux : à jour`, or `Jeux: up to date`: each language has its own space there.
pub fn about(name: &str, what: &str) -> String {
    t_with("about", &[("name", name), ("what", what)])
}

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
        Failure::Unplugged => ("failure_unplugged", "failure_unplugged_todo"),
        Failure::NotMounted => ("failure_not_mounted", "failure_not_mounted_todo"),
        Failure::DiskLocked => ("failure_disk_locked", "failure_disk_locked_todo"),
        Failure::CannotMount { detail: text } => {
            detail = Some(text.clone());
            ("failure_cannot_mount", "failure_cannot_mount_todo")
        }
        Failure::KeyringLocked => ("failure_keyring_locked", "failure_keyring_locked_todo"),
        Failure::KeyringUnavailable => ("failure_keyring_none", "failure_keyring_none_todo"),
        Failure::RepositoryBusy => ("failure_busy", "failure_busy_todo"),
        Failure::Stopped => ("failure_stopped", "failure_stopped_todo"),
        Failure::Interrupted => ("failure_interrupted", "failure_interrupted_todo"),
        Failure::FoldersNotBack => ("failure_not_back", "failure_not_back_todo"),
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
        Failure::NoReserve { free, reserve } => {
            let (free, reserve) = (amount::size(*free), amount::size(*reserve));
            return Explanation {
                what: t_with("failure_no_reserve", &[("free", &free)]),
                todo: t_with("failure_no_reserve_todo", &[("reserve", &reserve)]),
                detail,
            };
        }
        Failure::HomeFull => ("failure_home_full", "failure_home_full_todo"),
        Failure::ReadOnly => ("failure_read_only", "failure_read_only_todo"),
        Failure::NotAllowed { folder } => {
            detail = cfg!(unix).then(|| ownership_command(folder));
            ("failure_not_allowed", "failure_not_allowed_todo")
        }
        Failure::ServerAway { detail: text } => {
            detail = Some(text.clone()).filter(|text| !text.is_empty());
            ("failure_server_away", "failure_server_away_todo")
        }
        Failure::NotOnServer => ("failure_not_on_server", "failure_not_on_server_todo"),
        Failure::KeyRefused { detail: text } => {
            detail = Some(text.clone());
            ("failure_key", "failure_key_todo")
        }
        Failure::ServerChanged => ("failure_server_changed", "failure_server_changed_todo"),
        Failure::NotAllowedThere { folder } => {
            return Explanation {
                what: t_with("failure_not_allowed_there", &[("folder", folder)]),
                todo: t("failure_not_allowed_there_todo").to_string(),
                detail,
            };
        }
        Failure::Leftovers { folder } => {
            return Explanation {
                what: t_with("failure_leftovers", &[("folder", folder)]),
                todo: t("failure_leftovers_todo").to_string(),
                detail,
            };
        }
        Failure::SshMissing => ("failure_ssh_missing", "failure_ssh_missing_todo"),
        Failure::NothingWouldStay => ("failure_would_empty", "failure_would_empty_todo"),
        Failure::NoneMayGo { why } => {
            return Explanation {
                what: t("failure_none_may_go").to_string(),
                todo: obstacle(*why).to_string(),
                detail,
            };
        }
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
        Failure::Unreadable { path, detail: text } => {
            let mut todo = t("failure_unreadable_todo").to_string();
            // A damaged history is set aside by the next pass.
            if path.ends_with(SETTINGS_FILE) {
                todo = format!("{todo} {}", t("failure_unreadable_stops"));
            }
            return Explanation {
                what: t_with("failure_unreadable", &[("path", path)]),
                todo,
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

/// Gives the folder of the copies to the user, whether it exists or not: a disk
/// formatted a moment ago belongs to root.
fn ownership_command(folder: &str) -> String {
    let folder = quote(folder);
    format!("sudo mkdir -p {folder} && sudo chown -R \"$USER\" {folder}")
}

/// [`explain`], for something the user has just asked for: nothing tries again
/// on its own.
pub fn explain_here(failure: &Failure) -> Explanation {
    let explanation = explain(failure);
    let todo = match failure {
        Failure::DestinationAbsent | Failure::Unplugged => "here_absent",
        Failure::DiskLocked => "here_disk_locked",
        Failure::ServerAway { .. } => "here_server_away",
        Failure::NotOnServer => "here_not_on_server",
        Failure::KeyringLocked => "here_keyring",
        Failure::RepositoryBusy => "here_busy",
        Failure::Interrupted => "here_interrupted",
        Failure::DiskFull => "here_full",
        Failure::WrongPassword => "here_password",
        Failure::Restic { .. } => "here_details",
        Failure::NotAllowed { .. } if cfg!(unix) => "here_not_allowed",
        Failure::NotAllowed { .. } => "here_not_allowed_windows",
        _ => return explanation,
    };
    Explanation {
        todo: t(todo).to_string(),
        ..explanation
    }
}

/// The problem and the way out in one line, for a notification.
pub fn sentence(failure: &Failure) -> String {
    let explanation = explain(failure);
    format!("{} {}", explanation.what, explanation.todo)
}

/// Why the address of a server was not accepted.
pub fn bad_address(bad: BadAddress) -> &'static str {
    t(match bad {
        BadAddress::NoUser => "server_no_user",
        BadAddress::BadName => "server_bad_name",
        BadAddress::BadPort => "server_bad_port",
        BadAddress::BadPath => "server_bad_path",
    })
}

/// Why a folder was not accepted.
pub fn refusal(refusal: &Refusal) -> &'static str {
    t(match refusal {
        Refusal::NotAFolder => "refusal_not_a_folder",
        Refusal::UnreadableName => "refusal_name",
        Refusal::AlreadyUsed => "refusal_used",
        Refusal::AlreadyCopied => "refusal_copied",
        Refusal::NotARule => "exclusion_refused",
        Refusal::HoldsAChosenFolder => "refusal_chosen_inside",
    })
}

/// Why no copy may go from a disk now.
pub fn obstacle(obstacle: Obstacle) -> &'static str {
    t(match obstacle {
        Obstacle::Gone => "obstacle_gone",
        Obstacle::Drop => "obstacle_drop",
        Obstacle::Upheaval => "obstacle_upheaval",
        Obstacle::Different => "obstacle_different",
        Obstacle::NoCopy => "obstacle_no_copy",
        Obstacle::CopyFailed => "obstacle_copy",
        Obstacle::TestFailed => "obstacle_test",
        Obstacle::CheckFailed => "obstacle_check",
        Obstacle::CheckIsOld => "obstacle_old_check",
        Obstacle::Clock => "obstacle_clock",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::driver::with_globals;

    /// What the hourly copy tries again within the hour, the window does not.
    #[test]
    fn an_action_of_the_user_promises_no_later_try() {
        with_globals(|| {
            for failure in [
                Failure::DestinationAbsent,
                Failure::KeyringLocked,
                Failure::RepositoryBusy,
                Failure::Interrupted,
                Failure::Restic {
                    code: Some(1),
                    detail: String::new(),
                },
            ] {
                assert!(explain(&failure).todo.contains("within the hour"));
                assert!(!explain_here(&failure).todo.contains("hour"));
            }
        });
    }
}
