//! The first run: three questions, in the same three zones as the rest.

use super::folders::{CardFace, files_on_card, grid};
use super::left_out;
use super::pieces::{self, Weight, words};
use super::{server, sheet};
use crate::app::server::ServerForm;
use crate::app::setup::{Counting, Drive, Place, Setup, SetupMessage, Step};
use crate::app::sheet::SheetMessage;
use crate::app::{App, Message};
use crate::engine::Failure;
use crate::engine::restic::{OLDEST, install_command};
use crate::engine::schedule::TimerState;
use crate::engine::settings::DiskKind;
use crate::engine::steam;
use crate::engine::udisks::Disk;
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::ui::fit::fit;
use crate::ui::rail::Rail;
use crate::ui::shape::{Card, Kind};
use crate::wording::amount::{count, number, size as size_of};
use crate::wording::{explain, explain_here};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, row, scrollable};
use iced::{Color, Element, Length, Padding, Size, Theme};
use std::path::{Path, PathBuf};

/// The room for the bar that scrolls the column of the button.
const BAR: f32 = 14.0;

/// The message of "cancel" in the banner.
pub fn give_up() -> Message {
    SetupMessage::GiveUp.into()
}

pub fn view<'a>(app: &'a App, setup: &'a Setup, look: &Look, size: Size) -> Element<'a, Message> {
    let narrow = size.width < look.px(820.0);
    let side = if narrow { 24.0 } else { 60.0 };
    let ready = matches!(setup.restic, Some(Ok(())));

    // A low window keeps its room for the question.
    let low = size.height < look.px(480.0);
    // The sheet is to be copied by hand: it gets the room of the steps too.
    let is_sheet = ready && setup.step == Step::Sheet && !setup.caches_open;
    // So do the two things to do on a server.
    let is_tall = is_sheet || (ready && server::is_met(setup));
    let has_steps = ready && !low && !(is_tall && size.height < look.px(760.0));
    let question = if ready && setup.caches_open {
        caches(look, setup)
    } else if ready {
        match setup.step {
            Step::Folders => folders(look, setup),
            Step::Disk => disk(app, look, setup),
            Step::Sheet => sheet_step(app, look),
        }
    } else {
        restic(app, look, setup)
    };
    let mut next = ready.then(|| next(look, setup, app, narrow));
    // Nor is there room for two parts one above the other: they scroll
    // together.
    let question = match (narrow && low).then(|| next.take()).flatten() {
        Some(next) => column![question, next].spacing(look.gap(16.0)).into(),
        None => question,
    };
    let question = scrollable(
        container(question)
            .width(Length::Fill)
            .padding(Padding::ZERO.bottom(look.gap(20.0)).right(look.gap(12.0))),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(pieces::scroll_style(look));
    let middle: Element<'a, Message> = if narrow {
        column![question].push(next).spacing(look.gap(8.0)).into()
    } else {
        // The column of the button scrolls on its own when a password and its
        // questions make it too tall.
        let next = next.map(|next| {
            let room = Padding::ZERO.bottom(look.gap(6.0)).right(BAR);
            scrollable(container(next).padding(room)).style(pieces::scroll_style(look))
        });
        row![question].push(next).spacing(look.gap(20.0)).into()
    };
    let ground = look.ground;
    let middle = container(middle)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: look.gap(26.0),
            right: look.gap(side) - if narrow { 0.0 } else { BAR },
            bottom: look.gap(10.0),
            left: look.gap(side),
        })
        .style(move |_theme: &Theme| container::background(ground));

    column![middle]
        .push(has_steps.then(|| steps(look, setup, side)))
        .into()
}

fn steps<'a>(look: &Look, setup: &Setup, side: f32) -> Element<'a, Message> {
    let surface = look.surface;
    let order = if setup.has_copies {
        [Step::Disk, Step::Folders, Step::Sheet]
    } else {
        [Step::Folders, Step::Disk, Step::Sheet]
    };
    let rail = Rail {
        look: *look,
        steps: order
            .iter()
            .map(|step| match step {
                Step::Folders => (t("step_folders"), t("step_folders_short")),
                Step::Disk => (t("step_disk"), t("step_disk_short")),
                Step::Sheet => (t("step_sheet"), t("step_sheet_short")),
            })
            .chain([(t("step_first_copy"), t("step_first_copy_short"))])
            .collect(),
        current: order.iter().position(|one| *one == setup.step).unwrap_or(0),
    };
    container(rail)
        .padding(Padding {
            top: look.gap(16.0),
            right: look.gap(side),
            bottom: 0.0,
            left: look.gap(side),
        })
        .style(move |_theme: &Theme| container::background(surface))
        .into()
}

