//! The line under the axis: what the copy under the handle changed.

use super::pieces::{self, LINK, Weight, words};
use crate::app::App;
use crate::app::Message;
use crate::app::cleaning::CleaningMessage;
use crate::app::day::{Answer, DayMessage};
use crate::engine::difference::Change;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::ui::fit::measure;
use crate::wording::amount::count;
use crate::wording::state::lower_first;
use crate::wording::{date, explain_here};
use iced::alignment::Vertical;
use iced::widget::{Row, row, space};
use iced::{Element, Length, Padding};

const CHANGES: [(Change, &str); 3] = [
    (Change::Added, "day_added"),
    (Change::Changed, "day_changed"),
    (Change::Removed, "day_removed"),
];

/// The line stands close under the names of the days.
pub const TIGHT: Padding = Padding {
    top: 1.0,
    bottom: 1.0,
    ..LINK
};

/// The height of the line.
pub fn height(look: &Look) -> f32 {
    look.typo.sz(13) * 1.3 + TIGHT.top + TIGHT.bottom
}

/// `None` when nobody asked.
pub fn line<'a>(app: &App, look: &Look, room: f32) -> Option<Element<'a, Message>> {
    let answer = app.told_day()?;
    let muted = look.text_in(look.muted, look.surface);
    let plain = |text: String| words(look, text, 13, Weight::Plain, muted);
    let day = app.home.past.date()?;
    let day = date::day(day, app.now.date());
    // The handle says the day too, and a narrow window needs the room.
    let is_narrow = room < look.px(560.0);
    let gap = look.gap(10.0);
    let width = |text: &str, size| {
        let size = look.typo.sz(size);
        measure(text, look.typo.regular, size, f32::INFINITY).width + gap
    };
    let link_width = |key| width(t(key), 12) + TIGHT.left + TIGHT.right;

    let (text, after) = match answer {
        Answer::Asking => (t_with("day_asks", &[("day", &day)]), None),
        Answer::First => (t_with("day_first", &[("day", &day)]), None),
        Answer::Failed(failure) => {
            let what = lower_first(&explain_here(failure).what);
            (t_with("day_note", &[("day", &day), ("what", &what)]), None)
        }
        Answer::Ready(changes) if changes.files == [0; 3] => {
            (t_with("day_nothing", &[("day", &day)]), None)
        }
        Answer::Ready(changes) => (t_with("day_is", &[("day", &day)]), Some(changes)),
    };
    let has_text = after.is_none() || !is_narrow;
    let mut left = room - link_width("close");
    if has_text {
        left -= width(&text, 13);
    }
    let mut line: Row<'a, Message> = row![].push(has_text.then(|| plain(text)));
    if matches!(answer, Answer::Asking) {
        line = line.push(pieces::dots(look, look.safe, app.now.second()));
    }
    for (change, key) in CHANGES {
        let Some(changes) = after else { break };
        let files = changes.files[change as usize];
        let is_on = app.home.day.filter == Some(change);
        let is_short = is_narrow && change == Change::Added;
        let label = count(if is_short { "day_added_short" } else { key }, files);
        left -= width(&label, 13) + TIGHT.left + TIGHT.right;
        line = line.push(number(look, label, change, files > 0, is_on));
    }
    let is_kept = app
        .home
        .past
        .copy()
        .is_some_and(|copy| app.is_kept(copy.at));
    let keys = if is_kept {
        ["day_keep_not", "day_keep_not_short"]
    } else {
        ["day_keep", "day_keep_short"]
    };
    // The way out of a narrow window comes first.
    let key = keys.into_iter().find(|key| link_width(key) <= left);
    let keep = key.map(|key| {
        left -= link_width(key);
        let message = CleaningMessage::Keep(!is_kept).into();
        let link = pieces::link(look, t(key), 12, muted, Some(message)).padding(TIGHT);
        pieces::with_tip(look, link, t("day_keep_what").to_string())
    });
    let since = after.and_then(|changes| {
        let before = date::day(changes.date, app.now.date());
        let since = t_with("day_since", &[("day", &before)]);
        (width(&since, 13) <= left).then(|| plain(since))
    });
    let close = pieces::link(look, t("close"), 12, muted, Some(DayMessage::Close.into()));
    // It ends where the axis does.
    let close = close.padding(Padding {
        right: 0.0,
        ..TIGHT
    });
    line = line
        .push(since)
        .push(space().width(Length::Fill))
        .push(keep)
        .push(close);
    Some(
        // A number that is on has a plate, which must not touch its neighbours.
        line.spacing(gap)
            .align_y(Vertical::Center)
            .height(height(look))
            .into(),
    )
}

/// `14 ajoutés`, which shows these files and no others.
fn number<'a>(
    look: &Look,
    label: String,
    change: Change,
    has_some: bool,
    is_on: bool,
) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.surface);
    if !has_some {
        return iced::widget::container(words(look, label, 13, Weight::Plain, muted))
            .padding(TIGHT)
            .into();
    }
    let color = look.text_in(
        match change {
            Change::Added | Change::Changed => look.safe,
            Change::Removed => look.warning,
        },
        look.surface,
    );
    let message = DayMessage::Filter(change).into();
    let tip = t(if is_on { "day_all" } else { "day_only" });
    let link = pieces::toggle(look, label, 13, color, look.surface, message, is_on).padding(TIGHT);
    pieces::with_tip(look, link, tip.to_string())
}
