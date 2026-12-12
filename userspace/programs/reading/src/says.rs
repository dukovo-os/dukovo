// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader says of a node of a window's tree when the
//! keyboard comes to it (ADR 0883).
//!
//! A node is said by its name, then what it is, what it holds, how it
//! is, where it stands among its like, and its hint: "Save, button",
//! "Terminal, 2 of 5, minimized", "Close, Alt+F4". What a protected
//! node holds is never said, whether its program sent it or not.

use crate::tree::{Node, Role, State, Tree};

/// The word a role is said by, for those that have one: the rest are
/// plain from their names, or said by where they stand.
fn role_word(role: Role) -> Option<&'static str> {
    Some(match role {
        Role::Window => "window",
        Role::Button => "button",
        Role::Check => "check box",
        Role::Radio => "radio button",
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
        Role::Pane
        | Role::Group
        | Role::Label
        | Role::Item
        | Role::MenuItem
        | Role::Tabs
        | Role::Status
        | Role::Unknown => return None,
        _ => return None,
    })
}

/// The words a node's states are said by, in the order they are said.
fn state_words(node: &Node) -> Vec<&'static str> {
    let mut words = Vec::new();
    if matches!(node.role, Role::Check | Role::Radio) {
        words.push(if node.is(State::Checked) { "checked" } else { "not checked" });
    } else if node.is(State::Checked) {
        words.push("checked");
    }
    // An item the keyboard is on is the chosen one: only a tab says so.
    if node.role == Role::Tab && node.is(State::Selected) {
        words.push("selected");
    }
    let said = [
        (State::Disabled, "unavailable"),
        (State::Expanded, "expanded"),
        (State::Collapsed, "collapsed"),
        (State::Busy, "busy"),
        (State::Invalid, "not accepted"),
        (State::Minimized, "minimized"),
        (State::Elevated, "Administrator"),
    ];
    words.extend(said.iter().filter(|(state, _)| node.is(*state)).map(|(_, word)| *word));
    words
}

/// What is said of the node `id` of `tree`, or nothing for a node that
/// is not there.
pub fn of(tree: &Tree, id: u32) -> String {
    let Some(node) = tree.node(id) else { return String::new() };
    let mut parts: Vec<String> = Vec::new();
    let mut part = |words: &str| {
        let words = words.trim();
        if !words.is_empty() {
            parts.push(words.to_owned());
        }
    };
    part(&node.name);
    part(role_word(node.role).unwrap_or_default());
    if node.is(State::Protected) {
        part("protected");
    } else {
        part(&node.value);
    }
    if matches!(node.role, Role::Item | Role::MenuItem | Role::Tab | Role::Radio)
        && let Some((place, of)) = tree.place(id)
    {
        part(&format!("{place} of {of}"));
    }
    for word in state_words(node) {
        part(word);
    }
    part(&node.hint);
    parts.join(", ")
}

/// The rows a braille display shows of the node `id` of `tree`, and
/// the row its cursor is on with the column: the node's own text, or
/// what is said of it and, under that, the nodes within it, with the
/// cursor on the one the keyboard is on.
pub fn rows(tree: &Tree, id: u32) -> (Vec<String>, usize, usize) {
    let Some(node) = tree.node(id) else { return (Vec::new(), 0, 0) };
    if !node.lines.is_empty() && !node.is(State::Protected) {
        let [row, column] = node.caret.unwrap_or_default();
        return (node.lines.clone(), column as usize, row as usize);
    }
    // A row of a list or a menu shows with its siblings around it.
    let within = match node.role {
        Role::Item | Role::MenuItem | Role::Tab | Role::Radio => tree.parent(id).unwrap_or(node),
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
}
