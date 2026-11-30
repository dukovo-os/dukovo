// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window holds, as its program says it: the updates a program
//! pushes (dukovo-accessibility(7), ADR 0880), and the tree the screen
//! reader keeps of them.
//!
//! An [`Update`] is what a program, or the window server for its own
//! lists and menus, writes as JSON; [`Update::read`] is the one place
//! such bytes are read, by the reader, which trusts none of them. A
//! [`Tree`] is a window's nodes after every update so far: a node an
//! update gives takes the place of the node of that number, and a node
//! the root no longer reaches is gone. However an update is made, a
//! tree holds no more than [`NODES_MOST`] nodes and walking it ends.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// The most nodes a tree holds; an update's nodes over it are dropped.
pub const NODES_MOST: usize = 8192;

/// The most rows of text a node holds; more are dropped.
pub const LINES_MOST: usize = 1024;

/// What a node is, which says how it is read. A role this version does
/// not know is read by the node's name alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// A window's root.
    Window,
    /// A part of a window with things in it.
    Pane,
    /// Things that belong together under one name.
    Group,
    /// Words that are only read.
    Label,
    /// Something to press.
    Button,
    /// A box that is checked or not.
    Check,
    /// One choice of several, of which one is chosen.
    Radio,
    /// A line to type into.
    Field,
    /// Text of several lines.
    Text,
    /// A terminal's screen.
    Terminal,
    /// A list of items.
    List,
    /// One item of a list.
    Item,
    /// A menu.
    Menu,
    /// One row of a menu.
    MenuItem,
    /// A row of tabs.
    Tabs,
    /// One tab.
    Tab,
    /// A window that asks for an answer before the rest goes on.
    Dialog,
    /// Something the person should hear of at once.
    Alert,
    /// Something that says how things stand.
    Status,
    /// A picture.
    Image,
    /// Something that leads elsewhere.
    Link,
    /// How far something has come.
    Progress,
    /// A value set by sliding.
    Slider,
    /// A role of a later version.
    #[default]
    #[serde(other)]
    Unknown,
}

/// How a node is, beside what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// It cannot be used now.
    Disabled,
    /// A check or a menu's row that is on.
    Checked,
    /// The item chosen among its siblings.
    Selected,
    /// Its children show.
    Expanded,
    /// Its children are folded away.
    Collapsed,
    /// It is at work and will change.
    Busy,
    /// What it holds is not accepted.
    Invalid,
    /// What it holds is secret, as a password is: its value and its
    /// lines are never said.
    Protected,
    /// A window that is minimized.
    Minimized,
    /// An administrator's, in a person's desktop.
    Elevated,
    /// A terminal whose program names what it shows (ADR 0325): what it
    /// draws is not read by its changes.
    NamesItself,
    /// A state of a later version.
    #[serde(other)]
    Unknown,
}

/// One thing a window holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Node {
    /// The number its program knows it by.
    pub id: u32,
    /// What it is.
    pub role: Role,
    /// What it is called.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// What it holds: a field's text, a slider's value.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// What else there is to say of it: the key that chooses it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// How it is.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<State>,
    /// Where it is in its window: x, y, width, height.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[i32; 4]>,
    /// The numbers of the nodes within it, in their order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<u32>,
    /// The rows of its text, for text and a terminal.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// Where its text cursor is: the row, then the column, from 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caret: Option<[u32; 2]>,
    /// For a terminal: what was written to it since the update before,
    /// as a stream with its line ends.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub wrote: String,
}

impl Node {
    /// Whether the node is in `state`.
    pub fn is(&self, state: State) -> bool {
        self.states.contains(&state)
    }

    /// What of the node is said when the keyboard comes to it: a node
    /// given anew with these as they were has nothing new to say.
    fn spoken(&self) -> (Role, &str, &str, &[State]) {
        (self.role, &self.name, &self.value, &self.states)
    }
}

/// Words to say that are no node's, as a console's program says them
/// with OSC 7700 (ADR 0325).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Say {
    /// The words.
    pub text: String,
    /// Whether they are said at once, over what was being said.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
}

/// What a program pushes: the nodes that changed, and what else is to
/// be said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Update {
    /// The number of the tree's root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<u32>,
    /// The number of the node that has the keyboard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<u32>,
    /// The nodes that are new or changed, each whole.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<Node>,
    /// Words to say that are no node's.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub say: Vec<Say>,
}

