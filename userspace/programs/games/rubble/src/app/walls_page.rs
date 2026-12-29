// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's own walls on the home page: a card each, and what can be
//! done with one.
//!
//! A wall goes out as a file by dragging its card, and files come in by
//! dropping them on the page or through the system's window. One that
//! doesn't read is told with its line ([`trouble`]) and changes nothing.

use std::sync::Arc;

use dukui::menu;
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Border;
use dukui::{CanvasCx, Choices, FileError, GridColumns, Weight};

use super::window::{AppCommand, Rubble};
use super::{scenes, words};
use crate::kept::shelf::MOST;
use crate::walls::{MOST_BYTES, Wall, WallError, faults};

/// The least width of a card and the height of its picture.
const CARD: f64 = 160.0;
const PICTURE: f64 = 88.0;
/// How high the card is that a file is dropped on.
const DROP: f64 = 46.0;
/// How high the cards are where the whole page scrolls.
const HIGH: f64 = 420.0;

/// Why a file is not among the walls.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Why {
    /// It is no wall.
    Wrong(WallError),
    /// It is larger than a wall's file can be.
    TooLarge,
    /// It can't be read.
    Unread(FileError),
    /// There is no room for another wall.
    Full,
}

/// A file that could not be opened.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Trouble {
    pub(super) file: String,
    pub(super) why: Why,
}

/// The cards of the walls, and where a file is dropped.
pub(super) fn walls(window: &Rubble, is_still: bool) -> Element<AppCommand> {
    let nothing = col![
        text(t!("no-walls")).subheading(),
        text(t!("no-walls-about")).color(Token::Muted).max_lines(4),
        // Else the page's own button below starts one.
        window.book.get().under_way().is_some().then(|| button(AppCommand::NewWall)),
    ];
    let grid = grid_list(Rubble::wall_ids, |window: &Rubble, id: &String| wall_card(window, id))
        .columns(GridColumns::Fill(CARD))
        .gap(Space::Related)
        .selection(&window.walls_chosen, AppCommand::ChooseWall)
        .single()
        .on_activate(AppCommand::PlayWall)
        .empty(nothing.spacing(8.0).align(Align::Center))
        .drag(|window, ids| DragData::files(window.files_of(ids)))
        .row_name(|window: &Rubble, id: &String| window.wall_words(id))
        .accessible_name(t!("mode-walls"))
        .height(if is_still { Length::Fill } else { Length::Fixed(HIGH) })
        .context_menu(Rubble::wall_menu)
        .id("walls");
    let full = window.shelf.get().is_full();
    let full = full.then(|| text(t!("shelf-full", most = MOST)).color(Token::Muted));
    col![grid, broken(window), full, drop_card()].spacing(8.0).height(if is_still {
        Length::Fill
    } else {
        Length::Shrink
    })
}

/// Where a file can be dropped, though the whole window takes one.
fn drop_card() -> Element<AppCommand> {
    let words = row![
        text(t!("drop-here")).color(Token::Muted).style(TextStyle::body().size(12.5)),
        link(AppCommand::OpenWalls).words(t!("or-open")),
    ];
    let edge = canvas(|painter, cx: &CanvasCx<'_, '_>| {
        let line = StrokeStyle::new(1.0).dashes(&[5.0, 4.0]);
        let edge = RoundedRect::new(Rect::new(Point::new(0.0, 0.0), cx.size()).inset(0.5), 6.0);
        painter.stroke(&edge, cx.color(Token::Control), &line);
    });
    let words = words.spacing(6.0).align(Align::Baseline).align_self(Align::Center);
    let words = row![spacer(), words, spacer()].align(Align::Center);
    let words = words.width(Length::Fill).height(Length::Fixed(DROP));
    words.overlay(Some(edge.width(Length::Fill).height(Length::Fill)), Anchor::Center)
}

/// The files in the walls' folder that don't read.
fn broken(window: &Rubble) -> Option<Element<AppCommand>> {
    let shelf = window.shelf.get();
    let (id, why) = shelf.broken.first()?;
    let words = t!(
        "broken-files",
        file = Text::data(id),
        why = words::wrong(*why),
        more = shelf.broken.len() - 1
    );
    Some(text(words).color(Token::Muted).style(TextStyle::body().size(12.5)).into_element())
}

