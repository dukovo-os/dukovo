// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window in each of its states, as `dukovo preview` shows it and
//! `dukovo check` looks at it.

use dukui::App;
use dukui::prelude::*;
use trace_model::lanes::What;
use trace_model::sample;

use super::FIRST_SIZE;
use super::stand::{app, app_at_first};
use super::viewing::View;
use crate::look::Step;

/// With what one thing was below the lanes.
const MIDDLE: Size = Size { width: 700.0, height: 560.0 };
/// As narrow as beside an editor.
const NARROW: Size = Size { width: 400.0, height: 690.0 };

#[dukui::preview]
fn flame() -> App {
    app_at_first(&sample::bytes(), View::Flame)
}

#[dukui::preview(name = "As a table")]
fn table() -> App {
    app_at_first(&sample::bytes(), View::Table)
}

#[dukui::preview(name = "Without room for the panel")]
fn middle() -> App {
    app(&sample::bytes(), View::Details, MIDDLE, |_| {})
}

#[dukui::preview(name = "Beside an editor")]
fn narrow() -> App {
    app(&sample::bytes(), View::Flame, NARROW, |_| {})
}

#[dukui::preview(name = "Beside an editor, as a table")]
fn narrow_table() -> App {
    app(&sample::bytes(), View::Table, NARROW, |_| {})
}

#[dukui::preview(name = "Beside an editor, one thing")]
fn narrow_details() -> App {
    app(&sample::bytes(), View::Details, NARROW, |_| {})
}

#[dukui::preview(name = "Nothing was traced")]
fn nothing() -> App {
    app_at_first(&sample::nothing(), View::Flame)
}

#[dukui::preview(name = "A file that is no trace")]
fn no_trace() -> App {
    app_at_first(b"# Notes\n", View::Flame)
}

#[dukui::preview(name = "An app without a window, with its data")]
fn data() -> App {
    app(&sample::data(), View::Flame, FIRST_SIZE, |look| {
        look.enter(What::Files);
        look.step(Step::First);
    })
}

#[dukui::preview(name = "A call that failed")]
fn failed() -> App {
    app(&sample::data(), View::Table, FIRST_SIZE, |look| {
        look.enter(What::Files);
        look.step(Step::Last);
    })
}

#[dukui::preview(name = "All of a long trace")]
fn long() -> App {
    app(&sample::long(20_000), View::Flame, FIRST_SIZE, |look| {
        look.pick(None, None);
        look.show_whole();
    })
}
