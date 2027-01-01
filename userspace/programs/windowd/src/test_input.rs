// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Input and the list of windows for tests (`dukovo_test_input_v1`,
//! ADR 1039). Only a windowd built with the feature `test-input`, the
//! window server of a test image, has this module: a release windowd
//! has no code for the protocol and offers no global.
//!
//! A test program binds the global to press keys, move the pointer,
//! click and turn the wheel, and to hear which windows exist and which
//! has the keyboard. What it asks for is kept here until the desktop
//! does it ([`TestInput::take_asked`]), through the same calls a
//! device's input makes ([`crate::desktop`]): the desktop's chords, its
//! choice of the window that has the keyboard and its rules for the
//! pointer apply to it as they do to a person's.
//!
//! Each toplevel is given a number when it is first told of, which it
//! keeps until it is gone. Every object is told of all the windows once,
//! as the first batch, and of each change after that, each batch ending
//! in `done`, when the desktop settles ([`TestInput::settle`]).
//!
//! Binding asks each program that describes a window for its tree, and
//! a test asks for a tree at once after: a test program that binds for
//! one look, as `dukui-driver find` does, would find no tree if it were
//! answered before the program's. So a request for the tree of a window
//! whose whole tree is still coming ([`Accessible::tree_coming`]) is
//! held until it comes, the window goes or the program stops describing
//! it, and answered when the desktop next settles; a test that gives up
//! waiting and goes takes its requests with it. So is one for the tree
//! of a window with a popup that has a place and no pixels yet: the tree
//! may have a menu's items by then, and a click on one would go to what
//! shows there still, and close the menu.
//!
//! Version 3 lets a test play an input method for the window that has
//! the keyboard ([`Input::Compose`], [`Input::Commit`],
//! [`Input::DeleteAround`]), which the desktop hands to the text input
//! the window's program enabled ([`crate::text_input`]), and tells it
//! what that program last committed of the text input
//! (`text_input_state`): when it binds, and whenever that changes. A
//! private window ([`Windows::private`]) is told to no test, and while
//! it has the keyboard the text input is told as disabled.
//!
//! Version 4 lets a test say what powers the machine
//! ([`Input::Power`]), as sessiond does.
//!
//! Version 5 lets a test scroll as two fingers on a touchpad do
//! ([`Input::Fingers`]), and lets one that measures what programs cost
//! say that it wants no trees, which no program then makes for it.
//!
//! Version 6 tells a test how the screens' frames came
//! ([`Input::Frames`]): how many were drawn since a test last asked, how
//! many of them were late, and how long the longest took to draw.
//!
//! Version 7 is sent a window's tree in a file: a program whose
//! connection is full of what it has yet to read is cut off, and the tree
//! of a long document fills it.
//!
//! The protocol is spoken from the tables of `window-protocols`, with
//! no code written by a tool.

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, Write};
use std::iter;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::sync::Arc;

use smithay::desktop::{PopupManager, Window};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::wayland::seat::WaylandFocus;
use sysapi::memory::MemoryFile;
use window_protocols::power::State;
use window_protocols::test_input::{
    Axis, COUNTS_MOST, FINGERS_MOST, PART_MOST, TEST_INPUT, TEXT_INPUT_SINCE, TEXT_MOST,
    TREE_FILE_SINCE, event, request,
};

use crate::access::{Accessible, Described};
use crate::clients::{Kind, Peer};
use crate::screens::tally::Tally;
use crate::shell::{Shell, app_of};
use crate::shell_protocol::surfaces::shows_buffer;
use crate::text_input::{Field, TextInput};
use crate::windows::{Framed, Windows};

/// What a test asked the desktop's input to do.
#[derive(Debug, PartialEq)]
pub enum Input {
    /// A key of the keyboard goes down or up.
    Key { code: u16, pressed: bool },
    /// Each character of the text is typed with the person's layout.
    Text(String),
    /// The pointer goes to a place of the desktop, in logical pixels.
    Pointer { x: f64, y: f64 },
    /// A button of the pointer goes down or up.
    Button { code: u16, pressed: bool },
    /// A wheel turns.
    Scroll { axis: Axis, clicks: i32 },
    /// An input method composes text for the window with the keyboard.
    Compose { text: String, begin: i32, end: i32 },
    /// An input method inserts text there.
    Commit(String),
    /// An input method deletes text around the cursor there.
    DeleteAround { before: u32, after: u32 },
    /// The machine's power is as this says.
    Power(State),
    /// Two fingers on a touchpad scroll this many logical pixels right
    /// and down, or lift if both are 0.
    Fingers { dx: f64, dy: f64 },
    /// How the frames came is told.
    Frames,
    /// A mouse moves this many counts right and down.
    Mouse { dx: i32, dy: i32 },
}

