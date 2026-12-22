//! The facts behind the sentence of the banner: every copy, test and check,
//! with its date, and what can be done now.

use super::folders;
use super::pieces::{self, Weight, words};
use crate::app::copies::CopiesMessage;
use crate::app::home::{HomeMessage, Panel};
use crate::app::sheet::SheetMessage;
use crate::app::{App, Message};
use crate::engine::Failure;
use crate::engine::due::State;
use crate::engine::history::{Copy, Outcome, Task as Job};
use crate::engine::progress::Activity;
use crate::engine::repository::PARTS;
use crate::engine::settings::DiskKind;
use crate::engine::status::{DestinationStatus, Status};
use crate::i18n::{t, t_with};
use crate::ui::fit::fit;
use crate::ui::{Look, Press, shape};
use crate::wording::amount::{count, number, size as size_of};
use crate::wording::state::{self, last_name};
use crate::wording::{date, explain, timer};
use iced::alignment::Vertical;
use iced::widget::{Column, column, container, row, scrollable, space};
use iced::{Element, Length, Padding, Size};

/// How many unread files are listed. The button copies all their names.
const NAMED: usize = 12;

pub fn view<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    let narrow = folders::is_narrow(look, size);
    let side = folders::side(look, size);
    let Some(status) = app.status() else {
        return pieces::page(look, space());
    };
    let heading = look.text_in(look.heading, look.ground);
    let title = row![
        words(look, t("proof_title"), 19, Weight::Bold, heading).width(Length::Fill),
        pieces::button_on(
            look,
            t("back"),
            Some(HomeMessage::Panel(Panel::Proof).into()),
            look.ground
        ),
    ]
    .align_y(Vertical::Center);
    let blocks = status
        .destinations
        .iter()
        .map(|one| destination(app, look, status, one, narrow));
    let content = column![title]
        .extend(blocks)
        .push(automatic(app, look, status))
        .spacing(look.gap(14.0))
        .padding(Padding {
            top: look.gap(24.0),
            right: side,
            bottom: look.gap(24.0),
            left: side,
        });
    pieces::page(
        look,
        scrollable(content)
            .height(Length::Fill)
            .style(pieces::scroll_style(look)),
    )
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
    let path = destination.path.display().to_string();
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
            .push(state_word(look, one))
            .spacing(look.gap(12.0))
            .align_y(Vertical::Center)
    };
    let head: Element<'a, Message> = if narrow {
        let first = line(vec![name.width(Length::Fill).into()]);
        column![first, path].spacing(look.gap(4.0)).into()
    } else {
        line(vec![name.into(), path.into()]).into()
    };

    let block = column![head, facts(app, look, status, one)]
        .push(problem(look, one))
        .extend(missing(look, one))
        .extend(not_copied(look, one))
        .push(actions(app, look, one))
        .spacing(look.gap(14.0));
    pieces::paper(look, block).width(Length::Fill).into()
}

fn state_word<'a>(look: &Look, one: &DestinationStatus) -> Element<'a, Message> {
    let (key, fill) = match one.verdict.state {
        State::UpToDate if one.needs_attention() => ("word_look", look.warning),
        State::UpToDate => ("word_up_to_date", look.safe),
        State::Waiting => ("word_waiting", look.calm),
        State::Late => ("word_late", look.warning),
        State::Failed => ("word_failed", look.error),
    };
    Press::new(
        words(look, t(key), 12, Weight::Bold, look.on(fill)),
        move |frame, _| shape::rounded(frame, frame.height() / 2.0, fill),
    )
    .height(look.px(24.0))
    .padding(Padding::from([0.0, look.px(10.0)]))
    .into()
}

