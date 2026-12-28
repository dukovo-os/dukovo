// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window server's part of a capture in a test (section 23.2 of the
//! design): its picker, a source whose pattern moves with each frame, its
//! Stop, and the tokens it knows.
//!
//! It keeps the window server's rules: an app has two frames at the most, a
//! token counts once, and Stop forgets it. A picker that waits shows in what
//! the app asked ([`TestApp::answer_capture`] says when there is none).

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use dukui_platform::Event;
use dukui_platform::capture::{
    Asks, Frame, How, Kind, Memory, Pointer, Reason, SharedMemory, Told, Wants,
};
use dukui_platform::headless::Capturing;

use super::TestApp;
use super::app::Engine;

/// How many bytes a pixel has.
const PIXEL: usize = 4;

/// The side of the pattern's squares, in pixels, and how far they move with
/// each frame.
const SQUARE: u32 = 16;
const STEP: u32 = 4;

/// What the person does on the system's picker, for
/// [`TestApp::answer_capture`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CaptureChoice {
    /// They pick the window with this title.
    Window(String),
    /// They pick a screen.
    Screen,
    /// They mark a part of a screen, so many pixels wide and high.
    Area(u32, u32),
    /// They close the picker.
    Canceled,
}

impl CaptureChoice {
    /// They pick the window with the title `title`, whose pattern has colors
    /// of its own.
    #[must_use]
    pub fn window(title: impl Into<String>) -> CaptureChoice {
        CaptureChoice::Window(title.into())
    }

    /// What it is to the window server, unless the picker was closed.
    fn source(&self) -> Option<Source> {
        let of = |kind, name: &str, size| Some(Source { kind, name: name.to_owned(), size });
        match self {
            CaptureChoice::Window(title) => of(Kind::Window, title, (320, 200)),
            CaptureChoice::Screen => of(Kind::Screen, "", (640, 360)),
            CaptureChoice::Area(width, height) => {
                of(Kind::Area, "", ((*width).max(1), (*height).max(1)))
            }
            CaptureChoice::Canceled => None,
        }
    }
}

/// What is captured.
#[derive(Clone, Debug)]
struct Source {
    kind: Kind,
    name: String,
    size: (u32, u32),
}

impl Source {
    /// Draws its `count`th frame: squares in two colors of its own, which
    /// move to the left.
    fn draw(&self, count: u32) -> Vec<u8> {
        // The name in 32 bits, by FNV-1a, so each has its colors.
        let hash = |hash: u32, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        let [one, two, three, four] = self.name.bytes().fold(0x811c_9dc5, hash).to_le_bytes();
        let inks = [[one | 128, two, three, 255], [two, three | 128, four, 255]];
        let (width, height) = self.size;
        let ink = |x: u32, y: u32| {
            inks[((x + count.wrapping_mul(STEP)) / SQUARE + y / SQUARE) as usize % inks.len()]
        };
        (0..height).flat_map(|y| (0..width).flat_map(move |x| ink(x, y))).collect()
    }
}

/// The two buffers of a capture.
struct Buffers(Mutex<Vec<u8>>);

impl fmt::Debug for Buffers {
    /// Not the pixels, of which there are many.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Buffers").finish_non_exhaustive()
    }
}

