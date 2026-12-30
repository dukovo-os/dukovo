// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reads a game that was written down ([`super`]) back, for a test that
//! plays it.

use std::fs;
use std::path::Path;
use std::time::Duration;

use dukui_platform::{Look, Modifiers};
use serde_json::Value;

use super::{Event, FORMAT, Frame, Line, Lock, Pointer, View};
use crate::game::PointerLock;
use crate::game::frame::InputEvent;
use crate::layout::{Point, Size, Vector};
use crate::style::Scheme;
use crate::testing::{Direction, KeyboardLayout, key_at};
use crate::time::FrameTime;
use crate::widget::{
    KeyCode, KeyEvent, KeyPhase, KeySet, PointerEvent, PointerPhase, PointerSample, ScrollDelta,
};

/// The modifiers of [`bits`].
fn modifiers(bits: u8) -> Modifiers {
    let held = |place: u8| bits & 1 << place != 0;
    Modifiers {
        shift: held(0),
        control: held(1),
        alt: held(2),
        logo: held(3),
        alt_graph: held(4),
        caps_lock: held(5),
        num_lock: held(6),
    }
}

/// A key's event at the place `code`, with nothing held but `modifiers`.
fn key(code: KeyCode, phase: KeyPhase, modifiers: Modifiers, time: Duration) -> KeyEvent {
    if phase == KeyPhase::Cancel {
        return KeyEvent::cancel(code, KeySet::default(), time);
    }
    let key = dukui_platform::KeyEvent {
        pressed: phase != KeyPhase::Up,
        repeat: phase == KeyPhase::Repeat,
        modifiers,
        time,
        ..key_at(code, KeyboardLayout::Us)
    };
    KeyEvent::new(&key, KeySet::default())
}

impl Event {
    /// The event again. A key is the one a keyboard for the United States
    /// has at its place.
    fn into_input(self, keys: &mut KeySet) -> InputEvent {
        let event = match self {
            Event::Key(code, phase, held, time) => {
                InputEvent::Key(key(code, phase, modifiers(held), Duration::from_nanos(time)))
            }
            Event::Pointer(pointer) => InputEvent::Pointer(pointer.into_event()),
            Event::Scroll(scroll) => InputEvent::Scroll(
                ScrollDelta::new(
                    Point::new(scroll.at.0, scroll.at.1),
                    Vector::new(scroll.by.0, scroll.by.1),
                    scroll.precise,
                    scroll.phase,
                    Duration::from_nanos(scroll.time),
                )
                .with_modifiers(modifiers(scroll.keys)),
            ),
            Event::FocusGained => InputEvent::FocusGained,
            Event::FocusLost => InputEvent::FocusLost,
            Event::Leaving => InputEvent::Leaving,
        };
        event.hold(keys);
        match event {
            InputEvent::Key(key) => InputEvent::Key(key.holding(keys.clone())),
            event => event,
        }
    }
}

impl Pointer {
    fn into_event(self) -> PointerEvent {
        let at = Point::new(self.at.0, self.at.1);
        let by = Vector::new(self.by.0, self.by.1);
        let raw = Vector::new(self.raw.0, self.raw.1);
        let time = Duration::from_nanos(self.time);
        let direction = direction(self.right_to_left);
        let mut event = PointerEvent::builder(self.kind, self.phase, at, time)
            .with_modifiers(modifiers(self.keys))
            .with_movement(by, raw)
            .with_pen(self.pressure, None, None, None);
        event.is_for(Size::new(self.of.0, self.of.1), direction);
        let event = match self.button {
            Some(button) => event.of_button(button, &self.held),
            None => event.with_buttons(&self.held),
        };
        if self.phase != PointerPhase::Move {
            return event;
        }
        let sample = PointerSample::new(at, event.time()).moved(by);
        let predicted = self.predicted.into_iter();
        let predicted =
            predicted.map(|((x, y), time)| PointerSample::new(Point::new(x, y), time)).collect();
        event.with_samples(vec![sample], predicted)
    }
}

fn direction(right_to_left: bool) -> Direction {
    if right_to_left { Direction::RightToLeft } else { Direction::LeftToRight }
}

/// What the view is from a frame on.
pub(crate) struct Seen {
    pub(crate) size: Size,
    pub(crate) scale: f64,
    pub(crate) look: Look,
    pub(crate) direction: Direction,
    pub(crate) lock: PointerLock,
}

impl From<View> for Seen {
    fn from(view: View) -> Seen {
        let scheme = match (view.high_contrast, view.dark) {
            (true, _) => Scheme::HighContrast,
            (false, true) => Scheme::Dark,
            (false, false) => Scheme::Light,
        };
        Seen {
            size: Size::new(view.width, view.height),
            scale: view.scale,
            look: Look { scheme, reduce_motion: view.reduce_motion, ..Look::default() },
            direction: direction(view.right_to_left),
            lock: match view.lock {
                Lock::Free => PointerLock::Free,
                Lock::Held => PointerLock::Held,
                Lock::Refused => PointerLock::Refused,
            },
        }
    }
}

/// What a file says next.
pub(crate) enum Next {
    Input(Value),
    View(Seen),
    /// A frame that shows at the first time, whose input was taken at the
    /// second, the third after the one before it.
    Frame(FrameTime, FrameTime, Duration, Vec<InputEvent>),
}

/// A file that is played.
#[derive(Debug)]
pub(crate) struct Reader {
    lines: std::vec::IntoIter<Line>,
    /// The keys held at the last frame.
    pub(crate) keys: KeySet,
}

impl Reader {
    /// The file at `path`, of the loop of type `game`, and the input it
    /// begins with.
    pub(crate) fn open(path: &Path, game: &str) -> Result<(Reader, Value), String> {
        let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
        // A loop that ended its process may have left half a line.
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        let lines = whole.lines().enumerate().map(|(index, line)| {
            serde_json::from_str(line).map_err(|why| format!("line {}: {why}", index + 1))
        });
        let mut lines = lines.collect::<Result<Vec<Line>, String>>()?.into_iter();
        match lines.next() {
            Some(Line::Begins(FORMAT, of, input)) if of == game => {
                Ok((Reader { lines, keys: KeySet::default() }, input))
            }
            Some(Line::Begins(FORMAT, of, _)) => Err(format!("it is of {of}, not of {game}")),
            Some(Line::Begins(format, ..)) => {
                Err(format!("it is of version {format}, and this DukUI reads version {FORMAT}"))
            }
            _ => Err("no game was written down in it".to_owned()),
        }
    }

    /// What comes next, until all of it was played.
    pub(crate) fn next(&mut self) -> Option<Next> {
        Some(match self.lines.next()? {
            Line::Input(input) | Line::Begins(_, _, input) => Next::Input(input),
            Line::View(view) => Next::View(view.into()),
            Line::Frame(Frame { shown, taken, since, events }) => {
                let keys = &mut self.keys;
                let events = events.into_iter().map(|event| event.into_input(keys)).collect();
                let since = Duration::from_nanos(since);
                Next::Frame(FrameTime::at(shown), FrameTime::at(taken), since, events)
            }
        })
    }
}