impl Update {
    /// The update `bytes` hold, if they are one: a JSON object.
    pub fn read(bytes: &[u8]) -> Option<Update> {
        // The reader of JSON would take a list for the object's values
        // in their order, which no update is written as.
        let object = bytes.trim_ascii_start().first() == Some(&b'{');
        serde_json::from_slice(bytes).ok().filter(|_| object)
    }

    /// The update as a program sends it.
    pub fn written(&self) -> Vec<u8> {
        // A value of strings, numbers and lists is always written.
        serde_json::to_vec(self).unwrap_or_default()
    }
}

/// What applying an update changed that the reader speaks of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// The keyboard is on another node than before, or the node it is
    /// on has another name, value or state.
    pub focus: bool,
    /// The words to say that are no node's.
    pub say: Vec<Say>,
    /// What was written to terminals, each by its node's number.
    pub wrote: Vec<(u32, String)>,
}

/// A window's nodes after every update so far.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    root: Option<u32>,
    focus: Option<u32>,
    nodes: HashMap<u32, Node>,
}

impl Tree {
    /// Takes `update` in, and says what of it the reader speaks of.
    pub fn apply(&mut self, update: Update) -> Changed {
        let mut changed = Changed { say: update.say, ..Changed::default() };
        if update.root.is_some() {
            self.root = update.root;
        }
        let focus = update.focus.or(self.focus);
        changed.focus = focus != self.focus;
        self.focus = focus;
        for mut node in update.nodes {
            if !self.nodes.contains_key(&node.id) && self.nodes.len() >= NODES_MOST {
                continue;
            }
            let id = node.id;
            node.lines.truncate(LINES_MOST);
            let wrote = std::mem::take(&mut node.wrote);
            if !wrote.is_empty() {
                changed.wrote.push((node.id, wrote));
            }
            let before = self.nodes.insert(node.id, node);
            if Some(id) == self.focus {
                let now = self.nodes.get(&id);
                changed.focus |= before.as_ref().map(Node::spoken) != now.map(Node::spoken);
            }
        }
        let reached: HashSet<u32> = self.order().into_iter().collect();
        self.nodes.retain(|id, _| reached.contains(id));
        changed
    }

