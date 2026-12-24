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
    #[setting(shortcut = "Ctrl+Shift+W")]
    wrap_lines: bool,

    /// The size of the text.
    #[setting(range = 8..=72)]
    font_size: u16,

    /// The size of a page, which is part of the work.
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
#[derive(Default)]
struct WriteWindow;

#[derive(Commands)]
#[commands(prefix = "write-window", uses(WritePrefsCommand))]
enum WriteWindowCommand {}

impl Component for WriteWindow {
    type Command = WriteWindowCommand;

    fn view(&self) -> Element<WriteWindowCommand> {
        let shared = Shared::<WritePrefs>::of_app();
        let prefs = shared.get();
        col![
            toggle(prefs.wrap_lines, WritePrefsCommand::WrapLines),
            stepper(prefs.font_size, WritePrefsCommand::FontSize),
            toggle(prefs.wide_page, WritePrefsCommand::WidePage),
        ]
        .spacing(Space::Related)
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
        .window(|| Window::new(WriteWindow).size(320.0, 160.0))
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
    app.press("Ctrl+Shift+W");
    assert!(!app.find(Role::CheckBox, "Wrap lines").is_checked());
}
