// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules a window's screen reader tree is held to, read from that tree
//! as the screen reader reads it (section 17.3 of the design): the
//! inspector lists what breaks them, and `TestApp::check_accessibility`
//! fails.
//!
//! Seven rules run: every control has a name, every image and icon the
//! reader reads has a description (a decorative one is not read at all),
//! and a finger has at least 24 by 24 logical pixels for every control
//! (section 16.3), however small it is drawn; a control's name holds the
//! label it shows; names tell controls apart, unless a named group around
//! each does, they are in two rows of a collection, which the screen reader
//! tells apart by their places, or they are on two surfaces, such as a menu
//! and the window;
//! the keyboard reaches every control that can be used, by focus or by a
//! shortcut;
//! and every element that can be dragged has a keyboard twin, a Cut,
//! Copy or Move To command that does the same (section 16.4). The
//! middle three are what switch access, voice control and braille lean
//! on (section 17.7). Each failure names the element, by its role, its
//! name or the nearest named element around it, and its place.

use std::fmt::Write as _;

use dukui_render::geometry::Size;
use reading::tree::{Node, Role as Reader, State, Tree};

use super::read::{as_read, described};

/// The smallest side of a touch target, in logical pixels: what WCAG 2.2
/// asks for.
const LEAST_TARGET: f64 = 24.0;

/// The rows of a list, a tree and a menu. They stand against each other, as
/// high as the theme and the person's text ask, and the arrows go through
/// them from the list, the field or the menu that shows them.
const ROWS: [Reader; 5] = [
    Reader::Item,
    Reader::TreeItem,
    Reader::MenuItem,
    Reader::CheckMenuItem,
    Reader::RadioMenuItem,
];

/// What a surface over the window is to the reader, each with controls of
/// its own.
const SURFACES: [Reader; 3] = [Reader::Menu, Reader::Dialog, Reader::AlertDialog];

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

/// What the rules found wrong with `node` alone, if anything.
fn failures_of(tree: &Tree, node: &Node) -> Vec<String> {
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
    failures
}

