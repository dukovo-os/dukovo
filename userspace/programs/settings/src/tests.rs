// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window with its pages in a stand-in for the window server, on files
//! of the test's own.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use dukui::access::Role;
use dukui::prelude::{Scheme, Vector};
use dukui::testing::{Direction, Ending, TestApp, Variants};
use serde_json::{Value, json};

use crate::app;
use crate::key::{Files, Key};

/// A folder with the files of a test, which goes with it.
pub(crate) struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    /// Files of which the person's desktop.json is `desktop` and the
    /// system's `system`, if they are not empty.
    pub(crate) fn with(desktop: &str, system: &str) -> Folder {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        let name = format!("settings-{}-{call}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        let _ = fs::remove_dir_all(&folder.0);
        for path in [".config", "system"] {
            fs::create_dir_all(folder.0.join(path)).unwrap();
        }
        let files = folder.files();
        for (file, text) in [(files.desktop.1, desktop), (files.desktop.0, system)] {
            if !text.is_empty() {
                fs::write(file, text).unwrap();
            }
        }
        folder
    }

    pub(crate) fn files(&self) -> Files {
        Files::below(&self.0)
    }

    /// What the person's file has for `key`.
    pub(crate) fn has(&self, key: Key) -> Option<Value> {
        let text = fs::read_to_string(self.files().personal(key.file())).ok()?;
        let root: Value = serde_json::from_str(&text).unwrap();
        let (group, name) = key.path();
        group.map_or(Some(&root), |group| root.get(group))?.get(name).cloned()
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

struct Stage {
    app: TestApp,
    folder: Folder,
}

impl Stage {
    fn with(desktop: &str, system: &str) -> Stage {
        let folder = Folder::with(desktop, system);
        let mut app = TestApp::new(app(folder.files(), false));
        app.resize(1040, 690);
        app.settle();
        Stage { app, folder }
    }

    fn new() -> Stage {
        Stage::with("", "")
    }

    fn go(&mut self, page: &str) {
        self.app.click(Role::TreeItem, page);
        self.app.settle();
    }

    fn is_on(&mut self, page: &str) -> bool {
        self.app.find_containing(Role::Group, "Settings, ").text().ends_with(page)
    }
}

/// The pictures of the drawings 07 and 11, and what else is in a picture.
#[test]
fn the_pages_as_the_drawings_have_them() {
    let folders = r#"{"taskbar": {"transparency": 60},
        "super_menu": {"places": {"added": ["/home/dana/Projects"]}}}"#;
    let mut stage = Stage::with(folders, "");
    stage.app.snapshot("taskbar");
    stage.app.check_accessibility();
    stage.go("Clipboard");
    stage.app.snapshot("clipboard");
    stage.app.check_accessibility();
    stage.go("Super menu");
    stage.app.snapshot("super-menu");
    // The menu of the row that was picked does what dragging it does.
    stage.app.click(Role::ListItem, "Help");
    stage.app.check_accessibility();
    stage.app.resize(640, 480);
    stage.app.snapshot("super-menu-narrow");
    stage.app.click(Role::ToggleButton, "Pages");
    stage.app.settle();
    stage.app.snapshot("tree-narrow");
    stage.go("Taskbar");
    stage.app.snapshot("taskbar-narrow");
}

#[test]
fn a_page_in_other_looks() {
    let fixed = r#"{"fixed": ["taskbar.size"], "taskbar": {"size": 48}}"#;
    let mut stage = Stage::with(r#"{"taskbar": {"screens": "main"}}"#, fixed);
    let looks = Variants::one(Scheme::Dark, 100, Direction::RightToLeft)
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Light, 100, Direction::LeftToRight));
    stage.app.snapshot_in("taskbar-fixed", looks);
}

#[test]
fn back_and_forward_go_through_the_pages_that_were_looked_at() {
    let mut stage = Stage::new();
    assert!(!stage.app.find(Role::Button, "Back").is_enabled());
    stage.go("Super menu");
    assert!(stage.is_on("Super menu"));
    stage.app.press("Alt+Left");
    stage.app.settle();
    assert!(stage.is_on("Taskbar"));
    assert!(!stage.app.find(Role::Button, "Back").is_enabled());
    stage.app.press("Alt+Right");
    stage.app.settle();
    assert!(stage.is_on("Super menu"));
    stage.app.click(Role::Button, "Back");
    stage.app.settle();
    assert!(stage.is_on("Taskbar"));
}

