// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip over the field: the score at the start, the wall's name in the
//! middle, and the timed powers, the lives, Pause and the Game menu at the
//! end. It stands on the window's own glass, and in full screen on the
//! picture itself.
//!
//! In a narrower window the parts leave one after the other: the name
//! first, then the powers, which move over the field, then Pause, which is
//! in the Game menu too, and the lives. The score and the menu stay.

use dukui::layout::Room;
use dukui::menu;
use dukui::prelude::*;
use dukui::{BRAND_FAMILY, Choices, Numerals, Weight, meter};

use super::play::Played;
use super::scenes;
use super::window::{AppCommand, Page, Rubble};
use super::words;
use crate::draw;
use crate::preferences::Mode;
use crate::rules::seen::Lasts;

/// How high the strip is.
pub(super) const HIGH: f64 = 42.0;

/// The narrowest strips that have the name, the powers, the key beside
/// Pause, Pause itself, and the lives.
const NAMED: f64 = 690.0;
const WITH_POWERS: f64 = 540.0;
const WITH_KEY: f64 = 430.0;
const WITH_BUTTON: f64 = 345.0;
const WITH_LIVES: f64 = 300.0;

/// The lives that show as balls, before they are a number.
const BALLS: u8 = 5;
/// How long a power's bar is.
const BAR: f64 = 44.0;

/// The strip of the game in the field. What it stands on is the page's.
pub(super) fn strip() -> Element<AppCommand> {
    responsive(|window: &Rubble, room: Room| match &window.played {
        Some(played) => of(played, room.width()),
        None => Element::empty(),
    })
    .height(Length::Fixed(HIGH))
}

fn of(played: &Played, width: f64) -> Element<AppCommand> {
    let named = width >= NAMED;
    let name = TextStyle::body().font(BRAND_FAMILY).size(15.0).weight(Weight::Semibold);
    row![
        figure(t!("score"), format::number(played.seen.score)),
        spacer(),
        named.then(|| text(words::title(&played.seen)).style(name).single_line()),
        named.then(spacer),
        (width >= WITH_POWERS).then(|| powers(played)),
        (width >= WITH_LIVES).then(|| lives(played.seen.lives)),
        (width >= WITH_BUTTON).then(|| beside(played, width >= WITH_KEY)),
        menu_button(t!("game-menu"), Rubble::game_menu),
    ]
    .spacing(8.0)
    .align(Align::Center)
    .padding(Inset::of(0.0, 0.0).start(12.0).end(10.0).bottom(2.0))
}

/// The powers over the field, where the strip has no room for them.
pub(super) fn powers_over(played: &Played, width: f64) -> Option<Element<AppCommand>> {
    let shows = width < WITH_POWERS && !played.seen.powers.is_empty() && !played.is_covered();
    shows.then(|| powers(played).padding(Inset::of(8.0, 8.0)))
}

/// A picture for each power that lasts, and a bar in its color.
fn powers(played: &Played) -> Element<AppCommand> {
    let pills = played.seen.powers.iter().map(|lasts| power(lasts, played.moves));
    row(pills).spacing(8.0).align(Align::Center)
}

fn power(lasts: &Lasts, moves: bool) -> Element<AppCommand> {
    let left = Duration::from_millis(u64::from(lasts.left_ms));
    let bar = meter(f64::from(lasts.left_ms), 0.0..=f64::from(lasts.of_ms));
    let bar = bar.fill_color(draw::power_color(lasts.power)).runs_out(left).held(!moves);
    let bar = bar.width(Length::Fixed(BAR));
    row![scenes::capsule(lasts.power), bar.accessible_name(lasts.power.label())]
        .spacing(5.0)
        .align(Align::Center)
        .tooltip(lasts.power.label())
        .key(lasts.power as u8)
}

fn lives(lives: u8) -> Element<AppCommand> {
    let balls = lives.min(if lives > BALLS { 1 } else { BALLS });
    let number = TextStyle::body().size(13.0).weight(Weight::Semibold);
    let number = number.numerals(Numerals::Tabular);
    row![
        scenes::lives(balls, lives),
        (lives > BALLS).then(|| text(t!("times", count = lives)).style(number)),
    ]
    .spacing(3.0)
    .align(Align::Center)
}

/// The button beside the menu: what the person wants most as the game
/// stands, with its key where there is room.
fn beside(played: &Played, with_key: bool) -> Element<AppCommand> {
    if !played.is_on() {
        return button(AppCommand::GoHome).into_element();
    }
    let (made, words) = if played.paused {
        (button(AppCommand::GoOn), t!("go-on"))
    } else {
        (button(AppCommand::Pause), t!("pause"))
    };
    if !with_key {
        return made.into_element();
    }
    let key = text(t!("key-p")).style(TextStyle::body().size(11.0)).color(Token::Muted);
    made.content(row![text(words), key].spacing(6.0).align(Align::Baseline)).into_element()
}

impl Rubble {
    /// The Game menu: everything that can be done from the field.
    pub(super) fn game_menu(&self) -> Menu<AppCommand> {
        let is_trial = self.played.as_ref().is_some_and(|played| played.is_trial);
        let home = if is_trial { AppCommand::BackToBuilding } else { AppCommand::GoHome };
        menu![
            t!("game-menu"),
            (self.page != Page::Home && !is_trial)
                .then(|| menu::item(AppCommand::NewGame(Some(Mode::Journey)))),
            menu::item(AppCommand::StartAgain),
            menu::separator(),
            menu::item(AppCommand::Pause),
            menu::separator(),
            menu::item(AppCommand::ShowStatistics),
            menu::separator(),
            menu::item(Standard::FullScreen),
            menu::item(Standard::Preferences),
            menu::item(AppCommand::HowToPlay),
            menu::separator(),
            menu::item(home),
        ]
    }
}
