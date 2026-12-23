//! The facts behind the sentence of the banner: every copy, test and check,
//! with its date, and what can be done now.

use super::folders::FLUSH;
use super::pieces::{self, Weight, words};
use super::{cleaning, disks, folders, server};
use crate::app::cleaning::CleaningMessage;
use crate::app::copies::CopiesMessage;
use crate::app::home::{HomeMessage, Panel};
use crate::app::server::ServerMessage;
use crate::app::sheet::SheetMessage;
use crate::app::{App, Message};
use crate::engine::address::Address;
use crate::engine::cleaning::Obstacle;
use crate::engine::due::{self, State};
use crate::engine::history::{Copy, Different, Entry, Outcome, Task as Job};
use crate::engine::progress::Activity;
use crate::engine::repository::PARTS;
use crate::engine::request::Request;
use crate::engine::schedule::TimerState;
use crate::engine::settings::DiskKind;
use crate::engine::status::{DestinationStatus, Status};
use crate::engine::unread::{ByReason, Reason, by_reason};
use crate::engine::upheaval::Upheaval;
use crate::engine::volume::Standing;
use crate::engine::{Failure, practice, room};
use crate::i18n::{t, t_with};
use crate::ui::fit::fit;
use crate::ui::shape::{self, Sign};
use crate::ui::{Look, Press};
use crate::wording::amount::{count, size as size_of};
use crate::wording::state::{self, folder_name, lower_first};
use crate::wording::{about, date, explain, obstacle, timer};
use iced::alignment::Vertical;
use iced::widget::{Column, column, container, row, scrollable, space};
use iced::{Color, Element, Length, Padding, Size, Theme};
use jiff::Timestamp;

/// How many unread files of a group are listed: at first, after a click, and
/// after the next one.
const NAMED: [usize; 3] = [6, 100, usize::MAX];

/// The banner grows over the folders: one block for each disk, and the timer.
pub fn view<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    let narrow = folders::is_narrow(look, size);
    let side = folders::side(look, size);
    let Some(status) = app.status() else {
        return space().into();
    };
    let fill = super::banner::fill(app, look);
    let blocks = status
        .destinations
        .iter()
        .map(|one| destination(app, look, status, one, narrow));
    let content = Column::with_children(blocks)
        .push(automatic(app, look, status, fill))
        .spacing(look.gap(12.0))
        .padding(Padding {
            top: look.gap(2.0),
            right: side,
            bottom: look.gap(14.0),
            left: side,
        });
    container(scrollable(content).style(pieces::scroll_style_on(look, fill)))
        .width(Length::Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(fill.into()),
            ..container::Style::default()
        })
        .into()
}

/// One disk: its state, the dates, the problem if there is one, the actions.
fn destination<'a>(
    app: &'a App,
    look: &Look,
    status: &'a Status,
    one: &'a DestinationStatus,
    narrow: bool,
) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.surface);
    let muted = look.text_in(look.muted, look.surface);
    let destination = &one.destination;
    let path = destination.address.to_string();
    let path = fit(
        &path,
        look.typo.regular,
        look.typo.sz(12),
        look.px(420.0),
        1,
    );
    let name = words(look, destination.name.as_str(), 16, Weight::Bold, color);
    let path = words(look, path, 12, Weight::Plain, muted).width(Length::Fill);
    let line = |parts: Vec<Element<'a, Message>>| {
        row(parts)
            .push(state_word(app, look, one))
            .spacing(look.gap(12.0))
            .align_y(Vertical::Center)
    };
    let head: Element<'a, Message> = if narrow {
        let first = line(vec![name.width(Length::Fill).into()]);
        column![first, path].spacing(look.gap(4.0)).into()
    } else {
        line(vec![name.into(), path.into()]).into()
    };

    let block = column![head, facts(app, look, status, one, narrow)]
        .push(problem(app, look, status, one))
        .extend(gone(app, look, one, narrow))
        .extend(different(app, look, one, narrow))
        .extend(upheavals(look, one, narrow))
        .extend(missing(app, look, one, narrow))
        .extend(not_copied(look, one, narrow))
        .push(locked(app, look, one))
        .push(agreed(app, look, status, one))
        .push(actions(app, look, status, one))
        .push(why_no_room(app, look, status, one))
        .spacing(look.gap(14.0));
    pieces::paper(look, block).width(Length::Fill).into()
}

