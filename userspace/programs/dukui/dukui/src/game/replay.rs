// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a game was played, written down so that a test can play it again
//! ([`GameCanvas::recorded`](crate::GameCanvas::recorded) and
//! `TestFrame::replay`).
//!
//! A loop hears of the world only through its input and its frames. A debug
//! build of an app that `dukovo run` started writes both to a file in the
//! app's own data, from the loop's start: a line for each input and each
//! frame, before the loop has them, so that the frame in which it fails is
//! there. The same lines given to the same loop give the same game.
//!
//! The whole of it is kept and not its end alone. A loop holds its world in
//! any form it likes, so nobody but the loop could begin in the middle.
//!
//! The file holds JSON, an object to a line. It has the keys by their places
//! and nothing of what they type, and of a pen its place and its pressure.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};
use std::time::Duration;

use dukui_platform::Modifiers;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::PointerLock;
use super::frame::{FrameInput, InputEvent, Moment};
use crate::log;
use crate::style::Scheme;
use crate::time::FrameTime;
use crate::widget::{KeyCode, KeyPhase, PointerButton, PointerKind, PointerPhase, ScrollPhase};
use crate::window_tree::env::Direction;

/// The version of the file, which another version of DukUI may not read.
const FORMAT: u32 = 1;

/// The file of the loop that began last, and of the one before it.
pub(crate) const LAST: &str = "play.jsonl";
const BEFORE: &str = "play-before.jsonl";

/// The most that is written of one loop: hours at the keyboard, and a
/// quarter of an hour with a gaming mouse that never rests.
const MOST: u64 = 64 << 20;

/// Where the files go, once the app is one that writes them.
static FOLDER: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Has the loops made from here on be written down in `folder`.
#[cfg_attr(
    not(any(target_os = "radix", feature = "wayland", feature = "preview", test)),
    expect(dead_code, reason = "only an app that `dukovo` runs has its games written down")
)]
pub(crate) fn write_in(folder: PathBuf) {
    *FOLDER.write().unwrap_or_else(PoisonError::into_inner) = Some(folder);
}

#[cfg(test)]
thread_local! {
    /// The folder of the tests of this thread.
    pub(crate) static TEST_FOLDER: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// Where the files go, if the app writes them.
pub(crate) fn folder() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(folder) = TEST_FOLDER.with_borrow(Clone::clone) {
        return Some(folder);
    }
    FOLDER.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// A line of the file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    /// The first: the version, the loop's type and the input it is made
    /// from.
    Begins(u32, String, Value),
    /// The view gave another input.
    Input(Value),
    /// The view is another from the next frame on, or as the first one is.
    View(View),
    Frame(Frame),
}

/// What a loop reads of its view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct View {
    width: f64,
    height: f64,
    scale: f64,
    dark: bool,
    high_contrast: bool,
    reduce_motion: bool,
    #[serde(default)]
    right_to_left: bool,
    lock: Lock,
}

/// [`PointerLock`], which an app has no need to write down.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Lock {
    Free,
    Held,
    Refused,
}

/// A frame, with its times in nanoseconds on the frames' clock.
#[derive(Debug, Serialize, Deserialize)]
struct Frame {
    shown: u64,
    taken: u64,
    since: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    events: Vec<Event>,
}

/// An [`InputEvent`]. Its time is in nanoseconds.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    Key(KeyCode, KeyPhase, u8, u64),
    Pointer(Pointer),
    Scroll(Scroll),
    FocusGained,
    FocusLost,
    Leaving,
}

/// A pointer's event.
#[derive(Debug, Serialize, Deserialize)]
struct Pointer {
    kind: PointerKind,
    phase: PointerPhase,
    at: (f64, f64),
    /// The size of the view that got it, which a frame may have after.
    #[serde(default)]
    of: (f64, f64),
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    right_to_left: bool,
    time: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    by: (f64, f64),
    #[serde(default, skip_serializing_if = "is_zero")]
    raw: (f64, f64),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    button: Option<PointerButton>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<PointerButton>,
    #[serde(default, skip_serializing_if = "is_none_held")]
    keys: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pressure: Option<f32>,
    /// Where it was foretold to be, and at which microsecond.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    predicted: Vec<((f64, f64), u64)>,
}

/// A wheel's or a touchpad's scroll.
#[derive(Debug, Serialize, Deserialize)]
struct Scroll {
    at: (f64, f64),
    by: (f64, f64),
    precise: bool,
    phase: ScrollPhase,
    keys: u8,
    time: u64,
}

