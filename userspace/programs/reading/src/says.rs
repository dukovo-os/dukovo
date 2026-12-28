// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader says of a node of a window's tree when the
//! keyboard comes to it (ADR 0883).
//!
//! A node is said by its name, then what it is, what it holds, how it
//! is, where it stands among its like, and its hint: "Save, button",
//! "Terminal, 2 of 5, minimized", "Close, Alt+F4". What a protected
//! node holds is never said, whether its program sent it or not.
//!
//! A node of version 2 of the tree's format says more where it has
//! more to say: a heading its level, a list how many items it holds, an
//! item its place in a set that its program only sends part of
//! ("37 of 1,000,000"), a slider its value in its range, and a node
//! read as one the words of the nodes within it.

use std::collections::HashSet;

use crate::tree::{Node, Role, State, Tree};

/// The word a role is said by, for those that have one: the rest are
/// plain from their names, or said by where they stand.
fn role_word(node: &Node) -> Option<String> {
    let word = match node.role {
        Role::Window => "window",
        Role::Button => "button",
        Role::Check => "check box",
        Role::Radio => "radio button",
        Role::Field if node.is(State::Multiline) => "multiline edit",
        Role::Field => "edit",
        Role::Text => "text",
        Role::Terminal => "terminal",
        Role::List => "list",
        Role::Menu => "menu",
        Role::Tab => "tab",
        Role::Dialog => "dialog",
        Role::Alert => "alert",
        Role::Image => "image",
        Role::Link => "link",
        Role::Progress => "progress",
        Role::Slider => "slider",
        Role::AlertDialog => "alert dialog",
        Role::Toolbar => "toolbar",
        Role::MenuBar => "menu bar",
        Role::StatusBar => "status bar",
        Role::Navigation => "navigation",
        Role::Heading => {
            return Some(match node.level {
                Some(level) => format!("heading level {level}"),
                None => "heading".to_owned(),
            });
        }
        Role::ToggleButton => "toggle button",
        Role::PopupButton => "popup button",
        Role::Switch => "switch",
        Role::RadioGroup => "radio group",
        Role::ComboBox => "combo box",
        Role::SpinButton => "spin button",
        Role::Meter => "meter",
        Role::SearchField => "search edit",
        Role::PasswordField => "password edit",
        Role::DateField => "date edit",
        Role::TimeField => "time edit",
        Role::Document => "document",
        Role::Grid => "grid",
        Role::Table => "table",
        Role::ColumnHeader => "column header",
        Role::RowHeader => "row header",
        Role::Tree => "tree",
        Role::TabPanel => "tab panel",
        Role::Chart => "chart",
        Role::Video => "video",
        Role::WebView => "web view",
        Role::Tooltip => "tooltip",
        Role::Canvas => "canvas",
        Role::GpuView => "graphics view",
        Role::Separator => "separator",
        // A pane, a group and an item are read by their names and by
        // where they stand; a role of a later version by its name alone.
        Role::Pane
        | Role::Group
        | Role::Label
        | Role::Item
        | Role::MenuItem
        | Role::Tabs
        | Role::Status
        | Role::CheckMenuItem
        | Role::RadioMenuItem
        | Role::GridCell
        | Role::Row
        | Role::Cell
        | Role::TreeItem
        | Role::Unknown => return None,
    };
    Some(word.to_owned())
}

/// Whether the role is one of the items of a set that is said by its
/// place among its siblings.
fn is_item(role: Role) -> bool {
    matches!(
        role,
        Role::Item
            | Role::MenuItem
            | Role::CheckMenuItem
            | Role::RadioMenuItem
            | Role::Tab
            | Role::Radio
            | Role::TreeItem
    )
}

/// `number` with a comma between its thousands: "1,000,000".
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// Whether what the node holds is secret: a node marked so, and a
/// password field, which is so whether its program marks it or not.
pub fn is_protected(node: &Node) -> bool {
    node.is(State::Protected) || node.role == Role::PasswordField
}

/// What a node holds, as it is said: its value, or where its value is
/// in its range as a number, if its program wrote no value.
pub fn value_of(node: &Node) -> String {
    if !node.value.trim().is_empty() {
        return node.value.trim().to_owned();
    }
    node.range.and_then(|range| range.now).map_or_default(|now| now.to_string())
}