fn state_word<'a>(app: &App, look: &Look, one: &DestinationStatus) -> Element<'a, Message> {
    let (sign, key) = disks::state(app, one);
    let fill = match sign {
        Sign::Tick | Sign::Arrow | Sign::Glass | Sign::Plus => look.safe,
        Sign::Pause => look.calm,
        Sign::Mark => look.warning,
        Sign::Cross => look.error,
    };
    Press::new(
        words(look, t(key), 12, Weight::Bold, look.on(fill)),
        move |frame, _| shape::rounded(frame, frame.height() / 2.0, fill),
    )
    .height(look.px(24.0))
    .padding(Padding::from([0.0, look.px(10.0)]))
    .into()
}

/// What is known about one thing, and the numbers that go with it.
struct Fact {
    label: &'static str,
    value: String,
    note: Option<String>,
    /// It calls for a look.
    warns: bool,
}

impl Fact {
    fn new(label: &'static str, value: impl Into<String>) -> Self {
        Self {
            label,
            value: value.into(),
            note: None,
            warns: false,
        }
    }

    fn note(self, note: impl Into<String>) -> Self {
        Self {
            note: Some(note.into()),
            ..self
        }
    }
}

fn facts<'a>(
    app: &App,
    look: &Look,
    status: &Status,
    one: &DestinationStatus,
    narrow: bool,
) -> Element<'a, Message> {
    // Four side by side in the window of the design, two in a narrow one.
    let width = look.px(if narrow { 200.0 } else { 236.0 });
    let facts = [
        last_copy(app, one),
        last_test(app, status, one),
        last_check(app, status, one),
        next_copy(app, status, one),
        room_left(app, status, one),
        disk(app, one),
        sheet(app, one),
        last_error(app, status, one),
    ];
    let cells = facts.map(|fact| {
        container(pieces::fact(
            look,
            t(fact.label),
            fact.value,
            fact.note,
            fact.warns,
        ))
        .width(width)
        .into()
    });
    row(cells)
        .spacing(look.gap(16.0))
        .wrap()
        .vertical_spacing(look.gap(12.0))
        .into()
}

fn last_copy(app: &App, one: &DestinationStatus) -> Fact {
    let Some((at, copy)) = &one.last_copy else {
        return Fact::new("fact_copy", t("never"));
    };
    let numbers = format!("{}, {}", count("files", copy.files), size_of(copy.bytes));
    Fact::new("fact_copy", date::ago(*at, &app.now)).note(numbers)
}

fn last_test(app: &App, status: &Status, one: &DestinationStatus) -> Fact {
    let last = status
        .history
        .last_success(&one.destination.id, Job::RestoreTest);
    let Some((ended, Outcome::Tested(test))) = last.map(|entry| (entry.ended, &entry.outcome))
    else {
        return Fact::new("fact_test", t("never"));
    };
    let mut parts = vec![count("test_files", test.files)];
    // They add up to the first number, except the last one.
    let numbers = [
        ("test_compared", test.compared),
        ("test_different", test.different.len() as u64),
        ("test_changed", test.changed_since()),
        ("test_recent", test.recent),
        ("test_oldest", test.from_oldest),
    ];
    let known = numbers.into_iter().filter(|(_, number)| *number > 0);
    parts.extend(known.map(|(key, number)| count(key, number)));
    Fact::new("fact_test", date::ago(ended, &app.now)).note(parts.join(", "))
}

fn last_check(app: &App, status: &Status, one: &DestinationStatus) -> Fact {
    let id = &one.destination.id;
    let Some(at) = one.last_read_check else {
        return Fact::new("fact_check", t("never"));
    };
    let read = due::parts_read(id, &status.history, &app.now);
    let note = t_with(
        &format!("check_read_{}", if read < 2 { "one" } else { "many" }),
        &[("n", &read.to_string()), ("parts", &PARTS.to_string())],
    );
    Fact::new("fact_check", date::ago(at, &app.now)).note(note)
}

/// Can a pass try this disk? It mounts what nobody mounted, and calls a server whatever
/// it said the last time.
fn is_plugged_in(app: &App, one: &DestinationStatus) -> bool {
    let id = &one.destination.id;
    one.destination.address.server().is_some()
        || app.is_here(id)
        || app.around.standing.get(id) == Some(&Standing::Plugged)
}

