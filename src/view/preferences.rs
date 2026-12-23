//! The Preferences page: the categories every Colony program has, the copies,
//! and About.

use super::pieces::{self, Weight, words};
use crate::app::copies::CopiesMessage;
use crate::app::sheet::SheetMessage;
use crate::app::{App, Message};
use crate::engine::restic::{OLDEST, install_command};
use crate::engine::settings::{Destination, DiskKind, Settings};
use crate::i18n::{t, t_with};
use crate::logging;
use crate::preferences::Language;
use crate::ui::Look;
use crate::ui::fit::fit;
use crate::ui::reach::Reach;
use crate::wording::amount::{count, size as size_of};
use crate::wording::{date, explain, timer};
use colony_ui::widgets::{self, ABOUT_CATEGORY, PreferencesView, STANDARD_CATEGORIES};
use iced::alignment::Vertical;
use iced::widget::{Column, TextInput, column, row};
use iced::{Element, Length, Padding, Size};

/// The keys of the sections that are the program's own.
const LANGUAGE: &str = "language";
const FOLDERS: &str = "folders";
const LEFT_OUT: &str = "left_out";
const DESTINATIONS: &str = "destinations";
const SCHEDULE: &str = "schedule";
const SEARCH: &str = "search";
const RESTIC: &str = "restic";

/// The rank of the Copies category.
pub const COPIES: usize = STANDARD_CATEGORIES.len();

pub fn page<'a>(app: &'a App, look: &Look, size: Size) -> Element<'a, Message> {
    let narrow = size.width < look.px(760.0);
    // The kit draws on the plain background, in its own sizes.
    let typo = &look.typo;
    let kit = PreferencesView::new(
        *typo,
        &app.prefs.standard,
        &app.expanded,
        Message::Preference,
        Message::ToggleSection,
    );
    let content: Element<'a, Message> = match app.category {
        0 => Reach::new(kit.general().push(language(app, look)), look).into(),
        1 => Reach::new(kit.appearance(), look).into(),
        2 => Reach::new(kit.accessibility(), look).into(),
        COPIES => copies(app, look, narrow),
        _ => about(app, look),
    };

    let labels = STANDARD_CATEGORIES
        .iter()
        .map(|key| t(key))
        .chain([t("preferences_cat_copies"), t(ABOUT_CATEGORY)]);
    let list = widgets::category_list(typo, labels, app.category, Message::Category);
    pieces::page(
        look,
        widgets::preferences_page(
            typo,
            Reach::new(list, look),
            content,
            Message::TogglePreferences,
        ),
    )
}

fn section<'a>(
    app: &App,
    look: &Look,
    key: &'static str,
    title: &str,
    content: impl FnOnce() -> Element<'a, Message>,
) -> Element<'a, Message> {
    let open = app.expanded.contains(key);
    let header = widgets::collapsible_section(
        &look.typo,
        title,
        open,
        Message::ToggleSection(key),
        // The content goes outside the header, where its text fields and its
        // buttons are reached one by one.
        iced::widget::space().into(),
    );
    column![Reach::new(header, look)]
        .push(open.then(content))
        .into()
}

fn language<'a>(app: &App, look: &Look) -> Element<'a, Message> {
    let typo = &look.typo;
    let options = Language::ALL.map(|choice| (choice, t(choice.label_key()).to_string()));
    widgets::collapsible_section(
        typo,
        t("preferences_section_language"),
        app.expanded.contains(LANGUAGE),
        Message::ToggleSection(LANGUAGE),
        column![
            widgets::section_description(typo, t("preferences_language_desc")),
            widgets::setting_row(
                typo,
                t("preferences_language"),
                t("preferences_language_auto_desc"),
                widgets::dropdown(typo, options, &app.prefs.language, Message::Language),
            ),
        ]
        .into(),
    )
}

