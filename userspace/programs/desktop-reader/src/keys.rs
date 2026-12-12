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
//!
//! For a window whose program speaks version 2 of the accessibility
//! protocol, the keys also ask the thing the reader is on to act:
//! C and Shift+C choose the next and the last of its commands, which
//! Enter then runs; Equal and Minus raise and lower its value a step;
//! E expands it or folds it away; the menu key opens its menu. A thing
//! that cannot do what a key asks, or a window whose program speaks
//! version 1, is told "Not available".

use std::collections::HashSet;

use radix_abi::input::{
    KEY_C, KEY_COMPOSE, KEY_E, KEY_ENTER, KEY_EQUAL, KEY_F, KEY_H, KEY_M, KEY_MINUS, KEY_N, KEY_T,
    KEY_TAB,
};
use reading::says;
use reading::tree::{Action as Takes, Node, Role, State, Tree};
use window_protocols::accessibility::Action;
use window_protocols::reader::OWN;

use crate::desk::{Desk, Place};
use crate::wire::Out;

/// What H says.
const KEYS: &str = "Reader keys, with Caps Lock or Insert held: Up and Down, lines. Left and \
                    Right, words. Comma and Period, characters. L, the line again. A, read on \
                    from it. Tab and Shift Tab, the next and the last thing in the window. Enter \
                    presses it. F, what has the keyboard. T, which window. N, the notifications. \
                    M, the mark around what is read. C and Shift C, the next and the last command of \
                    the thing. Enter then runs it. Equal and Minus, a step up and down. E, expand \
                    or collapse. The menu key, its menu. Page Up and Page Down, faster and \
                    slower. Ctrl stops the speech. Caps Lock twice is Caps Lock.";

/// What is said when a key asks what the thing cannot do.
const NOT_AVAILABLE: &str = "Not available";

/// The things of `tree` the reader steps through, in their order: each
/// that something is said of, but for the window itself and for the
/// things within one that is read as one, which its own words hold.
fn steps(tree: &Tree) -> Vec<u32> {
    let window = tree.root().filter(|root| root.role == Role::Window).map(|root| root.id);
    let mut within: HashSet<u32> = HashSet::new();
    let mut steps = Vec::new();
    // A node comes before the nodes within it in the tree's order.
    for id in tree.order() {
        let Some(node) = tree.node(id) else { continue };
        let inside = within.contains(&id);
        if inside || node.is(State::ReadAsOne) {
            within.extend(&node.children);
        }
        if !inside && Some(id) != window && !says::of(tree, id).is_empty() {
            steps.push(id);
        }
    }
    steps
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
                    match self.chosen_command() {
                        Some(command) => out.act_on(window, node, Action::Run, &command),
                        None => out.act(window, node, Action::Press),
                    }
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
            KEY_C => self.choose_command(shift, out),
            KEY_EQUAL => self.ask(Action::Increment, Takes::Increment, out),
            KEY_MINUS => self.ask(Action::Decrement, Takes::Decrement, out),
            KEY_E => self.expand_or_collapse(out),
            KEY_COMPOSE => self.ask(Action::ShowMenu, Takes::ShowMenu, out),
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

    /// The node the reader is on, and its window, if the window's
    /// program speaks a version that takes actions with an argument.
    fn node_taking_acts(&self) -> Option<(u32, &Node)> {
        let Place { window, node } = self.place;
        if !self.takes_acts(window) {
            return None;
        }
        Some((window, self.tree(window)?.node(node?)?))
    }

    /// The ID of the command the person chose, if the node the reader
    /// is on still offers it.
    fn chosen_command(&self) -> Option<String> {
        let (_, node) = self.node_taking_acts()?;
        let chosen = self.chosen.as_ref()?;
        node.commands.iter().any(|command| command.id == *chosen).then(|| chosen.clone())
    }

    /// Chooses the command after the chosen one among the commands of
    /// the thing the reader is on, or before it with `back`, and says
    /// it: the first, or the last, where none was chosen. After the
    /// last comes the first.
    fn choose_command(&mut self, back: bool, out: &mut impl Out) {
        let Some((_, node)) = self.node_taking_acts().filter(|(_, node)| !node.commands.is_empty())
        else {
            return out.now(NOT_AVAILABLE);
        };
        let count = node.commands.len();
        let chosen = self.chosen.as_ref();
        let at = chosen.and_then(|id| node.commands.iter().position(|command| command.id == *id));
        let to = match (at, back) {
            (Some(at), true) => (at + count - 1) % count,
            (Some(at), false) => (at + 1) % count,
            (None, true) => count - 1,
            (None, false) => 0,
        };
        let command = &node.commands[to];
        let said = format!("{}, command, {} of {count}", command.name, to + 1);
        self.chosen = Some(command.id.clone());
        out.now(&said);
    }

    /// Asks the thing the reader is on to do `action`, if it takes
    /// `takes` of its program's version 2, and says so if not.
    fn ask(&self, action: Action, takes: Takes, out: &mut impl Out) {
        match self.node_taking_acts().filter(|(_, node)| node.actions.contains(&takes)) {
            Some((window, node)) => out.act_on(window, node.id, action, ""),
            None => out.now(NOT_AVAILABLE),
        }
    }

    /// Asks the thing the reader is on to fold its children away if
    /// they show, and to show them otherwise.
    fn expand_or_collapse(&self, out: &mut impl Out) {
        let expanded = self.node_taking_acts().is_some_and(|(_, node)| node.is(State::Expanded));
        if expanded {
            self.ask(Action::Collapse, Takes::Collapse, out);
        } else {
            self.ask(Action::Expand, Takes::Expand, out);
        }
    }
}
