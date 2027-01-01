// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The home page: the five solitaires, their choices, the deck, today's
//! deal and the one button that starts.
//!
//! Everything stands on the cloth of the solitaire that is chosen. In a
//! narrow window the plates stand one under the other and the page scrolls.

use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::{Border, ControlSize};
use dukui::{Choices, Weight};

use super::scenes::Wears;
use super::window::{AppCommand, Suits};
use super::{scenes, words};
use crate::preferences::{Deals, Preferences, PreferencesCommand};
use crate::rules::Kind;

/// The widest the page's plates are together.
const WIDEST: f64 = 880.0;
/// The width of a solitaire's card, and its least in a pair; the gap between
/// two, and how high the picture is; the width of the deck's plate beside
/// the choices, and the gap between them.
const WAY: f64 = 166.0;
const LEAST_WAY: f64 = 140.0;
const WAYS_GAP: f64 = 12.0;
const WAY_HIGH: f64 = 108.0;
const DECK: f64 = 444.0;
const GAP: f64 = 16.0;
/// The narrowest page on which the deck's plate stands beside the choices.
const BESIDE: f64 = 800.0;
/// The lowest page that has its buttons in sight under the choices. On a
/// smaller one they come first.
const STILL: f64 = 520.0;
/// The size of the words on the largest buttons.
const LARGE: f32 = 15.0;
/// The width of the field for the number of a deal.
const NUMBER: f64 = 104.0;
/// The width of a back on the deck's plate, and the side of a cloth.
const BACK: f64 = 40.0;
const CLOTH: f64 = 46.0;

/// The page of `window`.
pub(super) fn page(window: &Suits) -> Element<AppCommand> {
    let page = responsive(|window: &Suits, room: Room| {
        let round = round(room);
        let width = (room.width() - 2.0 * round).min(WIDEST);
        let is_small = width < BESIDE || room.height() < STILL;
        let content = col![
            title(),
            is_small.then(|| buttons(window).padding(Inset::default().bottom(16.0))),
            ways(window, width).align_self(Align::Start).padding(Inset::default().bottom(14.0)),
            plates(window, width, !is_small),
        ]
        .spacing(0.0)
        .width(Length::Fixed(width));
        scroll(content)
            .around(Inset::vertical(22.0).horizontal(round))
            .align(Align::Center)
            .id("home")
    });
    let preferences = window.preferences.get();
    let wears = Wears::of(&preferences, preferences.kind);
    stack![scenes::behind(wears), page].into_element()
}

/// The room beside the page, less in a narrow window.
fn round(room: Room) -> f64 {
    if room.width() < 700.0 { 14.0 } else { 30.0 }
}

fn title() -> Element<AppCommand> {
    col![text(t!("app-name")).large_title(), text(t!("motto")).style(TextStyle::body().size(13.5)),]
        .spacing(0.0)
        .min_height(88.0)
}

/// The five solitaires, each a card with a picture: side by side, or two and
/// two where `width` has no room for five.
fn ways(window: &Suits, width: f64) -> Element<AppCommand> {
    let preferences = window.preferences.get();
    let chosen = preferences.kind;
    let pair = ((width - WAYS_GAP) / 2.0).floor();
    let wide = if pair < LEAST_WAY { width.min(WAY) } else { pair.min(WAY) };
    choice(chosen, PreferencesCommand::Kind)
        .drawn(move |&kind| {
            let card = way(window, kind, wide);
            if kind == chosen { card.border(Border::Chosen) } else { card }
        })
        .describe(move |&kind| said(window, kind))
        .spacing(WAYS_GAP)
}

/// What the card of `kind` says under its name.
fn said(window: &Suits, kind: Kind) -> Text {
    let (played, won) = window.book.get().results.counts(kind);
    if played == 0 {
        return words::about(kind);
    }
    let record = t!("won-so-far", won = won, played = played);
    t!("way-said", about = words::about(kind), record = record)
}