/// What to copy, where, and when.
fn copies<'a>(app: &'a App, look: &Look, narrow: bool) -> Element<'a, Message> {
    let heading = widgets::category_heading(
        &look.typo,
        t("preferences_cat_copies"),
        t("preferences_copies_desc"),
    );
    let Some(settings) = app.settings() else {
        return heading
            .push(line(look, t("preferences_copies_unread")))
            .into();
    };
    heading
        .push(section(app, look, FOLDERS, t("section_folders"), || {
            folders(app, look, settings, narrow)
        }))
        .push(section(app, look, LEFT_OUT, t("section_left_out"), || {
            left_out(app, look, settings, narrow)
        }))
        .push(section(
            app,
            look,
            DESTINATIONS,
            t("section_destinations"),
            || destinations(app, look, settings),
        ))
        .push(section(app, look, SCHEDULE, t("section_schedule"), || {
            schedule(app, look, settings)
        }))
        .push(section(app, look, SEARCH, t("section_search"), || {
            search(app, look, settings)
        }))
        .push(section(app, look, RESTIC, t("section_restic"), || {
            restic(app, look, settings)
        }))
        .into()
}

fn folders<'a>(
    app: &'a App,
    look: &Look,
    settings: &'a Settings,
    narrow: bool,
) -> Element<'a, Message> {
    let lines = settings.folders.iter().map(|folder| {
        let gone = app.around.gone.contains(folder);
        let below = gone.then(|| t("folder_gone").to_string());
        entry(
            look,
            &folder.display().to_string(),
            below,
            Some((
                t("remove"),
                CopiesMessage::RemoveFolder(folder.clone()).into(),
            )),
        )
    });
    let typed = &app.copies.folder;
    let ready = !typed.trim().is_empty();
    let message = ready.then(|| CopiesMessage::AddTyped.into());
    let field = pieces::field(look, t("type_folder_here"), typed, |text| {
        CopiesMessage::TypedFolder(text).into()
    })
    .on_submit_maybe(message.clone());
    // Nothing to offer on a computer without Steam.
    let games = (settings.game_saves || !app.around.games.is_empty()).then(|| {
        let message = CopiesMessage::GameSaves(!settings.game_saves).into();
        pieces::switch(look, "game_saves", settings.game_saves, message)
    });
    body(look, t("folders_desc"))
        .extend(lines)
        .push(games)
        .push(add(look, narrow, field, message, CopiesMessage::PickFolder))
        .push(refusal(app, look))
        .push(line(look, t("folders_removed_desc")))
        .into()
}

fn left_out<'a>(
    app: &'a App,
    look: &Look,
    settings: &'a Settings,
    narrow: bool,
) -> Element<'a, Message> {
    let skip = settings.skip_caches;
    let message = CopiesMessage::SkipCaches(!skip).into();
    let toggle = pieces::switch(look, "skip_caches", skip, message);
    let caches = (skip && !app.around.scan.caches.is_empty()).then(|| {
        let list = app.around.scan.caches.iter().map(|cache| {
            entry(
                look,
                &cache.path.display().to_string(),
                Some(format!(
                    "{}, {}",
                    count("files", cache.files),
                    size_of(cache.bytes)
                )),
                Some((t("open_folder"), Message::ShowFile(cache.path.clone()))),
            )
        });
        Column::with_children(list).spacing(look.gap(6.0))
    });
    let kept = settings.kept_caches.iter().map(|path| {
        let message = CopiesMessage::SkipCache(path.clone()).into();
        entry(
            look,
            &path.display().to_string(),
            Some(t("cache_kept").to_string()),
            Some((t("exclude"), message)),
        )
    });
    let rules = settings.exclusions.iter().map(|rule| {
        entry(
            look,
            rule.as_str(),
            None,
            Some((
                t("remove"),
                CopiesMessage::RemoveExclusion(rule.clone()).into(),
            )),
        )
    });
    let typed = &app.copies.exclusion;
    let ready = !typed.trim().is_empty();
    let message = ready.then(|| CopiesMessage::AddExclusion.into());
    let field = pieces::field(look, t("type_exclusion"), typed, |text| {
        CopiesMessage::TypedExclusion(text).into()
    })
    .on_submit_maybe(message.clone());
    body(look, t("left_out_desc"))
        .push(toggle)
        .push(caches)
        .extend(kept)
        .extend(rules)
        .push(add(
            look,
            narrow,
            field,
            message,
            CopiesMessage::PickExclusion,
        ))
        .push(refusal(app, look))
        .into()
}

