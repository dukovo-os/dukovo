// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test program's side of `dukovo_test_input_v1` (ADR 1039): the
//! windows the window server told of, and the input it is asked for.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with, request, string, text, version};
use crate::power::State;
use crate::test_input::{
    Axis, FINGERS_SINCE, FRAMES_SINCE, MOUSE_SINCE, POWER_SINCE, TEST_INPUT, TEXT_INPUT_SINCE,
    TREE_SINCE, event, request as asks,
};

/// A window the window server told of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowSaid {
    /// The number the test input knows the window by.
    pub number: u32,
    /// The window's app ID.
    pub app_id: String,
    /// The window's title.
    pub title: String,
}

/// What the window server last said of the windows, as of the last
/// `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowsSaid {
    /// The windows that are mapped, in the order the window server
    /// first told of them.
    pub windows: Vec<WindowSaid>,
    /// The number of the window that has the keyboard, or 0 for none.
    pub active: u32,
    /// How many batches of events ended in `done`.
    pub batches: u32,
}

/// A window's tree, as the window server sent it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeSaid {
    /// The tree as JSON text: an update that holds all of it
    /// (dukovo-accessibility(7)).
    pub json: String,
    /// Where the top left corner of the window's geometry is on the
    /// desktop, in logical pixels.
    pub at: (i32, i32),
}

/// What the window server last said of the text input of the window
/// that has the keyboard (`text_input_state`). A text input that is
/// not enabled is the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextInputSaid {
    /// Whether the window's program enabled a text input.
    pub enabled: bool,
    /// The content purpose of text-input-unstable-v3, as a number.
    pub purpose: u32,
    /// The content hints, as the bits they are.
    pub hints: u32,
    /// The text around the cursor, as far around it as the window server
    /// says it.
    pub surrounding: String,
    /// The cursor's place in [`TextInputSaid::surrounding`], in bytes.
    pub cursor: i32,
}

/// How the screens' frames came since a test last asked, as the window
/// server told it (`frames`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FramesSaid {
    /// How many the window server drew.
    pub drawn: u32,
    /// How many of them showed a refresh or more after they could have.
    pub late: u32,
    /// How long the longest of them took to draw, to the microsecond.
    pub longest: Duration,
}

/// One event of a batch, until the `done` that ends it.
#[derive(Debug)]
enum Change {
    Window(WindowSaid),
    Closed(u32),
    Active(u32),
}

/// What the object heard: what is whole, and the events of the batch
/// that is not whole yet. The events of an object come wherever the
/// connection is read, so they are kept behind a lock for the program
/// to look at.
#[derive(Debug, Default)]
struct Sees(Mutex<Seen>);

#[derive(Debug, Default)]
struct Seen {
    said: WindowsSaid,
    batch: Vec<Change>,
    /// Each tree that is being sent, as far as it came.
    parts: HashMap<u32, String>,
    /// The trees that were sent whole, or none for a window that has
    /// none, until the program takes them.
    trees: HashMap<u32, Option<TreeSaid>>,
    text_input: TextInputSaid,
    /// How the frames came, until the program takes it.
    frames: Option<FramesSaid>,
}

impl Seen {
    /// Takes the batch in: the program has all of one change.
    fn settle(&mut self) {
        let said = &mut self.said;
        for change in self.batch.drain(..) {
            match change {
                Change::Window(window) => {
                    match said.windows.iter_mut().find(|known| known.number == window.number) {
                        Some(known) => *known = window,
                        None => said.windows.push(window),
                    }
                }
                Change::Closed(number) => said.windows.retain(|known| known.number != number),
                Change::Active(number) => said.active = number,
            }
        }
        said.batches = said.batches.wrapping_add(1);
    }
}