/// How many a list, a grid, a table or a tree holds, and of what.
fn count_words(node: &Node) -> Option<String> {
    let count = node.count?;
    let kind = match (node.role, count) {
        (Role::Table, 1) => "row",
        (Role::Table, _) => "rows",
        (_, 1) => "item",
        _ => "items",
    };
    Some(format!("{} {kind}", grouped(u64::from(count))))
}

/// Where a cell or a row is in its table or grid.
fn cell_words(node: &Node) -> Option<String> {
    let [row, column] = node.cell?;
    Some(match node.role {
        Role::Row => format!("row {row}"),
        _ => format!("row {row}, column {column}"),
    })
}

/// The words a node's states are said by, in the order they are said.
fn state_words(tree: &Tree, node: &Node) -> Vec<&'static str> {
    let mut words = Vec::new();
    let toggles =
        matches!(node.role, Role::Check | Role::Radio | Role::CheckMenuItem | Role::RadioMenuItem);
    if node.is(State::Mixed) {
        words.push("partly checked");
    } else if node.role == Role::Switch {
        words.push(if node.is(State::Checked) { "on" } else { "off" });
    } else if node.role == Role::ToggleButton {
        let pressed = node.is(State::Pressed) || node.is(State::Checked);
        words.push(if pressed { "pressed" } else { "not pressed" });
    } else if toggles {
        words.push(if node.is(State::Checked) { "checked" } else { "not checked" });
    } else if node.is(State::Checked) {
        words.push("checked");
    } else if node.is(State::Pressed) {
        words.push("pressed");
    }
    // An item the keyboard is on is the chosen one: only a tab says so,
    // and an item among those of which several may be chosen.
    let among_several =
        || tree.parent(node.id).is_some_and(|within| within.is(State::Multiselectable));
    if node.is(State::Selected) && (node.role == Role::Tab || among_several()) {
        words.push("selected");
    }
    let said = [
        (State::Disabled, "unavailable"),
        (State::Required, "required"),
        (State::ReadOnly, "read only"),
        (State::Expanded, "expanded"),
        (State::Collapsed, "collapsed"),
        (State::Busy, "busy"),
        (State::Invalid, "not accepted"),
        (State::Visited, "visited"),
        (State::Multiselectable, "multiselectable"),
        (State::Modal, "modal"),
        (State::Minimized, "minimized"),
        (State::Elevated, "Administrator"),
    ];
    words.extend(said.iter().filter(|(state, _)| node.is(*state)).map(|(_, word)| *word));
    if node.is(State::HasPopup) {
        let menu = node.role == Role::PopupButton || !node.commands.is_empty();
        words.push(if menu { "has menu" } else { "has popup" });
    }
    words
}

/// The words of the node `node` alone, in the order they are said.
fn own_words(tree: &Tree, node: &Node) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut part = |words: &str| {
        let words = words.trim();
        if !words.is_empty() {
            parts.push(words.to_owned());
        }
    };
    part(&node.name);
    part(&role_word(node).unwrap_or_default());
    part(&count_words(node).unwrap_or_default());
    if is_protected(node) {
        part("protected");
    } else {
        let value = value_of(node);
        part(&value);
        if value.is_empty() {
            part(&node.placeholder);
        }
    }
    part(&node.description);
    if let Some([at, of]) = node.set {
        part(&format!("{} of {}", grouped(u64::from(at)), grouped(u64::from(of))));
    } else if is_item(node.role)
        && let Some((place, of)) = tree.place(node.id)
    {
        part(&format!("{} of {}", grouped(place as u64), grouped(of as u64)));
    }
    if node.role == Role::TreeItem
        && let Some(level) = node.level
    {
        part(&format!("level {level}"));
    }
    part(&cell_words(node).unwrap_or_default());
    // A reason is the answer to why a node is as it is said to be.
    let reasoned = if node.is(State::Invalid) { "not accepted" } else { "unavailable" };
    for word in state_words(tree, node) {
        part(word);
        if word == reasoned {
            part(&node.reason);
        }
    }
    part(&node.hint);
    parts
}