fn destinations<'a>(app: &'a App, look: &Look, settings: &'a Settings) -> Element<'a, Message> {
    let blocks = settings
        .destinations
        .iter()
        .map(|one| destination(app, look, one));
    let has_unfinished = settings.destinations.iter().any(|one| !one.is_ready());
    let label = if has_unfinished {
        "destination_continue"
    } else {
        "destination_add"
    };
    body(look, t("destinations_desc"))
        .extend(blocks)
        .push(pieces::button_on(
            look,
            t(label),
            Some(CopiesMessage::AddDestination.into()),
            look.ground,
        ))
        .into()
}

fn destination<'a>(app: &'a App, look: &Look, one: &'a Destination) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.surface);
    let muted = look.text_in(look.muted, look.surface);
    let path = one.address.to_string();
    let path = fit(
        &path,
        look.typo.regular,
        look.typo.sz(12),
        look.px(420.0),
        1,
    );
    let head = row![
        words(look, one.name.as_str(), 14, Weight::Bold, color),
        words(look, path, 12, Weight::Plain, muted),
    ]
    .spacing(look.gap(10.0))
    .align_y(Vertical::Center);

    if app.copies.removing.as_ref() == Some(&one.id) {
        return pieces::paper(
            look,
            column![
                head,
                words(look, t("remove_sure"), 13, Weight::Plain, color),
                row![
                    pieces::button_on(
                        look,
                        t("remove_yes"),
                        Some(CopiesMessage::RemoveForGood(one.id.clone()).into()),
                        look.surface
                    ),
                    pieces::button_on(
                        look,
                        t("keep"),
                        Some(CopiesMessage::Keep.into()),
                        look.surface
                    ),
                ]
                .spacing(look.gap(8.0)),
            ]
            .spacing(look.gap(10.0)),
        )
        .width(Length::Fill)
        .into();
    }

    let kind = |key: &str, disk: DiskKind| {
        pieces::choice(
            look,
            t(key),
            one.disk == disk,
            CopiesMessage::Kind(one.id.clone(), disk).into(),
            look.surface,
        )
        .into()
    };
    // Nobody plugs a server in.
    let kinds = one.address.folder().map(|_| {
        [
            kind("disk_fixed", DiskKind::AlwaysPlugged),
            kind("disk_removable", DiskKind::Removable),
        ]
    });
    let sheet = pieces::button_on(
        look,
        t("sheet_open"),
        one.is_ready()
            .then(|| SheetMessage::Load(one.id.clone()).into()),
        look.surface,
    );
    let remove = pieces::button_on(
        look,
        t("remove"),
        Some(CopiesMessage::Remove(one.id.clone()).into()),
        look.surface,
    );
    let unfinished = (!one.is_ready()).then(|| {
        words(
            look,
            t("destination_unfinished"),
            12,
            Weight::Plain,
            look.text_in(look.warning, look.surface),
        )
    });
    pieces::paper(
        look,
        column![head]
            .push(unfinished)
            .push(
                row(kinds
                    .into_iter()
                    .flatten()
                    .chain([sheet.into(), remove.into()]))
                .spacing(look.gap(8.0))
                .wrap()
                .vertical_spacing(look.gap(8.0)),
            )
            .spacing(look.gap(10.0)),
    )
    .padding(look.gap(14.0))
    .width(Length::Fill)
    .into()
}

