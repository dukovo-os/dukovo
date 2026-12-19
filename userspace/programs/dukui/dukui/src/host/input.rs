// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's input to a window: the pointer hit-tested to its widgets,
//! the wheel to the scroll areas under it, and keys to the widget with the
//! focus and then to the shortcuts of the commands the window shows.
//!
//! A press goes to the widgets under the pointer, which then get the
//! pointer's moves and its release wherever the pointer goes, as a
//! button that was pressed ends its press when the button comes up
//! outside it. Otherwise a widget the pointer leaves gets a
//! `PointerPhase::Leave`, so a hover shows only while the pointer is over
//! it, and the deepest widget under the pointer that names a shape for
//! the pointer has it shown.

use dukui_platform::{CursorShape, KeyEvent, Platform, PointerEvent, PointerKind};

use super::{WindowHost, shortcut};
use crate::Origin;
use crate::element::{Act, Kind, Node};
use crate::layout::Point;
use crate::widget::{Event, KeySet};
use crate::window_tree::WindowTree;

/// What the pointer is over, and what took its press.
#[derive(Debug, Default)]
pub(super) struct Pointer {
    /// The paths of the widgets under it, the deepest first.
    hovered: Vec<Vec<usize>>,
    /// The paths of the widgets its press went to, until its button comes
    /// up.
    pressed: Option<Vec<Vec<usize>>>,
    /// The shape it shows.
    pub(super) cursor: CursorShape,
}

impl<P: Platform> WindowHost<P> {
    /// Sends the pointer's `event` to the widgets it is for.
    pub(super) fn pointer(&mut self, event: &PointerEvent) {
        self.lay_out();
        let text_size = self.tree.env().text_size;
        let widget_event = Event::from_platform(event, text_size);
        let at = Point::new(event.x / text_size, event.y / text_size);
        let mut sent = Vec::new();
        let dispatched = match event.kind {
            PointerKind::Leave => {
                sent = self.hover(Vec::new(), event);
                None
            }
            PointerKind::Scroll { .. } => {
                let chain = self.tree.hit(at);
                Some(self.tree.deliver(&chain, &widget_event))
            }
            PointerKind::Button { pressed: true, .. } => {
                let chain = self.tree.hit(at);
                let dispatched = self.tree.deliver(&chain, &widget_event);
                self.pointer.pressed = Some(chain);
                Some(dispatched)
            }
            PointerKind::Button { pressed: false, .. } => {
                let chain = self.pointer.pressed.take().unwrap_or_else(|| self.tree.hit(at));
                let dispatched = self.tree.deliver(&chain, &widget_event);
                sent = self.hover(self.tree.hit(at), event);
                Some(dispatched)
            }
            PointerKind::Enter | PointerKind::Move => match self.pointer.pressed.clone() {
                Some(chain) => Some(self.tree.deliver(&chain, &widget_event)),
                None => {
                    let chain = self.tree.hit(at);
                    sent = self.hover(chain.clone(), event);
                    let dispatched = self.tree.deliver(&chain, &widget_event);
                    self.set_cursor(dispatched.cursor.unwrap_or_default());
                    Some(dispatched)
                }
            },
        };
        if let Some(dispatched) = dispatched {
            sent.extend(dispatched.sent);
        }
        self.send(&sent);
    }

    /// The pointer moved over the widgets of `chain`: each it left is
    /// told so. Returns the commands they sent.
    fn hover(&mut self, chain: Vec<Vec<usize>>, event: &PointerEvent) -> Vec<(Vec<usize>, Act)> {
        let left = PointerEvent { kind: PointerKind::Leave, ..*event };
        let leave = Event::from_platform(&left, self.tree.env().text_size);
        let mut sent = Vec::new();
        for path in self.pointer.hovered.iter().filter(|path| !chain.contains(path)) {
            sent.extend(self.tree.deliver(std::slice::from_ref(path), &leave).sent);
        }
        self.pointer.hovered = chain;
        sent
    }

    /// Sends `key` to the widget with the focus, and runs the command
    /// shown in the window whose shortcut it is if none handled it.
    pub(super) fn key(&mut self, key: &KeyEvent) {
        self.lay_out();
        let dispatched = self.tree.event(&Event::from_platform_key(key, KeySet::default()));
        self.send(&dispatched.sent);
        if dispatched.handled || !key.pressed {
            return;
        }
        let Some(view) = &self.view else { return };
        if let Some(found) = shown_command(view, &self.tree, key, &mut Vec::new()) {
            self.send(&[found]);
        }
    }

    /// Sends the commands widgets sent, each with the path of its widget,
    /// runs them in a batch, and shows the view they leave.
    pub(super) fn send(&mut self, sent: &[(Vec<usize>, Act)]) {
        let Some(view) = self.view.clone() else { return };
        if sent.is_empty() {
            return;
        }
        for (path, act) in sent {
            self.runtime.send_act(self.root, &view, path, act, Origin::Person);
        }
        let ran = self.runtime.run_batch();
        self.show_view(ran);
    }
}

/// The first command in `node`'s subtree, at `path`, that is shown in the
/// window and whose shortcut `key` is, in the order the view lists them,
/// with the path of the element that holds it: a control's own command,
/// or one an element offers.
fn shown_command(
    node: &Node,
    tree: &WindowTree,
    key: &KeyEvent,
    path: &mut Vec<usize>,
) -> Option<(Vec<usize>, Act)> {
    if !tree.node(path).is_some_and(|shown| shown.laid.placed) {
        return None;
    }
    let held = match &node.kind {
        Kind::Widget(kind) => kind.command(),
        Kind::Empty | Kind::Part(_) => None,
    };
    for act in node.offers.iter().chain(held) {
        let shortcuts = act.command.attributes().shortcuts;
        if shortcuts.iter().any(|shortcut| shortcut::matches(shortcut, key)) {
            return Some((path.clone(), act.clone()));
        }
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        let found = shown_command(child, tree, key, path);
        path.pop();
        if found.is_some() {
            return found;
        }
    }
    None
}
