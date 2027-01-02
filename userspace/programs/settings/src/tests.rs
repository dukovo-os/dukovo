// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window with its pages in a stand-in for the window server, on files
//! of the test's own.

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dukui::access::{Action, Role};
use dukui::clipboard::ClipboardData;
use dukui::prelude::{DateTime, Scheme, Vector};
use dukui::testing::{AdministratorQuestion, Direction, Ending, TestApp, Variants};
use dukui::{AdministratorPlan, NotAdministered};
use launchers::Launcher;
use launchers::own::Own;
use launchers::run::Command;
use notifications::{
    App, Change, Group as Sender, History, Minute, Quiet, Request, Schedule, Settings, Show,
    Switch, Told, Why,
};
use serde_json::{Value, json};
use settings_file::before::Kept;

mod added;
mod ai_assistants;
mod defaults;
mod documents;
mod drives;
mod help;
mod home;
mod installed;
mod names;
mod overview;
mod permissions;
mod screen_capture;
mod search;
mod security_check;
mod shared;
mod storage;
mod works_in;

use crate::app;
use crate::computer::tests::program;
use crate::key::{Files, Key};
use crate::pages::PAGES;
use crate::window::WindowCommand;

/// A folder with the files of a test, which goes with it.
pub(crate) struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}

impl Folder {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Files of which the person's desktop.json is `desktop` and the
    /// system's `system`, if they are not empty.
    pub(crate) fn with(desktop: &str, system: &str) -> Folder {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        let name = format!("settings-{}-{call}", process::id());
        // The home has a person's name, which a picture may show.
        let folder = Folder(std::env::temp_dir().join(name).join("alex"));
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
}

/// A further state of a page: its usual one is the picture that a person looks
/// at, and this is kept as a checksum.
const FURTHER: Variants = Variants::DEFAULT.as_checksums();

/// The pictures of the machine of [`Stage::on_machine`].
const WALLPAPERS: [&str; 6] = ["twilight", "daybreak", "aurora", "ember", "ridgeline", "tide"];

/// Opens the group of the page called `page`, if the tree has it closed.
fn reveal(app: &mut TestApp, page: &str) {
    if app.has(Role::TreeItem, page) {
        return;
    }
    let found = PAGES.iter().find(|its| (its.title)().in_english() == page);
    let group = found.expect("a page of this name").group.title().in_english();
    app.click(Role::TreeItem, &group);
    app.settle();
}

struct Stage {
    app: TestApp,
    folder: Folder,
}

impl Stage {
    fn with(desktop: &str, system: &str) -> Stage {
        Stage::opened(Folder::with(desktop, system))
    }

    /// The window on the files of `folder`.
    fn opened(folder: Folder) -> Stage {
        let mut app = TestApp::new(app(folder.files(), false));
        app.resize(1040, 690);
        app.settle();
        // The window opens on the page used last, which the tests of the
        // frame take to be the taskbar's.
        reveal(&mut app, "Taskbar");
        app.click(Role::TreeItem, "Taskbar");
        app.settle();
        let mut app = app.restarted(Ending::Quit, crate::app(folder.files(), false));
        app.resize(1040, 690);
        app.settle();
        Stage { app, folder }
    }

    /// A machine with what the pages of the look ask about: two screens, the
    /// pictures, and a screen reader that is off. The window is on `page`.
    fn on_machine(page: &str, desktop: &str) -> Stage {
        let folder = Folder::with(desktop, "");
        let paths = folder.files().computer;
        fs::create_dir_all(&paths.wallpapers).unwrap();
        for (at, name) in WALLPAPERS.iter().enumerate() {
            let color = format!("#{:02x}3060", 30 + at * 40);
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="9"><rect width="16" height="9" fill="{color}"/></svg>"#
            );
            fs::write(paths.wallpapers.join(format!("{name}.svg")), svg).unwrap();
        }
        let screens = r#"{"cards":[{"name":"virtio0","screens":[
            {"number":1,"plugged":true,"monitor":"Example 24"},
            {"number":2,"plugged":true,"monitor":null}]}]}"#;
        program(&paths.hardware, &format!("cat <<'END'\n{screens}\nEND"));
        let state = folder.path().join("reader-on");
        let state = state.display();
        program(
            &paths.session,
            &format!(
                "case \"$2\" in on) touch '{state}';; off) rm '{state}';; esac\n\
                 if [ -e '{state}' ]; then echo on; else echo off; fi"
            ),
        );
        let mut stage = Stage::opened(folder);
        stage.go(page);
        stage
    }

    fn new() -> Stage {
        Stage::with("", "")
    }

    /// As [`Stage::new`], on a machine with a touchpad if `pad` and a
    /// pointing stick if `stick`.
    fn with_inputs(pad: bool, stick: bool) -> Stage {
        let folder = Folder::with("", "");
        let account = crate::machine::tests::account(pad, stick);
        let inputs = folder.files().computer.inputs;
        fs::create_dir_all(inputs.parent().unwrap()).unwrap();
        fs::write(inputs, account).unwrap();
        let mut app = TestApp::new(app(folder.files(), false));
        app.resize(1040, 690);
        app.settle();
        Stage { app, folder }
    }

    fn go(&mut self, page: &str) {
        reveal(&mut self.app, page);
        // The list of pages may be higher than the window, and scrolls.
        let low = |app: &mut TestApp, role, name| {
            let [_, y, _, height] = app.find(role, name).place().unwrap();
            y + height
        };
        let below =
            low(&mut self.app, Role::TreeItem, page) - low(&mut self.app, Role::Window, "Settings");
        if below > 0 {
            // It stands still at its end, past which a touchpad pulls it.
            self.app.scroll(Role::TreeItem, "System", Vector::new(0.0, f64::from(below)));
            self.app.settle();
        }
        self.app.click(Role::TreeItem, page);
        self.app.settle();
    }

    fn is_on(&mut self, page: &str) -> bool {
        self.app.find_containing(Role::Group, "Settings, ").text().ends_with(page)
    }
}

#[test]
fn the_pages_of_the_look_as_they_are_drawn() {
    let mut stage = Stage::on_machine("Wallpaper", r#"{"wallpaper": {"slide_minutes": 30}}"#);
    stage.app.snapshot("wallpaper");
    stage.app.check_accessibility();
    stage.go("Colors and theme");
    stage.app.snapshot("colors");
    stage.app.check_accessibility();
    stage.go("Accessibility");
    stage.app.snapshot("accessibility");
    stage.app.check_accessibility();
    let looks = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::Light, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
    stage.app.snapshot_in("accessibility-looks", looks);
}

#[test]
fn a_picture_a_color_and_a_screen_s_own_are_chosen_for_the_wallpaper() {
    let mut stage = Stage::on_machine("Wallpaper", "");
    let picture = Key::Desktop("wallpaper.picture");
    stage.app.click(Role::RadioButton, "Aurora");
    stage.app.settle();
    assert_eq!(stage.folder.has(picture), Some(json!("aurora")));
    stage.app.click(Role::Button, "Choose a picture...");
    stage.app.answer_file_chooser(["/users/dana/sea.jpg"]);
    stage.app.settle();
    assert_eq!(stage.folder.has(picture), Some(json!("/users/dana/sea.jpg")));
    stage.app.expect(Role::RadioButton, "Your picture");
    stage.app.click(Role::Button, "Choose a color...");
    stage.app.click(Role::TextField, "Color as #rrggbb");
    stage.app.type_text("#123456");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(stage.folder.has(picture), Some(json!("#123456")));

    stage.app.click(Role::ComboBox, "Screen 2");
    stage.app.click(Role::ListItem, "Ember");
    stage.app.settle();
    let screens = Key::Desktop("wallpaper.screens");
    assert_eq!(stage.folder.has(screens), Some(json!({"virtio0/1": {"picture": "ember"}})));
    stage.app.click(Role::CheckBox, "One picture across all screens");
    stage.app.settle();
    stage.app.expect_none(Role::ComboBox, "Screen 2");
}

#[test]
fn an_arrow_among_the_pictures_keeps_the_tile_of_one_s_own() {
    let own = r#"{"wallpaper": {"picture": "/users/dana/sea.jpg"}}"#;
    let mut stage = Stage::on_machine("Wallpaper", own);
    let picture = Key::Desktop("wallpaper.picture");
    stage.app.click(Role::RadioButton, "Your picture");
    stage.app.press("Left");
    stage.app.settle();
    assert_eq!(stage.folder.has(picture), Some(json!("tide")));
    stage.app.expect(Role::RadioButton, "Your picture");
    stage.app.press("Right");
    stage.app.settle();
    assert_eq!(stage.folder.has(picture), Some(json!("/users/dana/sea.jpg")));
}

#[test]
fn a_slide_show_is_set_with_its_time_and_folder() {
    let mut stage = Stage::on_machine("Wallpaper", "");
    stage.app.resize(1040, 900);
    stage.app.expect_none(Role::ComboBox, "Pictures from");
    stage.app.click(Role::ComboBox, "Change the picture");
    stage.app.click(Role::ListItem, "Every 30 minutes");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("wallpaper.slide_minutes")), Some(json!(30)));
    stage.app.click(Role::ComboBox, "Pictures from");
    stage.app.click(Role::ListItem, "A folder...");
    stage.app.answer_file_chooser([stage.folder.path()]);
    stage.app.settle();
    let folder = stage.folder.has(Key::Desktop("wallpaper.slide_folder"));
    assert_eq!(folder, Some(json!(stage.folder.path())));
}

#[test]
fn a_box_of_the_look_is_ticked_on_accessibility_and_its_home_is_colors() {
    let mut stage = Stage::on_machine("Accessibility", "");
    let theme = Key::Windows("look.theme");
    stage.app.click(Role::CheckBox, "High contrast");
    stage.app.click(Role::CheckBox, "Sticky keys: press one at a time");
    stage.app.settle();
    assert_eq!(stage.folder.has(theme), Some(json!("high-contrast")));
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Windows("keyboard.sticky_keys")), None);
    assert_eq!(stage.folder.has(theme), Some(json!("high-contrast")), "it is Colors' to put back");
}

#[test]
fn the_reader_is_turned_on_and_its_voice_is_saved_for_everyone() {
    let mut stage = Stage::on_machine("Accessibility", "");
    stage.app.resize(1040, 1400);
    stage.app.click(Role::CheckBox, "Read the screen aloud");
    stage.app.settle();
    assert!(stage.app.find(Role::CheckBox, "Read the screen aloud").is_checked());
    assert!(stage.folder.path().join("reader-on").exists());
    assert!(!stage.app.find(Role::Button, "Save voice and speed").is_enabled());
    let paths = stage.folder.files().computer;
    let asked = stage.folder.path().join("elevated");
    program(&paths.elevate, &format!("echo \"$@\" >> '{}'", asked.display()));
    stage.app.click(Role::ComboBox, "Voice");
    stage.app.click(Role::ListItem, "German");
    stage.app.click(Role::Button, "Save voice and speed");
    stage.app.settle();
    let asked = fs::read_to_string(asked).unwrap();
    assert_eq!(asked, "reader voice de\n");
}

#[test]
fn the_reader_s_switch_follows_the_desktop_s_keys() {
    let mut stage = Stage::on_machine("Accessibility", "");
    stage.app.resize(1040, 1400);
    stage.app.settle();
    let on =
        |stage: &mut Stage| stage.app.find(Role::CheckBox, "Read the screen aloud").is_checked();
    assert!(!on(&mut stage));
    // sessiond says what the keys changed.
    let file = stage.folder.path().join("reader-on");
    fs::write(&file, "").unwrap();
    stage.app.advance(Duration::from_secs(3));
    stage.app.settle();
    assert!(on(&mut stage));
    fs::remove_file(&file).unwrap();
    stage.app.advance(Duration::from_secs(3));
    stage.app.settle();
    assert!(!on(&mut stage));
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
    stage.app.click(Role::PopupButton, "Pages");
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
fn a_page_opens_at_its_top_after_one_that_was_scrolled() {
    let mut stage = Stage::new();
    stage.app.resize(1040, 500);
    stage.go("Desktop");
    let top = stage.app.find(Role::Heading, "Desktop").place();
    stage.app.scroll(Role::ComboBox, "Order", Vector::new(0.0, 4_000.0));
    stage.app.settle();
    assert_ne!(stage.app.find(Role::Heading, "Desktop").place(), top);
    stage.go("Accessibility");
    let place = stage.app.find(Role::Heading, "Accessibility").place();
    assert_eq!(place.map(|[_, y, ..]| y), top.map(|[_, y, ..]| y));
}

#[test]
fn a_search_finds_a_row_and_goes_to_it() {
    let mut stage = Stage::new();
    stage.app.press("Ctrl+F");
    stage.app.type_text("power button");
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
fn what_a_search_finds_can_be_changed_right_there() {
    let mut stage = Stage::new();
    stage.app.press("Ctrl+F");
    stage.app.type_text("letters bigger");
    stage.app.settle();
    stage.app.snapshot("results");
    stage.app.check_accessibility();
    assert!(stage.said().iter().any(|said| said.contains("result")));
    // A setting that two pages have is there once.
    stage.app.click(Role::RadioButton, "Larger");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Windows("look.size")), Some(json!("larger")));
    // The page stays as it was, and Enter goes to the row.
    stage.app.click(Role::SearchField, "Search settings");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(stage.app.find(Role::SearchField, "Search settings").value(), "");
}

#[test]
fn a_search_shows_each_setting_with_its_control_at_every_width() {
    let mut stage = Stage::new();
    stage.app.press("Ctrl+F");
    stage.app.type_text("pointer");
    stage.app.settle();
    stage.app.snapshot("results-many");
    stage.app.check_accessibility();
    stage.app.resize(600, 690);
    stage.app.settle();
    stage.app.snapshot("results-narrow");
    stage.app.check_accessibility();
}

#[test]
fn a_middle_press_on_a_page_opens_it_in_a_second_window_that_shows_the_same() {
    let mut stage = Stage::new();
    stage.go("Accessibility");
    stage.go("Taskbar");
    stage.app.middle_click(Role::TreeItem, "Accessibility");
    stage.app.settle();
    assert_eq!(stage.app.windows(), 2);
    assert!(stage.is_on("Taskbar"));
    let _ = stage.app.window(1);
    stage.app.expect(Role::Heading, "Accessibility");
    stage.app.click(Role::CheckBox, "Less motion");
    stage.app.settle();
    let _ = stage.app.window(0);
    stage.go("Accessibility");
    assert!(stage.app.find(Role::CheckBox, "Less motion").is_checked());
    stage.app.press("Ctrl+Shift+N");
    assert_eq!(stage.app.windows(), 3);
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
    // A page that there is not is answered with the first page and a line.
    let other = stage.app.test_folder().file("backups", "");
    stage.app.open_files([&other]);
    stage.app.settle();
    assert!(stage.is_on("Home"));
    stage.app.expect(Role::Status, "Settings has no page “backups”.");
    assert_eq!(stage.app.windows(), 1);
    stage.app.open_files([&page]);
    stage.app.settle();
    assert!(stage.is_on("Super menu"));
    stage.app.expect_none(Role::Status, "Settings has no page “backups”.");
}

/// The line that the window has of what it was opened at and does not have.
fn lacking(app: &mut TestApp) -> Option<String> {
    app.settle();
    let of_us = |text: &String| text.contains("not here") || text.contains("has no");
    app.names(Role::Status).into_iter().find(of_us)
}

#[test]
fn it_opens_at_a_setting_lit_and_with_the_keyboard_also_in_the_window_that_is_there() {
    let folder = Folder::with("", "");
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 420);
    // The first start of the program.
    app.launch_with(["taskbar", "taskbar-seconds"]);
    app.settle();
    // The keyboard's place, and whether all of it is in the window.
    let focused = |app: &mut TestApp| {
        let found = app.focused().unwrap();
        let (name, [_, top, _, height]) = (found.text(), found.place().unwrap());
        (name, top > 0 && top + height <= 420)
    };
    assert_eq!(focused(&mut app), ("Show seconds".to_owned(), true));
    assert_eq!(lacking(&mut app), None);
    app.snapshot_in(
        "opened-at-a-setting",
        Variants::one(Scheme::Light, 100, Direction::LeftToRight),
    );
    // The next one, while its window is there.
    app.launch_with(["mouse", "pointer-main-button"]);
    app.settle();
    assert_eq!(app.windows(), 1);
    assert_eq!(focused(&mut app), ("Left".to_owned(), true));
    // An element that the page draws itself, and one of its settings that has
    // no name on the page.
    app.launch_with(["accessibility", "reader-rate"]);
    app.settle();
    assert!(app.find_containing(Role::Group, "Settings, ").text().ends_with("Accessibility"));
    assert_eq!(lacking(&mut app), None);
}

#[test]
fn a_setting_that_is_not_there_opens_its_page_which_says_so_while_it_is_not() {
    let folder = Folder::with("", "");
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.launch_with(["display", "brightness"]);
    let line = "“Brightness” is not here: this computer does not have it, or another setting \
                turns it off.";
    assert_eq!(lacking(&mut app).as_deref(), Some(line));
    app.expect(Role::Heading, "Display");
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said, ["Display", line]);
    app.check_accessibility();
    // One that another setting brings.
    app.launch_with(["colors", "theme-hours"]);
    assert!(lacking(&mut app).is_some_and(|line| line.contains("“Light from” is not here")));
    app.click(Role::RadioButton, "By the time of day");
    assert_eq!(lacking(&mut app), None);
    // A name of none, as a later release may have it.
    app.launch_with(["taskbar", "taskbar-color"]);
    let none = "This page has no setting “taskbar-color”.";
    assert_eq!(lacking(&mut app).as_deref(), Some(none));
    app.expect(Role::Heading, "Taskbar");
    // It goes with the page, and what a page itself names is no setting.
    app.launch_with(["added-by-you", "backup-photos"]);
    assert_eq!(lacking(&mut app), None);
    app.launch_with(["wallpaper", "virtio0-0-2"]);
    assert_eq!(lacking(&mut app), None);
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

/// The places as they are listed when nothing was changed.
const PLACES: &str = "Home Documents Pictures Music Downloads Computer Settings Help Run";

/// The places that open Atlas, in the system's order.
const ATLAS_PLACES: [&str; 6] = ["home", "documents", "pictures", "music", "downloads", "computer"];

#[test]
fn a_place_is_turned_off_and_moved() {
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
    let mut order = ATLAS_PLACES.to_vec();
    order.extend(["settings", "run", "help"]);
    let order = json!({"order": order, "hidden": ["help"]});
    assert_eq!(stage.folder.has(places), Some(order));
}