fn next_copy(app: &App, status: &Status, one: &DestinationStatus) -> Fact {
    let is_dead = state::timer_is_dead(status);
    let is_there = is_plugged_in(app, one);
    let is_due = one.next_copy.is_none_or(|day| day <= app.now.date());
    if let Some(since) = status.put_off.get(&one.destination.id) {
        let latest = since.saturating_add(due::LONGEST_GAME);
        let when = latest.map_or_else(|_| String::new(), |at| date::clock(at, &app.now));
        return Fact::new("fact_next", t("next_game"))
            .note(t_with("next_game_note", &[("when", &when)]));
    }
    let next = match one.next_copy {
        _ if !status.settings.automatic || status.timer == TimerState::Unsupported => {
            "next_by_hand"
        }
        _ if is_dead => "next_repair",
        Some(_) if !is_due => "tomorrow",
        Some(_) if is_there => "next_hour",
        None if is_there && one.verdict.days == 0 && one.last_copy.is_some() => "next_if_plugged",
        None if is_there => "next_hour",
        _ => "next_plugged",
    };
    Fact {
        warns: next == "next_repair",
        ..Fact::new("fact_next", t(next))
    }
}

fn room_left(app: &App, status: &Status, one: &DestinationStatus) -> Fact {
    let id = &one.destination.id;
    let Some(space) = app.around.space.get(id) else {
        return Fact::new(
            "fact_free",
            t(match one.destination.address {
                Address::Folder { .. } => "free_unknown",
                // Nobody could ask it.
                Address::Server { .. } if one.verdict.reason.is_some() || !app.is_here(id) => {
                    "free_unknown_yet"
                }
                Address::Server { .. } => "free_unknown_server",
            }),
        );
    };
    let fact = Fact::new("fact_free", size_of(space.free));
    // The room that was made is worth a word for a while.
    let made = status.history.last_success(id, Job::Cleaning);
    let made = made.filter(|made| due::days_since(made.ended, &app.now) <= 14);
    if let Some((
        made,
        Outcome::Cleaned {
            bytes: Some(bytes), ..
        },
    )) = made.map(|made| (made, &made.outcome))
    {
        let vars = [
            ("size", size_of(*bytes)),
            ("when", date::ago(made.ended, &app.now)),
        ];
        let vars = vars.each_ref().map(|(name, value)| (*name, value.as_str()));
        return fact.note(t_with("room_made", &vars));
    }
    if !app.is_here(id) {
        return fact.note(t("free_seen"));
    }
    match room::days_left(&status.history, id, *space, &app.now) {
        Some(days) => Fact {
            warns: days < room::SOON,
            ..fact.note(state::room(days))
        },
        None if space.usable() == 0 => Fact {
            warns: true,
            ..fact.note(state::room(0))
        },
        None => fact,
    }
}

fn disk(app: &App, one: &DestinationStatus) -> Fact {
    let kind = t(match one.destination.disk {
        _ if one.destination.address.server().is_some() => "disk_server",
        DiskKind::AlwaysPlugged => "disk_fixed",
        DiskKind::Removable => "disk_removable",
    });
    let label = match one.destination.address {
        Address::Folder { .. } => "fact_kind",
        Address::Server { .. } => "fact_place",
    };
    let fact = Fact::new(label, kind);
    let is_here = app.is_here(&one.destination.id);
    match app.around.standing.get(&one.destination.id) {
        Some(Standing::Plugged) => return fact.note(t("disk_plugged")),
        Some(Standing::Locked) => return fact.note(t("disk_locked")),
        _ => {}
    }
    match one.last_seen {
        Some(at) if !is_here => {
            let when = date::ago(at, &app.now);
            let key = match one.destination.address {
                Address::Folder { .. } => "disk_away",
                Address::Server { .. } => "server_away",
            };
            fact.note(t_with(key, &[("when", &when)]))
        }
        Some(at) => fact.note(t_with("disk_seen", &[("when", &date::ago(at, &app.now))])),
        None => fact,
    }
}

fn sheet(app: &App, one: &DestinationStatus) -> Fact {
    let at = practice::last_proof(&one.destination);
    let when = date::ago(at, &app.now);
    Fact::new("fact_sheet", t_with("sheet_proven", &[("when", &when)]))
}

