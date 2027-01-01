// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which gestures of the window's elements have no other way (sections 16.7
//! and 17.3 of the design): what only a pan or a long press does is out of
//! reach for those who use the keyboard, a switch or the screen reader.
//!
//! What a long press sends by name is looked for: a control, a shortcut or a
//! menu that the keyboard opens at the element sends the same command. What a
//! pan does, or a long press with a command of the app's own, has no name to
//! look for. There the element is one the keyboard works on, or has or lies
//! over one: a card that is a button, a table whose canvas takes the arrow
//! keys. That the keys do the same is for the app's own tests.

use dukui_platform::Platform;

use super::drag::behind_wrappers;
use super::keys::{Reached, node_at};
use super::{Common, WindowHost};
use crate::element::Node;

/// Which gesture has no other way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lone {
    Pan,
    LongPress,
}

/// Adds the path of each element of `node`, which is at `path`, that has a
/// gesture to `into`.
fn with_gestures(node: &Node, path: &mut Vec<usize>, into: &mut Vec<(Vec<usize>, Lone)>) {
    if node.modifiers.pan.is_some() {
        into.push((path.clone(), Lone::Pan));
    }
    if node.modifiers.long_press.is_some() {
        into.push((path.clone(), Lone::LongPress));
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        with_gestures(child, path, into);
        path.pop();
    }
}

/// Adds the path of each node of `node`, which is at `path`, that has the
/// command `id` in a menu, or offers it to one, to `into`.
fn with_command(node: &Node, id: &str, path: &mut Vec<usize>, into: &mut Vec<Vec<usize>>) {
    if node.offers.iter().any(|act| act.command.id() == id) {
        into.push(path.clone());
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        with_command(child, id, path, into);
        path.pop();
    }
}

impl WindowHost {
    /// The serial of each element with a gesture that has no other way, what
    /// names it, and the gesture. Behind a modal dialog there are none.
    pub(crate) fn gestures_alone<P: Platform>(
        &mut self,
        app: &mut Common<P>,
    ) -> Vec<(u64, String, Lone)> {
        let view = self.view.clone().filter(|_| self.surfaces.modal().is_none());
        let Some(view) = view else { return Vec::new() };
        let mut found = Vec::new();
        with_gestures(&view, &mut Vec::new(), &mut found);
        found.retain(|(path, gesture)| match gesture {
            Lone::Pan => !self.tree.keyboard_works_on(path),
            Lone::LongPress => !self.long_press_has_twin(app, &view, path),
        });
        let named = found.into_iter().filter_map(|(path, gesture)| {
            let (serial, name) = self.named_at(&path)?;
            Some((serial, name, gesture))
        });
        named.collect()
    }

    /// Whether something else does what a long press of the element at `path`
    /// of `view` does.
    fn long_press_has_twin<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        path: &[usize],
    ) -> bool {
        let Some(element) = node_at(view, path) else { return true };
        let named = element.modifiers.long_press.as_ref().and_then(|pressed| pressed.sends);
        let Some(id) = named else { return self.tree.keyboard_works_on(path) };
        if self.tree.senders().iter().any(|(_, _, act)| act.command.id() == id) {
            return true;
        }
        let by_key = self.reachable_from(app, view, path).iter().any(|found| {
            let reached = match &found.reached {
                Reached::Act(_, act) => act.command.id(),
                Reached::Keyed(_, command) => command.id(),
                Reached::Standard(..) | Reached::Own(_) => return false,
            };
            reached == id && !found.keys.is_empty()
        });
        // The element offers what its own long press sends, which is no other
        // way. Its context menu is one where the keyboard gets to it.
        let own = behind_wrappers(view, path);
        let mut menus = Vec::new();
        with_command(view, id, &mut Vec::new(), &mut menus);
        menus.retain(|menu| *menu != own);
        let is_here = |menu: &Vec<usize>| menu.starts_with(path) || path.starts_with(menu);
        let elsewhere = menus.iter().any(|menu| !is_here(menu));
        by_key || elsewhere || (!menus.is_empty() && self.tree.keyboard_works_on(path))
    }
}
