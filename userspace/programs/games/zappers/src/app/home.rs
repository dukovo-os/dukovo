// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The home page: the person's own sky. The way through it goes from figure
//! to figure, those of cleared stages joined up, and beside it stand the
//! speed, the best scores and Endless.
//!
//! Everything stands on a night sky that goes on to the window's edges, in a
//! light window too. In a narrower window the plates stand under the sky and
//! the page scrolls.

use dukui::layout::{Room, Size};
use dukui::prelude::*;
use dukui::style::{ControlSize, Scheme};
use dukui::{BRAND_FAMILY, Numerals, Weight};

use super::map::{DRAWN, map};
use super::window::{AppCommand, Zappers};
use super::{scenes, words};
use crate::kept::{Results, Way};
use crate::preferences::PreferencesCommand;
use crate::rules::Speed;
use crate::stages;

/// The width of the plates beside the sky, and the room round the page and
/// between them.
const PLATES: f64 = 250.0;
const AROUND: f64 = 30.0;
const ABOVE: f64 = 22.0;
const BELOW: f64 = 14.0;
const GAP: f64 = 16.0;
/// The smallest page that has the plates beside the sky.
const BESIDE: Size = Size { width: 780.0, height: 500.0 };
/// Where the first plate begins.
const PLATES_TOP: f64 = 112.0;
/// How much of the page's height the title and the buttons take.
const TITLE: f64 = 66.0;
const BUTTONS: f64 = 64.0;
/// A page that is narrower has a smaller title.
const NARROW: f64 = 340.0;
/// The best scores that show.
const SHOWN: usize = 3;

/// The stage the ring stands round while none is chosen: that of the game
/// under way, or the last one reached.
pub(super) fn current(results: &Results, under_way: Option<u8>) -> u8 {
    under_way.unwrap_or(results.reached).min(results.reached).max(1)
}

/// The page of `window`.
pub(super) fn page(_: &Zappers) -> Element<AppCommand> {
    let page = responsive(|window: &Zappers, room: Room| {
        let words = system::accessibility().text_size().max(1.0);
        if room.width() >= BESIDE.width * words && room.height() >= BESIDE.height * words {
            stack![scenes::sky(true), beside(window, room)]
        } else {
            // What scrolls would come to lie on the planet.
            stack![scenes::sky(false), under(window, room)]
        }
    });
    page.scheme(Scheme::Dark)
}

/// The page with the plates beside the sky.
fn beside(window: &Zappers, room: Room) -> Element<AppCommand> {
    let wide = (room.width() - PLATES - 2.0 * GAP - AROUND).min(DRAWN.width * 2.2);
    let high = room.height() - ABOVE - BELOW - TITLE - BUTTONS;
    let sky = col![
        title(false),
        map(window, Size::new(wide, high)).align_self(Align::Center),
        spacer(),
        buttons(window),
    ]
    .spacing(0.0)
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Inset::default().top(ABOVE).bottom(BELOW).start(GAP));
    let plates = col(plates(window)
        .into_iter()
        .enumerate()
        .map(|(at, plate)| card(plate).over_scene().width(Length::Fixed(PLATES)).key(at)));
    let plates = plates.spacing(14.0).padding(Inset::default().top(PLATES_TOP).end(AROUND));
    row![sky, plates].spacing(GAP).align(Align::Start).height(Length::Fill)
}

/// The page with everything one under the other, which scrolls.
fn under(window: &Zappers, room: Room) -> Element<AppCommand> {
    let width = room.width() - 2.0 * 14.0;
    let plate_width = if width >= 2.0 * PLATES + GAP { (width - GAP) / 2.0 } else { width };
    let plates = plates(window)
        .into_iter()
        .enumerate()
        .map(|(at, plate)| card(plate).over_scene().width(Length::Fixed(plate_width)).key(at));
    let content = col![
        title(width < NARROW),
        buttons(window),
        map(window, Size::new(width, f64::MAX)).align_self(Align::Center),
        wrap(plates).spacing(GAP),
    ]
    .spacing(12.0)
    .width(Length::Fixed(width));
    scroll(content).around(Inset::vertical(16.0).horizontal(14.0)).id("home").into_element()
}

fn title(is_narrow: bool) -> Element<AppCommand> {
    let name = text(t!("app-name"));
    let motto = text(t!("motto")).style(TextStyle::body().size(13.5));
    col![if is_narrow { name.title() } else { name.large_title() }, motto]
        .spacing(0.0)
        .padding(Inset::default().start(GAP - 2.0))
}

