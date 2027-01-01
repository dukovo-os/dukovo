// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip over the board: the mines left and the time at the start, the
//! board's name in the middle, Flag mode, Pause and the Game menu at the end.
//! It stands on the window's own glass.
//!
//! In a narrower window the parts leave one after the other: the name first,
//! then the keys on the buttons, then the time, then Pause, which is in the
//! Game menu too. The mines left stay, and Flag mode, which a finger needs.

use dukui::layout::Room;
use dukui::menu;
use dukui::prelude::*;
use dukui::style::{Border, Corner, Outline};
use dukui::{BRAND_FAMILY, Weight};

use super::play::Played;
use super::window::{AppCommand, Mosaic};
use super::words;
use crate::preferences::{Act, PreferencesCommand};
use crate::say;

/// How high the strip is.
const HIGH: f64 = 42.0;

/// The narrowest strips that have the name, which has more room once the
/// board is over, the keys on the buttons, the
/// time, the buttons beside the menu and the whole word for the mines.
const NAMED: f64 = 690.0;
const NAMED_WHEN_OVER: f64 = 480.0;
const WITH_KEYS: f64 = 560.0;
const WITH_TIME: f64 = 340.0;
const WITH_PAUSE: f64 = 440.0;
const WITH_WORD: f64 = 300.0;
/// What the mark of a game played with help takes of them.
const HELPED: f64 = 45.0;

/// The strip of the board on the table.
pub(super) fn strip() -> Element<AppCommand> {
    responsive(|window: &Mosaic, room: Room| match &window.played {
        Some(played) => versions(window, played, room.width()),
        None => Element::empty(),
    })
    .height(Length::Fixed(HIGH))
    .extend_glass()
}

/// The strip as it is in a `width` that English words have room in, and after
/// it as it is in each narrower one, for longer words and larger ones.
fn versions(window: &Mosaic, played: &Played, width: f64) -> Element<AppCommand> {
    let narrower = [NAMED, WITH_KEYS, NAMED_WHEN_OVER, WITH_PAUSE, WITH_TIME, WITH_WORD];
    let narrower = narrower.into_iter().map(|least| least - 1.0).filter(|less| *less < width);
    first_fit(std::iter::once(width).chain(narrower).map(|width| of(window, played, width)))
}

fn of(window: &Mosaic, played: &Played, width: f64) -> Element<AppCommand> {
    let named = width >= if played.is_on() { NAMED } else { NAMED_WHEN_OVER };
    let seen = &played.seen;
    // The mark of a game played with help takes the time's place.
    let width_left = if seen.helped { width - HELPED } else { width };
    let mines = if width_left >= WITH_WORD { t!("mines-left") } else { t!("left") };
    let time = (width_left >= WITH_TIME && !(played.paused && width < WITH_PAUSE))
        .then(|| figure(t!("time"), words::time(seen.played_ms)));
    let style = TextStyle::body().font(BRAND_FAMILY).size(15.0).weight(Weight::Semibold);
    row![
        row![figure(mines, format::number(seen.mines_left)), time].spacing(18.0),
        spacer(),
        named.then(|| text(words::board(seen)).style(style).single_line()),
        named.then(spacer),
        seen.helped.then(|| helped(width)),
        buttons(window, played, width),
    ]
    .spacing(8.0)
    .align(Align::Center)
    .padding(Inset::default().start(12.0).end(10.0).bottom(2.0))
}

/// The mark of a game that was played with help: the star alone where there
/// is no room for the words.
fn helped(width: f64) -> Element<AppCommand> {
    let words = (width >= WITH_KEYS)
        .then(|| text(t!("with-help")).style(TextStyle::body().size(12.0)).single_line());
    row![dukui::icon::decorative("starred"), words]
        .spacing(5.0)
        .align(Align::Center)
        .padding(Inset::vertical(2.0).horizontal(9.0))
        .clip(Outline::Rounded(Corner::Balloon))
        .border(Border::Normal)
        .tooltip(t!("with-help-about"))
        .accessible_name(t!("say-helped"))
}

/// The buttons at the end, as the board stands: what the person wants most,
/// and the menu.
fn buttons(window: &Mosaic, played: &Played, width: f64) -> Element<AppCommand> {
    let menu = || menu_button(t!("game-menu"), Mosaic::game_menu);
    if !played.is_on() {
        return menu().into_element();
    }
    let key = |key: Text| text(key).style(TextStyle::body().size(11.0)).color(Token::Muted);
    // There is room beside three words, and beside one.
    let has_keys = width >= WITH_KEYS || (width < WITH_PAUSE && !played.seen.helped);
    let with_key = |words: Text, name: Option<Text>| {
        let name = name.filter(|_| has_keys).map(key);
        row![text(words), name].spacing(6.0).align(Align::Baseline)
    };
    if played.paused {
        let words = row![text(t!("go-on")), key(t!("key-p"))];
        let go_on = button(AppCommand::GoOn).prominent();
        let go_on = go_on.content(words.spacing(6.0).align(Align::Baseline)).id("onward");
        return row![go_on, (width >= WITH_TIME).then(menu)].spacing(16.0);
    }
    let preferences = window.preferences.get();
    let [key, _] = preferences.keys.places(Act::Flag);
    let words = if width >= WITH_PAUSE { t!("flag-mode") } else { t!("flag") };
    let flag = toggle(preferences.flag_mode, PreferencesCommand::FlagMode)
        .as_button()
        .content(with_key(words, key.map(KeyCode::label)))
        .accessible_name(t!("flag-mode"));
    let pause = (width >= WITH_PAUSE)
        .then(|| button(AppCommand::Pause).content(with_key(t!("pause"), Some(t!("key-p")))));
    let spacing = if width >= WITH_KEYS { 16.0 } else { 8.0 };
    row![flag, pause, menu()].spacing(spacing)
}

impl Mosaic {
    /// The Game menu: everything that can be done with a board.
    pub(super) fn game_menu(&self) -> Menu<AppCommand> {
        let flag_mode = self.preferences.get().flag_mode;
        menu![
            t!("game-menu"),
            menu::item(AppCommand::NewGame(None)),
            menu::item(AppCommand::NewToday),
            menu::item(AppCommand::StartAgain),
            menu::separator(),
            menu::check_item(flag_mode, PreferencesCommand::FlagMode),
            menu::item(AppCommand::Pause),
            menu::item(AppCommand::Larger),
            menu::item(AppCommand::Smaller),
            menu::separator(),
            menu::item(AppCommand::ShowDays),
            menu::item(AppCommand::ShowStatistics),
            menu::item(AppCommand::ShowPictures),
            menu::item(AppCommand::SavePicture),
            menu::separator(),
            menu::item(Standard::FullScreen),
            menu::item(Standard::Preferences),
            menu::item(AppCommand::HowToPlay),
            menu::separator(),
            menu::item(AppCommand::GoHome),
        ]
    }
}

/// What the reader calls the board: its name and how it stands.
pub(super) fn described(played: &Played) -> Text {
    t!("board-named", game = words::board(&played.seen), about = say::board(&played.seen))
}
