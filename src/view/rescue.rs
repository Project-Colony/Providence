//! The button on the right of the folders, which is also the progress of a restore
//! and the way to its result, and the words under it.

use super::cleaning;
use super::folders::{button_width, has_lost_all};
use super::pieces::{self, LINK, Weight, words};
use crate::app::day::{DayMessage, Weight as Weighed};
use crate::app::home::HomeMessage;
use crate::app::put_back::PutBackMessage;
use crate::app::rescue::{Doubt, Rescue};
use crate::app::trace::TraceMessage;
use crate::app::{App, Message};
use crate::engine::difference::Change;
use crate::engine::put_back::Summary;
use crate::engine::repository::NodeKind;
use crate::i18n::{t, t_with};
use crate::ui::fit::{fit, measure};
use crate::ui::look::mix;
use crate::ui::{Look, Press, shape};
use crate::wording::amount::{count, number as in_digits, percent};
use crate::wording::date;
use iced::alignment::Horizontal;
use iced::widget::{Column, column, container, row, space};
use iced::{Element, Length, Padding, Point};

/// The room of the words under the button in a narrow window, whatever they are:
/// the timeline must not move when a folder is ticked.
pub fn below_when_narrow(app: &App, look: &Look, room: f32) -> f32 {
    let lines = match app.home.rescue {
        // It must be read before anything else.
        _ if app.home.cleaning.is_some() => 4.0,
        Rescue::Unsure(_) => 4.0,
        _ if fits_on_a_line(look, room) => 2.0,
        _ => 3.0,
    };
    lines * look.px(17.0)
}

/// Do the two places stand side by side?
fn fits_on_a_line(look: &Look, room: f32) -> bool {
    let width = |key: &str| {
        let (font, size) = (look.typo.regular, look.typo.sz(12));
        measure(t(key), font, size, f32::INFINITY).width + look.px(19.0) + LINK.right
    };
    width("rescue_into_new") + width("put_in_place_many") + look.gap(6.0) <= room
}

/// Lines close to each other.
const TIGHT: Padding = Padding {
    top: 1.0,
    bottom: 1.0,
    ..LINK
};

/// A button and the words under it.
pub type Under<'a> = (Element<'a, Message>, Column<'a, Message>);

/// `narrow` is the width of a window too narrow to have it beside the folders.
pub fn button<'a>(app: &App, look: &Look, narrow: Option<f32>) -> Element<'a, Message> {
    let width = match narrow {
        Some(_) => Length::Fill,
        None => Length::Fixed(button_width(look)),
    };
    let (button, below) = match &app.home.cleaning {
        Some(one) => cleaning::button(look, one, width),
        None => of_rescue(app, look, narrow, width),
    };
    let below = container(below.align_x(Horizontal::Center)).center_x(width);
    // The words under the button stand at the same height, link or not.
    let below = below.height(match narrow {
        Some(room) => Length::Fixed(below_when_narrow(app, look, room)),
        None => Length::Shrink,
    });
    column![button, below].spacing(look.gap(6.5)).into()
}

fn of_rescue<'a>(app: &App, look: &Look, narrow: Option<f32>, width: Length) -> Under<'a> {
    let stop = || {
        let stop = link(look, t("stop").to_string(), HomeMessage::StopRescue.into());
        column![stop].align_x(Horizontal::Center)
    };
    let gauge = |key: &str, part| gauge(look, t(key).to_string(), part, width);
    match &app.home.rescue {
        Rescue::Counting(_) => (gauge("rescue_counts", 0.0), stop()),
        // restic reaches the end before it reads the files again.
        Rescue::Running(amount, _) if amount.part >= 1.0 => (gauge("rescue_checks", 1.0), stop()),
        Rescue::Running(amount, _) => {
            let label = t_with("rescue_runs", &[("part", &percent(amount.part))]);
            (self::gauge(look, label, amount.part, width), stop())
        }
        Rescue::Asking(_) | Rescue::Placing => (gauge("put_goes", 1.0), column![]),
        Rescue::Done(done) => {
            let words = count("rescue_done", done.files);
            (show(look, true, width), column![good(look, words)])
        }
        Rescue::Placed(summary) => {
            let undo = app.home.undo.is_some().then(|| {
                let undo = link(look, t("put_undo").to_string(), PutBackMessage::Undo.into());
                match app.home.search {
                    // The key belongs to the field then.
                    Some(_) => undo.into(),
                    None => pieces::with_tip(look, undo, "Ctrl+Z".to_string()),
                }
            });
            let words = good(look, summed_up(summary));
            (
                show(look, summary.folder.is_some(), width),
                column![words].push(undo),
            )
        }
        Rescue::Unsure(doubt) => {
            let (label, sure, what, no) = in_doubt(app, look, doubt);
            let button = pieces::main_button(look, label, Some(sure)).width(width);
            let color = look.text_in(look.heading, look.ground);
            let what = words(look, what, 12, Weight::Plain, color).align_x(Horizontal::Center);
            let no = link(look, t(no).to_string(), HomeMessage::NeverMind.into());
            (button.into(), column![what, no].spacing(look.gap(2.0)))
        }
        Rescue::Idle | Rescue::Failed(_) => {
            let ticks = &app.home.ticks;
            let message = (!ticks.is_empty()).then(|| HomeMessage::Rescue.into());
            let number = ticks.len() as u64;
            let label = match ticks.kind() {
                None if number == 0 => t("rescue").to_string(),
                // The cards show a part of these folders, and only that comes back.
                _ if let Some(files) = app.files_wanted() => count("rescue_files", files),
                Some(NodeKind::Folder) => count("rescue_folders", number),
                Some(NodeKind::File) => count("rescue_files", number),
                _ => count("rescue_items", number),
            };
            let button = pieces::main_button(look, label, message).width(width);
            let below = if ticks.is_empty() {
                nothing_ticked(app, look)
            } else {
                choices(app, look, narrow)
            };
            (pieces::with_tip(look, button, "Ctrl+R".to_string()), below)
        }
    }
}