fn heading<'a>(look: &Look, title: &str, what: &str) -> Element<'a, Message> {
    column![
        words(
            look,
            title,
            19,
            Weight::Bold,
            look.text_in(look.heading, look.ground)
        ),
        words(
            look,
            what,
            13,
            Weight::Plain,
            look.text_in(look.muted, look.ground)
        ),
    ]
    .spacing(look.gap(4.0))
    .into()
}

/// What to copy.
fn folders<'a>(look: &Look, setup: &'a Setup) -> Element<'a, Message> {
    let chosen = &setup.draft.folders;
    let is_new = |one: &&PathBuf| !setup.usual.contains(one);
    let found = setup.found.iter().filter(is_new);
    let others = chosen.iter().filter(is_new);
    let others = others.filter(|one| !setup.found.contains(one));
    let mut cards: Vec<Element<'a, Message>> = found
        .chain(&setup.usual)
        .chain(others)
        .map(|folder| folder_card(look, setup, folder))
        .collect();
    cards.extend(setup.has_games.then(|| games_card(look, setup)));
    let add = CardFace {
        kind: Kind::Folder,
        card: Card::Apart,
        name: t("card_add_folder").to_string(),
        below: t("card_add_folder_what").to_string(),
        below_color: None,
    };
    cards.push(add.show(look, None, |press| {
        press.on_press(SetupMessage::PickFolder.into())
    }));

    cards.push(typed(look, setup, "type_folder"));

    let title = if setup.found.is_empty() {
        heading(look, t("ask_folders"), t("ask_folders_what"))
    } else {
        let mut what = t("found_folders_what").to_string();
        let rules = setup.draft.exclusions.len() as u64;
        if rules > 0 {
            what = format!("{what} {}", count("found_rules", rules));
        }
        heading(look, t("found_folders"), &what)
    };
    column![title, grid(look, cards)]
        .spacing(look.gap(18.0))
        .into()
}

fn folder_card<'a>(look: &Look, setup: &Setup, folder: &Path) -> Element<'a, Message> {
    let chosen = setup.draft.folders.iter().any(|one| one == folder);
    let is_absent = setup.absent.contains(folder);
    let below = match setup.scans.get(folder) {
        Some(Counting::Running(files, _)) => format!("{}…", number(*files)),
        Some(Counting::Done(scan)) => files_on_card(look, scan.files),
        None if chosen && is_absent => t("card_not_here").to_string(),
        None if chosen => "…".to_string(),
        None => t("card_not_chosen").to_string(),
    };
    let card = CardFace {
        kind: Kind::Folder,
        card: match (chosen, is_absent) {
            (true, true) => Card::ChosenAway,
            (true, false) => Card::Chosen,
            (false, true) => Card::Apart,
            (false, false) => Card::Plain,
        },
        name: folder
            .file_name()
            .unwrap_or(folder.as_os_str())
            .to_string_lossy()
            .into_owned(),
        below,
        below_color: None,
    };
    let message = SetupMessage::Toggle(folder.to_path_buf());
    let mut hint = folder.display().to_string();
    if is_absent {
        hint = format!("{hint}\n{}", t("card_not_here_what"));
    }
    card.show(look, Some(hint), |press| press.on_press(message.into()))
}

/// The saves of the Steam games, all together.
fn games_card<'a>(look: &Look, setup: &Setup) -> Element<'a, Message> {
    let chosen = setup.draft.game_saves;
    let below = match setup.scans.get(Path::new(steam::ALL)) {
        Some(Counting::Running(files, _)) => format!("{}…", number(*files)),
        Some(Counting::Done(scan)) => files_on_card(look, scan.files),
        None if chosen => "…".to_string(),
        None => t("card_not_chosen").to_string(),
    };
    let card = CardFace {
        kind: Kind::Folder,
        card: if chosen { Card::Chosen } else { Card::Plain },
        name: t("games").to_string(),
        below,
        below_color: None,
    };
    let hint = t("card_games_what").to_string();
    card.show(look, Some(hint), |press| {
        press.on_press(SetupMessage::GameSaves.into())
    })
}

