// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's screen reader as windowd serves it (ADRs 0880, 0881
//! and 0883): who is offered its protocol, what it is told of the
//! windows and of the keys, how a program's tree reaches it, and what
//! becomes of what it has said, shown and marked.
//!
//! The reader here is the test program, taken in as windowd takes in
//! the reader it started; a program that describes its window is the
//! test program too.

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;

use display::loan::reader::{Named, Speech, Typed as BrailleKey};
use display_pattern::pattern;
use input::abi::{
    KEY_2, KEY_A, KEY_C, KEY_CAPSLOCK, KEY_DOWN, KEY_ENTER, KEY_EQUAL, KEY_ESC, KEY_INSERT, KEY_K,
    KEY_KP0, KEY_KP6, KEY_KPDOT, KEY_KPMINUS, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_M, KEY_MINUS, KEY_N, KEY_NUMLOCK, KEY_RIGHT, KEY_SPACE, KEY_T, KEY_TAB,
    KEY_UP, KEY_Z,
};
use reading::says;
use reading::tree::{Node, Role, State, Tree, Update};
use window_protocols::accessibility::accessible::PARTS_SINCE;
use window_protocols::accessibility::{PIECES_MOST, UPDATE_MOST};
use window_protocols::client::{NotSent, Reader};
use window_protocols::reader::{Kind as Whose, Typed};
use window_test::{Action, Asked, Heard, ReaderTold};

use super::consent::{Actionsd, change};
use super::notices::{notice, notify};
use super::who::app;
use super::{PATIENCE, PERSON, Program, World, middle};
use crate::access::UNREAD_MOST;
use crate::clients::{Kind, Serves, Who};
use crate::settings::{Looks, Settings};
use consent::Asks;
use window_frame::consent::Spot;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// The name the test program's application goes by.
const TEST: &str = "org.dukovo.window-test";

/// The color of the reading mark's line in the built-in theme.
const MARK: [u8; 3] = [0xff, 0xd1, 0x66];

/// One thing the reader was told, with an update read from its file.
#[derive(Debug, PartialEq)]
pub(super) enum Told {
    /// A window's number, its title and its program's name, and whose
    /// it is.
    Window(u32, String, String, Whose),
    Gone(u32),
    Keyboard(u32),
    /// A window's number, the update's serial, and the update.
    Tree(u32, u32, Update),
    /// A window's number, and how long a piece of its next update is.
    Part(u32, usize),
    /// A window's number, and the version its program describes it
    /// in.
    Speaks(u32, u32),
    /// A key's code, and whether Shift is held.
    Key(u16, bool),
    Typed(Typed),
    Front(bool),
}

impl Told {
    /// What `told` is, with the pieces of updates that came before it
    /// in `pieces`, by their windows' numbers: an update that came in
    /// pieces is read whole, as the reader reads it.
    fn of(told: ReaderTold, pieces: &mut HashMap<u32, Vec<u8>>) -> Told {
        match told {
            ReaderTold::Window { id, title, program, kind } => {
                Told::Window(id, title, program, kind)
            }
            ReaderTold::WindowGone(id) => Told::Gone(id),
            ReaderTold::Keyboard(id) => Told::Keyboard(id),
            ReaderTold::Tree { window, file, size, serial } => {
                let mut bytes = pieces.remove(&window).unwrap_or_default();
                let mut last = vec![0; size as usize];
                File::from(file).read_exact_at(&mut last, 0).unwrap();
                bytes.extend(last);
                let update = Update::read(&bytes).expect("what was passed is no update");
                Told::Tree(window, serial, update)
            }
            ReaderTold::TreePart { window, file, size } => {
                let mut bytes = vec![0; size as usize];
                File::from(file).read_exact_at(&mut bytes, 0).unwrap();
                pieces.entry(window).or_default().extend(bytes);
                Told::Part(window, size as usize)
            }
            ReaderTold::Speaks { window, version } => Told::Speaks(window, version),
            ReaderTold::Key { code, shift } => Told::Key(code, shift),
            ReaderTold::Typed(typed) => Told::Typed(typed),
            ReaderTold::Front(front) => Told::Front(front),
        }
    }

    /// The window of the test program with the number `id`, as the
    /// reader is told of one of the person's own.
    fn window(id: u32) -> Told {
        Told::Window(id, "window-test".to_owned(), TEST.to_owned(), Whose::Own)
    }
}

/// What the reader says of the desktop's own things after `told`, which
/// it applies to `tree`: the words of each update, and after them what
/// it says of the thing that has the keys, if one has.
pub(super) fn says_of_own(tree: &mut Tree, told: Vec<Told>) -> Vec<String> {
    let mut said = Vec::new();
    for told in told {
        let Told::Tree(0, _, update) = told else { continue };
        let changed = tree.apply(update);
        said.extend(changed.say.into_iter().map(|say| say.text));
        if changed.focus
            && let Some(focus) = tree.focus()
        {
            said.push(says::of(tree, focus.id));
        }
    }
    said
}

/// An update of a tree of one button, which is named `name` and has the
/// keyboard.
fn button(name: &str) -> Update {
    let window = Node { id: 1, role: Role::Window, children: vec![2], ..Node::default() };
    let button = Node { id: 2, role: Role::Button, name: name.to_owned(), ..Node::default() };
    Update { root: Some(1), focus: Some(2), nodes: vec![window, button], say: Vec::new() }
}

/// `update` as a program writes it.
fn written(update: &Update) -> String {
    String::from_utf8(update.written()).unwrap()
}

impl World {
    /// Starts the screen reader, which binds its object, and waits for
    /// the desktop to have told it everything.
    pub(super) fn reads(&mut self) -> Program {
        let reader = self.reader();
        self.ask(&reader, |client| client.read_desktop().unwrap());
        self.settle();
        reader
    }

    /// What the reader was told since this was last asked, once the
    /// desktop has done what follows from everything it was told.
    pub(super) fn reader_told(&mut self, reader: &Program) -> Vec<Told> {
        self.settle();
        let told = self.ask(reader, |client| client.reader_told().unwrap());
        let mut pieces = HashMap::new();
        told.into_iter().map(|told| Told::of(told, &mut pieces)).collect()
    }

    /// What windowd had `reader` say of itself, or for desktopd, since
    /// the reader was last asked.
    pub(super) fn own_words(&mut self, reader: &Program) -> Vec<String> {
        let of_own = |told| match told {
            Told::Tree(0, _, update) => update.say,
            _ => Vec::new(),
        };
        let say = self.reader_told(reader).into_iter().flat_map(of_own);
        say.map(|say| say.text).collect()
    }

