// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a test types into a text control other than by its keys (section
//! 23.2 of the design): the input method's composition, its commit and
//! its deletion around the caret; the primary selection, which a middle
//! click pastes; and the names the Undo and Redo items read.
//!
//! The input method works on what the window told the platform of the
//! focused text control, on the window or the popup it is in, as on
//! windowd: a test that composes with no text control in focus fails, as
//! the input method would have nothing to compose into.

use dukui_platform::TextInputEvent;

use super::TestApp;
use crate::clipboard::ClipboardData;

impl TestApp {
    /// Has the input method show `text` as its composition in the focused
    /// text control, in place of the one before, as a person typing
    /// Japanese or Chinese sees it before they commit; an empty `text`
    /// ends the composition.
    ///
    /// # Panics
    ///
    /// When no text control has the focus.
    pub fn compose(&mut self, text: &str) {
        self.input_method(TextInputEvent::Compose { text: text.to_owned(), cursor: None });
    }

    /// Has the input method commit `text` to the focused text control, in
    /// place of its composition.
    ///
    /// # Panics
    ///
    /// When no text control has the focus.
    pub fn commit(&mut self, text: &str) {
        self.input_method(TextInputEvent::Commit(text.to_owned()));
    }

    /// Has the input method delete text around the selection of the
    /// focused text control, as one that corrects a word does: `before`
    /// bytes before it and `after` bytes after it, counted in UTF-8 as the
    /// input method counts them.
    ///
    /// # Panics
    ///
    /// When no text control has the focus.
    pub fn delete_around(&mut self, before: usize, after: usize) {
        self.input_method(TextInputEvent::DeleteAround { before, after });
    }

    /// What the Undo item reads, as a person reads it: "Undo Typing" for
    /// the next step, or "Undo" alone when there is none.
    pub fn undo_label(&mut self) -> String {
        self.settle_work();
        super::found::as_read(&self.engine().host.undo_label(false))
    }

    /// What the Redo item reads, as a person reads it: "Redo Typing" for
    /// the next step, or "Redo" alone when there is none.
    pub fn redo_label(&mut self) -> String {
        self.settle_work();
        super::found::as_read(&self.engine().host.undo_label(true))
    }

    /// Whether the window asks for the desktop's keys too, as it does while
    /// a `next_keys` waits in it.
    pub fn holds_keys(&mut self) -> bool {
        self.start();
        let engine = self.engine_mut();
        let window = engine.window();
        engine.host.platform_mut().holds_keys(window)
    }

    /// The text of the primary selection, which the app offers as the
    /// person selects while middle-click paste is on; `None` when it holds
    /// none.
    pub fn primary_selection(&mut self) -> Option<String> {
        self.settle_work();
        let offer = self.engine().host.platform().memory_primary_selection().contents()?;
        ClipboardData::from_offer(&offer).as_text().map(str::to_owned)
    }

    /// Puts `text` in the primary selection, as another program's
    /// selection, which a middle click pastes while middle-click paste is
    /// on.
    pub fn offer_primary_selection(&mut self, text: &str) {
        self.start();
        let primary = self.engine().host.platform().memory_primary_selection();
        primary.put(ClipboardData::text(text).offer());
    }

    /// Turns the person's middle-click paste on or off; it is off until a
    /// test turns it on, as it is on a new desktop.
    pub fn set_middle_click_paste(&mut self, on: bool) {
        self.start();
        self.engine_mut().host.platform_mut().set_middle_click_paste(on);
    }

    /// Hands `event` to the window as the input method's, and lets the
    /// window handle it.
    fn input_method(&mut self, event: TextInputEvent) {
        self.settle_work();
        let engine = self.engine_mut();
        // The field is told on the window or the surface it is in.
        let windows = std::iter::once(engine.window()).chain(engine.host.shown().surface_windows());
        let platform = engine.host.platform();
        let window = windows
            .into_iter()
            .find(|window| platform.text_input(*window).is_some())
            .unwrap_or(engine.window());
        let told = engine.host.platform_mut().push_text_input(window, event);
        assert!(told, "no text control has the focus for the input method to type into");
        self.settle_work();
    }

    /// What the window last told the input method of its focused text
    /// control; `None` while no text control has the focus.
    #[cfg(test)]
    pub(crate) fn told_text_input(&mut self) -> Option<dukui_platform::TextInputState> {
        self.settle_work();
        let engine = self.engine();
        engine.host.platform().text_input(engine.window()).cloned()
    }

    /// Where the window last told the platform its focus and its text
    /// cursor are, for a magnifier.
    #[cfg(test)]
    pub(crate) fn told_spots(&mut self) -> dukui_platform::Spots {
        self.settle_work();
        let engine = self.engine();
        engine.host.platform().spots(engine.window())
    }

    /// How many times the window told where its focus and text cursor
    /// are, once what it was doing settled.
    #[cfg(test)]
    pub(crate) fn times_spots_told(&mut self) -> usize {
        self.settle_work();
        self.engine().host.platform().spots_told()
    }

    /// Configures the window at `scale` pixels to a point, as windowd does
    /// when it moves to a screen of that scale, and lets it settle.
    #[cfg(test)]
    pub(crate) fn set_scale(&mut self, scale: f64) {
        use dukui_platform::{Event, WindowState};

        self.start();
        let engine = self.engine_mut();
        let (window, size) = (engine.window(), engine.host.shown().size());
        let state = WindowState { active: true, ..WindowState::default() };
        let configure = Event::Configure { window, size: Some(size), state, scale, serial: None };
        engine.host.platform_mut().push(configure);
        self.settle_work();
    }

    /// Writes `state` over what the platform was last told of the focused
    /// text control, as though the window had told it, so a test sees
    /// whether the window tells it again.
    #[cfg(test)]
    pub(crate) fn overwrite_told_text_input(&mut self, state: &dukui_platform::TextInputState) {
        self.settle_work();
        let engine = self.engine_mut();
        let window = engine.window();
        let platform = engine.host.platform_mut();
        if let Err(error) = dukui_platform::Platform::set_text_input(platform, window, Some(state))
        {
            panic!("the test's window could not be told of a field: {error}");
        }
    }
}