#[test]
fn a_folder_is_added_to_the_places_and_taken_out_again() {
    let mut stage = Stage::new();
    stage.app.resize(1000, 1000);
    let places = Key::Desktop("super_menu.places");
    stage.go("Super menu");
    let listed = |stage: &mut Stage| stage.app.find(Role::List, "Places").items().join(" ");
    assert_eq!(listed(&mut stage), PLACES);
    let add = |stage: &mut Stage, folder: &str| {
        stage.app.click(Role::Button, "Add a folder...");
        stage.app.answer_file_chooser([folder]);
        stage.app.settle();
    };
    add(&mut stage, "/shared/Projects");
    assert_eq!(stage.folder.has(places), Some(json!({"added": ["/shared/Projects"]})));
    let with = "Home Documents Pictures Music Downloads Projects Computer Settings Help Run";
    assert_eq!(listed(&mut stage), with);
    let projects = stage.app.find(Role::ListItem, "Projects").description();
    assert_eq!(projects, "Shown, added by you");
    // One of the system's is that place, and shows again if it did not.
    let home = stage.folder.path().to_str().unwrap().to_owned();
    stage.app.click(Role::ListItem, "Music");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(stage.folder.has(places).unwrap()["hidden"], json!(["music"]));
    add(&mut stage, &home);
    assert_eq!(listed(&mut stage), with);
    add(&mut stage, &format!("{home}/music"));
    assert_eq!(stage.folder.has(places), Some(json!({"added": ["/shared/Projects"]})));
    // Only what was added can be taken out.
    stage.app.right_click(Role::ListItem, "Music");
    stage.app.expect_none(Role::MenuItem, "Take out of the list");
    stage.app.press("Escape");
    stage.app.right_click(Role::ListItem, "Projects");
    stage.app.click(Role::MenuItem, "Take out of the list");
    stage.app.settle();
    assert_eq!(listed(&mut stage), PLACES);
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
    let atlas_then = |rest: [&str; 3]| json!([&ATLAS_PLACES[..], &rest].concat());
    assert_eq!(order(&stage), atlas_then(["settings", "run", "help"]));
    // The row's menu does the same, and has no line that does nothing.
    stage.app.right_click(Role::ListItem, "Run");
    stage.app.expect(Role::MenuItem, "Move down");
    stage.app.click(Role::MenuItem, "Move up");
    stage.app.settle();
    assert_eq!(order(&stage), atlas_then(["run", "settings", "help"]));
    // The first has no line to move it up.
    stage.app.press("Escape");
    stage.app.right_click(Role::ListItem, "Home");
    stage.app.expect_none(Role::MenuItem, "Move up");
}

#[test]
fn what_cannot_be_written_says_why_until_it_is_read() {
    let mut stage = Stage::with("{ no settings", "");
    stage.app.resize(1040, 1100);
    stage.app.settle();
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
    let stops = ["Pages", "Pinned", "My name and picture", "Power button", "Put this page back"];
    assert!(stops.map(at).is_sorted(), "{order:#?}");
    assert_eq!(stage.app.find(Role::List, "Places").items().join(" "), PLACES);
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

/// The person's own programs of drawing 20, with programs that every
/// machine has.
fn own_programs(folder: &Folder) {
    let launchers = folder.files().launchers.0;
    for (file, name, at, words, icon) in [
        ("backup-photos", "Back up photos", "/usr/bin", "./env", "backup"),
        ("free-space", "Free space", "", "sh -c usage", "drive-harddisk"),
        ("notes-server", "Notes server", "", "sleep 8000", "network-server"),
    ] {
        let words = words.split(' ').map(str::to_owned).collect();
        let command = Command { folder: at.into(), words };
        let own = Own {
            file: file.into(),
            name: name.into(),
            command,
            icon: icon.into(),
            terminal: true,
            ..Own::default()
        };
        launchers::own::write(&launchers, &own).unwrap();
    }
}

impl Stage {
    fn with_programs(desktop: &str) -> Stage {
        let folder = Folder::with(desktop, "");
        own_programs(&folder);
        let mut app = TestApp::new(app(folder.files(), false));
        app.resize(1040, 690);
        app.settle();
        Stage { app, folder }
    }

    fn own(&self) -> Vec<Own> {
        launchers::own::read(&self.folder.files().launchers.0).0
    }

    fn typed(&mut self, field: &str, text: &str) {
        self.app.click(Role::TextField, field);
        self.app.press("Ctrl+A");
        self.app.type_text(text);
        self.app.advance(Duration::from_secs(1));
        self.app.settle();
    }
}

const SESSION_SAYS: &str = r#"{"screen_off": 600, "screen_off_on_battery": 300, "sleep": 0,
    "sleep_on_battery": 900, "lid_close": "sleep", "lid_close_on_battery": "sleep",
    "power_button": "shut-down", "battery_critical": 3, "battery_critical_does": "shut-down",
    "lock_after_most": null}"#;

/// A laptop in the folder of `stage`, whose programs say what they are
/// asked to the file `asked`, and whose elevate(8) ends as `elevate` does.
fn laptop(folder: &Folder, elevate: &str) {
    let machine = folder.files().computer;
    let at = folder.path().join("machine");
    let asked = at.join("asked");
    fs::create_dir_all(machine.power_supply.join("BAT0")).unwrap();
    fs::write(machine.power_supply.join("BAT0/type"), "Battery").unwrap();
    fs::write(&machine.inputs, "1 sw=01 name=Lid Switch\n").unwrap();
    fs::create_dir_all(&machine.zoneinfo).unwrap();
    fs::write(machine.zoneinfo.join("iso3166.tab"), "US\tUnited States\n").unwrap();
    let zones = "US\t+394421-1045903\tAmerica/Denver\tMountain (most areas)\n\
                 US\t+433649-1161209\tAmerica/Boise\tMountain - ID (south), OR (east)\n";
    fs::write(machine.zoneinfo.join("zone.tab"), zones).unwrap();
    std::os::unix::fs::symlink("/usr/share/zoneinfo/America/Denver", &machine.localtime).unwrap();
    program(&machine.session, &format!("cat <<'END'\n{SESSION_SAYS}\nEND"));
    program(&machine.timedatectl, "echo 'NTP service: active'");
    program(&machine.elevate, &format!("echo \"$*\" >> {}\n{elevate}", asked.display()));
}

/// A window on `page` of a laptop.
fn on_a_laptop(page: &str, elevate: &str) -> Stage {
    let folder = Folder::with("", "");
    laptop(&folder, elevate);
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go(page);
    stage
}

fn asked(stage: &Stage) -> String {
    fs::read_to_string(stage.folder.path().join("machine/asked")).unwrap_or_default()
}

#[test]
fn the_power_page_as_the_drawing_has_it() {
    let mut stage = on_page("Power and lock", "", |folder| {
        laptop(folder, "exit 0");
        sessiond(folder, true);
    });
    stage.app.snapshot("power");
    stage.app.check_accessibility();
}

#[test]
fn a_time_of_the_computer_s_is_set_by_session_as_an_administrator() {
    let mut stage = on_a_laptop("Power and lock", "exit 0");
    stage.app.click(Role::ComboBox, "Turn the screen off, plugged in");
    stage.app.settle();
    stage.app.click(Role::ListItem, "After 5 minutes");
    stage.app.settle();
    assert_eq!(asked(&stage), "session settings --screen-off 300\n");
}

#[test]
fn a_closed_prompt_says_nothing_and_a_refusal_is_said() {
    for (elevate, said) in [
        ("echo 'elevate: no password was typed' >&2; exit 1", false),
        ("echo 'elevate: you are not an administrator' >&2; exit 1", true),
    ] {
        let mut stage = on_a_laptop("Power and lock", elevate);
        stage.app.click(Role::ComboBox, "The power button");
        stage.app.settle();
        stage.app.click(Role::ListItem, "Sleeps");
        stage.app.settle();
        assert_eq!(asked(&stage), "session settings --power-button sleep\n");
        if said {
            stage.app.find_containing(Role::Label, "not an administrator");
        } else {
            stage.app.snapshot("power-canceled");
        }
        let button = stage.app.find(Role::ComboBox, "The power button");
        assert!(button.is_enabled());
    }
}

#[test]
fn added_by_you_as_the_drawing_has_it_and_with_nothing_added() {
    let mut stage = Stage::new();
    stage.go("Added by you");
    stage.app.snapshot("added-empty");
    stage.app.check_accessibility();
    drop(stage);
    let mut stage = Stage::with_programs("");
    stage.go("Added by you");
    stage.app.click(Role::Button, "Back up photos");
    stage.app.settle();
    stage.app.check_accessibility();
    stage.app.snapshot("added");
}

#[test]
fn a_new_program_leaves_a_file_that_did_not_read_where_it_is() {
    let mut stage = Stage::new();
    let folder = stage.folder.path().join(launchers::own::PERSONAL);
    fs::create_dir_all(&folder).unwrap();
    let broken = folder.join("my-shell.json");
    fs::write(&broken, "{").unwrap();
    stage.go("Added by you");
    stage.app.click(Role::Button, "Add a program...");
    stage.typed("Name", "My shell");
    stage.typed("Command", "sh");
    stage.typed("Name", "Shell");
    let (own, _) = launchers::own::read(&folder);
    let own: Vec<_> = own.iter().map(|own| (own.file.as_str(), own.name.as_str())).collect();
    assert_eq!(own, [("my-shell-2", "Shell")]);
    assert_eq!(fs::read_to_string(broken).unwrap(), "{");
}

#[test]
fn a_program_is_added_once_it_has_a_name_and_a_command_that_is_there() {
    let mut stage = Stage::new();
    stage.go("Added by you");
    stage.app.click(Role::Button, "Add a program...");
    stage.app.expect(Role::Label, "It needs a name.");
    stage.typed("Name", "My shell");
    stage.app.expect(Role::Label, "It needs a command.");
    stage.typed("Command", "no-such-program -x");
    stage.app.expect(Role::Label, "There is no program no-such-program there.");
    stage.typed("Command", "sh | cat");
    stage.app.expect(Role::Label, "This needs a shell. Put it in a script, and add that.");
    assert_eq!(stage.own(), []);
    stage.typed("Command", "sh -c 'a b'");
    let own = stage.own();
    assert_eq!((own.len(), &*own[0].file, &*own[0].name), (1, "my-shell", "My shell"));
    assert_eq!(own[0].command.words, ["sh", "-c", "a b"]);
    // Changes hold at once, and a wrong one is not written.
    stage.app.click(Role::CheckBox, "Run it in a terminal window");
    stage.app.settle();
    assert!(stage.own()[0].terminal);
    stage.typed("Name", "Shell");
    assert_eq!((stage.own()[0].name.as_str(), stage.own().len()), ("Shell", 1));
}

#[test]
fn removing_a_program_takes_its_pins_and_startup_mark_and_undo_gives_them_back() {
    let settings = r#"{"taskbar": {"pinned": ["own/free-space", "help"]},
        "icons": {"items": [{"launcher": "own/free-space", "name": "Room"}, {"launcher": "help"}]},
        "session": {"startup": ["own/free-space"]}}"#;
    let mut stage = Stage::with_programs(settings);
    stage.go("Added by you");
    stage.app.click(Role::Button, "Free space");
    assert!(stage.app.find(Role::CheckBox, "The taskbar").is_checked());
    assert!(stage.app.find(Role::CheckBox, "Start it when I sign in").is_checked());
    assert!(stage.app.find(Role::CheckBox, "The desktop").is_checked());
    stage.app.click(Role::Button, "Remove");
    stage.app.settle();
    assert_eq!(stage.own().len(), 2);
    let pinned = Key::Desktop("taskbar.pinned");
    let startup = Key::Desktop("session.startup");
    assert_eq!(stage.folder.has(pinned), Some(json!(["help"])));
    assert_eq!(stage.folder.has(startup), Some(json!([])));
    let icons = Key::Desktop("icons.items");
    assert_eq!(stage.folder.has(icons), Some(json!([{"launcher": "help"}])));
    stage.app.click(Role::Button, "Undo");
    stage.app.settle();
    assert_eq!(stage.own().len(), 3);
    // Where it stood: the numbers of Super+1 to 9 do not move.
    assert_eq!(stage.folder.has(pinned), Some(json!(["own/free-space", "help"])));
    assert_eq!(stage.folder.has(startup), Some(json!(["own/free-space"])));
    let room = json!({"launcher": "own/free-space", "name": "Room"});
    assert_eq!(stage.folder.has(icons), Some(json!([room, {"launcher": "help"}])));
    // After ten seconds there is nothing to undo.
    stage.app.click(Role::Button, "Free space");
    stage.app.click(Role::Button, "Remove");
    stage.app.advance(Duration::from_secs(11));
    stage.app.settle();
    stage.app.expect_none(Role::Button, "Undo");
}

#[test]
fn settings_opens_the_row_of_the_program_it_is_started_with() {
    let mut stage = Stage::with_programs("");
    let folder = stage.app.test_folder();
    let (page, file) = (folder.file("added-by-you", ""), folder.file("free-space", ""));
    stage.app.open_files([&page, &file]);
    stage.app.settle();
    assert!(stage.is_on("Added by you"));
    assert_eq!(stage.app.find(Role::TextField, "Name").value(), "Free space");
}

/// The keyboard stays in the field that is typed in while the row is first
/// written, and the row stays last and open.
#[test]
fn a_new_row_keeps_the_keyboard_through_its_first_save() {
    let mut stage = Stage::with_programs("");
    stage.go("Added by you");
    stage.app.click(Role::Button, "Add a program...");
    stage.app.settle();
    assert_eq!(stage.focused(), "Name");
    stage.app.type_text("Files on the web");
    stage.app.click(Role::TextField, "Command");
    stage.app.type_text("ls");
    stage.app.advance(Duration::from_secs(1));
    stage.app.settle();
    assert_eq!(stage.own().len(), 4, "written once it rested");
    stage.app.type_text(" -la");
    stage.app.advance(Duration::from_secs(1));
    stage.app.settle();
    let own = stage.own();
    let made = own.iter().find(|own| own.name == "Files on the web").unwrap();
    assert_eq!(made.command.words, ["ls", "-la"]);
    assert!(stage.app.find(Role::Button, "Files on the web").is_expanded());
    assert!(!stage.app.find(Role::Button, "Free space").is_expanded());
    let order = stage.app.scan_order();
    let at = |words: &str| order.iter().position(|its| format!("{its:?}").contains(words));
    assert!(at("Notes server") < at("Files on the web"), "{order:#?}");
}

/// `settings added-by-you new`, to a window that is open already.
#[test]
fn settings_opens_an_empty_row_when_it_is_started_with_new() {
    let mut stage = Stage::with_programs("");
    let folder = stage.app.test_folder();
    let (page, new) = (folder.file("added-by-you", ""), folder.file("new", ""));
    stage.app.open_files([&page, &new]);
    stage.app.settle();
    assert!(stage.is_on("Added by you"));
    assert_eq!(stage.focused(), "Name");
    assert_eq!(stage.app.find(Role::TextField, "Name").value(), "");
    // Asked again, the row that is typed in stays.
    stage.app.type_text("New");
    stage.app.open_files([&page, &new]);
    stage.app.settle();
    assert_eq!(stage.app.find(Role::TextField, "Name").value(), "New");
    // No launcher made here takes the word for its file.
    stage.typed("Command", "sh");
    assert!(stage.own().iter().any(|own| own.file == "new-2"), "{:?}", stage.own());
}

#[test]
fn a_launcher_whose_file_is_new_opens_where_its_row_is_asked_for() {
    let folder = Folder::with("", "");
    own_programs(&folder);
    let launchers = folder.files().launchers.0;
    let command = Command { folder: String::new(), words: vec!["sh".into()] };
    let new = Own { file: "new".into(), name: "New".into(), command, ..Own::default() };
    launchers::own::write(&launchers, &new).unwrap();
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    let files = stage.app.test_folder();
    let (page, new) = (files.file("added-by-you", ""), files.file("new", ""));
    stage.app.open_files([&page, &new]);
    stage.app.settle();
    assert_eq!(stage.app.find(Role::TextField, "Name").value(), "New");
    assert!(stage.app.find(Role::Button, "New").is_expanded());
}

#[test]
fn each_mistake_of_a_program_stands_under_its_field_and_a_name_stops_at_its_most() {
    let mut stage = Stage::new();
    stage.go("Added by you");
    stage.app.expect(Role::Label, "Programs you add yourself show here.");
    stage.app.click(Role::Button, "Add a program...");
    stage.app.expect_none(Role::Label, "Programs you add yourself show here.");
    stage.typed("Command", "sh");
    stage.typed("Folder", "/no/such/folder");
    let below = |stage: &mut Stage, role, name: &str| {
        let found = stage.app.find(role, name);
        found.place().unwrap()[1]
    };
    let name = below(&mut stage, Role::Label, "It needs a name.");
    assert!(name < below(&mut stage, Role::TextField, "Command"));
    let folder = below(&mut stage, Role::Label, "There is no such folder.");
    assert!(folder > below(&mut stage, Role::TextField, "Folder"));
    stage.typed("Folder", "/");
    stage.typed("Name", &"n".repeat(launchers::own::NAME_MAX + 5));
    let own = stage.own();
    assert_eq!(own[0].name.chars().count(), launchers::own::NAME_MAX);
}

#[test]
fn a_picture_of_one_s_own_is_the_sixth_icon_and_is_chosen() {
    let mut stage = Stage::with_programs("");
    let picture = stage.folder.path().join("me.svg");
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="#f00"/></svg>"##;
    fs::write(&picture, svg).unwrap();
    stage.go("Added by you");
    stage.app.click(Role::Button, "Free space");
    stage.app.click(Role::Button, "More...");
    stage.app.answer_file_chooser([picture.clone()]);
    stage.app.settle();
    assert!(stage.app.find(Role::RadioButton, "Your picture").is_checked());
    let free = stage.own().into_iter().find(|own| own.file == "free-space").unwrap();
    assert_eq!(free.icon, picture.display().to_string());
    stage.app.check_accessibility();
    stage.app.click(Role::RadioButton, "Disk");
    stage.app.settle();
    stage.app.expect_none(Role::RadioButton, "Your picture");
}

/// bundled, which lists no app, for a window on the files of `folder`.
fn bundled_without_apps(folder: &Folder) {
    bundled(folder, "end\n");
}

/// bundled, which answers every question for its list with `list`.
fn bundled(folder: &Folder, list: impl Into<Vec<u8>>) {
    let list = list.into();
    let socket = std::os::unix::net::UnixListener::bind(folder.files().bundled).unwrap();
    std::thread::spawn(move || {
        for stream in socket.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut asked = [0; 256];
            if stream.read(&mut asked).is_ok() {
                let _ = stream.write_all(&list);
            }
        }
    });
}