    /// Has the reader ask the desktop with `ask`, and waits until the
    /// desktop has done it.
    pub(super) fn reader_asks(
        &mut self,
        reader: &Program,
        ask: impl FnOnce(&Reader) -> Result<(), NotSent> + Send + 'static,
    ) {
        self.ask(reader, move |client| {
            ask(client.reader().unwrap()).unwrap();
            client.caught_up().unwrap();
        });
        self.settle();
    }

    /// Starts a program of the person's own that shows a window with
    /// the pattern of `seed` and describes it.
    pub(super) fn describing(&mut self, seed: u32) -> Program {
        let program = self.program();
        self.show(&program, SIZE, seed);
        self.ask(&program, |client| client.describe().unwrap());
        program
    }

    /// Whether `program` is told that updates of its tree are wanted.
    pub(super) fn wants_tree(&mut self, program: &Program) -> bool {
        self.settle();
        self.ask(program, |client| client.wants_tree().unwrap())
    }

    /// Has `program` send `update`.
    fn updates(&mut self, program: &Program, update: &Update) {
        let update = written(update);
        self.ask(program, move |client| client.update(&update, None).unwrap());
    }

    /// The keys `program` was told went down, in their order, since a
    /// test last asked what it was told.
    fn keys_down(&mut self, program: &Program) -> Vec<u16> {
        let down = |heard: Heard| match heard {
            Heard::Key { code, pressed: true } => u16::try_from(code).ok(),
            _ => None,
        };
        self.told(program).into_iter().filter_map(down).collect()
    }
}

#[test]
fn the_reader_s_protocol_is_offered_to_the_reader_windowd_started_and_to_no_other_program() {
    let mut world = World::one_screen();
    let reader = world.reader();
    let (offered, global) = world.ask(&reader, |client| (client.offered(), client.reader_global()));
    assert!(offered.iter().any(|name| name == "dukovo_reader_v1"), "{offered:?}");
    let global = global.expect("the reader is not offered its protocol");
    // Whoever another program is, it is not offered the protocol, and
    // one that binds the global by its number all the same is ended.
    for kind in [Kind::Own, Kind::Elevated, app("org.example.notes")] {
        let program = world.program_as(kind.clone());
        let offered = world.ask(&program, |client| client.offered());
        assert!(!offered.iter().any(|name| name == "dukovo_reader_v1"), "{kind:?}");
        let bound = world.ask(&program, move |client| {
            client.read_desktop_unasked(global).and_then(|()| client.caught_up())
        });
        assert!(bound.is_err(), "{kind:?}");
    }
    // None of them was heard as a reader: a program that describes its
    // window is asked for nothing.
    let program = world.describing(7);
    assert!(!world.wants_tree(&program));
}

#[test]
fn a_program_is_asked_for_its_tree_only_while_a_reader_listens() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    assert!(!world.wants_tree(&program));
    // An update it sends all the same is dropped.
    world.updates(&program, &button("Early"));
    let reader = world.reads();
    let desktop = Node { id: 1, role: Role::Pane, name: "Desktop".to_owned(), ..Node::default() };
    // Nothing of the desktop's own has the keys.
    let own = Update { root: Some(1), focus: Some(0), nodes: vec![desktop], say: Vec::new() };
    // The reader hears which version the window is described in
    // before anything of what it holds.
    let speaks = Told::Speaks(1, PARTS_SINCE);
    assert_eq!(
        world.reader_told(&reader),
        [Told::Front(true), Told::window(1), speaks, Told::Keyboard(1), Told::Tree(0, 1, own)]
    );
    assert!(world.wants_tree(&program));
    // What it sends now reaches the reader as it was sent.
    world.updates(&program, &button("OK"));
    assert_eq!(world.reader_told(&reader), [Told::Tree(1, 1, button("OK"))]);
    world.updates(&program, &button("Cancel"));
    assert_eq!(world.reader_told(&reader), [Told::Tree(1, 2, button("Cancel"))]);
    // The reader is done: nothing is wanted any more, and a reader that
    // comes later is told of everything anew.
    world.ask(&reader, |client| client.read_no_more().unwrap());
    assert!(!world.wants_tree(&program));
    world.ask(&reader, |client| client.read_desktop().unwrap());
    assert!(world.wants_tree(&program));
    let told = world.reader_told(&reader);
    let again =
        [Told::Front(true), Told::window(2), Told::Speaks(2, PARTS_SINCE), Told::Keyboard(2)];
    assert_eq!(told[..4], again);
}

#[test]
fn a_window_that_comes_while_the_reader_listens_is_asked_for_its_tree_once_described() {
    let mut world = World::one_screen();
    let reader = world.reads();
    assert_eq!(world.reader_told(&reader)[..2], [Told::Front(true), Told::Keyboard(0)]);
    let program = world.describing(7);
    assert!(world.wants_tree(&program));
    let told = world.reader_told(&reader);
    assert_eq!(told, [Told::window(1), Told::Keyboard(1), Told::Speaks(1, PARTS_SINCE)]);
    // The reader's connection ends, as when the reader fails: the
    // program is told to build nothing.
    drop(reader);
    for _ in 0..500 {
        if !world.wants_tree(&program) {
            return;
        }
    }
    panic!("the program is asked for its tree with no reader there");
}

#[test]
fn a_program_that_outruns_the_reader_is_stopped_until_the_reader_has_read() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let reader = world.reads();
    world.reader_told(&reader);
    let update = written(&button("OK"));
    world.ask(&program, move |client| {
        for _ in 0..UNREAD_MOST {
            client.update(&update, None).unwrap();
        }
    });
    assert!(!world.wants_tree(&program));
    // One more is dropped: the reader was passed as many as may wait.
    world.updates(&program, &button("Late"));
    let serials: Vec<u32> = world
        .reader_told(&reader)
        .into_iter()
        .map(|told| match told {
            Told::Tree(1, serial, update) if update == button("OK") => serial,
            other => panic!("the reader was told {other:?}"),
        })
        .collect();
    assert_eq!(serials, (1..=UNREAD_MOST).collect::<Vec<u32>>());
    // With one unread the program stays stopped; with none it is told
    // to start again.
    world.reader_asks(&reader, |reader| reader.read(1, UNREAD_MOST - 1));
    assert!(!world.wants_tree(&program));
    world.reader_asks(&reader, |reader| reader.read(1, UNREAD_MOST));
    assert!(world.wants_tree(&program));
    world.updates(&program, &button("Again"));
    assert_eq!(world.reader_told(&reader), [Told::Tree(1, UNREAD_MOST + 1, button("Again"))]);
}

