// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Waiting for the next key pressed, for a field that sets one: a game's key
//! by its place ([`key_field`](super::key_field)), or a shortcut, which takes
//! the next key that is no modifier with what is held
//! ([`KeyEvent::modifiers`]).
//!
//! A widget keeps a [`Catch`], answers `holds_keys` with
//! [`Catch::catches`] and hands it each event first. While it catches, the
//! widget has every key of the window: no shortcut, menu or surface takes
//! one, nor does the window server keep its own. It ends when the widget
//! says so, at Escape alone and when the focus goes.

use dukui_platform::{Key, Named};

use crate::Text;
use crate::widget::{Event, EventCx, KeyEvent, KeyPhase};

/// Whether a key is waited for.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Catch(bool);

/// What an event is to a [`Catch`].
pub(crate) enum Caught<'a> {
    /// No business of the catch: the widget does with it as it would.
    Pass,
    /// A key that repeats or comes up: it does nothing.
    Swallowed,
    /// Escape alone or the focus gone: the catching is over, with no key.
    Left,
    /// A key went down, a modifier too. The widget takes it, with
    /// [`Catch::stop`], or refuses it and goes on waiting.
    Key(&'a KeyEvent),
}

impl Catch {
    /// Whether the next key is waited for.
    pub(crate) fn catches(self) -> bool {
        self.0
    }

    /// Waits for a key, which only the focused widget is sent, and tells the
    /// screen reader what to do.
    pub(crate) fn start(&mut self, cx: &mut EventCx<'_>, what_to_do: Text) {
        self.0 = true;
        // A finger gives no focus of its own.
        cx.focus_self();
        cx.announce(what_to_do);
        cx.repaint();
        cx.accessibility_changed();
    }

    /// Waits no longer.
    pub(crate) fn stop(&mut self, cx: &mut EventCx<'_>) {
        self.0 = false;
        cx.repaint();
        cx.accessibility_changed();
    }

    /// What `event` is to the catch; it stops itself for [`Caught::Left`].
    pub(crate) fn event<'a>(&mut self, cx: &mut EventCx<'_>, event: &'a Event) -> Caught<'a> {
        if !self.0 {
            return Caught::Pass;
        }
        match event {
            Event::Focus(false) => {}
            Event::Key(key) if key.phase() != KeyPhase::Down => return Caught::Swallowed,
            Event::Key(key) if !is_escape_alone(key) => return Caught::Key(key),
            Event::Key(_) => {}
            _ => return Caught::Pass,
        }
        self.stop(cx);
        Caught::Left
    }
}

/// Whether `key` is Escape with nothing held that would make it a chord.
fn is_escape_alone(key: &KeyEvent) -> bool {
    let held = key.modifiers();
    matches!(key.key(), Key::Named(Named::Escape))
        && !(held.control || held.alt || held.logo || held.shift)
}