/// A field for an address, for whoever prefers to type it, or has no window
/// that picks a folder. As tall as the cards it stands next to.
fn typed<'a>(look: &Look, setup: &'a Setup, placeholder: &str) -> Element<'a, Message> {
    let ready = !setup.typed.trim().is_empty();
    let message = ready.then(|| SetupMessage::AddTyped.into());
    let field = pieces::field(look, t(placeholder), &setup.typed, |text| {
        SetupMessage::Typed(text).into()
    })
    .on_submit_maybe(message.clone())
    .width(look.px(310.0));
    let line = row![field]
        .push(ready.then(|| pieces::button_on(look, t("use_address"), message, look.ground)))
        .spacing(look.gap(8.0))
        .align_y(Vertical::Center);
    container(line)
        .center_y(look.card().height)
        .padding(Padding::ZERO.top(look.px(12.0)))
        .into()
}

/// The caches restic will leave out, with their size, and the choice to keep
/// them.
fn caches<'a>(look: &Look, setup: &'a Setup) -> Element<'a, Message> {
    let skip = setup.draft.skip_caches;
    let message = SetupMessage::SkipCaches(!skip).into();
    let toggle = pieces::switch(look, "skip_caches", skip, message);
    column![
        heading(look, t("left_out_title"), t("left_out_what")),
        toggle,
        left_out::list(look, &setup.caches()),
    ]
    .spacing(look.gap(12.0))
    .into()
}

/// The line that says it before the first copy, in sight under the button that
/// goes on.
fn caches_line<'a>(look: &Look, setup: &Setup) -> Option<Element<'a, Message>> {
    let caches = setup.caches();
    // The disk has questions enough of its own; the line comes back on the
    // last step.
    if setup.step == Step::Disk || (caches.is_empty() && setup.draft.skip_caches) {
        return None;
    }
    let bytes = caches.iter().map(|cache| cache.bytes).sum();
    let what = if setup.draft.skip_caches {
        format!(
            "{} ({}).",
            count("caches_left", caches.len() as u64),
            size_of(bytes)
        )
    } else {
        t("caches_kept").to_string()
    };
    let key = if setup.caches_open {
        "caches_hide"
    } else {
        "caches_show"
    };
    Some(
        column![
            words(
                look,
                what,
                12,
                Weight::Plain,
                look.text_in(look.muted, look.ground)
            )
            .align_x(Horizontal::Center),
            pieces::link(
                look,
                t(key),
                12,
                look.text_in(look.heading, look.ground),
                Some(SetupMessage::ShowCaches.into())
            ),
        ]
        .align_x(Horizontal::Center)
        .into(),
    )
}