fn facts<'a>(
    app: &App,
    look: &Look,
    status: &Status,
    one: &DestinationStatus,
) -> Element<'a, Message> {
    let id = &one.destination.id;
    let never = || t("never").to_string();
    let ago = |at| date::ago(at, &app.now);
    let copy = one.last_copy.as_ref().map_or_else(never, |(at, copy)| {
        format!(
            "{}, {}, {}",
            ago(*at),
            count("files", copy.files),
            size_of(copy.bytes)
        )
    });
    let next = match one.next_copy {
        None => t("next_plugged").to_string(),
        Some(_) if !status.settings.automatic => t("next_by_hand").to_string(),
        Some(day) if day <= app.now.date() => t("next_hour").to_string(),
        Some(_) => t("tomorrow").to_string(),
    };
    let last = |task| {
        status
            .history
            .last_success(id, task)
            .map(|entry| (ago(entry.ended), &entry.outcome))
    };
    let test = match last(Job::RestoreTest) {
        Some((when, Outcome::Tested(test))) => format!(
            "{when}, {}",
            t_with(
                "test_result",
                &[
                    ("files", &count("files", test.files)),
                    ("compared", &number(test.compared)),
                ],
            )
        ),
        _ => never(),
    };
    let check = match last(Job::ReadCheck) {
        Some((when, Outcome::Checked { part })) => format!(
            "{when}, {}",
            t_with(
                "check_result",
                &[("part", &part.to_string()), ("parts", &PARTS.to_string())],
            )
        ),
        _ => never(),
    };
    let free = app
        .around
        .free
        .get(id)
        .map_or_else(|| t("free_unknown").to_string(), |free| size_of(*free));
    let kind = t(match one.destination.disk {
        DiskKind::AlwaysPlugged => "disk_fixed",
        DiskKind::Removable => "disk_removable",
    });

    let cell = |key: &str, value: String| {
        container(pieces::fact(look, t(key), value))
            .width(look.px(300.0))
            .into()
    };
    row([
        cell("fact_copy", copy),
        cell("fact_next", next),
        cell("fact_kind", kind.to_string()),
        cell("fact_test", test),
        cell("fact_check", check),
        cell("fact_free", free),
    ])
    .spacing(look.gap(16.0))
    .wrap()
    .vertical_spacing(look.gap(12.0))
    .into()
}

/// Why the state is not green, and what to do.
fn problem<'a>(look: &Look, one: &DestinationStatus) -> Option<Element<'a, Message>> {
    let failure = one.verdict.reason.as_ref()?;
    let explanation = explain(failure);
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
    let copy = explanation.detail.map(|detail| {
        pieces::button_on(
            look,
            t("copy_details"),
            Some(Message::CopyText(detail)),
            look.surface,
        )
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
        Failure::Damaged { .. } | Failure::Different { .. } | Failure::DiskFull
    )
    .then(|| {
        pieces::button_on(
            look,
            t("destination_add"),
            Some(CopiesMessage::AddDestination.into()),
            look.surface,
        )
    });
    let buttons = row![]
        .push(another)
        .push(copy)
        .push(retype)
        .spacing(look.gap(8.0))
        .wrap()
        .vertical_spacing(look.gap(8.0));
    Some(column![lines, buttons].spacing(look.gap(8.0)).into())
}

/// Something to know about the last copy: what, what to do, and a button that
/// does it.
fn remark<'a>(
    look: &Look,
    what: String,
    todo: &str,
    action: Option<(&str, Message)>,
) -> Element<'a, Message> {
    let color = look.text_in(look.warning, look.surface);
    let plain = look.text_in(look.heading, look.surface);
    let texts = column![
        words(look, what, 13, Weight::Bold, color),
        words(look, t(todo), 13, Weight::Plain, plain),
    ]
    .spacing(look.gap(3.0))
    .width(Length::Fill);
    let button = action
        .map(|(label, message)| pieces::button_on(look, t(label), Some(message), look.surface));
    row![texts]
        .push(button)
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center)
        .into()
}

/// The folders chosen since the last copy.
fn not_copied<'a>(look: &Look, one: &DestinationStatus) -> Vec<Element<'a, Message>> {
    let of = |path: &String| {
        let what = t_with("state_not_copied", &[("name", last_name(path))]);
        remark(look, what, "not_copied_todo", None)
    };
    one.verdict.not_copied.iter().map(of).collect()
}

