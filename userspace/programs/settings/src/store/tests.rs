// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the store does with the files, by the commands that a page sends.

use std::cell::OnceCell;
use std::fs;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use dukui::App;
use dukui::testing::TestApp;
use serde_json::json;
use settings_file::desktop::Edge;
use settings_file::{change, with};

use super::*;
use crate::last::Last;
use crate::tests::Folder;
use crate::window::{Frame, WindowCommand};

const SIZE: Key = Key::Desktop("taskbar.size");
const HIDE: Key = Key::Desktop("taskbar.hide");
const SPEED: Key = Key::Windows("pointer.speed");
const PINNED: Key = Key::Desktop("taskbar.pinned");

fn set(key: Key, value: Value) -> StoreCommand {
    let label = Text::verbatim("Its row");
    StoreCommand::Set(Changes { key, label, dimmed: None, value, percent: false, mirror: None })
}

/// The window with a store on the files of `folder`.
struct Running {
    app: TestApp,
    store: Shared<Store>,
}

impl Running {
    fn on(folder: &Folder) -> Running {
        let made: Rc<OnceCell<Shared<Store>>> = Rc::default();
        let (keeps, files) = (Rc::clone(&made), folder.files());
        // A model that is made as a window opens is one that runs.
        let app = App::new("org.dukovo.settings.test").window(move || {
            let store = Shared::new(Store::new(files.clone(), false));
            let store = keeps.get_or_init(|| store).clone();
            Frame::window(store, Shared::new(Last::default()))
        });
        let mut app = TestApp::new(app);
        app.settle();
        let store = made.get().unwrap().clone();
        Running { app, store }
    }

    fn run(&mut self, command: StoreCommand) {
        self.app.run(WindowCommand::Store(command));
    }

    fn value(&self, key: Key) -> Value {
        self.store.get().value(key)
    }
}

/// Has another program set `key` in the person's file.
fn another_sets(folder: &Folder, key: Key, value: &Value) {
    let (group, name) = key.path();
    let file = folder.files().personal(key.file()).to_owned();
    change(&file, |text| with(text, group.as_slice(), name, value).map(Some)).unwrap();
}

#[test]
fn a_change_is_written_to_the_file_of_its_key_and_leaves_the_rest() {
    let folder = Folder::with(r#"{"taskbar": {"edge": "left", "later": 1}}"#, "");
    let mut running = Running::on(&folder);
    running.run(set(HIDE, json!(true)));
    running.run(set(SPEED, json!(0.5)));
    running.app.advance(REST);
    assert_eq!((folder.has(HIDE), folder.has(SPEED)), (Some(json!(true)), Some(json!(0.5))));
    assert_eq!(folder.has(Key::Desktop("taskbar.edge")), Some(json!("left")));
    assert_eq!(folder.has(Key::Desktop("taskbar.later")), Some(json!(1)));
}

#[test]
fn a_fixed_key_is_not_changed() {
    let folder = Folder::with("", r#"{"fixed": ["taskbar.hide"], "taskbar": {"hide": true}}"#);
    let mut store = Store::new(folder.files(), false);
    assert!(store.is_fixed(HIDE) && store.is_on(HIDE));
    store.set(HIDE, json!(false), dukui::system::now());
    store.put(&[(HIDE, Some(json!(false)))]);
    assert!(store.is_on(HIDE) && store.is_at_rest());
}

#[test]
fn a_slider_s_many_values_are_one_write_of_the_last() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    for size in [42, 44, 46, 48] {
        running.run(set(SIZE, json!(size)));
        running.app.advance(REST / 4);
        assert_eq!(running.value(SIZE), size, "it shows at once");
        assert_eq!(folder.has(SIZE), None, "and is not written while it moves");
    }
    running.app.advance(REST);
    assert_eq!(folder.has(SIZE), Some(json!(48)));
}

#[test]
fn another_change_ends_a_slider_s_rest_and_is_written_after_it() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    running.run(set(SIZE, json!(48)));
    running.run(set(HIDE, json!(true)));
    running.app.settle();
    assert_eq!((folder.has(SIZE), folder.has(HIDE)), (Some(json!(48)), Some(json!(true))));
}

#[test]
fn a_change_right_before_the_window_closes_is_written() {
    let folder = Folder::with("", "");
    let mut store = Store::new(folder.files(), false);
    store.set(HIDE, json!(true), dukui::system::now());
    store.set(SIZE, json!(48), dukui::system::now());
    drop(store);
    assert_eq!((folder.has(SIZE), folder.has(HIDE)), (Some(json!(48)), Some(json!(true))));
}

