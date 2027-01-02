// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules a window's screen reader tree is held to, read from that tree
//! as the screen reader reads it (section 17.3 of the design): the
//! inspector lists what breaks them, and `TestApp::check_accessibility`
//! fails.
//!
//! Seven rules run: every control, list, grid and table has a name, every
//! image and icon the reader reads has a description (a decorative one is
//! not read at all),
//! and a finger has at least 24 by 24 logical pixels for every control
//! (section 16.3), however small it is drawn; a control's name holds the
//! label it shows; names tell controls apart, unless a named group around
//! each does, they are in two rows of a collection, which the screen reader
//! tells apart by their places, they are on two surfaces, such as a menu
//! and the window, or they do the same;
//! the keyboard reaches every control that can be used, by focus or by a
//! shortcut;
//! every element that can be dragged has a keyboard twin, a Cut,
//! Copy or Move To command that does the same (section 16.4);
//! and what a gesture does has another way (`host/other_way.rs`). The
//! middle three are what switch access, voice control and braille lean
//! on (section 17.7). Each failure names the element, by its role, its
//! name or the nearest named element around it, and its place.
//!
//! What a preview is also held to, read from its picture, is in
//! `testing/drawn.rs`; [`Rule`] names all of them.

use std::fmt::Write as _;

use dukui_render::geometry::Size;
use reading::tree::{Node, Role as Reader, State, Tree};

use super::read::{as_read, described};
use crate::host::Lone;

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

/// What a window is held to, each by its name in dukovo-check(7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// A control, a picture or an icon has a name.
    Nameless,
    /// Words stand out from what is behind them.
    Contrast,
    /// Words show whole.
    CutWords,
    /// The keyboard reaches every control.
    OutOfReach,
    /// A control leaves a finger room.
    SmallTarget,
    /// Nothing covers a control.
    Overlap,
    /// Names tell controls apart.
    Names,
    /// A name holds the label its control shows.
    Labels,
    /// What can be dragged can be moved by keyboard.
    Drags,
    /// What a gesture does, something else does too.
    Gestures,
    /// An app that is refused everything still shows what to do.
    Refused,
    /// A window comes to rest.
    Restless,
}

impl Rule {
    /// Its name, as `#[dukui::allow(..)]` takes it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Rule::Nameless => "nameless",
            Rule::Contrast => "contrast",
            Rule::CutWords => "cut-words",
            Rule::OutOfReach => "out-of-reach",
            Rule::SmallTarget => "small-target",
            Rule::Overlap => "overlap",
            Rule::Names => "names",
            Rule::Labels => "labels",
            Rule::Drags => "drags",
            Rule::Gestures => "gestures",
            Rule::Refused => "refused",
            Rule::Restless => "restless",
        }
    }
}

/// What breaks a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Culprit {
    /// The element of this number in the reader's tree.
    Node(u32),
    /// The element of this serial.
    Element(u64),
    /// The whole window.
    #[cfg(feature = "preview")]
    Window,
}

/// A rule that is broken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) rule: Rule,
    pub(crate) culprit: Culprit,
    /// The element and what is wrong with it, as a sentence.
    pub(crate) what: String,
    /// The same in a few words, for beneath a picture.
    pub(crate) short: String,
}

impl Finding {
    /// `node`, of which `wrong` says what is wrong, in a sentence and in a
    /// few words.
    fn of(tree: &Tree, node: &Node, rule: Rule, wrong: (&str, &str)) -> Finding {
        let (sentence, words) = wrong;
        Finding {
            rule,
            culprit: Culprit::Node(node.id),
            what: format!("{} {sentence}", named(tree, node)),
            short: format!("the {} {words}", called(node.role)),
        }
    }
}

/// The collections a person goes into: each needs a name that says what it
/// holds, since the screen reader reads "list, 12 items" for any other.
const COLLECTIONS: [Reader; 3] = [Reader::List, Reader::Grid, Reader::Table];

