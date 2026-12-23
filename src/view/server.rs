//! Copies on a server: the questions of the setup, and the comparison of two
//! fingerprints the day it has another one.

use super::folders::CardFace;
use super::pieces::{self, Weight, words};
use super::sheet;
use crate::app::server::{ADDRESS, Met, ServerForm, ServerMessage, Stranger};
use crate::app::setup::{Setup, Step};
use crate::app::{App, Message};
use crate::i18n::{t, t_with};
use crate::ui::Look;
use crate::ui::shape::{Card, Kind};
use crate::wording::amount::size as size_of;
use iced::alignment::Vertical;
use iced::widget::{column, container, row};
use iced::{Element, Padding};

/// The server is chosen and answers: the cards of the other places have nothing more to
/// say, and would push what is left to answer out of sight.
pub fn connected<'a>(look: &Look, form: &ServerForm) -> Option<Element<'a, Message>> {
    let server = &form.met()?.server;
    let address = format!("{}@{}", server.user, server.host);
    let color = look.text_in(look.heading, look.ground);
    let message = ServerMessage::Address(form.address.clone());
    Some(
        row![
            words(look, address, 15, Weight::Bold, color),
            pieces::button_on(look, t("server_change"), Some(message.into()), look.ground),
        ]
        .spacing(look.gap(14.0))
        .align_y(Vertical::Center)
        .wrap()
        .into(),
    )
}

/// The card beside those of the disks.
pub fn card<'a>(look: &Look, setup: &Setup) -> Element<'a, Message> {
    let spot = setup.place.as_ref().map(|place| &place.spot);
    let spot = spot.filter(|spot| spot.address.server().is_some());
    let card = CardFace {
        kind: Kind::Disk,
        card: if setup.server.is_some() {
            Card::Chosen
        } else {
            Card::Apart
        },
        name: t("card_server").to_string(),
        below: match spot.map(|spot| spot.space) {
            Some(Some(space)) => t_with("card_free", &[("size", &size_of(space.free))]),
            Some(None) => t("card_server_ready").to_string(),
            None => t("card_server_what").to_string(),
        },
        below_color: None,
    };
    let hint = t("server_risk").to_string();
    card.show(look, Some(hint), |press| {
        press.on_press(ServerMessage::Choose.into())
    })
}

/// Its address, port and folder.
pub fn form<'a>(look: &Look, form: &'a ServerForm) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    let field = |title: &str,
                 holder: &'a str,
                 value: &'a str,
                 width: f32,
                 on: fn(String) -> ServerMessage| {
        let field = pieces::field(look, holder, value, move |text| on(text).into())
            .on_submit(ServerMessage::Call.into())
            .width(look.px(width));
        (words(look, t(title), 11, Weight::Plain, muted), field)
    };
    let titled = |(title, field)| column![title, field].spacing(look.gap(3.0));
    let (title, address) = field(
        "server_address",
        t("server_address_like"),
        &form.address,
        270.0,
        ServerMessage::Address,
    );
    row![
        column![title, address.id(ADDRESS)].spacing(look.gap(3.0)),
        titled(field(
            "server_port",
            "22",
            &form.port,
            80.0,
            ServerMessage::Port
        )),
        titled(field(
            "server_path",
            crate::NAME,
            &form.path,
            250.0,
            ServerMessage::Path
        )),
    ]
    .spacing(look.gap(12.0))
    .align_y(Vertical::Bottom)
    .wrap()
    .vertical_spacing(look.gap(8.0))
    .into()
}

/// What a copy on a server does not protect from.
pub fn risk<'a>(look: &Look) -> Element<'a, Message> {
    let muted = look.text_in(look.muted, look.ground);
    words(look, t("server_risk"), 12, Weight::Plain, muted).into()
}

/// Are the two things to do on a server on the screen?
pub fn is_met(setup: &Setup) -> bool {
    let form = setup.server.as_ref();
    setup.step == Step::Disk && setup.place.is_none() && form.is_some_and(|one| one.met().is_some())
}

