// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys to a window (section 16.2). A key goes to the widgets on the
//! focus path first, the focused one first; then to the shortcuts of the
//! commands nearest the focus: those held on the focus path from the
//! focused element out, then the rest of the window in view order, then
//! the commands the components on the focus path and the models answer
//! to with no offer; then to DukUI's own commands; then to the window,
//! whose Tab and arrows move the focus.
//!
//! The nearest command a key reaches is the one it runs: when that one
//! cannot run, the window says why, and the key goes no further, so a
//! key never runs a command further from the focus than the person
//! expects. The first chord of a sequence (`Ctrl+K Ctrl+C`) is kept until
//! the next key, which only finishes a sequence.

use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Key, KeyEvent as PlatformKey, Named, Platform};

use super::WindowHost;
use crate::command::{AnyCommand, ErasedMake};
use crate::element::{Act, Kind, Node};
use crate::ids::{Address, InstanceId};
use crate::key::ElementKey;
use crate::keymap::{self, Keymap, Shortcut};
use crate::widget::{Event, KeyCode, KeyEvent, KeySet};
use crate::window_tree::WindowTree;
use crate::window_tree::focus::Step;
use crate::{CommandState, Origin};

/// The keyboard as a window sees it.
#[derive(Debug, Default)]
pub(super) struct Keys {
    /// The keys held down.
    down: KeySet,
    /// The first chord of a sequence the person began.
    pending: Option<Shortcut>,
    /// When the last key went, which a key canceled when the window lost
    /// the keyboard is stamped with.
    last: Duration,
    /// Which keys reach which commands.
    pub(super) keymap: Keymap,
}

/// What a key reaches.
enum Reached {
    /// A command held in the view, by the element at the path.
    Act(Vec<usize>, Act),
    /// A command a component or a model answers to with no offer, to it.
    Keyed(Address, Box<dyn AnyCommand>),
    /// One of DukUI's own.
    Own(Own),
}

/// DukUI's own commands, which a key reaches when no command of the app
/// takes it.
#[derive(Clone, Copy, Debug)]
enum Own {
    Undo,
    Palette,
    ShowShortcuts,
    Quit,
}

impl Own {
    const ALL: [(Own, &'static str); 4] = [
        (Own::Undo, "edit.undo"),
        (Own::Palette, keymap::PALETTE),
        (Own::ShowShortcuts, "app.show-shortcuts"),
        (Own::Quit, "app.quit"),
    ];
}

/// A command a key may reach, with every sequence that reaches it.
struct Reachable {
    keys: Vec<Vec<Shortcut>>,
    reached: Reached,
}

impl<P: Platform> WindowHost<P> {
    /// Sends `key` where section 16.2 says, and runs what it reaches.
    pub(super) fn key(&mut self, key: &PlatformKey) {
        self.lay_out();
        self.keys.last = key.time;
        let code = KeyCode::from_evdev(key.code);
        if key.pressed {
            self.keys.down.press(code);
        } else {
            self.keys.down.release(code);
        }
        let begins = key.pressed && !is_modifier(&key.key);
        if begins && self.keys.pending.is_some() {
            // The key after a sequence's first chord only finishes one.
            self.shortcut(key);
            return;
        }
        let dispatched = self.tree.event(&Event::from_platform_key(key, self.keys.down.clone()));
        self.send(&dispatched.sent);
        if dispatched.handled || !begins {
            return;
        }
        self.tree.show_ring(true);
        if !self.shortcut(key) {
            self.window_key(key);
        }
    }

    /// The window lost the keyboard: each key held is canceled to the
    /// widgets, which then act on none of them, and a sequence begun ends.
    pub(super) fn keyboard_left(&mut self) {
        self.keys.pending = None;
        let held: Vec<KeyCode> = self.keys.down.iter().collect();
        let mut sent = Vec::new();
        for code in held {
            self.keys.down.release(code);
            let cancel = KeyEvent::cancel(code, self.keys.down.clone(), self.keys.last);
            sent.extend(self.tree.event(&Event::Key(cancel)).sent);
        }
        self.send(&sent);
    }

