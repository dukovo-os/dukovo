// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip over the field: the score and the best at the start, a boss
//! with its parts in the middle, the ships, Pause and the Game menu at the
//! end. It stands on the window's own glass, and in full screen on the sky
//! itself, between what stands beside the field.
//!
//! Where nothing stands beside the field, the stage's name is in the middle,
//! and before the ships a button that sends the Zap once it is ready. In a
//! narrower window the parts leave one after the other: the best score
//! first, then the middle, then the ships, then Pause, which is in the Game
//! menu too.

use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::menu;
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::Color;
use dukui::{BRAND_FAMILY, CanvasCx, Weight};

use super::sides::{self, Sides};
use super::window::{AppCommand, Played, Zappers};
use super::{scenes, words};
use crate::preferences::Action;
use crate::world::{Counts, Fight};

/// How high the strip is.
pub(super) const HIGH: f64 = 42.0;

/// The room each part takes, with the gap after it, in the order in which
/// the parts get theirs: the score and the menu always have theirs, and
/// where nothing stands beside the field the button that sends the Zap.
const GAP: f64 = 12.0;
const ENDS: f64 = 22.0;
const SCORE: f64 = 130.0;
const MENU: f64 = 76.0;
const ZAP: f64 = 90.0;
const PAUSE: f64 = 74.0;
const KEY: f64 = 16.0;
const SHIP: f64 = 24.0;
/// The narrowest a boss or a stage's name is.
const BOSS: f64 = 116.0;
const NAME: f64 = 190.0;
const BEST: f64 = 130.0;

/// The most ships that show as pictures; more are a number beside one.
const MOST_SHIPS: u8 = 5;
/// The widths of the bars of a boss's parts and of its last one, and the
/// height of each.
const PART: f64 = 44.0;
const LAST: f64 = 92.0;
const BAR: f64 = 6.0;
const BAR_GAP: f64 = 3.0;

/// The parts of a strip that have room.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Parts {
    pause: bool,
    ships: bool,
    /// How wide the middle may be.
    middle: Option<f64>,
    best: bool,
    key: bool,
}

impl Parts {
    /// Those of a strip of this `width`, `folded` if nothing stands beside
    /// the field.
    fn in_room(width: f64, folded: bool, counts: &Counts) -> Parts {
        let mut left = width - ENDS - SCORE - MENU - if folded { ZAP } else { 0.0 };
        let mut has = |part: f64| {
            let fits = left >= part;
            left -= if fits { part } else { 0.0 };
            fits
        };
        let pause = has(PAUSE);
        let shown = if counts.ships > MOST_SHIPS { 2 } else { counts.ships };
        let ships = has(SHIP * f64::from(shown) + GAP);
        let middle = if counts.boss.is_some() { BOSS } else { NAME };
        let has_middle = (counts.boss.is_some() || folded) && has(middle);
        let (best, key) = (has(BEST), has(KEY));
        let middle = has_middle.then_some(middle + left);
        Parts { pause, ships, middle, best, key }
    }
}

/// The strip of `played`, as wide as the window. What stands at the
/// `sides` isn't on it. What it stands on is the page's.
pub(super) fn strip(
    window: &Zappers,
    played: &Played,
    width: f64,
    sides: Option<Sides>,
) -> Element<AppCommand> {
    let counts = &played.counts;
    let room = width / system::accessibility().text_size().max(1.0);
    let parts = Parts::in_room(room, sides.is_none(), counts);
    let best =
        window.book.get().results.best_with(played.game.choice(), counts.score, counts.helped);
    let middle = parts.middle.map(|wide| match &counts.boss {
        Some(fight) => boss(fight, counts.name, wide),
        None => title(counts),
    });
    let zap = sides.is_none().then(|| zap(window, counts)).flatten();
    row![
        figure(t!("score"), format::number(counts.score)),
        parts.best.then(|| figure(t!("best"), format::number(best))),
        spacer(),
        middle,
        parts.middle.map(|_| spacer()),
        zap,
        parts.ships.then(|| ships(counts.ships)),
        parts.pause.then(|| beside(window, played, parts.key)),
        menu_button(t!("game-menu"), Zappers::game_menu),
    ]
    .spacing(GAP)
    .align(Align::Center)
    .padding(Inset::of(0.0, 0.0).start(12.0).end(10.0).bottom(2.0))
    .height(Length::Fixed(HIGH))
    .context_menu(Zappers::game_menu)
}

fn title(counts: &Counts) -> Element<AppCommand> {
    let style = TextStyle::body().font(BRAND_FAMILY).size(13.5).weight(Weight::Semibold);
    text(words::stage_in(counts.stage, counts.round)).style(style).single_line().into_element()
}

