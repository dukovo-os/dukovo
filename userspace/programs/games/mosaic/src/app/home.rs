// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The home page: the sizes, what is promised about a board, today's board,
//! the pictures found and the best times, and the one button that starts.
//!
//! Everything stands on a picture that was found, which goes on to the
//! window's edges. In a narrow window the plates stand one under the other
//! and the page scrolls.

use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::{Border, ControlSize};
use dukui::{Numerals, TextAlign, Weight};

use super::window::{AppCommand, Mosaic};
use super::{scenes, words};
use crate::kept::{Counts, Found};
use crate::pictures;
use crate::preferences::{BoardSize, PreferencesCommand};
use crate::rules::{Kind, Size};

/// The widest the page's plates are together.
const WIDEST: f64 = 864.0;
/// The width of a size's card, and its least in a pair; the gap between two,
/// and how high the picture is; the width of the lists beside the choices,
/// and the gap between them.
const CARD: f64 = 121.0;
const LEAST_CARD: f64 = 118.0;
const CARDS_GAP: f64 = 11.0;
const CARD_HIGH: f64 = 82.0;
const LISTS: f64 = 326.0;
const GAP: f64 = 20.0;
/// The narrowest page on which the lists stand beside the choices.
const BESIDE: f64 = 700.0;
/// The lowest page that has its buttons in sight under the choices. On a
/// smaller one they come first.
const STILL: f64 = 460.0;
/// The best times that show, and the pictures: two rows of four.
const SHOWN: usize = 3;
const PICTURES: usize = 8;
/// The width of a picture in the list, and its height.
const PICTURE: (f64, f64) = (72.0, 50.0);

/// The page of `window`.
pub(super) fn page(window: &Mosaic) -> Element<AppCommand> {
    let latest = window.book.get().results.pictures.last().map(|found| found.picture);
    let page = responsive(|window: &Mosaic, room: Room| {
        let round = round(room);
        let width = (room.width() - 2.0 * round).min(WIDEST);
        let is_small = width < BESIDE || room.height() < STILL;
        let content = if width >= BESIDE {
            let start = width - LISTS - GAP;
            row![
                col![sizes(window, start), start_of(window, start, !is_small)]
                    .spacing(33.0)
                    .width(Length::Fixed(start)),
                lists(window, LISTS),
            ]
            .spacing(GAP)
            .align(Align::Start)
        } else {
            let start = start_of(window, width, false);
            col![sizes(window, width), start, lists(window, width)].spacing(GAP)
        };
        let first =
            is_small.then(|| starts(window, Some(width)).padding(Inset::default().bottom(GAP)));
        let content = col![title(), first, content].spacing(0.0).width(Length::Fixed(width));
        scroll(content)
            .around(Inset::vertical(22.0).horizontal(round))
            .align(Align::Center)
            .id("home")
    });
    stack![scenes::behind(latest), page].into_element()
}

/// The room beside the page, less in a narrow window.
fn round(room: Room) -> f64 {
    if room.width() < 700.0 { 14.0 } else { 30.0 }
}

fn title() -> Element<AppCommand> {
    col![text(t!("app-name")).large_title(), text(t!("motto")).style(TextStyle::body().size(13.5)),]
        .spacing(0.0)
        .min_height(90.0)
}

/// The four sizes, each a card with a picture: side by side, or two and two
/// where `width` has no room for four.
fn sizes(window: &Mosaic, width: f64) -> Element<AppCommand> {
    let chosen = window.preferences.get().size;
    let four = ((width - 3.0 * CARDS_GAP) / 4.0).floor();
    let pair = ((width - CARDS_GAP) / 2.0).floor();
    let wide = if four >= LEAST_CARD { four.min(CARD) } else { pair.max(LEAST_CARD) };
    choice(chosen, PreferencesCommand::Size)
        .drawn(move |&size| {
            let card = size_card(size, wide);
            if size == chosen { card.border(Border::Chosen) } else { card }
        })
        .describe(|&size| size_about(size))
        .spacing(CARDS_GAP)
        .align_self(Align::Start)
}

/// What the card of `size` says under its name.
fn size_about(size: BoardSize) -> Text {
    let about = |of: Size| {
        let grid = of.grid();
        t!("size-about", columns = grid.columns, rows = grid.rows, mines = of.mines())
    };
    match size {
        BoardSize::Small => about(Size::Small),
        BoardSize::Medium => about(Size::Medium),
        BoardSize::Large => about(Size::Large),
        BoardSize::Yours => t!("size-yours-about"),
    }
}

