// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reader told of a desktop as the window server tells it, with
//! what it asks for kept in a list.

use std::fs::File;
use std::io::Write;
use std::time::{Duration, Instant};

use display::loan::reader::Screen;
use radix_abi::input::{
    KEY_A, KEY_C, KEY_COMPOSE, KEY_DOWN, KEY_E, KEY_ENTER, KEY_EQUAL, KEY_F, KEY_H, KEY_L, KEY_M,
    KEY_MINUS, KEY_N, KEY_PAGEUP, KEY_RIGHT, KEY_T, KEY_TAB, KEY_UP,
};
use reading::tree::Tree;
use reading::{SETTLE, Typed, Voice};
use window_protocols::accessibility::{Action, PIECES_MOST, UPDATE_MOST};
use window_protocols::reader::Kind;

use crate::desk::{Desk, PENDING_MOST};
use crate::update_in;
use crate::wire::Out;

/// One thing the reader asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Did {
    Say(String),
    Now(String),
    Stop,
    Faster,
    Slower,
    Read(u32, u32),
    /// The rows of a text screen, and its cursor's column and row.
    Show(Vec<String>, (u32, u32)),
    Act(u32, u32, Action),
    /// An action with its argument, asked of a program of version 2.
    ActOn(u32, u32, Action, String),
    Mark(u32, Option<[i32; 4]>),
}

fn say(words: &str) -> Did {
    Did::Say(words.to_owned())
}

fn now(words: &str) -> Did {
    Did::Now(words.to_owned())
}

/// What the reader asked for, in its order.
#[derive(Debug, Default)]
struct Asks(Vec<Did>);

impl Voice for Asks {
    fn say(&mut self, text: &str) {
        self.0.push(say(text));
    }

    fn now(&mut self, text: &str) {
        self.0.push(now(text));
    }

    fn stop(&mut self) {
        self.0.push(Did::Stop);
    }

    fn faster(&mut self) {
        self.0.push(Did::Faster);
    }

    fn slower(&mut self) {
        self.0.push(Did::Slower);
    }
}

impl Out for Asks {
    fn read(&mut self, window: u32, serial: u32) {
        self.0.push(Did::Read(window, serial));
    }

    fn show(&mut self, screen: &Screen) {
        self.0.push(Did::Show(screen.rows.clone(), (screen.shape.x, screen.shape.y)));
    }

    fn act(&mut self, window: u32, node: u32, action: Action) {
        self.0.push(Did::Act(window, node, action));
    }

    fn act_on(&mut self, window: u32, node: u32, action: Action, argument: &str) {
        self.0.push(Did::ActOn(window, node, action, argument.to_owned()));
    }

    fn mark(&mut self, window: u32, at: Option<[i32; 4]>) {
        self.0.push(Did::Mark(window, at));
    }
}

/// A desktop, as the reader is told of it.
struct World {
    desk: Desk,
    asks: Asks,
    now: Instant,
    serial: u32,
}

impl World {
    /// A desktop that is in front, with no window.
    fn new() -> World {
        let mut world =
            World { desk: Desk::default(), asks: Asks::default(), now: Instant::now(), serial: 0 };
        world.desk.front(true);
        world.desk.keyboard(0);
        world.settle();
        world.asks.0.clear();
        world
    }

    /// As [`World::new`], with the window 1 of the person's own, titled
    /// `title`, which has the keyboard and was named.
    fn with_window(title: &str) -> World {
        let mut world = World::new();
        world.window(1, title, Kind::Own);
        world.desk.keyboard(1);
        world.settle();
        world.asks.0.clear();
        world
    }

    fn window(&mut self, id: u32, title: &str, kind: Kind) {
        self.desk.window(id, title.to_owned(), "org.example.editor".to_owned(), kind);
    }

    /// The window server said everything it had.
    fn settle(&mut self) {
        self.desk.settle(self.now, &mut self.asks);
    }

    /// The update `json` of the tree of `window` comes.
    fn update(&mut self, window: u32, json: &str) {
        self.serial += 1;
        self.desk.tree_update(window, self.serial, Some(json.as_bytes()), self.now, &mut self.asks);
        self.settle();
    }

    /// The program of `window` says it describes it in `version`.
    fn speaks(&mut self, window: u32, version: u32) {
        self.desk.speaks(window, version);
    }

    /// The window server passes a piece of the next update of `window`.
    fn part(&mut self, window: u32, piece: &[u8]) {
        self.desk.tree_part(window, Some(piece));
    }

    /// A key is pressed with the reader key and Shift held.
    fn shift_key(&mut self, code: u16) {
        self.desk.key(code, true, &mut self.asks);
        self.settle();
    }

    /// What the reader asked of the windows' programs since this was
    /// last asked, leaving what else it asked.
    fn acts(&mut self) -> Vec<Did> {
        let acts = |did: &Did| matches!(did, Did::Act(..) | Did::ActOn(..));
        let (acts, rest) = self.asks.0.drain(..).partition(acts);
        self.asks.0 = rest;
        acts
    }

