// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's accessibility tree as the window server sends it
//! (dukovo-accessibility(7)), and finding nodes in it by role and name,
//! as the kit's own tests do. A name is compared as a person reads it:
//! without the direction marks Fluent puts around a message's arguments
//! (U+2068 and U+2069), and with the no-break spaces of formatting
//! (U+00A0 and U+202F) as plain spaces, so `Count: 0` finds the heading
//! of a counter.

use serde_json::Value;

/// A node a search found.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The node's role, as the tree spells it: lower case words joined
    /// with `-` (`button`, `tree-item`).
    pub role: String,
    /// The node's name, which is empty where the tree gives none.
    pub name: String,
    /// Where the node is in the window, in logical pixels from the top
    /// left corner of the window's geometry: x, y, width and height.
    pub at: [f64; 4],
}

impl Found {
    /// The middle of the node, in the window's pixels.
    pub fn center(&self) -> (f64, f64) {
        (self.at[0] + self.at[2] / 2.0, self.at[1] + self.at[3] / 2.0)
    }

    /// The line `find` says: role, name, then x, y, width and height.
    pub fn line(&self) -> String {
        let [x, y, width, height] = self.at;
        format!("{} {} {x} {y} {width} {height}", self.role, self.name)
    }
}

/// Each node of the tree in `json` that has the role `role` and the
/// name `name`, whole and with the case as it is, in the tree's order:
/// by node number. A node that has no place in the window is not
/// found, as there is nothing to say of where it is.
///
/// # Errors
///
/// When `json` is no tree.
pub fn find(json: &str, role: &str, name: &str) -> Result<Vec<Found>, String> {
    let mut found = of_role(json, role)?;
    found.retain(|node| node.name == name);
    Ok(found)
}

/// Each node of the tree in `json` that has the role `role` and a place in
/// the window, in the tree's order.
///
/// # Errors
///
/// When `json` is no tree.
pub fn of_role(json: &str, role: &str) -> Result<Vec<Found>, String> {
    let tree = parsed(json)?;
    let nodes = nodes(&tree)?;
    Ok(nodes.iter().filter_map(placed).filter(|node| node.role == role).collect())
}

/// The window itself: the node the tree in `json` starts at. None when it
/// has no place yet.
///
/// # Errors
///
/// When `json` is no tree.
pub fn root(json: &str) -> Result<Option<Found>, String> {
    let tree = parsed(json)?;
    let root = tree.get("root").and_then(Value::as_u64).ok_or("a tree with no root")?;
    let mut nodes = nodes(&tree)?.iter();
    Ok(nodes.find(|node| node.get("id").and_then(Value::as_u64) == Some(root)).and_then(placed))
}

/// The role and the name of the node the tree in `json` gives the
/// keyboard focus, as a person reads them: what the screen reader says
/// when the keyboard comes to it. None when the tree names no focus, or
/// no node of the tree has its number.
///
/// # Errors
///
/// When `json` is no tree.
pub fn focused(json: &str) -> Result<Option<(String, String)>, String> {
    let tree = parsed(json)?;
    let nodes = nodes(&tree)?;
    let Some(focus) = tree.get("focus").and_then(Value::as_u64) else { return Ok(None) };
    let node = nodes.iter().find(|node| node.get("id").and_then(Value::as_u64) == Some(focus));
    Ok(node.and_then(|node| {
        let role = node.get("role")?.as_str()?;
        Some((role.to_owned(), as_read(node.get("name")?.as_str()?)))
    }))
}

/// `text` as a person reads it.
fn as_read(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
        .map(|c| if matches!(c, '\u{a0}' | '\u{202f}') { ' ' } else { c })
        .collect()
}

fn parsed(json: &str) -> Result<Value, String> {
    serde_json::from_str(json).map_err(|why| format!("a tree that is no JSON: {why}"))
}

fn nodes(tree: &Value) -> Result<&Vec<Value>, String> {
    Ok(tree.get("nodes").and_then(Value::as_array).ok_or("a tree with no nodes")?)
}