#[test]
fn a_startup_app_that_is_gone_says_so_and_can_be_removed() {
    let settings = r#"{"session": {"startup": ["org.example.gone/main", "own/free-space"]}}"#;
    let folder = Folder::with(settings, "");
    own_programs(&folder);
    bundled_without_apps(&folder);
    let mut stage = Stage::opened(folder);
    stage.go("Startup apps");
    stage.app.expect(Role::Label, "Not on this computer any more");
    stage.app.expect_none(Role::Switch, "org.example.gone/main");
    stage.app.expect(Role::Switch, "Free space");
    stage.app.click(Role::Button, "Remove org.example.gone/main");
    stage.app.settle();
    let left = json!(["own/free-space"]);
    assert_eq!(stage.folder.has(Key::Desktop("session.startup")), Some(left));
}

/// While bundled did not answer, an app that is not found may be installed.
#[test]
fn no_app_is_taken_to_be_gone_while_the_installed_ones_are_not_known() {
    let mut stage = Stage::with(r#"{"session": {"startup": ["org.example.gone/main"]}}"#, "");
    stage.go("Startup apps");
    stage.app.expect_none(Role::Label, "Not on this computer any more");
    stage.app.expect(Role::Switch, "org.example.gone/main");
    stage.app.click(Role::Button, "Add an app...");
    stage.app.expect(Role::Label, "The installed apps are not known.");
}

#[test]
fn a_search_for_an_app_needs_no_accents_and_says_when_it_finds_none() {
    let folder = Folder::with("", "");
    own_programs(&folder);
    let own = Own {
        file: "resume".into(),
        name: "R\u{e9}sum\u{e9} maker".into(),
        command: Command { folder: String::new(), words: vec!["sh".into()] },
        ..Own::default()
    };
    launchers::own::write(&folder.files().launchers.0, &own).unwrap();
    let mut stage = Stage::opened(folder);
    stage.go("Startup apps");
    stage.app.click(Role::Button, "Add an app...");
    stage.app.click(Role::SearchField, "Search apps");
    stage.app.type_text("resume");
    stage.app.settle();
    stage.app.expect(Role::Button, "R\u{e9}sum\u{e9} maker");
    stage.app.expect_none(Role::Label, "No app is called that.");
    stage.app.type_text("xyz");
    stage.app.settle();
    stage.app.expect(Role::Label, "No app is called that.");
    assert_eq!(stage.said().iter().filter(|said| *said == "No app is called that.").count(), 1);
}

#[test]
fn a_search_of_the_settings_that_finds_nothing_says_so() {
    let mut stage = Stage::new();
    stage.app.press("Ctrl+F");
    stage.app.type_text("w\u{e0}llpaper");
    stage.app.settle();
    stage.app.expect(Role::Heading, "Results for \u{201c}w\u{e0}llpaper\u{201d}");
    stage.app.press("Ctrl+A");
    stage.app.type_text("zzzz");
    stage.app.settle();
    stage.app.expect(Role::Label, "Nothing is called that.");
    assert!(stage.said().contains(&"Nothing is called that.".to_owned()));
    stage.app.press("Enter");
    stage.app.settle();
    assert!(stage.is_on("Taskbar"));
    assert_eq!(stage.app.find(Role::SearchField, "Search settings").value(), "zzzz");
}

#[test]
fn a_choice_that_the_slide_show_has_not_ends_it_and_says_so() {
    let mut stage = Stage::on_machine("Wallpaper", r#"{"wallpaper": {"slide_minutes": 30}}"#);
    stage.app.resize(1040, 900);
    let minutes = Key::Desktop("wallpaper.slide_minutes");
    let picture = Key::Desktop("wallpaper.picture");
    let ended = "The slide show is turned off, as this is not one of its pictures.";
    stage.app.click(Role::RadioButton, "Aurora");
    stage.app.settle();
    assert_eq!(stage.folder.has(minutes), Some(json!(30)), "it is one of them");
    stage.app.expect_none(Role::Label, ended);
    stage.app.click(Role::Button, "Choose a color...");
    stage.app.click(Role::RadioButton, "Fern");
    stage.app.settle();
    assert_eq!(stage.folder.has(picture), Some(json!("#2f5d36")));
    assert_eq!(stage.folder.has(minutes), Some(json!(0)));
    stage.app.expect(Role::Label, ended);
    assert!(stage.said().contains(&ended.to_owned()));
    // The words go once there is a slide show again.
    stage.app.click(Role::ComboBox, "Change the picture");
    stage.app.click(Role::ListItem, "Every 30 minutes");
    stage.app.settle();
    stage.app.expect_none(Role::Label, ended);
}

#[test]
fn a_slide_show_of_a_folder_keeps_on_for_its_own_pictures_and_takes_another_folder() {
    let mut stage = Stage::on_machine("Wallpaper", "");
    stage.app.resize(1040, 900);
    let folder = stage.folder.path().join("photos");
    let other = stage.folder.path().join("more");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&other).unwrap();
    let (minutes, from) =
        (Key::Desktop("wallpaper.slide_minutes"), Key::Desktop("wallpaper.slide_folder"));
    stage.app.click(Role::ComboBox, "Change the picture");
    stage.app.click(Role::ListItem, "Every 30 minutes");
    stage.app.settle();
    stage.app.click(Role::ComboBox, "Pictures from");
    stage.app.expect_none(Role::ListItem, "Another folder...");
    stage.app.click(Role::ListItem, "A folder...");
    stage.app.answer_file_chooser([folder.clone()]);
    stage.app.settle();
    stage.app.expect(Role::Label, "No picture is in this folder.");
    assert!(stage.said().contains(&"No picture is in this folder.".to_owned()));
    fs::write(folder.join("sea.jpg"), "x").unwrap();
    stage.app.click(Role::Button, "Choose a picture...");
    stage.app.answer_file_chooser([folder.join("sea.jpg")]);
    stage.app.settle();
    assert_eq!(stage.folder.has(minutes), Some(json!(30)), "it is one of them");
    stage.app.click(Role::ComboBox, "Pictures from");
    stage.app.click(Role::ListItem, "Another folder...");
    stage.app.answer_file_chooser([other.clone()]);
    stage.app.settle();
    assert_eq!(stage.folder.has(from), Some(json!(other)));
    // A folder that was pulled out.
    fs::remove_dir(&other).unwrap();
    stage.go("Colors and theme");
    stage.go("Wallpaper");
    stage.app.click(Role::ComboBox, "Change the picture");
    stage.app.click(Role::ListItem, "Every 5 minutes");
    stage.app.settle();
    stage.app.expect(Role::Label, "This folder cannot be read.");
    stage.app.click(Role::RadioButton, "Ember");
    stage.app.settle();
    assert_eq!(stage.folder.has(minutes), Some(json!(0)));
}

#[test]
fn a_screen_s_own_picture_is_a_file_or_a_color_too() {
    let mut stage = Stage::on_machine("Wallpaper", "");
    stage.app.resize(1040, 900);
    let screens = Key::Desktop("wallpaper.screens");
    let its = |value: &str| Some(json!({"virtio0/1": {"picture": value}}));
    stage.app.click(Role::ComboBox, "Screen 2");
    stage.app.click(Role::ListItem, "A picture...");
    stage.app.answer_file_chooser(["/users/dana/sea.jpg"]);
    stage.app.settle();
    assert_eq!(stage.folder.has(screens), its("/users/dana/sea.jpg"));
    assert_eq!(stage.app.find(Role::ComboBox, "Screen 2").value(), "sea.jpg");
    stage.app.click(Role::ComboBox, "Screen 2");
    stage.app.click(Role::ListItem, "A color...");
    stage.app.click(Role::RadioButton, "Orchid");
    stage.app.settle();
    assert_eq!(stage.folder.has(screens), its("#5a3a78"));
    assert_eq!(stage.app.find(Role::ComboBox, "Screen 2").value(), "Orchid");
    stage.app.click(Role::TextField, "Color as #rrggbb");
    stage.app.type_text("#102030");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(stage.folder.has(screens), its("#102030"));
    stage.app.check_accessibility();
    // The wallpaper of all screens stays.
    assert_eq!(stage.folder.has(Key::Desktop("wallpaper.picture")), None);
}

#[test]
fn a_screen_that_is_plugged_in_or_pulled_out_has_its_own_picture_to_choose_or_none() {
    let mut stage = Stage::on_machine("Wallpaper", "");
    let hardware = stage.folder.files().computer.hardware;
    let plug = |two| {
        let document = screens_document(two);
        program(&hardware, &format!("cat <<'END'\n{document}\nEND"));
    };
    plug(false);
    stage.app.change_screens();
    stage.app.settle();
    stage.app.expect_none(Role::ComboBox, "Screen 2");
    plug(true);
    stage.app.change_screens();
    stage.app.settle();
    stage.app.expect(Role::CheckBox, "One picture across all screens");
    stage.app.find_containing(Role::ComboBox, "Screen 2");
}

/// Has the window of `stage` go to the wallpaper of the desktop that `word`
/// names, as `settings wallpaper WORD` does.
fn asks_for_desktop(stage: &mut Stage, word: &str) {
    let folder = stage.app.test_folder();
    let (page, desktop) = (folder.file("wallpaper", ""), folder.file(word, ""));
    stage.app.open_files([&page, &desktop]);
    stage.app.settle();
}

#[test]
fn a_desktop_gets_a_picture_of_its_own_and_has_a_box_while_it_has_one() {
    let screens = Key::Desktop("wallpaper.screens");
    let named = r#"{"desktops": {"virtio0/1": [{}, {"name": "Work"}]}}"#;
    let mut stage = Stage::on_machine("Taskbar", named);
    asks_for_desktop(&mut stage, "virtio0-1-2");
    assert!(stage.is_on("Wallpaper"));
    let work = "Work, Screen 2";
    assert_eq!(stage.focused(), work);
    assert_eq!(stage.app.find(Role::ComboBox, work).value(), "The same as its screen");
    stage.app.snapshot("wallpaper-desktop");
    stage.app.check_accessibility();
    stage.app.click(Role::ComboBox, work);
    stage.app.click(Role::ListItem, "Aurora");
    stage.app.settle();
    let own = json!({"virtio0/1": {"desktops": {"2": "aurora"}}});
    assert_eq!(stage.folder.has(screens), Some(own));
    // One without a name is called by its number, and a color is asked for
    // under its box.
    asks_for_desktop(&mut stage, "virtio0-0-3");
    let third = "Desktop 3, Screen 1, Example 24";
    assert_eq!(stage.focused(), third);
    stage.app.click(Role::ComboBox, third);
    stage.app.click(Role::ListItem, "A color...");
    stage.app.settle();
    stage.app.click(Role::RadioButton, "Fern");
    stage.app.settle();
    let own = json!({"virtio0/0": {"desktops": {"3": "#2f5d36"}},
        "virtio0/1": {"desktops": {"2": "aurora"}}});
    assert_eq!(stage.folder.has(screens), Some(own));
    // The box stays while the page shows, and is there again only for a
    // desktop that has its own.
    stage.app.click(Role::ComboBox, third);
    // The list opens at the picture chosen, and this is its first line.
    stage.app.press("Home");
    stage.app.click(Role::ListItem, "The same as its screen");
    stage.app.settle();
    stage.app.expect(Role::ComboBox, third);
    // Under one picture for all screens the page says why there is no box.
    stage.app.click(Role::CheckBox, "One picture across all screens");
    stage.app.settle();
    stage.app.expect_none(Role::ComboBox, work);
    stage.app.find_containing(Role::Label, "no desktop shows its own");
}

#[test]
fn a_word_that_is_no_desktop_s_opens_the_page_as_it_is() {
    let mut stage = Stage::on_machine("Taskbar", "");
    asks_for_desktop(&mut stage, "virtio0-7-2");
    assert!(stage.is_on("Wallpaper"));
    stage.app.expect_none(Role::ComboBox, "Desktop 2, Screen 1, Example 24");
}

#[test]
fn following_the_theme_is_dimmed_where_the_wallpaper_has_one_side() {
    let follow = "Follow the light and the dark theme";
    let mut stage = Stage::on_machine("Wallpaper", "");
    assert!(stage.app.find(Role::CheckBox, follow).is_enabled(), "Twilight has Daybreak");
    stage.app.click(Role::RadioButton, "Aurora");
    stage.app.settle();
    let row = stage.app.find(Role::CheckBox, follow);
    assert!(!row.is_enabled());
    assert_eq!(row.reason(), "This wallpaper looks the same in the light and the dark theme");
    // One screen with a picture that has two sides makes it count again.
    stage.app.click(Role::ComboBox, "Screen 2");
    stage.app.click(Role::ListItem, "Twilight");
    stage.app.settle();
    assert!(stage.app.find(Role::CheckBox, follow).is_enabled());
}

const STARTUP: &str = r#"{"session": {"startup": ["own/notes-server", "own/free-space"],
    "startup_off": ["own/free-space"]}}"#;

#[test]
fn startup_apps_filled_and_empty() {
    let mut stage = Stage::new();
    stage.go("Startup apps");
    stage.app.snapshot("startup-empty");
    drop(stage);
    let mut stage = Stage::with_programs(STARTUP);
    let times = stage.folder.files().times;
    fs::create_dir_all(times.parent().unwrap()).unwrap();
    fs::write(times, r#"{"own/notes-server": 1240, "own/free-space": 90}"#).unwrap();
    stage.go("Taskbar");
    stage.go("Startup apps");
    // The page reads the times when the settings are read again.
    stage.app.click(Role::Switch, "Free space");
    stage.app.settle();
    stage.app.click(Role::Switch, "Free space");
    stage.app.settle();
    stage.app.check_accessibility();
    stage.app.snapshot("startup");
}

#[test]
fn a_startup_app_is_turned_off_added_by_a_search_and_removed() {
    let mut stage = Stage::with_programs(STARTUP);
    let (startup, off) = (Key::Desktop("session.startup"), Key::Desktop("session.startup_off"));
    stage.go("Startup apps");
    stage.app.click(Role::Switch, "Notes server");
    stage.app.settle();
    assert_eq!(stage.folder.has(off), Some(json!(["own/free-space", "own/notes-server"])));
    stage.app.click(Role::Button, "Add an app...");
    stage.app.click(Role::SearchField, "Search apps");
    stage.app.type_text("photos");
    stage.app.settle();
    stage.app.click(Role::Button, "Back up photos");
    stage.app.settle();
    let all = json!(["own/notes-server", "own/free-space", "own/backup-photos"]);
    assert_eq!(stage.folder.has(startup), Some(all));
    stage.app.click(Role::Button, "Remove Notes server");
    stage.app.settle();
    let left = json!(["own/free-space", "own/backup-photos"]);
    assert_eq!(stage.folder.has(startup), Some(left));
    assert_eq!(stage.folder.has(off), Some(json!(["own/free-space"])));
    stage.app.click(Role::Switch, "Open my apps again");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("session.open_again")), Some(json!(false)));
}

#[test]
fn a_folder_and_a_picture_are_chosen_and_try_it_starts_the_command_there() {
    let mut stage = Stage::new();
    let at = stage.folder.path().join("scripts");
    fs::create_dir(&at).unwrap();
    program(&at.join("mark.sh"), "pwd > ran");
    fs::write(at.join("icon.svg"), "<svg/>").unwrap();
    stage.go("Added by you");
    stage.app.click(Role::Button, "Add a program...");
    stage.typed("Name", "Mark");
    stage.app.click(Role::Button, "Choose...");
    stage.app.answer_file_chooser([at.clone()]);
    stage.app.settle();
    stage.typed("Command", "./mark.sh");
    stage.app.click(Role::Button, "More...");
    stage.app.answer_file_chooser([at.join("icon.svg")]);
    stage.app.settle();
    let own = stage.own().remove(0);
    assert_eq!(own.command.folder, at.display().to_string());
    assert_eq!(own.icon, at.join("icon.svg").display().to_string());
    stage.app.click(Role::Button, "Try it");
    stage.app.settle();
    let ran = at.join("ran");
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while fs::read_to_string(&ran).map_or(true, |text| !text.ends_with('\n')) {
        assert!(std::time::Instant::now() < until, "it did not run");
        std::thread::yield_now();
    }
}

/// The pictures of the drawings 17 and 18.
#[test]
fn the_pages_of_the_mouse_and_the_keyboard_as_the_drawings_have_them() {
    let mut stage = Stage::new();
    stage.go("Mouse and touchpad");
    // No touchpad, no part of it.
    stage.app.expect_none(Role::Heading, "Touchpad");
    stage.app.snapshot("mouse");
    stage.app.check_accessibility();
    drop(stage);
    let mut stage = Stage::with_inputs(true, true);
    // Tall enough for every part to show whole.
    stage.app.resize(1040, 900);
    stage.go("Mouse and touchpad");
    stage.app.snapshot("mouse-touchpad");
    stage.app.check_accessibility();
    stage.go("Keyboard");
    stage.app.snapshot("keyboard");
    stage.app.check_accessibility();
}

#[test]
fn a_time_is_set_in_seconds_and_written_in_milliseconds() {
    let mut stage = Stage::new();
    stage.go("Keyboard");
    stage.app.find(Role::Slider, "Wait before repeating").perform(Action::SetValue(600.0));
    stage.app.settle();
    stage.app.advance(Duration::from_secs(1));
    stage.app.settle();
    let has = stage.folder.has(Key::Windows("keyboard.repeat_delay_ms"));
    assert_eq!(has, Some(json!(600)));
}

/// What an unlocked page says of itself.
const UNLOCKED: &str = "Unlocked for this page. It locks again when you leave it, or five minutes \
                        after the last change.";

/// Presses the button that unlocks the page, and has the system say `answer`.
fn unlock(stage: &mut Stage, answer: Result<(), NotAdministered>) {
    stage.app.click(Role::Button, "Change these settings...");
    let asks = AdministratorQuestion::Page("date-and-time".into());
    assert_eq!(stage.app.administrator_question(), Some(asks));
    stage.app.answer_page(answer);
    stage.app.settle();
}

