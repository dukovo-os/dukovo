// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window holds, as its program says it: the updates a program
//! pushes (dukovo-accessibility(7), ADRs 0880 and 1020), and the tree
//! the screen reader keeps of them.
//!
//! An [`Update`] is what a program, or the window server for its own
//! lists and menus, writes as JSON; [`Update::read`] is the one place
//! such bytes are read, by the reader, which trusts none of them. A
//! [`Tree`] is a window's nodes after every update so far: a node an
//! update gives takes the place of the node of that number, and a node
//! the root no longer reaches is gone. However an update is made, a
//! tree holds no more than [`NODES_MOST`] nodes and [`BYTES_MOST`]
//! bytes of what they say, and walking it ends.
//!
//! The format's version 2 holds version 1's: each key means what it
//! meant, and a program of either version is read the same way. What
//! version 2 adds is for a toolkit's every widget, as DukUI's are: more
//! roles and states, a node's description, its range, its place in a
//! set, its actions and commands, its relations to other nodes, and a
//! text's selection and its place in a long document.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::says;

/// The most nodes a tree holds; an update's nodes over it are dropped.
pub const NODES_MOST: usize = 8192;

/// The most bytes of text a tree's nodes hold in all, as
/// [`Node::weight`] counts them: twice an update of 16 MiB. A node that
/// would take a tree over it is dropped.
pub const BYTES_MOST: usize = 32 << 20;

/// The most rows of text a node holds; more are dropped.
pub const LINES_MOST: usize = 1024;

/// The most commands a node offers, and the most nodes it names in each
/// of its relations; more are dropped.
pub const NAMED_MOST: usize = 256;

/// The most bytes a command's ID or name has; a command with more is
/// dropped. The reader names a command by its ID in one Wayland
/// message, which a long one would make larger than a message may be.
pub const COMMAND_TEXT_MOST: usize = 256;

/// What a node is, which says how it is read. A role this version does
/// not know is read by the node's name alone.
///
/// Version 1's roles come first. Where version 2 has a word of its own
/// for what one of them is, as `check` is a check box, version 1's word
/// stays the role's.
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
    /// A dialog that tells of something wrong and asks what to do.
    AlertDialog,
    /// A row of commands, as a command bar.
    Toolbar,
    /// A window's menu bar.
    MenuBar,
    /// A bar that says how things stand, at a window's foot.
    StatusBar,
    /// A way to move between a window's places, as a breadcrumb.
    Navigation,
    /// A row of a menu that is checked or not.
    CheckMenuItem,
    /// A row of a menu that is one choice of several.
    RadioMenuItem,
    /// Words that head what follows them, at a [`Node::level`].
    Heading,
    /// A button that stays pressed or not.
    ToggleButton,
    /// A button that opens a menu or a popup.
    PopupButton,
    /// A switch that is on or off.
    Switch,
    /// The choices of which one is chosen, as radios.
    RadioGroup,
    /// A choice of several shown one at a time, which opens a list.
    ComboBox,
    /// A number set by steps, with buttons up and down.
    SpinButton,
    /// A measure within a range, as a disk's fullness.
    Meter,
    /// A line to type a search into.
    SearchField,
    /// A line to type a password into: always protected.
    PasswordField,
    /// A field for a date.
    DateField,
    /// A field for a time of day.
    TimeField,
    /// Text that is read and not typed into, as a page.
    Document,
    /// Items in rows and columns.
    Grid,
    /// One item of a grid.
    GridCell,
    /// A table.
    Table,
    /// A row of a table, or of a tree with columns.
    Row,
    /// A cell of a table's row.
    Cell,
    /// The heading of a table's column.
    ColumnHeader,
    /// The heading of a table's row.
    RowHeader,
    /// Items that hold items, folded and unfolded.
    Tree,
    /// One item of a tree, at a [`Node::level`].
    TreeItem,
    /// The page a tab shows.
    TabPanel,
    /// A chart, read by its series and points.
    Chart,
    /// A video.
    Video,
    /// A web page in the window.
    WebView,
    /// Words that show while the pointer is on something.
    Tooltip,
    /// A picture a program draws itself, with its description.
    Canvas,
    /// A picture the graphics card draws, with its description.
    GpuView,
    /// The line between two panes, which moves to give one of them more room.
    Separator,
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
    /// A check that is neither checked nor not, as one for several
    /// things of which some are checked.
    Mixed,
    /// A toggle button that is pressed.
    Pressed,
    /// It must be filled in.
    Required,
    /// What it holds can be read and not changed.
    ReadOnly,
    /// A field of several lines.
    Multiline,
    /// A dialog that keeps the rest of its window from being used.
    Modal,
    /// A link that was followed.
    Visited,
    /// It opens a menu or a popup.
    HasPopup,
    /// More than one of its items can be selected.
    Multiselectable,
    /// It is read as one thing, with what is within it: a row of a list
    /// whose parts are not reached one by one.
    ReadAsOne,
    /// A state of a later version.
    #[serde(other)]
    Unknown,
}