    /// Runs the nearest command whose shortcut `key` is, or keeps `key` as
    /// a sequence's first chord. Returns whether the key was taken.
    fn shortcut(&mut self, key: &PlatformKey) -> bool {
        let Some(view) = self.view.clone() else { return false };
        let reachable = self.reachable(&view);
        let pending = self.keys.pending.take();
        let finishes = |sequence: &[Shortcut]| match (pending, sequence) {
            (None, [only]) => keymap::matches(only, key),
            (Some(begun), [first, then]) => *first == begun && keymap::matches(then, key),
            _ => false,
        };
        let begun = pending.is_none().then(|| first_chord(&reachable, key)).flatten();
        if let Some(found) =
            reachable.into_iter().find(|found| found.keys.iter().any(|keys| finishes(keys)))
        {
            self.reach(&view, found.reached);
            return true;
        }
        if begun.is_some() {
            self.keys.pending = begun;
        }
        // A sequence the person began takes the key that follows, whether
        // it finishes one or not.
        begun.is_some() || pending.is_some()
    }

    /// The commands a key may reach now, the nearest first.
    fn reachable(&mut self, view: &Node) -> Vec<Reachable> {
        let focus = self.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec);
        let mut held = Vec::new();
        for depth in (0..=focus.len()).rev() {
            let path = &focus[..depth];
            if let Some(node) = node_at(view, path)
                && shown(&self.tree, path)
            {
                held_by(node, path, &mut held);
            }
        }
        shown_rest(view, &self.tree, &focus, &mut Vec::new(), &mut held);
        let keymap = &self.keys.keymap;
        let mut reachable: Vec<Reachable> = held
            .iter()
            .map(|(path, act)| Reachable {
                keys: command_keys(keymap, &*act.command, act.command.attributes().shortcuts),
                reached: Reached::Act(path.clone(), act.clone()),
            })
            .collect();
        for (to, keyed) in self.runtime.keyed_along(self.root, view, &focus) {
            let reached = match keyed.make {
                ErasedMake::Whole(command) => {
                    let keys = if keyed.keys == command.attributes().shortcuts {
                        command_keys(keymap, &*command, keyed.keys)
                    } else {
                        written(keyed.keys)
                    };
                    reachable.push(Reachable {
                        keys,
                        reached: Reached::Keyed(to, command.clone_command()),
                    });
                    continue;
                }
                ErasedMake::Rebind { id, rebind } => {
                    held.iter().find(|(_, act)| act.command.id() == id).and_then(|(path, act)| {
                        let command: Rc<dyn AnyCommand> = Rc::from(rebind(&*act.command)?);
                        Some(Reached::Act(path.clone(), Act { command, route: act.route }))
                    })
                }
            };
            if let Some(reached) = reached {
                reachable.push(Reachable { keys: written(keyed.keys), reached });
            }
        }
        for (own, id) in Own::ALL {
            reachable.push(Reachable { keys: keymap.style_keys(id), reached: Reached::Own(own) });
        }
        reachable
    }

    /// Runs `reached`, or says why it cannot run.
    fn reach(&mut self, view: &Node, reached: Reached) {
        match reached {
            Reached::Act(path, act) => {
                let state = self.runtime.act_state(self.root, view, &path, &act);
                if !self.refused(&state) {
                    self.send(&[(path, act)]);
                }
            }
            Reached::Keyed(to, command) => {
                let state = if command.attributes().internal {
                    CommandState::available()
                } else {
                    self.runtime.state_at(to, &*command).unwrap_or_else(CommandState::available)
                };
                if !self.refused(&state) {
                    self.runtime.send(to, command, Origin::Person);
                    let ran = self.runtime.run_batch();
                    self.show_view(ran);
                }
            }
            Reached::Own(Own::Undo) => {
                if self.runtime.undo() {
                    let ran = self.runtime.run_batch();
                    self.show_view(ran);
                }
            }
            Reached::Own(Own::Palette) => self.open_palette(),
            Reached::Own(Own::ShowShortcuts) => self.show_shortcuts(),
            Reached::Own(Own::Quit) => self.close(),
        }
    }

    /// Whether `state` keeps a command from running: the window then says
    /// why, as the control showing it would.
    fn refused(&mut self, state: &CommandState) -> bool {
        if state.is_available() {
            return false;
        }
        if let Some(reason) = state.reason() {
            let words = self.tree.env().text(reason);
            self.tree.say(words);
        }
        true
    }

    /// The window's own keys: Tab and Shift+Tab move the focus from stop
    /// to stop, and the arrows within the group around it.
    fn window_key(&mut self, key: &PlatformKey) {
        let held = key.modifiers;
        if held.control || held.alt || held.logo {
            return;
        }
        let step = match &key.key {
            Key::Named(Named::Tab) => Some(if held.shift { Step::Previous } else { Step::Next }),
            Key::Named(_) if held.shift => None,
            Key::Named(Named::Right) => self.tree.arrow_step(true, true),
            Key::Named(Named::Left) => self.tree.arrow_step(false, true),
            Key::Named(Named::Down) => self.tree.arrow_step(true, false),
            Key::Named(Named::Up) => self.tree.arrow_step(false, false),
            _ => None,
        };
        if let Some(step) = step {
            self.tree.move_focus(step);
        }
    }