#[test]
fn a_program_that_breaks_the_rules_of_describing_is_ended() {
    let mut world = World::one_screen();
    let reader = world.reads();
    // An update said to be larger than any may be.
    let large = world.describing(7);
    let sent = world.ask(&large, |client| {
        client.update("{}", Some(UPDATE_MOST + 1)).and_then(|()| client.caught_up())
    });
    assert!(sent.is_err());
    // A second accessible object for one window.
    let twice = world.describing(8);
    let made = world.ask(&twice, |client| client.describe().and_then(|()| client.caught_up()));
    assert!(made.is_err());
    // The reader hears of their windows going, and nothing else of it.
    let told = world.reader_told(&reader);
    assert!(told.contains(&Told::Gone(1)) && told.contains(&Told::Gone(2)), "{told:?}");
}

#[test]
fn the_reader_is_told_of_the_windows_and_of_which_has_the_keyboard() {
    let mut world = World::one_screen();
    let first = world.program();
    world.show(&first, SIZE, 7);
    let reader = world.reads();
    world.reader_told(&reader);
    // An administrator's window comes, and has the keyboard.
    let root = world.program_as(Kind::Elevated);
    world.show(&root, SIZE, 8);
    let elevated = Told::Window(2, "window-test".to_owned(), TEST.to_owned(), Whose::Elevated);
    assert_eq!(world.reader_told(&reader), [elevated, Told::Keyboard(2)]);
    // A window that changes its title is told of again by its number.
    world.ask(&first, |client| client.title("Notes").unwrap());
    let renamed = Told::Window(1, "Notes".to_owned(), TEST.to_owned(), Whose::Own);
    assert_eq!(world.reader_told(&reader), [renamed]);
    // The window with the keyboard goes, which is said, and the other
    // has it.
    world.ask(&root, window_test::Client::close_window).unwrap();
    let told = world.reader_told(&reader);
    assert_eq!(told[..2], [Told::Gone(2), Told::Keyboard(1)]);
    assert_eq!(says_of_own(&mut Tree::default(), told), ["closed"]);
    // A bundle's window is told of as one, by its bundle's name and
    // with a number that was not used before.
    let notes = world.program_as(app("org.example.notes"));
    world.show(&notes, SIZE, 9);
    let bundle = "org.example.notes".to_owned();
    let bundled = Told::Window(3, "window-test".to_owned(), bundle, Whose::App);
    assert_eq!(world.reader_told(&reader), [bundled, Told::Keyboard(3)]);
}

#[test]
fn a_program_that_describes_its_window_no_more_has_it_told_of_anew() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let reader = world.reads();
    world.updates(&program, &button("OK"));
    world.reader_told(&reader);
    // The reader keeps nothing of what the window held: for it the
    // window is gone, and another came.
    world.ask(&program, |client| client.describe_no_more().unwrap());
    assert_eq!(world.reader_told(&reader), [Told::Gone(1), Told::window(2), Told::Keyboard(2)]);
    // Described again, it is asked for its tree at once.
    world.ask(&program, |client| client.describe().unwrap());
    assert!(world.wants_tree(&program));
    world.updates(&program, &button("OK"));
    let told = world.reader_told(&reader);
    assert_eq!(told, [Told::Speaks(2, PARTS_SINCE), Told::Tree(2, 1, button("OK"))]);
}

#[test]
fn of_a_key_typed_into_a_program_the_reader_hears_what_it_may_have_done_and_no_more() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let reader = world.reads();
    world.reader_told(&reader);
    world.told(&program);
    let typed = [KEY_A, KEY_LEFT, KEY_UP, KEY_LEFTSHIFT, KEY_LEFTCTRL];
    for code in typed {
        world.tap(code);
    }
    // Shift alone is nothing to the reader.
    let heard = [Typed::Other, Typed::Character, Typed::Line, Typed::Stop].map(Told::Typed);
    assert_eq!(world.reader_told(&reader), heard);
    assert_eq!(world.keys_down(&program), typed);
}

#[test]
fn a_key_pressed_with_the_reader_key_held_is_the_reader_s_and_no_program_s() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let reader = world.reads();
    world.reader_told(&reader);
    world.told(&program);
    for reader_key in [KEY_CAPSLOCK, KEY_INSERT] {
        world.key(reader_key, true);
        world.tap(KEY_T);
        // A key windowd has a chord for is the reader's too.
        world.tap(KEY_TAB);
        world.key(reader_key, false);
        assert_eq!(
            world.reader_told(&reader),
            [Told::Key(KEY_T, false), Told::Key(KEY_TAB, false)]
        );
        assert_eq!(world.keys_down(&program), Vec::<u16>::new());
    }
    // Shift pressed with the reader key held is Shift still, for the
    // reader's command and for the program, which is never left
    // holding a key that was let go.
    world.key(KEY_CAPSLOCK, true);
    world.key(KEY_LEFTSHIFT, true);
    world.tap(KEY_UP);
    world.key(KEY_LEFTSHIFT, false);
    world.key(KEY_CAPSLOCK, false);
    assert_eq!(world.reader_told(&reader), [Told::Key(KEY_UP, true)]);
    assert_eq!(world.keys_down(&program), [KEY_LEFTSHIFT]);
    // Once it is let go, a key is the program's again.
    world.tap(KEY_T);
    assert_eq!(world.reader_told(&reader), [Told::Typed(Typed::Other)]);
    assert_eq!(world.keys_down(&program), [KEY_T]);
}

#[test]
fn the_reader_key_pressed_twice_is_itself_for_the_program() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let reader = world.reads();
    world.reader_told(&reader);
    world.told(&program);
    world.tap(KEY_CAPSLOCK);
    assert_eq!(world.keys_down(&program), Vec::<u16>::new());
    world.tap(KEY_CAPSLOCK);
    // It went down and up at once: the keys after it are the program's.
    world.tap(KEY_A);
    let heard = world.told(&program);
    let keys: Vec<(u32, bool)> = heard
        .into_iter()
        .filter_map(|heard| match heard {
            Heard::Key { code, pressed } => Some((code, pressed)),
            _ => None,
        })
        .collect();
    let (caps, a) = (u32::from(KEY_CAPSLOCK), u32::from(KEY_A));
    assert_eq!(keys, [(caps, true), (caps, false), (a, true), (a, false)]);
}

#[test]
fn with_no_reader_the_reader_key_is_a_key_like_any_other() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.told(&program);
    world.key(KEY_INSERT, true);
    world.tap(KEY_T);
    world.key(KEY_INSERT, false);
    assert_eq!(world.keys_down(&program), [KEY_INSERT, KEY_T]);
}

#[test]
fn the_windows_offered_after_a_snap_are_read_as_a_list_named_for_their_zone() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, SIZE, 7);
    world.show(&second, SIZE, 8);
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    world.chord(KEY_LEFTMETA, KEY_LEFT);
    let told = world.reader_told(&reader);
    assert_eq!(says_of_own(&mut own, told), ["left half", "window-test, 1 of 1"]);
    // The list is the desktop's second node, after the desktop.
    let list = own.node(2).map(|list| list.name.as_str());
    assert_eq!(list, Some("Windows for the right half"));
}

