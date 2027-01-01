// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: its pages, its commands, and what it keeps.
//!
//! [`Rubble`] is the one window of the game. It shows the home page with the
//! journey or the person's own walls, the [`builder`] with one of them, or
//! the field with its strip, where the loop ([`crate::world`]) plays the game
//! and what lies over it ([`cover`]) says what comes next. The app's models
//! are what the person chose ([`crate::preferences`]), what is known of the
//! games ([`book`]) and the walls ([`shelf`]).
//!
//! A game is on the [`Played`](play::Played) table or in the book, and the
//! loop has it while it moves: it gives it back whenever that is worth
//! keeping, and the window hands it on to the book.

mod book;
mod builder;
mod cover;
mod guide;
mod home;
mod play;
mod scenes;
mod settings;
mod shelf;
mod statistics;
mod strip;
mod walls_page;
mod window;
mod words;

#[cfg(test)]
mod previews;
#[cfg(test)]
mod samples;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use book::Book;
pub(crate) use window::{AppCommand, Rubble};

use dukui::app;
use dukui::prelude::*;
use settings::{PreferencesWindow, Section};
use shelf::Shelf;

use crate::kept::APP_ID;
use crate::preferences::Preferences;

/// The type of a wall's file, which the bundle brings to the system.
const WALL: FileKind = FileKind::named("application/vnd.dukovo.rubble");

/// The app: one window, its stored preferences, its book and its walls.
fn rubble() -> App {
    let app = App::new(APP_ID).stored::<Preferences>();
    let app = app
        .model_with(|| Book::of(app::data_folder()))
        .model_with(|| Shelf::of(app::data_folder()));
    of(app, Rubble::new)
}

/// `app` with its windows, the first of which `make` makes.
fn of(app: App, make: fn() -> Rubble) -> App {
    let window = move || {
        Window::new(make()).size(944.0, 640.0).min_size(330.0, 300.0).kind(WindowKind::Game)
    };
    app.window(window)
        .preferences(|| preferences_window(Section::Playing))
        .single_window()
        .on_open(AppCommand::Opened)
}

/// The Preferences window with the page `section` open.
fn preferences_window(section: Section) -> Window<PreferencesWindow> {
    Window::new(PreferencesWindow::at(section))
        .size(640.0, 480.0)
        .min_size(300.0, 300.0)
        .kind(WindowKind::Utility)
}

/// Opens the game's window and stays until it is closed.
///
/// # Errors
///
/// No window can be opened here.
pub fn launch() -> dukui::Result {
    rubble().launch()
}
