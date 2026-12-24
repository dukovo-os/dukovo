// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings guide, by the preferences of a writing app.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

// ANCHOR: model
#[derive(Stored, Settings, Clone)]
#[stored(name = "prefs")]
#[settings(prefix = "prefs")]
struct WritePrefs {
    /// Whether long lines wrap.
    #[setting(shortcut = "Ctrl+Shift+L")]
    wrap_lines: bool,

    /// The size of the text.
    #[setting(range = 8..=72)]
    font_size: u16,

    /// Whether the page is wide. It is part of the work, so Ctrl+Z takes it back.
    #[setting(undo)]
    wide_page: bool,
}

/// What the app starts with, before the person changes anything.
impl Default for WritePrefs {
    fn default() -> WritePrefs {
        WritePrefs { wrap_lines: false, font_size: 14, wide_page: false }
    }
}
// ANCHOR_END: model

// ANCHOR: window
struct WriteWindow {
    prefs: Shared<WritePrefs>,
}

#[derive(Commands)]
#[commands(prefix = "write-window", uses(WritePrefsCommand))]
enum WriteWindowCommand {}

impl Component for WriteWindow {
    type Command = WriteWindowCommand;

    fn view(&self) -> Element<WriteWindowCommand> {
        let prefs = self.prefs.get();
        form![
            toggle(prefs.wrap_lines, WritePrefsCommand::WrapLines),
            stepper(prefs.font_size, WritePrefsCommand::FontSize),
            toggle(prefs.wide_page, WritePrefsCommand::WidePage),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: WriteWindowCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}
// ANCHOR_END: window

// ANCHOR: app
fn write() -> App {
    App::new("org.example.write")
        .stored::<WritePrefs>()
        .window(|| Window::new(WriteWindow { prefs: Shared::of_app() }).size(400.0, 130.0))
}
// ANCHOR_END: app

#[dukui::preview]
fn model_picture() -> App {
    write()
}

#[test]
fn a_setting_is_changed_from_the_window() {
    let mut app = TestApp::new(write());
    app.click(Role::CheckBox, "Wrap lines");
    assert!(app.find(Role::CheckBox, "Wrap lines").is_checked());
    app.press("Ctrl+Shift+L");
    assert!(!app.find(Role::CheckBox, "Wrap lines").is_checked());
}