fn last_error(app: &App, status: &Status, one: &DestinationStatus) -> Fact {
    match status.history.last_failure(&one.destination.id) {
        Some((entry, failure)) => {
            Fact::new("fact_error", date::ago(entry.ended, &app.now)).note(explain(failure).what)
        }
        None => Fact::new("fact_error", t("none")),
    }
}

/// Why the state is not green, and what to do.
fn problem<'a>(
    app: &App,
    look: &Look,
    status: &Status,
    one: &DestinationStatus,
) -> Option<Element<'a, Message>> {
    let failure = one.verdict.reason.as_ref()?;
    let explanation = state::explain_for(status, failure);
    let color = match one.verdict.state {
        State::Failed => look.error,
        _ => look.warning,
    };
    let lines = column![
        words(
            look,
            explanation.what,
            13,
            Weight::Bold,
            look.text_in(color, look.surface)
        ),
        words(
            look,
            explanation.todo,
            13,
            Weight::Plain,
            look.text_in(look.heading, look.surface)
        ),
    ]
    .spacing(look.gap(3.0));
    // A command is to be run, and everything else to be reported.
    let command = matches!(failure, Failure::NotAllowed { .. })
        .then_some(explanation.detail)
        .flatten()
        .map(|command| ("copy_command", command));
    let copy = command.or_else(|| Some(("copy_details", report(status, one, failure)?)));
    let copy = copy.map(|(label, text)| {
        let message = Some(Message::CopyText(text));
        pieces::button_on(look, t(label), message, look.surface)
    });
    // Only the user has the other copy of this password.
    let retype = matches!(failure, Failure::PasswordMissing | Failure::WrongPassword).then(|| {
        pieces::button_on(
            look,
            t("type_password"),
            Some(SheetMessage::Load(one.destination.id.clone()).into()),
            look.surface,
        )
    });
    // One disk is not enough once it is suspect.
    let another = matches!(
        failure,
        Failure::Damaged { .. }
            | Failure::Different { .. }
            | Failure::DiskFull
            | Failure::NoReserve { .. }
    )
    .then(|| {
        pieces::button_on(
            look,
            t("destination_add"),
            Some(CopiesMessage::AddDestination.into()),
            look.surface,
        )
    });
    let id = &one.destination.id;
    let of_server = match failure {
        Failure::KeyRefused { .. } => Some(("server_copy_line", ServerMessage::CopyLine)),
        Failure::ServerChanged => Some(("server_look", ServerMessage::Compare(id.clone()))),
        _ => None,
    };
    let stranger = app.home.stranger.as_ref().filter(|one| one.id == *id);
    let of_server = of_server.filter(|_| stranger.is_none());
    let of_server = of_server.map(|(label, message)| {
        pieces::button_on(look, t(label), Some(message.into()), look.surface)
    });
    let stranger = stranger.map(|one| server::stranger(app, look, one));
    let buttons = row![]
        .push(of_server)
        .push(another)
        .push(copy)
        .push(retype)
        .spacing(look.gap(8.0))
        .wrap()
        .vertical_spacing(look.gap(8.0));
    let all = column![lines, buttons].push(stranger);
    Some(all.spacing(look.gap(8.0)).into())
}

/// Why the buttons of an encrypted disk do nothing.
fn locked<'a>(app: &App, look: &Look, one: &DestinationStatus) -> Option<Element<'a, Message>> {
    let is_locked = app.around.standing.get(&one.destination.id) == Some(&Standing::Locked);
    let is_told = one.verdict.reason == Some(Failure::DiskLocked);
    (is_locked && !is_told).then(|| {
        let color = look.text_in(look.heading, look.surface);
        words(look, t("disk_locked_what"), 13, Weight::Plain, color).into()
    })
}

/// The error on the screen with its date, its disk and its task. Waiting for a
/// disk is no error.
fn report(status: &Status, one: &DestinationStatus, failure: &Failure) -> Option<String> {
    let id = &one.destination.id;
    let is_it =
        |entry: &&Entry| matches!(&entry.outcome, Outcome::Failed(other) if other == failure);
    let entry = status.history.of(id).find(is_it)?;
    (!failure.is_wait()).then(|| state::details(&one.destination, entry, failure))
}