    /// `long` passes with nothing from the window server.
    fn pass(&mut self, long: Duration) {
        self.now += long;
        if self.desk.due().is_some_and(|due| due <= self.now) {
            self.settle();
        }
    }

    /// A key is pressed with the reader key held.
    fn key(&mut self, code: u16) {
        self.desk.key(code, false, &mut self.asks);
        self.settle();
    }

    /// A key goes to the program that has the keyboard.
    fn typed(&mut self, typed: Typed) {
        self.desk.typed(typed, self.now, &mut self.asks);
        self.settle();
    }

    /// Everything the reader asked for since this was last asked.
    fn asked(&mut self) -> Vec<Did> {
        std::mem::take(&mut self.asks.0)
    }

    /// What the reader had said and stopped since this was last asked:
    /// what it asked for, but for what it read, showed and marked.
    fn said(&mut self) -> Vec<Did> {
        let speech = |did: &Did| {
            !matches!(
                did,
                Did::Read(..) | Did::Show(..) | Did::Mark(..) | Did::Act(..) | Did::ActOn(..)
            )
        };
        self.asked().into_iter().filter(speech).collect()
    }
}

/// A window with a button, which has the keyboard, and a check box.
const DIALOG: &str = r#"{"root":1,"focus":2,"nodes":[
    {"id":1,"role":"window","name":"Save","children":[2,3]},
    {"id":2,"role":"button","name":"OK","at":[20,60,80,24]},
    {"id":3,"role":"check","name":"Keep a copy","at":[20,20,160,24]}]}"#;

/// A terminal that shows a shell's prompt after a listing.
const SHELL: &str = r#"{"root":1,"focus":2,"nodes":[
    {"id":1,"role":"window","children":[2]},
    {"id":2,"role":"terminal","name":"sh","lines":["$ ls","notes.txt","$ "],
     "caret":[2,2],"at":[0,30,640,400]}]}"#;

#[test]
fn a_window_that_comes_to_have_the_keyboard_is_named_and_then_what_has_it_there() {
    let mut world = World::new();
    world.window(1, "Save", Kind::Own);
    world.desk.keyboard(1);
    world.settle();
    // Nothing is known of what it holds yet.
    assert_eq!(world.said(), [now("Save, editor, window")]);
    world.update(1, DIALOG);
    assert_eq!(world.asked()[..2], [Did::Read(1, 1), say("OK, button")]);
    // A window whose tree is there when it comes is said with it.
    world.window(2, "editor: notes.txt", Kind::Elevated);
    world.update(2, DIALOG);
    assert_eq!(world.said(), []);
    world.desk.keyboard(2);
    world.settle();
    let named = "editor: notes.txt, window, Administrator";
    assert_eq!(world.said(), [now(named), say("OK, button")]);
    // With no window left, the desktop is.
    world.desk.gone(2);
    world.desk.gone(1);
    world.desk.keyboard(0);
    world.settle();
    assert_eq!(world.said(), [now("Desktop")]);
}

