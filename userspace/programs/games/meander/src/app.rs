// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: its pages, its commands, and what it keeps.
//!
//! [`Meander`] is the one window of the game. It shows the home page, the
//! mazes to choose from, or the garden with its strip, where the loop
//! ([`crate::world`]) plays the game and what lies over it ([`cover`]) says
//! what comes next. The app's models are what the person chose
//! ([`crate::preferences`]) and what is known of the games ([`book`]).
//!
//! A game is on the [`Played`] table or in the book, and the loop has it
//! while it moves: it gives it back whenever that is worth knowing, and the
//! window hands it on to the book.

mod book;
mod cover;
mod days;
mod guide;
mod home;
mod mazes_page;
mod scenes;
mod settings;
mod statistics;
mod strip;
mod window;
mod words;

#[cfg(test)]
mod previews;
#[cfg(test)]
pub(crate) mod samples;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use window::{AppCommand, Meander};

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
fn meander() -> App {
    of(App::new(APP_ID).stored::<Preferences>().model_with(book), Meander::new)
}

/// `app` with its windows, the first of which `make` makes.
fn of(app: App, make: fn() -> Meander) -> App {
    let window = move || {
        Window::new(make()).size(944.0, 640.0).min_size(330.0, 300.0).kind(WindowKind::Game)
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
    meander().launch()
}
