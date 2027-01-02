// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list a widget shows while it is open: a combo box's choices
//! (section 12 of the design).
//!
//! The widget answers `AnyWidget::surface` with its list, so the list is a
//! popup that grabs, placed under the widget or over it where the window
//! server flips it (`host::surfaces`). The rows only draw: this module
//! turns the pointer over the list into what the widget is sent as
//! `Event::Popup`, a press on a row and its release, the wheel over the list and the pointer
//! moving over a row, and the widget keeps the keyboard's focus and its
//! state. A press anywhere else closes the list through the surface's
//! dismissal.
//!
//! When a press on a row does nothing, compare the path of the row it hit
//! with `[layer, 0, row]`.

use dukui_platform::{Platform, PointerEvent, PointerKind};

use super::guard::By;
use super::{Common, WindowHost};
use crate::layout::Point;
use crate::widget::{Event, PopupEvent};

/// The name of the element that is a combo box's list, by which the host
/// knows a surface whose widget keeps the focus.
pub(crate) const LIST: &str = "choice list";

impl WindowHost {
    /// Takes the pointer's `event` where it is over a list a widget shows:
    /// a press on a row picks it, and the wheel over the list scrolls it.
    /// The pointer moving over a row lights it, and goes on. Returns
    /// whether the event was taken.
    pub(super) fn list_pointer<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        event: &PointerEvent,
    ) -> bool {
        let Some((layer, owner)) = self.pointer_list() else { return false };
        let text_size = self.tree.env().text_size;
        let at = Point::new(event.x / text_size, event.y / text_size);
        let chain = self.hit_at(at);
        let under = |path: &&Vec<usize>| path.starts_with(&[layer, 0]);
        let in_list = chain.iter().any(|path| path.starts_with(&[layer, 0]));
        let row = chain.iter().filter(under).find(|path| path.len() == 3).map(|path| path[2]);
        let (told, taken) = match event.kind {
            PointerKind::Move => (row.map(PopupEvent::Hover), false),
            PointerKind::Scroll { y, .. } if in_list => (Some(PopupEvent::Scroll(rows(y))), true),
            PointerKind::Button { pressed: true, .. } if in_list => {
                if self.press_held_back(app, &chain, at) {
                    return true;
                }
                self.guard.arrives(Some(By::Choice));
                (row.map(PopupEvent::Pick), true)
            }
            PointerKind::Button { pressed: false, .. } if in_list => {
                (row.map(PopupEvent::Release), false)
            }
            _ => (None, false),
        };
        if let Some(told) = told {
            let dispatched = self.tree.deliver(&[owner], &Event::Popup(told));
            self.send(app, &dispatched.sent);
        }
        taken
    }

    /// Takes the screen reader's press on a row of a list a widget shows,
    /// which picks it as the pointer's press does. Returns whether the
    /// request was one.
    pub(super) fn list_act<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        request: &accesskit::ActionRequest,
    ) -> bool {
        if request.action != accesskit::Action::Click {
            return false;
        }
        let Some(path) = self.tree.path_of(request.target_node) else { return false };
        let &[layer, 0, row] = path.as_slice() else { return false };
        let Some(owner) = self.list_owner(layer) else { return false };
        // They read the row by its place, as a press names it.
        if let Some(place) = self.tree.place_of(&path)
            && self.press_held_back(app, &[path, vec![layer, 0]], place.center())
        {
            return true;
        }
        self.guard.arrives(Some(By::Choice));
        let dispatched = self.tree.deliver(&[owner], &Event::Popup(PopupEvent::Pick(row)));
        self.send(app, &dispatched.sent);
        true
    }
}

/// How many rows the wheel's `delta` moves a list: one for each notch, in
/// the direction it points.
fn rows(delta: f64) -> isize {
    if delta > 0.0 {
        1
    } else if delta < 0.0 {
        -1
    } else {
        0
    }
}
