// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Left and Right between the columns of a column browser
//! (`collection::browser`), once no widget and no group took them: the
//! focus goes to the widget of the column beside that had it last, else to
//! its first stop.

use super::WindowTree;
use super::focus::focusable;
use crate::widget::Focus;
use crate::window_tree::env::Direction;

impl WindowTree {
    /// Moves the focus from the column it is in to the one on its right
    /// (`rightward`) or left on the screen, passing over columns with
    /// nothing that takes it. Nothing moves at the first and last column,
    /// or outside a browser.
    pub(crate) fn step_column(&mut self, rightward: bool) {
        let Some(path) = self.focus().map(<[usize]>::to_vec) else { return };
        let browser = (0..path.len()).rev().find_map(|depth| {
            let node = self.retained(&path[..depth])?;
            let count = node.state.as_ref()?.columns()?;
            (path[depth] < count).then_some((depth, count, node.laid.direction))
        });
        let Some((depth, count, direction)) = browser else { return };
        let at = path[depth];
        let onward = rightward != (direction == Direction::RightToLeft);
        let beside: Vec<usize> =
            if onward { (at + 1..count).collect() } else { (0..at).rev().collect() };
        let mut column = path[..depth].to_vec();
        for index in beside {
            column.push(index);
            if let Some(target) =
                self.remembered_within(&column).or_else(|| self.stop_within(&column))
            {
                self.set_focus(Some(target));
                self.show_ring(true);
                return;
            }
            column.pop();
        }
    }

    /// The widget under the one at `path` that had the focus last, if it
    /// still takes it.
    fn remembered_within(&self, path: &[usize]) -> Option<Vec<usize>> {
        let relative = self.focus.remembered.get(&self.retained(path)?.serial)?;
        let target = [path, relative].concat();
        self.retained(&target).is_some_and(|node| focusable(node) == Focus::Stop).then_some(target)
    }
}