fn size_card(size: BoardSize, wide: f64) -> Element<AppCommand> {
    let words = col![
        text(dukui::Choices::label(&size))
            .style(TextStyle::body().size(13.5).weight(Weight::Semibold)),
        text(size_about(size)).style(TextStyle::body().size(12.0)).color(Token::Muted),
    ]
    .spacing(1.0);
    card(words)
        .picture(scenes::card(size).height(Length::Fixed(CARD_HIGH)))
        .over_scene()
        .width(Length::Fixed(wide))
        .height(Length::Fill)
}

/// The choices, `with_buttons` under them.
fn start_of(window: &Mosaic, width: f64, with_buttons: bool) -> Element<AppCommand> {
    col![plate(choices(window), width), with_buttons.then(|| starts(window, None))]
        .spacing(11.0)
        .width(Length::Fixed(width))
}

/// The buttons, and under them how the board under way came to wait here: on
/// a plate of this width where the page is small.
fn starts(window: &Mosaic, plate_width: Option<f64>) -> Element<AppCommand> {
    let words = going_on(window);
    let words = match plate_width {
        Some(width) => words.map(|words| plate(words, width)),
        None => words,
    };
    col![buttons(window), words].spacing(11.0)
}

/// Today's board, the pictures and the best times.
fn lists(window: &Mosaic, width: f64) -> Element<AppCommand> {
    let lists = [Some(today(window)), Some(found(window, width)), best(window)];
    let lists = lists.into_iter().flatten().enumerate();
    col(lists.map(|(at, list)| plate(list, width).key(at))).spacing(8.0)
}

/// A plate as wide as `width`.
fn plate(content: Element<AppCommand>, width: f64) -> Element<AppCommand> {
    card(content).over_scene().width(Length::Fixed(width))
}

/// What the person chooses about a board of the size that is chosen.
fn choices(window: &Mosaic) -> Element<AppCommand> {
    let preferences = window.preferences.get();
    let boards = choice(preferences.boards, PreferencesCommand::Boards).segmented();
    if preferences.size == BoardSize::Yours {
        let tiles = f64::from(preferences.columns) * f64::from(preferences.rows);
        let share = format::percent(f64::from(preferences.mines) / tiles);
        let columns = number_field(preferences.columns, PreferencesCommand::Columns);
        let rows = number_field(preferences.rows, PreferencesCommand::Rows);
        let mines = number_field(preferences.mines, PreferencesCommand::Mines);
        let of = |label: Text, field: Element<AppCommand>, after: Text| {
            let field = field.width(Length::Fixed(50.0));
            let row = row![field, text(after).style(small())].spacing(6.0).align(Align::Center);
            labeled(label, row)
        };
        return col![
            form![
                boards,
                of(t!("across"), columns.text_align(TextAlign::End).into_element(), t!("tiles")),
                of(t!("down"), rows.text_align(TextAlign::End).into_element(), t!("tiles")),
                of(
                    t!("mines"),
                    mines.text_align(TextAlign::End).into_element(),
                    t!("share", share = share),
                ),
            ]
            .spacing(9.0),
            about(t!("own-size-about")),
            best_so_far(window).map(about),
        ]
        .spacing(9.0);
    }
    col![
        form![boards, labeled(t!("first-press"), text(t!("opens-a-clearing")).style(small())),]
            .spacing(13.0),
        best_so_far(window).map(about),
    ]
    .spacing(9.0)
}

fn about(words: Text) -> Element<AppCommand> {
    text(words).style(small()).color(Token::Muted).into_element()
}

fn small() -> TextStyle {
    TextStyle::body().size(12.5)
}

/// The best time for the choices that show and its day, and how many boards
/// were cleared. Sizes of one's own have no best time.
fn best_so_far(window: &Mosaic) -> Option<Text> {
    let book = window.book.get();
    let preferences = window.preferences.get();
    let (size, boards) = (preferences.size, preferences.boards);
    let Counts { played, won } = book.results.counts(size, boards);
    if played == 0 {
        return (size != BoardSize::Yours).then(|| t!("best-for-none"));
    }
    Some(match book.results.best(size, boards).first() {
        Some(best) => t!(
            "best-for",
            time = words::time(u64::from(best.ms)),
            day = format::long_month_day(best.day),
            won = won,
            played = played
        ),
        None => t!("cleared-of", won = won, played = played),
    })
}

/// Go on where there is a board under way, and New board.
fn buttons(window: &Mosaic) -> Element<AppCommand> {
    let new = button(AppCommand::NewGame(None));
    let Some(game) = window.book.get().under_way().cloned() else {
        let new = new.prominent().control_size(ControlSize::Scene);
        return wrap![new.initial_focus().id("onward")];
    };
    let new = new.control_size(ControlSize::Scene);
    let go_on = button(AppCommand::GoOnWith { mines: game.seen().mines_left });
    let go_on = go_on.prominent().control_size(ControlSize::Scene);
    wrap![go_on.initial_focus().id("onward"), new].spacing(11.0)
}