#[test]
fn a_search_finds_a_row_and_goes_to_it() {
    let mut stage = Stage::new();
    stage.app.press("Ctrl+F");
    stage.app.type_text("power");
    stage.app.settle();
    stage.app.press("Enter");
    stage.app.settle();
    assert!(stage.is_on("Super menu"));
    stage.app.snapshot("found");
    stage.app.advance(Duration::from_secs(2));
    // Nothing is left in the box for the next search.
    assert_eq!(stage.app.find(Role::SearchField, "Search settings").value(), "");
}

#[test]
fn the_window_opens_on_the_page_used_last() {
    let mut stage = Stage::new();
    stage.go("Super menu");
    let Stage { app: window, folder } = stage;
    let again = window.restarted(Ending::Quit, app(folder.files(), false));
    let mut stage = Stage { app: again, folder };
    assert!(stage.is_on("Super menu"));
}

#[test]
fn started_again_with_a_page_the_one_window_goes_to_it() {
    let mut stage = Stage::new();
    let page = stage.app.test_folder().file("super-menu", "");
    stage.app.open_files([&page]);
    stage.app.settle();
    assert!(stage.is_on("Super menu"));
    assert_eq!(stage.app.windows(), 1);
    // What is no page leaves the window where it is, and forward.
    let other = stage.app.test_folder().file("notes", "");
    stage.app.open_files([&other]);
    stage.app.launch_again();
    assert!(stage.is_on("Super menu"));
    assert_eq!(stage.app.windows(), 1);
}

#[test]
fn a_page_is_put_back_without_its_pins_until_they_are_ticked() {
    let own = r#"{"taskbar": {"size": 60, "pinned": ["help"]}, "wallpaper": {"fit": "tile"}}"#;
    let mut stage = Stage::with(own, "");
    let (size, pinned) = (Key::Desktop("taskbar.size"), Key::Desktop("taskbar.pinned"));
    let put_back = |stage: &mut Stage, ticked: bool| {
        stage.app.click(Role::Link, "Put this page back as it was built");
        stage.app.settle();
        if ticked {
            stage.app.click(Role::CheckBox, "And the pins too");
        }
        stage.app.click(Role::Button, "Put back");
        stage.app.settle();
    };
    put_back(&mut stage, false);
    assert_eq!((stage.folder.has(size), stage.folder.has(pinned)), (None, Some(json!(["help"]))));
    stage.app.click(Role::Link, "Undo");
    stage.app.settle();
    assert_eq!(stage.folder.has(size), Some(json!(60)));
    put_back(&mut stage, true);
    assert_eq!((stage.folder.has(size), stage.folder.has(pinned)), (None, None));
    // Another page's keys stay, and so does the undo while the page does.
    assert_eq!(stage.folder.has(Key::Desktop("wallpaper.fit")), Some(json!("tile")));
    stage.app.expect(Role::Link, "Undo");
    stage.go("Super menu");
    stage.go("Taskbar");
    stage.app.expect_none(Role::Link, "Undo");
}

