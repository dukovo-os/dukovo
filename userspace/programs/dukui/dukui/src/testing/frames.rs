// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's render thread for a window a test opened itself, beside the
//! one an app's own window has: `dukui-test frames` and the boot test
//! `dukui-frames` draw through it, and read its frame timeline.
//!
//! The test's thread is the UI thread: it hands each frame over with
//! [`Frames::frame`], passes on what the platform told it of a window's
//! drawing with [`Frames::told`], and reads what the render thread did
//! with [`Frames::heard`] once the render thread calls its `wake`.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use dukui_platform::{Event, Presenter, WindowId};
use dukui_render::layer::{Change, LayerId, Property};
use dukui_render::scene::Scene;

use crate::render::{Frame, Note, Record, RenderThread, Report};

/// What the render thread did that a test reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// These motions of the window's layers arrived.
    Settled(WindowId, Vec<(LayerId, Property)>),
    /// The hidden window's spare buffer was made at a hint and holds the
    /// shown frame (`true`), or went as its show did not come (`false`).
    Spare(WindowId, bool),
    /// Drawing the window failed, and why; with no window, the render
    /// thread failed, and ended.
    Failed(Option<WindowId>, String),
    /// The window server is gone, and the render thread ended.
    Gone,
}

/// The render thread, driven by a test.
#[derive(Debug)]
pub struct Frames {
    thread: RenderThread,
    heard: Arc<Mutex<VecDeque<Heard>>>,
}

impl Frames {
    /// Starts the render thread, presenting through `presenter`. It calls
    /// `wake`, on its own thread, when it has something for
    /// [`Frames::heard`].
    ///
    /// # Errors
    ///
    /// When the thread cannot be started.
    pub fn start(
        presenter: Box<dyn Presenter>,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Frames> {
        let heard = Arc::new(Mutex::new(VecDeque::new()));
        let tell = {
            let heard = Arc::clone(&heard);
            move |report: Report| {
                let said = match report {
                    Report::Settled { window, arrived, .. } => Heard::Settled(
                        window,
                        arrived.iter().map(|arrived| (arrived.layer, arrived.property)).collect(),
                    ),
                    Report::Spare(window, made) => Heard::Spare(window, made),
                    Report::Failed(window, why) => Heard::Failed(window, why),
                    Report::Gone => Heard::Gone,
                    // A test's scroll layers record all their rows, and it
                    // hands over no loop.
                    Report::Wants(..) | Report::Sent(..) => return,
                    // Only the inspector asks, and the calls of clients.
                    Report::Weighed(_) | Report::Drawn(..) => return,
                };
                lock(&heard).push_back(said);
                wake();
            }
        };
        let thread = RenderThread::start(presenter, Box::new(tell))?;
        Ok(Frames { thread, heard })
    }

    /// Hands over the UI thread's frame of `window`: `size` pixels at
    /// `scale` pixels a point, its base if it changed (all of it), the
    /// changes to its layers, and the configure it answers, if one.
    pub fn frame(
        &self,
        window: WindowId,
        (size, scale): ((u16, u16), f64),
        base: Option<Arc<Scene>>,
        changes: Vec<Change>,
        configure: Option<u32>,
    ) {
        let now = sysapi::time::monotonic_ns();
        let mut frame = Frame::new(size, scale, (now, now));
        frame.base = base.map(|scene| (scene, None));
        frame.changes = changes;
        frame.configure = configure;
        self.thread.put(window, frame);
    }

    /// Passes on what the platform told the UI thread of a window's
    /// drawing: a configure's state, how frames are timed, and a show
    /// foretold or canceled. Any other event is not the render thread's.
    pub fn told(&self, event: &Event) {
        let note = match event {
            Event::Configure { window, state, serial, .. } => Note::State(*window, *state, *serial),
            Event::Timing { window, timing } => Note::Timing(*window, *timing),
            Event::AboutToShow(window) => Note::AboutToShow(*window),
            Event::ShowCanceled(window) => Note::ShowCanceled(*window),
            _ => return,
        };
        self.thread.note(note);
    }

    /// The UI thread closed `window`.
    pub fn closed(&self, window: WindowId) {
        self.thread.note(Note::Closed(window));
    }

    /// What the render thread did since this was last asked, in turn.
    #[must_use]
    pub fn heard(&self) -> Vec<Heard> {
        lock(&self.heard).drain(..).collect()
    }

    /// The recent frames of `window`, oldest first.
    #[must_use]
    pub fn timeline(&self, window: WindowId) -> Vec<Record> {
        self.thread.timeline(window)
    }
}

/// What the render thread did, whole after any panic: each change to it
/// is one call that cannot unwind part way.
fn lock(heard: &Mutex<VecDeque<Heard>>) -> std::sync::MutexGuard<'_, VecDeque<Heard>> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dukui_platform::{Headless, Platform, Size, WindowOptions, WindowState};

    use super::*;

    #[test]
    fn a_test_s_frame_is_drawn_and_its_hints_heard() {
        let mut screen = Headless::with_scale(1.0);
        let options =
            WindowOptions { size: Size { width: 64, height: 48 }, ..WindowOptions::default() };
        let window = screen.open(&options).unwrap();
        let frames = Frames::start(screen.presenter().unwrap(), || {}).unwrap();
        for event in screen.events() {
            frames.told(&event);
        }
        frames.frame(window, ((64, 48), 1.0), Some(Arc::new(Scene::new(1.0))), Vec::new(), None);
        let drawn = (0..2_000).any(|_| {
            std::thread::sleep(Duration::from_millis(1));
            frames.timeline(window).len() == 1
        });
        assert!(drawn);
        screen.tick(Duration::from_nanos(sysapi::time::monotonic_ns()));
        let hidden = WindowState { suspended: true, ..WindowState::default() };
        frames.told(&Event::Configure {
            window,
            size: None,
            state: hidden,
            scale: 1.0,
            serial: None,
        });
        frames.told(&Event::AboutToShow(window));
        let mut heard = Vec::new();
        for _ in 0..2_000 {
            heard.extend(frames.heard());
            if !heard.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(heard, [Heard::Spare(window, true)]);
        frames.closed(window);
    }
}