/// A thing a node can be asked to do: the `act` and `act_on` events
/// (dukovo_accessibility_v1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    /// Take the keyboard.
    Focus,
    /// Do what a click does.
    Press,
    /// Scroll into sight.
    Show,
    /// Take a value the reader gives.
    SetValue,
    /// Raise its value a step.
    Increment,
    /// Lower its value a step.
    Decrement,
    /// Show its children.
    Expand,
    /// Fold its children away.
    Collapse,
    /// Select some of its text.
    SetSelection,
    /// Open its context menu.
    ShowMenu,
    /// An action of a later version.
    #[serde(other)]
    Unknown,
}

/// Where a node's value is in its range: a slider's, a meter's, a
/// progress bar's or a scroll bar's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Range {
    /// The least the value can be.
    pub min: f64,
    /// The most the value can be.
    pub max: f64,
    /// How far a step takes it, if it moves by steps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    /// The value, if it is known: a progress bar that does not know how
    /// far it has come has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<f64>,
}

/// A command a node offers beside its own action, as the commands of
/// its context menu: the `run` action runs one by its ID.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Command {
    /// What the program knows it by.
    pub id: String,
    /// What it is called, as its menu shows it.
    pub name: String,
}

/// The nodes a node names in each way it has to do with them, each by
/// its number.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Relations {
    /// Those whose text names it, as a form's label.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub labeled_by: Vec<u32>,
    /// Those whose text says more of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub described_by: Vec<u32>,
    /// Those it changes, as a tab its page.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<u32>,
    /// Those that hold more of it, as a footnote.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<u32>,
    /// Those that say what is wrong with what it holds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub error_message: Vec<u32>,
    /// Those to read after it, where that is not the order of the tree.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flows_to: Vec<u32>,
}

impl Relations {
    /// Whether it names no node.
    pub fn is_empty(&self) -> bool {
        self.lists().iter().all(|list| list.is_empty())
    }

    /// Each relation's list.
    fn lists(&self) -> [&Vec<u32>; 6] {
        [
            &self.labeled_by,
            &self.described_by,
            &self.controls,
            &self.details,
            &self.error_message,
            &self.flows_to,
        ]
    }

    /// Keeps each list to [`NAMED_MOST`] nodes.
    fn cut(&mut self) {
        for list in [
            &mut self.labeled_by,
            &mut self.described_by,
            &mut self.controls,
            &mut self.details,
            &mut self.error_message,
            &mut self.flows_to,
        ] {
            list.truncate(NAMED_MOST);
        }
    }
}

/// How a node that changes by itself is heard when it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Live {
    /// When what is being said is done.
    Polite,
    /// At once, over what was being said.
    Assertive,
    /// A way of a later version, heard as polite.
    #[serde(other)]
    Unknown,
}