/// The setting of the computer's that the app has the system make.
fn sets(stage: &mut Stage) -> Option<AdministratorPlan> {
    match stage.app.administrator_question()? {
        AdministratorQuestion::Plan { plan, client: None } => Some(plan),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_date_page_finds_a_zone_and_sets_it_once_an_administrator_unlocked_the_page() {
    let mut stage = on_a_laptop("Date and time", "exit 0");
    stage.app.click(Role::SearchField, "Time zone");
    stage.app.type_text("mountain");
    stage.app.settle();
    stage.app.snapshot("date-and-time");
    stage.app.check_accessibility();
    let denver =
        |stage: &mut Stage| stage.app.find(Role::Link, "Denver, United States").is_enabled();
    assert!(!denver(&mut stage), "the page opens locked");
    unlock(&mut stage, Ok(()));
    stage.app.snapshot("date-and-time-unlocked");
    stage.app.check_accessibility();
    let looks = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::Light, 100, Direction::RightToLeft))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
    stage.app.snapshot_in("date-and-time-unlocked-looks", looks.as_checksums());
    assert!(denver(&mut stage));
    stage.app.click(Role::Link, "Denver, United States");
    let zone = AdministratorPlan::setting("time.zone", "America/Denver");
    assert_eq!(sets(&mut stage), Some(zone));
    stage.app.answer_plan(Ok(()));
    stage.app.click(Role::CheckBox, "Set the clock over the network");
    let network = AdministratorPlan::setting("time.automatic", "false");
    assert_eq!(sets(&mut stage), Some(network));
    stage.app.answer_plan(Ok(()));
    assert_eq!(asked(&stage), "", "elevate is not called");
}

#[test]
fn an_unlocked_page_is_locked_by_its_button_by_the_system_and_as_the_person_leaves_it() {
    let network = |stage: &mut Stage| {
        stage.app.find(Role::CheckBox, "Set the clock over the network").is_enabled()
    };
    let mut stage = on_a_laptop("Date and time", "exit 0");
    unlock(&mut stage, Ok(()));
    assert!(stage.app.is_page_unlocked() && network(&mut stage));
    stage.app.expect(Role::Status, UNLOCKED);
    assert!(stage.said().iter().any(|said| said == UNLOCKED), "{:?}", stage.said());
    stage.app.click(Role::Button, "Lock now");
    stage.app.settle();
    assert!(!stage.app.is_page_unlocked() && !network(&mut stage));

    unlock(&mut stage, Ok(()));
    stage.app.lock_page();
    assert!(!network(&mut stage));
    assert!(stage.said().iter().any(|said| said.starts_with("Locked.")));

    unlock(&mut stage, Ok(()));
    stage.go("Keyboard");
    assert!(!stage.app.is_page_unlocked());
    stage.go("Date and time");
    assert!(!network(&mut stage));

    // One that is answered on another page unlocks nothing.
    stage.app.click(Role::Button, "Change these settings...");
    stage.go("Keyboard");
    stage.app.answer_page(Ok(()));
    assert!(!stage.app.is_page_unlocked());
    stage.go("Date and time");
    assert!(!network(&mut stage));
}

#[test]
fn a_page_is_unlocked_changed_and_locked_by_keys_alone() {
    let mut stage = on_a_laptop("Date and time", "exit 0");
    let tab_to = |stage: &mut Stage, name: &str| {
        let comes = |_| {
            stage.app.press("Tab");
            stage.focused() == name
        };
        assert!((0..60).any(comes), "Tab comes to no {name}");
    };
    tab_to(&mut stage, "Change these settings...");
    stage.app.press("Space");
    stage.app.answer_page(Ok(()));
    stage.app.settle();
    // The person is still at the place where they pressed.
    assert_eq!(stage.focused(), "Lock now");
    tab_to(&mut stage, "Set the clock over the network");
    stage.app.press("Space");
    assert!(sets(&mut stage).is_some());
    stage.app.answer_plan(Ok(()));
    tab_to(&mut stage, "Lock now");
    stage.app.press("Space");
    stage.app.settle();
    assert!(!stage.app.is_page_unlocked());
    assert_eq!(stage.focused(), "Change these settings...");
}

#[test]
fn a_page_that_the_system_does_not_unlock_stays_locked_or_asks_about_each_change() {
    let mut stage = on_a_laptop("Date and time", "exit 0");
    unlock(&mut stage, Err(NotAdministered::Canceled));
    stage.app.expect(Role::Button, "Change these settings...");
    unlock(&mut stage, Err(NotAdministered::NotAdministrator));
    assert!(stage.said().iter().any(|said| said.starts_with("This was not changed.")));
    // One that a terminal started.
    unlock(&mut stage, Err(NotAdministered::NotAllowed));
    let each = "The system asks an administrator about each change.";
    stage.app.expect(Role::Label, each);
    assert!(stage.said().iter().any(|said| said == each), "{:?}", stage.said());
    stage.app.click(Role::CheckBox, "Set the clock over the network");
    assert_eq!(sets(&mut stage), Some(AdministratorPlan::setting("time.automatic", "false")));
    stage.app.answer_plan(Err(NotAdministered::Canceled));
    assert!(stage.app.find(Role::CheckBox, "Set the clock over the network").is_checked());
}

#[test]
fn the_hours_are_the_person_s_own() {
    let mut stage = on_a_laptop("Date and time", "exit 0");
    stage.app.click(Role::RadioButton, "24 hours, 21:41");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Windows("region.hours")), Some(json!("24")));
}

/// Answers in the place of bundled in `folder` with the apps of these IDs,
/// all named Notes, for as long as the tests run.
fn installs(folder: &Folder, ids: &[&str]) {
    let one = |id: &&str| Launcher {
        id: (*id).into(),
        name: "Notes".into(),
        listed: true,
        ..Launcher::default()
    };
    bundled(folder, launchers::write(&ids.iter().map(one).collect::<Vec<_>>()));
}

#[test]
fn an_app_in_the_making_is_told_apart_and_does_not_start_at_a_sign_in() {
    let ids = ["org.example.notes/main", "org.example.notes.dev/main"];
    let startup = format!(r#"{{"session": {{"startup": ["{}"]}}}}"#, ids[1]);
    let folder = Folder::with(&startup, "");
    installs(&folder, &ids);
    let mut stage = Stage::opened(folder);
    stage.go("Startup apps");
    // One that the person's file has is there with its whole name.
    stage.app.expect(Role::Switch, "Notes (developing)");
    stage.app.click(Role::Button, "Remove Notes (developing)");
    stage.app.settle();
    stage.app.click(Role::Button, "Add an app...");
    stage.app.settle();
    stage.app.expect(Role::Button, "Notes");
    stage.app.expect_none(Role::Button, "Notes (developing)");
    // Keys can open either.
    stage.go("Shortcuts");
    stage.app.click(Role::Button, "Add a shortcut...");
    stage.app.settle();
    stage.app.expect(Role::Button, "Notes");
    stage.app.expect(Role::Button, "Notes (developing)");
}

const DEVELOP_KEYS: &str = r#"{"format": 1, "allowed": true, "keys": [
    {"key": "RWS4kT9e2FqaLm08", "from": null, "added": null},
    {"key": "RWS49Bd3xK7uQm11", "from": "laptop", "added": "2026-12-20T12:00:00Z"}]}"#;
const DEVELOPER_KEY: &str = r#"{"format": 1, "key": "RWS4kT9e2FqaLm08", "path": "/k",
    "since": "2026-11-02T12:00:00Z", "copied": null}"#;
const DEVELOPED: &str = r#"{"format": 1, "bundles": [
    {"id": "org.dukovo.sdk", "name": "SDK", "version": "1.1.0", "developed": null},
    {"id": "org.example.loan.dev", "name": "?", "version": "?",
     "developed": {"folder": "HOME/loan", "there": false}},
    {"id": "org.example.notes.dev", "name": "Notes", "version": "1.0.0",
     "developed": {"folder": "HOME/notes", "there": true}}]}"#;

/// The page for developers of a person whose bundle(1) says these three
/// documents, and ends as `does` when it is to do something. What it was
/// asked, with what was typed, is in the file `asked`.
fn developing(key: &str, keys: &str, list: &str, does: &str) -> Stage {
    let folder = Folder::with("", "");
    let machine = folder.files().computer;
    let asked = folder.path().join("machine/asked");
    let list = list.replace("HOME", &folder.path().display().to_string());
    let info = r#"{"format": 1, "data_size": {"bytes": 212000}, "grants": [],
        "permissions": [{"name": "network.outbound"}]}"#;
    let says = |text: &str| format!("cat <<'END'\n{text}\nEND");
    let asked = asked.display();
    program(
        &machine.bundle,
        &format!(
            "case \"$*\" in\n'key --json') {};;\n'develop --keys --json') {};;\n\
             'list --json') {};;\n'info org.example.notes.dev --json') {};;\ninfo*) exit 1;;\n\
             *) read -r typed; echo \"$*|$typed\" >> {asked}\n{does};;\nesac",
            says(key) + "\n",
            says(keys) + "\n",
            says(&list) + "\n",
            says(info) + "\n",
        ),
    );
    program(&machine.elevate, &format!("echo \"elevate $*\" >> {asked}\n{does}"));
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 760);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go("For developers");
    stage
}

fn a_developer(does: &str) -> Stage {
    developing(DEVELOPER_KEY, DEVELOP_KEYS, DEVELOPED, does)
}