/// The words of the node `id`, and for a node read as one, of the
/// nodes within it: each is said once, whatever the tree does. The nodes
/// are walked with a stack of their own, as [`Tree::order`] walks them,
/// for a program may nest them as deep as the tree holds nodes.
fn said(tree: &Tree, id: u32) -> Vec<String> {
    let mut words = Vec::new();
    let mut seen = HashSet::new();
    let mut next = vec![id];
    while let Some(id) = next.pop() {
        let Some(node) = tree.node(id) else { continue };
        if !seen.insert(id) {
            continue;
        }
        words.extend(own_words(tree, node));
        if node.is(State::ReadAsOne) {
            next.extend(node.children.iter().rev());
        }
    }
    words
}

/// What is said of the node `id` of `tree`, or nothing for a node that
/// is not there.
pub fn of(tree: &Tree, id: u32) -> String {
    said(tree, id).join(", ")
}

/// What the node `id` of `tree` is said to be, and the rest of what [`of`]
/// says of it, for a page that shows the one beside the other. Either is
/// empty for a node that has none of it.
pub fn apart(tree: &Tree, id: u32) -> (String, String) {
    let role = tree.node(id).and_then(role_word).unwrap_or_default();
    let mut words = said(tree, id);
    if let Some(at) = words.iter().position(|word| *word == role) {
        words.remove(at);
    }
    (role, words.join(", "))
}