/// One thing a window holds.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "kebab-case")]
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
    /// What more there is to know of it, said after its name: a list
    /// row's other texts.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// For a field that is empty: what it shows in its place.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub placeholder: String,
    /// Why it cannot be used now, or why what it holds is not accepted.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// A heading's level, from 1, or how deep an item of a tree is,
    /// from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    /// Where its value is in its range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    /// Its place among the items of its set, from 1, and how many those
    /// are, where its siblings in the tree are not all of them, as for
    /// a long list of which the rows in view are sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<[u32; 2]>,
    /// For a list, a grid, a table or a tree: how many items or rows it
    /// holds in all, of which its children may be some.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// For a grid or a table: how many columns it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    /// For a cell or a row: its row, and its column, from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<[u32; 2]>,
    /// What it can be asked to do beside taking the keyboard and being
    /// scrolled into sight, which every node can.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// The commands it offers, in the order its menu has them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<Command>,
    /// The other nodes it has to do with.
    #[serde(skip_serializing_if = "Relations::is_empty")]
    pub relations: Relations,
    /// How it is heard when it changes by itself: none for a node that
    /// is not heard so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<Live>,
    /// The language of its text, as a BCP 47 tag, where it is not its
    /// window's.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,
    /// For text: where its selection begins and ends, each as the row
    /// and the character in it, as [`Node::caret`] counts them. The end
    /// is where the text cursor is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<[u32; 4]>,
    /// For a long text of which the rows near its view are sent: the
    /// row of the whole text that its first line is, from 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_line: Option<u32>,
    /// For such a text: how many rows the whole text has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_count: Option<u32>,
}

impl Node {
    /// Whether the node is in `state`.
    pub fn is(&self, state: State) -> bool {
        self.states.contains(&state)
    }

    /// What of the node is said when the keyboard comes to it: a node
    /// given anew with these as they were has nothing new to say.
    fn spoken(&self) -> (Role, &str, &str, Option<f64>, &[State]) {
        let now = self.range.and_then(|range| range.now);
        (self.role, &self.name, &self.value, now, &self.states)
    }

    /// How many bytes of the reader's memory the node takes, near
    /// enough: its text, and four for each number it names.
    pub fn weight(&self) -> usize {
        let texts = [
            &self.name,
            &self.value,
            &self.hint,
            &self.description,
            &self.placeholder,
            &self.reason,
            &self.language,
        ];
        let lines = self.lines.iter().map(String::len).sum::<usize>();
        let commands = self.commands.iter().map(|command| command.id.len() + command.name.len());
        let named = self.relations.lists().iter().map(|list| list.len()).sum::<usize>();
        texts.iter().map(|text| text.len()).sum::<usize>()
            + lines
            + commands.sum::<usize>()
            + 4 * (self.children.len() + named)
    }