/// Where the copies go.
fn disk<'a>(app: &App, look: &Look, setup: &'a Setup) -> Element<'a, Message> {
    let picked = setup.place.as_ref();
    let server = setup.server.as_ref();
    // Two things to do elsewhere, with nothing around them.
    if let Some(met) = server
        .and_then(ServerForm::met)
        .filter(|_| picked.is_none())
    {
        let title = heading(look, t("ask_server"), t("ask_server_what"));
        return column![title, server::introduce(look, met)]
            .spacing(look.gap(14.0))
            .into();
    }
    let mut cards: Vec<Element<'a, Message>> = setup
        .disks
        .iter()
        .map(|drive| disk_card(look, picked, drive))
        .collect();
    // A folder that is on none of the disks above has a card of its own.
    if let Some(place) = picked
        && place.spot.address.folder().is_some()
        && !setup.disks.iter().any(|drive| place.is_on(&drive.path))
    {
        let drive = Drive {
            path: place.spot.address.to_string().into(),
            free: place.spot.space.map(|space| space.free),
            has_copies: place.spot.existing,
        };
        cards.push(disk_card(look, picked, &drive));
    }
    let unmounted = setup.unmounted.iter();
    cards.extend(unmounted.map(|disk| unmounted_card(look, setup, disk)));
    let other = CardFace {
        kind: Kind::Disk,
        card: Card::Apart,
        name: t("card_other_disk").to_string(),
        below: t("card_other_disk_what").to_string(),
        below_color: None,
    };
    cards.push(other.show(look, None, |press| {
        press.on_press(SetupMessage::PickDisk.into())
    }));

    cards.push(server::card(look, setup));

    if picked.is_none() && setup.server.is_none() {
        cards.push(typed(look, setup, "type_disk"));
    }

    let (title, what) = if setup.has_copies {
        ("ask_copies", "ask_copies_what")
    } else if server.is_some() {
        ("ask_disk", "ask_disk_server")
    } else {
        ("ask_disk", "ask_disk_what")
    };
    let has_none = setup.disks.is_empty() && setup.unmounted.is_empty();
    // Windows does not list its disks: none would appear.
    let what = if has_none && server.is_none() && !cfg!(windows) {
        format!("{} {}", t(what), t("no_disk"))
    } else {
        t(what).to_string()
    };
    let title = heading(look, t(title), &what);
    let connected = server.and_then(|form| server::connected(look, form));
    if let (Some(connected), Some(place)) = (connected, picked) {
        return column![title, connected, questions(app, look, setup, place)]
            .spacing(look.gap(18.0))
            .into();
    }
    column![title, grid(look, cards)]
        .push(server.map(|form| server::form(look, form)))
        .push(
            server
                .filter(|_| picked.is_none())
                .map(|_| server::risk(look)),
        )
        .push(picked.map(|place| questions(app, look, setup, place)))
        .spacing(look.gap(18.0))
        .into()
}

fn disk_card<'a>(look: &Look, picked: Option<&Place>, drive: &Drive) -> Element<'a, Message> {
    let path = drive.path.as_path();
    let chosen = picked.is_some_and(|place| place.is_on(path));
    let card = CardFace {
        kind: Kind::Disk,
        card: if chosen { Card::Chosen } else { Card::Plain },
        name: path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned(),
        below: match drive.free {
            _ if drive.has_copies => t("card_has_copies").to_string(),
            Some(free) => t_with("card_free", &[("size", &size_of(free))]),
            None => String::new(),
        },
        below_color: None,
    };
    let message = SetupMessage::DiskPicked(Some(path.to_path_buf()));
    card.show(look, Some(path.display().to_string()), |press| {
        press.on_press(message.into())
    })
}

/// A disk that nobody mounted: some desktops do not.
fn unmounted_card<'a>(look: &Look, setup: &Setup, disk: &Disk) -> Element<'a, Message> {
    let is_mounting = setup.mounting.as_ref() == Some(&disk.uuid);
    let card = CardFace {
        kind: Kind::Disk,
        card: Card::Apart,
        name: if disk.label.trim().is_empty() {
            t_with("card_disk_unnamed", &[("size", &size_of(disk.size))])
        } else {
            disk.label.clone()
        },
        below: if is_mounting {
            format!("{}…", t("mounting"))
        } else {
            t("card_mount").to_string()
        },
        below_color: None,
    };
    let is_of_windows = matches!(disk.kind.as_str(), "ntfs" | "ntfs3");
    let mut hint = vec![t("card_mount_what")];
    hint.extend(disk.internal.then(|| t("card_mount_internal")));
    hint.extend(is_of_windows.then(|| t("card_mount_windows")));
    let message = setup
        .mounting
        .is_none()
        .then(|| SetupMessage::Mount(disk.uuid.clone()));
    card.show(look, Some(hint.join(" ")), |press| {
        press.on_press_maybe(message.map(Into::into))
    })
}