impl ObjectData for Sees {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let change = match (event.opcode, &event.args[..]) {
            (
                event::WINDOW,
                [Argument::Uint(number), Argument::Str(Some(app_id)), Argument::Str(Some(title))],
            ) => Change::Window(WindowSaid {
                number: *number,
                app_id: string(app_id),
                title: string(title),
            }),
            (event::CLOSED, [Argument::Uint(number)]) => Change::Closed(*number),
            (event::ACTIVE, [Argument::Uint(number)]) => Change::Active(*number),
            (event::DONE, []) => {
                self.0.lock().unwrap_or_else(PoisonError::into_inner).settle();
                return None;
            }
            (event::TREE_PART, [Argument::Uint(number), Argument::Str(Some(piece))]) => {
                let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                seen.parts.entry(*number).or_default().push_str(&string(piece));
                return None;
            }
            (
                event::TREE_FILE,
                [Argument::Uint(number), Argument::Fd(file), Argument::Uint(size)],
            ) => {
                // A tree that cannot be read is none, which the test says.
                if let Ok(tree) = read(file, *size) {
                    let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                    seen.parts.insert(*number, tree);
                }
                return None;
            }
            (
                event::TREE,
                &[
                    Argument::Uint(number),
                    Argument::Uint(found),
                    Argument::Int(x),
                    Argument::Int(y),
                ],
            ) => {
                let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                let tree = seen.parts.remove(&number);
                let said = tree.filter(|_| found == 1).map(|json| TreeSaid { json, at: (x, y) });
                seen.trees.insert(number, said);
                return None;
            }
            (
                event::TEXT_INPUT_STATE,
                [
                    Argument::Uint(enabled),
                    Argument::Uint(purpose),
                    Argument::Uint(hints),
                    Argument::Str(Some(surrounding)),
                    Argument::Int(cursor),
                ],
            ) => {
                let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                seen.text_input = TextInputSaid {
                    enabled: *enabled == 1,
                    purpose: *purpose,
                    hints: *hints,
                    surrounding: string(surrounding),
                    cursor: *cursor,
                };
                return None;
            }
            (
                event::FRAMES,
                &[Argument::Uint(drawn), Argument::Uint(late), Argument::Uint(longest)],
            ) => {
                let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
                let longest = Duration::from_micros(longest.into());
                seen.frames = Some(FramesSaid { drawn, late, longest });
                return None;
            }
            _ => return None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).batch.push(change);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The text that the first `size` bytes of `file` are.
fn read(file: &OwnedFd, size: u32) -> io::Result<String> {
    let mut bytes = vec![0; size as usize];
    File::from(file.try_clone()?).read_exact_at(&mut bytes, 0)?;
    String::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}

/// `value` in Wayland's fixed point, which has 8 bits after the point;
/// a number beyond its 24 bits before it is held to the last that fits.
fn fixed(value: f64) -> Argument<ObjectId, std::os::fd::RawFd> {
    Argument::Fixed((value * 256.0).round().clamp(-2.0e9, 2.0e9) as i32)
}

/// The test input object: through it a test presses keys, moves the
/// pointer and learns of the windows.
#[derive(Debug)]
pub struct TestInput {
    backend: Backend,
    object: ObjectId,
    sees: Arc<Sees>,
}

impl TestInput {
    /// Binds the test input from the global `global` of `registry`,
    /// which only the window server of a test image offers.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<TestInput, NotSent> {
        let sees = Arc::new(Sees::default());
        let object = bind_with(backend, registry, global, &TEST_INPUT, sees.clone())?;
        Ok(TestInput { backend: backend.clone(), object, sees })
    }

    /// What the window server said of the windows, as of the last batch
    /// it ended with `done`.
    pub fn said(&self) -> WindowsSaid {
        self.sees.0.lock().unwrap_or_else(PoisonError::into_inner).said.clone()
    }

    /// Asks for the tree of the window `number`. The answer is taken
    /// with [`TestInput::take_tree`] once the connection has been read.
    ///
    /// # Errors
    ///
    /// When the object is gone, or the window server speaks version 1,
    /// which has no tree.
    pub fn ask_tree(&self, number: u32) -> Result<(), NotSent> {
        if version(&self.backend, &self.object) < TREE_SINCE {
            return Err(NotSent::Older);
        }
        self.sees.0.lock().unwrap_or_else(PoisonError::into_inner).trees.remove(&number);
        self.ask(asks::TREE, [Argument::Uint(number)])
    }