/// A window a test was told of, and what it was told.
#[derive(Debug)]
struct Known {
    number: u32,
    window: Window,
    app_id: String,
    title: String,
}

/// What a batch tells of one thing.
#[derive(Debug)]
enum Change {
    Window(u32),
    Closed(u32),
    Active(u32),
}

/// A test's object.
#[derive(Debug)]
struct Bound {
    object: ObjectId,
    /// Whether it was told of the windows yet.
    told: bool,
    /// Whether it wants their trees.
    trees: bool,
}

/// What windowd keeps for the tests that drive the desktop.
#[derive(Debug)]
pub struct TestInput {
    display: DisplayHandle,
    objects: Vec<Bound>,
    known: Vec<Known>,
    /// The number the last window was given.
    last: u32,
    /// The number of the window that has the keyboard, which is 0 for
    /// none.
    active: u32,
    /// Whether the window that has the keyboard was private, so that
    /// its field was told as none.
    private: bool,
    /// What the tests asked for, in the order they asked, with the
    /// object each was asked of.
    asked: Vec<(ObjectId, Input)>,
    /// The requests for a tree that wait for it: the object that asked,
    /// and the window's number.
    held: Vec<(ObjectId, u32)>,
}

/// `text` as an argument of an event, cut to [`TEXT_MOST`] bytes.
fn text(text: &str) -> Argument<ObjectId, RawFd> {
    let mut end = text.len().min(TEXT_MOST);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    // A zero byte ends a string of the protocol's.
    let whole: Vec<u8> = text.as_bytes()[..end].iter().copied().filter(|&byte| byte != 0).collect();
    Argument::Str(Some(Box::new(CString::new(whole).unwrap_or_default())))
}

/// The text around a field's cursor as `text_input_state` carries it,
/// with the cursor's place in it: at most [`TEXT_MOST`] bytes of `text`
/// around byte `cursor`, cut between characters, and as many as there
/// are when the cursor is near an end. The text came in a string of the
/// protocol's, so it holds no zero byte.
fn around_cursor(text: &str, cursor: i32) -> (Argument<ObjectId, RawFd>, i32) {
    let at = text.floor_char_boundary(usize::try_from(cursor).unwrap_or(0));
    let centered = at.saturating_sub(TEXT_MOST / 2);
    let from = text.ceil_char_boundary(centered.min(text.len().saturating_sub(TEXT_MOST)));
    let to = text.floor_char_boundary(text.len().min(from + TEXT_MOST));
    let cut = CString::new(&text[from..to]).unwrap_or_default();
    // The place is within TEXT_MOST bytes.
    let cursor = i32::try_from(at.clamp(from, to) - from).unwrap_or(0);
    (Argument::Str(Some(Box::new(cut))), cursor)
}

/// A file that holds `tree`, and how many bytes that is.
fn filled(tree: &str) -> io::Result<(File, u32)> {
    let size = u32::try_from(tree.len()).map_err(|_| io::ErrorKind::FileTooLarge)?;
    let mut file = File::from(MemoryFile::new()?.into_fd()?);
    file.write_all(tree.as_bytes())?;
    Ok((file, size))
}

/// `tree` in the pieces that `tree_part` carries: each at most
/// [`PART_MOST`] bytes, and cut between characters.
fn parts(tree: &str) -> impl Iterator<Item = &str> {
    let mut rest = tree;
    iter::from_fn(move || {
        let (part, after) = rest.split_at(rest.floor_char_boundary(PART_MOST));
        rest = after;
        (!part.is_empty()).then_some(part)
    })
}

/// The evdev code and the state of a key or a button, if `code` is a
/// code and `pressed` is 0 or 1.
fn code_and_state(code: u32, pressed: u32) -> Option<(u16, bool)> {
    let code = u16::try_from(code).ok()?;
    match pressed {
        0 => Some((code, false)),
        1 => Some((code, true)),
        _ => None,
    }
}