#[test]
fn what_two_programs_write_is_all_there() {
    let folder = Folder::with(r#"{"taskbar": {"pinned": ["help"]}}"#, "");
    let mut running = Running::on(&folder);
    another_sets(&folder, PINNED, &json!(["help", "terminal"]));
    another_sets(&folder, SIZE, &json!(60));
    // The store still has the list as it was, and adds to what is there.
    let edit = Edit::new(|list| {
        let mut list = list.as_array().cloned().unwrap_or_default();
        list.push(json!("logs"));
        list.into()
    });
    running.run(StoreCommand::Edit(PINNED, edit));
    running.app.settle();
    assert_eq!(folder.has(PINNED), Some(json!(["help", "terminal", "logs"])));
    // And what the other wrote shows once the store has written.
    assert_eq!(running.value(SIZE), 60);
}

#[test]
fn two_keys_of_a_file_are_changed_in_one_write_and_neither_if_one_is_fixed() {
    let edits = || {
        let to = |value: Value| Edit::new(move |_| value.clone());
        StoreCommand::EditAll(vec![(SIZE, to(json!(48))), (HIDE, to(json!(true)))])
    };
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    running.run(edits());
    assert_eq!((running.value(SIZE), running.value(HIDE)), (json!(48), json!(true)));
    running.app.settle();
    assert_eq!((folder.has(SIZE), folder.has(HIDE)), (Some(json!(48)), Some(json!(true))));
    // The whole of it is one change of the file's text.
    let both = vec![(SIZE, Edit::new(|_| json!(40))), (HIDE, Edit::new(|_| json!(false)))];
    let done = Does::Edits(both).done(File::Desktop, None, &Held::default()).unwrap().unwrap();
    let done: Value = serde_json::from_str(&done).unwrap();
    assert_eq!(done["taskbar"], json!({"size": 40, "hide": false}));

    drop(running);
    let folder = Folder::with("", r#"{"fixed": ["taskbar.hide"]}"#);
    let mut running = Running::on(&folder);
    running.run(edits());
    running.app.settle();
    assert_eq!((folder.has(SIZE), folder.has(HIDE)), (None, None));
}

#[test]
fn a_change_made_elsewhere_shows() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    assert_eq!(running.store.get().desktop().taskbar.edge, Edge::Bottom);
    another_sets(&folder, Key::Desktop("taskbar.edge"), &json!("top"));
    another_sets(&folder, SPEED, &json!(-0.5));
    // The files are looked at once they have been quiet for a moment.
    for _ in 0..200 {
        running.run(StoreCommand::Look);
        if running.value(SPEED) == -0.5 {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(running.value(SPEED), -0.5);
    assert_eq!(running.store.get().desktop().taskbar.edge, Edge::Top);
}

#[test]
fn a_reset_takes_the_person_s_keys_out_and_undo_brings_them_back() {
    let system = r#"{"taskbar": {"size": 32}}"#;
    let folder = Folder::with(r#"{"taskbar": {"size": 60, "edge": "top"}}"#, system);
    let mut running = Running::on(&folder);
    running.run(set(SPEED, json!(1.0)));
    running.run(StoreCommand::Reset(vec![(SIZE, None), (HIDE, None), (SPEED, None)]));
    running.app.settle();
    assert_eq!((folder.has(SIZE), folder.has(SPEED)), (None, None));
    assert_eq!(running.value(SIZE), 32, "as the system has it");
    running.run(StoreCommand::Undo);
    running.app.advance(REST);
    assert_eq!((folder.has(SIZE), folder.has(SPEED)), (Some(json!(60)), Some(json!(1.0))));
    assert_eq!(folder.has(HIDE), None, "what the person never had is not set");
    assert!(!running.store.get().was_reset());
}

#[test]
fn a_change_that_cannot_be_written_shows_as_it_is_and_why() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    // A folder where the file is to be: it can be neither read nor replaced.
    let file = folder.files().personal(File::Desktop).to_owned();
    fs::create_dir(&file).unwrap();
    running.run(set(HIDE, json!(true)));
    running.app.settle();
    let store = running.store.clone();
    assert!(!store.get().is_on(HIDE));
    assert!(store.get().trouble().is_some());
    fs::remove_dir(&file).unwrap();
    running.run(StoreCommand::Dismiss);
    running.run(set(HIDE, json!(true)));
    running.app.settle();
    assert!(store.get().trouble().is_none() && store.get().is_on(HIDE));
}