fn is_zero(by: &(f64, f64)) -> bool {
    *by == (0.0, 0.0)
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde hands a reference")]
fn is_none_held(keys: &u8) -> bool {
    *keys == 0
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

/// `time` in nanoseconds on the frames' clock.
fn since_start(time: FrameTime) -> u64 {
    nanos(time - FrameTime::at(0))
}

/// The modifiers as bits, the first field the lowest.
fn bits(held: Modifiers) -> u8 {
    let Modifiers { shift, control, alt, logo, alt_graph, caps_lock, num_lock } = held;
    let held = [shift, control, alt, logo, alt_graph, caps_lock, num_lock];
    held.into_iter().rev().fold(0, |bits, one| bits << 1 | u8::from(one))
}

impl From<&InputEvent> for Event {
    fn from(event: &InputEvent) -> Event {
        match event {
            InputEvent::Key(key) => {
                Event::Key(key.code(), key.phase(), bits(key.modifiers()), nanos(key.time()))
            }
            InputEvent::Pointer(pointer) => Event::Pointer(Pointer {
                kind: pointer.kind(),
                phase: pointer.phase(),
                at: (pointer.position().x, pointer.position().y),
                of: (pointer.size().width, pointer.size().height),
                right_to_left: pointer.direction() == Direction::RightToLeft,
                time: nanos(Duration::from_micros(pointer.time())),
                by: (pointer.movement().x, pointer.movement().y),
                raw: (pointer.raw_movement().x, pointer.raw_movement().y),
                button: pointer.button(),
                held: pointer.buttons().iter().collect(),
                keys: bits(pointer.modifiers()),
                pressure: pointer.pressure(),
                predicted: pointer
                    .predicted()
                    .iter()
                    .map(|sample| ((sample.position().x, sample.position().y), sample.time()))
                    .collect(),
            }),
            InputEvent::Scroll(scroll) => Event::Scroll(Scroll {
                at: (scroll.position().x, scroll.position().y),
                by: (scroll.delta().x, scroll.delta().y),
                precise: scroll.precise(),
                phase: scroll.phase(),
                keys: bits(scroll.modifiers()),
                time: nanos(scroll.time()),
            }),
            InputEvent::FocusGained => Event::FocusGained,
            InputEvent::FocusLost => Event::FocusLost,
            InputEvent::Leaving => Event::Leaving,
        }
    }
}

/// The file that a loop's play is written to.
#[derive(Debug)]
pub(crate) struct Writer {
    /// None once it is full, or could not be written.
    file: Option<File>,
    left: u64,
    view: Option<View>,
}

impl Writer {
    /// Begins the file of the loop of type `game`, made from `input`, in
    /// `folder`. The file of the loop before it is kept beside it.
    pub(crate) fn begin(folder: &Path, game: &str, input: Value) -> io::Result<Writer> {
        fs::create_dir_all(folder)?;
        let path = folder.join(LAST);
        // The first of an app has none before it.
        let _ = fs::rename(&path, folder.join(BEFORE));
        let file = File::create(&path)?;
        log::debug(format_args!(
            "how {game} is played is written to {}, for `TestFrame::replay`",
            path.display()
        ));
        let mut writer = Writer { file: Some(file), left: MOST, view: None };
        writer.write(&Line::Begins(FORMAT, game.to_owned(), input));
        Ok(writer)
    }

    /// The view gives the loop `input`.
    pub(crate) fn input(&mut self, input: Value) {
        self.write(&Line::Input(input));
    }

    /// The loop is about to draw the frame of `input` and `moment`.
    pub(crate) fn frame(&mut self, input: &FrameInput, moment: &Moment) {
        let view = View::of(input, moment);
        if self.view.as_ref() != Some(&view) {
            self.write(&Line::View(view.clone()));
            self.view = Some(view);
        }
        self.write(&Line::Frame(Frame {
            shown: since_start(moment.shown_at),
            taken: since_start(moment.taken_at),
            since: nanos(moment.since_last),
            events: input.events().iter().map(Event::from).collect(),
        }));
    }

    /// Writes `line` at once, as the loop may end the process next.
    fn write(&mut self, line: &Line) {
        let Some(file) = &mut self.file else { return };
        let written = serde_json::to_vec(line).map_err(io::Error::from).and_then(|mut line| {
            line.push(b'\n');
            self.left =
                self.left.checked_sub(line.len() as u64).ok_or(io::ErrorKind::FileTooLarge)?;
            file.write_all(&line)
        });
        if let Err(error) = written {
            log::debug(format_args!("no more of the game is written down: {error}"));
            self.file = None;
        }
    }
}

impl View {
    fn of(input: &FrameInput, moment: &Moment) -> View {
        View {
            width: moment.size.width,
            height: moment.size.height,
            scale: moment.scale,
            dark: moment.theme.scheme() == Scheme::Dark,
            high_contrast: moment.theme.high_contrast(),
            reduce_motion: moment.theme.reduce_motion(),
            right_to_left: moment.theme.right_to_left(),
            lock: match input.pointer_lock() {
                PointerLock::Free => Lock::Free,
                PointerLock::Held => Lock::Held,
                PointerLock::Refused => Lock::Refused,
            },
        }
    }
}

#[cfg(feature = "testing")]
pub(crate) use read::{Next, Reader, Seen};

#[cfg(feature = "testing")]
mod read;