#[test]
fn what_was_done_is_heard_before_the_window_that_gets_the_keyboard_by_it() {
    let mut world = World::with_window("Notes");
    world.window(2, "Letter", Kind::Own);
    world.update(0, r#"{"say":[{"text":"Picture taken"}]}"#);
    world.desk.keyboard(2);
    world.settle();
    assert_eq!(world.said(), [say("Picture taken"), say("Letter, editor, window")]);
    // A window that comes later is named at once, as ever.
    world.update(0, r#"{"say":[{"text":"Picture taken"}]}"#);
    world.said();
    world.now += Duration::from_secs(3);
    world.desk.keyboard(1);
    world.settle();
    assert_eq!(world.said(), [now("Notes, editor, window")]);
}

#[test]
fn a_program_s_name_is_not_said_after_a_title_that_has_its_letters() {
    let mut world = World::new();
    let named = |world: &mut World, id: u32, title: &str, program: &str| {
        world.desk.window(id, title.to_owned(), program.to_owned(), Kind::Own);
        world.desk.keyboard(id);
        world.settle();
        world.said()
    };
    // The title is the name with a blank where the name has a hyphen.
    let check = named(&mut world, 1, "Screen check", "org.dukovo.screen-check");
    assert_eq!(check, [now("Screen check, window")]);
    // A title without the name's letters is followed by the name.
    let notes = named(&mut world, 2, "Notes", "org.example.text-editor");
    assert_eq!(notes, [now("Notes, text-editor, window")]);
    // A name of no letters is not said.
    assert_eq!(named(&mut world, 3, "Notes", "org.example.--"), [now("Notes, window")]);
}

#[test]
fn a_thing_the_keyboard_comes_to_is_said_and_one_that_changes_says_what_changed() {
    let mut world = World::with_window("Save");
    world.update(1, DIALOG);
    world.asked();
    world.typed(Typed::Other);
    world.update(1, r#"{"focus":3}"#);
    assert_eq!(world.said(), [Did::Stop, say("Keep a copy, check box, not checked")]);
    // It is checked: what it is now, after what was being said.
    world.update(
        1,
        r#"{"nodes":[{"id":3,"role":"check","name":"Keep a copy","states":["checked"]}]}"#,
    );
    assert_eq!(world.said(), [say("Keep a copy, check box, checked")]);
    // Given anew as it was, it says nothing.
    world.update(
        1,
        r#"{"nodes":[{"id":3,"role":"check","name":"Keep a copy","states":["checked"]}]}"#,
    );
    assert_eq!(world.said(), []);
    // A thing the keyboard is not on changes silently.
    world.update(1, r#"{"nodes":[{"id":2,"role":"button","name":"Save"}]}"#);
    assert_eq!(world.said(), []);
}

#[test]
fn what_a_field_holds_is_not_said_as_it_is_typed_but_a_slider_s_is() {
    let mut world = World::with_window("Find");
    world.update(
        1,
        r#"{"root":1,"focus":2,"nodes":[
            {"id":1,"role":"window","children":[2,3]},
            {"id":2,"role":"field","name":"Find"},
            {"id":3,"role":"slider","name":"Volume","value":"40 percent"}]}"#,
    );
    assert_eq!(world.said(), [say("Find, edit")]);
    world.typed(Typed::Other);
    world.update(1, r#"{"nodes":[{"id":2,"role":"field","name":"Find","value":"n"}]}"#);
    assert_eq!(world.said(), [Did::Stop]);
    world.update(1, r#"{"focus":3}"#);
    assert_eq!(world.said(), [say("Volume, slider, 40 percent")]);
    world.update(1, r#"{"nodes":[{"id":3,"role":"slider","name":"Volume","value":"50 percent"}]}"#);
    assert_eq!(world.said(), [say("50 percent")]);
}

#[test]
fn what_a_protected_thing_holds_is_never_said_or_shown() {
    let mut world = World::with_window("Unlock");
    world.update(
        1,
        r#"{"root":1,"focus":2,"nodes":[
            {"id":1,"role":"window","children":[2]},
            {"id":2,"role":"field","name":"Passphrase","states":["protected"],
             "value":"hunter2","lines":["hunter2"]}]}"#,
    );
    world.typed(Typed::Character);
    world.update(
        1,
        r#"{"nodes":[{"id":2,"role":"field","name":"Passphrase","states":["protected"],
            "value":"hunter23","lines":["hunter23"],"wrote":"3"}]}"#,
    );
    world.pass(SETTLE * 2);
    for code in [KEY_L, KEY_A, KEY_UP, KEY_RIGHT, KEY_F] {
        world.key(code);
    }
    let asked = format!("{:?}", world.asked());
    assert!(asked.contains("Passphrase, edit, protected"), "{asked}");
    assert!(!asked.contains("hunter"), "{asked}");
}

#[test]
fn a_terminal_is_read_by_the_consoles_rules() {
    let mut world = World::with_window("Terminal");
    world.update(1, SHELL);
    // The thing, and the line its cursor is on.
    assert_eq!(world.said(), [say("sh, terminal"), say("$")]);
    // A command's output: each line as it ends, the rest once quiet.
    world.typed(Typed::Other);
    world.update(
        1,
        r#"{"nodes":[{"id":2,"role":"terminal","name":"sh",
            "lines":["$ ls","notes.txt","$ echo hi","hi","$ "],"caret":[4,2],
            "wrote":"echo hi\nhi\n$ "}]}"#,
    );
    assert_eq!(world.said(), [Did::Stop, say("echo hi"), say("hi")]);
    world.pass(SETTLE);
    assert_eq!(world.said(), [say("$")]);
    // A key the shell answers by moving its cursor alone: the line it
    // moved onto.
    world.typed(Typed::Line);
    world.update(
        1,
        r#"{"nodes":[{"id":2,"role":"terminal","name":"sh",
            "lines":["$ ls","notes.txt","$ echo hi","hi","$ echo hi"],"caret":[4,9]}]}"#,
    );
    world.pass(SETTLE);
    assert_eq!(world.said(), [Did::Stop, now("$ echo hi")]);
    // The review keys walk its rows.
    world.key(KEY_UP);
    world.key(KEY_UP);
    assert_eq!(world.said(), [now("hi"), now("$ echo hi")]);
    world.key(KEY_PAGEUP);
    assert_eq!(world.said(), [Did::Faster]);
}