/// The prominent button that sends the Zap, once it can be sent.
fn zap(window: &Zappers, counts: &Counts) -> Option<Element<AppCommand>> {
    let is_ready = counts.zap >= counts.zap_full && window.is_going();
    let key = sides::zap_key(&window.preferences.get());
    let content = keyed(t!("zap"), key);
    is_ready.then(|| button(AppCommand::Zap).prominent().content(content).into_element())
}

/// The words of a button with the key that does the same.
fn keyed(words: Text, key: Option<Text>) -> Element<AppCommand> {
    let key = key.map(|key| text(key).style(TextStyle::body().size(11.0)));
    row![text(words), key].spacing(6.0).align(Align::Baseline)
}

/// The ships there are, as small pictures.
fn ships(ships: u8) -> Element<AppCommand> {
    let shown = if ships > MOST_SHIPS { 1 } else { ships };
    let number = (ships > MOST_SHIPS).then(|| text(t!("times", count = ships)));
    let pictures = row((0..shown).map(|at| scenes::small_ship().key(at))).spacing(2.0);
    row![pictures, number]
        .spacing(4.0)
        .align(Align::Center)
        .read_as_one()
        .accessible_name(t!("ships", ships = ships))
}

/// A boss: its name over a bar for each part, no wider than `most`.
fn boss(fight: &Fight, name: &'static str, most: f64) -> Element<AppCommand> {
    let style = TextStyle::body().font(BRAND_FAMILY).size(13.5).weight(Weight::Semibold);
    let left = fight.parts.iter().filter(|part| part.0 > 0).count();
    let (parts, key) = (fight.parts.clone(), fight.parts.clone());
    let count = fight.parts.len();
    let width = PART * count.saturating_sub(1) as f64 + LAST + BAR_GAP * count as f64;
    let bars = canvas(move |painter, cx: &CanvasCx<'_, '_>| draw_parts(painter, cx, &parts))
        .redraw_when(&key)
        .describe(t!("parts-left", left = left, of = count))
        .width(Length::Fixed(width.min(most - GAP)))
        .height(Length::Fixed(BAR));
    col![text(Text::data(name)).style(style).single_line(), bars].spacing(3.0).align(Align::Center)
}

/// A bar for each part, the last one the longest: how much of it is left.
fn draw_parts(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, parts: &[(u16, u16)]) {
    let ink = cx.color(Token::Text);
    let (part, last): (Color, Color) = if cx.high_contrast() {
        (ink, ink)
    } else {
        (cx.color(Token::Highlight), cx.color(Token::Bad))
    };
    let whole = PART * parts.len().saturating_sub(1) as f64
        + LAST
        + BAR_GAP * parts.len().saturating_sub(1) as f64;
    let unit = (cx.size().width / whole).min(1.0);
    let mut from = 0.0;
    for (number, &(left, of)) in parts.iter().enumerate() {
        let is_last = number + 1 == parts.len();
        let (long, color) = if is_last { (LAST, last) } else { (PART, part) };
        let long = long * unit;
        let at = |from: f64| if cx.right_to_left() { cx.size().width - from - long } else { from };
        let bar = |long: f64| {
            let place = Rect::new(Point::new(at(from), 0.0), Size::new(long, BAR));
            RoundedRect::new(place, BAR / 2.0)
        };
        painter.fill(&bar(long), ink.with_alpha(0.22));
        if left > 0 {
            let full = long * f64::from(left) / f64::from(of.max(1));
            painter.fill(&bar(full.max(BAR)), color);
        }
        from += long + BAR_GAP * unit;
    }
}

/// The button beside the menu: what the person wants most as the game
/// stands, with its key where there is room.
fn beside(window: &Zappers, played: &Played, with_key: bool) -> Element<AppCommand> {
    if played.is_over() {
        return button(AppCommand::GoHome).into_element();
    }
    if played.paused {
        return button(AppCommand::GoOn).into_element();
    }
    let keys = &window.preferences.get().keys;
    let key = keys.places(Action::Pause).into_iter().flatten().next().map(KeyCode::label);
    button(AppCommand::Pause).content(keyed(t!("pause"), key.filter(|_| with_key))).into_element()
}

impl Zappers {
    /// The Game menu: everything that can be done in the field.
    pub(super) fn game_menu(&self) -> Menu<AppCommand> {
        menu![
            t!("game-menu"),
            menu::item(AppCommand::NewGame(None)),
            menu::item(AppCommand::StartFromTheFirst),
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
            menu::item(AppCommand::GoHome),
        ]
    }
}
