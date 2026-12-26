// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test that runs on a real Dukovo, of `#[dukui::test(machine)]`: the
//! app runs there as any app does, under windowd and in its sandbox, and
//! the test drives it from outside with `dukui-driver` (ADR 1039), by the
//! roles and names the screen reader keeps and never by position.
//!
//! `dukovo test` starts the app and sets `DUKOVO_TEST_APP` to its ID before
//! it runs these tests. A search that fails names the role and the name,
//! and what the driver said.

use std::ffi::OsString;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::access::Role;

/// The variable that holds the ID of the app under test.
const APP: &str = "DUKOVO_TEST_APP";
/// The test program that reaches the desktop, which a test machine has.
const DRIVER: &str = "dukui-driver";
/// The window server's socket where a signed-in person's desktop listens.
const DESKTOP: &str = "wayland-0";
/// How long an element or the app's window is waited for.
const PATIENCE: Duration = Duration::from_secs(20);
/// The time between two looks.
const BETWEEN: Duration = Duration::from_millis(100);

/// Drives the app of a test on a Dukovo.
#[derive(Debug)]
pub struct MachineApp {
    driver: OsString,
    patience: Duration,
}

impl MachineApp {
    /// Clicks the element of `role` named `name`, waiting until there is
    /// one.
    ///
    /// # Panics
    ///
    /// If none comes, or the desktop cannot be reached.
    #[track_caller]
    pub fn click(&mut self, role: Role, name: &str) {
        self.wait_for(&["click", word(role), name]);
    }

    /// Waits until there is an element of `role` named `name`.
    ///
    /// # Panics
    ///
    /// As [`MachineApp::click`].
    #[track_caller]
    pub fn expect(&mut self, role: Role, name: &str) {
        self.wait_for(&["find", word(role), name]);
    }

    /// Presses `keys`, such as `Ctrl+Up`, chords one after another with a
    /// space between them.
    ///
    /// # Panics
    ///
    /// If the desktop cannot be reached or a key has no such name.
    #[track_caller]
    pub fn press(&mut self, keys: &str) {
        let chords = keys.to_lowercase();
        let mut words = vec!["keys"];
        words.extend(chords.split_whitespace());
        self.must(&words);
    }

    /// Types `text` with the person's keyboard layout.
    ///
    /// # Panics
    ///
    /// If the desktop cannot be reached or a character cannot be typed.
    #[track_caller]
    pub fn type_text(&mut self, text: &str) {
        self.must(&["type", text]);
    }

    /// Runs the driver with `words` and gives what it wrote on standard
    /// error when it did not do what was asked.
    fn run(&self, words: &[&str]) -> Result<(), String> {
        let mut driver = Command::new(&self.driver);
        driver.args(words);
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            driver.env("WAYLAND_DISPLAY", DESKTOP);
        }
        match driver.output() {
            Ok(done) if done.status.success() => Ok(()),
            Ok(done) => Err(String::from_utf8_lossy(&done.stderr).trim_end().to_string()),
            Err(why) => Err(format!("cannot run {DRIVER}: {why}")),
        }
    }

    #[track_caller]
    fn must(&self, words: &[&str]) {
        if let Err(why) = self.run(words) {
            panic!("`{DRIVER} {}` failed: {why}", words.join(" "));
        }
    }

    /// Runs the driver with `words` until it succeeds: a window shows what
    /// changed only at its next frame.
    #[track_caller]
    fn wait_for(&self, words: &[&str]) {
        let until = Instant::now() + self.patience;
        loop {
            let Err(why) = self.run(words) else { return };
            assert!(Instant::now() < until, "`{DRIVER} {}` failed: {why}", words.join(" "));
            std::thread::sleep(BETWEEN);
        }
    }
}

/// Runs `test` on the app that `dukovo test` started, once its window is
/// there.
///
/// # Panics
///
/// Without `dukovo test`, if the window does not come, or if `test` does.
#[doc(hidden)]
#[track_caller]
pub fn on_machine(test: fn(&mut MachineApp)) {
    let Some(id) = std::env::var(APP).ok().filter(|id| !id.is_empty()) else {
        panic!("this test needs a Dukovo: run `dukovo test`");
    };
    let mut app = MachineApp { driver: DRIVER.into(), patience: PATIENCE };
    app.wait_for(&["wait", &id, "1"]);
    test(&mut app);
}