fn schedule<'a>(app: &App, look: &Look, settings: &Settings) -> Element<'a, Message> {
    let automatic = settings.automatic;
    let message = CopiesMessage::Automatic(!automatic).into();
    let toggle = pieces::switch(look, "automatic", automatic, message);
    let last = app
        .status()
        .and_then(|status| status.last_pass)
        .map_or_else(
            || t("pass_never").to_string(),
            |at| t_with("pass_last", &[("when", &date::ago(at, &app.now))]),
        );
    let problem = app
        .status()
        .filter(|_| settings.is_ready())
        .and_then(|status| {
            let what = timer(status.timer, automatic)?;
            let can = status.timer != crate::engine::schedule::TimerState::Unsupported;
            let repair = can.then(|| {
                pieces::button_on(
                    look,
                    t("repair"),
                    Some(CopiesMessage::Repair.into()),
                    look.ground,
                )
            });
            Some(
                row![
                    words(
                        look,
                        what,
                        13,
                        Weight::Plain,
                        look.text_in(look.warning, look.ground)
                    )
                    .width(Length::Fill)
                ]
                .push(repair)
                .align_y(Vertical::Center),
            )
        });
    body(look, t("schedule_desc"))
        .push(toggle)
        .push(problem)
        .push(line(look, &last))
        .into()
}

fn search<'a>(app: &App, look: &Look, settings: &Settings) -> Element<'a, Message> {
    let message = CopiesMessage::Search(!settings.search).into();
    let toggle = pieces::switch(look, "search_on", settings.search, message);
    let bytes = app.around.names_size;
    let size = (settings.search && bytes > 0)
        .then(|| line(look, &t_with("search_size", &[("size", &size_of(bytes))])));
    body(look, t("search_desc")).push(toggle).push(size).into()
}

fn restic<'a>(app: &'a App, look: &Look, settings: &Settings) -> Element<'a, Message> {
    let found: Element<'a, Message> = match &app.copies.restic {
        None => line(look, t("restic_looks")),
        Some(Ok(restic)) => entry(
            look,
            &restic.program.display().to_string(),
            Some(t_with(
                "restic_found",
                &[("version", &restic.version.to_string())],
            )),
            None,
        ),
        Some(Err(failure)) => {
            let explanation = explain(failure);
            let command =
                install_command().map(|command| super::sheet::code(look, command, look.ground));
            column![words(
                look,
                format!("{} {}", explanation.what, explanation.todo),
                13,
                Weight::Plain,
                look.text_in(look.error, look.ground)
            )]
            .push(command)
            .spacing(look.gap(8.0))
            .into()
        }
    };
    let automatic = settings.restic.is_some().then(|| {
        pieces::button_on(
            look,
            t("restic_automatic"),
            Some(CopiesMessage::Restic(None).into()),
            look.ground,
        )
    });
    body(
        look,
        &t_with("restic_desc", &[("version", &OLDEST.to_string())]),
    )
    .push(found)
    .push(
        row![pieces::button_on(
            look,
            t("restic_pick"),
            Some(CopiesMessage::PickRestic.into()),
            look.ground
        )]
        .push(automatic)
        .spacing(look.gap(8.0)),
    )
    .into()
}

fn about<'a>(app: &App, look: &Look) -> Element<'a, Message> {
    let path_line = |key, path: Option<String>| {
        let path = path.unwrap_or_else(|| t("preferences_about_no_folder").to_string());
        line(look, &t_with(key, &[("path", &path)]))
    };
    let settings = app
        .places
        .as_ref()
        .map(|places| places.settings().display().to_string());
    widgets::category_heading(&look.typo, t(ABOUT_CATEGORY), t("preferences_about_desc"))
        .push(line(
            look,
            &t_with(
                "preferences_about_version",
                &[("version", env!("CARGO_PKG_VERSION"))],
            ),
        ))
        .push(line(look, t("preferences_about_license")))
        .push(line(
            look,
            &t_with(
                "preferences_about_source",
                &[("url", env!("CARGO_PKG_REPOSITORY"))],
            ),
        ))
        .push(line(look, t("preferences_about_restic")))
        .push(path_line("preferences_about_settings", settings))
        .push(path_line(
            "preferences_about_file",
            app.prefs_path
                .as_ref()
                .map(|path| path.display().to_string()),
        ))
        .push(path_line(
            "preferences_about_log",
            logging::file_path().map(|path| path.display().to_string()),
        ))
        .push(keys(look))
        // The bar of the list stands at the edge of the page.
        .width(Length::Fill)
        .into()
}

