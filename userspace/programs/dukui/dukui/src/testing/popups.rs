// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a test reads of the popups the window's widgets declare, before
//! the window server places them: the edge of the anchor each hangs from
//! and the way it lies, which tests of a right-to-left window compare.

use super::TestApp;

impl TestApp {
    /// The popups the widgets declare, in reading order: each one's anchor
    /// edge and gravity.
    #[cfg(test)]
    pub(crate) fn declared_popups(&mut self) -> Vec<(crate::widget::Edge, crate::widget::Edge)> {
        use crate::widget::SurfaceKind;
        self.show();
        self.engine()
            .host
            .shown()
            .tree()
            .surfaces()
            .into_iter()
            .filter_map(|declared| match declared.surface.kind {
                SurfaceKind::Popup { anchor_edge, gravity, .. } => Some((anchor_edge, gravity)),
                _ => None,
            })
            .collect()
    }
}