#[test]
fn a_program_that_names_what_has_its_focus_is_heard_by_the_name() {
    let mut world = World::with_window("Terminal");
    world.update(
        1,
        r#"{"root":1,"focus":2,"nodes":[
            {"id":1,"role":"window","children":[2]},
            {"id":2,"role":"terminal","name":"setup","states":["names-itself"],
             "lines":["Language","> English"],"caret":[1,2]}]}"#,
    );
    world.asked();
    world.typed(Typed::Line);
    world.update(
        1,
        r#"{"say":[{"text":"Deutsch, 2 of 9","now":true}],
            "nodes":[{"id":2,"role":"terminal","name":"setup","states":["names-itself"],
             "lines":["Language","> Deutsch"],"caret":[1,2]}]}"#,
    );
    world.pass(SETTLE * 2);
    // Its drawing is not read, and no line its cursor moved onto.
    assert_eq!(world.said(), [Did::Stop, now("Deutsch, 2 of 9")]);
}

#[test]
fn the_desktop_s_own_things_are_read_as_a_window_s_are() {
    let mut world = World::with_window("Notes");
    // Alt+Tab: the list has the keys.
    world.desk.keyboard(0);
    world.update(
        0,
        r#"{"root":1,"focus":1001,"nodes":[
            {"id":1,"role":"pane","name":"Desktop","children":[2]},
            {"id":2,"role":"list","name":"Windows","children":[1000,1001]},
            {"id":1000,"role":"item","name":"Terminal","at":[278,354,468,30]},
            {"id":1001,"role":"item","name":"Notes","states":["minimized"]}]}"#,
    );
    assert_eq!(world.said(), [now("Notes, 2 of 2, minimized")]);
    // The next row, over what is being said: no key of a program's
    // stopped the speech.
    world.update(0, r#"{"focus":1000}"#);
    assert_eq!(
        world.asked(),
        [
            Did::Read(0, 2),
            now("Terminal, 1 of 2"),
            Did::Show(
                vec![
                    "Windows, list".into(),
                    "Terminal, 1 of 2".into(),
                    "Notes, 2 of 2, minimized".into()
                ],
                (0, 1)
            ),
            Did::Mark(0, Some([278, 354, 468, 30])),
        ]
    );
    // The list is gone, and the window chosen is named.
    world.desk.keyboard(1);
    world.update(0, r#"{"focus":0,"nodes":[{"id":1,"role":"pane","name":"Desktop"}]}"#);
    assert_eq!(world.said(), [now("Notes, editor, window")]);
    // What a key did to the window, and a notice, after what is said.
    world.update(0, r#"{"say":[{"text":"maximized"}]}"#);
    assert_eq!(world.said(), [say("maximized")]);
}

#[test]
fn a_window_without_the_keyboard_is_kept_up_to_date_and_says_nothing() {
    let mut world = World::with_window("Notes");
    world.window(2, "Save", Kind::Own);
    world.update(2, DIALOG);
    world.update(2, r#"{"focus":3,"say":[{"text":"Saved"}]}"#);
    // Each update is answered all the same.
    assert_eq!(world.asked(), [Did::Read(2, 1), Did::Read(2, 2)]);
    world.desk.keyboard(2);
    world.settle();
    assert_eq!(
        world.said(),
        [now("Save, editor, window"), say("Keep a copy, check box, not checked")]
    );
}

#[test]
fn an_update_that_is_none_or_of_no_window_is_answered_and_changes_nothing() {
    let mut world = World::with_window("Save");
    world.update(1, DIALOG);
    world.asked();
    for bytes in ["", "[1, 2]", "{\"root\":", "{\"nodes\":7}"] {
        world.update(1, bytes);
    }
    world.update(9, DIALOG);
    let read = [2, 3, 4, 5].map(|serial| Did::Read(1, serial));
    assert_eq!(world.asked(), [&read[..], &[Did::Read(9, 6)]].concat());
    world.key(KEY_F);
    assert_eq!(world.said(), [now("OK, button")]);
}

#[test]
fn the_reader_s_keys_look_around_the_window() {
    let mut world = World::with_window("Save");
    world.update(1, DIALOG);
    world.asked();
    world.key(KEY_T);
    assert_eq!(world.said(), [now("Save, editor, window")]);
    // Tab steps through the things in the window's order, the window
    // itself left out, and asks for each to be in sight.
    world.key(KEY_TAB);
    assert_eq!(
        world.asked(),
        [
            now("Keep a copy, check box, not checked"),
            Did::Act(1, 3, Action::Show),
            Did::Show(vec!["Keep a copy, check box, not checked".into()], (0, 0)),
            Did::Mark(1, Some([20, 20, 160, 24])),
        ]
    );
    world.key(KEY_TAB);
    assert_eq!(world.said(), [now("bottom")]);
    // Enter presses the thing the reader is on, which is not the one
    // with the keyboard.
    world.key(KEY_ENTER);
    assert_eq!(world.asked(), [Did::Act(1, 3, Action::Press)]);
    world.desk.key(KEY_TAB, true, &mut world.asks);
    world.desk.key(KEY_TAB, true, &mut world.asks);
    assert_eq!(world.said(), [now("OK, button"), now("top")]);
    // The review keys read the thing as a page.
    world.key(KEY_TAB);
    world.asked();
    world.key(KEY_L);
    assert_eq!(world.said(), [now("Keep a copy, check box, not checked")]);
    // F goes back to what has the keyboard.
    world.key(KEY_F);
    assert_eq!(world.said(), [now("OK, button")]);
    world.key(KEY_H);
    let Some(Did::Now(keys)) = world.said().pop() else { panic!("the keys were not said") };
    assert!(keys.starts_with("Reader keys, with Caps Lock or Insert held"), "{keys}");
    // A key that is none of the reader's says nothing.
    world.key(KEY_DOWN + 400);
    assert_eq!(world.asked(), []);
}

#[test]
fn a_key_for_the_program_stops_the_speech_and_brings_the_reader_back_to_the_keyboard() {
    let mut world = World::with_window("Save");
    world.update(1, DIALOG);
    world.key(KEY_TAB);
    world.asked();
    world.typed(Typed::Other);
    assert_eq!(
        world.asked(),
        [
            Did::Stop,
            Did::Show(vec!["OK, button".into()], (0, 0)),
            Did::Mark(1, Some([20, 60, 80, 24])),
        ]
    );
    // Ctrl alone stops the speech and moves nothing.
    world.key(KEY_TAB);
    world.asked();
    world.typed(Typed::Stop);
    assert_eq!(world.asked(), [Did::Stop]);
}

#[test]
fn the_notices_that_show_are_said_when_they_come_and_when_asked_for() {
    let mut world = World::with_window("Notes");
    world.key(KEY_N);
    assert_eq!(world.said(), [now("No notifications")]);
    world.update(
        0,
        r#"{"root":1,"focus":0,"say":[{"text":"Notification from backup: Done."}],"nodes":[
            {"id":1,"role":"pane","name":"Desktop","children":[3]},
            {"id":3,"role":"group","name":"Notifications","children":[100,101]},
            {"id":100,"role":"alert","name":"Notification from backup: Done."},
            {"id":101,"role":"alert","name":"Notification from mail: 2 new."}]}"#,
    );
    assert_eq!(world.said(), [say("Notification from backup: Done.")]);
    world.key(KEY_N);
    assert_eq!(
        world.said(),
        [now("Notification from backup: Done."), say("Notification from mail: 2 new.")]
    );
}

#[test]
fn a_braille_display_shows_what_the_reader_is_on_and_is_given_it_once() {
    let mut world = World::new();
    world.window(1, "Terminal", Kind::Own);
    world.desk.keyboard(1);
    world.settle();
    let show = |asked: Vec<Did>| -> Vec<Did> {
        asked.into_iter().filter(|did| matches!(did, Did::Show(..))).collect()
    };
    // A window that says nothing of what it holds is its name.
    assert_eq!(show(world.asked()), [Did::Show(vec!["Terminal, editor, window".into()], (0, 0))]);
    world.update(1, SHELL);
    let rows = vec!["$ ls".to_owned(), "notes.txt".to_owned(), "$ ".to_owned()];
    assert_eq!(show(world.asked()), [Did::Show(rows, (2, 2))]);
    // Nothing of it changed.
    world.update(1, r#"{"say":[{"text":"bell"}]}"#);
    world.key(KEY_T);
    assert_eq!(show(world.asked()), []);
    // The review keys move no cursor of the program's.
    world.key(KEY_UP);
    assert_eq!(show(world.asked()), []);
}

#[test]
fn a_mark_is_around_what_the_reader_is_on_while_the_person_wants_one() {
    let mut world = World::with_window("Save");
    let mark = |asked: Vec<Did>| -> Vec<Did> {
        asked.into_iter().filter(|did| matches!(did, Did::Mark(..))).collect()
    };
    world.update(1, DIALOG);
    assert_eq!(mark(world.asked()), [Did::Mark(1, Some([20, 60, 80, 24]))]);
    world.key(KEY_M);
    assert_eq!(world.asked(), [now("Reading mark off"), Did::Mark(1, None)]);
    world.key(KEY_TAB);
    assert_eq!(mark(world.asked()), []);
    world.key(KEY_M);
    assert_eq!(world.asked(), [now("Reading mark on"), Did::Mark(1, Some([20, 20, 160, 24]))]);
    // A thing whose place its program does not say has no mark.
    world.update(
        1,
        r#"{"focus":4,"nodes":[
        {"id":1,"role":"window","children":[2,3,4]},{"id":4,"role":"button","name":"Cancel"}]}"#,
    );
    assert_eq!(mark(world.asked()), [Did::Mark(1, None)]);
}

