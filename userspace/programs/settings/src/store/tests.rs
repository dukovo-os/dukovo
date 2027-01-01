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
use crate::checked::KeptPoints;
use crate::last::Last;
use crate::tests::Folder;
use crate::window::{Frame, WindowCommand};

const SIZE: Key = Key::Desktop("taskbar.size");
const HIDE: Key = Key::Desktop("taskbar.hide");
const SPEED: Key = Key::Windows("pointer.speed");
const PINNED: Key = Key::Desktop("taskbar.pinned");

/// What a row sends that sets `key` to `value`.
pub(crate) fn set(key: Key, value: Value) -> StoreCommand {
    let label = Text::verbatim("Its row");
    StoreCommand::Set(Changes { key, label, dimmed: None, value, percent: false, mirror: None })
}

/// The window with a store on the files of `folder`.
pub(crate) struct Running {
    pub(crate) app: TestApp,
    pub(crate) store: Shared<Store>,
}

impl Running {
    pub(crate) fn on(folder: &Folder) -> Running {
        let made: Rc<OnceCell<Shared<Store>>> = Rc::default();
        let (keeps, files) = (Rc::clone(&made), folder.files());
        // A model that is made as a window opens is one that runs.
        let app =
            App::new("org.dukovo.settings.test").model(KeptPoints::default()).window(move || {
                let store = Shared::new(Store::new(files.clone(), false));
                let store = keeps.get_or_init(|| store).clone();
                Frame::window(store, Shared::new(Last::default()))
            });
        let mut app = TestApp::new(app);
        app.settle();
        let store = made.get().unwrap().clone();
        Running { app, store }
    }

    pub(crate) fn run(&mut self, command: StoreCommand) {
        self.app.run(WindowCommand::Store(command));
    }

    /// Has the store take what the files hold, as after a client's change.
    pub(crate) fn reads_again(&mut self) {
        let (stamp, read) = (self.store.get().stamp(), OnDisk::of(self.store.get().at()));
        self.run(StoreCommand::Heard(stamp, Box::new(read)));
    }

    fn value(&self, key: Key) -> Value {
        self.store.get().value(key)
    }
}

/// Has another program set `key` in the person's file.
pub(crate) fn another_sets(folder: &Folder, key: Key, value: &Value) {
    let (group, name) = key.path();
    let file = folder.files().personal(key.file()).to_owned();
    change(&file, |text| with(text, group.as_slice(), name, value).map(Some)).unwrap();
}

/// A client that hears that its change was made asks for it at once.
#[test]
fn what_was_written_for_a_client_is_there_before_the_files_are_read_again() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    another_sets(&folder, SIZE, &json!(48));
    running.reads_again();
    assert_eq!(running.value(SIZE), json!(48));
}

/// The person, or the desktop, may change the file again while a client's
/// change is on its way: what the store read of that is newer.
#[test]
fn what_was_read_for_a_client_does_not_stay_where_the_files_changed_since() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    another_sets(&folder, SIZE, &json!(48));
    let (stamp, read) = (running.store.get().stamp(), OnDisk::of(running.store.get().at()));
    another_sets(&folder, SIZE, &json!(56));
    running.reads_again();
    assert_eq!(running.value(SIZE), json!(56));
    running.run(StoreCommand::Heard(stamp, Box::new(read)));
    running.app.settle();
    assert_eq!(running.value(SIZE), json!(56));
}