/// The power that `battery` and `saving` say, each 0 or 1.
fn power_state(battery: u32, saving: u32) -> Option<State> {
    let is = |number| match number {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    Some(State { on_battery: is(battery)?, saving: is(saving)? })
}

/// The logical pixels of a distance the fingers go, in fixed point, if
/// it is no more than [`FINGERS_MOST`] either way.
fn distance(fixed: i32) -> Option<f64> {
    (fixed.unsigned_abs() <= FINGERS_MOST.unsigned_abs() * 256).then(|| f64::from(fixed) / 256.0)
}

/// Ends the connection of `object`'s test with the error `invalid`.
fn invalid(handle: &Handle, object: ObjectId, said: &CStr) {
    handle.post_error(object, request::INVALID, said.to_owned());
}

impl TestInput {
    /// What windowd keeps for the tests that drive the desktop on
    /// `display`: none is bound yet.
    pub fn new(display: &DisplayHandle) -> TestInput {
        TestInput {
            display: display.clone(),
            objects: Vec::new(),
            known: Vec::new(),
            last: 0,
            active: 0,
            private: false,
            asked: Vec::new(),
            held: Vec::new(),
        }
    }

    /// Whether a test is bound that wants the windows' trees, which has the
    /// programs asked for them.
    pub fn wants_trees(&self) -> bool {
        self.objects.iter().any(|bound| bound.trees)
    }

    /// Sends `object` the tree of the window `number`, as its program
    /// last described it: in a file, or in parts to an object that knows
    /// no such event, then the event that ends it, or that alone for a
    /// window that has none.
    fn send_tree(&self, windows: &Windows, object: &ObjectId, number: u32) {
        let window =
            self.known.iter().find(|known| known.number == number).map(|known| &known.window);
        let whole = window.and_then(|window| Accessible::of(window).kept.whole());
        let at = window.and_then(|window| windows.framed(window)).map(Framed::geometry_at);
        let (Some(whole), Some(at)) = (whole, at) else {
            let args = [number, 0].map(Argument::Uint).into_iter();
            self.send(object, event::TREE, args.chain([Argument::Int(0), Argument::Int(0)]));
            return;
        };
        if self.version(object) >= TREE_FILE_SINCE {
            // With no file to send, the test is told of a tree and has none,
            // and asks again.
            if let Ok((file, size)) = filled(&whole) {
                let file = Argument::Fd(file.as_raw_fd());
                let args = [Argument::Uint(number), file, Argument::Uint(size)];
                self.send(object, event::TREE_FILE, args);
            }
        } else {
            for part in parts(&whole) {
                let part = CString::new(part).unwrap_or_default();
                let args = [Argument::Uint(number), Argument::Str(Some(Box::new(part)))];
                self.send(object, event::TREE_PART, args);
            }
        }
        let args = [number, 1].map(Argument::Uint).into_iter();
        self.send(object, event::TREE, args.chain([Argument::Int(at.x), Argument::Int(at.y)]));
    }

    /// Answers `object`'s request for the tree of the window `number`,
    /// or holds it while that tree is coming.
    fn tree_asked(&mut self, windows: &Windows, object: ObjectId, number: u32) {
        if self.coming(number) {
            self.held.push((object, number));
        } else {
            self.send_tree(windows, &object, number);
        }
    }

    /// Whether the whole tree of the window `number` is coming, or a popup
    /// the tree may tell of. A program sends either with a frame, and draws
    /// none for a window that it is told nobody can see.
    fn coming(&self, number: u32) -> bool {
        let known = self.known.iter().find(|known| known.number == number);
        known.is_some_and(|Known { window, .. }| {
            let comes = Accessible::of(window).tree_coming() || opens_popup(window);
            comes && !is_suspended(window)
        })
    }

    /// Answers each request held for a tree that is no longer coming.
    fn answer_held(&mut self, windows: &Windows) {
        let held = core::mem::take(&mut self.held);
        let (waiting, answered): (Vec<_>, Vec<_>) =
            held.into_iter().partition(|(_, number)| self.coming(*number));
        for (object, number) in answered {
            self.send_tree(windows, &object, number);
        }
        self.held = waiting;
    }

    /// How many requests for a tree wait for it.
    #[cfg(test)]
    pub fn trees_held(&self) -> usize {
        self.held.len()
    }

    /// What the tests asked for since this was last called.
    pub fn take_asked(&mut self) -> Vec<(ObjectId, Input)> {
        core::mem::take(&mut self.asked)
    }

    /// Ends the connection of `object`'s test with the error
    /// `untypable`: no key of the person's layout types `character`.
    pub fn untypable(&self, object: &ObjectId, character: char) {
        let said = format!("no key of the person's layout types {character:?}");
        let said = CString::new(said).unwrap_or_default();
        self.display.backend_handle().post_error(object.clone(), request::UNTYPABLE, said);
    }

    /// Tells `object` how the frames came, as it asked.
    pub fn say_frames(&self, object: &ObjectId, tally: Tally) {
        let longest_us = u32::try_from(tally.longest_ns / 1_000).unwrap_or(u32::MAX);
        let args = [tally.drawn, tally.late, longest_us].map(Argument::Uint);
        self.send(object, event::FRAMES, args);
    }

    /// The version `object` was bound at, or 0 once it is gone.
    fn version(&self, object: &ObjectId) -> u32 {
        self.display.backend_handle().object_info(object.clone()).map_or(0, |info| info.version)
    }

    /// Sends the event `opcode` of `object` with `args`.
    fn send(
        &self,
        object: &ObjectId,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>,
    ) {
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        // A test that is gone hears nothing.
        let _ = self.display.backend_handle().send_event(event);
    }

    /// Tells `object` of what `change` says.
    fn tell(&self, object: &ObjectId, change: &Change) {
        match *change {
            Change::Window(number) => {
                let Some(known) = self.known.iter().find(|known| known.number == number) else {
                    return;
                };
                let args = [Argument::Uint(number), text(&known.app_id), text(&known.title)];
                self.send(object, event::WINDOW, args);
            }
            Change::Closed(number) => self.send(object, event::CLOSED, [Argument::Uint(number)]),
            Change::Active(number) => self.send(object, event::ACTIVE, [Argument::Uint(number)]),
        }
    }

    /// Tells `object` what the program with the keyboard last committed
    /// of its text input, which is `field`, or nothing if it enabled
    /// none. An object of version 2 knows no such event.
    fn tell_text_input(&self, object: &ObjectId, field: Option<&Field>) {
        if self.version(object) < TEXT_INPUT_SINCE {
            return;
        }
        let none = Field::default();
        let enabled = u32::from(field.is_some());
        let field = field.unwrap_or(&none);
        let (surrounding, cursor) = around_cursor(&field.surrounding, field.cursor);
        let args = [
            Argument::Uint(enabled),
            Argument::Uint(field.purpose),
            Argument::Uint(field.hints),
            surrounding,
            Argument::Int(cursor),
        ];
        self.send(object, event::TEXT_INPUT_STATE, args);
    }

    /// Takes in the windows of `windows`, `active` being the one with
    /// the keyboard, and tells each test what changed since the last
    /// time: every window to a test that was told nothing yet. What
    /// `text_input` holds for the window with the keyboard is told when
    /// it changed.
    pub fn settle(
        &mut self,
        windows: &Windows,
        active: Option<&Window>,
        text_input: &mut TextInput,
    ) {
        let text_changed = text_input.take_changed();
        // With no test bound there is no one to tell, and the first to
        // bind is told of every window then.
        if self.objects.is_empty() {
            return;
        }
        // A private window is told to no test, which is another program.
        let mut all = windows.by_use();
        all.retain(|framed| !windows.private(&framed.window));
        let (there, gone): (Vec<Known>, Vec<Known>) = core::mem::take(&mut self.known)
            .into_iter()
            .partition(|known| all.iter().any(|framed| framed.window == known.window));
        self.known = there;
        let mut changes: Vec<Change> =
            gone.iter().map(|gone| Change::Closed(gone.number)).collect();
        // The window that has had the keyboard longest ago first, so
        // that the numbers follow the order the windows came in.
        for framed in all.iter().rev() {
            let Some(toplevel) = framed.window.toplevel() else { continue };
            let (title, app_id) = (framed.title().to_owned(), app_of(toplevel));
            match self.known.iter_mut().find(|known| known.window == framed.window) {
                Some(known) if known.title == title && known.app_id == app_id => {}
                Some(known) => {
                    (known.title, known.app_id) = (title, app_id);
                    changes.push(Change::Window(known.number));
                }
                None => {
                    self.last += 1;
                    let number = self.last;
                    let window = framed.window.clone();
                    self.known.push(Known { number, window, app_id, title });
                    changes.push(Change::Window(number));
                }
            }
        }
        let has = active.and_then(|has| self.known.iter().find(|known| known.window == *has));
        let has = has.map_or(0, |known| known.number);
        if core::mem::replace(&mut self.active, has) != has {
            changes.push(Change::Active(has));
        }
        // What is typed in a private window is told to no test either.
        let private = active.is_some_and(|has| windows.private(has));
        let text_changed = std::mem::replace(&mut self.private, private) != private || text_changed;
        let field = text_input.focused().filter(|_| !private);
        let field = field.as_ref();
        for bound in &self.objects {
            if bound.told {
                if !changes.is_empty() {
                    changes.iter().for_each(|change| self.tell(&bound.object, change));
                    self.send(&bound.object, event::DONE, []);
                }
                if text_changed {
                    self.tell_text_input(&bound.object, field);
                }
                continue;
            }
            for known in &self.known {
                self.tell(&bound.object, &Change::Window(known.number));
            }
            self.tell(&bound.object, &Change::Active(self.active));
            self.send(&bound.object, event::DONE, []);
            self.tell_text_input(&bound.object, field);
        }
        for bound in &mut self.objects {
            bound.told = true;
        }
        if !self.held.is_empty() {
            self.answer_held(windows);
        }
    }

    /// Keeps what `request` of `handle`'s object asked for.
    fn asked(&mut self, handle: &Handle, windows: &Windows, request: &Message<ObjectId, OwnedFd>) {
        let object = request.sender_id.clone();
        let input = match (request.opcode, &request.args[..]) {
            (request::KEY, &[Argument::Uint(code), Argument::Uint(pressed)]) => {
                let Some((code, pressed)) = code_and_state(code, pressed) else {
                    invalid(
                        handle,
                        object,
                        c"the code of a key is an evdev code, and pressed 0 or 1",
                    );
                    return;
                };
                Some(Input::Key { code, pressed })
            }
            (request::TYPE_TEXT, [Argument::Str(Some(typed))]) => {
                Some(Input::Text(typed.to_string_lossy().into_owned()))
            }
            (request::POINTER_TO, &[Argument::Fixed(x), Argument::Fixed(y)]) => {
                Some(Input::Pointer { x: f64::from(x) / 256.0, y: f64::from(y) / 256.0 })
            }
            (request::BUTTON, &[Argument::Uint(code), Argument::Uint(pressed)]) => {
                let Some((code, pressed)) = code_and_state(code, pressed) else {
                    invalid(
                        handle,
                        object,
                        c"the code of a button is an evdev code, and pressed 0 or 1",
                    );
                    return;
                };
                Some(Input::Button { code, pressed })
            }
            (request::TREE, &[Argument::Uint(number)]) => {
                self.tree_asked(windows, object, number);
                return;
            }
            (request::SCROLL, &[Argument::Uint(axis), Argument::Int(clicks)]) => {
                let Some(axis) = Axis::of(axis) else {
                    let said = c"the axis of a scroll is 0 for vertical or 1 for horizontal";
                    handle.post_error(object, request::BAD_AXIS, said.to_owned());
                    return;
                };
                Some(Input::Scroll { axis, clicks })
            }
            (
                request::COMPOSE,
                [Argument::Str(Some(typed)), Argument::Int(begin), Argument::Int(end)],
            ) => Some(Input::Compose {
                text: typed.to_string_lossy().into_owned(),
                begin: *begin,
                end: *end,
            }),
            (request::COMMIT, [Argument::Str(Some(typed))]) => {
                Some(Input::Commit(typed.to_string_lossy().into_owned()))
            }
            (request::DELETE_AROUND, &[Argument::Uint(before), Argument::Uint(after)]) => {
                Some(Input::DeleteAround { before, after })
            }
            (request::POWER, &[Argument::Uint(battery), Argument::Uint(saving)]) => {
                let Some(state) = power_state(battery, saving) else {
                    invalid(handle, object, c"what the power says of battery and saving is 0 or 1");
                    return;
                };
                Some(Input::Power(state))
            }
            (request::FINGERS, &[Argument::Fixed(dx), Argument::Fixed(dy)]) => {
                let (Some(dx), Some(dy)) = (distance(dx), distance(dy)) else {
                    invalid(handle, object, c"the fingers go at most 10000 logical pixels at once");
                    return;
                };
                Some(Input::Fingers { dx, dy })
            }
            (request::FRAMES, []) => Some(Input::Frames),
            (request::MOUSE, &[Argument::Int(dx), Argument::Int(dy)]) => {
                if [dx, dy].iter().any(|by| by.unsigned_abs() > COUNTS_MOST.unsigned_abs()) {
                    invalid(handle, object, c"a mouse reports at most 32767 counts at once");
                    return;
                }
                Some(Input::Mouse { dx, dy })
            }
            (request::TREES, &[Argument::Uint(wanted)]) => {
                if wanted > 1 {
                    invalid(handle, object, c"whether the trees are wanted is 0 or 1");
                    return;
                }
                for bound in self.objects.iter_mut().filter(|bound| bound.object == object) {
                    bound.trees = wanted == 1;
                }
                return;
            }
            _ => None,
        };
        self.asked.extend(input.map(|input| (object, input)));
    }
}

/// The global, and each test's object: they keep nothing.
#[derive(Debug)]
struct Global;

/// Whether the program of `window` is told that nobody can see it.
fn is_suspended(window: &Window) -> bool {
    window.toplevel().is_some_and(|toplevel| {
        toplevel.with_pending_state(|state| state.states.contains(xdg_toplevel::State::Suspended))
    })
}

/// Whether a popup of `window` is to show and has no pixels yet.
fn opens_popup(window: &Window) -> bool {
    let Some(surface) = window.wl_surface() else { return false };
    PopupManager::popups_for_surface(&surface).any(|(popup, _)| !shows_buffer(popup.wl_surface()))
}

/// Offers the test input on `display`, to the person's own programs.
/// The global stays for as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(
        &TEST_INPUT,
        TEST_INPUT.version,
        Arc::new(Global),
    )
}

