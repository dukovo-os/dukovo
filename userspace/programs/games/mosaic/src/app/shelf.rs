// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window of the pictures: those that were found, and a plain place for
//! each of the others. A press on one shows it large.

use dukui::layout::Room;
use dukui::prelude::*;

use super::book::Book;
use super::scenes;
use crate::kept::Found;
use crate::pictures;
use crate::say;

/// The least width of a picture's place, and the size of the picture.
const PLACE: f64 = 74.0;
const PICTURE: (f64, f64) = (70.0, 50.0);
/// The room over and under a picture's place, as a button has it.
const PAD: f64 = 4.0;

/// The window.
pub(crate) struct Shelf {
    book: Shared<Book>,
    /// The picture that is shown large.
    open: Option<u8>,
}

impl Shelf {
    /// The window with all pictures.
    pub(crate) fn new() -> Shelf {
        Shelf { book: Shared::of_app(), open: None }
    }

    /// The window with the picture of this number shown large.
    #[cfg(test)]
    pub(super) fn with(picture: u8) -> Shelf {
        Shelf { open: Some(picture), ..Shelf::new() }
    }
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "shelf")]
pub(crate) enum ShelfCommand {
    /// Shows a picture that was found, by its number from 1.
    #[command(view, range = 1..=24)]
    Show(u8),
    /// Shows all pictures.
    #[command(view, shortcut = "Escape")]
    ShowAll,
}

impl Component for Shelf {
    type Command = ShelfCommand;

    fn view(&self) -> Element<ShelfCommand> {
        let content = match self.open.and_then(|open| self.found(open)) {
            Some(found) => large(found),
            None => self.all(),
        };
        content.model(&self.book).window_title(t!("shelf-window"))
    }

    fn command_state(&self, command: &ShelfCommand) -> CommandState {
        match command {
            ShelfCommand::Show(picture) if self.found(picture.saturating_sub(1)).is_none() => {
                CommandState::unavailable(t!("not-found-yet"))
            }
            ShelfCommand::ShowAll if self.open.is_none() => {
                CommandState::unavailable(t!("all-shown"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: ShelfCommand, _: &mut Cx<Shelf>) {
        match command {
            ShelfCommand::Show(picture) => self.open = picture.checked_sub(1),
            ShelfCommand::ShowAll => self.open = None,
        }
    }
}

impl Shelf {
    fn found(&self, number: u8) -> Option<Found> {
        let book = self.book.get();
        book.results.pictures.iter().copied().find(|found| found.picture == number)
    }

    fn all(&self) -> Element<ShelfCommand> {
        let places = (0..pictures::COUNT).map(|number| place(number, self.found(number)));
        let places = grid_auto(PLACE, places).spacing(2.0);
        scroll(col![places].padding(Inset::vertical(8.0).horizontal(6.0))).into_element()
    }
}

/// The place of picture `number`: the picture with its name where it was
/// `found`, and plain tiles where it was not.
fn place(number: u8, found: Option<Found>) -> Element<ShelfCommand> {
    let picture = scenes::thumbnail(found.map(|found| (found.picture, found.gold)))
        .width(Length::Fixed(PICTURE.0))
        .height(Length::Fixed(PICTURE.1));
    let Some(found) = found else {
        return col![picture.accessible_name(t!("not-found-yet"))]
            .padding(Inset::vertical(PAD))
            .align(Align::Center)
            .key(number);
    };
    let name = say::picture_name(found.picture);
    let shown = text(name.clone()).style(TextStyle::body().size(11.0)).single_line();
    button(ShelfCommand::Show(number + 1))
        .content(col![picture, shown].spacing(4.0).align(Align::Center))
        .flat()
        .accessible_name(name)
        .key(number)
}

/// The picture `found`, as large as the window has room for.
fn large(found: Found) -> Element<ShelfCommand> {
    let about = if found.gold { t!("picture-of-a-day") } else { t!("picture-of-a-board") };
    let words =
        col![text(say::picture_name(found.picture)).title(), text(about).color(Token::Muted),]
            .spacing(2.0);
    let picture = responsive(move |_: &Shelf, room: Room| {
        let side = room.width().min(room.height());
        scenes::large(found.picture, found.gold)
            .describe(say::picture_name(found.picture))
            .width(Length::Fixed(side))
            .height(Length::Fixed(side))
            .align_self(Align::Center)
    });
    col![
        row![words.width(Length::Fill), button(ShelfCommand::ShowAll)].align(Align::Center),
        picture.height(Length::Fill),
    ]
    .spacing(14.0)
    .padding(Inset::page())
}
