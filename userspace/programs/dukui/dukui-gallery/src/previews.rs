// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each page as `dukovo preview` shows it and `dukovo check` looks at it.

use dukui::App;

use super::window::{PageName, app};

#[dukui::preview]
fn welcome() -> App {
    app(PageName::Welcome)
}

#[dukui::preview]
fn buttons() -> App {
    app(PageName::Buttons)
}

#[dukui::preview]
fn text() -> App {
    app(PageName::Text)
}

#[dukui::preview]
fn fields() -> App {
    app(PageName::Fields)
}

#[dukui::preview]
fn code() -> App {
    app(PageName::Code)
}

#[dukui::preview]
fn reading() -> App {
    app(PageName::Reading)
}

#[dukui::preview]
fn choices() -> App {
    app(PageName::Choices)
}

#[dukui::preview]
fn sliders() -> App {
    app(PageName::Sliders)
}

#[dukui::preview]
fn display() -> App {
    app(PageName::Display)
}

#[dukui::preview]
fn numbers() -> App {
    app(PageName::Numbers)
}

#[dukui::preview]
fn charts() -> App {
    app(PageName::Charts)
}

#[dukui::preview]
fn lists() -> App {
    app(PageName::Lists)
}

#[dukui::preview]
fn files() -> App {
    app(PageName::Files)
}

#[dukui::preview]
fn containers() -> App {
    app(PageName::Containers)
}

#[dukui::preview]
fn bars() -> App {
    app(PageName::Bars)
}

#[dukui::preview]
fn drawing() -> App {
    app(PageName::Drawing)
}

#[dukui::preview]
fn games() -> App {
    app(PageName::Games)
}

#[dukui::preview]
fn work() -> App {
    app(PageName::Work)
}