    /// Keeps what the node holds within what a tree keeps of one.
    fn cut(&mut self) {
        self.lines.truncate(LINES_MOST);
        self.commands.retain(|command| {
            command.id.len() <= COMMAND_TEXT_MOST && command.name.len() <= COMMAND_TEXT_MOST
        });
        self.commands.truncate(NAMED_MOST);
        self.relations.cut();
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
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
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
    /// The words to say: those that are no node's, and what is said of
    /// the live nodes that changed without the keyboard being on them.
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
    /// The [`Node::weight`] of all of them.
    bytes: usize,
}

impl Tree {
    /// Takes `update` in, and says what of it the reader speaks of.
    pub fn apply(&mut self, update: Update) -> Changed {
        let mut changed = Changed { say: update.say, ..Changed::default() };
        // What the first tree of a window holds is there, and did not
        // change.
        let shown = self.root.is_some();
        let mut alive = Vec::new();
        if update.root.is_some() {
            self.root = update.root;
        }
        let focus = update.focus.or(self.focus);
        changed.focus = focus != self.focus;
        self.focus = focus;
        for mut node in update.nodes {
            let id = node.id;
            let was = self.nodes.get(&id).map(Node::weight);
            if was.is_none() && self.nodes.len() >= NODES_MOST {
                continue;
            }
            node.cut();
            let wrote = std::mem::take(&mut node.wrote);
            let bytes = self.bytes - was.unwrap_or(0) + node.weight();
            if bytes > BYTES_MOST {
                continue;
            }
            if !wrote.is_empty() {
                changed.wrote.push((id, wrote));
            }
            self.bytes = bytes;
            let before = self.nodes.insert(id, node);
            let now = self.nodes.get(&id);
            let another = before.as_ref().map(Node::spoken) != now.map(Node::spoken);
            if Some(id) == self.focus {
                changed.focus |= another;
            } else if let Some(live) = now.and_then(|node| node.live)
                && another
                && shown
            {
                alive.push((id, live));
            }
        }
        let reached: HashSet<u32> = self.order().into_iter().collect();
        let mut dropped = 0;
        self.nodes.retain(|id, node| {
            let reachable = reached.contains(id);
            if !reachable {
                dropped += node.weight();
            }
            reachable
        });
        self.bytes -= dropped;
        for (id, live) in alive {
            let text = says::of(self, id);
            if !text.is_empty() {
                changed.say.push(Say { text, now: live == Live::Assertive });
            }
        }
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
    fn a_live_node_is_said_as_it_changes_and_not_as_its_window_opens() {
        let live =
            |id, name: &str, live| Node { live: Some(live), ..node(id, Role::Label, name, &[]) };
        let mut tree = Tree::default();
        let mut opens = window();
        opens.nodes[0].children.extend([5, 6]);
        opens.nodes.push(live(5, "3 files", Live::Polite));
        assert_eq!(tree.apply(opens).say, []);
        let mut said = |nodes| tree.apply(Update { nodes, ..Update::default() }).say;
        let say = |text: &str, now| vec![Say { text: text.to_owned(), now }];
        assert_eq!(said(vec![live(5, "4 files", Live::Polite)]), say("4 files", false));
        assert_eq!(
            said(vec![live(6, "The disk is full", Live::Assertive)]),
            say("The disk is full", true)
        );
        // Given anew as it was, or without words, it has nothing to say,
        // and neither has one that the root does not reach.
        assert_eq!(said(vec![live(5, "4 files", Live::Polite)]), []);
        assert_eq!(said(vec![live(5, "", Live::Polite)]), []);
        assert_eq!(said(vec![live(9, "Nowhere", Live::Polite)]), []);
        // With the keyboard on it, it is said as every node is.
        let focus = Update { focus: Some(5), ..Update::default() };
        assert!(tree.apply(focus).focus);
        let nodes = vec![live(5, "5 files", Live::Polite)];
        let changed = tree.apply(Update { nodes, ..Update::default() });
        assert!(changed.focus && changed.say.is_empty());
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
    fn version_2s_keys_are_read_as_they_were_written() {
        let read = Update::read(
            br#"{"root":1,"focus":3,"nodes":[
              {"id":1,"role":"window","name":"Tasks","children":[2,3,4]},
              {"id":2,"role":"heading","name":"Today","level":2},
              {"id":3,"role":"slider","name":"Volume","value":"40%",
               "range":{"min":0,"max":100,"step":5,"now":40},
               "actions":["increment","decrement","set-value"],
               "relations":{"labeled-by":[2],"error-message":[4]},
               "states":["required","read-as-one"],"language":"fr-CA"},
              {"id":4,"role":"list","count":1000000,"children":[5],
               "states":["multiselectable"]},
              {"id":5,"role":"item","name":"Pin","set":[37,1000000],
               "commands":[{"id":"task.pin","name":"Pin"}],"live":"polite",
               "description":"Due Friday","reason":"","first-line":4,
               "line-count":90,"selection":[0,2,0,5]}]}"#,
        )
        .unwrap();
        let slider = &read.nodes[2];
        assert_eq!(
            slider.range,
            Some(Range { min: 0.0, max: 100.0, step: Some(5.0), now: Some(40.0) })
        );
        assert_eq!(slider.actions, [Action::Increment, Action::Decrement, Action::SetValue]);
        assert_eq!(slider.relations.labeled_by, [2]);
        assert_eq!(slider.relations.error_message, [4]);
        assert_eq!(slider.states, [State::Required, State::ReadAsOne]);
        let item = &read.nodes[4];
        assert_eq!(
            (item.set, item.first_line, item.line_count),
            (Some([37, 1_000_000]), Some(4), Some(90))
        );
        assert_eq!(item.commands[0], Command { id: "task.pin".into(), name: "Pin".into() });
        assert_eq!((item.live, item.selection), (Some(Live::Polite), Some([0, 2, 0, 5])));
        assert_eq!((read.nodes[1].role, read.nodes[1].level), (Role::Heading, Some(2)));
        assert_eq!(read.nodes[3].count, Some(1_000_000));
        assert_eq!(Update::read(&read.written()), Some(read.clone()));
        let text = String::from_utf8(read.written()).unwrap();
        for key in [r#""first-line":4"#, r#""labeled-by":[2]"#, r#""error-message":[4]"#] {
            assert!(text.contains(key), "{key} in {text}");
        }
        let roles = [Role::AlertDialog, Role::GpuView, Role::CheckMenuItem, Role::Separator];
        let words = serde_json::to_string(&roles).unwrap();
        assert_eq!(words, r#"["alert-dialog","gpu-view","check-menu-item","separator"]"#);
    }

    #[test]
    fn an_action_or_a_way_of_being_heard_of_a_later_version_is_read_as_unknown() {
        let read = Update::read(
            br#"{"nodes":[{"id":1,"actions":["press","fold-in-half"],"live":"urgent"}]}"#,
        )
        .unwrap();
        assert_eq!(read.nodes[0].actions, [Action::Press, Action::Unknown]);
        assert_eq!(read.nodes[0].live, Some(Live::Unknown));
    }

    #[test]
    fn a_tree_keeps_no_more_text_or_names_than_it_may() {
        let mut tree = Tree::default();
        let mut big = node(2, Role::Label, "", &[]);
        big.name = "a".repeat(BYTES_MOST);
        let commands =
            (0..NAMED_MOST + 9).map(|at| Command { id: at.to_string(), name: String::new() });
        let mut named = node(3, Role::Button, "Save", &[]);
        named.commands = commands.collect();
        named.relations.controls = vec![1; NAMED_MOST + 1];
        let root = node(1, Role::Window, "Notes", &[2, 3]);
        tree.apply(Update { root: Some(1), nodes: vec![root, big, named], ..Update::default() });
        // The label would take the tree over what it may hold.
        assert_eq!(tree.order(), [1, 3]);
        let named = tree.node(3).unwrap();
        assert_eq!(
            (named.commands.len(), named.relations.controls.len()),
            (NAMED_MOST, NAMED_MOST)
        );
        // A node given anew is weighed in the place of the one before.
        let mut smaller = node(2, Role::Label, "", &[]);
        smaller.name = "a".repeat(BYTES_MOST / 2);
        tree.apply(Update { nodes: vec![smaller.clone()], ..Update::default() });
        assert_eq!(tree.order(), [1, 2, 3]);
        tree.apply(Update { nodes: vec![smaller], ..Update::default() });
        assert!(tree.node(2).is_some());
        assert_eq!(tree.bytes, tree.nodes.values().map(Node::weight).sum::<usize>());
    }

    #[test]
    fn a_command_with_a_long_id_or_name_is_dropped_and_the_others_stay() {
        let command = |id: &str, name: &str| Command { id: id.into(), name: name.into() };
        let longest = "a".repeat(COMMAND_TEXT_MOST);
        let too_long = "a".repeat(COMMAND_TEXT_MOST + 1);
        let mut menu = node(1, Role::Window, "Notes", &[]);
        menu.commands = vec![
            command("task.pin", "Pin"),
            command(&too_long, "Long ID"),
            command("long.name", &too_long),
            command(&longest, &longest),
        ];
        let mut tree = Tree::default();
        tree.apply(Update { root: Some(1), nodes: vec![menu], ..Update::default() });
        let kept = &tree.node(1).unwrap().commands;
        assert_eq!(kept, &[command("task.pin", "Pin"), command(&longest, &longest)]);
    }

    #[test]
    fn the_weight_of_a_tree_follows_the_nodes_added_replaced_and_dropped() {
        let weighed =
            |tree: &Tree| (tree.bytes, tree.nodes.values().map(Node::weight).sum::<usize>());
        let mut tree = Tree::default();
        tree.apply(window());
        let (kept, summed) = weighed(&tree);
        assert_eq!(kept, summed);
        assert!(kept > 0);
        // A node replaced by a heavier one, and the label dropped with
        // the root's children it no longer names.
        let mut heavier = node(3, Role::Button, "Save", &[]);
        heavier.description = "d".repeat(100);
        let root = node(1, Role::Window, "Notes", &[3, 4]);
        tree.apply(Update { nodes: vec![root, heavier], ..Update::default() });
        assert!(tree.node(2).is_none());
        let (kept, summed) = weighed(&tree);
        assert_eq!(kept, summed);
        // Everything given but the root is dropped with its children.
        tree.apply(Update { nodes: vec![node(1, Role::Window, "", &[])], ..Update::default() });
        assert_eq!(tree.nodes.len(), 1);
        assert_eq!(
            weighed(&tree),
            (tree.node(1).unwrap().weight(), tree.node(1).unwrap().weight())
        );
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