    /// The answer to the last [`TestInput::ask_tree`] of the window
    /// `number`, if it came: the window's tree, or none inside if the
    /// window has none. An answer is given once.
    pub fn take_tree(&self, number: u32) -> Option<Option<TreeSaid>> {
        self.sees.0.lock().unwrap_or_else(PoisonError::into_inner).trees.remove(&number)
    }

    /// What the window server last said of the text input of the window
    /// that has the keyboard.
    pub fn text_input(&self) -> TextInputSaid {
        self.sees.0.lock().unwrap_or_else(PoisonError::into_inner).text_input.clone()
    }

    /// Plays an input method that is composing `typed`: the window that
    /// has the keyboard shows it in place, with the cursor from byte
    /// `begin` to byte `end` of it (both -1 for none).
    ///
    /// # Errors
    ///
    /// When the object is gone, or the window server speaks a version
    /// before text input.
    pub fn compose(&self, typed: &str, begin: i32, end: i32) -> Result<(), NotSent> {
        self.ask_text(asks::COMPOSE, [text(typed), Argument::Int(begin), Argument::Int(end)])
    }

    /// Plays an input method that inserts `typed` where the window that
    /// has the keyboard was composing.
    ///
    /// # Errors
    ///
    /// As [`TestInput::compose`].
    pub fn commit(&self, typed: &str) -> Result<(), NotSent> {
        self.ask_text(asks::COMMIT, [text(typed)])
    }

    /// Plays an input method that deletes `before` bytes before the
    /// cursor and `after` bytes after it.
    ///
    /// # Errors
    ///
    /// As [`TestInput::compose`].
    pub fn delete_around(&self, before: u32, after: u32) -> Result<(), NotSent> {
        self.ask_text(asks::DELETE_AROUND, [Argument::Uint(before), Argument::Uint(after)])
    }

    /// Has the programs told that the machine's power is as `state` says.
    ///
    /// # Errors
    ///
    /// When the object is gone, or the window server speaks a version
    /// before the power.
    pub fn power(&self, state: State) -> Result<(), NotSent> {
        self.power_numbered(state.on_battery.into(), state.saving.into())
    }

    /// Sends the power request with `battery` and `saving` as they are: a
    /// number that is neither 0 nor 1 is the protocol's `invalid`.
    ///
    /// # Errors
    ///
    /// As [`TestInput::power`].
    pub fn power_numbered(&self, battery: u32, saving: u32) -> Result<(), NotSent> {
        if version(&self.backend, &self.object) < POWER_SINCE {
            return Err(NotSent::Older);
        }
        self.ask(asks::POWER, [Argument::Uint(battery), Argument::Uint(saving)])
    }

    /// Scrolls with two fingers on a touchpad by `dx` logical pixels
    /// right and `dy` down; 0 on both lifts them. A distance that is no
    /// number is sent as one past
    /// [`FINGERS_MOST`](crate::test_input::FINGERS_MOST), which the
    /// window server refuses as it does any such: the error `invalid`
    /// ends the connection.
    ///
    /// # Errors
    ///
    /// When the object is gone, or the window server speaks a version
    /// before the fingers.
    pub fn fingers(&self, dx: f64, dy: f64) -> Result<(), NotSent> {
        if version(&self.backend, &self.object) < FINGERS_SINCE {
            return Err(NotSent::Older);
        }
        let distance = |by: f64| if by.is_finite() { fixed(by) } else { Argument::Fixed(i32::MAX) };
        self.ask(asks::FINGERS, [distance(dx), distance(dy)])
    }

    /// Has a mouse report that it moved by `dx` counts to the right and
    /// `dy` down. The window server refuses more than
    /// [`COUNTS_MOST`](crate::test_input::COUNTS_MOST) either way: the
    /// error `invalid` ends the connection.
    ///
    /// # Errors
    ///
    /// When the object is gone, or the window server speaks a version
    /// before the mouse.
    pub fn mouse(&self, dx: i32, dy: i32) -> Result<(), NotSent> {
        if version(&self.backend, &self.object) < MOUSE_SINCE {
            return Err(NotSent::Older);
        }
        self.ask(asks::MOUSE, [Argument::Int(dx), Argument::Int(dy)])
    }

