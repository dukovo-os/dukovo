// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window server's part of a capture in a test (section 23.2 of the
//! design): its picker, a source whose pattern moves with each frame, its
//! Stop, and the tokens it knows.
//!
//! It keeps the window server's rules: an app has two frames at the most, a
//! token counts once, and Stop forgets it. A picker that waits shows in what
//! the app asked ([`TestApp::answer_capture`] says when there is none).

use dukui_platform::Event;
use dukui_platform::capture::pretend::{self, Asked, Source};
use dukui_platform::capture::{Kind, Reason, Told, Wants};
#[cfg(test)]
use dukui_platform::headless::ColorAsked;

use super::TestApp;
use super::app::Engine;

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
        match self {
            CaptureChoice::Window(title) => Some(Source::new(Kind::Window, title)),
            CaptureChoice::Screen => Some(Source::new(Kind::Screen, "")),
            CaptureChoice::Area(width, height) => {
                let size = ((*width).max(1), (*height).max(1));
                Some(Source { size, ..Source::new(Kind::Area, "") })
            }
            CaptureChoice::Canceled => None,
        }
    }
}

/// The captures of a test's window server.
#[derive(Default)]
pub(super) struct Captures {
    of: pretend::Captures,
    /// The numbers of the requests that were answered.
    answered: Vec<u32>,
}

impl Engine {
    fn tell_of_capture(&mut self, id: u32, told: Told) {
        self.host.platform_mut().push(Event::Capture { id, told });
    }

    /// The oldest capture that the app asked for and nobody answered.
    fn capture_asked(&mut self, is: impl Fn(&Wants) -> bool) -> Option<Asked> {
        let answered = self.captures.answered.clone();
        let waits = |asked: &&Asked| {
            !answered.contains(&asked.id) && !asked.end.is_stopped() && is(&asked.wants)
        };
        let asked = self.host.platform_mut().captures().iter().find(waits).cloned()?;
        self.captures.answered.push(asked.id);
        Some(asked)
    }

    fn tell_of_captures(&mut self, told: Vec<(u32, Told)>) {
        for (id, told) in told {
            self.tell_of_capture(id, told);
        }
    }

    /// Ends every capture for `reason`, and forgets the tokens. Returns
    /// whether there was any.
    fn end_captures(&mut self, reason: Reason) -> bool {
        let told = self.captures.of.end(reason);
        let any = !told.is_empty();
        self.tell_of_captures(told);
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
                let engine = self.engine_mut();
                let told = engine.captures.of.begin(asked, source, engine.advanced);
                engine.tell_of_captures(told);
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
        let told = engine.captures.of.go_on(engine.advanced, false);
        engine.tell_of_captures(told);
    }

    /// Goes on with what the app's tokens stand for. Returns whether the app
    /// is to turn again for one.
    pub(super) fn restore_captures(&mut self) -> bool {
        let engine = self.engine_mut();
        let Some(asked) = engine.capture_asked(|wants| matches!(wants, Wants::Again { .. })) else {
            return false;
        };
        let told = engine.captures.of.again(asked, engine.advanced);
        engine.tell_of_captures(told);
        true
    }
}

#[cfg(test)]
impl TestApp {
    /// What the app asked the window server to capture, in order.
    pub(crate) fn captures_asked(&mut self) -> Vec<Asked> {
        self.start();
        self.engine_mut().host.platform_mut().captures().to_vec()
    }

    /// The colors the app had the person point at, in order.
    pub(crate) fn colors_asked(&mut self) -> Vec<ColorAsked> {
        self.start();
        self.engine_mut().host.platform_mut().colors().to_vec()
    }
}
