// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's input to a window: the pointer hit-tested to its widgets,
//! and the wheel to the scroll areas under it; keys are `keys.rs`'s.
//!
//! A press goes to the widgets under the pointer, which then get the
//! pointer's moves and its release wherever the pointer goes, as a
//! button that was pressed ends its press when the button comes up
//! outside it. Otherwise a widget the pointer leaves gets a
//! `PointerPhase::Leave`, so a hover shows only while the pointer is over
//! it, and the deepest widget under the pointer that names a shape for
//! the pointer has it shown.

use dukui_platform::{CursorShape, Platform, PointerEvent, PointerKind};

use super::WindowHost;
use crate::Origin;
use crate::element::Act;
use crate::layout::Point;
use crate::widget::Event;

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
        if self.palette_pointer(event) {
            return;
        }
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
                self.tree.show_ring(false);
                self.tree.focus_pressed(&chain);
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

    /// Sends the commands widgets sent, each with the path of its widget,
    /// runs them in a batch, and shows the view they leave.
    pub(super) fn send(&mut self, sent: &[(Vec<usize>, Act)]) {
        self.send_by(sent, true);
    }

    /// [`WindowHost::send`], of commands a control sent when `by_control`,
    /// whose undo steps merge while the person keeps editing, or else of
    /// commands a key, the palette or the reader reached.
    pub(super) fn send_by(&mut self, sent: &[(Vec<usize>, Act)], by_control: bool) {
        let Some(view) = self.view.clone() else { return };
        if sent.is_empty() {
            return;
        }
        for (path, act) in sent {
            self.runtime.send_act_by(self.root, &view, path, act, Origin::Person, by_control);
        }
        let ran = self.runtime.run_batch();
        self.show_view(ran);
    }
}