/// Tells the tests what the windows are like now.
pub fn settle(shell: &mut Shell) {
    // While a panel of desktopd's has the keyboard no window does.
    let active = shell.active().filter(|_| shell.panel_with_keys().is_none()).cloned();
    let Shell { test_input, windows, text_input, .. } = shell;
    test_input.settle(windows, active.as_ref(), text_input);
}

/// Asks the program of each window described for its tree while a test
/// that wants the trees is bound, and stops asking when none is.
fn want_trees(shell: &mut Shell) {
    let Shell { test_input, windows, reader, .. } = shell;
    let wanted = test_input.wants_trees();
    for framed in windows.by_use() {
        let listens = reader.listens_to(&Described::Window(framed.window.clone()));
        let mut accessible = Accessible::of(&framed.window);
        accessible.tests = wanted && !windows.private(&framed.window);
        accessible.want(&test_input.display, listens);
    }
}

impl GlobalHandler<Shell> for Global {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        // Only the person's own programs are tests. A bundle's program in
        // its sandbox and root's in the person's desktop are offered what
        // any program of their kind is, and no way to press keys for the
        // person (ADR 1039).
        data.downcast_ref::<Peer>().is_some_and(|peer| peer.who.kind == Kind::Own)
    }

    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        shell.test_input.objects.push(Bound { object, told: false, trees: true });
        want_trees(shell);
        self
    }
}

impl ObjectData<Shell> for Global {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let Shell { test_input, windows, .. } = shell;
        let wanted = test_input.wants_trees();
        test_input.asked(handle, windows, &request);
        if test_input.wants_trees() != wanted {
            want_trees(shell);
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        let test_input = &mut shell.test_input;
        test_input.objects.retain(|bound| bound.object != object);
        test_input.held.retain(|(asked, _)| *asked != object);
        want_trees(shell);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_of_a_tree_are_the_tree_and_each_fits_a_message_and_ends_at_a_character() {
        let tree = format!("n{}", "é".repeat(3000));
        let parts: Vec<&str> = parts(&tree).collect();
        assert!(parts.len() == 3 && parts.iter().all(|part| part.len() <= PART_MOST));
        assert_eq!(parts.concat(), tree);
    }
}