#[test]
fn the_list_of_windows_and_the_window_menu_are_read_as_the_desktop_s_own() {
    let mut world = World::one_screen();
    let first = world.program();
    world.show(&first, SIZE, 7);
    world.ask(&first, |client| client.title("Notes").unwrap());
    let second = world.program();
    world.show(&second, SIZE, 8);
    let reader = world.reads();
    let mut own = Tree::default();
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), Vec::<String>::new());
    // Alt+Tab: the list has the keys, on the window used before this
    // one.
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    let told = world.reader_told(&reader);
    assert!(told.contains(&Told::Keyboard(0)), "{told:?}");
    assert_eq!(says_of_own(&mut own, told), ["Notes, 2 of 2"]);
    world.tap(KEY_TAB);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["window-test, 1 of 2"]);
    world.tap(KEY_TAB);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["Notes, 2 of 2"]);
    // Alt let go: the window chosen has the keyboard, and nothing of
    // the desktop's own has the keys.
    world.key(KEY_LEFTALT, false);
    let told = world.reader_told(&reader);
    assert!(told.contains(&Told::Keyboard(1)), "{told:?}");
    assert_eq!(says_of_own(&mut own, told), Vec::<String>::new());
    assert_eq!(own.focus(), None);
    // Alt+Space: its menu.
    world.chord(KEY_LEFTALT, KEY_SPACE);
    let told = world.reader_told(&reader);
    assert!(told.contains(&Told::Keyboard(0)), "{told:?}");
    assert_eq!(says_of_own(&mut own, told), ["Window menu, menu"]);
    // Down chooses the first line that can be chosen: a window that is
    // neither maximized nor minimized has nothing to restore.
    world.tap(KEY_DOWN);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["Move, 2 of 13"]);
    // The menu a line opens is read as one of its own, and so is the way
    // back.
    for _ in 0..5 {
        world.tap(KEY_DOWN);
    }
    says_of_own(&mut own, world.reader_told(&reader));
    world.tap(KEY_RIGHT);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["Desktop 1, 1 of 2, checked"]);
    world.tap(KEY_LEFT);
    assert_eq!(
        says_of_own(&mut own, world.reader_told(&reader)),
        ["Move to desktop, 7 of 13, collapsed"]
    );
    world.tap(KEY_K);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["Keep on top, 8 of 13"]);
}

/// Takes what the reader was told of the desktop's own things into `own`,
/// and returns what it says of them.
fn says(world: &mut World, reader: &Program, own: &mut Tree) -> Vec<String> {
    let told = world.reader_told(reader);
    says_of_own(own, told)
}

#[test]
fn the_zones_of_the_layouts_are_read_each_with_its_layout_and_its_digit() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let reader = world.reads();
    let mut own = Tree::default();
    says(&mut world, &reader, &mut own);
    world.chord(KEY_LEFTMETA, KEY_Z);
    let told = world.reader_told(&reader);
    assert!(told.contains(&Told::Keyboard(0)), "{told:?}");
    assert_eq!(says_of_own(&mut own, told), ["two halves, left, 1 of 11, 1"]);
    assert_eq!(own.node(2).map(|list| list.name.as_str()), Some("Put it in a layout"));
    world.tap(KEY_RIGHT);
    assert_eq!(says(&mut world, &reader, &mut own), ["two halves, right, 2 of 11, 1"]);
    // The digit of a layout, and then that of one of its zones.
    world.tap(KEY_2);
    let left = "two thirds and one third, left, 3 of 11, 1";
    assert_eq!(says(&mut world, &reader, &mut own), [left]);
    world.tap(KEY_ESC);
    assert_eq!(says(&mut world, &reader, &mut own), Vec::<String>::new());
    assert_eq!(own.focus(), None);
}

#[test]
fn the_layouts_beside_a_window_s_menu_are_read_while_the_keys_are_among_them() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let reader = world.reads();
    let mut own = Tree::default();
    says(&mut world, &reader, &mut own);
    world.chord(KEY_LEFTALT, KEY_SPACE);
    for _ in 0..4 {
        world.tap(KEY_DOWN);
    }
    says(&mut world, &reader, &mut own);
    world.tap(KEY_DOWN);
    let line = "Put it in a layout, 6 of 13";
    assert_eq!(says(&mut world, &reader, &mut own), [format!("{line}, collapsed")]);
    world.tap(KEY_RIGHT);
    assert_eq!(says(&mut world, &reader, &mut own), ["two halves, left, 1 of 11, 1"]);
    world.tap(KEY_RIGHT);
    assert_eq!(says(&mut world, &reader, &mut own), ["two halves, right, 2 of 11, 1"]);
    world.tap(KEY_ESC);
    assert_eq!(says(&mut world, &reader, &mut own), [format!("{line}, collapsed")]);
}

#[test]
fn what_a_key_does_to_the_window_with_the_keyboard_is_said() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    world.chord(KEY_LEFTMETA, KEY_UP);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["maximized"]);
    world.chord(KEY_LEFTMETA, KEY_DOWN);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["restored"]);
    world.chord(KEY_LEFTMETA, KEY_LEFT);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["left half"]);
}

#[test]
fn what_the_color_filter_s_key_did_is_said() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    let settings = |text: &str| {
        let look = Looks { still: true, ..Looks::default() };
        let mut settings = Settings { look, ..Settings::default() };
        assert_eq!(
            settings.lay("windowd.json", text, settings_file::desktop::Whose::Person),
            Vec::<String>::new()
        );
        settings
    };
    let mut turn_colors = |world: &mut World| {
        world.key(KEY_LEFTMETA, true);
        world.chord(KEY_LEFTCTRL, KEY_C);
        world.key(KEY_LEFTMETA, false);
        let told = world.reader_told(&reader);
        says_of_own(&mut own, told)
    };
    // With no filter chosen the notice that says so is read.
    let said = turn_colors(&mut world);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("No color filter is chosen"), "{said:?}");
    world.desktop.set(&settings(r#"{"colors": {"filter": "red-green", "on": false}}"#)).unwrap();
    assert_eq!(turn_colors(&mut world), ["Colors for weak green"]);
    assert_eq!(turn_colors(&mut world), ["Color filter off"]);
}

#[test]
fn what_the_magnifier_s_keys_did_is_said() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    let mut super_with = |world: &mut World, ctrl: bool, code: u16| {
        world.key(KEY_LEFTMETA, true);
        if ctrl {
            world.chord(KEY_LEFTCTRL, code);
        } else {
            world.tap(code);
        }
        world.key(KEY_LEFTMETA, false);
        let told = world.reader_told(&reader);
        says_of_own(&mut own, told)
    };
    // Off, the keys that make it smaller or a lens say nothing.
    assert_eq!(super_with(&mut world, false, KEY_MINUS), Vec::<String>::new());
    assert_eq!(super_with(&mut world, true, KEY_M), Vec::<String>::new());
    assert_eq!(super_with(&mut world, false, KEY_EQUAL), ["Magnifier 200 percent"]);
    assert_eq!(super_with(&mut world, false, KEY_EQUAL), ["Magnifier 300 percent"]);
    assert_eq!(super_with(&mut world, true, KEY_M), ["Magnifier lens"]);
    assert_eq!(super_with(&mut world, false, KEY_MINUS), ["Magnifier 200 percent"]);
    assert_eq!(super_with(&mut world, true, KEY_M), ["Magnifier whole screen"]);
    assert_eq!(super_with(&mut world, false, KEY_ESC), ["Magnifier off"]);
    assert_eq!(super_with(&mut world, false, KEY_ESC), Vec::<String>::new());
}