fn way(window: &Suits, kind: Kind, wide: f64) -> Element<AppCommand> {
    let small = || TextStyle::body().size(12.0);
    let book = window.book.get();
    let (played, won) = book.results.counts(kind);
    let words = col![
        text(kind.label()).style(TextStyle::body().size(13.5).weight(Weight::Semibold)),
        text(words::about(kind)).style(small()).color(Token::Muted),
        (played > 0).then(|| {
            text(t!("won-so-far", won = won, played = played))
                .style(small().weight(Weight::Semibold))
                .color(Token::Muted)
        }),
    ]
    .spacing(1.0);
    let begun = book.under_way(kind).is_some_and(|game| game.has_begun());
    let wears = Wears::of(&window.preferences.get(), kind);
    card(words)
        .picture(scenes::way(kind, wears, begun).height(Length::Fixed(WAY_HIGH)))
        .over_scene()
        .width(Length::Fixed(wide))
        .height(Length::Fill)
}

/// The choices, `with_buttons` under them, and the deck beside or under
/// both.
fn plates(window: &Suits, width: f64, with_buttons: bool) -> Element<AppCommand> {
    let beside = width >= BESIDE;
    let start_width = if beside { width - DECK - GAP } else { width };
    let start = col![plate(choices(window), start_width), with_buttons.then(|| buttons(window))]
        .spacing(16.0)
        .width(Length::Fixed(start_width));
    let deck_width = if beside { DECK } else { width };
    let deck = col![
        plate(deck(window, deck_width), deck_width),
        plate(today(window, deck_width), deck_width)
    ]
    .spacing(14.0);
    if beside {
        row![start, deck].spacing(GAP).align(Align::Start)
    } else {
        col![start, deck].spacing(GAP)
    }
}

/// A plate as wide as `width`.
fn plate(content: Element<AppCommand>, width: f64) -> Element<AppCommand> {
    // A plate's own padding is 12 all round.
    card(content.padding(Inset::default().horizontal(2.0))).over_scene().width(Length::Fixed(width))
}

/// What the chosen solitaire lets the person choose, and nothing else.
fn choices(window: &Suits) -> Element<AppCommand> {
    let preferences = window.preferences.get();
    let choices = match preferences.kind {
        Kind::Klondike => form![
            choice(preferences.draw, PreferencesCommand::Draw).segmented(),
            choice(preferences.deals, PreferencesCommand::Deals).segmented(),
            choice(preferences.score, PreferencesCommand::Score).segmented(),
        ],
        Kind::Spider => form![choice(preferences.suits, PreferencesCommand::Suits).segmented()],
        Kind::FreeCell => free_cell(&preferences),
        Kind::TriPeaks => {
            form![choice(preferences.around, PreferencesCommand::Around).segmented()]
        }
        Kind::Pyramid => {
            form![choice(preferences.passes, PreferencesCommand::Passes).segmented()]
        }
    };
    let about = text(about(window, &preferences)).style(small()).color(Token::Muted);
    col![choices.spacing(13.0), about].spacing(11.0)
}

/// The number of FreeCell's deal with the button that draws another beside
/// it, and the free cells. A row of a form has one control, so this is a
/// grid that looks like one.
fn free_cell(preferences: &Preferences) -> Element<AppCommand> {
    let number = number_field(preferences.deal, PreferencesCommand::Deal);
    let deal = row![number.width(Length::Fixed(NUMBER)), button(PreferencesCommand::AnyDeal)];
    let deal = deal.spacing(8.0).padding(Inset::default().bottom(6.0));
    let label = |words: Text| text(words).into_element();
    let cells = choice(preferences.cells, PreferencesCommand::Cells).segmented().into_element();
    grid([Length::Shrink, Length::Fill])
        .rows([[label(t!("preferences-deal")), deal], [label(t!("preferences-cells")), cells]])
        .spacing(Space::Label)
        .line_spacing(13.0)
}

/// What there is to say of the choices.
fn about(window: &Suits, preferences: &Preferences) -> Text {
    match preferences.kind {
        Kind::Klondike => match preferences.deals {
            Deals::Winnable => t!("deals-winnable-about"),
            Deals::Any => t!("deals-any-about"),
        },
        Kind::Spider => t!("suits-about"),
        Kind::FreeCell if window.book.get().results.is_won(preferences.deal) => {
            t!("deal-won", number = preferences.deal)
        }
        Kind::FreeCell => t!("deal-not-won", number = preferences.deal),
        Kind::TriPeaks => t!("around-about"),
        Kind::Pyramid => t!("passes-about"),
    }
}

