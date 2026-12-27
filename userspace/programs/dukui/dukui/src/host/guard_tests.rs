// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person presses and types right after a client's command changed
//! the window: it never lands on what the client put under their hand, and
//! everything else of theirs goes on.

use std::time::Duration;

use dukui_platform::{
    Button, Event, Headless, Key, KeyEvent, Modifiers, Named, PointerEvent, PointerKind, WindowId,
};
use serde_json::json;

use super::dock::SLOT;
use super::service_tests::{MS, app, call, clock, connect, open, pass, settle};
use super::{AppHost, held_commands};
use crate::actions::link::Far;
use crate::layout::Point;
use crate::window::Window;
use crate::window_tree::access::AccessNode;
use crate::{Commands, Component, Cx, Element, IntoElement as _, Origin, Text, button, col};

/// A window of memos, with one that is open.
struct Tray {
    memos: Vec<u32>,
    open: u32,
    deleted: Vec<u32>,
}

#[derive(Commands)]
#[commands(component = Tray, prefix = "tray")]
enum TrayCommand {
    /// Opens a memo.
    #[command(view)]
    Open { memo: u32 },
    /// Opens the first memo.
    #[command(view, shortcut = "Ctrl+Shift+J")]
    OpenFirst,
    /// Deletes a memo.
    Delete { memo: u32 },
    /// Deletes the memo that is open.
    #[command(shortcut = "Ctrl+Shift+K")]
    DeleteOpen,
    /// Takes the first memo out of the tray.
    File,
    /// Opens a memo once it is read from the disk.
    #[command(view)]
    Read { memo: u32 },
    /// A memo was read.
    #[command(internal)]
    WasRead { memo: u32 },
    /// Files the first memo, and has the app open another.
    FileAndOpen { memo: u32 },
    /// Tells the person of the memo that is open.
    Tell,
    /// Empties the tray, once the person says yes.
    #[command(confirm, shortcut = "Ctrl+Shift+E")]
    Empty,
}

impl Component for Tray {
    type Command = TrayCommand;

    fn view(&self) -> Element<TrayCommand> {
        let rows =
            self.memos.iter().map(|memo| button(TrayCommand::Delete { memo: *memo }).key(*memo));
        col![
            button(TrayCommand::OpenFirst),
            button(TrayCommand::DeleteOpen),
            button(TrayCommand::Delete { memo: self.open }).key("open"),
            crate::wrap(rows).key("rows"),
        ]
        .into_element()
    }

    fn run(&mut self, command: TrayCommand, cx: &mut Cx<Tray>) {
        match command {
            TrayCommand::Open { memo } => self.open = memo,
            TrayCommand::OpenFirst => self.open = self.memos[0],
            TrayCommand::Delete { memo } => self.deleted.push(memo),
            TrayCommand::DeleteOpen => self.deleted.push(self.open),
            TrayCommand::File => drop(self.memos.remove(0)),
            TrayCommand::Read { memo } => {
                cx.spawn(async move { memo }, |memo| TrayCommand::WasRead { memo });
            }
            TrayCommand::WasRead { memo } => self.open = memo,
            TrayCommand::FileAndOpen { memo } => {
                self.memos.remove(0);
                cx.run_apart(TrayCommand::Open { memo });
            }
            TrayCommand::Tell => {
                cx.show_note(Text::data("A memo came.")).command(TrayCommand::DeleteOpen);
            }
            TrayCommand::Empty => self.memos.clear(),
        }
    }
}

/// Longer than a call waits for the person to rest.
pub(super) const REST: u64 = 60_000 * MS;

/// The app with a tray of three memos, the first of them open, and the
/// service.
fn tray() -> (AppHost<Headless>, Far) {
    let mut host = app();
    open(&mut host, Window::new(Tray { memos: vec![1, 2, 3], open: 1, deleted: Vec::new() }));
    let (far, _) = connect(&mut host);
    settle(&mut host);
    pass(REST);
    (host, far)
}

/// A client calls `action`, and the window shows what it did.
pub(super) fn called(
    host: &mut AppHost<Headless>,
    far: &mut Far,
    action: &str,
    with: serde_json::Value,
) {
    let before = clock();
    far.say(&call(before, action, with));
    settle(host);
    assert!(clock() < before + 400 * MS, "the guard is still up");
}