/// What Providence found in the chosen folder, and what it cannot guess.
fn questions<'a>(app: &App, look: &Look, setup: &Setup, place: &'a Place) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    let muted = look.text_in(look.muted, look.ground);
    let line = |text: String, color: Color| words(look, text, 13, Weight::Plain, color);
    let path = place.spot.address.to_string();
    let path = fit(
        &path,
        look.typo.regular,
        look.typo.sz(13),
        look.px(520.0),
        1,
    );
    if setup.has_copies && !place.spot.existing {
        // Nothing to open there, and nothing to ask about it.
        let color = look.text_in(look.warning, look.ground);
        return line(t("copies_not_there").to_string(), color).into();
    }
    let key = if place.spot.existing {
        "copies_are"
    } else {
        "copies_go"
    };
    let where_to = line(t_with(key, &[("path", &path)]), color);

    let is_server = place.spot.address.server().is_some();
    let name = pieces::field(look, t("disk_name"), &place.name, |text| {
        SetupMessage::Name(text).into()
    })
    .width(look.px(240.0));
    let kind = |key: &str, disk: DiskKind| {
        pieces::choice(
            look,
            t(key),
            place.disk == disk,
            SetupMessage::Disk(disk).into(),
            look.ground,
        )
    };
    let rhythm = match place.disk {
        _ if is_server => "disk_server_what",
        DiskKind::AlwaysPlugged => "disk_fixed_what",
        DiskKind::Removable => "disk_removable_what",
    };
    // Each of them says when copies start and what they protect from.
    let is_alone = app
        .status()
        .is_some_and(|status| status.timer == TimerState::Unsupported);
    let is_true = !is_alone && !place.spot.same_disk;
    let warning = |key: &str| line(t(key).to_string(), look.text_in(look.warning, look.ground));
    let titled = |title: &str, control: Element<'a, Message>| {
        column![words(look, t(title), 11, Weight::Plain, muted), control].spacing(look.gap(3.0))
    };
    let kinds = row![
        kind("disk_fixed", DiskKind::AlwaysPlugged),
        kind("disk_removable", DiskKind::Removable),
    ]
    .spacing(look.gap(8.0))
    .wrap()
    .vertical_spacing(look.gap(8.0));
    let room = place.spot.space.filter(|_| is_server);
    let room = is_server.then(|| match room {
        Some(space) => t_with("server_free", &[("size", &size_of(space.free))]),
        None => t("server_free_unknown").to_string(),
    });
    column![where_to]
        .push(room.map(|room| line(room, color)))
        .push(place.spot.same_disk.then(|| warning("disk_same")))
        .push(setup.too_large().map(|(files, space)| {
            let sizes = [
                ("files", size_of(files)),
                ("free", size_of(space.free)),
                ("reserve", size_of(space.reserve())),
            ];
            let sizes = sizes.each_ref().map(|(name, size)| (*name, size.as_str()));
            let color = look.text_in(look.warning, look.ground);
            line(t_with("disk_small", &sizes), color)
        }))
        .push(
            row![titled(
                if is_server {
                    "server_name"
                } else {
                    "disk_name"
                },
                name.into()
            ),]
            .push((!is_server).then(|| titled("disk_kind", kinds.into())))
            .spacing(look.gap(16.0))
            .wrap()
            .vertical_spacing(look.gap(8.0)),
        )
        .push(is_true.then(|| words(look, t(rhythm), 12, Weight::Plain, muted)))
        .spacing(look.gap(10.0))
        .into()
}

fn problem<'a>(look: &Look, failure: &Failure) -> Element<'a, Message> {
    let explanation = explain_here(failure);
    // The last line is the reason. The button gives the others too.
    let reason = explanation
        .detail
        .as_ref()
        .and_then(|detail| detail.lines().last())
        .map(|line| sheet::code(look, line, look.ground));
    let copy = explanation.detail.map(|detail| {
        let label = if matches!(failure, Failure::NotAllowed { .. }) {
            "copy_command"
        } else {
            "copy_details"
        };
        pieces::button_on(look, t(label), Some(Message::CopyText(detail)), look.ground)
    });
    column![
        words(
            look,
            explanation.what,
            13,
            Weight::Bold,
            look.text_in(look.error, look.ground)
        ),
        words(
            look,
            explanation.todo,
            13,
            Weight::Plain,
            look.text_in(look.muted, look.ground)
        ),
    ]
    .push(reason)
    .push(copy)
    .spacing(look.gap(5.0))
    .into()
}

/// The recovery sheet, to be typed back.
fn sheet_step<'a>(app: &'a App, look: &Look) -> Element<'a, Message> {
    let title = heading(look, t("ask_sheet"), t("ask_sheet_what"));
    let Some(view) = &app.sheet else {
        return title;
    };
    if let Some(Err(failure)) = &view.sheet {
        let again = pieces::button_on(
            look,
            t("try_again"),
            Some(SetupMessage::Reload.into()),
            look.ground,
        );
        return column![title, problem(look, failure), again]
            .spacing(look.gap(16.0))
            .into();
    }
    column![title, sheet::body(app, look, view, false)]
        .spacing(look.gap(16.0))
        .into()
}