/// The controls that leave a finger too little room: `rooms` holds the
/// width and height of the place where a touch is for each control that
/// takes the focus, none for one that is out of sight. Another control,
/// such as a part that a canvas draws, has the place it is drawn in, which
/// the reader's tree holds in points at `text_size`.
fn crowded(tree: &Tree, rooms: &[(u32, Option<Size>)], text_size: f64) -> Vec<String> {
    let mut failures = Vec::new();
    for id in tree.order() {
        let Some(node) = tree.node(id).filter(|node| is_control(node)) else { continue };
        if ROWS.contains(&node.role) || node.is(State::Disabled) {
            continue;
        }
        let (room, spare) = match rooms.iter().find(|(number, _)| *number == id) {
            Some((_, Some(room))) => (*room, 0.0),
            Some((_, None)) => continue,
            None => {
                let Some([_, _, width, height]) = node.at else { continue };
                let logical = |points: i32| f64::from(points) / text_size;
                // The reader's places are whole points.
                (Size::new(logical(width), logical(height)), 1.0 / text_size)
            }
        };
        if room.width.min(room.height) < LEAST_TARGET - spare {
            failures.push(format!(
                "{} leaves a finger {:.0} by {:.0} logical pixels between the controls around \
                 it, less than the {LEAST_TARGET} by {LEAST_TARGET} of a touch target",
                named(tree, node),
                room.width,
                room.height
            ));
        }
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

/// The number of the nearest surface over the window that holds `node`.
fn surface_of(tree: &Tree, node: &Node) -> Option<u32> {
    let mut around = tree.parent(node.id);
    while let Some(parent) = around {
        if SURFACES.contains(&parent.role) {
            return Some(parent.id);
        }
        around = tree.parent(parent.id);
    }
    None
}

/// The number of the row of a collection that `node` is or is in, if any.
fn row_of(tree: &Tree, node: &Node, rows: &[u32]) -> Option<u32> {
    let mut at = Some(node);
    while let Some(node) = at {
        if rows.contains(&node.id) {
            return Some(node.id);
        }
        at = tree.parent(node.id);
    }
    None
}

/// What tells a control from another: its name, its description, the named
/// groups around it, its row and its surface.
type Told = (String, String, Vec<String>, Option<u32>, Option<u32>);

/// The controls that share a name and a description with an earlier one of
/// their surface and their row, when no named group around each tells them
/// apart. `rows` holds the numbers of the rows of the collections.
fn confusable(tree: &Tree, rows: &[u32]) -> Vec<String> {
    let mut seen: Vec<(Told, &Node)> = Vec::new();
    let mut failures = Vec::new();
    for id in tree.order() {
        let Some(node) = tree.node(id).filter(|node| is_control(node)) else { continue };
        let name = as_read(&node.name);
        if name.trim().is_empty() {
            continue;
        }
        let (groups, surface) = (groups_around(tree, node), surface_of(tree, node));
        let row = row_of(tree, node, rows);
        let key = (name, as_read(&node.description), groups, row, surface);
        if let Some((_, first)) = seen.iter().find(|(earlier, _)| *earlier == key) {
            failures.push(format!(
                "{} has the same name and description as {}: a named group around each, or a \
                 more exact name, tells them apart",
                named(tree, node),
                named(tree, first)
            ));
        } else {
            seen.push((key, node));
        }
    }
    failures
}

/// The controls the keyboard cannot reach: not among `reachable`, the
/// numbers of the nodes the focus can land on, and with no shortcut. A
/// control that cannot be used now is not asked to be reached, the arrows
/// reach a row, and F10 a menu bar's menus.
fn out_of_reach(tree: &Tree, reachable: &[u32]) -> Vec<String> {
    let mut failures = Vec::new();
    for id in tree.order() {
        let Some(node) = tree.node(id).filter(|node| is_control(node)) else { continue };
        let in_menu_bar = tree.parent(id).is_some_and(|parent| parent.role == Reader::MenuBar);
        if ROWS.contains(&node.role)
            || node.is(State::Disabled)
            || reachable.contains(&id)
            || !node.hint.is_empty()
            || in_menu_bar
        {
            continue;
        }
        failures.push(format!(
            "{} cannot be reached by keyboard: it takes no focus and has no shortcut",
            named(tree, node)
        ));
    }
    failures
}

/// What the rules are held against beside the window's tree.
pub(crate) struct Window<'a> {
    pub(crate) tree: &'a Tree,
    /// The text size, from 1.
    pub(crate) text_size: f64,
    /// The numbers of the nodes the focus can land on.
    pub(crate) reachable: &'a [u32],
    /// For each control that takes the focus, its node's number, and the
    /// width and height of the place where a touch is for it, none when it
    /// is out of sight.
    pub(crate) rooms: &'a [(u32, Option<Size>)],
    /// For each element that was given a name: its node's number, the
    /// name, and the label its widget shows.
    pub(crate) given: &'a [(u32, String, String)],
    /// The numbers of the nodes that are rows of a list, a tree or a
    /// table, or cells of a grid.
    pub(crate) rows: &'a [u32],
    /// What names each element that drags with no keyboard twin.
    pub(crate) twinless: Vec<String>,
}

/// Every rule `window` breaks, each naming the element and the rule.
pub(crate) fn check(window: Window<'_>) -> Vec<String> {
    let Window { tree, text_size, reachable, rooms, given, rows, twinless } = window;
    let mut failures = Vec::new();
    for id in tree.order() {
        if let Some(node) = tree.node(id) {
            failures.extend(failures_of(tree, node));
        }
    }
    failures.extend(crowded(tree, rooms, text_size));
    failures.extend(lost_labels(tree, given));
    failures.extend(confusable(tree, rows));
    failures.extend(out_of_reach(tree, reachable));
    failures.extend(twinless.into_iter().map(|name| {
        format!(
            "{name} can be dragged, but no Cut, Copy or Move To command the keyboard reaches does \
             the same"
        )
    }));
    failures
}

#[cfg(test)]
mod tests {
    use reading::tree::Update;

    use super::*;

    fn node(id: u32, role: Reader, name: &str, at: [i32; 4], children: &[u32]) -> Node {
        let name = name.to_owned();
        Node { id, role, name, at: Some(at), children: children.to_vec(), ..Node::default() }
    }

    /// The failures of every node of a window holding `nodes` under a group
    /// named "Tools".
    fn failures(nodes: Vec<Node>) -> Vec<String> {
        let ids: Vec<u32> = nodes.iter().map(|node| node.id).collect();
        let mut all = vec![
            node(1, Reader::Window, "Editor", [0, 0, 640, 480], &[2]),
            node(2, Reader::Group, "Tools", [0, 0, 640, 48], &ids),
        ];
        all.extend(nodes);
        let mut tree = Tree::default();
        tree.apply(Update { root: Some(1), focus: Some(1), nodes: all, ..Update::default() });
        let of_each = tree.order().into_iter().filter_map(|id| tree.node(id));
        of_each.flat_map(|node| failures_of(&tree, node)).collect()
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
    fn a_control_without_room_for_a_finger_fails() {
        let tree = window_of(vec![
            node(2, Reader::Check, "Mute", [100, 100, 16, 16], &[]),
            node(3, Reader::Radio, "Play", [0, 0, 16, 16], &[]),
            node(4, Reader::Label, "Saved", [0, 60, 30, 12], &[]),
        ]);
        let rooms = |mute| [(2, mute), (3, Some(Size::new(40.0, 40.0)))];
        assert_eq!(
            crowded(&tree, &rooms(Some(Size::new(40.0, 19.6))), 1.0),
            ["Role::CheckBox \"Mute\" at 100,100 leaves a finger 40 by 20 logical pixels between \
              the controls around it, less than the 24 by 24 of a touch target"]
        );
        assert!(crowded(&tree, &rooms(Some(Size::new(24.0, 24.0))), 1.0).is_empty());
        assert!(crowded(&tree, &rooms(None), 1.0).is_empty(), "one out of sight");
    }

    #[test]
    fn a_control_that_takes_no_focus_has_the_room_it_is_drawn_in() {
        let part = |side| window_of(vec![node(2, Reader::Button, "Peak", [0, 0, 40, side], &[])]);
        assert_eq!(crowded(&part(10), &[], 1.0).len(), 1);
        assert!(crowded(&part(24), &[], 1.0).is_empty());
        // 24 pixels at 110 percent are 26.4 points, which the tree rounds.
        assert!(crowded(&part(26), &[], 1.1).is_empty());
        assert_eq!(crowded(&part(40), &[], 2.0).len(), 1, "20 pixels at 200 percent");
    }

    #[test]
    fn the_rows_of_a_list_and_of_a_menu_are_as_high_as_their_text() {
        let rows = [Reader::Item, Reader::TreeItem, Reader::MenuItem, Reader::CheckMenuItem];
        let rows = (3..).zip(rows).map(|(id, role)| node(id, role, "Row", [0, 0, 200, 17], &[]));
        let tree = window_of(rows.collect());
        assert!(crowded(&tree, &[], 1.0).is_empty());
        assert!(out_of_reach(&tree, &[]).is_empty(), "the arrows reach them");
    }

    #[test]
    fn a_menu_bar_s_menus_are_reached_with_f10() {
        let file = node(4, Reader::PopupButton, "File", [0, 0, 40, 24], &[]);
        let bar = node(3, Reader::MenuBar, "", [0, 0, 640, 24], &[4]);
        assert!(out_of_reach(&window_of(vec![bar, file]), &[]).is_empty());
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
        assert!(confusable(&told_apart, &[]).is_empty());
        let on_a_menu = window_of(vec![
            node(2, Reader::Check, "Pinned", [0, 0, 32, 32], &[]),
            node(3, Reader::Menu, "", [0, 40, 100, 40], &[4]),
            node(4, Reader::Check, "Pinned", [0, 40, 32, 32], &[]),
        ]);
        assert!(confusable(&on_a_menu, &[]).is_empty());
        let same = window_of(vec![
            node(2, Reader::Button, "Open", [0, 0, 32, 32], &[]),
            node(3, Reader::Button, "Open", [0, 40, 32, 32], &[]),
        ]);
        assert_eq!(
            confusable(&same, &[]),
            ["Role::Button \"Open\" at 0,40 has the same name and description as Role::Button \
              \"Open\" at 0,0: a named group around each, or a more exact name, tells them apart"]
        );
    }

    #[test]
    fn rows_of_one_name_are_told_apart_by_their_places() {
        let tree = window_of(vec![
            node(2, Reader::Item, "Untitled", [0, 0, 100, 32], &[3, 4]),
            node(3, Reader::Button, "Delete", [0, 0, 32, 32], &[]),
            node(4, Reader::Button, "Delete", [40, 0, 32, 32], &[]),
            node(5, Reader::Item, "Untitled", [0, 40, 100, 32], &[6]),
            node(6, Reader::Button, "Delete", [0, 40, 32, 32], &[]),
        ]);
        // Two controls of one row act alike by name.
        let found = confusable(&tree, &[2, 5]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("Role::Button \"Delete\" at 40,0"), "{found:?}");
        // Items that are no collection's rows have no place to go by.
        assert_eq!(confusable(&tree, &[]).len(), 3);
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