#[test]
fn for_developers_as_the_drawing_has_it() {
    let mut stage = a_developer("exit 0");
    stage.app.snapshot("developers");
    stage.app.check_accessibility();
    let looks = Variants::one(Scheme::Light, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
    stage.app.snapshot_in("developers-looks", looks);
}

#[test]
fn for_developers_says_how_to_begin_and_makes_the_first_key() {
    let none = r#"{"format": 1, "key": null, "path": null, "since": null, "copied": null}"#;
    let keys = r#"{"format": 1, "allowed": false, "keys": []}"#;
    let mut stage = developing(none, keys, r#"{"format": 1, "bundles": []}"#, "exit 0");
    stage.app.snapshot("developers-empty");
    stage.app.check_accessibility();
    stage.app.click(Role::Button, "Make a key");
    stage.app.settle();
    assert_eq!(asked(&stage), "key|\n");
}

#[test]
fn an_app_in_the_making_and_a_computer_are_removed_after_a_question() {
    let mut stage = a_developer("exit 0");
    stage.app.click(Role::Button, "Remove... Notes");
    stage.app.settle();
    stage.app.snapshot("developers-remove");
    stage.app.click(Role::Button, "Cancel");
    stage.app.settle();
    assert_eq!(asked(&stage), "");
    stage.app.click(Role::Button, "Remove... Notes");
    stage.app.settle();
    stage.app.click(Role::Button, "Remove it");
    stage.app.settle();
    stage.app.click(Role::Button, "Remove... laptop");
    stage.app.settle();
    stage.app.click(Role::Button, "Remove it");
    stage.app.settle();
    let done = "remove org.example.notes.dev --purge|\ndevelop --remove-key RWS49Bd3xK7uQm11|\n";
    assert_eq!(asked(&stage), done);
}

#[test]
fn the_folder_of_an_app_in_the_making_opens_in_atlas_while_it_is_there() {
    let mut stage = a_developer("exit 0");
    stage.app.expect_none(Role::Button, "Show its folder org.example.loan.dev");
    stage.app.click(Role::Button, "Show its folder Notes");
    stage.app.settle();
    // The test's machine has no launcher of Atlas, which the page says.
    stage.app.find_containing(Role::Status, "Atlas did not open the folder");
    assert_eq!(asked(&stage), "");
}

#[test]
fn developing_here_is_turned_off_as_an_administrator_and_a_refusal_is_said() {
    let mut stage = a_developer("echo 'elevate: you are not an administrator' >&2; exit 1");
    stage.app.click(Role::ComboBox, "Developing apps here");
    stage.app.settle();
    stage.app.click(Role::ListItem, "Not allowed");
    stage.app.settle();
    assert_eq!(asked(&stage), "elevate bundle develop --allow off\n");
    stage.app.find_containing(Role::Label, "not an administrator");
    assert!(stage.app.find(Role::ComboBox, "Developing apps here").is_enabled());
}

#[test]
fn a_copy_of_the_key_is_saved_once_its_password_is_typed_twice() {
    let mut stage = a_developer("exit 0");
    stage.app.click(Role::Button, "Copy the public key");
    let copied = stage.app.clipboard().unwrap();
    assert_eq!(copied, ClipboardData::text("RWS4kT9e2FqaLm08"));
    stage.app.click(Role::Button, "Save a copy...");
    let file = stage.folder.path().join("copy.key");
    stage.app.answer_file_chooser([file.clone()]);
    stage.app.settle();
    let can_save = |stage: &mut Stage| stage.app.find(Role::Button, "Save the copy").is_enabled();
    assert!(!can_save(&mut stage));
    stage.app.click(Role::PasswordField, "Password");
    stage.app.type_text("four words");
    stage.app.click(Role::PasswordField, "The same again");
    stage.app.type_text("four word");
    stage.app.settle();
    assert!(!can_save(&mut stage));
    stage.app.snapshot("developers-copy");
    stage.app.type_text("s");
    stage.app.settle();
    stage.app.click(Role::Button, "Save the copy");
    stage.app.settle();
    assert_eq!(asked(&stage), format!("key copy {}|four words\n", file.display()));
}

#[test]
fn a_key_that_is_not_taken_says_why_where_its_password_is_typed() {
    let mut stage = a_developer("echo 'bundle: the password is not right' >&2; exit 1");
    stage.app.click(Role::Button, "Use another...");
    let file = stage.folder.path().join("another.key");
    fs::write(&file, "a key").unwrap();
    stage.app.answer_file_chooser([file.clone()]);
    stage.app.settle();
    stage.app.click(Role::Button, "Use this key");
    stage.app.settle();
    assert_eq!(asked(&stage), format!("key use {} --replace|\n", file.display()));
    stage.app.find_containing(Role::Label, "the password is not right");
    assert!(stage.app.find(Role::Button, "Use this key").is_enabled());
    stage.app.click(Role::Button, "Cancel");
    stage.app.settle();
    assert!(stage.app.find(Role::Button, "Use another...").is_enabled());
}

#[test]
fn a_key_that_does_not_read_hides_no_app_and_no_computer() {
    let mut stage = developing("half a key", DEVELOP_KEYS, DEVELOPED, "exit 0");
    stage.app.expect(Role::Label, "The computer's answer could not be read.");
    stage.app.expect_none(Role::Button, "Make a key");
    stage.app.expect(Role::Button, "Remove... Notes");
    stage.app.expect(Role::Button, "Remove... laptop");
    assert!(stage.app.find(Role::ComboBox, "Developing apps here").is_enabled());
}

#[test]
fn a_file_that_is_there_is_refused_before_a_password_is_typed_for_a_copy() {
    let mut stage = a_developer("exit 0");
    stage.app.click(Role::Button, "Save a copy...");
    let file = stage.folder.path().join("copy.key");
    fs::write(&file, "a photo").unwrap();
    stage.app.answer_file_chooser([file]);
    stage.app.settle();
    stage.app.expect_none(Role::PasswordField, "Password");
    assert_eq!(asked(&stage), "");
}

#[test]
fn a_first_key_from_a_file_takes_no_other_keys_place() {
    let none = r#"{"format": 1, "key": null, "path": null, "since": null, "copied": null}"#;
    let mut stage = developing(none, DEVELOP_KEYS, DEVELOPED, "exit 0");
    stage.app.click(Role::Button, "Use another...");
    let file = stage.folder.path().join("mine.key");
    fs::write(&file, "a key").unwrap();
    stage.app.answer_file_chooser([file.clone()]);
    stage.app.settle();
    stage.app.click(Role::Button, "Use this key");
    stage.app.settle();
    // One that came meanwhile is not replaced unseen.
    assert_eq!(asked(&stage), format!("key use {}|\n", file.display()));
}

#[test]
fn the_date_page_has_the_formats_that_every_program_is_told() {
    let folder = Folder::with("", "");
    laptop(&folder, "exit 0");
    let german = r#"{"region": {"formats": "de-DE"}}"#;
    fs::write(folder.files().windows.1, german).unwrap();
    let mut stage = Stage { app: TestApp::new(app(folder.files(), false)), folder };
    stage.go("Date and time");
    // The habits of the locale go before those of the country of the zone,
    // which is the United States.
    assert!(stage.app.find(Role::RadioButton, "24 hours, 21:41").is_checked());
    assert_eq!(stage.app.find(Role::ComboBox, "The week starts on").value(), "Monday");
    let today = dukui::system::today();
    let day_first = format!("{}/{}/{}", today.day(), today.month(), today.year());
    assert_eq!(stage.app.find(Role::ComboBox, "Dates").value(), day_first);
}

/// The page Shortcuts on the settings `windows`, with a terminal and the
/// programs of the person's own.
fn shortcuts(windows: &str) -> Stage {
    let folder = Folder::with("", "");
    own_programs(&folder);
    let files = folder.files();
    fs::write(&files.windows.1, windows).unwrap();
    fs::create_dir_all(&files.launchers.1).unwrap();
    for (id, name) in [("terminal", "Terminal"), ("settings", "Settings")] {
        let text = format!(
            "id = \"{id}\"\nname = \"{name}\"\nsummary = \"It\"\n\
             program = \"/system/commands/{id}\"\nicon = \"icons/{id}.svg\"\n"
        );
        fs::write(files.launchers.1.join(format!("{id}.toml")), text).unwrap();
    }
    let mut stage = Stage::opened(folder);
    stage.go("Shortcuts");
    stage
}

const CHANGED: Key = Key::Windows("keys.changed");
const GIVEN: Key = Key::Windows("keys.own");
const OF_APPS: Key = Key::Windows("global_shortcuts");

const SHORTCUTS: &str = r#"{
    "keys": {
        "changed": {"clear": "Super+E", "notices_close": ""},
        "own": [{"keys": "Ctrl+Alt+A", "launcher": "terminal"},
            {"keys": "Super+F9", "launcher": "own/backup-photos"}]
    },
    "global_shortcuts": {"org.example.meander": {"pause": "Ctrl+Alt+P"}}
}"#;

#[test]
fn the_page_of_the_shortcuts_as_the_drawing_has_it() {
    let mut stage = shortcuts(SHORTCUTS);
    stage.app.click(Role::Button, "Switch windows, the other way");
    stage.app.expect(Role::Button, "Switch windows, the other way");
    assert!(stage.app.holds_keys());
    stage.app.snapshot("shortcuts");
    stage.app.press("Super+E");
    stage.app.settle();
    assert!(!stage.app.holds_keys());
    stage.app.expect(Role::Label, "Super+E is taken: Show the desktop, and the windows again.");
    stage.app.snapshot("shortcuts-taken");
    stage.app.resize(1040, 2600);
    stage.app.snapshot("shortcuts-all");
    stage.app.check_accessibility();
}

#[test]
fn a_shortcut_is_added_in_a_pane_with_what_it_opens_and_its_keys() {
    let mut stage = shortcuts(SHORTCUTS);
    stage.app.click(Role::Button, "Add a shortcut...");
    stage.app.click(Role::SearchField, "Search apps, tasks and pages of Settings");
    stage.app.type_text("keyboard");
    stage.app.settle();
    stage.app.expect_none(Role::Button, "Free space");
    stage.app.snapshot("shortcuts-add");
    stage.app.resize(1040, 2900);
    stage.app.check_accessibility();
    assert!(!stage.app.find(Role::Button, "Add").is_enabled());
    stage.app.click(Role::Button, "Settings: Keyboard");
    stage.app.click(Role::Button, "Its keys");
    stage.app.press("Super+K");
    stage.app.settle();
    stage.app.click(Role::Button, "Add");
    stage.app.settle();
    let own = stage.folder.has(GIVEN).unwrap();
    assert_eq!(
        own[2],
        json!({"keys": "Super+K", "launcher": "settings", "task": "keyboard"}),
        "{own}"
    );
    assert_eq!(stage.app.find(Role::Button, "Settings: Keyboard").description(), "Super+K");

    // Keys that something has are taken from it as the shortcut is added.
    stage.app.click(Role::Button, "Add a shortcut...");
    stage.app.click(Role::Button, "Its keys");
    stage.app.press("Super+E");
    stage.app.settle();
    assert!(!stage.app.find(Role::Button, "Use it here instead").is_enabled());
    stage.app.click(Role::Button, "Free space");
    stage.app.click(Role::Button, "Use it here instead");
    stage.app.settle();
    let own = stage.folder.has(GIVEN).unwrap();
    assert_eq!(own[3], json!({"keys": "Super+E", "launcher": "own/free-space"}));
    assert_eq!(stage.folder.has(CHANGED), Some(json!({"clear": "", "notices_close": ""})));
}

#[test]
fn the_keys_pressed_take_the_place_of_a_shortcut_s_and_backspace_leaves_none() {
    let mut stage = shortcuts("{}");
    let mut press = |name: &str, keys: &str| {
        stage.app.click(Role::Button, name);
        stage.app.press(keys);
        stage.app.settle();
        (stage.app.find(Role::Button, name).description(), stage.folder.has(CHANGED))
    };
    let changed = |keys: &str| Some(json!({ "close": keys }));
    let built = "Close the window";
    assert_eq!(press(built, "Escape"), ("Alt+F4".to_owned(), None));
    assert_eq!(press(built, "Super+K"), ("Super+K".to_owned(), changed("Super+K")));
    assert_eq!(press(built, "Escape"), ("Super+K".to_owned(), changed("Super+K")));
    assert_eq!(press(built, "Backspace"), ("No key".to_owned(), changed("")));
    // What types, and what is the reader's or the secure key's, is not had.
    for (keys, why) in [
        ("K", "K types. Hold Ctrl, Alt or Super with it."),
        ("Super+Insert", "Super+Insert is the screen reader's, as is every key with Insert."),
        (
            "Ctrl+Alt+Delete",
            "Ctrl+Alt+Delete cannot be changed: The computer's own menu and passwords.",
        ),
    ] {
        stage.app.click(Role::Button, built);
        stage.app.press(keys);
        stage.app.settle();
        stage.app.expect(Role::Label, why);
        assert_eq!(stage.folder.has(CHANGED), changed(""), "{keys}");
    }
    stage.app.click(Role::Link, "As built: Close the window");
    stage.app.settle();
    assert_eq!(stage.app.find(Role::Button, built).description(), "Alt+F4");
    assert_eq!(stage.folder.has(CHANGED), Some(json!({})));
    stage.app.expect_none(Role::Link, "As built: Close the window");
}

#[test]
fn keys_that_are_taken_go_over_in_one_change_once_the_person_says_so() {
    let mut stage = shortcuts(SHORTCUTS);
    stage.app.click(Role::Button, "Close the window");
    stage.app.press("Ctrl+Alt+P");
    stage.app.settle();
    let pause = |keys: &str| Some(json!({"org.example.meander": {"pause": keys}}));
    assert_eq!(stage.folder.has(OF_APPS), pause("Ctrl+Alt+P"), "it is not taken unasked");
    stage.app.click(Role::Button, "Use it here instead");
    stage.app.settle();
    assert_eq!(stage.folder.has(OF_APPS), pause(""));
    assert_eq!(stage.folder.has(CHANGED).unwrap()["close"], "Ctrl+Alt+P");
    // The app's command is there still, to be given keys again.
    assert_eq!(stage.app.find(Role::Button, "org.example.meander: pause").description(), "No key");
    stage.app.expect_none(Role::Link, "Remove: org.example.meander: pause");
}

#[test]
fn what_was_added_is_removed_and_stays_when_the_page_is_put_back() {
    let mut stage = shortcuts(SHORTCUTS);
    stage.app.resize(1040, 2600);
    stage.app.click(Role::Link, "Remove: Terminal");
    stage.app.settle();
    let left = json!([{"keys": "Super+F9", "launcher": "own/backup-photos"}]);
    assert_eq!(stage.folder.has(GIVEN), Some(left.clone()));
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!((stage.folder.has(CHANGED), stage.folder.has(GIVEN)), (None, Some(left)));
}

#[test]
fn what_cannot_be_changed_has_no_button_and_super_alone_is_turned_off_and_on() {
    let mut stage = shortcuts("{}");
    stage.app.resize(1040, 2100);
    for never in ["The consoles", "Turn the magnifier off", "The screen reader, while it is on"] {
        stage.app.expect(Role::Label, never);
        stage.app.expect_none(Role::Button, never);
    }
    stage.app.click(Role::Link, "Turn off: Super menu");
    stage.app.settle();
    assert_eq!(stage.folder.has(CHANGED), Some(json!({"super_menu": ""})));
    stage.app.click(Role::Link, "As built: Super menu");
    stage.app.settle();
    assert_eq!(stage.folder.has(CHANGED), Some(json!({})));
}

#[test]
fn a_search_among_the_shortcuts_looks_at_words_and_at_keys() {
    let mut stage = shortcuts(SHORTCUTS);
    stage.app.resize(1040, 2100);
    let mut finds = |asked: &str, there: &[&str], not: &[&str]| {
        stage.app.click(Role::SearchField, "Find a shortcut");
        stage.app.press("Ctrl+A");
        stage.app.type_text(asked);
        stage.app.settle();
        there.iter().for_each(|name| stage.app.expect(Role::Button, name));
        not.iter().for_each(|name| stage.app.expect_none(Role::Button, name));
    };
    let desktop = "Show the desktop, and the windows again";
    finds("super+e", &[desktop], &["Close the window", "Terminal"]);
    finds("close f4", &["Close the window", "Close this desktop"], &[desktop, "Terminal"]);
    finds("photos", &["Back up photos"], &[desktop, "Close the window"]);
    finds("no such thing", &[], &["Close the window"]);
    stage.app.expect(Role::Label, "No shortcut has these words or keys.");
}

#[test]
fn the_reader_is_told_that_keys_are_waited_for_and_what_came_of_it() {
    let mut stage = shortcuts("{}");
    let waits = "Press the new keys... Backspace leaves it with no key. \
        Escape keeps the one it had.";
    let close = "Close the window";
    let mut heard = 0;
    let mut since = |stage: &mut Stage| {
        let said = stage.said().split_off(heard);
        heard += said.len();
        said
    };
    for (keys, came) in
        [("Super+K", "Super+K"), ("Escape", "Stays as it was: Super+K"), ("Backspace", "No key")]
    {
        stage.app.click(Role::Button, close);
        stage.app.settle();
        assert_eq!(since(&mut stage), [waits], "{keys}");
        stage.app.press(keys);
        stage.app.settle();
        assert_eq!(since(&mut stage), [came], "{keys}");
    }
    // The keyboard goes elsewhere, and nothing was pressed.
    stage.app.click(Role::Button, close);
    stage.app.settle();
    since(&mut stage);
    stage.app.click(Role::SearchField, "Find a shortcut");
    stage.app.settle();
    assert_eq!(since(&mut stage), ["Stays as it was: No key"]);

    stage.app.click(Role::Button, "Add a shortcut...");
    stage.app.click(Role::Button, "Its keys");
    stage.app.settle();
    assert_eq!(since(&mut stage), ["Press the new keys... Escape stops waiting."]);
    stage.app.press("Super+K");
    stage.app.settle();
    assert_eq!(since(&mut stage), ["Super+K"]);
}

/// bundled with one app, Notes, for a window on the files of `folder`.
fn bundled_with_notes(folder: &Folder) {
    let app = "launcher\torg.example.notes/main\tme\tlisted\twindow\tcurrent\t1.0\tExample\t\t\
        Notes\tWrites\nend\n";
    bundled(folder, app);
}

#[test]
fn a_shortcut_can_open_an_installed_app_whichever_page_the_window_opened_on() {
    for opened_on in ["Taskbar", "Shortcuts"] {
        let folder = Folder::with("", "");
        bundled_with_notes(&folder);
        let mut stage = Stage::opened(folder);
        stage.go(opened_on);
        if opened_on == "Shortcuts" {
            stage.app = stage.app.restarted(Ending::Quit, crate::app(stage.folder.files(), false));
            stage.app.resize(1040, 690);
            stage.app.settle();
        } else {
            stage.go("Shortcuts");
        }
        stage.app.click(Role::Button, "Add a shortcut...");
        stage.app.settle();
        stage.app.expect(Role::Button, "Notes");
    }
}

#[test]
fn a_search_among_the_shortcuts_reads_keys_as_keys() {
    let mut stage = shortcuts("{}");
    stage.app.resize(1040, 2100);
    let mut finds = |asked: &str, there: &str| {
        stage.app.click(Role::SearchField, "Find a shortcut");
        stage.app.press("Ctrl+A");
        stage.app.type_text(asked);
        stage.app.settle();
        stage.app.expect(Role::Button, there);
        stage.app.expect_none(Role::Button, "Close the window");
    };
    finds("super+3", "An app of the taskbar, by its place");
    finds("Super+Shift+5", "A new window of that app");
    finds("shift+super+left", "Window to the screen before");
    finds("ctrl+alt+f3", "Add a shortcut...");
    stage.app.expect(Role::Label, "The consoles");
}

/// What session(1) and the machine of [`laptop`] say, without the lid.
fn without_a_lid(stage: &Stage) {
    fs::write(stage.folder.files().computer.inputs, "1 key=ff name=Keyboard\n").unwrap();
}

#[test]
fn sleep_is_said_to_lock_only_while_a_sleep_locks() {
    let folder = Folder::with("", "");
    laptop(&folder, "exit 0");
    // The screen never locks by itself, so it is a sleep that does.
    fs::write(&folder.files().windows.1, r#"{"session": {"lock_after": 0}}"#).unwrap();
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go("Power and lock");
    stage.app.expect(Role::Label, "Sleep locks as well");
    stage.app.click(Role::CheckBox, "Lock when I close the lid, and whenever it sleeps");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Windows("session.lock_on_lid")), Some(json!(false)));
    stage.app.expect_none(Role::Label, "Sleep locks as well");
}

#[test]
fn a_machine_without_a_lid_has_the_box_for_every_sleep() {
    let folder = Folder::with("", "");
    laptop(&folder, "exit 0");
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    without_a_lid(&stage);
    let mut app = stage.app.restarted(Ending::Quit, crate::app(stage.folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    stage.app = app;
    stage.go("Power and lock");
    stage.app.expect_none(Role::CheckBox, "Lock when I close the lid, and whenever it sleeps");
    stage.app.click(Role::CheckBox, "Lock whenever it sleeps");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Windows("session.lock_on_lid")), Some(json!(false)));
}

const REFUSES: &str = "echo 'elevate: you are not an administrator' >&2; exit 1";

/// Whether the label with `words` lies in the window, which is 480 high.
fn in_sight(stage: &mut Stage, words: &str) -> bool {
    let place = stage.app.find_containing(Role::Label, words).place();
    place.is_some_and(|[_, top, _, high]| top >= 0 && top + high <= 480)
}

#[test]
fn a_refused_change_of_the_computer_s_is_announced_and_in_sight() {
    let mut stage = on_a_laptop("Power and lock", REFUSES);
    stage.app.resize(1040, 480);
    stage.app.click(Role::ComboBox, "Turn the screen off, plugged in");
    stage.app.settle();
    stage.app.click(Role::ListItem, "After 5 minutes");
    stage.app.settle();
    let said = "This was not changed. elevate: you are not an administrator";
    assert!(stage.said().iter().any(|its| its == said));
    assert!(in_sight(&mut stage, "not an administrator"));
    drop(stage);

    let mut stage = on_a_laptop("Date and time", REFUSES);
    stage.app.resize(1040, 480);
    unlock(&mut stage, Ok(()));
    stage.app.click(Role::CheckBox, "Set the clock over the network");
    stage.app.answer_plan(Err(NotAdministered::Failed("timedatectl: no clock".into())));
    stage.app.settle();
    assert!(stage.said().iter().any(|its| its.contains("no clock")));
    assert!(in_sight(&mut stage, "no clock"));
}

#[test]
fn a_time_by_hand_is_set_with_enter() {
    let folder = Folder::with("", "");
    laptop(&folder, "exit 0");
    program(&folder.files().computer.timedatectl, "echo 'NTP service: inactive'");
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go("Date and time");
    stage.app.click(Role::TextField, "Date and time by hand");
    stage.app.type_text("2026-12-22 21:41");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(asked(&stage), "timedatectl set-time 2026-12-22 21:41\n");
}

#[test]
fn a_zone_that_is_not_there_is_said_to_be_so() {
    let mut stage = on_a_laptop("Date and time", "exit 0");
    stage.app.click(Role::SearchField, "Time zone");
    stage.app.type_text("atlantis");
    stage.app.settle();
    stage.app.expect(Role::Label, "No place is called that.");
}

#[test]
fn how_the_person_reads_it_follows_the_country_of_a_zone_that_is_changed() {
    let folder = Folder::with("", "");
    laptop(&folder, "exit 0");
    let machine = folder.files().computer;
    fs::write(machine.zoneinfo.join("iso3166.tab"), "US\tUnited States\nDE\tGermany\n").unwrap();
    let zones = "US\t+3\tAmerica/Denver\nDE\t+5\tEurope/Berlin\n";
    fs::write(machine.zoneinfo.join("zone.tab"), zones).unwrap();
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go("Date and time");
    assert!(stage.app.find(Role::RadioButton, "12 hours, 9:41 PM").is_checked());
    stage.app.click(Role::SearchField, "Time zone");
    stage.app.type_text("berlin");
    stage.app.settle();
    unlock(&mut stage, Ok(()));
    stage.app.click(Role::Link, "Berlin, Germany");
    fs::remove_file(&machine.localtime).unwrap();
    std::os::unix::fs::symlink("/usr/share/zoneinfo/Europe/Berlin", &machine.localtime).unwrap();
    stage.app.answer_plan(Ok(()));
    stage.app.settle();
    assert!(stage.app.find(Role::RadioButton, "24 hours, 21:41").is_checked());
}

#[test]
fn a_zone_that_something_else_sets_shows_with_its_country_s_hours() {
    let folder = Folder::with("", "");
    laptop(&folder, "exit 0");
    let machine = folder.files().computer;
    fs::write(machine.zoneinfo.join("iso3166.tab"), "US\tUnited States\nDE\tGermany\n").unwrap();
    let zones = "US\t+3\tAmerica/Denver\nDE\t+5\tEurope/Berlin\n";
    fs::write(machine.zoneinfo.join("zone.tab"), zones).unwrap();
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go("Date and time");
    stage.app.find_containing(Role::Label, "Denver");
    assert!(stage.app.find(Role::RadioButton, "12 hours, 9:41 PM").is_checked());
    fs::remove_file(&machine.localtime).unwrap();
    std::os::unix::fs::symlink("/usr/share/zoneinfo/Europe/Berlin", &machine.localtime).unwrap();
    stage.app.advance(Duration::from_secs(10));
    stage.app.settle();
    stage.app.find_containing(Role::Label, "Berlin");
    assert!(stage.app.find(Role::RadioButton, "24 hours, 21:41").is_checked());
}

#[test]
fn the_date_page_has_the_ticks_of_the_taskbar_s_clock_whose_home_is_the_taskbar() {
    let date = Key::Desktop("taskbar.date");
    let mut stage = Stage::on_machine("Date and time", "");
    assert!(stage.app.find(Role::CheckBox, "Show the date").is_checked());
    stage.app.click(Role::CheckBox, "Show the date");
    stage.app.settle();
    assert_eq!(stage.folder.has(date), Some(json!(false)));
    // The page of the bar has the same tick, and puts it back.
    stage.go("Taskbar");
    assert!(!stage.app.find(Role::CheckBox, "Show the date").is_checked());
    stage.go("Date and time");
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!(stage.folder.has(date), Some(json!(false)));
}

#[test]
fn the_theme_that_high_contrast_took_the_place_of_comes_back() {
    let theme = Key::Windows("look.theme");
    for before in ["light", "by-time"] {
        let desktop = Folder::with("", "");
        fs::write(&desktop.files().windows.1, format!(r#"{{"look": {{"theme": "{before}"}}}}"#))
            .unwrap();
        let mut stage = Stage::opened(desktop);
        stage.go("Accessibility");
        stage.app.click(Role::CheckBox, "High contrast");
        stage.app.settle();
        assert_eq!(stage.folder.has(theme), Some(json!("high-contrast")));
        // Quick settings read the same memory.
        assert_eq!(Kept::Theme.back(stage.folder.path()), before);
        // Also in a window that is opened later.
        let mut app = stage.app.restarted(Ending::Quit, crate::app(stage.folder.files(), false));
        app.resize(1040, 690);
        app.settle();
        stage.app = app;
        stage.go("Accessibility");
        stage.app.click(Role::CheckBox, "High contrast");
        stage.app.settle();
        assert_eq!(stage.folder.has(theme), Some(json!(before)));
    }
}

#[test]
fn what_colors_the_windows_is_dimmed_in_high_contrast() {
    let mut stage = Stage::new();
    stage.go("Colors and theme");
    assert!(stage.app.find(Role::Slider, "Strength").is_enabled());
    stage.app.click(Role::RadioButton, "High contrast");
    stage.app.settle();
    assert!(!stage.app.find(Role::Slider, "Strength").is_enabled());
    let less = stage
        .app
        .within(Role::RadioGroup, "Transparency")
        .find(Role::RadioButton, "Less")
        .is_enabled();
    assert!(!less);
    stage.go("Accessibility");
    assert!(!stage.app.find(Role::CheckBox, "Less transparency").is_enabled());
    assert!(stage.app.find(Role::CheckBox, "Less motion").is_enabled());
}

#[test]
fn a_theme_by_the_time_of_day_has_its_two_hours() {
    let mut stage = Stage::new();
    stage.go("Colors and theme");
    stage.app.expect_none(Role::ComboBox, "Light from");
    stage.app.click(Role::RadioButton, "By the time of day");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Windows("look.theme")), Some(json!("by-time")));
    assert_eq!(stage.app.find(Role::ComboBox, "Light from").value(), "07:00");
    assert_eq!(stage.app.find(Role::ComboBox, "Dark from").value(), "19:00");
    stage.app.click(Role::ComboBox, "Dark from");
    stage.app.press("Down");
    stage.app.press("Down");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Windows("look.dark_from")), Some(json!("20:00")));
}