/// The rows a braille display shows of the node `id` of `tree`, and
/// the row its cursor is on with the column: the node's own text, or
/// what is said of it and, under that, the nodes within it, with the
/// cursor on the one the keyboard is on.
pub fn rows(tree: &Tree, id: u32) -> (Vec<String>, usize, usize) {
    let Some(node) = tree.node(id) else { return (Vec::new(), 0, 0) };
    if !node.lines.is_empty() && !is_protected(node) {
        let [row, column] = node.caret.unwrap_or_default();
        return (node.lines.clone(), column as usize, row as usize);
    }
    // A row of a list or a menu shows with its siblings around it.
    let within = match node.role {
        role if is_item(role) => tree.parent(id).unwrap_or(node),
        _ => node,
    };
    let mut rows = vec![of(tree, within.id)];
    let mut cursor = 0;
    for &child in &within.children {
        if tree.node(child).is_none() {
            continue;
        }
        if child == id {
            cursor = rows.len();
        }
        rows.push(of(tree, child));
    }
    (rows, 0, cursor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Update;

    fn tree(json: &str) -> Tree {
        let mut tree = Tree::default();
        tree.apply(Update::read(json.as_bytes()).expect("an update"));
        tree
    }

    #[test]
    fn a_node_is_said_by_its_name_what_it_is_and_how_it_is() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"window","name":"Notes","children":[2,3,4,5,6]},
            {"id":2,"role":"button","name":"Save"},
            {"id":3,"role":"check","name":"Wrap lines","states":["checked"]},
            {"id":4,"role":"check","name":"Spelling"},
            {"id":5,"role":"field","name":"Find","value":"needle","states":["invalid"]},
            {"id":6,"role":"hologram","name":"Globe"}]}"#,
        );
        assert_eq!(of(&tree, 1), "Notes, window");
        assert_eq!(of(&tree, 2), "Save, button");
        assert_eq!(of(&tree, 3), "Wrap lines, check box, checked");
        assert_eq!(of(&tree, 4), "Spelling, check box, not checked");
        assert_eq!(of(&tree, 5), "Find, edit, needle, not accepted");
        let told = |id| apart(&tree, id);
        assert_eq!(told(3), ("check box".to_owned(), "Wrap lines, checked".to_owned()));
        assert_eq!(told(5), ("edit".to_owned(), "Find, needle, not accepted".to_owned()));
        assert_eq!(told(6), (String::new(), "Globe".to_owned()));
        // A role of a later version is read by its name alone.
        assert_eq!(of(&tree, 6), "Globe");
        assert_eq!(of(&tree, 9), "");
    }

    #[test]
    fn rows_of_lists_and_menus_say_where_they_stand_and_their_hint() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"pane","children":[2,6]},
            {"id":2,"role":"list","name":"Windows","children":[3,4,5]},
            {"id":3,"role":"item","name":"Terminal"},
            {"id":4,"role":"item","name":"Notes","states":["minimized","selected"]},
            {"id":5,"role":"item","name":"Updates","states":["elevated"]},
            {"id":6,"role":"menu","name":"Window","children":[7,8,9]},
            {"id":7,"role":"menu-item","name":"Restore","states":["disabled"]},
            {"id":8,"role":"menu-item","name":"Full title bar","states":["checked"]},
            {"id":9,"role":"menu-item","name":"Close","hint":"Alt+F4"}]}"#,
        );
        assert_eq!(of(&tree, 2), "Windows, list");
        assert_eq!(of(&tree, 4), "Notes, 2 of 3, minimized");
        assert_eq!(of(&tree, 5), "Updates, 3 of 3, Administrator");
        assert_eq!(of(&tree, 7), "Restore, 1 of 3, unavailable");
        assert_eq!(of(&tree, 8), "Full title bar, 2 of 3, checked");
        assert_eq!(of(&tree, 9), "Close, 3 of 3, Alt+F4");
        let (rows, x, y) = rows(&tree, 4);
        let shown = ["Windows, list", "Terminal, 1 of 3", "Notes, 2 of 3, minimized"];
        assert_eq!(rows[..3], shown);
        assert_eq!((rows.len(), x, y), (4, 0, 2));
    }

    #[test]
    fn what_a_protected_node_holds_is_never_said_given_or_not() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"pane","children":[2,3]},
            {"id":2,"role":"field","name":"Password","value":"hunter2",
             "lines":["hunter2"],"states":["protected"]},
            {"id":3,"role":"field","name":"Token","states":["protected"]}]}"#,
        );
        assert_eq!(of(&tree, 2), "Password, edit, protected");
        assert_eq!(of(&tree, 3), "Token, edit, protected");
        let (shown, ..) = rows(&tree, 2);
        assert_eq!(shown, ["Password, edit, protected"]);
        let (shown, ..) = rows(&tree, 1);
        assert!(!shown.concat().contains("hunter2"), "{shown:?}");
    }

    #[test]
    fn a_node_with_text_shows_its_rows_with_the_cursor_where_its_caret_is() {
        let tree = tree(
            r##"{"root":1,"nodes":[{"id":1,"role":"terminal","name":"sh",
            "lines":["total 2","# ls"],"caret":[1,4]}]}"##,
        );
        assert_eq!(rows(&tree, 1), (vec!["total 2".to_owned(), "# ls".to_owned()], 4, 1));
        assert_eq!(of(&tree, 1), "sh, terminal");
    }

    #[test]
    fn a_node_of_version_2_is_said_in_the_words_of_its_role() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"window","name":"Tasks","children":[2,3,4,5,6,7,8,9,10,11,12]},
            {"id":2,"role":"heading","name":"Today","level":2},
            {"id":3,"role":"heading","name":"Later"},
            {"id":4,"role":"toggle-button","name":"Bold","states":["pressed"]},
            {"id":5,"role":"toggle-button","name":"Italic"},
            {"id":6,"role":"switch","name":"Sync","states":["checked"]},
            {"id":7,"role":"switch","name":"Mirror"},
            {"id":8,"role":"combo-box","name":"Sort by","value":"Date"},
            {"id":9,"role":"spin-button","name":"Copies","value":"2"},
            {"id":10,"role":"search-field","name":"Find"},
            {"id":11,"role":"tooltip","name":"Saves the file"},
            {"id":12,"role":"toolbar","name":"Format"}]}"#,
        );
        assert_eq!(of(&tree, 2), "Today, heading level 2");
        assert_eq!(of(&tree, 3), "Later, heading");
        assert_eq!(of(&tree, 4), "Bold, toggle button, pressed");
        assert_eq!(of(&tree, 5), "Italic, toggle button, not pressed");
        assert_eq!(of(&tree, 6), "Sync, switch, on");
        assert_eq!(of(&tree, 7), "Mirror, switch, off");
        assert_eq!(of(&tree, 8), "Sort by, combo box, Date");
        assert_eq!(of(&tree, 9), "Copies, spin button, 2");
        assert_eq!(of(&tree, 10), "Find, search edit");
        assert_eq!(of(&tree, 11), "Saves the file, tooltip");
        assert_eq!(of(&tree, 12), "Format, toolbar");
    }

    #[test]
    fn every_role_of_version_2_is_said_by_something() {
        let roles = [
            "alert-dialog",
            "menu-bar",
            "status-bar",
            "navigation",
            "popup-button",
            "radio-group",
            "meter",
            "password-field",
            "date-field",
            "time-field",
            "document",
            "grid",
            "table",
            "column-header",
            "row-header",
            "tree",
            "tab-panel",
            "chart",
            "video",
            "web-view",
            "canvas",
            "gpu-view",
        ];
        for role in roles {
            let json = format!(r#"{{"root":1,"nodes":[{{"id":1,"role":"{role}"}}]}}"#);
            assert_ne!(of(&tree(&json), 1), "", "{role}");
        }
    }

    #[test]
    fn a_password_field_is_protected_without_the_state_and_says_no_placeholder() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"password-field","name":"Password","value":"hunter2",
             "placeholder":"Your password","lines":["hunter2"]}]}"#,
        );
        assert_eq!(of(&tree, 1), "Password, password edit, protected");
        let (shown, ..) = rows(&tree, 1);
        assert!(!shown.concat().contains("hunter2"), "{shown:?}");
    }

    #[test]
    fn the_states_of_version_2_are_said() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"pane","children":[2,3,4,5,6,7,8,9]},
            {"id":2,"role":"check","name":"Backups","states":["mixed"]},
            {"id":3,"role":"field","name":"Name","states":["required","read-only"]},
            {"id":4,"role":"link","name":"Terms","states":["visited"]},
            {"id":5,"role":"popup-button","name":"File","states":["has-popup"]},
            {"id":6,"role":"combo-box","name":"Sort","states":["has-popup"]},
            {"id":7,"role":"list","name":"Files","states":["multiselectable"]},
            {"id":8,"role":"dialog","name":"Delete","states":["modal"]},
            {"id":9,"role":"field","name":"Notes","states":["multiline"]}]}"#,
        );
        assert_eq!(of(&tree, 2), "Backups, check box, partly checked");
        assert_eq!(of(&tree, 3), "Name, edit, required, read only");
        assert_eq!(of(&tree, 4), "Terms, link, visited");
        assert_eq!(of(&tree, 5), "File, popup button, has menu");
        assert_eq!(of(&tree, 6), "Sort, combo box, has popup");
        assert_eq!(of(&tree, 7), "Files, list, multiselectable");
        assert_eq!(of(&tree, 8), "Delete, dialog, modal");
        assert_eq!(of(&tree, 9), "Notes, multiline edit");
    }

    #[test]
    fn a_description_follows_the_value_and_a_reason_follows_its_state() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"pane","children":[2,3,4,5]},
            {"id":2,"role":"button","name":"Save","description":"Writes the file",
             "states":["disabled"],"reason":"Nothing changed"},
            {"id":3,"role":"field","name":"Port","value":"99999","description":"A number",
             "states":["invalid"],"reason":"Over 65535"},
            {"id":4,"role":"field","name":"Find","placeholder":"Search notes"},
            {"id":5,"role":"field","name":"Name","value":"Ann","placeholder":"Your name"}]}"#,
        );
        assert_eq!(of(&tree, 2), "Save, button, Writes the file, unavailable, Nothing changed");
        assert_eq!(of(&tree, 3), "Port, edit, 99999, A number, not accepted, Over 65535");
        assert_eq!(of(&tree, 4), "Find, edit, Search notes");
        assert_eq!(of(&tree, 5), "Name, edit, Ann");
    }

    #[test]
    fn a_place_in_a_set_wins_over_the_place_among_the_nodes_sent() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"list","name":"Tasks","count":1000000,"children":[2,3]},
            {"id":2,"role":"item","name":"Pay rent","set":[37,1000000]},
            {"id":3,"role":"item","name":"Call Sam"}]}"#,
        );
        assert_eq!(of(&tree, 1), "Tasks, list, 1,000,000 items");
        assert_eq!(of(&tree, 2), "Pay rent, 37 of 1,000,000");
        assert_eq!(of(&tree, 3), "Call Sam, 2 of 2");
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(u64::from(u32::MAX)), "4,294,967,295");
    }

    #[test]
    fn a_tree_item_says_its_level_and_a_cell_its_row_and_column() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"pane","children":[2,4]},
            {"id":2,"role":"tree","name":"Folders","count":1,"children":[3]},
            {"id":3,"role":"tree-item","name":"Documents","level":3,"states":["collapsed"]},
            {"id":4,"role":"table","name":"Scores","count":12,"columns":3,"children":[5,6]},
            {"id":5,"role":"row","cell":[4,1]},
            {"id":6,"role":"cell","name":"Ann","cell":[4,2]}]}"#,
        );
        assert_eq!(of(&tree, 2), "Folders, tree, 1 item");
        assert_eq!(of(&tree, 3), "Documents, 1 of 1, level 3, collapsed");
        assert_eq!(of(&tree, 4), "Scores, table, 12 rows");
        assert_eq!(of(&tree, 5), "row 4");
        assert_eq!(of(&tree, 6), "Ann, row 4, column 2");
    }

    #[test]
    fn a_range_is_the_value_where_the_program_wrote_none() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"pane","children":[2,3,4,5]},
            {"id":2,"role":"slider","name":"Volume","range":{"min":0,"max":100,"now":40}},
            {"id":3,"role":"slider","name":"Balance","value":"left 20 percent",
             "range":{"min":-100,"max":100,"now":-20}},
            {"id":4,"role":"slider","name":"Speed","range":{"min":0,"max":3,"step":0.5,"now":1.5}},
            {"id":5,"role":"progress","name":"Copying","range":{"min":0,"max":1}}]}"#,
        );
        assert_eq!(of(&tree, 2), "Volume, slider, 40");
        assert_eq!(of(&tree, 3), "Balance, slider, left 20 percent");
        assert_eq!(of(&tree, 4), "Speed, slider, 1.5");
        assert_eq!(of(&tree, 5), "Copying, progress");
    }

    #[test]
    fn an_item_is_selected_among_several_only_where_several_may_be() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"pane","children":[2,5]},
            {"id":2,"role":"list","states":["multiselectable"],"children":[3,4]},
            {"id":3,"role":"item","name":"a.txt","states":["selected"]},
            {"id":4,"role":"item","name":"b.txt"},
            {"id":5,"role":"list","children":[6]},
            {"id":6,"role":"item","name":"c.txt","states":["selected"]}]}"#,
        );
        assert_eq!(of(&tree, 3), "a.txt, 1 of 2, selected");
        assert_eq!(of(&tree, 4), "b.txt, 2 of 2");
        assert_eq!(of(&tree, 6), "c.txt, 1 of 1");
    }

    #[test]
    fn nodes_read_as_one_and_nested_as_deep_as_a_tree_goes_are_said_without_recursion() {
        let mut tree = Tree::default();
        let last = u32::try_from(crate::tree::NODES_MOST).unwrap();
        let nodes = (1..=last)
            .map(|id| Node {
                id,
                role: Role::Label,
                name: format!("n{id}"),
                states: vec![State::ReadAsOne],
                children: if id < last { vec![id + 1] } else { Vec::new() },
                ..Node::default()
            })
            .collect();
        tree.apply(Update { root: Some(1), nodes, ..Update::default() });
        assert_eq!(tree.order().len(), crate::tree::NODES_MOST);
        // A stack too small for that many calls of a function that
        // recurses.
        let said = std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(move || of(&tree, 1))
            .unwrap()
            .join()
            .unwrap();
        let wanted: Vec<String> = (1..=last).map(|id| format!("n{id}")).collect();
        assert_eq!(said, wanted.join(", "));
    }

    #[test]
    fn a_node_read_as_one_is_said_with_the_words_of_the_nodes_within_it() {
        let tree = tree(
            r#"{"root":1,"nodes":[
            {"id":1,"role":"list","children":[2]},
            {"id":2,"role":"item","name":"Pay rent","states":["read-as-one"],
             "children":[3,4,2,9]},
            {"id":3,"role":"label","name":"Due Friday"},
            {"id":4,"role":"button","name":"Pin"}]}"#,
        );
        assert_eq!(of(&tree, 2), "Pay rent, 1 of 1, Due Friday, Pin, button");
        // A node within it is said alone as before.
        assert_eq!(of(&tree, 4), "Pin, button");
    }
}