/// The password the step waits for, next to the button it holds back: the one
/// of copies that are there already, or the one of the new sheet.
fn password<'a>(look: &Look, setup: &'a Setup, app: &'a App) -> Option<Element<'a, Message>> {
    let ask = |label: &str,
               value: &'a str,
               on_input: fn(String) -> Message,
               on_paste: Option<fn(String) -> Message>,
               submit| {
        column![
            words(
                look,
                t(label),
                13,
                Weight::Bold,
                look.text_in(look.heading, look.ground)
            ),
            // The seven groups fit side by side.
            pieces::field(look, t("sheet_typed"), value, on_input)
                .size(look.typo.sz(11))
                .padding(Padding::from([look.px(9.0), look.px(8.0)]))
                .on_paste_maybe(on_paste)
                .on_submit(submit),
        ]
        .spacing(look.gap(6.0))
    };
    if setup.step == Step::Disk {
        let place = setup.place.as_ref().filter(|place| place.spot.existing)?;
        let asked = ask(
            "copies_there",
            &place.password,
            |text| SetupMessage::Password(text).into(),
            None,
            SetupMessage::Continue.into(),
        );
        // Its error stands right under it.
        let wrong = setup.problem.as_ref().filter(|one| is_about_password(one));
        return Some(asked.push(wrong.map(|one| problem(look, one))).into());
    }
    let view = app
        .sheet
        .as_ref()
        .filter(|view| setup.step == Step::Sheet && view.ready().is_some())?;
    let said = if view.is_typed_back() {
        Some((t("sheet_right").to_string(), look.safe))
    } else if view.pasted {
        Some((t("sheet_pasted").to_string(), look.error))
    } else {
        view.wrong_group().map(|number| {
            let words = t_with("sheet_wrong", &[("n", &number.to_string())]);
            (words, look.error)
        })
    };
    let said = said.map(|(said, color)| {
        words(
            look,
            said,
            12,
            Weight::Plain,
            look.text_in(color, look.ground),
        )
    });
    let asked = ask(
        "sheet_type_back",
        &view.typed,
        |text| SheetMessage::Typed(text).into(),
        Some(|_| SheetMessage::Pasted.into()),
        SetupMessage::Finish.into(),
    );
    Some(asked.push(said).into())
}

fn is_about_password(failure: &Failure) -> bool {
    matches!(failure, Failure::WrongPassword)
}

/// What the step has to say, next to the button it answers: why a folder was
/// refused, what went wrong, or that work is under way.
fn answer<'a>(look: &Look, setup: &Setup, app: &App) -> Option<Element<'a, Message>> {
    let waits_for = setup.server.as_ref().and_then(server::waits_for);
    let waits_for = waits_for.or(setup.working.is_some().then(|| t("preparing")));
    if let Some(what) = waits_for {
        let muted = look.text_in(look.muted, look.ground);
        return Some(
            row![
                pieces::dots(look, look.safe, app.now.second()),
                words(look, what, 12, Weight::Plain, muted),
            ]
            .spacing(look.gap(10.0))
            .align_y(Vertical::Center)
            .into(),
        );
    }
    if let Some(refusal) = setup.refusal {
        let color = look.text_in(look.error, look.ground);
        return Some(words(look, refusal, 13, Weight::Bold, color).into());
    }
    let shown = setup
        .problem
        .as_ref()
        .filter(|one| setup.step == Step::Disk && !is_about_password(one));
    shown.map(|failure| problem(look, failure))
}