impl Memory for Buffers {
    fn read(&self, into: &mut [u8], from: u64) -> io::Result<()> {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let from = usize::try_from(from).map_err(io::Error::other)?;
        let asked = from.checked_add(into.len()).and_then(|to| bytes.get(from..to));
        into.copy_from_slice(asked.ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    }
}

/// The captures of a test's window server.
#[derive(Default)]
pub(super) struct Captures {
    /// Those of which frames come.
    running: Vec<Running>,
    /// What each token that still counts stands for.
    tokens: BTreeMap<String, Source>,
    /// How many tokens were given.
    given: u64,
    /// The numbers of the requests that were answered.
    answered: Vec<u32>,
}

struct Running {
    asked: Capturing,
    source: Source,
    buffers: Arc<Buffers>,
    /// The frame that the app has in each buffer.
    with_app: [Option<u32>; 2],
    /// How many frames there were.
    count: u32,
}

impl Running {
    /// Draws the next frame at `time_ns`, if the app left a buffer free, and
    /// returns what the app is told of it.
    fn next(&mut self, time_ns: u64) -> Vec<Told> {
        let released = self.asked.take_released();
        for with_app in &mut self.with_app {
            with_app.take_if(|number| released.contains(number));
        }
        let Some(at) = self.with_app.iter().position(Option::is_none) else { return Vec::new() };
        self.count += 1;
        self.with_app[at] = Some(self.count);
        let pixels = self.source.draw(self.count);
        let offset = at * pixels.len();
        let mut bytes = self.buffers.0.lock().unwrap_or_else(PoisonError::into_inner);
        bytes[offset..offset + pixels.len()].copy_from_slice(&pixels);
        let (width, height) = self.source.size;
        let mut told = vec![Told::Changed([0, 0, width, height])];
        let pointer = match &self.asked.wants {
            Wants::Pick(Asks { pointer, .. }) | Wants::Again { pointer, .. } => *pointer,
        };
        if pointer == Pointer::Beside {
            told.push(Told::Pointer(Some((self.count.cast_signed(), 0))));
        }
        told.push(Told::Frame(Frame {
            number: self.count,
            offset: u32::try_from(offset).unwrap_or(u32::MAX),
            size: self.source.size,
            stride: width * PIXEL as u32,
            time_ns,
        }));
        told
    }
}

impl Engine {
    fn tell_of_capture(&mut self, id: u32, told: Told) {
        self.host.platform_mut().push(Event::Capture { id, told });
    }

    /// The oldest capture that the app asked for and nobody answered.
    fn capture_asked(&mut self, is: impl Fn(&Wants) -> bool) -> Option<Capturing> {
        let answered = self.captures.answered.clone();
        let waits = |asked: &&Capturing| {
            !answered.contains(&asked.id) && !asked.is_stopped() && is(&asked.wants)
        };
        let asked = self.host.platform_mut().captures().iter().find(waits).cloned()?;
        self.captures.answered.push(asked.id);
        Some(asked)
    }

    /// Begins the capture `asked` of `source`, with its first frame.
    fn begin_capture(&mut self, asked: Capturing, source: Source) {
        let id = asked.id;
        let one = matches!(&asked.wants, Wants::Pick(Asks { how: How::Picture, .. }));
        let mut token = String::new();
        if !one {
            self.captures.given += 1;
            token = format!("{:064x}", self.captures.given);
            self.captures.tokens.insert(token.clone(), source.clone());
        }
        self.tell_of_capture(id, Told::Chosen { source: source.kind, token });
        let (width, height) = source.size;
        let bytes = vec![0; 2 * width as usize * height as usize * PIXEL];
        let buffers = Arc::new(Buffers(Mutex::new(bytes)));
        self.tell_of_capture(id, Told::Memory(SharedMemory(buffers.clone())));
        let mut running = Running { asked, source, buffers, with_app: [None; 2], count: 0 };
        for told in running.next(self.advanced) {
            self.tell_of_capture(id, told);
        }
        if one {
            self.tell_of_capture(id, Told::Ended(Reason::Done));
        } else {
            self.captures.running.push(running);
        }
    }

    /// Ends every capture for `reason`, and forgets the tokens. Returns
    /// whether there was any.
    fn end_captures(&mut self, reason: Reason) -> bool {
        self.captures.tokens.clear();
        let running = std::mem::take(&mut self.captures.running);
        let mut any = false;
        for running in running.into_iter().filter(|running| !running.asked.is_stopped()) {
            any = true;
            self.tell_of_capture(running.asked.id, Told::Ended(reason));
        }
        any
    }