/// Something to know about the copies: what, what to do, and the buttons that
/// answer it.
fn remark<'a>(
    look: &Look,
    narrow: bool,
    what: String,
    todo: &str,
    actions: Vec<(&str, Message)>,
) -> Element<'a, Message> {
    let color = look.text_in(look.warning, look.surface);
    let plain = look.text_in(look.heading, look.surface);
    let texts = column![
        words(look, what, 13, Weight::Bold, color),
        words(look, t(todo), 13, Weight::Plain, plain),
    ]
    .spacing(look.gap(3.0))
    .width(Length::Fill);
    let buttons = actions.into_iter().map(|(label, message)| {
        pieces::button_on(look, t(label), Some(message), look.surface).into()
    });
    if narrow {
        let buttons = row(buttons).spacing(look.gap(8.0));
        return column![texts, buttons.wrap()].spacing(look.gap(8.0)).into();
    }
    row![texts]
        .extend(buttons)
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center)
        .into()
}

/// The copies that disappeared from the disk.
fn gone<'a>(
    app: &App,
    look: &Look,
    one: &DestinationStatus,
    narrow: bool,
) -> Option<Element<'a, Message>> {
    let first = one.gone.first()?;
    let numbers = one.gone.iter().map(|one| one.snapshot.clone()).collect();
    let accept = CopiesMessage::AcceptGone(numbers).into();
    let day = |at: Timestamp| {
        let zone = app.now.time_zone().clone();
        at.to_zoned_datetime(zone).date()
    };
    let (from, to) = (day(first.made), one.gone.last().map(|last| day(last.made)));
    let today = app.now.date();
    let when = match to.filter(|to| *to != from) {
        Some(to) => t_with(
            "gone_between",
            &[
                ("from", &date::day(from, today)),
                ("to", &date::day(to, today)),
            ],
        ),
        None => t_with("gone_on", &[("day", &date::day(from, today))]),
    };
    let what = format!("{}, {when}", state::gone(one.gone.len()));
    let buttons = vec![("gone_accept", accept)];
    Some(remark(look, narrow, what, "gone_todo", buttons))
}

/// The files that changed on this computer while their dates did not.
fn different<'a>(
    app: &App,
    look: &Look,
    one: &DestinationStatus,
    narrow: bool,
) -> Vec<Element<'a, Message>> {
    let of = |file: &Different| {
        let take = HomeMessage::TakeBack {
            destination: one.destination.id.clone(),
            snapshot: file.snapshot.clone(),
            path: file.path.clone(),
        };
        let accept = CopiesMessage::AcceptChange(file.path.clone()).into();
        let buttons = vec![("different_take", take.into()), ("normal", accept)];
        let buttons = if app.home.is_rescuing() {
            Vec::new()
        } else {
            buttons
        };
        remark(
            look,
            narrow,
            state::different(&file.path),
            "different_todo",
            buttons,
        )
    };
    one.different.iter().map(of).collect()
}

/// The folders chosen since the last copy.
fn not_copied<'a>(look: &Look, one: &DestinationStatus, narrow: bool) -> Vec<Element<'a, Message>> {
    let of = |path: &String| {
        let what = t_with("state_not_copied", &[("name", folder_name(path))]);
        remark(look, narrow, what, "not_copied_todo", Vec::new())
    };
    one.verdict.not_copied.iter().map(of).collect()
}

/// What the last copy does not hold, the worst first: files that disappeared,
/// folders, and files that could not be read.
fn missing<'a>(
    app: &App,
    look: &Look,
    one: &DestinationStatus,
    narrow: bool,
) -> Vec<Element<'a, Message>> {
    let Some((_, copy)) = &one.last_copy else {
        return Vec::new();
    };
    let mut lines: Vec<Element<'a, Message>> = Vec::new();
    for drop in &copy.drops {
        let accept = CopiesMessage::AcceptDrop(drop.path.clone()).into();
        let action = vec![("normal", accept)];
        lines.push(remark(look, narrow, state::drop(drop), "drop_todo", action));
    }
    for path in &copy.nothing_from {
        let what = state::nothing_from(path, copy.game_at(path));
        lines.push(remark(look, narrow, what, "nothing_from_todo", Vec::new()));
    }
    for path in &copy.missing {
        let what = t_with("missing_folder", &[("path", path)]);
        let remove = CopiesMessage::RemoveFolder(path.into()).into();
        let action = vec![("missing_folder_remove", remove)];
        lines.push(remark(look, narrow, what, "missing_folder_todo", action));
    }
    if copy.unread_count > 0 {
        lines.push(unread(app, look, one, copy));
    }
    lines
}