fn wall_card(window: &Rubble, id: &str) -> Element<AppCommand> {
    let shelf = window.shelf.get();
    let Some(wall) = shelf.get(id) else { return Element::empty() };
    let name = TextStyle::body().size(12.5).weight(Weight::Semibold);
    let about = TextStyle::body().size(11.5);
    let words = col![
        text(Text::data(wall.name())).style(name).single_line(),
        text(window.wall_about(id, wall)).style(about).color(Token::Muted).single_line(),
    ]
    .spacing(0.0);
    let picture = scenes::wall(wall).height(Length::Fixed(PICTURE));
    let card = card(words).picture(picture).width(Length::Fill);
    // The first is chosen before the person chooses one, and shows it.
    let is_chosen = window.chosen_wall().as_deref() == Some(id);
    if is_chosen { card.border(Border::Chosen) } else { card }
}

impl Rubble {
    /// The IDs of the walls by their names.
    fn wall_ids(&self) -> Vec<String> {
        self.shelf.get().sorted().into_iter().map(|(id, _)| id.clone()).collect()
    }

    /// The wall that is chosen; the first where that one is gone.
    pub(super) fn chosen_wall(&self) -> Option<String> {
        let shelf = self.shelf.get();
        let chosen = self.walls_chosen.first().filter(|id| shelf.get(id).is_some());
        chosen.cloned().or_else(|| shelf.sorted().first().map(|(id, _)| (*id).clone()))
    }

    /// What the card of a wall says of it: what is wrong with it, or else
    /// how it was played, or else where it came from.
    fn wall_about(&self, id: &str, wall: &Arc<Wall>) -> Text {
        if !faults(wall).is_empty() {
            return t!("wall-is-faulty");
        }
        let book = self.book.get();
        let kept = book.results.wall(id);
        match kept {
            Some(kept) if kept.cleared => t!("wall-is-cleared", points = kept.points),
            Some(kept) if kept.points > 0 => t!("wall-has-best", points = kept.points),
            Some(kept) if kept.maker.is_some() => {
                let maker = kept.maker.as_deref().unwrap_or_default();
                t!("wall-made-by", maker = Text::data(maker))
            }
            _ => t!("wall-not-played"),
        }
    }

    fn wall_words(&self, id: &str) -> Text {
        let shelf = self.shelf.get();
        let Some(wall) = shelf.get(id) else { return t!("none") };
        t!(
            "wall-words",
            name = Text::data(wall.name()),
            place = wall.place().label(),
            about = self.wall_about(id, wall)
        )
    }

    /// What can be done with the chosen wall.
    fn wall_menu(&self) -> Menu<AppCommand> {
        menu![
            t!("wall"),
            menu::item(AppCommand::PlayChosen),
            menu::item(AppCommand::ChangeWall),
            menu::item(AppCommand::CopyFile),
            menu::item(AppCommand::CopyWall),
            menu::item(AppCommand::SaveWall),
            menu::separator(),
            menu::item(AppCommand::TakeOut),
        ]
    }

    /// The files of the walls `ids`, for another program.
    pub(super) fn files_of(&self, ids: &Keys<String>) -> Vec<FileRef> {
        let shelf = self.shelf.get();
        ids.iter().filter_map(|id| shelf.file(id)).collect()
    }
}

/// What is said of a file that could not be opened.
pub(super) fn trouble(trouble: &Trouble) -> Dialog<AppCommand> {
    let file = Text::data(&trouble.file);
    let content = match &trouble.why {
        Why::Wrong(why) => {
            t!("trouble-wrong", file = file, line = why.line, why = words::wrong_about(why.what))
        }
        Why::TooLarge => t!("trouble-too-large", file = file, most = MOST_BYTES / 1024),
        Why::Unread(why) => t!("trouble-unread", file = file, why = why.reason()),
        Why::Full => t!("trouble-full", file = file, most = MOST),
    };
    task_dialog(t!("trouble"))
        .content(content)
        .button(AppCommand::OpenAnother)
        .on_cancel(AppCommand::CloseTrouble)
        .cancel_words(t!("close"))
        .cancel_by_default()
}
