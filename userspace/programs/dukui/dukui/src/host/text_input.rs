// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text typed into a window's focused control that is not a key's own
//! text (section 14.6): the input method's composition, commits and
//! deletions, and a dead key's accent composed with the letter after it.
//!
//! The input method works on what the window last told the platform of
//! the focused control (`tell_text_input`): its text around the caret
//! and its selection, which the host hands over after each turn that
//! changed them, and takes back when no text control has the focus. The
//! input method counts what it deletes in bytes of that text, which the
//! control is sent as characters.
//!
//! A dead key shows its accent at the caret as a composition. The next
//! letter is committed with the accent on it, or after the accent when
//! the two do not compose; the same dead key again commits the accent
//! alone. Escape or Backspace takes the accent back, and any other key
//! that types nothing takes it back and goes on as it would have. Escape
//! takes the input method's composition back too, and goes no further:
//! `text-input-v3` has no request to cancel one, so the next composition
//! the input method sends replaces it. When
//! the focus moves, the control that loses it ends its composition, is
//! sent the cancel of each key it was sent the press of and is told it
//! lost the focus, and the one that gains it is told so.

use std::mem;

use dukui_platform::{Key, KeyEvent as PlatformKey, Named, Platform, TextInputEvent};

use super::keys::is_modifier;
use super::{Common, WindowHost};
use crate::layout::Point;
use crate::log;
use crate::widget::{Composition, Event};

/// What a window keeps of what is typed into its focused control.
#[derive(Debug, Default)]
pub(super) struct Typing {
    /// The accent of the dead key pressed last, waiting for its letter.
    dead: Option<::keymap::Dead>,
    /// Whether the focused control shows a composition, the input
    /// method's or a dead key's.
    composing: bool,
    /// What the platform was last told of the focused control: none while
    /// no text control has the focus.
    told: Option<dukui_platform::TextInputState>,
    /// The window or surface it was told on, once it was told.
    told_in: Option<dukui_platform::WindowId>,
    /// The serial of the widget that had the focus when it was last
    /// looked at.
    focused: Option<u64>,
}

impl Typing {
    /// The platform's windows are gone, with what it was told of a field
    /// in one of them: the next is told anew.
    pub(super) fn untold(&mut self) {
        self.told = None;
        self.told_in = None;
    }
}

impl WindowHost {
    /// Sends what the input method asks, `event`, to the focused control.
    pub(super) fn text_input<P: Platform>(&mut self, app: &mut Common<P>, event: TextInputEvent) {
        self.lay_out(app);
        let event = match event {
            TextInputEvent::Compose { text, cursor } => {
                Event::Compose(Composition { text, cursor })
            }
            TextInputEvent::Commit(text) => Event::Commit(text),
            TextInputEvent::DeleteAround { before, after } => {
                let (before, after) = self.characters_around(before, after);
                Event::DeleteAround(before, after)
            }
        };
        self.send_focused(app, &event);
    }

    /// The characters of what the platform was last told that `before`
    /// bytes before the selection and `after` bytes after it hold. A count
    /// that ends inside a character takes the whole character in. A
    /// secret field told the platform none of its text, and its own text,
    /// as it shows, is counted in.
    fn characters_around(&self, before: usize, after: usize) -> (usize, usize) {
        let Some(told) = &self.typing.told else { return (0, 0) };
        if told.hints.is_secret() {
            let Some((own, _)) = self.tree.focused_text_input() else { return (0, 0) };
            return count_around(&own.surrounding, &own.cursor, before, after);
        }
        count_around(&told.surrounding, &told.cursor, before, after)
    }