/// The main button, with the size of what is chosen under it.
fn next<'a>(look: &Look, setup: &'a Setup, app: &'a App, narrow: bool) -> Element<'a, Message> {
    let width = if narrow {
        Length::Fill
    } else {
        Length::Fixed(look.px(270.0))
    };
    let typed_back = app
        .sheet
        .as_ref()
        .is_some_and(|sheet| sheet.is_typed_back());
    let possible = setup.can_continue() && (setup.step != Step::Sheet || typed_back);
    let mut folders = setup.draft.folders.iter();
    let only_copies = !setup.draft.game_saves && folders.all(|one| setup.absent.contains(one));
    // A server is not a place before it has let this computer in.
    let of_server = setup.server.as_ref();
    let of_server = of_server.filter(|_| setup.step == Step::Disk && setup.place.is_none());
    let of_server = of_server.map(server::next);
    let label = t(match setup.step {
        _ if let Some((label, _)) = &of_server => label,
        Step::Sheet if only_copies => "see_my_copies",
        Step::Sheet => "start_first_copy",
        _ => "continue",
    });
    let (files, bytes, over) = setup.total();
    let has_something = setup.draft.has_something();
    let below = if !has_something && setup.has_copies {
        String::new()
    } else if !has_something {
        t("nothing_chosen").to_string()
    } else if over {
        format!("{}, {}", count("files", files), size_of(bytes))
    } else {
        format!("{}…", count("files_counted", files))
    };
    let back = match setup.step {
        Step::Disk if setup.working.is_none() && (!setup.adding || server::is_met(setup)) => {
            Some(pieces::link(
                look,
                t("back"),
                12,
                look.text_in(look.muted, look.ground),
                Some(SetupMessage::Back.into()),
            ))
        }
        _ => None,
    };
    // The way in for a new computer. Not once a disk was chosen.
    let is_first = setup.step == Step::Folders
        && !(setup.adding || setup.has_copies)
        && setup.destination().is_none();
    let has_copies = is_first.then(|| {
        let message = Some(SetupMessage::HasCopies.into());
        pieces::button_on(look, t("has_copies"), message, look.ground)
    });
    let button = column![
        pieces::main_button(
            look,
            label,
            match of_server {
                Some((_, message)) => message,
                None => possible.then(|| match setup.step {
                    Step::Sheet => SetupMessage::Finish.into(),
                    _ => SetupMessage::Continue.into(),
                }),
            },
        )
        .width(width),
    ]
    .push(answer(look, setup, app))
    .push(words(
        look,
        below,
        12,
        Weight::Plain,
        look.text_in(look.muted, look.ground),
    ))
    .push(caches_line(look, setup))
    .push(back)
    .push(has_copies)
    .align_x(Horizontal::Center)
    .width(width)
    .spacing(look.gap(8.0));
    column![]
        .push(password(look, setup, app))
        .push(button)
        .width(width)
        .spacing(look.gap(12.0))
        .padding(Padding::ZERO.top(look.px(4.0)))
        .into()
}

/// restic is not there, or too old: nothing else can be done before that.
fn restic<'a>(app: &App, look: &Look, setup: &Setup) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let failure = match &setup.restic {
        Some(Err(failure)) => failure,
        _ => {
            return row![
                pieces::dots(look, look.safe, app.now.second()),
                words(look, t("restic_looks"), 13, Weight::Plain, muted),
            ]
            .spacing(look.gap(14.0))
            .align_y(Vertical::Center)
            .into();
        }
    };
    let what = match failure {
        Failure::ResticMissing => t("restic_missing").to_string(),
        other => explain(other).what,
    };
    let title = heading(look, &what, t("restic_what"));
    let install: Element<'a, Message> = match install_command() {
        Some(command) => column![
            words(look, t("restic_install"), 13, Weight::Plain, muted),
            row![
                sheet::code(look, command, look.ground),
                pieces::button_on(
                    look,
                    t("copy"),
                    Some(Message::CopyText(command.to_string())),
                    look.ground
                ),
            ]
            .spacing(look.gap(10.0))
            .align_y(Vertical::Center),
        ]
        .spacing(look.gap(8.0))
        .into(),
        None => words(look, t("restic_elsewhere"), 13, Weight::Plain, muted).into(),
    };
    let version = OLDEST.to_string();
    column![
        title,
        install,
        words(
            look,
            t_with("restic_version", &[("version", &version)]),
            12,
            Weight::Plain,
            muted
        ),
        row![
            pieces::main_button(
                look,
                t("restic_again"),
                Some(SetupMessage::LookForRestic.into())
            ),
            pieces::button_on(
                look,
                t("restic_pick"),
                Some(SetupMessage::PickRestic.into()),
                look.ground
            ),
        ]
        .spacing(look.gap(14.0))
        .align_y(Vertical::Center),
    ]
    .spacing(look.gap(18.0))
    .into()
}