/// The second word: what the button says and does, what it means, and the way out.
fn in_doubt(app: &App, look: &Look, doubt: &Doubt) -> (String, Message, String, &'static str) {
    match doubt {
        Doubt::Undo(last) => {
            let day = last.at.map(|at| {
                let day = at.to_zoned_datetime(app.now.time_zone().clone()).date();
                date::on_day(day, app.now.date())
            });
            let what = match day {
                Some(day) => t_with("put_undo_sure", &[("when", &day)]),
                None => t("put_undo_sure_undated").to_string(),
            };
            let label = count("put_take_away", last.files);
            (label, PutBackMessage::Undo.into(), what, "never_mind")
        }
        Doubt::LeaveOut { folders, files, .. } => {
            let files = match files {
                Weighed::Asking(_) => t("leave_whole_counts").to_string(),
                Weighed::Known(files) => count("files", *files),
                Weighed::Unknown => t("leave_whole_unknown").to_string(),
            };
            let what = match folders.as_slice() {
                [name] => {
                    let (font, size) = (look.typo.regular, look.typo.sz(12));
                    let name = fit(name, font, size, look.px(170.0), 1);
                    t_with("leave_whole_one", &[("name", &name), ("files", &files)])
                }
                all => {
                    let number = in_digits(all.len() as u64);
                    t_with("leave_whole_many", &[("n", &number), ("files", &files)])
                }
            };
            let label = t("leave_whole_go").to_string();
            (
                label,
                DayMessage::LeaveOutAll.into(),
                what,
                "leave_whole_no",
            )
        }
    }
}

pub fn link<'a>(look: &Look, label: String, message: Message) -> Press<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    pieces::link(look, label, 12, muted, Some(message)).padding(TIGHT)
}

/// The way to what came back.
fn show<'a>(look: &Look, has_folder: bool, width: Length) -> Element<'a, Message> {
    let message = has_folder.then(|| HomeMessage::ShowRescued.into());
    pieces::main_button(look, t("rescue_show"), message)
        .width(width)
        .into()
}

fn good<'a>(look: &Look, text: String) -> Element<'a, Message> {
    let color = look.text_in(look.safe, look.ground);
    words(look, text, 12, Weight::Plain, color)
        .align_x(Horizontal::Center)
        .into()
}

/// `12 files back in place, 3 already the same`.
fn summed_up(summary: &Summary) -> String {
    let parts = [
        ("put_came", summary.came),
        ("put_replaced", summary.replaced),
        ("put_beside", summary.beside),
        ("put_skipped", summary.skipped),
        // Worth a word only when it is the whole story.
        (
            "put_same",
            if summary.has_acted() { 0 } else { summary.same },
        ),
    ];
    let parts = parts.into_iter().filter(|(_, files)| *files > 0);
    let parts: Vec<_> = parts.map(|(key, files)| count(key, files)).collect();
    parts.join(", ")
}

fn nothing_ticked<'a>(app: &App, look: &Look) -> Column<'a, Message> {
    let word = match app.status() {
        None => "",
        // Before there is a name to click on, the page itself says what to do.
        Some(_) if app.home.search.is_some() && app.results().is_empty() => "",
        Some(_) if app.home.search.is_some() => t("search_choose"),
        Some(_) if app.home.past.copy().is_some() => t("rescue_choose"),
        Some(_) if has_lost_all(app) => t("rescue_none_left"),
        Some(_) => t("rescue_nothing_yet"),
    };
    let muted = look.text_in(look.muted, look.ground);
    let undo = app.home.undo.map(|_| {
        let ask = PutBackMessage::AskUndo.into();
        link(look, t("put_undo_last").to_string(), ask)
    });
    let word = (!word.is_empty())
        .then(|| words(look, word, 12, Weight::Plain, muted).align_x(Horizontal::Center));
    column![].push(word).push(undo)
}

