// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reader's own keys: those pressed with the reader key, Caps Lock
//! or Insert, held (ADR 0883). No program receives them.
//!
//! The keys that review a page are the consoles' and do the same here
//! (`reading::rules`): Up and Down for lines, Left and Right for words,
//! Comma and Period for characters, L for the line again, A to read on,
//! Page Up and Page Down for the voice's rate. The desktop adds the
//! keys that look around a window: Tab and Shift+Tab step through the
//! things it holds, Enter presses the one the reader is on, F goes back
//! to what has the keyboard, T names the window, N says the notices
//! that show, and M turns the mark around what is read on and off.

use radix_abi::input::{KEY_ENTER, KEY_F, KEY_H, KEY_M, KEY_N, KEY_T, KEY_TAB};
use reading::says;
use reading::tree::{Role, Tree};
use window_protocols::accessibility::Action;
use window_protocols::reader::OWN;

use crate::desk::{Desk, Place};
use crate::wire::Out;

/// What H says.
const KEYS: &str = "Reader keys, with Caps Lock or Insert held: Up and Down, lines. Left and \
                    Right, words. Comma and Period, characters. L, the line again. A, read on \
                    from it. Tab and Shift Tab, the next and the last thing in the window. Enter \
                    presses it. F, what has the keyboard. T, which window. N, the notifications. \
                    M, the mark around what is read. Page Up and Page Down, faster and slower. \
                    Ctrl stops the speech. Caps Lock twice is Caps Lock.";

/// The things of `tree` the reader steps through, in their order: each
/// that something is said of, but for the window itself.
fn steps(tree: &Tree) -> Vec<u32> {
    let window = tree.root().filter(|root| root.role == Role::Window).map(|root| root.id);
    let said = |id: &u32| Some(*id) != window && !says::of(tree, *id).is_empty();
    tree.order().into_iter().filter(said).collect()
}

impl Desk {
    /// The key of the code `code` (input(2)) was pressed with the
    /// reader key held, and with Shift if `shift`.
    pub fn key(&mut self, code: u16, shift: bool, out: &mut impl Out) {
        match code {
            KEY_TAB => self.step(shift, out),
            KEY_ENTER => {
                // The window server's own things are chosen with its
                // own keys.
                if let Place { window, node: Some(node) } = self.place
                    && window != OWN
                {
                    out.act(window, node, Action::Press);
                }
            }
            KEY_F => {
                self.go(self.keyboard_place());
                if self.place.node.is_some() {
                    self.say_place(true, out);
                } else {
                    out.now(&self.window_name(self.place.window));
                }
            }
            KEY_T => out.now(&self.window_name(self.keyboard_place().window)),
            KEY_N => {
                let notices = self.notices();
                if notices.is_empty() {
                    out.now("No notifications");
                }
                for (place, notice) in notices.iter().enumerate() {
                    if place == 0 {
                        out.now(notice);
                    } else {
                        out.say(notice);
                    }
                }
            }
            KEY_M => {
                self.marks = !self.marks;
                out.now(if self.marks { "Reading mark on" } else { "Reading mark off" });
            }
            KEY_H => out.now(KEYS),
            _ => {
                let sheet = self.sheet();
                self.reading.command(code, &sheet, out);
            }
        }
    }

    /// Puts the reader on the next thing in its window, or with `back`
    /// on the one before, says it, and asks the window's program to
    /// have it in sight. At an end of the window, says so.
    fn step(&mut self, back: bool, out: &mut impl Out) {
        let Place { window, node } = self.place;
        let Some(tree) = self.tree(window) else { return };
        let steps = steps(tree);
        let at = node.and_then(|node| steps.iter().position(|step| *step == node));
        let to = match (at, back) {
            (Some(at), true) => at.checked_sub(1),
            (Some(at), false) => Some(at + 1).filter(|to| *to < steps.len()),
            // From a thing that is not among them, or from none: the
            // first, or the last.
            (None, true) => steps.len().checked_sub(1),
            (None, false) => (!steps.is_empty()).then_some(0),
        };
        let Some(to) = to.map(|to| steps[to]) else {
            return out.now(if back { "top" } else { "bottom" });
        };
        self.go(Place { window, node: Some(to) });
        self.say_place(true, out);
        if window != OWN {
            out.act(window, to, Action::Show);
        }
    }
}