/// The folders where most files changed at once, with the way to the last copy
/// before that.
fn upheavals<'a>(look: &Look, one: &DestinationStatus, narrow: bool) -> Vec<Element<'a, Message>> {
    let of = |upheaval: &Upheaval| {
        let see = HomeMessage::See {
            destination: one.destination.id.clone(),
            snapshot: upheaval.before.clone(),
            folder: upheaval.path.clone(),
        };
        let accept = CopiesMessage::AcceptUpheaval(upheaval.path.clone());
        let buttons = vec![("upheaval_before", see.into()), ("normal", accept.into())];
        let what = state::upheaval(upheaval);
        remark(look, narrow, what, "upheaval_todo", buttons)
    };
    let copy = one.last_copy.iter().flat_map(|(_, copy)| &copy.upheavals);
    copy.map(of).collect()
}

/// The files that could not be read, by reason, each group with its answers.
fn unread<'a>(
    app: &App,
    look: &Look,
    one: &DestinationStatus,
    copy: &Copy,
) -> Element<'a, Message> {
    let free = !matches!(app.activity, Activity::Running(_)) && app.home.asked.is_none();
    let again = HomeMessage::Ask(one.destination.id.clone(), Request::Do(Job::Copy));
    let again = (free && is_plugged_in(app, one)).then(|| again.into());
    let title = words(
        look,
        count("state_unread", copy.unread_count),
        13,
        Weight::Bold,
        look.text_in(look.warning, look.surface),
    );
    let title = row![
        title.width(Length::Fill),
        pieces::button_on(look, t("try_again"), again, look.surface),
    ]
    .spacing(look.gap(10.0))
    .align_y(Vertical::Center);
    let groups = by_reason(copy);
    let grouped = groups.iter().map(|group| group.files).sum();
    // Version 0.1.0 did not say why.
    let unknown = copy.unread_count.saturating_sub(grouped);
    let groups = groups.iter().map(|group| unread_group(app, look, group));
    column![title]
        .extend(groups)
        .push(unnamed(look, unknown))
        .spacing(look.gap(10.0))
        .into()
}

/// How many files are not on the list.
fn unnamed<'a>(look: &Look, files: u64) -> Option<Element<'a, Message>> {
    let muted = look.text_in(look.muted, look.surface);
    let what = || count("unread_unnamed", files);
    (files > 0).then(|| words(look, what(), 12, Weight::Plain, muted).into())
}

