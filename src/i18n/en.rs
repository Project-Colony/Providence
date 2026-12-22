//! English, the canonical strings. A new key starts here, then goes to fr.rs.

pub(super) const STRINGS: &[(&str, &str)] = &[
    // Command line
    (
        "usage",
        "Usage: {bin} [COMMAND]\n\n\
         With no command, {name} opens its window.\n\n\
         Commands:\n\
         \x20 run     Make the copies and the checks that are due, then exit.\n\
         \x20         The timer that {name} installs starts this every hour.\n\
         \x20 status  Print the state as JSON. Exit code: 0 up to date, 10 waiting,\n\
         \x20         11 late, 12 failed, 13 not set up, 1 cannot tell\n\n\
         Options:\n\
         \x20 -h, --help     Print this help and exit\n\
         \x20 -V, --version  Print the version and exit",
    ),
    ("unknown_argument", "Unknown argument: {arg}"),
    // Sidebar
    ("nav_sections", "Sections"),
    ("nav_home", "Home"),
    (
        "nav_hint",
        "Click {name} to open Preferences, Esc to close it",
    ),
    // Home
    ("home_empty", "Nothing here yet."),
    (
        "home_empty_desc",
        "This version of {name} is an empty base: only Preferences works.",
    ),
    // Preferences, beyond the shared Colony labels
    ("preferences_section_language", "Language"),
    (
        "preferences_language_desc",
        "The language of the interface. A change applies at once.",
    ),
    ("preferences_language", "Interface language"),
    (
        "preferences_language_auto_desc",
        "Automatic follows the language of your system.",
    ),
    ("preferences_language_auto", "Automatic"),
    ("preferences_language_en", "English"),
    ("preferences_language_fr", "Français"),
    (
        "preferences_about_desc",
        "An empty base so far: only Preferences works.",
    ),
    ("preferences_about_version", "Version {version}"),
    ("preferences_about_license", "License: GPL-3.0-or-later"),
    ("preferences_about_source", "Source code: {url}"),
    ("preferences_about_file", "Preferences file: {path}"),
    ("preferences_about_log", "Log file: {path}"),
    (
        "preferences_about_no_folder",
        "none, this system has no folder for it",
    ),
    (
        "preferences_save_failed",
        "Cannot save preferences: {error}",
    ),
    (
        "preferences_load_failed",
        "Cannot read the saved preferences, so the defaults are in use: {error}",
    ),
    // What went wrong, and what to do about it
    (
        "failure_absent",
        "The disk is not there, or the copies are no longer on it.",
    ),
    (
        "failure_absent_todo",
        "Plug it in. The copy starts within the hour.",
    ),
    (
        "failure_keyring_locked",
        "The system keyring is locked, so the password of the copies cannot be read.",
    ),
    (
        "failure_keyring_locked_todo",
        "Unlock it, or open your session. The next try is within the hour.",
    ),
    ("failure_keyring_none", "No system keyring answers."),
    (
        "failure_keyring_none_todo",
        "Check that GNOME Keyring, KWallet or another keyring is running.",
    ),
    ("failure_busy", "Another program is using the copies."),
    (
        "failure_busy_todo",
        "Nothing to do. The next try is within the hour.",
    ),
    ("failure_stopped", "You stopped it."),
    (
        "failure_stopped_todo",
        "What was already copied is kept, and the next copy goes on from there.",
    ),
    (
        "failure_interrupted",
        "The computer or the session stopped before the end.",
    ),
    (
        "failure_interrupted_todo",
        "What was already copied is kept. The next try is within the hour.",
    ),
    (
        "failure_restic_missing",
        "The restic program, which makes the copies, was not found.",
    ),
    (
        "failure_restic_missing_todo",
        "Install it, or choose its file in Preferences.",
    ),
    ("failure_restic_old", "restic {found} is too old."),
    (
        "failure_restic_old_todo",
        "Install version {version} or newer.",
    ),
    (
        "failure_no_password",
        "The keyring no longer has the password of these copies.",
    ),
    (
        "failure_no_password_todo",
        "Type it again from the recovery sheet.",
    ),
    (
        "failure_wrong_password",
        "The password does not open these copies.",
    ),
    (
        "failure_wrong_password_todo",
        "Type the one on the recovery sheet.",
    ),
    (
        "failure_wrong_disk",
        "The copies at this address are not the ones made from here.",
    ),
    (
        "failure_wrong_disk_todo",
        "Another disk may be plugged in at the same place. Nothing was written on it.",
    ),
    ("failure_full", "The disk is full."),
    (
        "failure_full_todo",
        "Make room on it, or choose a larger disk. The copies already made are intact.",
    ),
    ("failure_read_only", "The disk cannot be written to."),
    (
        "failure_read_only_todo",
        "Unplug it and plug it back in. If that changes nothing, the disk may be failing.",
    ),
    (
        "failure_no_folder",
        "None of your folders was found, so there is nothing to copy.",
    ),
    (
        "failure_no_folder_todo",
        "Check the list of folders, and that their disk is mounted.",
    ),
    (
        "failure_different",
        "Files came back different from the ones on this computer.",
    ),
    (
        "failure_different_todo",
        "Do not rely on this disk alone. Add another destination and copy to it now.",
    ),
    (
        "failure_incomplete",
        "{found} files came back out of {expected}.",
    ),
    (
        "failure_incomplete_todo",
        "Try again. If it happens again, check the disk.",
    ),
    ("failure_damaged", "Some of the copies are damaged."),
    (
        "failure_damaged_todo",
        "The disk may be failing. Add another destination and copy to it now.",
    ),
    ("failure_restic", "restic failed with code {code}."),
    (
        "failure_restic_todo",
        "The details hold its message. The next try is within the hour.",
    ),
    (
        "failure_file",
        "A file or a program of this computer could not be used.",
    ),
    ("failure_file_todo", "The details say which one."),
    // A folder that was not accepted
    ("refusal_not_a_folder", "This is not a folder."),
    (
        "refusal_name",
        "The name of this folder holds characters Providence cannot save. Rename it first.",
    ),
    ("refusal_used", "The copies already go there."),
    (
        "refusal_copied",
        "This folder is already in the list, or overlaps one that is.",
    ),
    // Notifications
    ("notice_late", "{name}: no copy for {days} days"),
    (
        "notice_unknown_date",
        "{name}: the last copy has a date in the future",
    ),
    ("notice_failed", "{name}: your files are not safe"),
    ("notice_reminder", "{name}: last copy {days} days ago"),
    ("notice_plug_in", "Plug the disk in to make a new copy."),
    ("notice_open", "Open Providence to see why."),
    // The recovery sheet
    ("sheet_title", "Providence: recovery sheet for {name}"),
    (
        "sheet_intro",
        "Keep this sheet away from the computer. With it and the disk, you get your files back on any computer. Without the password, nobody can, you included.",
    ),
    ("sheet_address", "Address of the copies"),
    ("sheet_password", "Password, with its dashes"),
    ("sheet_written", "Date of this sheet"),
    (
        "sheet_step_install",
        "Install restic {version} or newer, from your system or from https://restic.net.",
    ),
    (
        "sheet_step_plug",
        "Plug in the disk. If its address has changed, use the folder that holds a file named config and a folder named keys.",
    ),
    (
        "sheet_step_list",
        "List the copies. restic asks for the password.",
    ),
    (
        "sheet_step_restore",
        "Get the last copy back, into a new folder.",
    ),
    ("sheet_target", "my-files"),
];