#[test]
fn an_hour_of_the_theme_is_not_offered_in_the_box_beside_it() {
    let desktop = Folder::with("", "");
    let hours = r#"{"look": {"theme": "by-time", "light_from": "05:00", "dark_from": "06:00"}}"#;
    fs::write(&desktop.files().windows.1, hours).unwrap();
    let mut stage = Stage::opened(desktop);
    stage.go("Colors and theme");
    stage.app.click(Role::ComboBox, "Dark from");
    stage.app.expect(Role::ListItem, "05:30");
    stage.app.expect_none(Role::ListItem, "05:00");
    stage.app.press("Escape");
    stage.app.click(Role::ComboBox, "Light from");
    // The list opens with the chosen hour at its foot.
    stage.app.press("Down");
    stage.app.press("Down");
    stage.app.expect(Role::ListItem, "05:30");
    stage.app.expect_none(Role::ListItem, "06:00");
}

#[test]
fn accessibility_says_that_there_is_no_filter_and_has_the_reader_s_speed_in_digits() {
    let mut stage = Stage::on_machine("Accessibility", "");
    stage.app.resize(1040, 1400);
    stage.app.expect(Role::Label, "There is no filter");
    assert_eq!(stage.app.find(Role::SpinButton, "Speed").value(), "175");
}

impl Stage {
    fn said(&mut self) -> Vec<String> {
        self.app.announcements().into_iter().map(|said| said.text).collect()
    }

    fn focused(&mut self) -> String {
        self.app.focused().map_or_else(String::new, |found| found.text())
    }

    fn search(&mut self, words: &str) {
        self.app.press("Ctrl+F");
        self.app.type_text(words);
        self.app.settle();
        self.app.press("Enter");
        self.app.settle();
    }
}

#[test]
fn a_row_that_is_not_there_when_it_is_gone_to_has_its_page_said() {
    let mut stage = Stage::new();
    stage.app.run(WindowCommand::Find("display", Some("brightness")));
    stage.app.settle();
    assert!(stage.is_on("Display"));
    assert_eq!(stage.said(), ["Display"]);
}

#[test]
fn a_search_takes_the_keyboard_to_the_row_it_finds() {
    let mut stage = Stage::new();
    stage.search("power button");
    assert_eq!(stage.focused(), "Power button");
    // A row that the page draws itself too.
    stage.search("places");
    assert_eq!(stage.focused(), "Places");
    // A row of pictures lands on the one chosen.
    stage.search("screen edge");
    assert_eq!(stage.focused(), "Bottom");
}

#[test]
fn a_way_to_a_page_that_leaves_the_keyboard_where_it_was_says_the_page() {
    let mut stage = Stage::new();
    stage.go("Super menu");
    stage.app.press("Alt+Left");
    stage.app.settle();
    assert_eq!(stage.said().last().map(String::as_str), Some("Taskbar"));
    stage.app.press("Alt+Right");
    stage.app.settle();
    assert_eq!(stage.said().last().map(String::as_str), Some("Super menu"));
    let page = stage.app.test_folder().file("taskbar", "");
    stage.app.open_files([&page]);
    stage.app.settle();
    assert_eq!(stage.said().last().map(String::as_str), Some("Taskbar"));
}

#[test]
fn put_back_is_said_once_it_is_written_and_not_when_it_cannot_be() {
    for (desktop, said) in [(r#"{"taskbar": {"size": 60}}"#, true), ("{ no settings", false)] {
        let mut stage = Stage::new();
        fs::write(stage.folder.files().desktop.1, desktop).unwrap();
        stage.app.click(Role::Link, "Put this page back as it was built");
        stage.app.settle();
        stage.app.click(Role::Button, "Put back");
        stage.app.settle();
        assert_eq!(stage.said().contains(&"Put back.".to_owned()), said, "{desktop}");
        if said {
            stage.app.expect(Role::Link, "Undo");
        } else {
            stage.app.expect_none(Role::Link, "Undo");
        }
    }
}

#[test]
fn the_edges_are_one_radio_group_whose_arrows_choose() {
    let mut stage = Stage::new();
    stage.app.expect(Role::RadioGroup, "Screen edge");
    stage.search("screen edge");
    stage.app.press("Right");
    stage.app.settle();
    assert_eq!(stage.focused(), "Left");
    assert_eq!(stage.folder.has(Key::Desktop("taskbar.edge")), Some(json!("left")));
    // One stop: the next is past the other pictures.
    stage.app.press("Tab");
    assert_eq!(stage.focused(), "Size");
}

/// The picture has the one ring, as round as the button.
#[test]
fn the_keyboard_comes_to_back_which_shows_it_with_a_ring_of_its_shape() {
    let mut stage = Stage::new();
    stage.go("Clipboard");
    for _ in 0..8 {
        if stage.focused() == "Back" {
            break;
        }
        stage.app.press("Shift+Tab");
    }
    assert_eq!(stage.focused(), "Back");
    stage.app.snapshot("back-ring");
}

#[test]
fn a_color_to_choose_has_a_name_that_the_reader_says() {
    let mut stage = Stage::new();
    stage.go("Mouse and touchpad");
    stage.app.expect(Role::RadioGroup, "Color");
    for color in ["White", "Black", "Yellow"] {
        stage.app.expect(Role::RadioButton, color);
    }
}

#[test]
fn transparency_is_dimmed_where_the_bar_is_solid_and_says_why() {
    for (key, value, why) in [
        ("theme", "high-contrast", "In high contrast the taskbar is solid"),
        ("transparency", "reduced", "With reduced transparency the taskbar is solid"),
    ] {
        let look = format!(r#"{{"look": {{"{key}": "{value}"}}}}"#);
        let folder = Folder::with("", "");
        fs::write(folder.files().windows.1, look).unwrap();
        let mut stage = Stage::opened(folder);
        let slider = stage.app.find(Role::Slider, "Transparency");
        assert_eq!((slider.is_enabled(), slider.reason()), (false, why.to_owned()));
    }
}

#[test]
fn a_fixed_list_of_the_person_s_own_says_who_set_it() {
    let system = r#"{"fixed": ["super_menu.places"]}"#;
    let mut stage = Stage::with("", system);
    stage.go("Super menu");
    stage.app.expect(Role::Label, "Set by this computer's administrator");
}

#[test]
fn a_page_put_back_keeps_the_folders_over_the_system_s_places_unless_ticked() {
    let system = r#"{"super_menu": {"places": {"hidden": ["help"]}}}"#;
    let own = r#"{"super_menu": {"places": {"added": ["/data"], "hidden": ["run"]}}}"#;
    let places = Key::Desktop("super_menu.places");
    for ticked in [false, true] {
        let mut stage = Stage::with(own, system);
        stage.go("Super menu");
        stage.app.click(Role::Link, "Put this page back as it was built");
        stage.app.settle();
        if ticked {
            stage.app.click(Role::CheckBox, "And the pins too");
        }
        stage.app.click(Role::Button, "Put back");
        stage.app.settle();
        let has = stage.folder.has(places);
        if ticked {
            assert_eq!(has, None);
        } else {
            let has = has.unwrap();
            assert_eq!((&has["added"], &has["hidden"]), (&json!(["/data"]), &json!(["help"])));
        }
    }
}

/// The document of `hardware screens` for a built-in panel and, with
/// `two`, a monitor of 27 inches.
fn screens_document(two: bool) -> String {
    let screen = |number: u32, name: &str, (w, h): (u32, u32), (mw, mh): (u32, u32)| {
        let mode = |w: u32, h: u32, preferred: bool| json!({"width": w, "height": h, "refresh_mhz": 60000, "preferred": preferred});
        json!({"number": number, "plugged": true, "maker": "EXM", "monitor": name,
            "width_mm": mw, "height_mm": mh, "mode": mode(w, h, true),
            "modes": [mode(w, h, true), mode(1280, 720, false)]})
    };
    let mut screens = vec![screen(1, "Panel", (1920, 1080), (345, 194))];
    if two {
        screens.push(screen(2, "Desk", (2560, 1440), (597, 336)));
    }
    json!({"cards": [{"name": "virtio0", "screens": screens}]}).to_string()
}

/// A window on Display of a machine with those screens, and, with `light`,
/// a backlight, whose brightness(1) writes what it is asked to set.
fn on_displays(two: bool, light: bool, desktop: &str, windows: &str) -> Stage {
    let folder = Folder::with(desktop, "");
    let files = folder.files();
    if !windows.is_empty() {
        fs::write(&files.windows.1, windows).unwrap();
    }
    let machine = files.computer;
    let document = screens_document(two);
    let asked = folder.path().join("asked-screens");
    let asked = asked.display();
    program(&machine.hardware, &format!("echo . >> '{asked}'\ncat <<'END'\n{document}\nEND"));
    if light {
        fs::create_dir_all(machine.backlight.join("acpi_video0")).unwrap();
        let level = folder.path().join("level");
        fs::write(&level, "80").unwrap();
        let level = level.display();
        program(
            &machine.brightness,
            &format!(
                "if [ \"$1\" != --json ]; then echo \"$1\" > '{level}'; fi\n\
                 printf '{{\"percent\":%s}}\\n' \"$(cat '{level}')\""
            ),
        );
    }
    let mut stage = Stage::opened(folder);
    stage.go("Display");
    stage
}

impl Stage {
    fn screens(&self) -> Option<Value> {
        self.folder.has(Key::Windows("screens"))
    }

    fn layouts(&self) -> Option<Value> {
        self.folder.has(Key::Windows("layouts"))
    }
}

const TRIED: &str = "A change of the resolution, the turn or whether a screen is used is \
    undone after 15 seconds unless you keep it.";

const NIGHTS: &str = r#"{"tint": {"on": true, "from": "21:30", "to": "06:00"}}"#;

#[test]
fn display_with_two_screens_as_the_drawing_has_it() {
    let main = r#"{"main_screen": "virtio0/1"}"#;
    let mut stage = on_displays(true, true, main, NIGHTS);
    stage.app.expect(Role::ListItem, "Screen 2, Desk, 27 inch, main screen");
    stage.app.expect(Role::CheckBox, "It is my main screen");
    stage.app.snapshot("display");
    stage.app.check_accessibility();
    let looks = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::Light, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft));
    stage.app.snapshot_in("display-looks", looks);
}

#[test]
fn show_the_numbers_has_each_screen_in_use_show_the_number_of_its_picture() {
    let mut stage = on_displays(true, false, "", "");
    let asked = crate::numbers::tests::stand_in(&stage.folder.files().computer.window_server);
    let before = stage.said().len();
    stage.app.click(Role::Button, "Show the numbers");
    stage.app.settle();
    let numbers = [("virtio0/0".to_owned(), 1), ("virtio0/1".to_owned(), 2)];
    assert_eq!(*asked.lock().unwrap(), numbers);
    assert_eq!(stage.said()[before..], ["Each screen shows its number."]);
}

#[test]
fn numbers_that_cannot_be_shown_are_said_to_be_so_under_the_button() {
    // No window server listens.
    let mut stage = on_displays(true, false, "", "");
    stage.app.click(Role::Button, "Show the numbers");
    stage.app.settle();
    stage.app.find_containing(Role::Label, "The numbers cannot be shown.");
}

#[test]
fn display_with_one_screen_has_nothing_to_drag_and_no_brightness_without_a_backlight() {
    let mut stage = on_displays(false, false, "", "");
    stage.app.expect_none(Role::Label, "Drag them to match how they stand on your desk.");
    stage.app.expect_none(Role::CheckBox, "Use this screen");
    stage.app.expect_none(Role::CheckBox, "It is my main screen");
    stage.app.expect_none(Role::Button, "Show the numbers");
    stage.app.expect_none(Role::Slider, "Brightness");
    stage.app.expect(Role::ComboBox, "Resolution");
    stage.app.snapshot("display-one");
    stage.app.check_accessibility();
}

#[test]
fn a_screen_is_moved_by_alt_with_an_arrow_and_the_reader_says_where_it_is() {
    let mut stage = on_displays(true, false, "", "");
    stage.app.click(Role::ListItem, "Screen 2, Desk, 27 inch, main screen");
    let before = stage.said().len();
    stage.app.press("Alt+Left");
    stage.app.settle();
    assert_eq!(stage.said()[before..], ["left of Screen 1"]);
    let layout = json!([{"screens": {"EXM Desk": [0, 0], "EXM Panel": [2560, 0]}}]);
    assert_eq!(stage.layouts(), Some(layout));
    let screen = stage.app.find(Role::ListItem, "Screen 2, Desk, 27 inch, main screen");
    assert_eq!(screen.description(), "left of Screen 1. Alt with an arrow key moves it.");
    // Where nothing moves, the place is said all the same.
    stage.app.press("Alt+Left");
    stage.app.settle();
    assert_eq!(stage.said()[before..], ["left of Screen 1", "left of Screen 1"]);
    stage.app.press("Alt+Down");
    stage.app.settle();
    let screen = stage.app.find(Role::ListItem, "Screen 2, Desk, 27 inch, main screen");
    assert_eq!(screen.description(), "below Screen 1. Alt with an arrow key moves it.");
}

#[test]
fn the_screens_are_a_list_whose_plain_arrows_choose_and_move_nothing() {
    let mut stage = on_displays(true, false, "", "");
    let (first, second) = ("Screen 1, Panel, 15.6 inch", "Screen 2, Desk, 27 inch, main screen");
    stage.app.expect(Role::List, "Your screens");
    stage.app.click(Role::ListItem, second);
    for (key, chosen) in [("Left", first), ("Right", second), ("Up", first), ("Down", second)] {
        stage.app.press(key);
        stage.app.settle();
        assert!(stage.app.find(Role::ListItem, chosen).is_selected(), "{key}");
        assert_eq!(stage.focused(), chosen, "{key}");
    }
    assert_eq!(stage.layouts(), None);
}

#[test]
fn a_screen_stays_at_its_side_of_another_as_its_scale_changes() {
    let mut stage = on_displays(true, false, "", "");
    stage.app.resize(1040, 900);
    let second = "Screen 2, Desk, 27 inch, main screen";
    stage.app.click(Role::ListItem, second);
    stage.app.press("Alt+Left");
    stage.app.settle();
    stage.app.click(Role::Slider, "Size of everything");
    for key in ["Home", "Right", "Right"] {
        stage.app.press(key);
    }
    stage.app.advance(Duration::from_millis(300));
    stage.app.settle();
    assert_eq!(stage.screens(), Some(json!({"EXM Desk": {"scale": 1.5}})));
    let layout = json!([{"screens": {"EXM Desk": [0, 0], "EXM Panel": [1707, 0]}}]);
    assert_eq!(stage.layouts(), Some(layout));
    let screen = stage.app.find(Role::ListItem, second);
    assert_eq!(screen.description(), "left of Screen 1. Alt with an arrow key moves it.");
}

/// How often the screens were asked for.
fn asked_screens(stage: &Stage) -> usize {
    let asked = fs::read_to_string(stage.folder.path().join("asked-screens"));
    asked.unwrap_or_default().lines().count()
}

#[test]
fn only_a_change_of_the_screens_or_the_layouts_asks_the_screens_anew() {
    let mut stage = on_displays(false, false, "", NIGHTS);
    stage.app.resize(1040, 900);
    let before = asked_screens(&stage);
    stage.app.click(Role::Slider, "Warmth");
    stage.app.press("End");
    stage.app.advance(Duration::from_secs(1));
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Windows("tint.warmth")), Some(json!(100)));
    assert_eq!(asked_screens(&stage), before);
    stage.app.click(Role::ComboBox, "Turned");
    stage.app.click(Role::ListItem, "Upside down");
    stage.app.settle();
    assert_eq!(asked_screens(&stage), before + 1);
}

#[test]
fn a_screen_that_is_plugged_in_or_pulled_out_shows_as_it_happens() {
    let mut stage = on_displays(false, false, "", "");
    let hardware = stage.folder.files().computer.hardware;
    let plug = |two| {
        let document = screens_document(two);
        program(&hardware, &format!("cat <<'END'\n{document}\nEND"));
    };
    plug(true);
    stage.app.change_screens();
    stage.app.settle();
    stage.app.expect(Role::CheckBox, "Use this screen");
    // It is heard also while another page shows.
    stage.go("Taskbar");
    plug(false);
    stage.app.change_screens();
    stage.go("Display");
    stage.app.expect_none(Role::CheckBox, "Use this screen");
}

#[test]
fn a_screen_that_cannot_be_asked_for_is_said_to_be_so_and_why() {
    let folder = Folder::with("", "");
    program(&folder.files().computer.hardware, "echo 'no card here' >&2\nexit 1");
    let mut stage = Stage::opened(folder);
    stage.go("Display");
    let said = stage.app.find_containing(Role::Label, "The screens cannot be asked for.").text();
    assert!(said.contains("hardware did not answer"), "{said}");
}

const AWAY: &str = r#"{"screens": {"EXM Panel": {"turn": 180}, "OTH Work": {"scale": 2.0}},
    "layouts": [{"screens": {"EXM Desk": [0, 0], "EXM Panel": [2560, 0]}},
        {"screens": {"EXM Panel": [0, 0], "OTH Work": [1920, 0]}}]}"#;

#[test]
fn putting_the_page_back_leaves_the_screens_that_are_not_plugged_in() {
    let mut stage = on_displays(true, false, "", AWAY);
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!(stage.screens(), Some(json!({"OTH Work": {"scale": 2.0}})));
    let work = json!([{"screens": {"EXM Panel": [0, 0], "OTH Work": [1920, 0]}}]);
    assert_eq!(stage.layouts(), Some(work));
}

#[test]
fn a_reset_that_one_file_refuses_can_still_be_undone_in_the_other() {
    let turned = r#"{"screens": {"EXM Panel": {"turn": 90}}}"#;
    let mut stage = on_displays(false, false, "no JSON", turned);
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!(stage.screens(), None);
    stage.app.click(Role::Link, "Undo");
    stage.app.settle();
    assert_eq!(stage.screens(), Some(json!({"EXM Panel": {"turn": 90}})));
}