    /// The window server ended, and its captures with it.
    pub(super) fn forget_captures(&mut self) {
        self.captures = Captures::default();
    }
}

impl TestApp {
    /// Answers the picker that the app's `cx.capture` shows, as the person
    /// does. What they pick is a test's own: its pattern moves with each
    /// frame, and is another for each window's title. There is one frame at
    /// once, and one more with each [`advance`](TestApp::advance) for which
    /// the app left room. A screenshot has its one. What a token stands for
    /// is captured again with no picker, so there is nothing to answer.
    ///
    /// The person is asked first whether the app may capture at all, which
    /// [`TestApp::answer_permission`] or [`TestApp::when_asked`] answers.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # use dukui::testing::{CaptureChoice, Role, TestApp};
    /// # fn test(app: &mut TestApp) {
    /// app.when_asked(PermissionKind::ScreenCapture, PermissionState::GrantedOnce);
    /// app.click(Role::Button, "Share a window");
    /// app.answer_capture(CaptureChoice::window("Notes"));
    /// app.stop_capture();
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If no picker shows, or the app does not have the person pick such a
    /// thing.
    #[track_caller]
    #[allow(clippy::needless_pass_by_value, reason = "the design passes the answer itself")]
    pub fn answer_capture(&mut self, choice: CaptureChoice) {
        self.start();
        let asked = self.engine_mut().capture_asked(|wants| matches!(wants, Wants::Pick(_)));
        let asked = asked.expect(
            "no picker shows: the app asked for no capture, or the person did not allow it one",
        );
        let Wants::Pick(asks) = &asked.wants else { return };
        match choice.source() {
            Some(source) => {
                assert!(
                    asks.sources.contains(&source.kind),
                    "the app has the person pick from {:?} alone, not {choice:?}",
                    asks.sources
                );
                self.engine_mut().begin_capture(asked, source);
            }
            None => self.engine_mut().tell_of_capture(asked.id, Told::Ended(Reason::Canceled)),
        }
        self.settle();
    }

    /// The person presses the system's Stop: every capture of the app ends.
    ///
    /// # Panics
    ///
    /// If the app captures nothing, so that nothing shows a Stop.
    #[track_caller]
    pub fn stop_capture(&mut self) {
        self.start();
        assert!(self.engine_mut().end_captures(Reason::Stopped), "the app captures nothing");
        self.settle();
    }

    /// The person took the permission back, which ends what is captured.
    pub(super) fn take_captures_back(&mut self) {
        self.engine_mut().end_captures(Reason::TakenBack);
    }

    /// Has each capture show its next frame, where the app left room for one.
    pub(super) fn move_captures(&mut self) {
        let Some(engine) = &mut self.engine else { return };
        let mut running = std::mem::take(&mut engine.captures.running);
        running.retain(|running| !running.asked.is_stopped());
        for running in &mut running {
            for told in running.next(engine.advanced) {
                engine.tell_of_capture(running.asked.id, told);
            }
        }
        engine.captures.running = running;
    }

    /// Goes on with what the app's tokens stand for. Returns whether the app
    /// is to turn again for one.
    pub(super) fn restore_captures(&mut self) -> bool {
        let engine = self.engine_mut();
        let Some(asked) = engine.capture_asked(|wants| matches!(wants, Wants::Again { .. })) else {
            return false;
        };
        let Wants::Again { token, .. } = &asked.wants else { return false };
        match engine.captures.tokens.remove(token) {
            Some(source) => engine.begin_capture(asked, source),
            None => engine.tell_of_capture(asked.id, Told::Ended(Reason::Gone)),
        }
        true
    }
}

#[cfg(test)]
impl TestApp {
    /// What the app asked the window server to capture, in order.
    pub(crate) fn captures_asked(&mut self) -> Vec<Capturing> {
        self.start();
        self.engine_mut().host.platform_mut().captures().to_vec()
    }
}
