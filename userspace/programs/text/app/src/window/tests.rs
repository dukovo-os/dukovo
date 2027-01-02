// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The editor, driven without a window server over files in a folder of its
//! own.

use std::time::{Duration, Instant};
use std::{fs, thread};

use dukui::TextDocument;
use dukui::access::Role;
use dukui::testing::{Ending, TestApp, TestFile, TestFolder};

use super::EditorCommand;
use crate::kept::Kept;
use crate::kinds::Kind;
use crate::prefs::{OpensIn, Prefs};
use crate::system::System;

mod checking;
mod clients;
mod files;
mod kinds;
mod large;
mod page;
mod pictures;
mod schemas;
mod system;
mod windows;

/// Past the pause after which what the person wrote is kept.
const PAUSE: Duration = Duration::from_secs(3);

/// How long something that takes time of its own may take.
const PATIENCE: Duration = Duration::from_secs(20);

/// The editor with an untitled text.
fn editor() -> TestApp {
    editor_with(Prefs::default())
}

/// The editor of a person who prefers `prefs`, with an untitled text.
fn editor_with(prefs: Prefs) -> TestApp {
    let mut app = TestApp::new(crate::app());
    app.set_stored(prefs);
    app.resize(900, 640);
    app.settle();
    app
}

/// The editor on `system`, with an untitled text.
fn editor_on(system: System) -> TestApp {
    let mut app = TestApp::new(crate::app_of(system));
    app.resize(900, 640);
    app.settle();
    app
}

/// The editor with a file `name` that holds `bytes`.
fn editor_of(name: &str, bytes: impl AsRef<[u8]>) -> (TestApp, TestFolder, TestFile) {
    editor_of_with(Prefs::default(), name, bytes)
}

fn editor_of_with(
    prefs: Prefs,
    name: &str,
    bytes: impl AsRef<[u8]>,
) -> (TestApp, TestFolder, TestFile) {
    let mut app = editor_with(prefs);
    let folder = app.test_folder();
    let file = folder.file(name, bytes);
    open(&mut app, &file);
    (app, folder, file)
}

/// Opens `file`, and waits until it is read or the window asks about it.
fn open(app: &mut TestApp, file: &TestFile) {
    app.open_files([file]);
    app.settle();
    // The untitled window with nothing in it gives way to the file's.
    let name = file.path().file_name().unwrap().to_string_lossy();
    wait_for(app, "its window", |app| {
        (0..app.windows()).rev().any(|n| app.window(n).title().contains(&*name))
    });
    is_read(app);
}

/// Waits until the file is read, or could not be.
fn is_read(app: &mut TestApp) {
    app.settle();
    wait_for(app, "it is read", |app| {
        let shows =
            [(Role::PopupButton, "File"), (Role::Button, "Close"), (Role::Button, "The end")];
        !app.has(Role::ProgressBar, "") && shows.iter().any(|&(role, name)| app.has(role, name))
    });
}

/// Waits until the last window is gone.
fn is_closed(app: &mut TestApp) {
    let begun = Instant::now();
    while app.is_running() {
        assert!(begun.elapsed() < PATIENCE, "the window is still open");
        thread::sleep(Duration::from_millis(5));
        app.settle();
    }
}

/// The text of the document whose window is asked.
fn text(app: &mut TestApp) -> String {
    let name = app.window(0).title();
    app.find(Role::TextField, &format!("Text of {name}")).value()
}

/// Puts the cursor at the end of the text and types `words`.
fn type_at_end(app: &mut TestApp, words: &str) {
    app.press("Ctrl+End");
    app.type_text(words);
}

/// Saves the text, and waits until the disk has it.
fn save(app: &mut TestApp) {
    app.press("Ctrl+S");
    is_saved(app);
}

/// Waits until nothing is being written.
fn is_saved(app: &mut TestApp) {
    wait_for(app, "it is saved", |app| !app.has(Role::Label, "Saving…"));
}

/// Waits until `is_there`, which takes time of its own.
fn wait_for(app: &mut TestApp, what: &str, mut is_there: impl FnMut(&mut TestApp) -> bool) {
    let begun = Instant::now();
    while !is_there(app) {
        if begun.elapsed() > PATIENCE {
            // The panic says what the window holds.
            app.expect(Role::Label, what);
        }
        thread::sleep(Duration::from_millis(5));
        app.settle();
    }
}