/// Every key, in two columns.
fn keys<'a>(look: &Look) -> Element<'a, Message> {
    const DO: [&str; 17] = [
        "keys_tab",
        "keys_space",
        "keys_enter",
        "keys_up",
        "keys_step",
        "keys_month",
        "keys_ends",
        "keys_copy",
        "keys_rescue",
        "keys_facts",
        "keys_preferences",
        "keys_again",
        "keys_type",
        "keys_versions",
        "keys_day",
        "keys_undo",
        "keys_close",
    ];
    let color = look.text_in(look.heading, look.ground);
    let lines = t("key_names").split('|').zip(DO).map(|(key, what)| {
        row![
            words(look, key, 12, Weight::Plain, color).width(look.px(210.0)),
            line(look, t(what)),
        ]
        .into()
    });
    column![words(
        look,
        t("preferences_about_keys"),
        13,
        Weight::Bold,
        color
    )]
    .extend(lines)
    .spacing(look.gap(4.0))
    .into()
}

/// The field that adds to a list, and the button that opens a window for it. On
/// two lines when the page is narrow, or the field would hold three letters.
fn add<'a>(
    look: &Look,
    narrow: bool,
    field: TextInput<'a, Message>,
    message: Option<Message>,
    browse: CopiesMessage,
) -> Element<'a, Message> {
    let buttons = row![
        pieces::button_on(look, t("add"), message, look.ground),
        pieces::button_on(look, t("browse"), Some(browse.into()), look.ground),
    ]
    .spacing(look.gap(8.0));
    if narrow {
        column![field, buttons].spacing(look.gap(8.0)).into()
    } else {
        row![field, buttons]
            .spacing(look.gap(8.0))
            .align_y(Vertical::Center)
            .into()
    }
}

/// The content of a section, under its description.
fn body<'a>(look: &Look, description: &str) -> Column<'a, Message> {
    column![line(look, description)]
        .spacing(look.gap(10.0))
        .padding(Padding {
            top: 0.0,
            right: 4.0,
            bottom: look.gap(14.0),
            left: 4.0,
        })
}

fn line<'a>(look: &Look, text: &str) -> Element<'a, Message> {
    words(
        look,
        text,
        12,
        Weight::Plain,
        look.text_in(look.muted, look.ground),
    )
    .into()
}

/// One thing of a list: its name, a word about it, and what can be done.
fn entry<'a>(
    look: &Look,
    name: &str,
    below: Option<String>,
    action: Option<(&str, Message)>,
) -> Element<'a, Message> {
    let name = fit(name, look.typo.regular, look.typo.sz(13), look.px(520.0), 2);
    let below = below.map(|below| line(look, &below));
    let texts = column![words(
        look,
        name,
        13,
        Weight::Plain,
        look.text_in(look.heading, look.ground)
    )]
    .push(below)
    .spacing(look.gap(1.0))
    .width(Length::Fill);
    let action =
        action.map(|(label, message)| pieces::button_on(look, label, Some(message), look.ground));
    row![texts]
        .push(action)
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center)
        .into()
}

fn refusal<'a>(app: &App, look: &Look) -> Option<Element<'a, Message>> {
    app.copies.refusal.map(|refusal| {
        words(
            look,
            refusal,
            12,
            Weight::Plain,
            look.text_in(look.error, look.ground),
        )
        .into()
    })
}
