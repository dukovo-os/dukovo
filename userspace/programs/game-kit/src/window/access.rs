// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a game's window holds, as a screen reader is told it
//! (dukovo-accessibility(7), ADR 0880).
//!
//! A game describes its window as a [`Tree`] of [`Item`]s: a menu's rows
//! as groups of radio choices, its buttons, a status line, and the
//! board or the field as one item with a name. What goes to the window
//! server is an update, a JSON object of the nodes that changed since
//! the reader was last told, which [`Described`] works out by comparing
//! the tree with the one it sent. The first update after a reader begins
//! to listen holds the whole tree. Words that no item holds, such as
//! "Hit the wall", are said beside the tree ([`Said`]).
//!
//! Nothing here runs while no reader listens: the window asks the game
//! for its tree only when the window server says it is wanted. The
//! format is the man page's; the types are written here, with only the
//! roles and states a game has use for, because the `reading` library
//! that holds the whole set is not a dependency of this crate.

use serde::Serialize;

/// What an item is, which says how the reader says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// The window's root.
    Window,
    /// Things that belong together under one name: a menu's row, and
    /// the choices in it.
    Group,
    /// Words that are only read.
    Label,
    /// Something that says how things stand: the score, the best
    /// score.
    Status,
    /// Something to press.
    Button,
    /// One choice of several, of which one is chosen.
    Radio,
    /// A picture: the board or the field, as one item with a name.
    Image,
    /// Something the person should hear of at once.
    Alert,
}

/// How an item is, beside what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// A radio that is the choice made.
    Checked,
    /// The item chosen among its siblings.
    Selected,
}

/// One thing a window holds, with what is within it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The number the game knows it by: the same for as long as it is
    /// the same thing, and what a reader's action names it by
    /// ([`crate::window::Heard::Asked`]).
    pub id: u32,
    /// What it is.
    pub role: Role,
    /// What it is called.
    pub name: String,
    /// What it holds, if it holds something the name does not say: the
    /// score of a status.
    pub value: String,
    /// How it is.
    pub states: Vec<State>,
    /// Where it is in the window, in window units: x, y, width and
    /// height. The reader draws its mark around it.
    pub at: Option<[i32; 4]>,
    /// The items within it, in their order.
    pub items: Vec<Item>,
}

impl Item {
    /// An item of `role` named `name`, numbered `id`.
    #[must_use]
    pub fn new(id: u32, role: Role, name: &str) -> Item {
        Item {
            id,
            role,
            name: name.to_owned(),
            value: String::new(),
            states: Vec::new(),
            at: None,
            items: Vec::new(),
        }
    }

    /// The same item holding `value`.
    #[must_use]
    pub fn value(mut self, value: &str) -> Item {
        value.clone_into(&mut self.value);
        self
    }

    /// The same item in `state` as well.
    #[must_use]
    pub fn state(mut self, state: State) -> Item {
        self.states.push(state);
        self
    }

    /// The same item at the place `at` of the window.
    #[must_use]
    pub fn at(mut self, at: [i32; 4]) -> Item {
        self.at = Some(at);
        self
    }

    /// The same item with `item` after what is within it.
    #[must_use]
    pub fn with(mut self, item: Item) -> Item {
        self.items.push(item);
        self
    }
}

/// What a window holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    /// The window's root, with everything in it.
    pub root: Item,
    /// The number of the item that has the keyboard.
    pub focus: Option<u32>,
}

/// An item as the update's JSON has it, with its items by their
/// numbers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Node {
    id: u32,
    role: Role,
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    value: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    states: Vec<State>,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<[i32; 4]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<u32>,
}

/// Words to say that no item holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Said {
    /// The words.
    pub text: String,
    /// Whether they are said at once, over what was being said.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
}

/// The update as the window server reads it.
#[derive(Debug, Serialize)]
struct Update {
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nodes: Vec<Node>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    say: Vec<Said>,
}

/// The nodes of `item` and of everything within it, the item first.
fn flatten(item: &Item, nodes: &mut Vec<Node>) {
    nodes.push(Node {
        id: item.id,
        role: item.role,
        name: item.name.clone(),
        value: item.value.clone(),
        states: item.states.clone(),
        at: item.at,
        children: item.items.iter().map(|within| within.id).collect(),
    });
    for within in &item.items {
        flatten(within, nodes);
    }
}

/// What the reader was last told of a window.
#[derive(Debug, Default)]
pub struct Described {
    /// The tree as it was sent: its root's number and its nodes, and
    /// where the focus was. Nothing until a tree was sent.
    sent: Option<(u32, Vec<Node>, Option<u32>)>,
}

impl Described {
    /// The update that tells a reader what `tree` is, beside what it
    /// was told before, and `said`; `None` when it has nothing to add.
    /// The update is JSON in UTF-8.
    pub fn update(&mut self, tree: &Tree, said: Vec<Said>) -> Option<Vec<u8>> {
        let mut nodes = Vec::new();
        flatten(&tree.root, &mut nodes);
        let root = tree.root.id;
        let update = match self.sent.take() {
            None => Update { root: Some(root), focus: tree.focus, nodes: nodes.clone(), say: said },
            Some((was_root, was, was_focus)) => {
                let changed: Vec<Node> = nodes
                    .iter()
                    .filter(|node| was.iter().find(|before| before.id == node.id) != Some(node))
                    .cloned()
                    .collect();
                // A focus that goes nowhere is not told: the reader
                // keeps the last.
                let moved = tree.focus.filter(|_| tree.focus != was_focus);
                Update {
                    root: (root != was_root).then_some(root),
                    focus: moved,
                    nodes: changed,
                    say: said,
                }
            }
        };
        let told = update.root.is_some()
            || update.focus.is_some()
            || !update.nodes.is_empty()
            || !update.say.is_empty();
        self.sent = Some((root, nodes, tree.focus));
        // An update is numbers, words and lists of them, which always
        // are JSON.
        told.then(|| serde_json::to_vec(&update)).and_then(Result::ok)
    }