#[test]
fn while_a_console_shows_nothing_is_said_and_the_window_is_named_anew_after() {
    let mut world = World::with_window("Save");
    world.update(1, DIALOG);
    world.asked();
    world.desk.front(false);
    world.update(1, r#"{"focus":3,"say":[{"text":"Saved"}]}"#);
    world.typed(Typed::Other);
    world.pass(SETTLE * 2);
    // The update is answered, and the key stops what was being said.
    assert_eq!(world.asked(), [Did::Read(1, 2), Did::Stop]);
    world.desk.front(true);
    world.settle();
    assert_eq!(
        world.said(),
        [now("Save, editor, window"), say("Keep a copy, check box, not checked")]
    );
}

#[test]
fn an_update_that_is_not_there_whole_is_read_as_nothing() {
    let memory = sysapi::memory::MemoryFile::new().and_then(sysapi::memory::MemoryFile::into_fd);
    let mut file = File::from(memory.unwrap());
    file.write_all(b"{\"root\":1}").unwrap();
    assert_eq!(update_in(&file, 10).as_deref(), Some(&b"{\"root\":1}"[..]));
    assert_eq!(update_in(&file, 6).as_deref(), Some(&b"{\"root"[..]));
    // Said to be longer than the file is, and than any may be.
    assert_eq!(update_in(&file, 11), None);
    assert_eq!(update_in(&file, UPDATE_MOST + 1), None);
    // An update of no bytes is there whole.
    assert_eq!(update_in(&file, 0), Some(Vec::new()));
}

#[test]
fn a_file_with_no_length_is_not_waited_on() {
    // A socket nothing is written to: a read of it would wait for as
    // long as its program liked.
    let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let file = File::from(std::os::fd::OwnedFd::from(ours));
    assert_eq!(update_in(&file, 10), None);
}

/// A window of version 2 with a slider that has the keyboard, a tree
/// item that folds and has a menu and three commands, a button, and a
/// list row read as one with a button within it.
const TASKS: &str = r#"{"root":1,"focus":2,"nodes":[
    {"id":1,"role":"window","name":"Tasks","children":[2,3,4,5]},
    {"id":2,"role":"slider","name":"Volume","value":"40",
     "range":{"min":0,"max":100,"step":5,"now":40},"actions":["increment","decrement"]},
    {"id":3,"role":"tree-item","name":"Folders","level":1,"states":["collapsed"],
     "actions":["expand","collapse","show-menu"],
     "commands":[{"id":"task.pin","name":"Pin"},{"id":"task.share","name":"Share"},
                 {"id":"task.delete","name":"Delete"}]},
    {"id":4,"role":"button","name":"Close"},
    {"id":5,"role":"item","name":"Pay rent","states":["read-as-one"],"children":[6,7]},
    {"id":6,"role":"label","name":"Due Friday"},
    {"id":7,"role":"button","name":"Pin"}]}"#;