    /// The node of the number `id`.
    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.get(&id)
    }

    /// The tree's root.
    pub fn root(&self) -> Option<&Node> {
        self.node(self.root?)
    }

    /// The node that has the keyboard.
    pub fn focus(&self) -> Option<&Node> {
        self.node(self.focus?)
    }

    /// The numbers of the nodes the root reaches, each once: a node
    /// before the nodes within it, and those in their order.
    pub fn order(&self) -> Vec<u32> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut seen = HashSet::with_capacity(self.nodes.len());
        let mut next: Vec<u32> = self.root.into_iter().collect();
        while let Some(id) = next.pop() {
            let Some(node) = self.nodes.get(&id) else { continue };
            if !seen.insert(id) {
                continue;
            }
            order.push(id);
            next.extend(node.children.iter().rev());
        }
        order
    }

    /// The node `id` is within, if the root reaches one.
    pub fn parent(&self, id: u32) -> Option<&Node> {
        self.nodes.values().find(|node| node.children.contains(&id))
    }

    /// Where the node `id` stands among the nodes of its role within
    /// the node it is in, and how many those are: "2 of 5".
    pub fn place(&self, id: u32) -> Option<(usize, usize)> {
        let role = self.node(id)?.role;
        let alike: Vec<u32> = self
            .parent(id)?
            .children
            .iter()
            .copied()
            .filter(|&other| self.node(other).is_some_and(|other| other.role == role))
            .collect();
        let at = alike.iter().position(|&other| other == id)?;
        Some((at + 1, alike.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, role: Role, name: &str, children: &[u32]) -> Node {
        Node { id, role, name: name.to_owned(), children: children.to_vec(), ..Node::default() }
    }

    fn window() -> Update {
        Update {
            root: Some(1),
            focus: Some(3),
            nodes: vec![
                node(1, Role::Window, "Notes", &[2, 3, 4]),
                node(2, Role::Label, "Title", &[]),
                node(3, Role::Button, "Save", &[]),
                node(4, Role::Button, "Close", &[]),
            ],
            say: vec![],
        }
    }

    #[test]
    fn an_update_is_read_as_it_was_written_and_the_empty_is_left_out() {
        let update = window();
        let written = update.written();
        assert_eq!(Update::read(&written), Some(update));
        let text = String::from_utf8(written).unwrap();
        assert!(text.contains(r#"{"id":2,"role":"label","name":"Title"}"#), "{text}");
        assert_eq!(Update::default().written(), b"{}");
        assert_eq!(Update::read(b"{}"), Some(Update::default()));
        assert_eq!(Update::read(b"[]"), None);
        assert_eq!(Update::read(b"{\"nodes\": [{\"id\": -1}]}"), None);
    }

    #[test]
    fn a_role_or_state_of_a_later_version_is_read_as_unknown() {
        let update = Update::read(
            br#"{"root":1,"nodes":[{"id":1,"role":"hologram","name":"Globe",
                "states":["spinning","busy"],"later":true}]}"#,
        )
        .unwrap();
        assert_eq!(update.nodes[0].role, Role::Unknown);
        assert_eq!(update.nodes[0].states, [State::Unknown, State::Busy]);
        let kebab = serde_json::to_string(&[Role::MenuItem]).unwrap();
        assert_eq!(kebab, r#"["menu-item"]"#);
        let state = serde_json::to_string(&[State::NamesItself]).unwrap();
        assert_eq!(state, r#"["names-itself"]"#);
    }

    #[test]
    fn nodes_are_replaced_removed_and_reordered_by_updates() {
        let mut tree = Tree::default();
        let changed = tree.apply(window());
        assert!(changed.focus);
        assert_eq!(tree.order(), [1, 2, 3, 4]);
        assert_eq!(tree.focus().map(|node| node.name.as_str()), Some("Save"));
        assert_eq!(tree.place(3), Some((1, 2)));
        assert_eq!(tree.place(4), Some((2, 2)));
        // The root given anew without the label, its buttons in another
        // order: the label is gone, and the focus is where it was.
        let update =
            Update { nodes: vec![node(1, Role::Window, "Notes", &[4, 3])], ..Update::default() };
        let changed = tree.apply(update);
        assert!(!changed.focus);
        assert_eq!(tree.order(), [1, 4, 3]);
        assert!(tree.node(2).is_none());
        assert_eq!(tree.place(3), Some((2, 2)));
        // The focused node with another name is a change of what has the
        // focus; given anew as it was, or moved, it is none.
        let update =
            Update { nodes: vec![node(3, Role::Button, "Saved", &[])], ..Update::default() };
        assert!(tree.apply(update).focus);
        let mut moved = node(3, Role::Button, "Saved", &[]);
        moved.at = Some([4, 4, 80, 24]);
        assert!(!tree.apply(Update { nodes: vec![moved], ..Update::default() }).focus);
        assert_eq!(tree.parent(3).map(|node| node.id), Some(1));
    }

    #[test]
    fn a_tree_that_loops_or_names_nodes_never_given_is_walked_to_its_end() {
        let mut tree = Tree::default();
        tree.apply(Update {
            root: Some(1),
            nodes: vec![node(1, Role::Window, "", &[2, 9, 2]), node(2, Role::Pane, "", &[1, 2])],
            ..Update::default()
        });
        assert_eq!(tree.order(), [1, 2]);
        // A node nothing reaches is not kept.
        tree.apply(Update { nodes: vec![node(7, Role::Label, "stray", &[])], ..Update::default() });
        assert!(tree.node(7).is_none());
    }

    #[test]
    fn a_tree_holds_no_more_nodes_than_it_may() {
        let mut tree = Tree::default();
        let most = u32::try_from(NODES_MOST).unwrap();
        let children: Vec<u32> = (2..most + 100).collect();
        let mut nodes = vec![node(1, Role::List, "", &children)];
        nodes.extend(children.iter().map(|&id| node(id, Role::Item, "", &[])));
        tree.apply(Update { root: Some(1), nodes, ..Update::default() });
        assert_eq!(tree.order().len(), NODES_MOST);
    }

    #[test]
    fn what_a_terminal_wrote_is_handed_on_once_and_not_kept() {
        let mut tree = Tree::default();
        let mut screen = node(1, Role::Terminal, "", &[]);
        screen.wrote = "total 2\n".to_owned();
        screen.lines = vec!["total 2".to_owned(), "# ".to_owned()];
        let say = vec![Say { text: "Disk, step 3 of 6".to_owned(), now: true }];
        let changed = tree.apply(Update {
            root: Some(1),
            nodes: vec![screen],
            say: say.clone(),
            ..Update::default()
        });
        assert_eq!(changed.wrote, [(1, "total 2\n".to_owned())]);
        assert_eq!(changed.say, say);
        assert_eq!(tree.node(1).unwrap().wrote, "");
        assert_eq!(tree.node(1).unwrap().lines.len(), 2);
    }
}