fn unread_group<'a>(app: &App, look: &Look, group: &ByReason<'_>) -> Element<'a, Message> {
    let ByReason {
        reason,
        named: files,
        files: number,
    } = group;
    let color = look.text_in(look.heading, look.surface);
    let muted = look.text_in(look.muted, look.surface);
    let key = match reason {
        Reason::NotAllowed => "unread_not_allowed",
        Reason::InUse => "unread_in_use",
        Reason::Damaged => "unread_damaged",
        Reason::Vanished | Reason::Other(_) => "unread_other",
    };
    let without_name = group.without_name();
    let mut todo = match reason {
        Reason::NotAllowed if without_name > 0 => t("unread_not_allowed_todo_folder").to_string(),
        Reason::NotAllowed => count("unread_not_allowed_todo", *number),
        _ => t(&format!("{key}_todo")).to_string(),
    };
    if let Reason::Other(said) = reason
        && !said.is_empty()
    {
        todo = format!("{} {todo}", t_with("system_says", &[("said", said)]));
    }
    let paths: Vec<String> = files.iter().map(|one| one.path.clone()).collect();
    let button = |key: &str, message: CopiesMessage| {
        pieces::button_on(look, t(key), Some(message.into()), look.surface)
    };
    let exclude = if files.len() > 1 {
        "exclude_all"
    } else {
        "exclude"
    };
    // Nothing can leave out a file whose name is not known.
    let exclude =
        (without_name == 0).then(|| button(exclude, CopiesMessage::ExcludeFiles(paths.clone())));
    let accept = CopiesMessage::AcceptUnread {
        files: paths,
        group: (without_name > 0).then(|| ((*reason).clone(), *number)),
    };
    let head = row![
        column![
            words(look, count(key, *number), 13, Weight::Plain, color),
            words(look, todo, 12, Weight::Plain, muted),
        ]
        .width(Length::Fill),
    ]
    .push(exclude)
    .push(button("normal", accept))
    .spacing(look.gap(8.0))
    .align_y(Vertical::Center);

    let limit = NAMED[app.home.more_unread.min(NAMED.len() - 1)];
    let names = files.iter().take(limit).map(|one| {
        let room = look.px(720.0);
        let path = fit(&one.path, look.typo.regular, look.typo.sz(12), room, 1);
        let path = words(look, path, 12, Weight::Plain, muted).width(Length::Fill);
        let alone = CopiesMessage::ExcludeFiles(vec![one.path.clone()]);
        let link = pieces::link(look, t("exclude"), 12, muted, Some(alone.into()));
        row![path]
            .push((*number > 1).then_some(link))
            .align_y(Vertical::Center)
            .into()
    });
    let more = files.len().saturating_sub(limit) as u64;
    let more = (more > 0).then(|| {
        let what = format!("{} ({})", t("show_names"), count("files_more", more));
        pieces::link(look, what, 12, muted, Some(HomeMessage::MoreUnread.into())).padding(FLUSH)
    });
    Column::new()
        .push(head)
        .extend(names)
        .push(more)
        .push(unnamed(look, without_name))
        .spacing(look.gap(2.0))
        .into()
}

fn actions<'a>(
    app: &App,
    look: &Look,
    status: &Status,
    one: &DestinationStatus,
) -> Element<'a, Message> {
    let is_there = is_plugged_in(app, one);
    let free = !matches!(app.activity, Activity::Running(_)) && app.home.asked.is_none();
    let free = free && is_there;
    let id = &one.destination.id;
    let has_copy = one.last_copy.is_some();
    let button = |key: &str, message: Option<Message>| {
        pieces::button_on(look, t(key), message, look.surface)
    };
    let standing = app.around.standing.get(id);
    let ask = |key: &str, request: Request, possible: bool| {
        let message = HomeMessage::Ask(id.clone(), request).into();
        let button = button(key, (free && possible).then_some(message));
        let what = match standing {
            _ if is_there => t_with(&format!("{key}_what"), &[("parts", &PARTS.to_string())]),
            Some(Standing::Locked) => t("disk_locked_first").to_string(),
            _ => t("disk_first").to_string(),
        };
        pieces::with_tip(look, button, what)
    };
    let mount = (standing == Some(&Standing::Plugged)).then(|| {
        let is_mounting = app.home.mounting.as_ref() == Some(id);
        let key = if is_mounting { "mounting" } else { "mount" };
        let message = (app.home.mounting.is_none()).then(|| HomeMessage::Mount(id.clone()).into());
        pieces::with_tip(look, button(key, message), t("mount_what").to_string())
    });
    let can_eject = one.destination.disk == DiskKind::Removable && one.destination.volume.is_some();
    let eject = can_eject.then(|| ask("copy_and_eject", Request::CopyAndEject, true));
    // The error of today has its own button, under what to do about it.
    let last = status.history.last_failure(id);
    let error = last.filter(|(_, failure)| one.verdict.reason.as_ref() != Some(*failure));
    let details = error.map(|(entry, failure)| {
        let details = state::details(&one.destination, entry, failure);
        button("copy_error", Some(Message::CopyText(details)))
    });
    let checks = [
        ask("test_now", Request::Do(Job::RestoreTest), has_copy),
        ask("check_now", Request::Do(Job::ReadCheck), has_copy),
        button("sheet_open", Some(SheetMessage::Load(id.clone()).into())).into(),
    ];
    row![]
        .push(mount)
        .push(ask("copy_now", Request::Do(Job::Copy), true))
        .push(eject)
        .extend(checks)
        .push(make_room(app, look, status, one))
        .push(details)
        .spacing(look.gap(8.0))
        .wrap()
        .vertical_spacing(look.gap(8.0))
        .into()
}