/// What the last copy does not hold, the worst first: files that disappeared,
/// folders, and files that could not be read.
fn missing<'a>(look: &Look, one: &DestinationStatus) -> Vec<Element<'a, Message>> {
    let Some((_, copy)) = &one.last_copy else {
        return Vec::new();
    };
    let mut lines: Vec<Element<'a, Message>> = Vec::new();
    for drop in &copy.drops {
        let accept = CopiesMessage::AcceptDrop(drop.path.clone()).into();
        let action = Some(("drop_accept", accept));
        lines.push(remark(look, state::drop(drop), "drop_todo", action));
    }
    for path in &copy.nothing_from {
        let what = state::nothing_from(path);
        lines.push(remark(look, what, "nothing_from_todo", None));
    }
    for path in &copy.missing {
        let what = t_with("missing_folder", &[("path", path)]);
        let remove = CopiesMessage::RemoveFolder(path.into()).into();
        let action = Some(("missing_folder_remove", remove));
        lines.push(remark(look, what, "missing_folder_todo", action));
    }
    if copy.unread_count > 0 {
        lines.push(unread(look, copy));
    }
    lines
}

fn unread<'a>(look: &Look, copy: &Copy) -> Element<'a, Message> {
    let color = look.text_in(look.warning, look.surface);
    let muted = look.text_in(look.muted, look.surface);
    let title = row![
        column![
            words(
                look,
                count("state_unread", copy.unread_count),
                13,
                Weight::Bold,
                color
            ),
            words(
                look,
                t("unread_todo"),
                13,
                Weight::Plain,
                look.text_in(look.heading, look.surface)
            ),
        ]
        .spacing(look.gap(3.0))
        .width(Length::Fill),
        pieces::button_on(
            look,
            t("copy_names"),
            Some(Message::CopyText(copy.unread.join("\n"))),
            look.surface,
        ),
    ]
    .spacing(look.gap(10.0))
    .align_y(Vertical::Center);
    let names = copy.unread.iter().take(NAMED).map(|path| {
        let path = fit(path, look.typo.regular, look.typo.sz(12), look.px(900.0), 1);
        words(look, path, 12, Weight::Plain, muted).into()
    });
    let more = copy.unread_count.saturating_sub(NAMED as u64);
    Column::new()
        .push(title)
        .extend(names)
        .push((more > 0).then(|| words(look, count("files_more", more), 12, Weight::Plain, muted)))
        .spacing(look.gap(4.0))
        .into()
}

fn actions<'a>(app: &App, look: &Look, one: &DestinationStatus) -> Element<'a, Message> {
    let free = !matches!(app.activity, Activity::Running(_)) && app.home.asked.is_none();
    let id = &one.destination.id;
    let has_copy = one.last_copy.is_some();
    let ask = |key: &str, job: Job, possible: bool| {
        pieces::button_on(
            look,
            t(key),
            (free && possible).then(|| HomeMessage::Ask(id.clone(), job).into()),
            look.surface,
        )
        .into()
    };
    row([
        ask("copy_now", Job::Copy, true),
        ask("test_now", Job::RestoreTest, has_copy),
        ask("check_now", Job::ReadCheck, has_copy),
        pieces::button_on(
            look,
            t("sheet_open"),
            Some(SheetMessage::Load(id.clone()).into()),
            look.surface,
        )
        .into(),
    ])
    .spacing(look.gap(8.0))
    .wrap()
    .vertical_spacing(look.gap(8.0))
    .into()
}

/// The timer that starts everything. Nobody hears of a dead one otherwise.
fn automatic<'a>(app: &App, look: &Look, status: &Status) -> Element<'a, Message> {
    let settings = &status.settings;
    let dead = state::timer_is_dead(status, &app.now);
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
    let color = if dead {
        look.text_in(look.warning, look.surface)
    } else {
        look.text_in(look.heading, look.surface)
    };
    let supported = status.timer != crate::engine::schedule::TimerState::Unsupported;
    let repair = (dead && supported).then(|| {
        pieces::button_on(
            look,
            t("repair"),
            Some(CopiesMessage::Repair.into()),
            look.surface,
        )
    });
    let lines = column![
        words(look, what, 13, Weight::Bold, color),
        words(
            look,
            last,
            12,
            Weight::Plain,
            look.text_in(look.muted, look.surface)
        ),
    ]
    .spacing(look.gap(3.0))
    .width(Length::Fill);
    pieces::paper(
        look,
        row![lines]
            .push(repair)
            .spacing(look.gap(10.0))
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .into()
}