fn acted(window: u32, node: u32, action: Action, argument: &str) -> Did {
    Did::ActOn(window, node, action, argument.to_owned())
}

#[test]
fn the_pieces_of_an_update_are_read_as_one_with_its_last() {
    let mut world = World::with_window("Save");
    let (first, rest) = DIALOG.as_bytes().split_at(40);
    let (middle, last) = rest.split_at(30);
    world.part(1, first);
    world.part(1, middle);
    // Nothing of the update is said before its last piece, which is
    // answered with the serial of its own event.
    assert_eq!(world.asked(), []);
    world.update(1, std::str::from_utf8(last).unwrap());
    assert_eq!(world.asked()[..2], [Did::Read(1, 1), say("OK, button")]);
    // The pieces were used: the next update stands alone.
    world.update(1, r#"{"focus":3}"#);
    assert_eq!(world.said(), [say("Keep a copy, check box, not checked")]);
}

#[test]
fn the_pieces_of_a_window_that_goes_are_dropped() {
    let mut world = World::with_window("Save");
    world.part(1, &DIALOG.as_bytes()[..40]);
    world.desk.gone(1);
    // A window of the same number that is told of again starts with no
    // pieces, so the rest of the update is no update.
    world.window(1, "Save", Kind::Own);
    world.desk.keyboard(1);
    world.settle();
    world.asked();
    world.update(1, &DIALOG[40..]);
    assert_eq!(world.asked(), [Did::Read(1, 1)]);
    // Nothing of the window's tree is known: the window is all there is.
    world.key(KEY_F);
    assert_eq!(world.said(), [now("Save, editor, window")]);
    // Pieces of a window the reader never heard of are kept nowhere.
    world.part(7, b"{");
    world.window(7, "Late", Kind::Own);
    world.update(7, DIALOG);
    assert_eq!(world.asked(), [Did::Read(7, 2)]);
}

#[test]
fn pieces_past_what_a_program_may_send_are_dropped_with_their_update() {
    let mut world = World::with_window("Save");
    let piece = vec![b' '; UPDATE_MOST as usize];
    for _ in 0..PIECES_MOST {
        world.part(1, &piece);
    }
    // One piece more than the most: the update is dropped, answered
    // all the same.
    world.part(1, &piece);
    world.update(1, DIALOG);
    assert_eq!(world.asked(), [Did::Read(1, 1)]);
    // The next update is read as any is.
    world.update(1, DIALOG);
    assert_eq!(world.asked()[..2], [Did::Read(1, 2), say("OK, button")]);
    // A piece that could not be read whole drops its update too.
    world.desk.tree_part(1, None);
    world.update(1, r#"{"focus":3}"#);
    assert_eq!(world.asked(), [Did::Read(1, 3)]);
    world.update(1, r#"{"focus":3}"#);
    assert_eq!(world.said(), [say("Keep a copy, check box, not checked")]);
}

#[test]
fn an_update_whose_last_piece_could_not_be_read_is_dropped_with_the_pieces_before_it() {
    let mut world = World::with_window("Save");
    // The pieces make an update of their own, which is not applied
    // for the want of its last piece.
    world.part(1, DIALOG.as_bytes());
    world.serial += 1;
    world.desk.tree_update(1, world.serial, None, world.now, &mut world.asks);
    world.settle();
    assert_eq!(world.asked(), [Did::Read(1, 1)]);
    world.key(KEY_F);
    assert_eq!(world.said(), [now("Save, editor, window")]);
    // The next update stands alone.
    world.update(1, DIALOG);
    assert_eq!(world.asked()[..2], [Did::Read(1, 2), say("OK, button")]);
}

#[test]
fn the_pieces_kept_for_all_the_windows_together_are_bounded() {
    let mut world = World::new();
    for id in 1..=5 {
        world.window(id, "Save", Kind::Own);
    }
    // Four windows hold what each may, a little short of it so that
    // their last pieces fit.
    let held = vec![b' '; PENDING_MOST - 1024];
    for id in 1..=4 {
        world.part(id, &held);
    }
    // The fifth window's piece would take them over what they may hold
    // in all: it is dropped with its update, and answered all the same.
    world.part(5, &vec![b' '; 8 * 1024]);
    world.update(5, DIALOG);
    assert_eq!(world.asked(), [Did::Read(5, 1)]);
    assert!(world.desk.tree(5).and_then(Tree::root).is_none());
    // The other four are whole: the first is read.
    world.update(1, DIALOG);
    assert!(world.desk.tree(1).and_then(Tree::root).is_some());
    // What the first held is free again, and the fifth's next update,
    // in pieces, is read.
    world.part(5, &DIALOG.as_bytes()[..40]);
    world.update(5, &DIALOG[40..]);
    assert!(world.desk.tree(5).and_then(Tree::root).is_some());
}

#[test]
fn the_keys_of_version_2_ask_the_thing_the_reader_is_on() {
    let mut world = World::with_window("Tasks");
    world.speaks(1, 2);
    world.update(1, TASKS);
    assert_eq!(world.said(), [say("Volume, slider, 40")]);
    world.key(KEY_EQUAL);
    world.key(KEY_MINUS);
    assert_eq!(
        world.acts(),
        [acted(1, 2, Action::Increment, ""), acted(1, 2, Action::Decrement, "")]
    );
    // A slider neither folds nor has a menu.
    world.key(KEY_E);
    world.key(KEY_COMPOSE);
    world.key(KEY_C);
    assert_eq!(world.acts(), []);
    assert_eq!(world.said(), vec![now("Not available"); 3]);
    // A thing that folds is expanded, and once it shows, folded away.
    world.key(KEY_TAB);
    world.asked();
    world.key(KEY_E);
    world.key(KEY_COMPOSE);
    world.key(KEY_EQUAL);
    assert_eq!(world.acts(), [acted(1, 3, Action::Expand, ""), acted(1, 3, Action::ShowMenu, "")]);
    world.update(
        1,
        r#"{"nodes":[{"id":3,"role":"tree-item","name":"Folders","level":1,
            "states":["expanded"],"actions":["expand","collapse","show-menu"]}]}"#,
    );
    world.asked();
    world.key(KEY_E);
    assert_eq!(world.acts(), [acted(1, 3, Action::Collapse, "")]);
    assert_eq!(world.said(), []);
}