    /// Composes a dead key's accent with the key after it, for a focused
    /// text control. Returns whether `key` was taken, which a dead key,
    /// the letter after it and the Escape or Backspace that takes the
    /// accent back are.
    pub(super) fn dead_key<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) -> bool {
        if !key.pressed || is_modifier(&key.key) {
            // A modifier on the way to a capital leaves the accent waiting.
            return false;
        }
        let held = key.modifiers;
        let plain = !(held.control || held.alt || held.logo);
        if plain
            && let Some(dead) = key.dead()
            && self.tree.focused_text_input().is_some()
        {
            if self.typing.dead.take() == Some(dead) {
                self.commit_typed(app, dead.spacing().to_string());
            } else {
                self.typing.dead = Some(dead);
                let shown = Composition { text: dead.spacing().to_string(), cursor: None };
                self.send_focused(app, &Event::Compose(shown));
            }
            return true;
        }
        let Some(dead) = self.typing.dead.take() else { return false };
        let mut typed = key.text.as_deref().unwrap_or_default().chars();
        if plain && let (Some(letter), None) = (typed.next(), typed.next()) {
            let text = match ::keymap::compose(dead, letter) {
                Some(composed) => composed.to_string(),
                None => [dead.spacing(), letter].iter().collect(),
            };
            self.commit_typed(app, text);
            return true;
        }
        self.end_composition(app);
        matches!(key.key, Key::Named(Named::Escape | Named::Backspace))
    }

    /// Escape takes the input method's composition in the focused control
    /// back, as it takes a dead key's accent back, before the control or
    /// a surface it is in sees the key. Returns whether it did.
    pub(super) fn composition_escaped<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        key: &PlatformKey,
    ) -> bool {
        let shown = || self.tree.focused_text_input().is_some_and(|(state, _)| state.composing);
        if !key.pressed || key.key != Key::Named(Named::Escape) || !shown() {
            return false;
        }
        self.end_composition(app);
        true
    }

    /// Commits `text` to the focused control as typed, in place of its
    /// composition.
    fn commit_typed<P: Platform>(&mut self, app: &mut Common<P>, text: String) {
        self.send_focused(app, &Event::Commit(text));
    }

    /// Ends the focused control's composition, if it shows one: a dead
    /// key's accent waiting goes, and so does the input method's text.
    pub(super) fn end_composition<P: Platform>(&mut self, app: &mut Common<P>) {
        self.typing.dead = None;
        if self.typing.composing {
            self.send_focused(app, &Event::Compose(Composition::default()));
        }
    }

    /// Sends `event` to the focused control alone, and keeps whether it
    /// shows a composition after it.
    fn send_focused<P: Platform>(&mut self, app: &mut Common<P>, event: &Event) {
        match event {
            Event::Compose(shown) => self.typing.composing = !shown.text.is_empty(),
            Event::Commit(_) => self.typing.composing = false,
            _ => {}
        }
        let dispatched = self.tree.deliver_focused(event);
        self.send(app, &dispatched.sent);
    }

    /// Ends what the widget that had the focus was doing, if the focus
    /// moved since this last looked: its composition, the keys held that
    /// it was sent the press of, and the run of edits the undo history
    /// keeps merging (section 9.10).
    pub(super) fn focus_moved<P: Platform>(&mut self, app: &mut Common<P>) {
        if !self.open {
            return;
        }
        let now = self.tree.focused_serial();
        let before = mem::replace(&mut self.typing.focused, now);
        if before == now {
            return;
        }
        app.runtime.end_run();
        self.typing.dead = None;
        let composing = mem::take(&mut self.typing.composing);
        if let Some(left) = before {
            if composing {
                let ended = Event::Compose(Composition::default());
                let dispatched = self.tree.deliver_to_serial(left, &ended);
                self.send(app, &dispatched.sent);
            }
            self.cancel_keys_to(app, left);
            let dispatched = self.tree.deliver_to_serial(left, &Event::Focus(false));
            self.send(app, &dispatched.sent);
        }
        // A game's view hears of it below, if the window has the keyboard.
        if let Some(entered) = now.filter(|_| !self.tree.focus_plays()) {
            let dispatched = self.tree.deliver_to_serial(entered, &Event::Focus(true));
            self.send(app, &dispatched.sent);
        }
        self.tell_focus_within(app);
        self.apply_mods(app, false);
    }

    /// Has what the layout gave the focus hear of it before it is painted,
    /// where nothing had it, as in a window that begins to show something.
    /// Heard after, it asks for a second frame, which differs by its ring
    /// and for a field of text costs all of its lines again.
    pub(super) fn focus_came<P: Platform>(&mut self, app: &mut Common<P>) {
        if self.typing.focused.is_some() {
            return;
        }
        self.focus_moved(app);
        if self.tree.needs_layout() {
            self.lay_out(app);
        }
    }

    /// Tells the widgets that overhear whether the keyboard is in them: in
    /// none while it is in another app's window, and in all while a menu or
    /// a dialog of the window's is open.
    pub(super) fn tell_focus_within<P: Platform>(&mut self, app: &mut Common<P>) {
        let keyboard = self.may_have_keyboard() && !self.tree.keyboard_is_away();
        let dispatched = self.tree.tell_focus_within(keyboard, self.surfaces.takes_input());
        self.send(app, &dispatched.sent);
    }

    /// The surface `window` closed: what it was told of a field went with
    /// it, so the next field is told anew.
    pub(super) fn forget_text_input(&mut self, window: dukui_platform::WindowId) {
        if self.typing.told_in == Some(window) {
            self.typing.untold();
        }
        self.keys.held_in.take_if(|held_in| *held_in == window);
    }

    /// Tells the platform what the focused control holds for the input
    /// method, when it changed since the platform was last told, or that
    /// no text control has the focus. A window waiting for its layout is
    /// told once it is laid out, as the caret's place comes from it.
    pub(super) fn tell_text_input<P: Platform>(&mut self, app: &mut Common<P>) {
        if !self.open || self.tree.needs_layout() {
            return;
        }
        let text_size = self.tree.env().text_size;
        // A field in a surface of the window's is told of on that surface,
        // from its corner.
        let (window, corner) = self.focus_surface();
        let state = self.tree.focused_text_input().map(|(state, origin)| {
            state.platform(Point::new(origin.x - corner.x, origin.y - corner.y), text_size)
        });
        let told_in = self.typing.told_in.unwrap_or(self.id);
        if state == self.typing.told && window == told_in {
            return;
        }
        if window != told_in
            && self.typing.told.is_some()
            && let Err(error) = app.platform.set_text_input(told_in, None)
        {
            log::info(format_args!("the input method could not be told the field left: {error}"));
        }
        if let Err(error) = app.platform.set_text_input(window, state.as_ref()) {
            log::info(format_args!("the input method could not be told of the field: {error}"));
        }
        self.typing.told = state;
        self.typing.told_in = Some(window);
    }
}

/// The characters of `text` that `before` bytes before the selection
/// `cursor` and `after` bytes after it hold, a count that ends inside a
/// character taking the whole character in.
fn count_around(
    text: &str,
    cursor: &std::ops::Range<usize>,
    before: usize,
    after: usize,
) -> (usize, usize) {
    let start = cursor.start.min(cursor.end).min(text.len());
    let end = cursor.end.max(cursor.start).min(text.len());
    let mut from = start.saturating_sub(before);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = end.saturating_add(after).min(text.len());
    while !text.is_char_boundary(to) {
        to += 1;
    }
    (text[from..start].chars().count(), text[end..to].chars().count())
}

#[cfg(all(test, feature = "testing"))]
mod tests;