/// What a developer calls an element of `role`.
pub(crate) fn called(role: Reader) -> &'static str {
    match role {
        Reader::Button => "button",
        Reader::ToggleButton => "toggle button",
        Reader::PopupButton => "menu button",
        Reader::Check => "check box",
        Reader::Switch => "switch",
        Reader::Radio => "radio button",
        Reader::ComboBox => "combo box",
        Reader::Slider => "slider",
        Reader::SpinButton => "number field",
        Reader::Field => "text field",
        Reader::SearchField => "search field",
        Reader::PasswordField => "password field",
        Reader::DateField => "date field",
        Reader::TimeField => "time field",
        Reader::Link => "link",
        Reader::Tab => "tab",
        Reader::MenuItem | Reader::CheckMenuItem | Reader::RadioMenuItem => "menu item",
        Reader::Item | Reader::TreeItem | Reader::Row => "row",
        Reader::Cell | Reader::GridCell => "cell",
        Reader::ColumnHeader | Reader::RowHeader => "header",
        Reader::Terminal => "terminal",
        Reader::List => "list",
        Reader::Grid => "grid",
        Reader::Table => "table",
        Reader::Image => "picture",
        Reader::Heading => "heading",
        Reader::Label => "text",
        _ => "element",
    }
}

/// What the rules found wrong with `node` alone, if anything.
fn failures_of(tree: &Tree, node: &Node) -> Vec<Finding> {
    let mut failures = Vec::new();
    let control = CONTROLS.contains(&node.role);
    if control && as_read(&node.name).trim().is_empty() {
        let wrong = ("has no name", "has no name");
        failures.push(Finding::of(tree, node, Rule::Nameless, wrong));
    }
    if COLLECTIONS.contains(&node.role) && as_read(&node.name).trim().is_empty() {
        let sentence = "has no name: a few words for what it holds, such as \"Files\", tell it \
                        from the other parts of the window";
        failures.push(Finding::of(tree, node, Rule::Nameless, (sentence, "has no name")));
    }
    if node.role == Reader::Image
        && as_read(&node.name).trim().is_empty()
        && as_read(&node.description).trim().is_empty()
    {
        let sentence = "has no description: describe it, or make it decorative so the screen \
                        reader skips it";
        let wrong = (sentence, "has no description");
        failures.push(Finding::of(tree, node, Rule::Nameless, wrong));
    }
    failures
}

/// The drawings, such as a drawn choice's, that nothing describes.
fn unsaid(tree: &Tree, undescribed: &[u32]) -> Vec<Finding> {
    let sentence = "is drawn and nothing describes it: `.describe(..)` says what the drawing \
                    shows beyond the name";
    let drawn = undescribed.iter().filter_map(|&id| tree.node(id));
    let wrong = (sentence, "has no description");
    drawn.map(|node| Finding::of(tree, node, Rule::Nameless, wrong)).collect()
}

/// The controls that leave a finger too little room: `rooms` holds the
/// width and height of the place where a touch is for each control that
/// takes the focus. Another control, such as a part that a canvas draws,
/// has the place it is drawn in, which the reader's tree holds in points at
/// `text_size`. One of `reachable` with no room is out of view.
/// The parts `in_lines` of a text are as tall as its lines.
fn crowded(
    tree: &Tree,
    rooms: &[(u32, Size)],
    (reachable, in_lines): (&[u32], &[u32]),
    text_size: f64,
) -> Vec<Finding> {
    let mut failures = Vec::new();
    for id in tree.order() {
        let Some(node) = tree.node(id).filter(|node| is_control(node)) else { continue };
        if ROWS.contains(&node.role) || node.is(State::Disabled) || in_lines.contains(&id) {
            continue;
        }
        let (room, spare) = match rooms.iter().find(|(number, _)| *number == id) {
            Some((_, room)) => (*room, 0.0),
            None if reachable.contains(&id) => continue,
            None => {
                let Some([_, _, width, height]) = node.at else { continue };
                let logical = |points: i32| f64::from(points) / text_size;
                // The reader's places are whole points.
                (Size::new(logical(width), logical(height)), 1.0 / text_size)
            }
        };
        if room.width.min(room.height) < LEAST_TARGET - spare {
            let sentence = format!(
                "leaves a finger {:.0} by {:.0} logical pixels between the controls around it, \
                 less than the {LEAST_TARGET} by {LEAST_TARGET} of a touch target",
                room.width, room.height
            );
            let wrong = (&*sentence, "is too small for a finger");
            failures.push(Finding::of(tree, node, Rule::SmallTarget, wrong));
        }
    }
    failures
}