#[test]
fn a_screen_is_dragged_to_where_it_stands_and_touches_the_other() {
    let mut stage = on_displays(true, false, "", "");
    let second = "Screen 2, Desk, 27 inch, main screen";
    let [x, y, width, height] = stage.app.find(Role::ListItem, second).place().unwrap();
    let from = (f64::from(x + width / 2), f64::from(y + height / 2));
    // Far to the left of the first screen, which is left of it.
    stage.app.drag_by(from, Vector::new(-300.0, 0.0));
    stage.app.settle();
    let layouts = stage.layouts().expect("a layout");
    let places = &layouts[0]["screens"];
    assert_eq!(places["EXM Desk"][0], 0);
    assert_eq!(places["EXM Panel"][0], 2560);
    assert_eq!(layouts.as_array().map(Vec::len), Some(1));
}

#[test]
fn what_is_set_of_a_screen_is_written_in_its_monitor_s_entry() {
    let mut stage = on_displays(true, false, "", "");
    stage.app.resize(1040, 900);
    stage.app.click(Role::ListItem, "Screen 1, Panel, 15.6 inch");
    stage.app.click(Role::ComboBox, "Resolution");
    stage.app.click(Role::ListItem, "1280 × 720, 60 Hz");
    stage.app.settle();
    stage.app.click(Role::ComboBox, "Turned");
    stage.app.click(Role::ListItem, "Upside down");
    stage.app.settle();
    let entry = json!({"mode": "1280x720@60", "turn": 180});
    assert_eq!(stage.screens(), Some(json!({"EXM Panel": entry})));
    stage.app.click(Role::CheckBox, "It is my main screen");
    stage.app.settle();
    let main = stage.folder.has(Key::Desktop("main_screen"));
    assert_eq!(main, Some(json!("virtio0/0")));
    assert!(!stage.app.find(Role::CheckBox, "It is my main screen").is_enabled());
    stage.app.click(Role::CheckBox, "Use this screen");
    stage.app.settle();
    assert_eq!(stage.screens().unwrap()["EXM Panel"]["use"], false);
    stage.app.expect_none(Role::ComboBox, "Turned");
    stage.app.expect(Role::Label, TRIED);
    stage.app.click(Role::ListItem, "Screen 2, Desk, 27 inch, main screen");
    assert!(!stage.app.find(Role::CheckBox, "Use this screen").is_enabled());
}

#[test]
fn a_scale_is_written_once_it_rests() {
    let mut stage = on_displays(false, false, "", "");
    stage.app.click(Role::Slider, "Size of everything");
    stage.app.press("End");
    assert_eq!(stage.screens(), None);
    stage.app.advance(Duration::from_millis(300));
    stage.app.settle();
    assert_eq!(stage.screens(), Some(json!({"EXM Panel": {"scale": 4.0}})));
}

#[test]
fn what_goes_back_in_the_file_shows_again_when_the_keyboard_comes_back() {
    let turned = r#"{"screens": {"EXM Panel": {"turn": 90}}}"#;
    let mut stage = on_displays(false, false, "", turned);
    assert_eq!(stage.app.find(Role::ComboBox, "Turned").value(), "A quarter to the right");
    // windowd puts the file back, and another monitor is plugged in.
    fs::write(stage.folder.files().windows.1, "{}").unwrap();
    let document = screens_document(true);
    let hardware = stage.folder.files().computer.hardware;
    program(&hardware, &format!("cat <<'END'\n{document}\nEND"));
    for focused in [true, false, true] {
        stage.app.window(0).set_focused(focused);
    }
    stage.app.settle();
    stage.app.expect(Role::CheckBox, "Use this screen");
}

#[test]
fn the_brightness_is_set_by_its_program() {
    let mut stage = on_displays(false, true, "", "");
    stage.app.resize(1040, 900);
    stage.app.click(Role::Slider, "Brightness");
    stage.app.press("Home");
    stage.app.settle();
    let level = fs::read_to_string(stage.folder.path().join("level")).unwrap();
    assert_eq!(level.trim(), "1");
}

#[test]
fn the_night_light_is_turned_on_with_the_hours_it_shows() {
    let mut stage = on_displays(false, false, "", "");
    stage.app.resize(1040, 900);
    stage.app.click(Role::CheckBox, "Warmer colors from");
    stage.app.settle();
    let tint = |stage: &Stage, key| stage.folder.has(Key::Windows(key));
    assert_eq!(tint(&stage, "tint.on"), Some(json!(true)));
    assert_eq!(tint(&stage, "tint.from"), Some(json!("21:30")));
    assert_eq!(tint(&stage, "tint.to"), Some(json!("06:00")));
    stage.app.click(Role::ComboBox, "Warmer colors end");
    stage.app.click(Role::ListItem, "05:30");
    stage.app.settle();
    assert_eq!(tint(&stage, "tint.to"), Some(json!("05:30")));
}

#[test]
fn a_night_light_cannot_end_as_it_begins_and_can_be_had_all_day_again() {
    let close = r#"{"tint": {"on": true, "from": "05:00", "to": "06:00"}}"#;
    let mut stage = on_displays(false, false, "", close);
    stage.app.resize(1040, 900);
    stage.app.click(Role::ComboBox, "Warmer colors end");
    stage.app.expect(Role::ListItem, "05:30");
    stage.app.expect_none(Role::ListItem, "05:00");
    stage.app.press("Escape");
    stage.app.click(Role::ComboBox, "Warmer colors begin");
    // The list opens with the chosen hour at its foot.
    stage.app.press("Down");
    stage.app.press("Down");
    stage.app.expect(Role::ListItem, "05:30");
    stage.app.expect_none(Role::ListItem, "06:00");
    // It stands first in the list.
    stage.app.press("Home");
    stage.app.click(Role::ListItem, "All day");
    stage.app.settle();
    let tint = |stage: &Stage, key| stage.folder.has(Key::Windows(key));
    assert_eq!((tint(&stage, "tint.from"), tint(&stage, "tint.to")), (None, None));
    assert_eq!(tint(&stage, "tint.on"), Some(json!(true)));
    assert_eq!(stage.app.find(Role::ComboBox, "Warmer colors begin").value(), "All day");
    // The hour that the other box is given is not the one chosen.
    stage.app.click(Role::ComboBox, "Warmer colors begin");
    // The list is longer than it shows: 06:00 is thirteen rows down.
    for _ in 0..13 {
        stage.app.press("Down");
    }
    stage.app.click(Role::ListItem, "06:00");
    stage.app.settle();
    assert_eq!(tint(&stage, "tint.from"), Some(json!("06:00")));
    assert_eq!(tint(&stage, "tint.to"), Some(json!("21:30")));
}

/// The window on the Taskbar page of a machine with a network card, a
/// battery and a sound output.
fn with_area(desktop: &str, system: &str) -> Stage {
    let folder = Folder::with(desktop, system);
    let computer = folder.files().computer;
    let card = computer.cards.join("eth0");
    let battery = computer.power_supply.join("BAT0");
    for (of, name, says) in
        [(&card, "type", "1"), (&card, "ifindex", "2"), (&battery, "type", "Battery")]
    {
        fs::create_dir_all(of).unwrap();
        fs::write(of.join(name), says).unwrap();
    }
    Stage::opened(folder)
}

#[test]
fn a_box_of_an_icon_is_ticked_while_the_icon_shows_and_unknown_words_stay() {
    let hidden = r#"{"taskbar": {"hidden_icons": ["notifications", "battery"]}}"#;
    let mut stage = with_area(hidden, "");
    stage.app.resize(1040, 1100);
    stage.app.settle();
    assert!(stage.app.find(Role::CheckBox, "Network").is_checked());
    assert!(stage.app.find(Role::CheckBox, "Volume").is_checked());
    assert!(!stage.app.find(Role::CheckBox, "Battery").is_checked());
    stage.app.expect(Role::CheckBox, "Show how full it is");
    let key = Key::Desktop("taskbar.hidden_icons");
    stage.app.click(Role::CheckBox, "Network");
    stage.app.settle();
    assert_eq!(stage.folder.has(key), Some(json!(["notifications", "battery", "network"])));
    stage.app.click(Role::CheckBox, "Battery");
    stage.app.settle();
    assert_eq!(stage.folder.has(key), Some(json!(["notifications", "network"])));
    stage.app.check_accessibility();
    stage.app.snapshot("taskbar-icons");
}

#[test]
fn a_fixed_list_of_hidden_icons_is_dimmed_and_says_so() {
    let system = r#"{"fixed": ["taskbar.hidden_icons"]}"#;
    let mut stage = with_area("", system);
    stage.app.click(Role::CheckBox, "Network");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("taskbar.hidden_icons")), None);
    assert!(stage.app.find(Role::CheckBox, "Network").is_checked());
    stage.app.expect(Role::Label, "Set by this computer's administrator");
}

#[test]
fn a_machine_with_no_icon_to_hide_has_no_row_for_them() {
    let folder = Folder::with("", "");
    // No card and no battery, and no output beside `default`.
    fs::create_dir_all(folder.files().computer.outputs.join("default")).unwrap();
    let mut stage = Stage::opened(folder);
    stage.app.expect(Role::CheckBox, "Show the date");
    for name in ["Network", "Volume", "Battery", "Show how full it is"] {
        stage.app.expect_none(Role::CheckBox, name);
    }
}

#[test]
fn a_program_whose_file_names_an_icon_that_there_is_not_shows_with_another() {
    let folder = Folder::with("", "");
    own_programs(&folder);
    let files = folder.files();
    let mut own = launchers::own::read(&files.launchers.0).0.remove(0);
    own.icon = "no-such-icon".into();
    let its = format!("own/{}", own.file);
    launchers::own::write(&files.launchers.0, &own).unwrap();
    let keys = json!({"keys": {"own": [{"keys": "Super+F9", "launcher": its}]}});
    fs::write(&files.windows.1, keys.to_string()).unwrap();
    let mut stage = Stage::opened(folder);
    stage.go("Shortcuts");
    stage.app.expect(Role::Button, "Back up photos");
    stage.go("Added by you");
    stage.app.expect(Role::Button, "Back up photos");
}

/// The system's launchers of the apps that the desktop page has boxes for.
fn system_apps(folder: &Folder) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let to = folder.files().launchers.1;
    fs::create_dir_all(&to).unwrap();
    for name in ["settings.toml", "help.toml", "terminal.toml"] {
        fs::copy(from.join(name), to.join(name)).unwrap();
    }
}

/// A window on `page`, on files that have `desktop` for the person's
/// desktop.json and what `prepare` puts there.
fn on_page(page: &str, desktop: &str, prepare: impl FnOnce(&Folder)) -> Stage {
    let folder = Folder::with(desktop, "");
    system_apps(&folder);
    prepare(&folder);
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go(page);
    stage
}

/// Answers each line that comes on the socket at `path` with what `answer`
/// makes of it, for as long as the test runs.
fn served(path: &Path, mut answer: impl FnMut(&str) -> String + Send + 'static) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(path).unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_ok() && !line.is_empty() {
                let said = answer(line.trim_end());
                // A program that asked may be gone.
                let _ = stream.write_all(format!("{said}\n").as_bytes());
            }
        }
    });
}

/// A sessiond that has power modes, which the person may change if `may`,
/// and what it was asked.
fn sessiond(folder: &Folder, may: bool) -> Arc<Mutex<Vec<String>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&asked);
    let mut profile = "balanced";
    served(&folder.files().computer.sessiond, move |line| {
        heard.lock().unwrap().push(line.to_owned());
        match line.strip_prefix("power-mode ") {
            Some("saver") => profile = "power-saver",
            Some("full") => profile = "performance",
            Some(_) => profile = "balanced",
            None => return format!(r#"ok {{"profile":"{profile}","may_change":{may}}}"#),
        }
        "ok".to_owned()
    });
    asked
}

/// A notifyd that keeps `settings`, and what it was told to change.
fn notifyd(folder: &Folder, settings: Settings) -> Arc<Mutex<(Settings, Vec<Change>)>> {
    let kept = Arc::new(Mutex::new((settings, Vec::new())));
    let held = Arc::clone(&kept);
    served(&folder.files().computer.notifyd, move |line| {
        let mut held = held.lock().unwrap();
        let told = match serde_json::from_str(line).unwrap() {
            Request::Settings => Told::Settings(Box::new(held.0.clone())),
            Request::Set { change } => {
                let (settings, changes) = &mut *held;
                changes.push(change.clone());
                let quiet = &mut settings.do_not_disturb;
                match change {
                    Change::DoNotDisturb(switch) => {
                        let on = Quiet { why: Why::Person, until: None };
                        quiet.now = (switch != Switch::Off).then_some(on);
                    }
                    // desktopd asks this for a client, and never Settings.
                    Change::DoNotDisturbFor { .. } => {}
                    Change::DoNotDisturbBack => {
                        let was_on = quiet.turned.take().is_some_and(|turned| turned.was_on);
                        let on = Quiet { why: Why::Person, until: None };
                        quiet.now = was_on.then_some(on);
                    }
                    Change::Schedule(hours) => quiet.schedule = hours,
                    Change::FullScreen(on) => quiet.full_screen = on,
                    Change::History(history) => settings.history = history,
                    Change::Show { app, show } => {
                        settings.apps.entry(app).or_default().show = Some(show);
                    }
                    Change::Critical { app, on } => {
                        settings.apps.entry(app).or_default().critical = on;
                    }
                    Change::Kind { app, kind, on } => {
                        let off = &mut settings.apps.entry(app).or_default().kinds_off;
                        if on {
                            off.remove(&kind)
                        } else {
                            off.insert(kind)
                        };
                    }
                }
                Told::Done
            }
            _ => Told::Error("not asked here".into()),
        };
        serde_json::to_string(&told).unwrap()
    });
    kept
}

/// Two senders, of which one may send what is critical.
fn senders() -> Settings {
    let mut settings = Settings::default();
    let chosen = App { may_be_critical: true, ..App::default() };
    settings.apps.insert(Sender::App("org.example.clock".into()), chosen);
    let chosen = App { show: Some(Show::Center), ..App::default() };
    settings.apps.insert(Sender::System, chosen);
    let schedule = Schedule {
        days: vec![1, 2, 3, 4, 5],
        from: Minute::new(22, 0).unwrap(),
        to: Minute::new(7, 0).unwrap(),
    };
    settings.do_not_disturb.schedule = Some(schedule);
    settings
}

#[test]
fn the_pages_of_the_desktop_and_of_notifications_as_they_are_drawn() {
    let mut stage = on_page("Desktop", "", |_| {});
    stage.app.snapshot("desktop");
    stage.app.check_accessibility();
    stage.go("Window layouts");
    stage.app.snapshot("layouts");
    stage.app.check_accessibility();
    // One app runs on a thread at a time.
    drop(stage);
    let mut stage = on_page("Notifications", "", |folder| {
        notifyd(folder, senders());
    });
    stage.app.resize(1040, 1000);
    stage.app.settle();
    stage.app.snapshot("notifications");
    stage.app.check_accessibility();
}

#[test]
fn a_box_puts_an_icon_last_or_takes_it_off_and_the_others_keep_place_and_name() {
    let own = r#"{"icons": {"items": [
        {"launcher": "terminal", "name": "Shell", "at": [2, 1], "mine": 1},
        {"launcher": "settings"}]}}"#;
    let mut stage = on_page("Desktop", own, |_| {});
    let items = Key::Desktop("icons.items");
    stage.app.click(Role::CheckBox, "Help");
    stage.app.settle();
    let shell = json!({"launcher": "terminal", "name": "Shell", "at": [2, 1], "mine": 1});
    let settings = json!({"launcher": "settings"});
    let help = json!({"launcher": "help"});
    assert_eq!(stage.folder.has(items), Some(json!([shell, settings, help])));
    stage.app.click(Role::CheckBox, "Settings");
    stage.app.settle();
    assert_eq!(stage.folder.has(items), Some(json!([shell, help])));
    // What the person made stays when the page is put back.
    stage.app.click(Role::CheckBox, "Open with one press, here and in Atlas");
    stage.app.settle();
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("icons.one_press")), None);
    assert_eq!(stage.folder.has(items), Some(json!([shell, help])));
}

#[test]
fn an_order_by_name_is_made_once_and_the_icons_lose_their_places() {
    let own = r#"{"icons": {"arrange": true, "items": [
        {"launcher": "terminal", "at": [2, 1]}, "settings", "help"]}}"#;
    let mut stage = on_page("Desktop", own, |_| {});
    stage.app.click(Role::ComboBox, "Order");
    stage.app.click(Role::ListItem, "Name");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("icons.sort")), Some(json!("name")));
    let items = stage.folder.has(Key::Desktop("icons.items")).unwrap();
    let launchers: Vec<_> =
        items.as_array().unwrap().iter().map(|item| item["launcher"].clone()).collect();
    assert_eq!(launchers, ["help", "settings", "terminal"]);
    assert!(items.as_array().unwrap().iter().all(|item| item.get("at").is_none()));
    stage.app.click(Role::ComboBox, "Order");
    stage.app.click(Role::ListItem, "Where I put them");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("icons.arrange")), Some(json!(false)));
}