/// How the board under way came to wait here.
fn going_on(window: &Mosaic) -> Option<Element<AppCommand>> {
    let book = window.book.get();
    if book.under_way().is_none() || !book.was_closed {
        return None;
    }
    Some(text(t!("was-closed")).style(small()).into_element())
}

/// Today's board: the days of this week that were cleared.
fn today(window: &Mosaic) -> Element<AppCommand> {
    let book = window.book.get();
    let today = system::today();
    let week = week(today).marked(book.results.days.iter().map(|day| day.day));
    let is_cleared = book.results.day(today).is_some();
    let said = match book.results.day(today).map(|day| day.ms) {
        Some(Some(ms)) => t!("today-cleared-in", time = words::time(u64::from(ms))),
        Some(None) => t!("today-cleared"),
        None => t!("today-about"),
    };
    let title = row![
        name(t!("today")),
        about_name(words::day(today)),
        spacer(),
        link(AppCommand::ShowDays).shrink_priority(1),
    ]
    .spacing(8.0)
    .align(Align::Baseline);
    let play = button(AppCommand::NewToday).content(text(t!("play")));
    let said = row![about(said).width(Length::Fill), (!is_cleared).then_some(play)];
    col![title, week, said.spacing(8.0).align(Align::Center)].spacing(6.0)
}

fn name(title: Text) -> Element<AppCommand> {
    text(title)
        .style(TextStyle::body().size(13.5).weight(Weight::Semibold))
        .into_element()
        .heading_level(2)
}

fn about_name(about: Text) -> Element<AppCommand> {
    text(about).style(TextStyle::body().size(12.0)).color(Token::Muted).max_lines(2).into_element()
}

/// The pictures found last, and plain tiles for those still to find.
fn found(window: &Mosaic, width: f64) -> Element<AppCommand> {
    let book = window.book.get();
    let pictures = &book.results.pictures;
    let title = row![
        name(t!("your-pictures")),
        about_name(t!("some-of", count = pictures.len(), of = pictures::COUNT)),
        spacer(),
        link(AppCommand::ShowPictures).words(t!("all-pictures")).shrink_priority(1),
    ]
    .spacing(8.0)
    .align(Align::Baseline);
    // The first ones found, until there are more than the plate shows.
    let from = pictures.len().saturating_sub(PICTURES);
    let shown =
        |at: usize| pictures.get(from + at).map(|Found { picture, gold }| (*picture, *gold));
    let gap = ((width - 28.0 - 4.0 * PICTURE.0) / 3.0).clamp(3.0, 14.0);
    let picture = |at: usize| {
        scenes::thumbnail(shown(at))
            .width(Length::Fixed(PICTURE.0))
            .height(Length::Fixed(PICTURE.1))
            .key(at)
    };
    let rows = (0..PICTURES / 4)
        .map(|line| row((0..4).map(|at| picture(line * 4 + at))).spacing(gap).key(line));
    col![title, col(rows).spacing(4.0)].spacing(5.0)
}

/// The best times of the size and the kind that are chosen. Sizes of one's
/// own have none.
fn best(window: &Mosaic) -> Option<Element<AppCommand>> {
    let book = window.book.get();
    let preferences = window.preferences.get();
    if preferences.size == BoardSize::Yours {
        return None;
    }
    let of = match preferences.boards {
        Kind::NoGuess => dukui::Choices::label(&preferences.size),
        Kind::Any => words::size_and_kind(preferences.size, Kind::Any),
    };
    let best = book.results.best(preferences.size, preferences.boards);
    let list = if best.is_empty() {
        about(t!("no-times-yet"))
    } else {
        col(best.iter().take(SHOWN).enumerate().map(|(at, best)| {
            row![
                text(format::number(at as u32 + 1))
                    .style(small())
                    .color(Token::Muted)
                    .width(Length::Fixed(20.0)),
                text(format::long_month_day(best.day)).style(small()),
                spacer(),
                text(words::time(u64::from(best.ms)))
                    .style(small().weight(Weight::Semibold).numerals(Numerals::Tabular)),
            ]
            .spacing(8.0)
            .read_as_one()
            .key(at)
        }))
        .spacing(3.0)
    };
    let title = row![name(t!("best-times")), about_name(of)].spacing(8.0).align(Align::Baseline);
    Some(col![title, list].spacing(6.0))
}