/// A client calls `action`, and the app is turned until `shows` says that
/// the window shows what came of it, which may be long after its answer.
fn called_until(
    host: &mut AppHost<Headless>,
    far: &mut Far,
    (action, with): (&str, serde_json::Value),
    shows: impl Fn(&Tray) -> bool + Copy + 'static,
) {
    far.say(&call(clock(), action, with));
    for _ in 0..10_000 {
        host.turn().unwrap();
        if with_tray(host, shows) {
            return settle(host);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the window does not show what the client did");
}

/// The path of the `nth` control that holds `command`.
fn control(host: &AppHost<Headless>, command: &TrayCommand, nth: usize) -> Vec<usize> {
    let mut held = Vec::new();
    held_commands(host.windows[0].view.as_ref().unwrap(), &mut Vec::new(), &mut held);
    let mut paths = held.into_iter().filter(|(_, act)| act.command.same(command));
    paths.nth(nth).unwrap().0
}

/// The middle of the `nth` control that would delete `memo`.
fn deletes(host: &AppHost<Headless>, memo: u32, nth: usize) -> Point {
    let path = control(host, &TrayCommand::Delete { memo }, nth);
    host.windows[0].tree.place_of(&path).unwrap().center()
}

/// The middle of the button that deletes whichever memo is open.
fn deletes_open(host: &AppHost<Headless>) -> Point {
    let path = control(host, &TrayCommand::DeleteOpen, 0);
    host.windows[0].tree.place_of(&path).unwrap().center()
}

/// The number the reader knows the element at `path` by, among `nodes` and
/// what they hold.
fn number_at(nodes: &[AccessNode], path: &[usize]) -> Option<u32> {
    nodes.iter().find_map(|node| {
        if node.path == path { Some(node.id) } else { number_at(&node.children, path) }
    })
}

/// What reads the window to the person presses the element at `path`.
pub(super) fn read_press(host: &mut AppHost<Headless>, path: &[usize]) {
    let window = host.windows[0].id;
    host.app.platform.push(Event::TreeWanted { window, wanted: true });
    settle(host);
    let nodes = host.windows[0].tree.access_nodes();
    let node = number_at(&nodes, path).expect("the element is read");
    let request = accesskit::ActionRequest {
        action: accesskit::Action::Click,
        target_tree: accesskit::TreeId::ROOT,
        target_node: accesskit::NodeId(node.into()),
        data: None,
    };
    host.app.platform.push(Event::Act { window, request });
    host.turn().unwrap();
}

pub(super) fn click(host: &mut AppHost<Headless>, at: Point) {
    let window = host.windows[0].id;
    point(host, (window, at), PRESS);
    point(host, (window, at), RELEASE);
}

pub(super) const PRESS: PointerKind =
    PointerKind::Button { button: Button::Primary, pressed: true };
pub(super) const RELEASE: PointerKind =
    PointerKind::Button { button: Button::Primary, pressed: false };

/// The pointer does `kind` at a place of the platform's window `window`.
pub(super) fn point(
    host: &mut AppHost<Headless>,
    (window, at): (WindowId, Point),
    kind: PointerKind,
) {
    host.app.platform.push(Event::Pointer(PointerEvent {
        window,
        kind,
        x: at.x,
        y: at.y,
        modifiers: Modifiers::default(),
        time: Duration::from_nanos(clock()),
    }));
    host.turn().unwrap();
}

/// The person presses Ctrl+Shift and the key of `letter`.
fn chord(host: &mut AppHost<Headless>, letter: char, code: u32) {
    let modifiers = Modifiers { control: true, shift: true, ..Modifiers::default() };
    press(host, (Key::Character(letter.to_string()), code), Some(letter), modifiers);
}

/// The person presses `key`, whose number is `code`, alone.
fn key(host: &mut AppHost<Headless>, key: Named, code: u32) {
    press(host, (Key::Named(key), code), None, Modifiers::default());
}

pub(super) fn press(
    host: &mut AppHost<Headless>,
    (key, code): (Key, u32),
    latin: Option<char>,
    modifiers: Modifiers,
) {
    for pressed in [true, false] {
        host.app.platform.push(Event::Key(KeyEvent {
            window: host.windows[0].id,
            key: key.clone(),
            code,
            text: None,
            latin,
            pressed,
            repeat: false,
            modifiers,
            time: Duration::from_nanos(clock()),
        }));
        host.turn().unwrap();
    }
}

fn with_tray<T: 'static>(host: &mut AppHost<Headless>, read: impl FnOnce(&Tray) -> T) -> T {
    let root = host.windows[0].root;
    host.app.runtime.with_component(root, |tray| read(tray.downcast_ref().unwrap())).unwrap()
}

fn deleted(host: &mut AppHost<Headless>) -> Vec<u32> {
    with_tray(host, |tray| tray.deleted.clone())
}

const NONE: [u32; 0] = [];

#[test]
fn a_press_on_a_control_whose_command_a_client_changed_is_dropped_for_half_a_second() {
    let (mut host, mut far) = tray();
    let at = deletes(&host, 1, 0);
    called(&mut host, &mut far, "tray.open", json!({ "memo": 2 }));
    click(&mut host, at);
    assert_eq!(deleted(&mut host), NONE, "the person saw another memo there");
    pass(500 * MS);
    click(&mut host, at);
    assert_eq!(deleted(&mut host), [2]);
}

#[test]
fn a_press_where_another_control_stood_is_dropped_and_one_on_what_stayed_runs() {
    let (mut host, mut far) = tray();
    let (open, first) = (deletes(&host, 1, 0), deletes(&host, 1, 1));
    called(&mut host, &mut far, "tray.file", json!({}));
    assert_eq!(deletes(&host, 2, 0), first, "the second memo moved up");
    click(&mut host, first);
    assert_eq!(deleted(&mut host), NONE);
    click(&mut host, open);
    assert_eq!(deleted(&mut host), [1]);
    pass(500 * MS);
    click(&mut host, first);
    assert_eq!(deleted(&mut host), [1, 2]);
}

#[test]
fn a_press_that_began_before_the_change_is_dropped_as_it_ends() {
    let (mut host, mut far) = tray();
    let at = deletes(&host, 1, 0);
    let there = (host.windows[0].id, at);
    point(&mut host, there, PRESS);
    pass(REST);
    called(&mut host, &mut far, "tray.open", json!({ "memo": 2 }));
    point(&mut host, there, RELEASE);
    assert_eq!(deleted(&mut host), NONE);
}

#[test]
fn a_key_that_acts_on_what_a_client_opened_is_dropped_and_one_that_only_shows_runs() {
    let (mut host, mut far) = tray();
    called(&mut host, &mut far, "tray.open", json!({ "memo": 2 }));
    let _ = crate::log::take();
    chord(&mut host, 'K', 37);
    assert_eq!(deleted(&mut host), NONE);
    let told = crate::log::take();
    let tells = |line: &String| line.contains("under the person's hand. In a test, `app.advance(");
    assert!(told.iter().any(tells), "a test's output says why: {told:?}");
    chord(&mut host, 'J', 36);
    assert_eq!(with_tray(&mut host, |tray| tray.open), 1);
    pass(500 * MS);
    chord(&mut host, 'K', 37);
    assert_eq!(deleted(&mut host), [1]);
}

#[test]
fn what_the_app_itself_changes_holds_no_press_back() {
    let (mut host, _far) = tray();
    let at = deletes(&host, 1, 0);
    let root = crate::ids::Address::Instance(host.windows[0].root);
    host.app.runtime.send(root, Box::new(TrayCommand::Open { memo: 2 }), Origin::App);
    settle(&mut host);
    click(&mut host, at);
    assert_eq!(deleted(&mut host), [2]);
}

#[test]
fn of_many_changes_each_is_guarded_and_none_for_long() {
    let (mut host, mut far) = tray();
    let at = deletes(&host, 1, 0);
    for change in 0..40_u32 {
        called(&mut host, &mut far, "tray.open", json!({ "memo": 2 + change % 2 }));
        pass(10 * MS);
    }
    click(&mut host, at);
    assert_eq!(deleted(&mut host), NONE);
    pass(500 * MS);
    click(&mut host, at);
    assert_eq!(deleted(&mut host), [3]);
}

#[test]
fn what_a_client_opens_after_its_answer_is_guarded_as_what_it_opens_at_once() {
    let (mut host, mut far) = tray();
    let at = deletes(&host, 1, 0);
    let opened = |tray: &Tray| tray.open == 2;
    called_until(&mut host, &mut far, ("tray.read", json!({ "memo": 2 })), opened);
    click(&mut host, at);
    chord(&mut host, 'K', 37);
    assert_eq!(deleted(&mut host), NONE, "a task of the call opened it");
    pass(REST);

    let opened = |tray: &Tray| tray.open == 3;
    called_until(&mut host, &mut far, ("tray.file-and-open", json!({ "memo": 3 })), opened);
    click(&mut host, at);
    assert_eq!(deleted(&mut host), NONE, "a chain the call set going opened it");
    pass(500 * MS);
    click(&mut host, at);
    assert_eq!(deleted(&mut host), [3]);
}

#[test]
fn a_button_that_acts_on_what_is_open_does_nothing_once_a_client_opened_another() {
    let (mut host, mut far) = tray();
    let at = deletes_open(&host);
    called(&mut host, &mut far, "tray.file", json!({}));
    click(&mut host, at);
    assert_eq!(deleted(&mut host), [1], "no other memo was opened");
    pass(REST);

    called(&mut host, &mut far, "tray.open", json!({ "memo": 2 }));
    click(&mut host, at);
    let path = control(&host, &TrayCommand::DeleteOpen, 0);
    read_press(&mut host, &path);
    assert_eq!(deleted(&mut host), [1]);
    let path = control(&host, &TrayCommand::OpenFirst, 0);
    read_press(&mut host, &path);
    assert_eq!(with_tray(&mut host, |tray| tray.open), 2, "the first memo is the second one");
    pass(500 * MS);
    let path = control(&host, &TrayCommand::DeleteOpen, 0);
    read_press(&mut host, &path);
    assert_eq!(deleted(&mut host), [1, 2]);
}

#[test]
fn a_global_shortcut_is_held_back_as_a_key_of_the_window_is() {
    let (mut host, mut far) = tray();
    called(&mut host, &mut far, "tray.open", json!({ "memo": 2 }));
    let to = crate::ids::Address::Instance(host.windows[0].root);
    for deletes in [vec![], vec![2]] {
        let reached = (to, Box::new(TrayCommand::DeleteOpen) as _);
        host.windows[0].shortcut_reached(&mut host.app, reached);
        host.turn().unwrap();
        assert_eq!(deleted(&mut host), deletes);
        pass(500 * MS);
    }
}

#[test]
fn a_press_on_the_bar_that_a_client_put_up_is_dropped() {
    let (mut host, mut far) = tray();
    called(&mut host, &mut far, "tray.tell", json!({}));
    let button = host.windows[0].tree.place_of(&[SLOT, 0, 0]).unwrap().center();
    click(&mut host, button);
    assert_eq!(deleted(&mut host), NONE);
    pass(500 * MS);
    click(&mut host, button);
    assert_eq!(deleted(&mut host), [1], "the bar was still there");
}

#[test]
fn a_yes_to_a_question_waits_while_a_client_opened_another_memo_under_it() {
    let (mut host, mut far) = tray();
    chord(&mut host, 'E', 18);
    settle(&mut host);
    pass(REST);
    called(&mut host, &mut far, "tray.open", json!({ "memo": 2 }));
    let left = |host: &mut AppHost<Headless>| with_tray(host, |tray| tray.memos.len());
    // From Cancel, which has the focus, to the other button.
    key(&mut host, Named::Tab, 15);
    key(&mut host, Named::Enter, 28);
    assert_eq!(left(&mut host), 3);
    pass(500 * MS);
    key(&mut host, Named::Enter, 28);
    assert_eq!(left(&mut host), 0, "the question was still there");
}

/// The app with the tray over a window of another program's, which has just
/// shown and has the keyboard.
fn tray_over_another() -> AppHost<Headless> {
    let mut host = app();
    let tray = Tray { memos: vec![1, 2, 3], open: 1, deleted: Vec::new() };
    open(&mut host, Window::new(tray).over("another"));
    settle(&mut host);
    has_keyboard(&mut host);
    host
}

fn has_keyboard(host: &mut AppHost<Headless>) {
    let window = host.windows[0].id;
    host.app.platform.push(Event::Focus { window, focused: true });
    host.turn().unwrap();
}

#[test]
fn what_was_meant_for_the_program_beneath_runs_nothing_in_a_window_that_came_over_it() {
    let mut host = tray_over_another();
    let at = deletes(&host, 1, 0);
    // A run of them does not get through either.
    for _ in 0..5 {
        pass(400 * MS);
        chord(&mut host, 'K', 37);
        click(&mut host, at);
        assert_eq!(deleted(&mut host), NONE);
    }
    pass(500 * MS);
    chord(&mut host, 'K', 37);
    click(&mut host, at);
    assert_eq!(deleted(&mut host), [1, 1]);
    // It is once: the keyboard that comes back is no reason to wait.
    has_keyboard(&mut host);
    click(&mut host, at);
    chord(&mut host, 'K', 37);
    assert_eq!(deleted(&mut host), [1; 4]);
}

#[test]
fn a_window_that_waited_for_the_person_takes_their_first_press_and_no_key_at_once() {
    let mut host = app();
    let tray = Tray { memos: vec![1, 2, 3], open: 1, deleted: Vec::new() };
    open(&mut host, Window::new(tray).over("another"));
    settle(&mut host);
    pass(REST);
    has_keyboard(&mut host);
    chord(&mut host, 'K', 37);
    assert_eq!(deleted(&mut host), NONE);
    let at = deletes(&host, 1, 0);
    click(&mut host, at);
    assert_eq!(deleted(&mut host), [1]);
    // Who pressed here means this window with the keys too.
    chord(&mut host, 'K', 37);
    assert_eq!(deleted(&mut host), [1, 1]);
}