    /// Says whether the test wants the windows' trees, which it does until
    /// it says so: while no test does, a window's program does not pay for
    /// describing itself, and [`TestInput::ask_tree`] finds no tree.
    ///
    /// # Errors
    ///
    /// As [`TestInput::fingers`].
    pub fn want_trees(&self, wanted: bool) -> Result<(), NotSent> {
        if version(&self.backend, &self.object) < FINGERS_SINCE {
            return Err(NotSent::Older);
        }
        self.ask(asks::TREES, [Argument::Uint(wanted.into())])
    }

    /// Asks how the screens' frames came since a test last asked. The
    /// answer is [`TestInput::take_frames`]'s.
    ///
    /// # Errors
    ///
    /// When the object is gone, or the window server speaks a version
    /// before the frames.
    pub fn ask_frames(&self) -> Result<(), NotSent> {
        if version(&self.backend, &self.object) < FRAMES_SINCE {
            return Err(NotSent::Older);
        }
        self.ask(asks::FRAMES, [])
    }

    /// The answer to [`TestInput::ask_frames`], once it came.
    pub fn take_frames(&self) -> Option<FramesSaid> {
        self.sees.0.lock().unwrap_or_else(PoisonError::into_inner).frames.take()
    }

    /// Sends the request `opcode` of version 3 with `args`.
    fn ask_text(
        &self,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, std::os::fd::RawFd>>,
    ) -> Result<(), NotSent> {
        if version(&self.backend, &self.object) < TEXT_INPUT_SINCE {
            return Err(NotSent::Older);
        }
        self.ask(opcode, args)
    }

