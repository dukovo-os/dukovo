// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: its pages, its commands, and what it keeps.
//!
//! [`Suits`] is the one window of the game. It shows the home page or the
//! table with its strip, where each card is an element ([`table`]) and what
//! lies over it ([`cover`]) says what comes next. The app's models are what
//! the person chose ([`crate::preferences`]) and what is known of the games
//! ([`book`]).
//!
//! A solitaire's game is on the [`Played`](played::Played) table or in the
//! book. The window hands it on to the book after each move, and the solver
//! looks at it on another thread.

mod book;
mod cover;
mod days;
mod guide;
mod home;
mod played;
mod scenes;
mod settings;
mod statistics;
mod strip;
mod table;
mod window;
mod words;

#[cfg(test)]
mod previews;
#[cfg(test)]
mod samples;
#[cfg(test)]
mod tests;

use crate::kept::APP_ID;
use crate::preferences::Preferences;
use book::Book;
use dukui::app;
use dukui::prelude::*;
use settings::PreferencesWindow;
#[cfg(test)]
pub(crate) use window::AppCommand;
use window::Suits;

/// The book of the app's own folder.
fn book() -> Book {
    Book::of(app::data_folder())
}

/// The app: one window, its stored preferences and its book.
fn suits() -> App {
    of(App::new(APP_ID).stored::<Preferences>().model_with(book), Suits::new)
}

/// `app` with its windows, the first of which `make` makes.
fn of(app: App, make: fn() -> Suits) -> App {
    let window = move || {
        Window::new(make()).size(944.0, 640.0).min_size(330.0, 300.0).kind(WindowKind::Game)
    };
    app.window(window).preferences(preferences_window).single_window()
}

/// The Preferences window.
fn preferences_window() -> Window<PreferencesWindow> {
    Window::new(PreferencesWindow::new())
        .size(500.0, 420.0)
        .min_size(300.0, 300.0)
        .kind(WindowKind::Utility)
}

/// Opens the game's window and stays until it is closed.
///
/// # Errors
///
/// No window can be opened here.
pub fn launch() -> dukui::Result {
    suits().launch()
}
