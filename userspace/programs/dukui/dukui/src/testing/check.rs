// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `check_accessibility`: the rules a window's screen reader tree is held
//! to, read from that tree as the screen reader reads it.
//!
//! Seven rules run: every control has a name, every image and icon the
//! reader reads has a description (a decorative one is not read at all),
//! and every control is at least 24 by 24 logical pixels, the smallest
//! touch target; a control's name holds the label it shows; names tell
//! controls apart, unless a named group around each does; the keyboard
//! reaches every control that can be used, by focus or by a shortcut;
//! and every element that can be dragged has a keyboard twin, a Cut,
//! Copy or Move To command that does the same (section 16.4). The
//! middle three are what switch access, voice control and braille lean
//! on (section 17.7). Each failure names the element, by
//! its role, its name or the nearest named element around it, and its
//! place.

use std::fmt::Write as _;

use reading::tree::{Node, Role as Reader, State, Tree};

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

/// Whether `node` is a control a person operates.
fn is_control(node: &Node) -> bool {
    CONTROLS.contains(&node.role)
}

/// The controls whose name leaves out the label they show: `given` holds
/// the name an element was given and the label its widget shows, by the
/// node's number.
fn lost_labels(tree: &Tree, given: &[(u32, String, String)]) -> Vec<String> {
    let mut failures = Vec::new();
    for (id, name, label) in given {
        let Some(node) = tree.node(*id) else { continue };
        let (name, label) = (as_read(name), as_read(label));
        if label.trim().is_empty() || name.to_lowercase().contains(&label.trim().to_lowercase()) {
            continue;
        }
        failures.push(format!(
            "{} shows {label:?} but is named {name:?}: a name holds the label, so that \"click \
             {label}\" reaches the control",
            named(tree, node)
        ));
    }
    failures
}

/// The names of the named elements around `node`, outermost first, but
/// for the window's own.
fn groups_around(tree: &Tree, node: &Node) -> Vec<String> {
    let mut names = Vec::new();
    let mut around = tree.parent(node.id);
    while let Some(parent) = around {
        let name = as_read(&parent.name);
        if parent.role != Reader::Window && !name.is_empty() {
            names.push(name);
        }
        around = tree.parent(parent.id);
    }
    names.reverse();
    names
}

/// The controls that share a name and a description with an earlier one,
/// when no named group around each tells them apart.
fn confusable(tree: &Tree) -> Vec<String> {
    let mut seen: Vec<(String, String, Vec<String>, &Node)> = Vec::new();
    let mut failures = Vec::new();
    for id in tree.order() {
        let Some(node) = tree.node(id).filter(|node| is_control(node)) else { continue };
        let name = as_read(&node.name);
        if name.trim().is_empty() {
            continue;
        }
        let key = (name, as_read(&node.description), groups_around(tree, node));
        if let Some((.., first)) = seen.iter().find(|(name, description, groups, _)| {
            (name, description, groups) == (&key.0, &key.1, &key.2)
        }) {
            failures.push(format!(
                "{} has the same name and description as {}: a named group around each, or a \
                 more exact name, tells them apart",
                named(tree, node),
                named(tree, first)
            ));
        } else {
            seen.push((key.0, key.1, key.2, node));
        }
    }
    failures
}

/// The controls the keyboard cannot reach: not among `reachable`, the
/// numbers of the nodes the focus can land on, and with no shortcut. A
/// control that cannot be used now is not asked to be reached.
fn out_of_reach(tree: &Tree, reachable: &[u32]) -> Vec<String> {
    let mut failures = Vec::new();
    for id in tree.order() {
        let Some(node) = tree.node(id).filter(|node| is_control(node)) else { continue };
        if node.is(State::Disabled) || reachable.contains(&id) || !node.hint.is_empty() {
            continue;
        }
        failures.push(format!(
            "{} cannot be reached by keyboard: it takes no focus and has no shortcut",
            named(tree, node)
        ));
    }
    failures
}