#[test]
fn what_the_scale_s_keys_did_is_said() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    let mut ctrl_alt = |world: &mut World, code: u16| {
        world.key(KEY_LEFTCTRL, true);
        world.chord(KEY_LEFTALT, code);
        world.key(KEY_LEFTCTRL, false);
        world.settle();
        let told = world.reader_told(&reader);
        says_of_own(&mut own, told)
    };
    // At its least the scale is said too: the key was heard.
    assert_eq!(ctrl_alt(&mut world, KEY_MINUS), ["Scale 100 percent"]);
    assert_eq!(ctrl_alt(&mut world, KEY_EQUAL), ["Scale 125 percent"]);
    assert_eq!(ctrl_alt(&mut world, KEY_EQUAL), ["Scale 150 percent"]);
    assert_eq!(ctrl_alt(&mut world, KEY_MINUS), ["Scale 125 percent"]);
}

/// Back through a window with the reader's keys: Shift goes down again and
/// again, and each time with Tab.
#[test]
fn shift_with_a_key_of_the_reader_s_is_not_shift_pressed_alone() {
    let mut world = World::one_screen();
    let reader = world.reads();
    for _ in 0..6 {
        world.key(KEY_CAPSLOCK, true);
        world.chord(KEY_LEFTSHIFT, KEY_TAB);
        world.key(KEY_CAPSLOCK, false);
    }
    world.settle();
    assert_eq!(world.desktop.chose(), []);

    // Held by sticky keys, it is Shift for one command and up after it.
    for _ in 0..5 {
        world.tap(KEY_LEFTSHIFT);
    }
    world.tap(KEY_LEFTSHIFT);
    world.reader_told(&reader);
    world.key(KEY_CAPSLOCK, true);
    world.tap(KEY_TAB);
    world.tap(KEY_TAB);
    world.key(KEY_CAPSLOCK, false);
    let told = world.reader_told(&reader);
    let keys: Vec<_> = told.into_iter().filter(|told| matches!(told, Told::Key(..))).collect();
    assert_eq!(keys, [Told::Key(KEY_TAB, true), Told::Key(KEY_TAB, false)]);
}

#[test]
fn what_sticky_keys_and_mouse_keys_do_is_said() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    let mut tap = |world: &mut World, codes: &[u16]| {
        for &code in codes {
            world.tap(code);
        }
        let told = world.reader_told(&reader);
        says_of_own(&mut own, told)
    };
    // That sticky keys went on is a notice, which is read as any.
    let said = tap(&mut world, &[KEY_LEFTSHIFT; 5]);
    assert_eq!(
        said,
        ["Notification from Desktop: Sticky keys on. Shift, Ctrl, Alt and Super hold for the \
          next key. Shift five times turns this off."]
    );
    // What holds, by the consoles' words, and Super by its own.
    assert_eq!(tap(&mut world, &[KEY_LEFTCTRL]), ["control"]);
    assert_eq!(tap(&mut world, &[KEY_LEFTCTRL]), ["control locked"]);
    assert_eq!(tap(&mut world, &[KEY_LEFTCTRL]), ["control off"]);
    assert_eq!(tap(&mut world, &[KEY_LEFTMETA]), ["super"]);
    assert_eq!(tap(&mut world, &[KEY_LEFT]), Vec::<String>::new());
    let said = tap(&mut world, &[KEY_LEFTSHIFT; 5]);
    assert_eq!(said.len(), 5, "{said:?}");
    assert!(said[4].starts_with("Notification from Desktop: Sticky keys off."), "{said:?}");
    // Mouse keys: on is a notice, and the pad's keys say the button
    // they choose and whether it is held.
    world.key(KEY_LEFTALT, true);
    world.chord(KEY_LEFTSHIFT, KEY_NUMLOCK);
    world.key(KEY_LEFTALT, false);
    let said = tap(&mut world, &[]);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("Notification from Desktop: Mouse keys on."), "{said:?}");
    assert_eq!(tap(&mut world, &[KEY_KPMINUS]), ["right button"]);
    assert_eq!(tap(&mut world, &[KEY_KP0]), ["held"]);
    assert_eq!(tap(&mut world, &[KEY_KPDOT]), ["let go"]);
    assert_eq!(tap(&mut world, &[KEY_KP6]), Vec::<String>::new());
}

#[test]
fn super_shift_and_n_closes_the_notifications_and_the_reader_says_how_many() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    notify(&mut world, notice("Backup done"));
    notify(&mut world, notice("Backup started"));
    world.reader_told(&reader);
    let mut close = |world: &mut World| {
        world.key(KEY_LEFTMETA, true);
        world.chord(KEY_LEFTSHIFT, KEY_N);
        world.key(KEY_LEFTMETA, false);
        let told = world.reader_told(&reader);
        says_of_own(&mut own, told)
    };
    assert_eq!(close(&mut world), ["2 notifications closed"]);
    assert_eq!(close(&mut world), ["No notifications"]);
    notify(&mut world, notice("Backup done"));
    assert_eq!(close(&mut world).last().map(String::as_str), Some("1 notification closed"));
}

#[test]
fn a_notification_is_said_once_when_it_comes() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    notify(&mut world, notice("Backup done"));
    let said = "Notification from backup: Backup done. 214 files copied to /shared/backups in 3 \
                minutes.";
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), [said]);
    // It stays among the desktop's own things while it shows, and is
    // not said again when another thing changes.
    notify(&mut world, notice("Backup started"));
    let said = says_of_own(&mut own, world.reader_told(&reader));
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("Notification from backup: Backup started."), "{said:?}");
}