/// The word for `role`, as dukovo-accessibility(7) spells it.
fn word(role: Role) -> &'static str {
    match role {
        Role::Window => "window",
        Role::Dialog => "dialog",
        Role::AlertDialog => "alert-dialog",
        Role::Pane => "pane",
        Role::Toolbar => "toolbar",
        Role::MenuBar => "menu-bar",
        Role::StatusBar => "status-bar",
        Role::Navigation => "navigation",
        Role::Menu => "menu",
        Role::MenuItem => "menu-item",
        Role::CheckMenuItem => "check-menu-item",
        Role::RadioMenuItem => "radio-menu-item",
        Role::Separator => "separator",
        Role::Group => "group",
        Role::Heading => "heading",
        Role::Label => "label",
        Role::Link => "link",
        Role::Image => "image",
        Role::Button => "button",
        Role::ToggleButton => "toggle-button",
        Role::PopupButton => "popup-button",
        Role::CheckBox => "check",
        Role::Switch => "switch",
        Role::RadioGroup => "radio-group",
        Role::RadioButton => "radio",
        Role::ComboBox => "combo-box",
        Role::Slider => "slider",
        Role::SpinButton => "spin-button",
        Role::ProgressBar => "progress",
        Role::Meter => "meter",
        Role::TextField => "field",
        Role::SearchField => "search-field",
        Role::PasswordField => "password-field",
        Role::DateField => "date-field",
        Role::TimeField => "time-field",
        Role::Document => "document",
        Role::List => "list",
        Role::ListItem => "item",
        Role::Grid => "grid",
        Role::GridCell => "grid-cell",
        Role::Table => "table",
        Role::Row => "row",
        Role::Cell => "cell",
        Role::ColumnHeader => "column-header",
        Role::RowHeader => "row-header",
        Role::Tree => "tree",
        Role::TreeItem => "tree-item",
        Role::TabList => "tabs",
        Role::Tab => "tab",
        Role::TabPanel => "tab-panel",
        Role::Chart => "chart",
        Role::Video => "video",
        Role::WebView => "web-view",
        Role::Alert => "alert",
        Role::Status => "status",
        Role::Tooltip => "tooltip",
        Role::Canvas => "canvas",
        Role::GpuView => "gpu-view",
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;

    use super::*;

    /// A driver that writes down what it is asked, and finds nothing until
    /// it has been asked `after` times.
    struct Fake {
        folder: PathBuf,
    }

    impl Fake {
        fn new(name: &str, after: usize) -> Fake {
            let folder =
                std::env::temp_dir().join(format!("dukui-driver-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            let log = folder.join("asked");
            let _ = fs::remove_file(&log);
            let text = format!(
                "#!/bin/sh\nprintf '%s|' \"$@\" >>{log}\necho >>{log}\n\
                 [ $(wc -l <{log}) -gt {after} ] || {{ echo nothing >&2; exit 1; }}\n",
                log = log.display()
            );
            let driver = folder.join("driver");
            fs::write(&driver, text).unwrap();
            fs::set_permissions(&driver, fs::Permissions::from_mode(0o755)).unwrap();
            Fake { folder }
        }

        fn app(&self, patience: Duration) -> MachineApp {
            MachineApp { driver: self.folder.join("driver").into(), patience }
        }

        fn asked(&self) -> Vec<String> {
            fs::read_to_string(self.folder.join("asked"))
                .unwrap()
                .lines()
                .map(String::from)
                .collect()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn an_element_is_waited_for_and_keys_and_text_go_to_the_driver() {
        let fake = Fake::new("waits", 2);
        let mut app = fake.app(Duration::from_secs(10));
        app.click(Role::Button, "Increment");
        app.expect(Role::Heading, "Count: 1");
        app.press("Ctrl+Up Ctrl+0");
        app.type_text("two words");
        assert_eq!(
            fake.asked(),
            [
                "click|button|Increment|",
                "click|button|Increment|",
                "click|button|Increment|",
                "find|heading|Count: 1|",
                "keys|ctrl+up|ctrl+0|",
                "type|two words|",
            ]
        );
    }

    #[test]
    #[should_panic(expected = "`dukui-driver find check Done` failed: nothing")]
    fn what_never_comes_is_named_with_what_the_driver_said() {
        let fake = Fake::new("never", 1_000_000);
        fake.app(Duration::from_millis(200)).expect(Role::CheckBox, "Done");
    }
}