#[test]
fn a_change_is_written_to_the_file_of_its_key_and_leaves_the_rest() {
    let folder = Folder::with(r#"{"taskbar": {"edge": "left", "later": 1}}"#, "");
    let mut running = Running::on(&folder);
    running.run(set(HIDE, json!(true)));
    running.run(set(SPEED, json!(0.5)));
    running.app.advance(PACE);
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
fn a_slider_writes_its_first_number_at_once_and_its_last_after_it() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    running.run(set(SIZE, json!(42)));
    running.app.settle();
    assert_eq!(folder.has(SIZE), Some(json!(42)), "the first is not held back");
    for size in [44, 46, 48] {
        running.run(set(SIZE, json!(size)));
        running.app.advance(PACE / 8);
        assert_eq!(running.value(SIZE), size, "it shows at once");
        assert_eq!(folder.has(SIZE), Some(json!(42)), "one write in each PACE");
    }
    running.app.advance(PACE);
    assert_eq!(folder.has(SIZE), Some(json!(48)));
}

#[test]
fn a_slider_that_keeps_moving_is_written_once_in_each_pace() {
    let folder = Folder::with("", "");
    let mut store = Store::new(folder.files(), false);
    let start = dukui::system::now();
    let mut writes = 0;
    for (step, size) in (0_u32..).zip((28..=68).step_by(2)) {
        let now = start.plus(PACE / 4 * step);
        store.turn_came(now);
        store.set(SIZE, json!(size), now);
        writes += store.waiting.drain(..).count();
    }
    // Twenty-one numbers over five paces.
    assert_eq!(writes, 6);
}

#[test]
fn a_slow_disk_has_one_write_wait_and_it_takes_the_newest_number() {
    let folder = Folder::with("", "");
    let mut store = Store::new(folder.files(), false);
    // A write that does not end.
    store.writing = true;
    let start = dukui::system::now();
    for (step, size) in (0_u32..).zip([42, 44, 46, 48]) {
        store.set(SIZE, json!(size), start.plus(PACE * step));
    }
    assert_eq!(store.waiting.len(), 1);
    drop(store);
    assert_eq!(folder.has(SIZE), Some(json!(48)));
}

#[test]
fn another_change_ends_a_number_s_wait_and_is_written_after_it() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    running.run(set(SIZE, json!(46)));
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
    running.app.advance(PACE);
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

#[test]
fn a_change_after_a_reset_leaves_nothing_to_undo() {
    for change_it in [set(SIZE, json!(56)), StoreCommand::Edit(PINNED, Edit::new(|list| list))] {
        let folder = Folder::with(r#"{"taskbar": {"size": 60}}"#, "");
        let mut running = Running::on(&folder);
        running.run(StoreCommand::Reset(vec![(SIZE, None)]));
        running.app.settle();
        assert!(running.store.get().was_reset());
        running.run(change_it);
        running.app.settle();
        assert!(!running.store.get().was_reset());
        let after = folder.has(SIZE);
        running.run(StoreCommand::Undo);
        running.app.settle();
        assert_eq!(folder.has(SIZE), after);
    }
}

#[test]
fn a_reset_that_cannot_be_written_is_not_said_to_be_one() {
    for text in ["{ no settings", ""] {
        let folder = Folder::with(text, "");
        let mut running = Running::on(&folder);
        if text.is_empty() {
            // A folder where the file is to be: only the write fails.
            fs::create_dir(folder.files().personal(File::Desktop)).unwrap();
        }
        running.run(StoreCommand::Reset(vec![(SIZE, None)]));
        running.app.settle();
        let store = running.store.get();
        assert!(store.trouble().is_some());
        assert!(!store.was_reset());
        assert_eq!(store.put_backs(), 0);
    }
}

#[test]
fn what_shows_after_a_write_is_what_the_thread_that_wrote_read() {
    let folder = Folder::with("", "");
    let mut store = Store::new(folder.files(), false);
    another_sets(&folder, SIZE, &json!(60));
    let read = OnDisk::of(&folder.files());
    another_sets(&folder, SIZE, &json!(62));
    store.writing = true;
    store.wrote(File::Desktop, Ok(None), read, dukui::system::now());
    assert_eq!(store.value(SIZE), 60);
}

#[test]
fn a_reading_that_is_older_than_a_change_is_read_again() {
    let folder = Folder::with("", "");
    let mut store = Store::new(folder.files(), false);
    let (stamp, read) = (store.stamp, OnDisk::of(&folder.files()));
    store.set(HIDE, json!(true), dukui::system::now());
    store.waiting.clear();
    store.read(stamp, read, dukui::system::now());
    assert!(store.is_on(HIDE) && store.stale);
}

#[test]
fn the_launchers_are_read_with_the_other_files_and_not_as_the_window_draws() {
    let folder = Folder::with("", "");
    let system = folder.files().launchers.1;
    fs::create_dir_all(&system).unwrap();
    let launcher = system.join("terminal.toml");
    let text = "id = \"terminal\"\nname = \"Terminal\"\nsummary = \"It\"\n\
                program = \"/system/commands/terminal\"\nicon = \"icons/terminal.svg\"\n";
    fs::write(&launcher, text).unwrap();
    let store = Store::new(folder.files(), false);
    fs::remove_file(launcher).unwrap();
    // The folder is not read again for this.
    assert_eq!(store.apps().iter().map(|app| &app.id[..]).collect::<Vec<_>>(), ["terminal"]);
    assert!(store.has_app("terminal"));
}
