// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[derive(Settings)]` in a running app (section 8.8): each setting's
//! command from a control, a shortcut and two windows, its file, its range
//! and its undo.

use std::fs;

use super::{TestApp, run};
use crate::access::Role;
use crate::element::Element;
use crate::{
    App, Commands, Component, Cx, Model, Settings, Shared, Stored, Window, button, col, stepper,
    stored, toggle,
};

#[derive(Stored, Settings, Clone, Debug, Default, PartialEq)]
#[stored(name = "write-prefs")]
#[settings(prefix = "write-prefs")]
struct WritePrefs {
    #[setting(shortcut = "Ctrl+Shift+W")]
    wrap_lines: bool,
    /// The size of the text.
    #[setting(range = 8..=72)]
    font_size: u16,
    #[setting(undo)]
    wide_page: bool,
    #[stored(skip)]
    preview: bool,
}

#[derive(Commands)]
#[commands(uses(WritePrefsCommand))]
enum WriteWindowCommand {
    /// Opens another window of the same settings.
    Another,
}

struct WriteWindow {
    prefs: Shared<WritePrefs>,
}

impl Component for WriteWindow {
    type Command = WriteWindowCommand;

    fn view(&self) -> Element<WriteWindowCommand> {
        let prefs = self.prefs.get();
        col![
            toggle(prefs.wrap_lines, WritePrefsCommand::WrapLines),
            stepper(prefs.font_size, WritePrefsCommand::FontSize),
            toggle(prefs.wide_page, WritePrefsCommand::WidePage),
            toggle(prefs.preview, WritePrefsCommand::Preview),
            button(WriteWindowCommand::Another),
        ]
    }

    fn run(&mut self, WriteWindowCommand::Another: WriteWindowCommand, cx: &mut Cx<WriteWindow>) {
        cx.open_window(Window::new(WriteWindow { prefs: Shared::of_app() }));
    }
}

fn write_app() -> App {
    App::new("org.dukovo.test")
        .stored::<WritePrefs>()
        .window(|| WriteWindow { prefs: Shared::of_app() })
}

#[test]
fn a_toggle_bound_to_a_setting_changes_it_and_its_file() {
    let mut app = TestApp::new(write_app());
    app.click(Role::CheckBox, "Wrap lines");
    app.settle();
    assert!(app.find(Role::CheckBox, "Wrap lines").is_checked());
    assert!(app.stored::<WritePrefs>().wrap_lines);
    let text = fs::read_to_string(app.data_folder().join("write-prefs.toml")).unwrap();
    assert!(text.contains("wrap-lines = true"), "{text}");
}

#[test]
fn a_skipped_field_is_set_by_its_command_and_left_out_of_the_file() {
    let mut app = TestApp::new(write_app());
    app.click(Role::CheckBox, "Preview");
    app.click(Role::CheckBox, "Wrap lines");
    assert!(app.find(Role::CheckBox, "Preview").is_checked());
    assert!(!app.stored::<WritePrefs>().preview);
}

#[test]
fn a_bool_setting_is_flipped_by_its_shortcut() {
    let mut app = TestApp::new(write_app());
    app.press("Ctrl+Shift+W");
    assert!(app.find(Role::CheckBox, "Wrap lines").is_checked());
    app.press("Ctrl+Shift+W");
    assert!(!app.find(Role::CheckBox, "Wrap lines").is_checked());
}

#[test]
fn a_value_outside_the_range_is_not_available() {
    let mut prefs = WritePrefs { font_size: 12, ..WritePrefs::default() };
    for (size, available) in [(7, false), (8, true), (72, true), (73, false)] {
        let command = WritePrefsCommand::FontSize(size);
        assert_eq!(prefs.command_state(&command).is_available(), available, "{size}");
    }
    let effects = run(&mut prefs, WritePrefsCommand::FontSize(20));
    assert_eq!(prefs.font_size, 20);
    assert!(effects.undo_step().is_empty());
}

/// As an update that takes less leaves it, or another program.
#[test]
fn a_stored_value_outside_the_range_is_the_default_and_the_others_stay() {
    let mut prefs = WritePrefs { font_size: 99, wide_page: true, ..WritePrefs::default() };
    assert_eq!(prefs.__hold_to_ranges(), ["font-size"]);
    assert_eq!(prefs, WritePrefs { wide_page: true, ..WritePrefs::default() });

    let mut app = TestApp::new(write_app());
    let file = "font-size = 99\nwrap-lines = true\n";
    fs::write(app.data_folder().join("write-prefs.toml"), file).unwrap();
    let size = |app: &mut TestApp| app.find(Role::SpinButton, "Font size").value();
    assert_eq!(size(&mut app), "0");
    assert!(app.find(Role::CheckBox, "Wrap lines").is_checked());
    // One that comes while the app runs is no other.
    for (font_size, shown) in [(20, "20"), (80, "0")] {
        let prefs = WritePrefs { font_size, ..WritePrefs::default() };
        stored::write(&app.data_folder(), &prefs).unwrap();
        app.go_and_come_back();
        assert_eq!(size(&mut app), shown);
        assert!(!app.find(Role::CheckBox, "Wrap lines").is_checked());
    }
}

#[test]
fn only_a_setting_that_asks_for_it_is_an_undo_step() {
    let mut app = TestApp::new(write_app());
    app.click(Role::CheckBox, "Wide page");
    app.click(Role::CheckBox, "Wrap lines");
    app.press("Ctrl+Z");
    app.settle();
    assert!(!app.find(Role::CheckBox, "Wide page").is_checked(), "the undo went past wrap lines");
    assert!(app.find(Role::CheckBox, "Wrap lines").is_checked());
}

#[test]
fn two_windows_show_the_same_setting() {
    let mut app = TestApp::new(write_app());
    app.click(Role::Button, "Another");
    app.settle();
    assert_eq!(app.windows(), 2);
    // A window that is picked takes the clicks and is where things are found.
    let _ = app.window(1);
    app.click(Role::CheckBox, "Wrap lines");
    app.settle();
    let _ = app.window(0);
    assert!(app.find(Role::CheckBox, "Wrap lines").is_checked());
    app.click(Role::CheckBox, "Wrap lines");
    app.settle();
    let _ = app.window(1);
    assert!(!app.find(Role::CheckBox, "Wrap lines").is_checked());
}
