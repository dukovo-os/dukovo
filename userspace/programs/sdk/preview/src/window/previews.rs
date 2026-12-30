// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window in each of its states, as `dukovo preview` shows it and
//! `dukovo check` looks at it.

use dukui::App;
use dukui::prelude::*;
use dukui_host::wire::{Notice, Say};

use super::FIRST_SIZE;
use super::stand::{Script, app, app_as_it_was, app_marked, app_of, comet_at};
use super::viewing::View;

/// As narrow as beside an editor.
const NARROW: Size = Size { width: 418.0, height: 690.0 };
/// With no room for what a preview is shown with.
const MIDDLE: Size = Size { width: 590.0, height: 400.0 };
/// The least with room for everything.
const SMALL: Size = Size { width: 610.0, height: 340.0 };

fn waits(_: &Script) {}

fn shows(script: &Script) {
    script.shows();
}

fn asks(script: &Script) {
    script.shows();
    let reason = "You can say a note in place of writing it.".into();
    let permission = "devices.microphone".into();
    script.says(1, Say::Asks { question: 1, permission, reason });
}

fn held_game(script: &Script) {
    script.shows();
    script.plays(1, comet_at(1204));
}

fn notifies(script: &Script) {
    script.shows();
    script.says(
        1,
        Say::Notice(Notice {
            id: "kept".into(),
            title: "Kept on this computer".into(),
            body: "The note goes to the other computers once there is a network.".into(),
            buttons: vec!["Show the note".into()],
        }),
    );
}

#[dukui::preview]
fn one() -> App {
    app_of(View::One, shows)
}

#[dukui::preview(name = "A question")]
fn question() -> App {
    app_of(View::One, asks)
}

#[dukui::preview(name = "A notification")]
fn notification() -> App {
    app_of(View::One, notifies)
}

/// A game that is held, with what its frame drew again marked.
#[dukui::preview(name = "A game")]
fn game() -> App {
    app_marked(FIRST_SIZE, held_game)
}

#[dukui::preview(name = "A game, beside an editor")]
fn game_narrow() -> App {
    app_marked(NARROW, held_game)
}

#[dukui::preview(name = "The app as it was after a step")]
fn past() -> App {
    app_as_it_was()
}

#[dukui::preview(name = "Small, with everything")]
fn small() -> App {
    app(View::One, SMALL, shows)
}

#[dukui::preview(name = "Without room for the panel")]
fn middle() -> App {
    app(View::One, MIDDLE, shows)
}

#[dukui::preview(name = "Beside an editor")]
fn narrow() -> App {
    app(View::One, NARROW, shows)
}

#[dukui::preview(name = "The first build")]
fn first_build() -> App {
    app_of(View::One, waits)
}

#[dukui::preview(name = "A change that does not build")]
fn broken() -> App {
    app_of(View::One, |script| {
        script.shows();
        script.fails();
    })
}

#[dukui::preview(name = "No previews yet")]
fn none_yet() -> App {
    app_of(View::One, |script| {
        script.builds(&[]);
        script.lists(1, &[]);
        script.starts();
        script.paints(1);
    })
}

#[dukui::preview(name = "All at once")]
fn all() -> App {
    app_of(View::All, |script| {
        script.shows();
        script.sees(1);
    })
}

#[dukui::preview(name = "All at once, beside an editor")]
fn all_narrow() -> App {
    app(View::All, NARROW, |script| {
        script.shows();
        script.sees(1);
    })
}

#[dukui::preview(name = "The reader's view")]
fn reader() -> App {
    app_of(View::Reader, |script| {
        script.shows();
        script.reads(1);
    })
}

#[dukui::preview(name = "Pictures that differ")]
fn differences() -> App {
    app_of(View::Differences, |script| {
        script.shows();
        script.differs(1);
    })
}

#[dukui::preview(name = "No picture differs")]
fn no_differences() -> App {
    app_of(View::Differences, |script| {
        script.shows();
        script.compares(1, Vec::new());
    })
}
