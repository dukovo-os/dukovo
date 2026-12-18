// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `check_accessibility`: the rules a window's screen reader tree is held
//! to, read from that tree as the screen reader reads it.
//!
//! Three rules run: every control has a name, every image and icon the
//! reader reads has a description (a decorative one is not read at all),
//! and every control is at least 24 by 24 logical pixels, the smallest
//! touch target. Each failure names the element, by its role, its name
//! or the nearest named element around it, and its place.

use std::fmt::Write as _;

use reading::tree::{Node, Role as Reader, Tree};

use super::TestApp;
use super::found::{as_read, described};

/// The smallest side of a touch target, in logical pixels.
const TARGET_SIDE: f64 = 24.0;

/// The roles a person operates: each needs a name, and room for a finger.
const CONTROLS: [Reader; 22] = [
    Reader::Button,
    Reader::ToggleButton,
    Reader::PopupButton,
    Reader::Check,
    Reader::Switch,
    Reader::Radio,
    Reader::ComboBox,
    Reader::Slider,
    Reader::SpinButton,
    Reader::Field,
    Reader::SearchField,
    Reader::PasswordField,
    Reader::DateField,
    Reader::TimeField,
    Reader::Link,
    Reader::Tab,
    Reader::MenuItem,
    Reader::CheckMenuItem,
    Reader::RadioMenuItem,
    Reader::Item,
    Reader::TreeItem,
    Reader::Terminal,
];

/// What the rules found wrong with `node`, if anything, in a window at
/// `text_size`: the reader's places are in points, and a touch target is
/// measured in logical pixels.
fn failures_of(tree: &Tree, node: &Node, text_size: f64) -> Vec<String> {
    let mut failures = Vec::new();
    let control = CONTROLS.contains(&node.role);
    if control && as_read(&node.name).trim().is_empty() {
        failures.push(format!("{} has no name", named(tree, node)));
    }
    if node.role == Reader::Image
        && as_read(&node.name).trim().is_empty()
        && as_read(&node.description).trim().is_empty()
    {
        failures.push(format!(
            "{} has no description: describe it, or make it decorative so the screen reader \
             skips it",
            named(tree, node)
        ));
    }
    let logical = |points: i32| f64::from(points) / text_size;
    if let Some([_, _, width, height]) = node.at.filter(|_| control).map(|at| at.map(logical))
        && (width < TARGET_SIDE || height < TARGET_SIDE)
    {
        failures.push(format!(
            "{} is {width} by {height} logical pixels, smaller than a touch target's \
             {TARGET_SIDE} by {TARGET_SIDE}",
            named(tree, node)
        ));
    }
    failures
}

/// `node` as a failure names it: as the screen reader reads it, with the
/// nearest named element around it when it has no name of its own, and
/// its place.
fn named(tree: &Tree, node: &Node) -> String {
    let mut out = described(node);
    if as_read(&node.name).is_empty() {
        let mut around = tree.parent(node.id);
        while let Some(parent) = around {
            if !as_read(&parent.name).is_empty() {
                let _ = write!(out, " inside {}", described(parent));
                break;
            }
            around = tree.parent(parent.id);
        }
    }
    if let Some([x, y, _, _]) = node.at {
        let _ = write!(out, " at {x},{y}");
    }
    out
}

impl TestApp {
    /// Checks the window against the screen reader's rules: every control
    /// named, every image and icon described or decorative, and every
    /// control at least 24 by 24 logical pixels.
    ///
    /// # Panics
    ///
    /// When any element breaks a rule, naming each element and the rule.
    pub fn check_accessibility(&mut self) {
        let text_size = self.text_size();
        let tree = self.reader();
        let mut failures = Vec::new();
        for id in tree.order() {
            if let Some(node) = tree.node(id) {
                failures.extend(failures_of(tree, node, text_size));
            }
        }
        assert!(
            failures.is_empty(),
            "the window breaks {} of the screen reader's rules:\n  {}",
            failures.len(),
            failures.join("\n  ")
        );
    }
}