/// The node `node` as a find, if it has a place.
fn placed(node: &Value) -> Option<Found> {
    let at = node.get("at")?.as_array()?;
    let [x, y, width, height] = at.iter().map(Value::as_f64).collect::<Option<Vec<_>>>()?[..]
    else {
        return None;
    };
    Some(Found {
        role: node.get("role")?.as_str()?.to_owned(),
        name: as_read(node.get("name").and_then(Value::as_str).unwrap_or_default()),
        at: [x, y, width, height],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = r#"{"root":1,"focus":2,"nodes":[
        {"id":1,"role":"window","name":"Notes","at":[0,0,320,200],"children":[2,3,4,5]},
        {"id":2,"role":"button","name":"Save","at":[10,20,60,24]},
        {"id":3,"role":"button","name":"Save as","at":[80,20,60.5,24]},
        {"id":4,"role":"heading","name":"Save","level":1,"at":[10,60,100,30]},
        {"id":5,"role":"button","name":"Save"}]}"#;

    #[test]
    fn a_node_is_found_by_its_role_and_its_whole_name() {
        let found = find(TREE, "button", "Save").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line(), "button Save 10 20 60 24");
        assert_eq!(found[0].center(), (40.0, 32.0));
    }

    #[test]
    fn the_root_is_the_window_whatever_its_name() {
        assert_eq!(root(TREE).unwrap().unwrap().line(), "window Notes 0 0 320 200");
        let unplaced = r#"{"root":1,"nodes":[{"id":1,"role":"window","name":"Notes"}]}"#;
        assert_eq!(root(unplaced).unwrap(), None);
        assert!(root(r#"{"nodes":[]}"#).is_err());
        let untitled = r#"{"root":1,"nodes":[{"id":1,"role":"window","at":[0,0,8,6]}]}"#;
        assert_eq!(root(untitled).unwrap().unwrap().line(), "window  0 0 8 6");
    }

    #[test]
    fn a_name_matches_whole_and_with_its_case() {
        assert!(find(TREE, "button", "Sav").unwrap().is_empty());
        assert!(find(TREE, "button", "save").unwrap().is_empty());
        assert_eq!(
            find(TREE, "button", "Save as").unwrap()[0].line(),
            "button Save as 80 20 60.5 24"
        );
    }

    #[test]
    fn the_nodes_of_a_role_are_those_with_a_place_in_the_tree_s_order() {
        let names = |role| {
            let nodes = of_role(TREE, role).unwrap();
            nodes.into_iter().map(|node| node.name).collect::<Vec<_>>()
        };
        assert_eq!(names("button"), ["Save", "Save as"]);
        assert_eq!(names("heading"), ["Save"]);
        assert!(names("link").is_empty());
    }

    #[test]
    fn a_role_matches_as_the_tree_spells_it() {
        assert_eq!(find(TREE, "heading", "Save").unwrap()[0].at, [10.0, 60.0, 100.0, 30.0]);
        assert!(find(TREE, "Heading", "Save").unwrap().is_empty());
        assert!(find(TREE, "link", "Save").unwrap().is_empty());
    }

    #[test]
    fn a_name_is_read_without_the_marks_around_its_arguments() {
        let tree = "{\"nodes\":[{\"id\":1,\"role\":\"heading\",\"name\":\"Count: \u{2068}0\u{2069}\",\
                    \"at\":[1,2,3,4]},{\"id\":2,\"role\":\"heading\",\
                    \"name\":\"Count:\u{a0}\u{2068}1\u{2069}\",\"at\":[1,2,3,4]}]}";
        assert_eq!(
            find(tree, "heading", "Count: 0").unwrap()[0].line(),
            "heading Count: 0 1 2 3 4"
        );
        assert_eq!(find(tree, "heading", "Count: 1").unwrap().len(), 1);
        assert!(find(tree, "heading", "Count: 2").unwrap().is_empty());
    }

    #[test]
    fn a_node_with_no_place_is_not_found() {
        // Node 5 is a button called Save too, and has no place.
        assert_eq!(find(TREE, "button", "Save").unwrap().len(), 1);
    }

    #[test]
    fn the_focus_is_the_node_the_tree_names_with_its_name_as_read() {
        assert_eq!(focused(TREE).unwrap(), Some(("button".to_owned(), "Save".to_owned())));
        let marked = "{\"focus\":7,\"nodes\":[{\"id\":7,\"role\":\"heading\",\
                      \"name\":\"Count:\u{a0}\u{2068}1\u{2069}\"}]}";
        assert_eq!(focused(marked).unwrap(), Some(("heading".to_owned(), "Count: 1".to_owned())));
    }

    #[test]
    fn a_tree_with_no_focus_or_a_focus_on_no_node_has_none() {
        assert_eq!(focused(r#"{"nodes":[{"id":1,"role":"window","name":"A"}]}"#).unwrap(), None);
        assert_eq!(
            focused(r#"{"focus":9,"nodes":[{"id":1,"role":"window","name":"A"}]}"#).unwrap(),
            None
        );
        assert!(focused("nope").unwrap_err().contains("no JSON"));
        assert!(focused("{}").unwrap_err().contains("no nodes"));
    }

    #[test]
    fn what_is_no_tree_is_refused() {
        assert!(find("nope", "button", "Save").unwrap_err().contains("no JSON"));
        assert!(find("{}", "button", "Save").unwrap_err().contains("no nodes"));
        assert!(find("[]", "button", "Save").is_err());
    }
}