/// The two things to do on the server before the first connection.
pub fn introduce<'a>(look: &Look, met: &Met) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.ground);
    let line = |text: &str, weight| words(look, text, 13, weight, color);
    let copied = Message::CopyText(met.line.clone());
    let command = command(&met.key.kind);
    let copy_command = Message::CopyText(command.clone());
    // The copies that are made there already stop with a new key, or go on with whoever
    // shows it.
    let about = |text: String, color, weight| words(look, text, 13, weight, color);
    let other = met
        .before
        .as_ref()
        .filter(|_| met.is_stranger())
        .map(|before| {
            let muted = look.text_in(look.muted, look.ground);
            let warning = look.text_in(look.error, look.ground);
            column![
                about(
                    t_with("server_before", &[("fingerprint", before)]),
                    muted,
                    Weight::Plain
                ),
                about(t("server_is_other").to_string(), warning, Weight::Bold),
            ]
            .spacing(look.gap(7.0))
        });
    let is_known = met.before.is_some() && other.is_none();
    let known = is_known.then(|| {
        let safe = look.text_in(look.safe, look.ground);
        about(t("server_is_known").to_string(), safe, Weight::Plain)
    });
    column![
        line(t("server_compare"), Weight::Bold),
        sheet::code(look, &met.key.fingerprint, look.ground),
    ]
    .push(other)
    .push(known)
    .extend([
        line(t("server_compare_how"), Weight::Plain).into(),
        with_copy(look, &command, copy_command),
        container(line(t("server_give_key"), Weight::Bold))
            .padding(Padding::ZERO.top(look.gap(6.0)))
            .into(),
        line(t("server_give_key_how"), Weight::Plain).into(),
        with_copy(look, &met.line, copied),
    ])
    .spacing(look.gap(7.0))
    .into()
}

/// A text for a terminal or a file of the server, and the button that copies it.
fn with_copy<'a>(look: &Look, text: &str, copy: Message) -> Element<'a, Message> {
    row![
        container(sheet::code(look, text, look.ground)).max_width(look.px(560.0)),
        pieces::button_on(look, t("copy"), Some(copy), look.ground),
    ]
    .spacing(look.gap(8.0))
    .align_y(Vertical::Center)
    .wrap()
    .vertical_spacing(look.gap(6.0))
    .into()
}

/// The main button while the server is not known yet: what it says and does.
pub fn next(form: &ServerForm) -> (&'static str, Option<Message>) {
    let is_free = !form.is_waiting();
    if let Some(met) = form.met() {
        return (
            if met.is_stranger() {
                "server_trust"
            } else {
                "server_connect"
            },
            is_free.then(|| ServerMessage::Recognise.into()),
        );
    }
    let is_possible = is_free && !form.address.trim().is_empty();
    (
        "server_call",
        is_possible.then(|| ServerMessage::Call.into()),
    )
}

/// What the window waits for.
pub fn waits_for(form: &ServerForm) -> Option<&'static str> {
    form.is_waiting().then(|| {
        t(if form.met().is_some() {
            "server_tries"
        } else {
            "server_calls"
        })
    })
}

/// What gives the fingerprint on the server itself.
fn command(kind: &str) -> String {
    format!("ssh-keygen -lf /etc/ssh/ssh_host_{kind}_key.pub")
}

/// A server that has another key: the two fingerprints, and the way to accept the new
/// one, which no other button does.
pub fn stranger<'a>(app: &App, look: &Look, stranger: &Stranger) -> Element<'a, Message> {
    let color = look.text_in(look.heading, look.surface);
    let muted = look.text_in(look.muted, look.surface);
    let Some(key) = &stranger.now else {
        return row![
            pieces::dots(look, look.safe, app.now.second()),
            words(look, t("server_calls"), 12, Weight::Plain, muted),
        ]
        .spacing(look.gap(10.0))
        .align_y(Vertical::Center)
        .into();
    };
    let before = stranger.before.as_ref().map(|before| {
        let text = t_with("server_before", &[("fingerprint", before)]);
        words(look, text, 12, Weight::Plain, muted)
    });
    column![
        words(look, t("server_now"), 13, Weight::Bold, color),
        sheet::code(look, &key.fingerprint, look.surface),
    ]
    .push(before)
    .push(words(
        look,
        t("server_compare_how"),
        13,
        Weight::Plain,
        color,
    ))
    .push(sheet::code(look, &command(&key.kind), look.surface))
    .push(pieces::button_on(
        look,
        t("server_trust"),
        Some(ServerMessage::TrustAgain.into()),
        look.surface,
    ))
    .spacing(look.gap(8.0))
    .into()
}
