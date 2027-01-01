// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: its pages, its commands, and what it keeps.
//!
//! [`Mosaic`] is the one window of the game. It shows the home page or the
//! board with its strip ([`board`]), where a press plays ([`play`]) and what
//! lies over it ([`cover`]) says what comes next. The app's models are what the person chose
//! ([`crate::preferences`]) and what is known of the games ([`book`]).
//!
//! A board is on the table ([`play`]) or in the book, and the window hands it
//! on to the book at every move.

mod board;
mod book;
mod cover;
mod days;
mod guide;
mod home;
mod play;
mod scenes;
mod settings;
mod shelf;
mod statistics;
mod strip;
mod window;
mod words;

#[cfg(test)]
mod previews;
#[cfg(test)]
mod samples;
#[cfg(test)]
mod tests;

pub(crate) use window::Mosaic;

use crate::kept::APP_ID;
use crate::preferences::Preferences;
use book::Book;
use dukui::app;
use dukui::prelude::*;
use settings::{PreferencesWindow, Section};

/// The book of the app's own folder.
fn book() -> Book {
    Book::of(app::data_folder())
}

/// The app: one window, its stored preferences and its book.
fn mosaic() -> App {
    of(App::new(APP_ID).stored::<Preferences>().model_with(book), Mosaic::new)
}

/// `app` with its windows, the first of which `make` makes.
fn of(app: App, make: fn() -> Mosaic) -> App {
    let window = move || {
        Window::new(make())
            .size(944.0, 640.0)
            .min_size(330.0, 300.0)
            .kind(WindowKind::Game)
            .first_click(FirstClick::Ignored)
    };
    app.window(window).preferences(|| preferences_window(Section::Playing)).single_window()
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
    mosaic().launch()
}