/// The way to remove old copies, or why there is none now.
fn make_room<'a>(
    app: &App,
    look: &Look,
    status: &Status,
    one: &DestinationStatus,
) -> Element<'a, Message> {
    let is_free = !matches!(app.activity, Activity::Running(_)) && app.home.asked.is_none();
    let refusal = no_room(app, status, one);
    let is_possible = is_free && refusal.is_none();
    let look_at = CleaningMessage::Look(one.destination.id.clone());
    let message = is_possible.then(|| look_at.into());
    let button = pieces::button_on(look, t("make_room"), message, look.surface);
    let what = refusal.unwrap_or_else(|| t("make_room_what").to_string());
    pieces::with_tip(look, button, what)
}

/// Why no old copies can be removed from this disk now.
fn no_room(app: &App, status: &Status, one: &DestinationStatus) -> Option<String> {
    let id = &one.destination.id;
    if status.cleaning.contains_key(id) {
        return Some(t("make_room_already").to_string());
    }
    if !app.is_here(id) {
        let key = if one.destination.address.server().is_some() {
            "server_first"
        } else if is_plugged_in(app, one) {
            "make_room_mount"
        } else {
            "disk_first"
        };
        return Some(t(key).to_string());
    }
    let too_old = app.restic_too_old(id);
    let held = || {
        Some(match app.obstacle(id)? {
            // The other words lead to the page this stands on.
            Obstacle::Gone => t("obstacle_gone_here"),
            held => obstacle(held),
        })
    };
    too_old.or_else(|| held().map(str::to_string))
}

/// The same in sight, since a button that does nothing explains itself to a mouse only.
/// Not for a disk that is away, where no button does anything, nor under what was agreed.
fn why_no_room<'a>(
    app: &App,
    look: &Look,
    status: &Status,
    one: &DestinationStatus,
) -> Option<Element<'a, Message>> {
    let is_told = status.cleaning.contains_key(&one.destination.id) || one.last_copy.is_none();
    let why = no_room(app, status, one).filter(|_| !is_told && is_plugged_in(app, one))?;
    let muted = look.text_in(look.muted, look.surface);
    let text = about(t("make_room"), &lower_first(&why));
    Some(words(look, text, 12, Weight::Plain, muted).into())
}

/// The copies that are to go from this disk. With one such disk the banner says it.
fn agreed<'a>(
    app: &App,
    look: &Look,
    status: &Status,
    one: &DestinationStatus,
) -> Option<Element<'a, Message>> {
    let agreed = status.cleaning.get(&one.destination.id)?;
    let ink = look.text_in(look.heading, look.surface);
    let line = || cleaning::agreed(app, look, &one.destination, agreed, t("make_room"), ink);
    (status.agreed().count() > 1).then(line)
}

/// The timer that starts everything. Nobody hears of a dead one otherwise.
fn automatic<'a>(app: &App, look: &Look, status: &Status, fill: Color) -> Element<'a, Message> {
    let settings = &status.settings;
    let dead = state::timer_is_dead(status);
    let last = status.last_pass.map_or_else(
        || t("pass_never").to_string(),
        |at| t_with("pass_last", &[("when", &date::ago(at, &app.now))]),
    );
    let what = match timer(status.timer, settings.automatic) {
        Some(problem) => problem.to_string(),
        None if !settings.automatic => t("automatic_off").to_string(),
        None if dead => t("timer_silent").to_string(),
        None => t("automatic_on").to_string(),
    };
    let supported = status.timer != TimerState::Unsupported;
    let repair = (dead && supported).then(|| {
        let message = Some(CopiesMessage::Repair.into());
        pieces::button_on(look, t("repair"), message, look.surface)
    });
    let weight = if dead { Weight::Bold } else { Weight::Plain };
    let lines = column![
        words(look, what, 13, weight, look.on(fill)),
        words(look, last, 12, Weight::Plain, look.quiet_on(fill)),
    ]
    .spacing(look.gap(2.0))
    .width(Length::Fill);
    let close = HomeMessage::Panel(Panel::Proof).into();
    row![lines]
        .push(repair)
        .push(pieces::link(
            look,
            t("close"),
            13,
            look.on(fill),
            Some(close),
        ))
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center)
        .into()
}