#[test]
fn the_command_keys_choose_a_command_and_enter_runs_it_until_the_reader_moves() {
    let mut world = World::with_window("Tasks");
    world.speaks(1, 2);
    world.update(1, TASKS);
    world.key(KEY_TAB);
    world.asked();
    world.key(KEY_C);
    world.key(KEY_C);
    world.shift_key(KEY_C);
    assert_eq!(
        world.said(),
        [now("Pin, command, 1 of 3"), now("Share, command, 2 of 3"), now("Pin, command, 1 of 3")]
    );
    // Before the first is the last, and after the last the first.
    world.shift_key(KEY_C);
    world.key(KEY_C);
    assert_eq!(world.said(), [now("Delete, command, 3 of 3"), now("Pin, command, 1 of 3")]);
    world.key(KEY_C);
    world.acts();
    world.key(KEY_ENTER);
    assert_eq!(world.acts(), [acted(1, 3, Action::Run, "task.share")]);
    // The reader on another thing, and back: Enter presses.
    world.key(KEY_TAB);
    world.desk.key(KEY_TAB, true, &mut world.asks);
    world.acts();
    world.key(KEY_ENTER);
    assert_eq!(world.acts(), [Did::Act(1, 3, Action::Press)]);
    // A command that its program no longer offers is not run.
    world.key(KEY_C);
    world.update(
        1,
        r#"{"nodes":[{"id":3,"role":"tree-item","name":"Folders","level":1,
            "commands":[{"id":"task.share","name":"Share"}]}]}"#,
    );
    world.acts();
    world.key(KEY_ENTER);
    assert_eq!(world.acts(), [Did::Act(1, 3, Action::Press)]);
    world.key(KEY_C);
    assert_eq!(world.said().last(), Some(&now("Share, command, 1 of 1")));
}