    /// Puts the focus where the window's view now wants it: on the first
    /// stop when the window first shows, else where it was, followed to
    /// the element that took the place of one that went; then on each
    /// element `cx.focus` named, the last one asked winning.
    pub(super) fn place_focus(&mut self, first: bool) {
        if first {
            self.tree.focus_first();
        } else {
            self.tree.refocus();
        }
        let Some(view) = self.view.clone() else { return };
        for (instance, name) in self.runtime.take_focus_asks(self.root) {
            match named_path(&view, self.root, instance, &name, &mut Vec::new()) {
                Some(path) => {
                    self.tree.focus_within(&path);
                }
                None => crate::log::debug(format_args!("cx.focus({name:?}) names nothing shown")),
            }
        }
    }
}

/// Whether `key` only modifies others.
fn is_modifier(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            Named::Shift
                | Named::Control
                | Named::Alt
                | Named::AltGraph
                | Named::Super
                | Named::CapsLock
        )
    )
}

/// The keys that reach `command`, whose own shortcuts are `own`.
fn command_keys(
    keymap: &Keymap,
    command: &dyn AnyCommand,
    own: &[&'static str],
) -> Vec<Vec<Shortcut>> {
    keymap.keys(command.id(), command.attributes().standard, own)
}

/// The sequences `keys` are written as; the derive refused any that does
/// not read.
fn written(keys: &[&'static str]) -> Vec<Vec<Shortcut>> {
    keys.iter().filter_map(|written| keymap::written::parse_sequence(written).ok()).collect()
}

/// The first chord of a sequence of `reachable` that `key` begins.
fn first_chord(reachable: &[Reachable], key: &PlatformKey) -> Option<Shortcut> {
    reachable.iter().flat_map(|found| &found.keys).find_map(|sequence| match sequence.as_slice() {
        [first, _] if keymap::matches(first, key) => Some(*first),
        _ => None,
    })
}

/// The commands `node`, at `path`, holds: a control's own, then those it
/// offers.
fn held_by(node: &Node, path: &[usize], into: &mut Vec<(Vec<usize>, Act)>) {
    let own = match &node.kind {
        Kind::Widget(kind) => kind.command(),
        Kind::Empty | Kind::Part(_) => None,
    };
    for act in own.into_iter().chain(&node.offers) {
        into.push((path.to_vec(), act.clone()));
    }
}

/// The commands held in `node`'s subtree, at `path`, that is shown, in
/// view order, but for those of the elements on the focus path `focus`.
fn shown_rest(
    node: &Node,
    tree: &WindowTree,
    focus: &[usize],
    path: &mut Vec<usize>,
    into: &mut Vec<(Vec<usize>, Act)>,
) {
    if !shown(tree, path) {
        return;
    }
    if !focus.starts_with(path) {
        held_by(node, path, into);
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        shown_rest(child, tree, focus, path, into);
        path.pop();
    }
}

/// Whether the element at `path` shows.
fn shown(tree: &WindowTree, path: &[usize]) -> bool {
    tree.node(path).is_some_and(|node| node.laid.placed)
}

/// The node at `path` under `node`.
fn node_at<'a>(node: &'a Node, path: &[usize]) -> Option<&'a Node> {
    path.iter().try_fold(node, |node, &index| node.children.get(index).map(|child| &**child))
}

/// The path, under `node` at `path`, of the element named `name` in the
/// view of the component `instance`, where `owner` viewed `node`.
fn named_path(
    node: &Node,
    owner: InstanceId,
    instance: InstanceId,
    name: &ElementKey,
    path: &mut Vec<usize>,
) -> Option<Vec<usize>> {
    if owner == instance && node.name.as_ref() == Some(name) {
        return Some(path.clone());
    }
    let owner = match &node.kind {
        Kind::Part(part) => part.id,
        Kind::Empty | Kind::Widget(_) => owner,
    };
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        let found = named_path(child, owner, instance, name, path);
        path.pop();
        if found.is_some() {
            return found;
        }
    }
    None
}

#[cfg(all(test, feature = "testing"))]
mod tests;