#[test]
fn the_rows_of_the_icons_are_dimmed_while_the_icons_do_not_show() {
    let mut stage = on_page("Desktop", r#"{"icons": {"show": false}}"#, |_| {});
    for (role, name) in [
        (Role::CheckBox, "Help"),
        (Role::Slider, "Size"),
        (Role::ComboBox, "Order"),
        (Role::CheckBox, "Line up on a grid"),
        (Role::ComboBox, "On"),
    ] {
        assert!(!stage.app.find(role, name).is_enabled(), "{name}");
    }
    assert!(stage.app.find(Role::CheckBox, "Switch all screens together").is_enabled());
}

#[test]
fn the_layouts_note_names_the_keys_as_the_person_has_them() {
    let mut stage = on_page("Window layouts", "", |folder| {
        let windows = folder.files().windows.1;
        fs::write(windows, r#"{"keys": {"changed": {"layouts": "Super+G"}}}"#).unwrap();
    });
    stage.app.expect(Role::Label, "Super+G opens the layouts for the window in front.");
}

#[test]
fn the_rows_of_the_previews_are_dimmed_while_there_are_none() {
    let mut stage = on_page("Taskbar", r#"{"previews": {"show": false}}"#, |_| {});
    stage.app.resize(1040, 1100);
    stage.app.settle();
    let peek = "Show a window in its place when I rest on its preview";
    assert!(!stage.app.find(Role::CheckBox, peek).is_enabled());
    assert!(!stage.app.find(Role::Slider, "Wait").is_enabled());
}

#[test]
fn notifications_are_changed_at_notifyd_and_putting_back_leaves_the_apps_choices() {
    let mut held = None;
    let mut stage = on_page("Notifications", "", |folder| {
        held = Some(notifyd(folder, senders()));
    });
    let held = held.unwrap();
    stage.app.resize(1040, 1000);
    stage.app.settle();
    stage.app.click(Role::Switch, "Do not disturb");
    stage.app.settle();
    stage.app.click(Role::CheckBox, "While a window fills the screen");
    stage.app.settle();
    stage.app.click(Role::ComboBox, "Keep notifications");
    stage.app.click(Role::ListItem, "Not at all");
    stage.app.settle();
    assert_eq!(
        held.lock().unwrap().1,
        [
            Change::DoNotDisturb(Switch::On),
            Change::FullScreen(false),
            Change::History(History::Off),
        ]
    );
    stage.app.expect(Role::Label, "On until you turn it off");
    held.lock().unwrap().1.clear();
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    stage.app.click(Role::Button, "Put back");
    stage.app.settle();
    {
        let held = held.lock().unwrap();
        let settings = &held.0;
        assert_eq!(settings.do_not_disturb.schedule, None);
        assert!(settings.do_not_disturb.full_screen && settings.do_not_disturb.now.is_some());
        assert_eq!(settings.history, History::Kept);
        assert_eq!(settings.apps[&Sender::System].show, Some(Show::Center));
    }
    stage.app.click(Role::Link, "Undo");
    stage.app.settle();
    assert_eq!(held.lock().unwrap().0.history, History::Off);
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    stage.app.click(Role::CheckBox, "And the apps' choices too");
    stage.app.click(Role::Button, "Put back");
    stage.app.settle();
    assert_eq!(held.lock().unwrap().0.apps[&Sender::System].show, Some(Show::Banner));
}

#[test]
fn what_is_chosen_elsewhere_about_notifications_shows_as_notifyd_tells_it() {
    let line = |quiet: bool| {
        let mut settings = Settings::default();
        let on = Quiet { why: Why::Person, until: None };
        settings.do_not_disturb.now = quiet.then_some(on);
        serde_json::to_string(&Told::Settings(Box::new(settings))).unwrap() + "\n"
    };
    let follows = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&follows);
    let mut stage = on_page("Notifications", "", |folder| {
        let path = folder.files().computer.notifyd;
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let listener = UnixListener::bind(path).unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut asked = String::new();
                BufReader::new(&stream).read_line(&mut asked).unwrap();
                stream.write_all(line(false).as_bytes()).unwrap();
                if asked.contains("follow-settings") {
                    *kept.lock().unwrap() = Some(stream);
                }
            }
        });
    });
    let is_quiet = |app: &mut TestApp| app.find(Role::Switch, "Do not disturb").is_checked();
    stage.until(|_| follows.lock().unwrap().is_some());
    assert!(!is_quiet(&mut stage.app));
    let mut stream = follows.lock().unwrap().take().unwrap();
    stream.write_all(line(true).as_bytes()).unwrap();
    // No time goes by for the window.
    stage.until(|app| is_quiet(app));
}

#[test]
fn without_notifyd_its_part_is_dimmed_and_it_is_asked_again() {
    let mut stage = on_page("Notifications", "", |_| {});
    let switch = stage.app.find(Role::Switch, "Do not disturb");
    assert!(!switch.is_enabled());
    assert!(switch.reason().starts_with("Notifications cannot be asked for."));
    assert!(stage.app.find(Role::CheckBox, "Night light").is_enabled());
    notifyd(&stage.folder, Settings::default());
    stage.app.advance(Duration::from_secs(4));
    stage.app.settle();
    assert!(stage.app.find(Role::Switch, "Do not disturb").is_enabled());
    stage.app.expect(Role::Label, "Apps that send notifications show here.");
}

#[test]
fn the_power_mode_is_set_at_sessiond_and_what_uses_power_opens_a_terminal() {
    let mut asked = None;
    let mut stage = on_page("Power and lock", "", |folder| {
        laptop(folder, "exit 0");
        asked = Some(sessiond(folder, true));
        let said = folder.path().join("terminal-said");
        let terminal = folder.files().computer.terminal;
        program(&terminal, &format!("echo \"$*\" > '{}'", said.display()));
    });
    stage.app.click(Role::RadioButton, "Saver");
    stage.app.settle();
    assert!(asked.unwrap().lock().unwrap().contains(&"power-mode saver".to_owned()));
    assert!(stage.app.find(Role::RadioButton, "Saver").is_checked());
    stage.app.click(Role::Link, "What uses power...");
    stage.app.settle();
    let said = stage.folder.path().join("terminal-said");
    for _ in 0..500 {
        if fs::read_to_string(&said).is_ok_and(|said| said.ends_with('\n')) {
            break;
        }
        thread::yield_now();
        process::Command::new("true").status().unwrap();
    }
    assert_eq!(fs::read_to_string(said).unwrap(), "--stay power usage\n");
}

#[test]
fn a_person_who_may_not_change_the_power_mode_sees_it_dimmed_with_why() {
    let mut stage = on_page("Power and lock", "", |folder| {
        laptop(folder, "exit 0");
        sessiond(folder, false);
    });
    let saver = stage.app.find(Role::RadioButton, "Saver");
    assert!(!saver.is_enabled());
    assert_eq!(saver.reason(), "Only an administrator may change the power mode");
}

/// The page `page` on a home that has folders, whose files.json is `files`
/// with the home's path for each `HOME`.
fn on_atlas(page: &str, files: &str) -> Stage {
    let folder = Folder::with("", "");
    for name in ["documents", "downloads", "music", "pictures", "videos", "work"] {
        fs::create_dir_all(folder.path().join(name)).unwrap();
    }
    // What else a test keeps beside them.
    fs::write(folder.path().join(".hidden"), "system\nmachine\n").unwrap();
    if !files.is_empty() {
        let home = folder.path().to_str().unwrap();
        fs::write(folder.files().files.1, files.replace("HOME", home)).unwrap();
    }
    let mut stage = Stage::opened(folder);
    stage.go(page);
    if page == "Atlas" {
        stage.until_folder("work");
    }
    stage
}

impl Stage {
    /// Settles until `done` holds: what is on the disk is read by a thread
    /// of its own.
    fn until(&mut self, mut done: impl FnMut(&mut TestApp) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        self.app.settle();
        while !done(&mut self.app) {
            assert!(Instant::now() < end, "it did not come to be");
            std::thread::sleep(Duration::from_millis(5));
            self.app.settle();
        }
    }

    /// Settles until the list of the sidebar has a folder called `name`.
    fn until_folder(&mut self, name: &str) {
        self.until(|app| {
            let rows = app.find(Role::List, "Sidebar").items();
            rows.iter().any(|row| row.contains(name))
        });
    }
}

#[test]
fn the_page_of_atlas_as_it_is_drawn() {
    let sidebar = r#"{"sidebar": {"favorites": [{"path": "/shared/plans", "name": "Our plans"}],
        "hidden": ["HOME/music", "HOME/videos"]}}"#;
    let mut stage = on_atlas("Atlas", sidebar);
    stage.app.resize(1040, 900);
    stage.app.snapshot("atlas");
    stage.app.check_accessibility();
    let looks = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::Light, 100, Direction::RightToLeft))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
    stage.app.snapshot_in("atlas-looks", looks.as_checksums());
}

#[test]
fn the_folders_of_the_sidebar_are_shown_and_moved_and_new_ones_stay_out() {
    let mut stage = on_atlas("Atlas", "");
    stage.app.resize(1040, 1000);
    let home = stage.folder.path().to_str().unwrap().to_owned();
    let paths =
        |names: &[&str]| json!(names.iter().map(|its| format!("{home}/{its}")).collect::<Vec<_>>());
    let (order, hidden) = (Key::Files("sidebar.order"), Key::Files("sidebar.hidden"));
    stage.app.click(Role::ListItem, "Music");
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(stage.folder.has(hidden), Some(paths(&["music"])));
    stage.app.press("Alt+Up");
    stage.app.settle();
    let all = ["documents", "music", "downloads", "pictures", "videos", "work"];
    assert_eq!(stage.folder.has(order), Some(paths(&all)));

    stage.app.click(Role::CheckBox, "New folders of Home join the sidebar");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Files("sidebar.join")), Some(json!(false)));
    fs::create_dir(stage.folder.path().join("new")).unwrap();
    stage.until_folder("new");
    let new = stage.app.find(Role::ListItem, "new");
    assert_eq!(new.description(), "Not shown");
    stage.app.click(Role::ListItem, "new");
    stage.app.press("Enter");
    stage.app.settle();
    let all = ["documents", "music", "downloads", "pictures", "videos", "work", "new"];
    assert_eq!(stage.folder.has(order), Some(paths(&all)));
    assert_eq!(stage.folder.has(hidden), Some(paths(&["music"])));
}

#[test]
fn favorites_are_moved_and_taken_out_with_the_name_they_have() {
    let favorites = r#"{"sidebar": {"favorites": ["/shared", {"path": "/data", "name": "All"}]}}"#;
    let mut stage = on_atlas("Atlas", favorites);
    stage.app.resize(1040, 900);
    let favorites = Key::Files("sidebar.favorites");
    stage.app.click(Role::ListItem, "All");
    stage.app.press("Alt+Up");
    stage.app.settle();
    let all = json!([{"path": "/data", "name": "All"}, "/shared"]);
    assert_eq!(stage.folder.has(favorites), Some(all));
    stage.app.press("Delete");
    stage.app.settle();
    assert_eq!(stage.folder.has(favorites), Some(json!(["/shared"])));
    // They are the person's own, so they stay when the page is put back.
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!(stage.folder.has(favorites), Some(json!(["/shared"])));
}

#[test]
fn a_new_window_of_atlas_shows_a_folder_that_was_chosen() {
    let mut stage = on_atlas("Atlas", "");
    let key = Key::Files("open_at");
    stage.app.click(Role::ComboBox, "A new window shows");
    stage.app.click(Role::ListItem, "Computer");
    stage.app.settle();
    assert_eq!(stage.folder.has(key), Some(json!("computer")));
    for (chosen, word) in [("/data/plans", "/data/plans"), ("HOME", "home")] {
        stage.app.click(Role::ComboBox, "A new window shows");
        stage.app.click(Role::ListItem, "Choose a folder...");
        let chosen = chosen.replace("HOME", stage.folder.path().to_str().unwrap());
        stage.app.answer_file_chooser([chosen]);
        stage.app.settle();
        assert_eq!(stage.folder.has(key), Some(json!(word)));
    }
    // What stands for a number or a flag in the file is written as one.
    stage.app.click(Role::RadioButton, "One press");
    stage.app.click(Role::RadioButton, "1,024s (MiB)");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("icons.one_press")), Some(json!(true)));
    assert_eq!(stage.folder.has(Key::Files("units")), Some(json!(1024)));
}

#[test]
fn a_line_is_taken_out_of_a_menu_of_atlas_and_the_desktops_stay_as_they_are() {
    let mut stage = on_atlas("Atlas", "");
    stage.app.resize(1040, 900);
    let key = Key::Desktop("menus.hidden");
    let desktop = stage.folder.files().desktop.1;
    fs::write(desktop, r#"{"menus": {"hidden": {"taskbar": ["lock"]}}}"#).unwrap();
    stage.app.click(Role::ComboBox, "Menu of");
    stage.app.click(Role::ListItem, "A drive");
    stage.app.settle();
    stage.app.click(Role::ListItem, "See what uses space");
    stage.app.press("Enter");
    stage.app.settle();
    let hidden = json!({"drive": ["what-uses-space"], "taskbar": ["lock"]});
    assert_eq!(stage.folder.has(key), Some(hidden));
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!(stage.folder.has(key), Some(json!({"taskbar": ["lock"]})));
}

#[test]
fn every_view_is_forgotten_and_the_templates_have_a_folder() {
    let mut stage = on_atlas("Atlas", "");
    let views = stage.folder.path().join(file_kit::views::FILE);
    fs::create_dir_all(views.parent().unwrap()).unwrap();
    fs::write(&views, r#"{"folders": [{"path": "/data", "look": "list", "by": "size"}]}"#).unwrap();
    stage.app.click(Role::Button, "Forget every folder's own view");
    stage.app.settle();
    assert_eq!(fs::read_to_string(views).unwrap(), r#"{"folders":[]}"#);

    // Atlas is no program of a build machine, which the page then says.
    stage.app.click(Role::Link, "Open the templates folder");
    stage.app.settle();
    let said = stage.app.find_containing(Role::Alert, "Atlas did not open the folder: ").text();
    stage.app.click(Role::Button, "Close");
    stage.app.settle();
    stage.app.expect_none(Role::Alert, &said);
    assert!(stage.folder.path().join(".local/share/templates").is_dir());
}

#[test]
fn the_tree_has_open_the_group_of_the_page_alone_and_one_that_is_pressed() {
    let mut stage = Stage::new();
    stage.app.expect(Role::TreeItem, "Desktop");
    stage.app.expect_none(Role::TreeItem, "Shortcuts");
    stage.app.click(Role::TreeItem, "Devices");
    stage.app.expect(Role::TreeItem, "Shortcuts");
    stage.app.expect_none(Role::TreeItem, "Desktop");
}

#[test]
fn a_filter_that_is_chosen_is_turned_on_and_off_again_with_the_page_put_back() {
    let folder = Folder::with("", "");
    fs::write(&folder.files().windows.1, r#"{"colors": {"on": false}}"#).unwrap();
    let mut stage = Stage::opened(folder);
    stage.go("Accessibility");
    stage.app.resize(1040, 1400);
    let (filter, on) = (Key::Windows("colors.filter"), Key::Windows("colors.on"));
    stage.app.click(Role::ComboBox, "Colors I tell apart poorly");
    stage.app.click(Role::ListItem, "Gray only");
    stage.app.settle();
    assert_eq!(stage.folder.has(filter), Some(json!("grayscale")));
    assert_eq!(stage.folder.has(on), Some(json!(true)));
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!((stage.folder.has(filter), stage.folder.has(on)), (None, None));
}

#[test]
fn the_voice_that_was_picked_stays_picked_after_a_question_that_was_closed() {
    let mut stage = Stage::on_machine("Accessibility", "");
    stage.app.resize(1040, 1400);
    let elevate = stage.folder.files().computer.elevate;
    program(&elevate, "echo 'elevate: no password was typed' >&2; exit 1");
    stage.app.click(Role::ComboBox, "Voice");
    stage.app.click(Role::ListItem, "German");
    stage.app.click(Role::Button, "Save voice and speed");
    stage.app.settle();
    // Also once the page asks again.
    stage.app.advance(Duration::from_secs(3));
    stage.app.settle();
    assert!(stage.app.find(Role::ComboBox, "Voice").value().contains("German"));
    assert!(stage.app.find(Role::Button, "Save voice and speed").is_enabled());
}

#[test]
fn a_startup_app_s_switch_is_dimmed_where_what_is_off_is_fixed() {
    let folder = Folder::with(STARTUP, r#"{"fixed": ["session.startup_off"]}"#);
    own_programs(&folder);
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go("Startup apps");
    assert!(!stage.app.find(Role::Switch, "Notes server").is_enabled());
    assert!(stage.app.find(Role::Button, "Remove Notes server").is_enabled());
}

#[test]
fn what_the_computer_says_is_asked_again_while_its_page_shows() {
    let folder = Folder::with("", "");
    laptop(&folder, "exit 0");
    let paths = folder.files().computer;
    program(&paths.session, "exit 1");
    let mut app = TestApp::new(app(folder.files(), false));
    app.resize(1040, 690);
    app.settle();
    let mut stage = Stage { app, folder };
    stage.go("Power and lock");
    stage.app.expect_none(Role::Label, "When the lid closes");
    // The service answers again, and a lock time above its most is set.
    let says = SESSION_SAYS.replace("\"lock_after_most\": null", "\"lock_after_most\": 120");
    program(&paths.session, &format!("cat <<'END'\n{says}\nEND"));
    stage.app.advance(Duration::from_secs(3));
    stage.app.settle();
    stage.app.expect(Role::Label, "When the lid closes");
    let really = "After 2 minutes this computer locks, whatever longer time is chosen.";
    stage.app.expect(Role::Label, really);
    stage.go("Date and time");
    assert!(stage.app.find(Role::CheckBox, "Set the clock over the network").is_checked());
    program(&paths.timedatectl, "echo 'NTP service: inactive'");
    stage.app.advance(Duration::from_secs(10));
    stage.app.settle();
    assert!(!stage.app.find(Role::CheckBox, "Set the clock over the network").is_checked());
    stage.go("Keyboard");
    fs::write(&paths.keyboard, "layout = de\n").unwrap();
    stage.app.advance(Duration::from_secs(3));
    stage.app.settle();
    assert!(stage.app.find(Role::ComboBox, "Layout").value().contains("German"));
}

#[test]
fn a_putting_back_that_notifyd_refuses_is_said_at_the_foot_and_what_was_done_is_undone() {
    let mut held = None;
    let mut stage = on_page("Notifications", "", |folder| {
        let settings = Arc::new(Mutex::new((false, History::Off)));
        let kept = Arc::clone(&settings);
        // Puts back the first change and refuses the next.
        served(&folder.files().computer.notifyd, move |line| {
            let mut kept = kept.lock().unwrap();
            let told = match serde_json::from_str(line).unwrap() {
                Request::Settings => {
                    let mut all = Settings::default();
                    all.do_not_disturb.full_screen = kept.0;
                    all.history = kept.1;
                    Told::Settings(Box::new(all))
                }
                Request::Set { change: Change::FullScreen(on) } => {
                    kept.0 = on;
                    Told::Done
                }
                _ => Told::Error("the disk is full".into()),
            };
            serde_json::to_string(&told).unwrap()
        });
        held = Some(settings);
    });
    let held = held.unwrap();
    stage.app.resize(1040, 1000);
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    stage.app.click(Role::Button, "Put back");
    stage.app.settle();
    stage.app.expect(Role::Label, "This was not changed. the disk is full");
    assert!(held.lock().unwrap().0);
    stage.app.click(Role::Link, "Undo");
    stage.app.settle();
    assert!(!held.lock().unwrap().0);
}

#[test]
fn a_window_on_the_smallest_screen_has_the_page_s_name_and_all_of_the_page() {
    let mut stage = Stage::on_machine("Accessibility", "");
    stage.app.resize(600, 400);
    stage.app.settle();
    stage.app.snapshot("accessibility-600");
    stage.app.resize(1040, 690);
    stage.go("Power and lock");
    stage.app.resize(600, 400);
    stage.app.settle();
    stage.app.snapshot("power-600");
}