/// The buttons that start: the prominent one goes on with the game under
/// way, or after the last boss beaten, or plays the figure that is chosen.
fn buttons(window: &Zappers) -> Element<AppCommand> {
    let book = window.book.get();
    let from = book.results.goes_on_from();
    let mut all = Vec::new();
    if let Some(stage) = window.chosen {
        all.push(AppCommand::PlayStage(stage));
    }
    if let Some(game) = book.under_way() {
        all.push(AppCommand::GoOnIn { stage: game.seen().stage });
    }
    if from > 1 {
        all.push(AppCommand::StartAt { stage: from });
    }
    all.push(AppCommand::StartFromTheFirst);
    // What there is no room for is in the figures' menu.
    all.truncate(3);
    let about = window.chosen.map(|stage| {
        let state = words::figure_about(stage, &book.results);
        text(t!("figure-said", stage = words::stage(stage), state = state))
            .style(TextStyle::body().size(12.5))
    });
    let waits = (window.chosen.is_none() && book.under_way().is_some() && book.was_closed)
        .then(|| text(t!("was-closed")).style(TextStyle::body().size(12.5)));
    let made = all.into_iter().enumerate().map(|(at, command)| {
        let button = button(command);
        if at == 0 {
            let button = button.prominent().control_size(ControlSize::Scene);
            button.initial_focus().id("onward").key(at)
        } else {
            button.control_size(ControlSize::Scene).key(at)
        }
    });
    col![about, waits, wrap(made).spacing(10.0)]
        .spacing(8.0)
        .padding(Inset::default().start(GAP - 2.0))
}

/// What each plate holds: the speed and the best at it, the sky in numbers,
/// and Endless.
fn plates(window: &Zappers) -> Vec<Element<AppCommand>> {
    let book = window.book.get();
    let (results, speed) = (&book.results, window.preferences.get().speed);
    let (joined, gold) = (results.sky.len(), results.gold());
    let muted = |words: Text| text(words).style(small()).color(Token::Muted);
    let count = TextStyle::body().font(BRAND_FAMILY).size(20.0).weight(Weight::Semibold);
    let endless = results.has_endless().then(|| button(AppCommand::PlayEndless));
    vec![
        col![
            heading(t!("speed"), None),
            choice(speed, PreferencesCommand::Speed).segmented(),
            heading(t!("best-at", speed = dukui::Choices::label(&speed)), None)
                .padding(Inset::default().top(6.0)),
            best(results, speed),
        ]
        .spacing(7.0),
        col![
            heading(t!("your-sky"), None),
            text(t!("some-of", count = joined, of = stages::COUNT)).style(count),
            muted(if gold > 0 { t!("in-gold", count = gold) } else { t!("in-gold-none") }),
        ]
        .spacing(4.0),
        col![
            heading(t!("endless"), (!results.has_endless()).then(|| t!("endless-after"))),
            muted(t!("endless-about")),
            endless,
        ]
        .spacing(7.0),
    ]
}

fn small() -> TextStyle {
    TextStyle::body().size(12.0)
}

fn heading(title: Text, about: Option<Text>) -> Element<AppCommand> {
    row![
        text(title)
            .style(TextStyle::body().size(13.5).weight(Weight::Semibold))
            .into_element()
            .heading_level(2),
        about.map(|about| text(about).style(small()).color(Token::Muted)),
    ]
    .spacing(8.0)
    .align(Align::Baseline)
}

/// The best games at `speed`.
fn best(results: &Results, speed: Speed) -> Element<AppCommand> {
    let list = results.best_list(Way::Stages, speed);
    if list.is_empty() {
        return text(t!("no-games-yet")).style(small()).color(Token::Muted).into_element();
    }
    let rows = list.iter().take(SHOWN).enumerate().map(|(at, best)| {
        row![
            text(format::number(at as u32 + 1))
                .style(small())
                .color(Token::Muted)
                .width(Length::Fixed(14.0)),
            text(format::month_day(best.day)).style(small()),
            spacer(),
            text(format::number(best.points))
                .style(small().weight(Weight::Semibold).numerals(Numerals::Tabular)),
        ]
        .spacing(6.0)
        .read_as_one()
        .key(at)
    });
    col(rows).spacing(3.0)
}