/// Where the files go, and what else can be done with what is ticked.
fn choices<'a>(app: &App, look: &Look, narrow: Option<f32>) -> Column<'a, Message> {
    let in_place = app.home.in_place;
    let several = app.files_wanted().unwrap_or(app.home.ticks.len() as u64) > 1;
    let put = t(if several {
        "put_in_place_many"
    } else {
        "put_in_place_one"
    });
    let message = PutBackMessage::InPlace(true).into();
    let put = pieces::with_tip(
        look,
        option(look, put.to_string(), in_place, message),
        t("put_in_place_what").to_string(),
    );
    let places = [new_folder(app, look, !in_place), put];

    let trace = app.home.trace.is_none() && app.ticked_file().is_some();
    let trace = trace.then(|| {
        let versions = link(look, t("trace_open").to_string(), TraceMessage::Open.into());
        pieces::with_tip(look, versions, "H".to_string())
    });
    let can_leave_out = matches!(app.home.day.filter, Some(Change::Added | Change::Changed))
        && app.home.trace.is_none()
        && app.home.search.is_none();
    let leave_out = can_leave_out.then(|| {
        let link = link(
            look,
            t("leave_out_later").to_string(),
            DayMessage::LeaveOut.into(),
        );
        pieces::with_tip(look, link, t("leave_out_later_what").to_string())
    });
    let others = row![].push(trace).push(leave_out);
    if narrow.is_some_and(|room| fits_on_a_line(look, room)) {
        column![row(places).spacing(look.gap(6.0)), others]
    } else {
        // The two stand under each other, their first letters too.
        column![column(places), others]
    }
}

/// "In a new folder", which then opens the choice of where.
fn new_folder<'a>(app: &App, look: &Look, is_on: bool) -> Element<'a, Message> {
    let chosen = app.home.into.as_ref().and_then(|path| path.file_name());
    let label = match chosen {
        Some(name) => {
            let room = look.px(90.0);
            let name = name.to_string_lossy();
            let name = fit(&name, look.typo.regular, look.typo.sz(12), room, 1);
            t_with("rescue_into", &[("name", &name)])
        }
        None => t("rescue_into_new").to_string(),
    };
    let message = if is_on {
        HomeMessage::PickInto.into()
    } else {
        PutBackMessage::InPlace(false).into()
    };
    let option = option(look, label, is_on, message);
    match app.rescue_place() {
        Some(folder) => {
            let folder = folder.display().to_string();
            let tip = t_with("rescue_into_what", &[("folder", &folder)]);
            pieces::with_tip(look, option, tip)
        }
        None => option.into(),
    }
}

/// One of two choices: a small ring, full when it is the one.
pub fn option<'a>(look: &Look, label: String, is_on: bool, message: Message) -> Press<'a, Message> {
    let look = *look;
    let color = if is_on {
        look.text_in(look.heading, look.ground)
    } else {
        look.text_in(look.muted, look.ground)
    };
    let left = look.px(19.0);
    let padding = Padding { left, ..TIGHT };
    Press::new(
        words(&look, label, 12, Weight::Plain, color),
        move |frame, status| {
            let radius = 6.0 * look.zoom();
            if status.hover > 0.0 {
                let tint = mix(look.ground, color, 0.14 * status.hover);
                shape::rounded(frame, radius, tint);
            }
            shape::underline(frame, padding, color, status.hover);
            let center = Point::new(left / 2.0, frame.height() / 2.0);
            let ring = look.px(4.5);
            shape::disc(frame, center, ring, color);
            shape::disc(frame, center, ring - 1.2 * look.zoom(), look.ground);
            if is_on {
                shape::disc(frame, center, ring - look.px(2.3), color);
            }
            if status.focused {
                shape::rim(frame, radius, look.ring(look.ground), 2.0);
            }
        },
    )
    .on_press(message)
    .padding(padding)
}

/// The button while it works: it fills from left to right.
fn gauge<'a>(look: &Look, label: String, part: f32, width: Length) -> Element<'a, Message> {
    let look = *look;
    let empty = mix(look.ground, look.ink, 0.72);
    Press::new(
        row![words(&look, label, 16, Weight::Bold, look.on(look.ink))].push(space()),
        move |frame, _| {
            shape::rounded(frame, frame.height() / 2.0, empty);
            shape::pill_part(frame, part, look.ink);
        },
    )
    .width(width)
    .height(look.px(52.0))
    .into()
}