#[test]
fn the_keys_of_version_2_are_not_available_in_a_window_of_version_1() {
    let mut world = World::with_window("Tasks");
    world.update(1, TASKS);
    world.key(KEY_TAB);
    world.asked();
    for code in [KEY_C, KEY_EQUAL, KEY_MINUS, KEY_E, KEY_COMPOSE] {
        world.key(code);
    }
    world.shift_key(KEY_C);
    assert_eq!(world.said(), vec![now("Not available"); 6]);
    assert_eq!(world.acts(), []);
    // A window the reader has no thing in either.
    let mut world = World::with_window("Tasks");
    world.speaks(1, 2);
    world.key(KEY_EQUAL);
    assert_eq!(world.said(), [now("Not available")]);
    // The reader says them, among the keys it has.
    world.key(KEY_H);
    let Some(Did::Now(keys)) = world.said().pop() else { panic!("the keys were not said") };
    for word in ["C and Shift C", "Equal and Minus", "E, expand", "menu key"] {
        assert!(keys.contains(word), "{word} in {keys}");
    }
}

#[test]
fn the_window_s_own_things_take_none_of_the_keys_of_version_2() {
    let mut world = World::with_window("Notes");
    // A window that describes itself in version 2 does not give the
    // window server's own things the keys, which have no version.
    world.speaks(1, 2);
    world.desk.keyboard(0);
    world.update(
        0,
        r#"{"root":1,"focus":2,"nodes":[
            {"id":1,"role":"pane","children":[2]},
            {"id":2,"role":"slider","name":"Volume","actions":["increment"]}]}"#,
    );
    world.asked();
    world.key(KEY_EQUAL);
    assert_eq!(world.said(), [now("Not available")]);
    assert_eq!(world.acts(), []);
}

#[test]
fn a_thing_read_as_one_is_said_whole_and_its_parts_are_not_stepped_through() {
    let mut world = World::with_window("Tasks");
    world.update(1, TASKS);
    world.asked();
    world.key(KEY_TAB);
    world.key(KEY_TAB);
    world.key(KEY_TAB);
    assert_eq!(
        world.said(),
        [
            now("Folders, 1 of 1, level 1, collapsed"),
            now("Close, button"),
            now("Pay rent, 1 of 1, Due Friday, Pin, button")
        ]
    );
    world.key(KEY_TAB);
    assert_eq!(world.said(), [now("bottom")]);
}

#[test]
fn a_value_that_moves_in_its_range_is_said_when_the_thing_has_the_keyboard() {
    let mut world = World::with_window("Tasks");
    world.speaks(1, 2);
    world.update(1, TASKS);
    world.asked();
    // A program that writes no value says it by its range.
    world.update(
        1,
        r#"{"nodes":[{"id":2,"role":"slider","name":"Volume",
            "range":{"min":0,"max":100,"step":5,"now":45},"actions":["increment"]}]}"#,
    );
    assert_eq!(world.said(), [say("45")]);
}

#[test]
fn a_window_without_a_title_is_called_by_its_tree_which_is_waited_for() {
    let mut world = World::new();
    let panel = |world: &mut World, id: u32| {
        world.desk.window(id, String::new(), String::new(), Kind::Own);
        world.desk.keyboard(id);
        world.settle();
    };
    panel(&mut world, 1);
    assert_eq!(world.said(), [], "its tree is still to come");
    world.update(1, DIALOG);
    assert_eq!(world.said(), [now("Save, window"), say("OK, button")]);
    // One that never sends a tree is said as well.
    panel(&mut world, 2);
    world.pass(Duration::from_millis(400));
    assert_eq!(world.said(), []);
    world.pass(Duration::from_millis(200));
    assert_eq!(world.said(), [now("Window, window")]);
    // Its tree comes late, and the window is not named again.
    world.pass(Duration::from_secs(1));
    assert_eq!(world.said(), []);
}