#[test]
fn an_update_sent_in_pieces_reaches_the_reader_piece_by_piece_and_then_whole() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let reader = world.reads();
    world.reader_told(&reader);
    let update = button("A button whose update comes in pieces");
    let sent = written(&update);
    let length = sent.len();
    world.ask(&program, move |client| client.update_in_pieces(&sent, 16).unwrap());
    let told = world.reader_told(&reader);
    let (last, parts) = told.split_last().unwrap();
    assert_eq!(*last, Told::Tree(1, 1, update));
    assert_eq!(parts.len(), length.div_ceil(16) - 1);
    assert!(parts.iter().all(|part| *part == Told::Part(1, 16)), "{parts:?}");
    // One piece more than an update may have ends the program.
    let more = "x".repeat(PIECES_MOST as usize + 1);
    let sent = world.ask(&program, move |client| {
        client.update_in_pieces(&more, 1).and_then(|()| client.caught_up())
    });
    assert!(sent.is_err());
}

#[test]
fn a_reader_of_version_1_hears_no_versions_and_no_update_that_came_in_pieces() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let reader = world.reader();
    world.ask(&reader, |client| client.read_desktop_in(1).unwrap());
    let told = world.reader_told(&reader);
    assert!(!told.iter().any(|told| matches!(told, Told::Speaks(..))), "{told:?}");
    let sent = written(&button("OK"));
    world.ask(&program, move |client| client.update_in_pieces(&sent, 8).unwrap());
    assert_eq!(world.reader_told(&reader), []);
    // An update in one piece reaches it as before.
    world.updates(&program, &button("OK"));
    assert_eq!(world.reader_told(&reader), [Told::Tree(1, 1, button("OK"))]);
}

#[test]
fn an_action_with_an_argument_is_asked_only_of_a_program_of_version_2() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let older = world.program();
    world.show(&older, SIZE, 8);
    world.ask(&older, |client| client.describe_in(1).unwrap());
    let reader = world.reads();
    let told = world.reader_told(&reader);
    assert!(told.contains(&Told::Speaks(1, PARTS_SINCE)), "{told:?}");
    assert!(told.contains(&Told::Speaks(2, 1)), "{told:?}");
    for window in [1, 2] {
        world.reader_asks(&reader, move |reader| {
            reader.act_on(window, 3, Action::SetValue, "37.5")?;
            reader.act_on(window, 4, Action::Run, "task.pin")?;
            // Each action comes by its own request, and by no other.
            reader.act_on(window, 5, Action::Press, "")?;
            reader.act(window, 6, Action::Increment)
        });
    }
    let asked = world.ask(&program, |client| client.asked_of_nodes().unwrap());
    let set = Asked { node: 3, action: Action::SetValue, argument: "37.5".to_owned() };
    let run = Asked { node: 4, action: Action::Run, argument: "task.pin".to_owned() };
    assert_eq!(asked, [set, run]);
    assert_eq!(world.ask(&older, |client| client.asked_of_nodes().unwrap()), []);
}

#[test]
fn what_the_reader_asks_of_a_node_is_asked_of_the_window_s_program() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let other = world.describing(8);
    let reader = world.reads();
    world.reader_told(&reader);
    world.reader_asks(&reader, |reader| reader.act(1, 2, Action::Press));
    world.reader_asks(&reader, |reader| reader.act(1, 5, Action::Focus));
    // Of a window that is not there, nothing is asked of any program.
    world.reader_asks(&reader, |reader| reader.act(9, 2, Action::Press));
    let asked = world.ask(&program, |client| client.asked_of_nodes().unwrap());
    let asked: Vec<(u32, Action)> =
        asked.into_iter().map(|asked| (asked.node, asked.action)).collect();
    assert_eq!(asked, [(2, Action::Press), (5, Action::Focus)]);
    assert_eq!(world.ask(&other, |client| client.asked_of_nodes().unwrap()), Vec::new());
}

#[test]
fn what_the_reader_says_and_shows_is_kept_for_consoled_in_its_order() {
    let mut world = World::one_screen();
    let reader = world.reads();
    world.reader_asks(&reader, |reader| {
        reader.say("Notes, window", false)?;
        reader.rate(true)?;
        reader.say("OK, button", false)?;
        reader.show(12, &["OK, button".to_owned(), String::new()], (3, 0))
    });
    let (said, shown) = world.desktop.read_out();
    let say = |words: &str| Speech::Say(words.to_owned());
    assert_eq!(said, [say("Notes, window"), Speech::Faster, say("OK, button")]);
    let shown = shown.expect("no text screen was kept");
    assert_eq!(shown.rows, ["OK, button", ""]);
    assert_eq!(world.desktop.read_out(), (Vec::new(), None));
    // What is said at once takes the place of what waits, but for the
    // voice's rate; a stop does the same.
    world.reader_asks(&reader, |reader| {
        reader.say("one", false)?;
        reader.rate(false)?;
        reader.say("two", true)?;
        reader.say("three", false)
    });
    let now = Speech::Now("two".to_owned());
    assert_eq!(world.desktop.read_out().0, [Speech::Slower, now, say("three")]);
    world.reader_asks(&reader, |reader| reader.say("one", false).and_then(|()| reader.stop()));
    assert_eq!(world.desktop.read_out().0, [Speech::Stop]);
    // A text screen that cannot be, and the rows after it, are dropped.
    world.reader_asks(&reader, |reader| reader.show(500, &["wide".to_owned()], (0, 0)));
    world.reader_asks(&reader, |reader| reader.show(4, &["past".to_owned()], (0, 3)));
    assert_eq!(world.desktop.read_out(), (Vec::new(), None));
}

#[test]
fn what_covers_a_window_covers_the_box_in_it() {
    let mut world = World::one_screen();
    let program = world.program();
    // High enough that a card is in front of its upper part.
    let size = (320, 500);
    world.show(&program, size, 7);
    let reader = world.reads();
    let (left, top) = middle(size);
    let at = (160, 50);
    // The left line of the box runs down through this place.
    let reads = |world: &mut World| {
        let place = [at.0 + 3, at.1 - 20, 40, 40];
        world.reader_asks(&reader, move |reader| reader.mark(1, Some(place)));
    };
    reads(&mut world);
    let line = |world: &mut World| world.colour(left + at.0 as u32, top + at.1 as u32);
    assert_eq!(line(&mut world), MARK);
    let actionsd = Actionsd::on(&mut world);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    let area = world.desktop.cards().area().unwrap();
    assert!(area.contains(((left as i32 + at.0), (top as i32 + at.1))), "{area:?}");
    assert_ne!(line(&mut world), MARK, "the card is in front of the window");
    // What is read on the card itself has its box over that.
    let own = [left as i32 + at.0 + 3, top as i32 + at.1 - 20, 40, 40];
    world.reader_asks(&reader, move |reader| reader.mark(0, Some(own)));
    assert_eq!(line(&mut world), MARK);
    world.answers(Spot::Button(0));
    drop(card);
    reads(&mut world);
    assert_eq!(line(&mut world), MARK);
    let other = world.program();
    world.show(&other, size, 9);
    assert_ne!(line(&mut world), MARK, "another window lies over it");
}