/// `node` as a failure names it: as the screen reader reads it, with the
/// nearest named element around it when it has no name of its own, and
/// its place.
pub(crate) fn named(tree: &Tree, node: &Node) -> String {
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
pub(crate) fn is_control(node: &Node) -> bool {
    CONTROLS.contains(&node.role)
}

/// The letters and digits of `text` in lower case, with one space for what
/// stands between them: what a person says of a label. The dots of
/// "Share…" and the tildes that end a message in the language of long
/// words are not said.
fn spoken(text: &str) -> String {
    let lower = text.to_lowercase();
    let words = lower.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// The controls whose name leaves out the label they show: `given` holds
/// the name an element was given and the label that shows for it, by the
/// node's number. A label of signs alone, such as a cross, is not said.
fn lost_labels(tree: &Tree, given: &[(u32, String, String)]) -> Vec<Finding> {
    let mut failures = Vec::new();
    for (id, name, label) in given {
        let Some(node) = tree.node(*id) else { continue };
        let (name, label) = (as_read(name), as_read(label));
        if spoken(&name).contains(&spoken(&label)) {
            continue;
        }
        let sentence = format!(
            "shows {label:?} but is named {name:?}: a name holds the label, so that \"click \
             {label}\" reaches the control"
        );
        let wrong = (&*sentence, "is not named by its label");
        failures.push(Finding::of(tree, node, Rule::Labels, wrong));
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
/// apart. `rows` holds the numbers of the rows of the collections, and each
/// of `alike` those of controls that do the same: a person may take either.
fn confusable(tree: &Tree, rows: &[u32], alike: &[Vec<u32>]) -> Vec<Finding> {
    let do_the_same =
        |one, other| alike.iter().any(|same| same.contains(&one) && same.contains(&other));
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
        let first = seen.iter().find(|(earlier, _)| *earlier == key).map(|(_, first)| *first);
        if let Some(first) = first {
            if do_the_same(first.id, id) {
                continue;
            }
            let sentence = format!(
                "has the same name and description as {}: a named group around each, or a more \
                 exact name, tells them apart",
                named(tree, first)
            );
            let wrong = (&*sentence, "has the name of another");
            failures.push(Finding::of(tree, node, Rule::Names, wrong));
        } else {
            seen.push((key, node));
        }
    }
    failures
}

/// The controls the keyboard cannot reach: not among `reachable`, the
/// numbers of the nodes the focus can land on, and with no shortcut. A
/// control that cannot be used now is not asked to be reached, the arrows
/// reach a row, F10 a menu bar's menus, and the keys of the widget that
/// draws it one of `parts`.
fn out_of_reach(tree: &Tree, reachable: &[u32], parts: &[u32]) -> Vec<Finding> {
    let mut failures = Vec::new();
    for id in tree.order() {
        let Some(node) = tree.node(id).filter(|node| is_control(node)) else { continue };
        let in_menu_bar = tree.parent(id).is_some_and(|parent| parent.role == Reader::MenuBar);
        if ROWS.contains(&node.role)
            || node.is(State::Disabled)
            || reachable.contains(&id)
            || parts.contains(&id)
            || !node.hint.is_empty()
            || in_menu_bar
        {
            continue;
        }
        let sentence = "cannot be reached by keyboard: it takes no focus and has no shortcut";
        let wrong = (sentence, "cannot be reached by keyboard");
        failures.push(Finding::of(tree, node, Rule::OutOfReach, wrong));
    }
    failures
}

/// The element of the serial, named `name`, does with `gesture` what nothing
/// else does.
fn only_a_gesture((serial, name, gesture): (u64, String, Lone)) -> Finding {
    let (what, short) = match gesture {
        Lone::Pan => (
            format!(
                "{name} can be taken with the pointer and moved, but the keyboard works on nothing \
                 there that could do the same: make it a button, or give the canvas that draws it \
                 `.on_key`"
            ),
            "it can be moved with the pointer alone",
        ),
        Lone::LongPress => (
            format!(
                "{name} does something for a finger that rests on it that no control, menu or \
                 shortcut the keyboard reaches does"
            ),
            "a finger that rests on it does what nothing else does",
        ),
    };
    let (rule, culprit) = (Rule::Gestures, Culprit::Element(serial));
    Finding { rule, culprit, what, short: short.to_owned() }
}

/// What the rules are held against beside the window's tree.
pub(crate) struct Window<'a> {
    pub(crate) tree: &'a Tree,
    /// The text size, from 1.
    pub(crate) text_size: f64,
    /// The numbers of the nodes the focus can land on.
    pub(crate) reachable: &'a [u32],
    /// The numbers of the parts that the widgets which take the focus
    /// draw: the keys go to the widget, which knows its parts.
    pub(crate) parts: &'a [u32],
    /// The numbers of the parts that stand in a line of a text.
    pub(crate) in_lines: &'a [u32],
    /// For each control that takes the focus, its node's number, and the
    /// width and height of the place where a touch is for it.
    pub(crate) rooms: &'a [(u32, Size)],
    /// For each element that was given a name and that a label shows for:
    /// its node's number, the name, and the label.
    pub(crate) given: &'a [(u32, String, String)],
    /// The numbers of the controls that send one command to one place,
    /// those of each command together.
    pub(crate) alike: &'a [Vec<u32>],
    /// The numbers of the nodes that are rows of a list, a tree or a
    /// table, or cells of a grid.
    pub(crate) rows: &'a [u32],
    /// The numbers of the nodes that stand for a drawing nothing
    /// describes.
    pub(crate) undescribed: &'a [u32],
    /// The serial of each element that drags with no keyboard twin, and
    /// what names it.
    pub(crate) twinless: Vec<(u64, String)>,
    /// The serial of each element with a gesture that has no other way, what
    /// names it, and the gesture.
    pub(crate) gestures: Vec<(u64, String, Lone)>,
}

/// Every rule `window` breaks, each naming the element and the rule.
pub(crate) fn check(window: Window<'_>) -> Vec<Finding> {
    let Window {
        tree,
        text_size,
        reachable,
        parts,
        in_lines,
        rooms,
        given,
        alike,
        rows,
        undescribed,
        ..
    } = window;
    let mut failures = Vec::new();
    for id in tree.order() {
        if let Some(node) = tree.node(id) {
            failures.extend(failures_of(tree, node));
        }
    }
    failures.extend(unsaid(tree, undescribed));
    failures.extend(crowded(tree, rooms, (reachable, in_lines), text_size));
    failures.extend(lost_labels(tree, given));
    failures.extend(confusable(tree, rows, alike));
    failures.extend(out_of_reach(tree, reachable, parts));
    failures.extend(window.twinless.into_iter().map(|(serial, name)| Finding {
        rule: Rule::Drags,
        culprit: Culprit::Element(serial),
        what: format!(
            "{name} can be dragged, but no Cut, Copy or Move To command the keyboard reaches does \
             the same"
        ),
        short: "it can be moved by dragging alone".to_owned(),
    }));
    failures.extend(window.gestures.into_iter().map(only_a_gesture));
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

    /// What `findings` say.
    fn said(findings: Vec<Finding>) -> Vec<String> {
        findings.into_iter().map(|finding| finding.what).collect()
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
        said(of_each.flat_map(|node| failures_of(&tree, node)).collect())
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
    fn a_list_a_grid_and_a_table_without_a_name_fail() {
        for role in [Reader::List, Reader::Grid, Reader::Table] {
            let found = failures(vec![node(3, role, "", [0, 0, 200, 100], &[])]);
            assert_eq!(found.len(), 1, "{role:?}: {found:?}");
            assert!(found[0].contains("has no name"), "{found:?}");
            assert!(failures(vec![node(3, role, "Files", [0, 0, 200, 100], &[])]).is_empty());
        }
    }

    #[test]
    fn a_finding_names_its_rule_its_element_and_what_is_wrong_in_a_few_words() {
        let tree = window_of(vec![node(3, Reader::Button, "", [8, 4, 32, 32], &[])]);
        let found = failures_of(&tree, tree.node(3).unwrap());
        assert_eq!((found[0].rule.name(), found[0].culprit), ("nameless", Culprit::Node(3)));
        assert_eq!(found[0].short, "the button has no name");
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
        let rooms = |mute| [(2, mute), (3, Size::new(40.0, 40.0))];
        assert_eq!(
            said(crowded(&tree, &rooms(Size::new(40.0, 19.6)), (&[], &[]), 1.0)),
            ["Role::CheckBox \"Mute\" at 100,100 leaves a finger 40 by 20 logical pixels between \
              the controls around it, less than the 24 by 24 of a touch target"]
        );
        assert!(crowded(&tree, &rooms(Size::new(24.0, 24.0)), (&[], &[]), 1.0).is_empty());
    }

    #[test]
    fn a_control_that_takes_no_focus_has_the_room_it_is_drawn_in() {
        let part = |side| window_of(vec![node(2, Reader::Button, "Peak", [0, 0, 40, side], &[])]);
        assert_eq!(crowded(&part(10), &[], (&[], &[]), 1.0).len(), 1);
        assert!(crowded(&part(10), &[], (&[], &[2]), 1.0).is_empty(), "in a line of text");
        assert!(crowded(&part(24), &[], (&[], &[]), 1.0).is_empty());
        // 24 pixels at 110 percent are 26.4 points, which the tree rounds.
        assert!(crowded(&part(26), &[], (&[], &[]), 1.1).is_empty());
        assert_eq!(crowded(&part(40), &[], (&[], &[]), 2.0).len(), 1, "20 pixels at 200 percent");
    }

    #[test]
    fn a_control_out_of_view_is_not_asked_for_room() {
        let tree = window_of(vec![node(2, Reader::Link, "Home", [0, 900, 57, 17], &[])]);
        assert!(
            crowded(&tree, &[], (&[2], &[]), 1.0).is_empty(),
            "it takes the focus, and has no room"
        );
        assert_eq!(crowded(&tree, &[], (&[], &[]), 1.0).len(), 1, "a part that a canvas draws");
    }

    #[test]
    fn the_rows_of_a_list_and_of_a_menu_are_as_high_as_their_text() {
        let rows = [Reader::Item, Reader::TreeItem, Reader::MenuItem, Reader::CheckMenuItem];
        let rows = (3..).zip(rows).map(|(id, role)| node(id, role, "Row", [0, 0, 200, 17], &[]));
        let tree = window_of(rows.collect());
        assert!(crowded(&tree, &[], (&[], &[]), 1.0).is_empty());
        assert!(out_of_reach(&tree, &[], &[]).is_empty(), "the arrows reach them");
    }

    #[test]
    fn a_menu_bar_s_menus_are_reached_with_f10() {
        let file = node(4, Reader::PopupButton, "File", [0, 0, 40, 24], &[]);
        let bar = node(3, Reader::MenuBar, "", [0, 0, 640, 24], &[4]);
        assert!(out_of_reach(&window_of(vec![bar, file]), &[], &[]).is_empty());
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
            said(out_of_reach(&tree, &[2], &[])),
            ["Role::Button \"Print\" at 0,80 cannot be reached by keyboard: it takes no focus \
              and has no shortcut"]
        );
    }

    #[test]
    fn a_part_is_reached_by_the_keys_of_the_widget_that_draws_it() {
        let tree = window_of(vec![
            node(2, Reader::Group, "Mixer", [0, 0, 80, 40], &[3]),
            node(3, Reader::Slider, "Volume", [0, 0, 40, 40], &[]),
        ]);
        assert!(out_of_reach(&tree, &[2], &[3]).is_empty());
        assert_eq!(out_of_reach(&tree, &[], &[]).len(), 1, "of a widget that takes no focus");
    }

    #[test]
    fn a_disabled_control_is_not_asked_to_be_reached() {
        let mut off = node(2, Reader::Button, "Save", [0, 0, 32, 32], &[]);
        off.states.push(State::Disabled);
        assert!(out_of_reach(&window_of(vec![off]), &[], &[]).is_empty());
    }

    #[test]
    fn names_tell_controls_apart_unless_a_named_group_does() {
        let told_apart = window_of(vec![
            node(2, Reader::Group, "Home", [0, 0, 100, 40], &[3]),
            node(3, Reader::Button, "Open", [0, 0, 32, 32], &[]),
            node(4, Reader::Group, "Work", [0, 40, 100, 40], &[5]),
            node(5, Reader::Button, "Open", [0, 40, 32, 32], &[]),
        ]);
        assert!(confusable(&told_apart, &[], &[]).is_empty());
        let on_a_menu = window_of(vec![
            node(2, Reader::Check, "Pinned", [0, 0, 32, 32], &[]),
            node(3, Reader::Menu, "", [0, 40, 100, 40], &[4]),
            node(4, Reader::Check, "Pinned", [0, 40, 32, 32], &[]),
        ]);
        assert!(confusable(&on_a_menu, &[], &[]).is_empty());
        let same = window_of(vec![
            node(2, Reader::Button, "Open", [0, 0, 32, 32], &[]),
            node(3, Reader::Button, "Open", [0, 40, 32, 32], &[]),
        ]);
        assert_eq!(
            said(confusable(&same, &[], &[])),
            ["Role::Button \"Open\" at 0,40 has the same name and description as Role::Button \
              \"Open\" at 0,0: a named group around each, or a more exact name, tells them apart"]
        );
    }

    #[test]
    fn controls_of_one_name_that_do_the_same_need_no_telling_apart() {
        let tree = window_of(vec![
            node(2, Reader::Button, "Save", [0, 0, 32, 32], &[]),
            node(3, Reader::Button, "Save", [0, 40, 32, 32], &[]),
            node(4, Reader::Button, "Save", [0, 80, 32, 32], &[]),
        ]);
        let found = confusable(&tree, &[], &[vec![2, 3]]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].culprit, Culprit::Node(4), "the one that saves something else");
        assert!(confusable(&tree, &[], &[vec![2, 3, 4]]).is_empty());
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
        let found = said(confusable(&tree, &[2, 5], &[]));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("Role::Button \"Delete\" at 40,0"), "{found:?}");
        // Items that are no collection's rows have no place to go by.
        assert_eq!(confusable(&tree, &[], &[]).len(), 3);
    }

    #[test]
    fn a_name_must_hold_the_label_its_control_shows() {
        let tree = window_of(vec![node(2, Reader::Button, "Store", [0, 0, 32, 32], &[])]);
        let given = [(2, "Store".to_owned(), "Save".to_owned())];
        assert_eq!(
            said(lost_labels(&tree, &given)),
            ["Role::Button \"Store\" at 0,0 shows \"Save\" but is named \"Store\": a name holds \
              the label, so that \"click Save\" reaches the control"]
        );
        let holds = [
            (2, "Save the note".to_owned(), "save".to_owned()),
            (2, "Šåvé thé ñôté~~~~~".to_owned(), "Šåvé~~".to_owned()),
        ];
        assert!(lost_labels(&tree, &holds).is_empty());
    }

    #[test]
    fn a_name_holds_the_words_of_a_label_and_not_its_signs() {
        let tree = window_of(vec![node(2, Reader::Button, "", [0, 0, 32, 32], &[])]);
        let found = |label: &str, name: &str| {
            lost_labels(&tree, &[(2, name.to_owned(), label.to_owned())]).len()
        };
        assert_eq!(found("Share…", "Share the note"), 0, "nobody says the dots");
        assert_eq!(found("Read-only", "Read only for guests"), 0);
        assert_eq!(found("×", "Remove the tag"), 0, "nobody says the cross");
        assert_eq!(found("Share…", "Send the note"), 1);
        assert_eq!(found("7", "Remove the tag"), 1, "a digit is said");
    }

    #[test]
    fn every_rule_is_allowed_by_the_name_it_is_told_by() {
        // A rule that is not here has no arm of its own, and this does not
        // compile.
        macro_rules! allowed {
            ($($rule:ident ($($word:ident)-+)),+ $(,)?) => {{
                let name = |rule: Rule| match rule {
                    $(Rule::$rule => {
                        #[crate::allow($($word)-+, reason = "a test")]
                        fn name() -> String {
                            stringify!($($word)-+).replace(' ', "")
                        }
                        name()
                    })+
                };
                $(assert_eq!(name(Rule::$rule), Rule::$rule.name());)+
            }};
        }
        allowed! {
            Nameless (nameless),
            Contrast (contrast),
            CutWords (cut-words),
            OutOfReach (out-of-reach),
            SmallTarget (small-target),
            Overlap (overlap),
            Names (names),
            Labels (labels),
            Drags (drags),
            Gestures (gestures),
            Refused (refused),
            Restless (restless),
        }
    }
}