    /// Sends the request `opcode` with `args`.
    fn ask(
        &self,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, std::os::fd::RawFd>>,
    ) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// Presses (`pressed`) or releases the key of the evdev code `code`.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn key(&self, code: u32, pressed: bool) -> Result<(), NotSent> {
        self.key_numbered(code, pressed.into())
    }

    /// Sends the key request with `pressed` as it is: a number that is
    /// neither 0 nor 1, or a code above 65535, is the protocol's
    /// `invalid` error, which ends the connection.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn key_numbered(&self, code: u32, pressed: u32) -> Result<(), NotSent> {
        self.ask(asks::KEY, [Argument::Uint(code), Argument::Uint(pressed)])
    }

    /// Types `typed` with the person's layout.
    ///
    /// # Errors
    ///
    /// When the object is gone. A character the layout has no key for
    /// ends the connection, with the protocol's `untypable` error.
    pub fn type_text(&self, typed: &str) -> Result<(), NotSent> {
        self.ask(asks::TYPE_TEXT, [text(typed)])
    }

    /// Moves the pointer to (`x`, `y`) in logical pixels.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn pointer_to(&self, x: f64, y: f64) -> Result<(), NotSent> {
        self.ask(asks::POINTER_TO, [fixed(x), fixed(y)])
    }

    /// Presses (`pressed`) or releases the pointer's button of the evdev
    /// code `code`.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn button(&self, code: u32, pressed: bool) -> Result<(), NotSent> {
        self.button_numbered(code, pressed.into())
    }

    /// Sends the button request with `pressed` as it is: a number that
    /// is neither 0 nor 1, or a code above 65535, is the protocol's
    /// `invalid` error, which ends the connection.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn button_numbered(&self, code: u32, pressed: u32) -> Result<(), NotSent> {
        self.ask(asks::BUTTON, [Argument::Uint(code), Argument::Uint(pressed)])
    }

    /// Turns the wheel of `axis` by `clicks`.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn scroll(&self, axis: Axis, clicks: i32) -> Result<(), NotSent> {
        self.scroll_numbered(axis as u32, clicks)
    }

    /// Turns the wheel of the axis numbered `axis`: a number that is
    /// none of [`Axis`] is the protocol's `bad_axis` error, which ends
    /// the connection.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn scroll_numbered(&self, axis: u32, clicks: i32) -> Result<(), NotSent> {
        self.ask(asks::SCROLL, [Argument::Uint(axis), Argument::Int(clicks)])
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    use sysapi::memory::MemoryFile;

    use super::*;

    fn window(number: u32, app_id: &str, title: &str) -> Message<ObjectId, OwnedFd> {
        let words = |words: &str| Argument::Str(Some(Box::new(CString::new(words).unwrap())));
        let args = [Argument::Uint(number), words(app_id), words(title)];
        Message {
            sender_id: ObjectId::null(),
            opcode: event::WINDOW,
            args: args.into_iter().collect(),
        }
    }

    fn plain(opcode: u16, args: &[u32]) -> Message<ObjectId, OwnedFd> {
        let args = args.iter().map(|number| Argument::Uint(*number));
        Message { sender_id: ObjectId::null(), opcode, args: args.collect() }
    }

    /// What the object says after it heard `events`, on a connection
    /// nothing answers.
    fn heard(events: Vec<Message<ObjectId, OwnedFd>>) -> WindowsSaid {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let sees = Arc::new(Sees::default());
        for event in events {
            assert!(sees.clone().event(&backend, event).is_none());
        }
        sees.0.lock().unwrap().said.clone()
    }

    #[test]
    fn the_windows_are_whole_at_the_done_that_ends_a_batch() {
        assert_eq!(heard(vec![window(1, "a", "A")]), WindowsSaid::default());
        let said =
            heard(vec![window(1, "a", "A"), plain(event::ACTIVE, &[1]), plain(event::DONE, &[])]);
        let expected = WindowSaid { number: 1, app_id: "a".into(), title: "A".into() };
        assert_eq!((said.windows, said.active, said.batches), (vec![expected], 1, 1));
    }

    #[test]
    fn a_window_that_is_told_again_is_renamed_and_a_closed_one_is_gone() {
        let said = heard(vec![
            window(1, "a", "A"),
            window(2, "b", "B"),
            plain(event::DONE, &[]),
            window(1, "a", "A, changed"),
            plain(event::CLOSED, &[2]),
            plain(event::ACTIVE, &[0]),
            plain(event::DONE, &[]),
        ]);
        let expected = WindowSaid { number: 1, app_id: "a".into(), title: "A, changed".into() };
        assert_eq!((said.windows, said.active, said.batches), (vec![expected], 0, 2));
    }

    fn tree_part(number: u32, piece: &str) -> Message<ObjectId, OwnedFd> {
        let piece = Argument::Str(Some(Box::new(CString::new(piece).unwrap())));
        Message {
            sender_id: ObjectId::null(),
            opcode: event::TREE_PART,
            args: [Argument::Uint(number), piece].into_iter().collect(),
        }
    }

    fn ended(number: u32, found: u32, at: (i32, i32)) -> Message<ObjectId, OwnedFd> {
        let args = [number, found].map(Argument::Uint).into_iter();
        Message {
            sender_id: ObjectId::null(),
            opcode: event::TREE,
            args: args.chain([Argument::Int(at.0), Argument::Int(at.1)]).collect(),
        }
    }

    /// What the object holds of trees after it heard `events`.
    fn trees_heard(events: Vec<Message<ObjectId, OwnedFd>>) -> Arc<Sees> {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let sees = Arc::new(Sees::default());
        for event in events {
            assert!(sees.clone().event(&backend, event).is_none());
        }
        sees
    }

    fn taken(sees: &Sees, number: u32) -> Option<Option<TreeSaid>> {
        sees.0.lock().unwrap().trees.remove(&number)
    }

    #[test]
    fn the_parts_of_a_tree_are_joined_at_the_event_that_ends_it() {
        let sees = trees_heard(vec![
            tree_part(3, "{\"root\":"),
            tree_part(4, "{}"),
            tree_part(3, "1}"),
            ended(3, 1, (40, -7)),
        ]);
        let tree = TreeSaid { json: "{\"root\":1}".to_owned(), at: (40, -7) };
        assert_eq!(taken(&sees, 3), Some(Some(tree)));
        // The other window's tree is not whole yet.
        assert_eq!(taken(&sees, 4), None);
        // An answer is given once.
        assert_eq!(taken(&sees, 3), None);
    }

    #[test]
    fn a_tree_in_a_file_is_as_much_of_it_as_the_event_says() {
        let file = |held: &str, size: u32| {
            let mut file = File::from(MemoryFile::new().unwrap().into_fd().unwrap());
            file.write_all(held.as_bytes()).unwrap();
            Message {
                sender_id: ObjectId::null(),
                opcode: event::TREE_FILE,
                args: [Argument::Uint(3), Argument::Fd(file.into()), Argument::Uint(size)]
                    .into_iter()
                    .collect(),
            }
        };
        let sees = trees_heard(vec![file("{\"root\":1} and more", 10), ended(3, 1, (40, -7))]);
        let tree = TreeSaid { json: "{\"root\":1}".to_owned(), at: (40, -7) };
        assert_eq!(taken(&sees, 3), Some(Some(tree)));
        // One that is shorter than it says is no tree.
        let sees = trees_heard(vec![file("{}", 10), ended(3, 1, (40, -7))]);
        assert_eq!(taken(&sees, 3), Some(None));
    }

    #[test]
    fn a_window_with_no_tree_is_answered_with_none() {
        let sees = trees_heard(vec![ended(9, 0, (0, 0))]);
        assert_eq!(taken(&sees, 9), Some(None));
    }

    #[test]
    fn a_tree_of_a_server_of_version_one_cannot_be_asked_for() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let object = ObjectId::null();
        let input = TestInput { backend, object, sees: Arc::new(Sees::default()) };
        assert_eq!(input.ask_tree(1), Err(NotSent::Older));
    }

    fn text_input_state(
        enabled: u32,
        surrounding: &str,
        cursor: i32,
    ) -> Message<ObjectId, OwnedFd> {
        let surrounding = Argument::Str(Some(Box::new(CString::new(surrounding).unwrap())));
        let args = [Argument::Uint(enabled), Argument::Uint(2), Argument::Uint(0x40)];
        Message {
            sender_id: ObjectId::null(),
            opcode: event::TEXT_INPUT_STATE,
            args: args.into_iter().chain([surrounding, Argument::Int(cursor)]).collect(),
        }
    }

    #[test]
    fn what_the_text_input_holds_is_what_the_last_event_said() {
        let sees = trees_heard(vec![text_input_state(1, "tea at four", 3)]);
        let said = sees.0.lock().unwrap().text_input.clone();
        let expected = TextInputSaid {
            enabled: true,
            purpose: 2,
            hints: 0x40,
            surrounding: "tea at four".to_owned(),
            cursor: 3,
        };
        assert_eq!(said, expected);
        let sees = trees_heard(vec![text_input_state(1, "tea", 3), text_input_state(0, "", 0)]);
        let said = sees.0.lock().unwrap().text_input.clone();
        assert_eq!(said, TextInputSaid { purpose: 2, hints: 0x40, ..TextInputSaid::default() });
    }

    #[test]
    fn what_an_older_server_does_not_know_is_not_sent() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let object = ObjectId::null();
        let input = TestInput { backend, object, sees: Arc::new(Sees::default()) };
        assert_eq!(input.compose("e", 0, 1), Err(NotSent::Older));
        assert_eq!(input.commit("é"), Err(NotSent::Older));
        assert_eq!(input.delete_around(1, 0), Err(NotSent::Older));
        assert_eq!(input.power(State::default()), Err(NotSent::Older));
        assert_eq!(input.fingers(0.0, 4.0), Err(NotSent::Older));
        assert_eq!(input.ask_frames(), Err(NotSent::Older));
        assert_eq!(input.mouse(1, 0), Err(NotSent::Older));
    }

    #[test]
    fn how_the_frames_came_is_taken_once() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let sees = Arc::new(Sees::default());
        let input = TestInput { backend, object: ObjectId::null(), sees: Arc::clone(&sees) };
        assert_eq!(input.take_frames(), None);
        assert!(sees.event(&input.backend, plain(event::FRAMES, &[60, 2, 7_500])).is_none());
        let said = FramesSaid { drawn: 60, late: 2, longest: Duration::from_micros(7_500) };
        assert_eq!(input.take_frames(), Some(said));
        assert_eq!(input.take_frames(), None);
    }

    #[test]
    fn an_event_of_a_later_version_is_left_alone() {
        let said = heard(vec![plain(77, &[1]), plain(event::DONE, &[])]);
        assert_eq!((said.windows.len(), said.batches), (0, 1));
    }
}