#[cfg(test)]
mod tests {
    use reading::tree::Update;

    use super::*;

    fn node(id: u32, role: Reader, name: &str, at: [i32; 4], children: &[u32]) -> Node {
        let name = name.to_owned();
        Node { id, role, name, at: Some(at), children: children.to_vec(), ..Node::default() }
    }

    /// The failures of every node of a window at 100 percent text holding
    /// `nodes` under a group named "Tools".
    fn failures(nodes: Vec<Node>) -> Vec<String> {
        failures_at(nodes, 1.0)
    }

    /// As [`failures`], in a window at `text_size`.
    fn failures_at(nodes: Vec<Node>, text_size: f64) -> Vec<String> {
        let ids: Vec<u32> = nodes.iter().map(|node| node.id).collect();
        let mut all = vec![
            node(1, Reader::Window, "Editor", [0, 0, 640, 480], &[2]),
            node(2, Reader::Group, "Tools", [0, 0, 640, 48], &ids),
        ];
        all.extend(nodes);
        let mut tree = Tree::default();
        tree.apply(Update { root: Some(1), focus: Some(1), nodes: all, ..Update::default() });
        tree.order()
            .iter()
            .filter_map(|id| tree.node(*id))
            .flat_map(|node| failures_of(&tree, node, text_size))
            .collect()
    }

    #[test]
    fn a_named_described_and_roomy_window_passes() {
        let mut picture = node(4, Reader::Image, "", [40, 0, 16, 16], &[]);
        picture.description = "A red flag".to_owned();
        let found = failures(vec![node(3, Reader::Button, "Save", [0, 0, 32, 32], &[]), picture]);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_control_without_a_name_is_named_by_what_holds_it() {
        let found =
            failures(vec![node(3, Reader::Button, "\u{2068}\u{2069}", [8, 4, 32, 32], &[])]);
        assert_eq!(found, ["Role::Button inside Role::Group \"Tools\" at 8,4 has no name"]);
        let unnamed = failures(vec![node(3, Reader::Check, "", [8, 4, 32, 32], &[])]);
        assert_eq!(unnamed, ["Role::CheckBox inside Role::Group \"Tools\" at 8,4 has no name"]);
    }

    #[test]
    fn an_image_without_a_description_fails() {
        let found = failures(vec![node(3, Reader::Image, "", [0, 0, 16, 16], &[])]);
        assert_eq!(found.len(), 1);
        assert!(
            found[0]
                .starts_with("Role::Image inside Role::Group \"Tools\" at 0,0 has no description"),
            "{found:?}"
        );
        assert!(failures(vec![node(3, Reader::Image, "Logo", [0, 0, 16, 16], &[])]).is_empty());
    }

    #[test]
    fn a_control_smaller_than_a_touch_target_fails() {
        let found = failures(vec![node(3, Reader::Button, "Close", [600, 0, 20, 32], &[])]);
        assert_eq!(
            found,
            ["Role::Button \"Close\" at 600,0 is 20 by 32 logical pixels, smaller than a touch \
              target's 24 by 24"]
        );
        let label = node(4, Reader::Label, "Saved", [0, 0, 30, 12], &[]);
        assert!(failures(vec![label]).is_empty(), "text needs no room for a finger");
    }

    #[test]
    fn a_touch_target_is_measured_in_logical_pixels_at_any_text_size() {
        let wide = || node(3, Reader::Button, "Close", [600, 0, 40, 48], &[]);
        let found = failures_at(vec![wide()], 2.0);
        assert_eq!(
            found,
            ["Role::Button \"Close\" at 600,0 is 20 by 24 logical pixels, smaller than a touch \
              target's 24 by 24"]
        );
        assert!(
            failures(vec![wide()]).is_empty(),
            "40 points are 40 logical pixels at 100 percent"
        );
    }
}