impl TestApp {
    /// Checks the window against the screen reader's rules: every control
    /// named, every image and icon described or decorative, every control
    /// at least 24 by 24 logical pixels, every name holding the label its
    /// control shows, names that tell controls apart, every control that
    /// can be used reached by keyboard, and every drag with a Cut, Copy
    /// or Move To command that the keyboard reaches from its element.
    ///
    /// # Panics
    ///
    /// When any element breaks a rule, naming each element and the rule.
    pub fn check_accessibility(&mut self) {
        let text_size = self.text_size();
        let reachable = self.reachable_numbers();
        let given = self.engine().host.shown().tree().given_names();
        let twinless = self.engine_mut().host.drags_without_twin();
        let tree = self.reader();
        let mut failures = Vec::new();
        for id in tree.order() {
            if let Some(node) = tree.node(id) {
                failures.extend(failures_of(tree, node, text_size));
            }
        }
        failures.extend(lost_labels(tree, &given));
        failures.extend(confusable(tree));
        failures.extend(out_of_reach(tree, &reachable));
        failures.extend(twinless.into_iter().map(|name| {
            format!(
                "{name} can be dragged, but no Cut, Copy or Move To command the keyboard \
                 reaches does the same"
            )
        }));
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

    /// A window holding `nodes`, each that no other holds as its child.
    fn window_of(nodes: Vec<Node>) -> Tree {
        let held: Vec<u32> = nodes.iter().flat_map(|node| node.children.clone()).collect();
        let ids: Vec<u32> =
            nodes.iter().map(|node| node.id).filter(|id| !held.contains(id)).collect();
        let mut all = vec![node(1, Reader::Window, "Editor", [0, 0, 640, 480], &ids)];
        all.extend(nodes);
        let mut tree = Tree::default();
        tree.apply(Update { root: Some(1), focus: Some(1), nodes: all, ..Update::default() });
        tree
    }

    #[test]
    fn a_control_the_keyboard_cannot_reach_fails() {
        let mut open = node(4, Reader::Button, "Open", [0, 40, 32, 32], &[]);
        open.hint = "Control+O".to_owned();
        let tree = window_of(vec![
            node(2, Reader::Button, "Save", [0, 0, 32, 32], &[]),
            node(3, Reader::Button, "Print", [0, 80, 32, 32], &[]),
            open,
        ]);
        assert_eq!(
            out_of_reach(&tree, &[2]),
            ["Role::Button \"Print\" at 0,80 cannot be reached by keyboard: it takes no focus \
              and has no shortcut"]
        );
    }

    #[test]
    fn a_disabled_control_is_not_asked_to_be_reached() {
        let mut off = node(2, Reader::Button, "Save", [0, 0, 32, 32], &[]);
        off.states.push(State::Disabled);
        assert!(out_of_reach(&window_of(vec![off]), &[]).is_empty());
    }

    #[test]
    fn names_tell_controls_apart_unless_a_named_group_does() {
        let told_apart = window_of(vec![
            node(2, Reader::Group, "Home", [0, 0, 100, 40], &[3]),
            node(3, Reader::Button, "Open", [0, 0, 32, 32], &[]),
            node(4, Reader::Group, "Work", [0, 40, 100, 40], &[5]),
            node(5, Reader::Button, "Open", [0, 40, 32, 32], &[]),
        ]);
        assert!(confusable(&told_apart).is_empty());
        let same = window_of(vec![
            node(2, Reader::Button, "Open", [0, 0, 32, 32], &[]),
            node(3, Reader::Button, "Open", [0, 40, 32, 32], &[]),
        ]);
        assert_eq!(
            confusable(&same),
            ["Role::Button \"Open\" at 0,40 has the same name and description as Role::Button \
              \"Open\" at 0,0: a named group around each, or a more exact name, tells them apart"]
        );
    }

    #[test]
    fn a_name_must_hold_the_label_its_control_shows() {
        let tree = window_of(vec![node(2, Reader::Button, "Store", [0, 0, 32, 32], &[])]);
        let given = [(2, "Store".to_owned(), "Save".to_owned())];
        assert_eq!(
            lost_labels(&tree, &given),
            ["Role::Button \"Store\" at 0,0 shows \"Save\" but is named \"Store\": a name holds \
              the label, so that \"click Save\" reaches the control"]
        );
        let holds = [(2, "Save the note".to_owned(), "save".to_owned())];
        assert!(lost_labels(&tree, &holds).is_empty());
    }
}