    /// The reader has less than was sent, or listens anew: it is told
    /// everything the next time.
    pub fn forget(&mut self) {
        self.sent = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Meander's menu as the reader is to hear it: a row for the speed
    /// with its three choices, the best score, and Play.
    fn menu(speed: usize) -> Tree {
        let choice = |id: u32, name: &str, chosen: bool| {
            let radio = Item::new(id, Role::Radio, name);
            if chosen { radio.state(State::Checked) } else { radio }
        };
        let names = ["Relaxed", "Normal", "Fast"];
        let row = names
            .iter()
            .enumerate()
            .fold(Item::new(10, Role::Group, "Speed"), |row, (place, name)| {
                row.with(choice(11 + place as u32, name, place == speed))
            });
        let root = Item::new(1, Role::Window, "Meander")
            .with(row)
            .with(Item::new(20, Role::Status, "Best score").value("1240"))
            .with(Item::new(30, Role::Button, "Play"));
        Tree { root, focus: Some(11 + speed as u32) }
    }

    fn json(bytes: &[u8]) -> serde_json::Value {
        serde_json::from_slice(bytes).unwrap()
    }

    #[test]
    fn the_first_update_is_the_whole_tree_in_the_manual_s_words() {
        let mut described = Described::default();
        assert!(described.sent.is_none());
        let bytes = described.update(&menu(1), Vec::new()).unwrap();
        assert!(described.sent.is_some());
        let expected = r#"{"root":1,"focus":12,"nodes":[
            {"id":1,"role":"window","name":"Meander","children":[10,20,30]},
            {"id":10,"role":"group","name":"Speed","children":[11,12,13]},
            {"id":11,"role":"radio","name":"Relaxed"},
            {"id":12,"role":"radio","name":"Normal","states":["checked"]},
            {"id":13,"role":"radio","name":"Fast"},
            {"id":20,"role":"status","name":"Best score","value":"1240"},
            {"id":30,"role":"button","name":"Play"}]}"#;
        assert_eq!(json(&bytes), json(expected.as_bytes()));
    }

    #[test]
    fn a_tree_that_did_not_change_has_nothing_to_tell() {
        let mut described = Described::default();
        described.update(&menu(1), Vec::new()).unwrap();
        assert_eq!(described.update(&menu(1), Vec::new()), None);
    }

    #[test]
    fn a_choice_made_sends_the_two_radios_it_changed_and_moves_the_focus() {
        let mut described = Described::default();
        described.update(&menu(1), Vec::new()).unwrap();
        let bytes = described.update(&menu(2), Vec::new()).unwrap();
        let expected = r#"{"focus":13,"nodes":[
            {"id":12,"role":"radio","name":"Normal"},
            {"id":13,"role":"radio","name":"Fast","states":["checked"]}]}"#;
        assert_eq!(json(&bytes), json(expected.as_bytes()));
    }

    #[test]
    fn words_to_say_go_beside_the_tree_and_alone_when_it_is_the_same() {
        let mut described = Described::default();
        described.update(&menu(0), Vec::new()).unwrap();
        let said = vec![
            Said { text: "Hit the wall".to_owned(), now: true },
            Said { text: "Score 12".to_owned(), now: false },
        ];
        let bytes = described.update(&menu(0), said).unwrap();
        let expected = r#"{"say":[{"text":"Hit the wall","now":true},{"text":"Score 12"}]}"#;
        assert_eq!(json(&bytes), json(expected.as_bytes()));
    }

    #[test]
    fn a_reader_that_listens_anew_is_told_the_whole_tree_again() {
        let mut described = Described::default();
        let first = described.update(&menu(0), Vec::new()).unwrap();
        described.forget();
        assert!(described.sent.is_none());
        assert_eq!(described.update(&menu(0), Vec::new()), Some(first));
    }

    #[test]
    fn an_item_of_a_new_number_is_sent_with_the_item_that_holds_it() {
        let mut described = Described::default();
        let with_row = |tree: &Tree| Tree {
            root: tree.root.clone().with(Item::new(40, Role::Button, "Quit")),
            focus: tree.focus,
        };
        described.update(&menu(0), Vec::new()).unwrap();
        let bytes = described.update(&with_row(&menu(0)), Vec::new()).unwrap();
        let expected = r#"{"nodes":[
            {"id":1,"role":"window","name":"Meander","children":[10,20,30,40]},
            {"id":40,"role":"button","name":"Quit"}]}"#;
        assert_eq!(json(&bytes), json(expected.as_bytes()));
    }

    #[test]
    fn a_place_is_four_numbers_of_the_window() {
        let board = Item::new(2, Role::Image, "Board").at([8, 40, 640, 480]);
        let mut nodes = Vec::new();
        flatten(&board, &mut nodes);
        let bytes = serde_json::to_vec(&nodes[0]).unwrap();
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            r#"{"id":2,"role":"image","name":"Board","at":[8,40,640,480]}"#
        );
    }
}