#[test]
fn a_box_shows_around_what_the_reader_reads_unless_the_person_wants_none() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let reader = world.reads();
    let (left, top) = middle(SIZE);
    // A place of the window, from the corner of the window's own
    // pixels: the window's own for two more pixels around it, a line of the
    // theme's color, a dark line outside that, and the window's own within.
    world.reader_asks(&reader, |reader| reader.mark(1, Some([40, 30, 100, 20])));
    assert_eq!(world.colour(left + 37, top + 40), MARK);
    assert_eq!(world.colour(left + 36, top + 40), MARK);
    assert_eq!(world.colour(left + 35, top + 40), [0, 0, 0]);
    assert_eq!(world.colour(left + 143, top + 53), MARK);
    assert_eq!(world.colour(left + 144, top + 54), [0, 0, 0]);
    assert_eq!(world.colour(left + 40, top + 30), pattern::colour(7, 40, 30));
    assert_eq!(world.colour(left + 38, top + 40), pattern::colour(7, 38, 40));
    assert_eq!(world.colour(left + 34, top + 40), pattern::colour(7, 34, 40));
    // The person wants no mark (windowd.json(5), `reader.mark`).
    let usual =
        || Settings { look: Looks { still: true, ..Looks::default() }, ..Settings::default() };
    world.desktop.set(&Settings { reader_mark: false, ..usual() }).unwrap();
    world.settle();
    assert_eq!(world.colour(left + 37, top + 40), pattern::colour(7, 37, 40));
    world.desktop.set(&usual()).unwrap();
    world.settle();
    assert_eq!(world.colour(left + 37, top + 40), MARK);
    // A place of the desktop's own, from the corner of the desktop.
    world.reader_asks(&reader, |reader| reader.mark(0, Some([10, 10, 50, 20])));
    assert_eq!(world.colour(7, 20), MARK);
    assert_eq!(world.colour(left + 37, top + 40), pattern::colour(7, 37, 40));
    world.reader_asks(&reader, |reader| reader.mark(0, None));
    assert_eq!(world.colour(7, 20), crate::screens::BACKGROUND);
    // The mark goes with the reader.
    world.reader_asks(&reader, |reader| reader.mark(1, Some([40, 30, 100, 20])));
    assert_eq!(world.colour(left + 37, top + 40), MARK);
    world.ask(&reader, |client| client.read_no_more().unwrap());
    world.settle();
    assert_eq!(world.colour(left + 37, top + 40), pattern::colour(7, 37, 40));
}

#[test]
fn what_a_braille_display_types_is_typed_as_from_the_keyboard() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.told(&program);
    let mut types = |key: Named, shift: bool, ctrl: bool| {
        let now = world.now();
        world.desktop.typed(now, BrailleKey { key, shift, ctrl, alt: false });
        world.keys_down(&program)
    };
    assert_eq!(types(Named::Character('a'), false, false), [KEY_A]);
    // A capital is the key with Shift, as the layout has it.
    assert_eq!(types(Named::Character('A'), false, false), [KEY_LEFTSHIFT, KEY_A]);
    assert_eq!(types(Named::Enter, false, false), [KEY_ENTER]);
    assert_eq!(types(Named::Character('t'), false, true), [KEY_LEFTCTRL, KEY_T]);
    assert_eq!(types(Named::Left, true, false), [KEY_LEFTSHIFT, KEY_LEFT]);
    // A character no key of the layout types is not typed.
    assert_eq!(types(Named::Character('\u{4e2d}'), false, false), Vec::<u16>::new());
}

/// Turns the desktop until its reader has had `count` things said, and
/// returns them, with the rows of the text screen it showed last, if it
/// showed one.
fn said(world: &mut World, count: usize) -> (Vec<Speech>, Option<Vec<String>>) {
    let (mut said, mut shown) = (Vec::new(), None);
    for _ in 0..5000 {
        if said.len() >= count {
            break;
        }
        world.turn();
        let (speech, screen) = world.desktop.read_out();
        said.extend(speech);
        shown = screen.map(|screen| screen.rows).or(shown);
    }
    (said, shown)
}

#[test]
fn the_desktop_s_own_reader_reads_a_window_through_the_window_server() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    // desktop-reader(8) itself, on a connection the desktop took in as
    // windowd takes in the one it started.
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: 0, kind: Kind::Own };
    world.desktop.take_in_started(ours, who, Serves::Reader).unwrap();
    let (ended, end) = mpsc::channel();
    std::thread::spawn(move || ended.send(desktop_reader::read_desktop(theirs)));
    // It names the window that has the keyboard, and the program is
    // asked for what the window holds.
    let now = |words: &str| Speech::Now(words.to_owned());
    let (named, shown) = said(&mut world, 1);
    assert_eq!(named, [now("window-test, window")]);
    assert_eq!(shown, Some(vec!["window-test, window".to_owned()]));
    assert!(world.wants_tree(&program));
    let (left, top) = middle(SIZE);
    let mut update = button("OK");
    update.nodes[1].at = Some([40, 30, 100, 20]);
    world.updates(&program, &update);
    // The thing with the keyboard is said, is what a braille display
    // shows, and is marked.
    let (focus, shown) = said(&mut world, 1);
    assert_eq!(focus, [Speech::Say("OK, button".to_owned())]);
    assert_eq!(shown, Some(vec!["OK, button".to_owned()]));
    world.settle();
    assert_eq!(world.colour(left + 37, top + 40), MARK);
    // The reader reads each update: after more than may wait unread,
    // the program is asked for its tree still.
    for _ in 0..2 * UNREAD_MOST {
        world.updates(&program, &update);
    }
    assert!(world.wants_tree(&program));
    // A key of the reader's, and a key of the program's.
    world.key(KEY_CAPSLOCK, true);
    world.tap(KEY_T);
    world.key(KEY_CAPSLOCK, false);
    assert_eq!(said(&mut world, 1).0, [now("window-test, window")]);
    world.tap(KEY_A);
    assert_eq!(said(&mut world, 1).0, [Speech::Stop]);
    // The desktop ends, and the reader with it.
    drop(world);
    assert_eq!(end.recv_timeout(PATIENCE).expect("the reader did not end"), Ok(()));
}

