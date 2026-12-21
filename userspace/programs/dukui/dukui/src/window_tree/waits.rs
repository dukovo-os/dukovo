// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What widgets wait for from the window host besides a layout: the
//! suggestions a field lists (`controls::field::suggestions`) and the
//! moment a surface that goes away on its own is due to (a slider's value
//! tip). See `host/waits.rs` for how the host answers.

use std::time::Duration;

use super::{WindowTree, focus, mark_path};
use crate::controls::{Offered, SuggestionsAsk, TokenLook};
use crate::text::Text;
use crate::widget::Dirty;

impl WindowTree {
    /// The suggestions that wait for the window, each with the path of the
    /// field that lists them, in tree order.
    pub(crate) fn suggestions_asks(&self) -> Vec<(Vec<usize>, SuggestionsAsk)> {
        let Some(root) = self.root.as_ref() else { return Vec::new() };
        let mut asks = Vec::new();
        focus::walk(root, &mut Vec::new(), &mut |node, path| {
            if let Some(ask) = node.state.as_ref().and_then(|widget| widget.suggestions_ask()) {
                asks.push((path.to_vec(), ask));
            }
        });
        asks
    }

    /// Gives the field at `path` the suggestions it asked for, and returns
    /// what the screen reader is to say of them, in order.
    pub(crate) fn suggestions_give(
        &mut self,
        path: &[usize],
        offered: Option<Vec<Offered>>,
        looks: Option<Vec<Option<TokenLook>>>,
    ) -> Vec<Text> {
        let Some(root) = self.root.as_mut() else { return Vec::new() };
        let mut node = &mut *root;
        for &index in path {
            let Some(child) = node.children.get_mut(index) else { return Vec::new() };
            node = child;
        }
        let Some(widget) = node.state.as_mut() else { return Vec::new() };
        let said = widget.suggestions_give(offered, looks);
        mark_path(root, path, Dirty::ALL);
        said
    }

    /// When the first widget that waits for the clock is due, on the
    /// window's clock.
    pub(crate) fn widgets_due(&self) -> Option<Duration> {
        let root = self.root.as_ref()?;
        let mut first: Option<Duration> = None;
        focus::walk(root, &mut Vec::new(), &mut |node, _| {
            if let Some(due) = node.state.as_ref().and_then(|widget| widget.due()) {
                first = Some(first.map_or(due, |first| first.min(due)));
            }
        });
        first
    }

    /// Tells each widget that was due by `now` that it is. Returns whether
    /// any changed what it shows.
    pub(crate) fn tick_widgets(&mut self, now: Duration) -> bool {
        let Some(root) = self.root.as_ref() else { return false };
        let mut ready = Vec::new();
        focus::walk(root, &mut Vec::new(), &mut |node, path| {
            if node.state.as_ref().and_then(|widget| widget.due()).is_some_and(|due| due <= now) {
                ready.push(path.to_vec());
            }
        });
        let mut changed = false;
        for path in ready {
            let Some(root) = self.root.as_mut() else { break };
            let mut node = &mut *root;
            for &index in &path {
                let Some(child) = node.children.get_mut(index) else { break };
                node = child;
            }
            if node.state.as_mut().is_some_and(|widget| widget.tick(now)) {
                mark_path(root, &path, Dirty::ALL);
                changed = true;
            }
        }
        changed
    }
}