fn small() -> TextStyle {
    TextStyle::body().size(12.5)
}

/// Go on where there is a game of the chosen solitaire under way, and New
/// deal.
fn buttons(window: &Suits) -> Element<AppCommand> {
    let kind = window.preferences.get().kind;
    let new = || button(AppCommand::NewGame(None));
    let book = window.book.get();
    let Some(game) = book.under_way(kind).filter(|game| game.has_begun()) else {
        let new = new().prominent().control_size(ControlSize::Scene);
        return wrap![new.initial_focus().id("onward")];
    };
    let moves = game.history.at() as u32;
    let go_on = button(AppCommand::GoOnWith { game: kind, moves })
        .content(
            text(t!("go-on-game", game = kind.label(), moves = moves))
                .style(TextStyle::body().size(LARGE)),
        )
        .prominent()
        .control_size(ControlSize::Scene);
    wrap![go_on.initial_focus().id("onward"), new().control_size(ControlSize::Scene)].spacing(10.0)
}

/// The backs and the cloths to choose from.
fn deck(window: &Suits, width: f64) -> Element<AppCommand> {
    let preferences = window.preferences.get();
    let kind = preferences.kind;
    let wears = Wears::of(&preferences, kind);
    let backs = choice(preferences.back, PreferencesCommand::Back).drawn(move |&back| {
        let picture = scenes::back(BACK, Wears { back, ..wears });
        named(picture, back.label(), back == wears.back)
    });
    let backs = backs.describe(|_| Text::verbatim(""));
    let cloths = choice(wears.cloth, PreferencesCommand::Cloth).drawn(move |&cloth| {
        let piece = scenes::swatch(cloth)
            .width(Length::Fixed(CLOTH))
            .height(Length::Fixed(CLOTH))
            .clip(Outline::Rounded(dukui::style::Corner::Button))
            .padding(3.0);
        named(piece, cloth.label(), cloth == wears.cloth)
    });
    let cloths = cloths.describe(|_| Text::verbatim(""));
    col![
        labeled(t!("backs"), backs.spacing(9.0), width),
        labeled(t!("cloth"), cloths.spacing(9.0), width),
    ]
    .spacing(2.0)
}

/// `pictures` after their `label`, or under it where there is no room.
fn labeled(label: Text, pictures: Element<AppCommand>, width: f64) -> Element<AppCommand> {
    let label = text(label).style(small()).color(Token::Muted);
    if width < DECK {
        return col![label, pictures].spacing(4.0);
    }
    row![label.width(Length::Fixed(52.0)), pictures].spacing(10.0).align(Align::Center)
}

/// A picture with its name under it, and a ring where it is the chosen one.
fn named(picture: Element<AppCommand>, name: Text, chosen: bool) -> Element<AppCommand> {
    let round = Outline::Rounded(dukui::style::Corner::Button);
    let picture = picture.clip(round);
    let picture = if chosen { picture.border(Border::Chosen) } else { picture };
    col![picture, text(name).style(TextStyle::body().size(11.5)).single_line()]
        .spacing(3.0)
        .align(Align::Center)
}

/// Today's deal: the week with the days that were won, and the solitaire of
/// today, which is dealt by its name.
fn today(window: &Suits, width: f64) -> Element<AppCommand> {
    let book = window.book.get();
    let today = system::today();
    let won = book.results.days.iter().filter(|day| day.won).map(|day| day.day);
    let title = text(t!("suits-play-today")).subheading();
    let kind = Kind::of_day(today);
    let play = button(AppCommand::PlayToday).content(text(kind.label()));
    let week = week(today).marked(won);
    if width >= DECK {
        row![title, week, spacer(), play.shrink_priority(1)].spacing(12.0).align(Align::Center)
    } else {
        wrap![title, week, play].spacing(12.0)
    }
}