#[test]
fn a_card_is_said_with_the_keys_that_the_person_chose_for_it() {
    for (keys, end) in [("Super+Alt+J", " Press Super Alt J to answer."), ("", " Do it.")] {
        let mut world = World::one_screen();
        let reader = world.reads();
        let changed = format!(r#"{{"keys": {{"changed": {{"card": "{keys}"}}}}}}"#);
        world.desktop.set(&super::laid::settings(&changed)).unwrap();
        let mut own = Tree::default();
        says_of_own(&mut own, world.reader_told(&reader));
        let actionsd = Actionsd::on(&mut world);
        actionsd.asks(&mut world, 1, false, change("Notes"));
        let said = says_of_own(&mut own, world.reader_told(&reader));
        assert!(said.len() == 1 && said[0].ends_with(end), "{said:?}");
    }
}

#[test]
fn a_card_is_said_as_it_appears_and_the_keys_on_it_are_read() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    let actionsd = Actionsd::on(&mut world);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    // The person hears all it asks, and who asks first, and is told how to
    // get to it: the keyboard is where it was.
    let said = says_of_own(&mut own, world.reader_told(&reader));
    let [said] = &said[..] else { panic!("{said:?}") };
    let (client, asks) = (said.find("Assistant").unwrap(), said.find("Do it.").unwrap());
    assert!(said.starts_with("AI client: ") && client < asks, "{said}");
    assert!(said.ends_with(" Press Super A to answer."), "{said}");
    assert!(own.focus().is_none());
    // The card is a dialog of the desktop's, whose keys are on the button
    // that says no.
    world.chord(KEY_LEFTMETA, KEY_A);
    assert_eq!(says_of_own(&mut own, world.reader_told(&reader)), ["Don't allow, button"]);
    let dialog = own.order().into_iter().filter_map(|id| own.node(id));
    let dialog = dialog.filter(|node| node.role == Role::AlertDialog).count();
    assert_eq!(dialog, 1);
    // Whoever takes a card back leaves nothing of it to answer.
    world.tap(KEY_ESC);
    card.withdraw().unwrap();
    actionsd.catches_up(&mut world);
    let said = says_of_own(&mut own, world.reader_told(&reader));
    assert_eq!(said, ["AI client: withdrawn"]);
    assert!(!own.order().into_iter().any(|id| own.node(id).unwrap().role == Role::Button));
}

#[test]
fn each_ai_client_is_said_once_as_it_begins_to_act() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    let actionsd = Actionsd::on(&mut world);
    let mut said_after = |client: u32, name: &'static str, doing: &'static str| {
        actionsd.consent.client(client, name, doing).unwrap();
        actionsd.catches_up(&mut world);
        says_of_own(&mut own, world.reader_told(&reader))
    };
    let said = "Assistant, an AI client, is acting.";
    assert_eq!(said_after(1, "Assistant", "reading Notes"), [said]);
    assert_eq!(said_after(1, "Assistant", "changing Notes"), [""; 0]);
    assert_eq!(said_after(2, "Helper", "reading Mail"), ["Helper, an AI client, is acting."]);
    let status = own.order().into_iter().filter_map(|id| own.node(id));
    let status: Vec<&str> =
        status.filter(|node| node.role == Role::Status).map(|node| node.name.as_str()).collect();
    assert_eq!(status, ["AI clients acting for you now: Assistant, Helper"]);
}

#[test]
fn opening_the_details_of_a_card_does_not_say_it_again() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    let actionsd = Actionsd::on(&mut world);
    let mut asks = change("Notes");
    let Asks::Change(asked) = &mut asks else { panic!("a change") };
    asked.question = "A long question. ".repeat(100);
    let _card = actionsd.asks(&mut world, 1, false, asks);
    let said = says_of_own(&mut own, world.reader_told(&reader));
    assert!(said.iter().any(|said| said.contains("\u{201d} End of quote.")), "{said:?}");
    world.answers(Spot::Details);
    let said = says_of_own(&mut own, world.reader_told(&reader));
    assert!(said.iter().all(|said| !said.starts_with("AI client:")), "{said:?}");
}

#[test]
fn an_ai_client_is_said_too_while_its_mark_is_on_desktopd_s_taskbar() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    let actionsd = Actionsd::on(&mut world);
    let _desktopd = super::area::marked_taskbar(&mut world);
    says_of_own(&mut own, world.reader_told(&reader));
    actionsd.consent.client(1, "Assistant", "reading Notes").unwrap();
    actionsd.catches_up(&mut world);
    let said = says_of_own(&mut own, world.reader_told(&reader));
    assert_eq!(said, ["Assistant, an AI client, is acting."]);
    assert!(world.desktop.status().is_empty());
}

#[test]
fn a_second_ai_client_of_the_same_name_is_said_too() {
    let mut world = World::one_screen();
    let reader = world.reads();
    let mut own = Tree::default();
    says_of_own(&mut own, world.reader_told(&reader));
    let actionsd = Actionsd::on(&mut world);
    for client in 1..=2 {
        actionsd.consent.client(client, "Terminal's client", "reading Notes").unwrap();
        actionsd.catches_up(&mut world);
        let said = says_of_own(&mut own, world.reader_told(&reader));
        assert_eq!(said, ["Terminal's client, an AI client, is acting."]);
    }
}

#[test]
fn a_bar_of_tabs_is_a_list_of_tabs_and_a_turn_says_which_is_reached() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    world.tells(&program, |client| {
        client.tab_hints(1, false, true).unwrap();
        client.commit_tab(1).unwrap();
    });
    let reader = world.reads();
    let mut own = Tree::default();
    assert_eq!(says(&mut world, &reader, &mut own), ["tab 3 of 3"]);
    let mut bars = own.order().into_iter().filter_map(|id| own.node(id));
    let bar = bars.find(|node| node.role == Role::Tabs).expect("no bar is read").clone();
    assert_eq!(bar.name, "Tabs of Tab 3");
    let tabs: Vec<_> = bar.children.iter().filter_map(|id| own.node(*id)).collect();
    let said: Vec<_> = tabs
        .iter()
        .map(|tab| (tab.name.as_str(), tab.description.as_str(), tab.is(State::Selected)))
        .collect();
    let expected = [("Tab 1", "", false), ("Tab 2", "not saved", false), ("Tab 3", "", true)];
    assert_eq!((said, tabs[0].role), (expected.to_vec(), Role::Tab));
    world.tells(&program, |client| client.tabs_object(2).unwrap().show_previous().unwrap());
    let told = world.reader_told(&reader);
    assert!(told.iter().any(|told| matches!(told, Told::Keyboard(_))), "{told:?}");
    assert_eq!(says_of_own(&mut own, told), ["tab 2 of 3, not saved"]);
}