#[test]
fn a_fixed_key_is_dimmed_and_says_who_set_it() {
    let system = r#"{"fixed": ["taskbar.size", "taskbar.edge"], "taskbar": {"size": 48}}"#;
    let mut stage = Stage::with(r#"{"taskbar": {"size": 60}}"#, system);
    let slider = stage.app.find(Role::Slider, "Size");
    assert_eq!((slider.is_enabled(), slider.value()), (false, "48, as built".to_owned()));
    assert_eq!(slider.reason(), "Set by this computer's administrator");
    assert!(!stage.app.find(Role::RadioButton, "Left").is_enabled());
    assert!(stage.app.find(Role::CheckBox, "Show seconds").is_enabled());
}

#[test]
fn a_row_says_why_it_does_nothing_now() {
    let mut stage = Stage::with(r#"{"taskbar": {"screens": "main"}}"#, "");
    let row = stage.app.find(Role::ComboBox, "On other screens");
    assert!(!row.is_enabled());
    assert_eq!(row.reason(), "The taskbar shows on the main screen only");
}

#[test]
fn an_edge_is_chosen_by_its_picture() {
    let mut stage = Stage::new();
    assert!(stage.app.find(Role::RadioButton, "Bottom").is_checked());
    stage.app.click(Role::RadioButton, "Left");
    stage.app.settle();
    assert!(stage.app.find(Role::RadioButton, "Left").is_checked());
    assert_eq!(stage.folder.has(Key::Desktop("taskbar.edge")), Some(json!("left")));
}

#[test]
fn a_number_is_typed_as_well_as_dragged_to() {
    let mut stage = Stage::new();
    stage.app.click(Role::SpinButton, "Transparency");
    stage.app.press("Ctrl+A");
    stage.app.type_text("70");
    stage.app.press("Tab");
    stage.app.advance(Duration::from_secs(1));
    assert_eq!(stage.folder.has(Key::Desktop("taskbar.transparency")), Some(json!(70)));
    assert_eq!(stage.app.find(Role::Slider, "Transparency").value(), "70%");
}

#[test]
fn a_place_is_turned_off_moved_and_added() {
    let mut stage = Stage::new();
    let places = Key::Desktop("super_menu.places");
    stage.go("Super menu");
    assert_eq!(stage.app.find(Role::ListItem, "Help").description(), "Shown");
    // The box is right of the grip, at the row's start.
    let [left, top, _, height] = stage.app.find(Role::ListItem, "Help").place().unwrap();
    let at = (f64::from(left) + 34.0, f64::from(top) + f64::from(height) / 2.0);
    stage.app.drag_by(at, Vector::new(0.0, 0.0));
    stage.app.settle();
    assert_eq!(stage.folder.has(places), Some(json!({"hidden": ["help"]})));
    assert_eq!(stage.app.find(Role::ListItem, "Help").description(), "Not shown");
    stage.app.click(Role::ListItem, "Run");
    stage.app.press("Alt+Up");
    stage.app.settle();
    let order = json!({"order": ["settings", "run", "help"], "hidden": ["help"]});
    assert_eq!(stage.folder.has(places), Some(order));

    let folder = stage.folder.path().join("Projects");
    fs::create_dir(&folder).unwrap();
    stage.app.click(Role::Button, "Add a folder...");
    stage.app.answer_file_chooser([folder.clone()]);
    stage.app.settle();
    let added = stage.folder.has(places).unwrap()["added"].clone();
    assert_eq!(added, json!([folder]));
    stage.app.expect(Role::ListItem, "Projects");
    stage.app.right_click(Role::ListItem, "Projects");
    stage.app.click(Role::MenuItem, "Remove from the list");
    stage.app.settle();
    stage.app.expect_none(Role::ListItem, "Projects");
}

#[test]
fn a_place_is_dragged_to_where_the_person_wants_it() {
    let mut stage = Stage::new();
    stage.go("Super menu");
    let order = |stage: &Stage| {
        stage.folder.has(Key::Desktop("super_menu.places")).unwrap()["order"].clone()
    };
    // From the middle of a row on, the place goes after it.
    stage.app.drag((Role::ListItem, "Run"), (Role::ListItem, "Settings"));
    stage.app.settle();
    assert_eq!(order(&stage), json!(["settings", "run", "help"]));
    // The row's menu does the same, and has no line that does nothing.
    stage.app.right_click(Role::ListItem, "Run");
    stage.app.expect(Role::MenuItem, "Move down");
    stage.app.click(Role::MenuItem, "Move up");
    stage.app.settle();
    assert_eq!(order(&stage), json!(["run", "settings", "help"]));
    stage.app.right_click(Role::ListItem, "Run");
    stage.app.expect_none(Role::MenuItem, "Move up");
}

#[test]
fn what_cannot_be_written_says_why_until_it_is_read() {
    let mut stage = Stage::with("{ no settings", "");
    stage.app.click(Role::CheckBox, "Show seconds");
    stage.app.settle();
    let said = stage.app.find_containing(Role::Alert, "This change was not saved.").text();
    assert!(said.contains("desktop.json"), "{said}");
    // It is as the file has it, not as it was clicked.
    assert!(!stage.app.find(Role::CheckBox, "Show seconds").is_checked());
    stage.app.click(Role::Button, "Close");
    stage.app.settle();
    stage.app.expect_none(Role::Button, "Close");
}

#[test]
fn the_reader_has_the_rows_of_a_page_in_their_order() {
    let mut stage = Stage::new();
    stage.go("Super menu");
    let order = stage.app.scan_order();
    let at = |words: &str| {
        let found = order.iter().position(|its| format!("{its:?}").contains(words));
        found.unwrap_or_else(|| panic!("no {words:?} in {order:#?}"))
    };
    let stops = ["Pages", "Pinned", "My name and picture", "Power button", "Add a folder"];
    assert!(stops.map(at).is_sorted(), "{order:#?}");
    assert_eq!(stage.app.find(Role::List, "Places").items(), ["Settings", "Help", "Run"]);
}

#[test]
fn the_hours_of_a_copy_are_dimmed_until_the_history_is_on() {
    let mut stage = Stage::new();
    stage.go("Clipboard");
    let hours = stage.app.find(Role::Slider, "Hours a copy stays");
    assert_eq!(hours.reason(), "Nothing is kept while the history is off");
    stage.app.click(Role::Switch, "Keep what you copy, to paste it again with Super+V");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("clipboard.history")), Some(json!(true)));
    assert!(stage.app.find(Role::Slider, "Hours a copy stays").is_enabled());
}
