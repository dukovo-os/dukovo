// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wheel with Ctrl held, which sizes the items of a list that takes
//! `.on_zoom` in place of scrolling it. The app hears whole steps, one for
//! each notch, and the parts of one that a fine wheel or the fingers on a
//! touchpad turn add up until they make one. An app that hears nothing has
//! a list without `.on_zoom`, or one that scrolls while a frame is drawn.

use crate::widget::{EventCx, Handled, ScrollDelta, ScrollPhase, notch};

use super::widget::ListWidget;

impl ListWidget {
    /// Sizes the items where `scroll` came with Ctrl held and the app wants
    /// to hear of that; none where it is to scroll.
    pub(super) fn sized(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Option<Handled> {
        let held = scroll.modifiers();
        // Fingers that began to scroll go on until they lift.
        let scrolls = scroll.precise() && self.coasting.active() && !self.coasting.moving();
        if !held.control || held.alt || held.logo || scrolls || self.frame_drawn() {
            self.turned = 0.0;
            return None;
        }
        // Whether the app wants it does not depend on how far it turned.
        self.source.zoom(0)?;
        if scroll.phase() == ScrollPhase::Begin {
            self.turned = 0.0;
        }
        // Away from the person is up, and makes the items larger.
        self.turned -= scroll.delta().y / notch();
        let steps = self.turned.trunc();
        self.turned -= steps;
        if steps != 0.0
            && let Some(act) = self.source.zoom(steps as i32)
        {
            cx.send(act);
        }
        Some(Handled::Yes)
    }
}
