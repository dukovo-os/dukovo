// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Finding and reading a test app's elements as the screen reader finds
//! and reads them (section 23.2 of the design).
//!
//! The tree searched is the one the platform's screen reader keeps for
//! the window the person is in: what the window described, carried as
//! windowd carries it, or, while a modal dialog shows over the window,
//! the dialog's, which is a window of its own that takes the person until
//! it closes.
//! Nothing here reads a widget, so a test sees only what a person using
//! the screen reader would. A search that finds nothing, or more than
//! one, fails with the part of the tree it searched printed, so the
//! failure shows what was there instead.
//!
//! Text is compared as a person reads it: without the marks Fluent puts
//! around each argument to keep its direction, and with formatting's
//! no-break spaces as plain spaces.

use std::collections::HashSet;
use std::fmt::{self, Write as _};
use std::hash::Hash;

use reading::tree::{Action as Offered, Node, Role as Reader, State, Tree};
use window_protocols::accessibility::Action as Asked;

use super::TestApp;
use crate::access::{Action, Role};
use crate::element::Node as ViewNode;
use crate::host::WindowHost;
pub(super) use crate::inspector::read::{ROLES, as_read, described, reader_role};
use crate::key::ElementKey;
use crate::reconcile::Retained;
use crate::window_tree::motion::Channel;

/// The most lines of the tree a failed search prints.
const OUTLINE_MOST: usize = 60;

/// How a search matches a name.
#[derive(Clone, Copy)]
enum Match<'t> {
    /// The whole name.
    Whole(&'t str),
    /// A part of it.
    Containing(&'t str),
}

impl Match<'_> {
    fn takes(self, name: &str) -> bool {
        let name = as_read(name);
        match self {
            Match::Whole(wanted) => name == as_read(wanted),
            Match::Containing(part) => name.contains(&as_read(part)),
        }
    }
}

/// A search: the role and the name looked for.
#[derive(Clone, Copy)]
struct Search<'t> {
    role: Role,
    name: Match<'t>,
}

impl fmt::Display for Search<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name {
            Match::Whole(name) => write!(f, "Role::{:?} named {name:?}", self.role),
            Match::Containing(part) => write!(f, "Role::{:?} whose name holds {part:?}", self.role),
        }
    }
}

/// Where a search looks: the whole window, or inside one element.
#[derive(Clone, Copy)]
struct Scope<'n> {
    /// The node searched below.
    node: u32,
    /// Whether the node itself may be found, as the window may.
    itself: bool,
    /// How a failure names the scope.
    named: &'n str,
}

/// The most places of one list a search scrolls to, so that a name no row
/// has ends in a failure and not in a walk of millions of rows.
const SEEK_STEPS_MOST: usize = 300;

/// The nodes under `scope` that `search` finds, in the reader's order.
fn search_in(tree: &Tree, scope: Scope<'_>, search: Search<'_>) -> Vec<u32> {
    let role = reader_role(search.role);
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut walk = vec![scope.node];
    while let Some(id) = walk.pop() {
        let Some(node) = tree.node(id).filter(|_| seen.insert(id)) else { continue };
        if (id != scope.node || scope.itself) && node.role == role && search.name.takes(&node.name)
        {
            found.push(id);
        }
        walk.extend(node.children.iter().rev());
    }
    found
}

/// The tree below `top`, one node a line, indented by depth, for a
/// failure: each node's role and name, and its value when it has one.
pub(super) fn outline(tree: &Tree, top: u32) -> String {
    let mut out = String::new();
    let mut lines = 0;
    let mut left = 0;
    let mut seen = HashSet::new();
    let mut walk = vec![(top, 0_usize)];
    while let Some((id, depth)) = walk.pop() {
        let Some(node) = tree.node(id).filter(|_| seen.insert(id)) else { continue };
        if lines == OUTLINE_MOST {
            left += 1;
        } else {
            lines += 1;
            let _ = write!(out, "\n{:indent$}{}", "", described(node), indent = 2 + depth * 2);
        }
        walk.extend(node.children.iter().rev().map(|child| (*child, depth + 1)));
    }
    if left > 0 {
        let _ = write!(out, "\n  and {left} more");
    }
    out
}

impl TestApp {
    /// The screen reader's tree of the window, once the window shows all
    /// it has been told.
    pub(crate) fn reader(&mut self) -> &Tree {
        self.show();
        self.tree()
    }

    /// The screen reader's tree of the window the person is in, as it
    /// is.
    pub(crate) fn tree(&self) -> &Tree {
        let window = self.reader_window();
        self.engine().host.platform().tree(window).expect("the app's window is open")
    }

    /// The window the person is in: the modal dialog over the app's
    /// window, the last opened, once the screen reader has its tree, or
    /// else the app's window.
    pub(super) fn reader_window(&self) -> dukui_platform::WindowId {
        let engine = self.engine();
        let platform = engine.host.platform();
        let modal = |window: &dukui_platform::WindowId| {
            matches!(platform.role(*window), Some(dukui_platform::Role::Dialog { modal: true, .. }))
                && platform.tree(*window).is_some_and(|tree| tree.root().is_some())
        };
        engine
            .host
            .shown()
            .surface_windows()
            .into_iter()
            .rev()
            .find(modal)
            .unwrap_or(engine.window())
    }

    /// The window's node, which a search of the whole window starts from.
    fn window_node(&mut self) -> u32 {
        let tree = self.reader();
        tree.root().map(|root| root.id).expect("the screen reader has the window's tree")
    }

    /// All that the screen reader has of the window, a line for each element.
    #[cfg(test)]
    pub(crate) fn all_said(&mut self) -> String {
        let window = self.window_node();
        outline(self.tree(), window)
    }

    /// The one element `search` finds in `scope`.
    fn one(&mut self, scope: Scope<'_>, search: Search<'_>) -> Found<'_> {
        self.show();
        if search_in(self.tree(), scope, search).is_empty() {
            self.seek(scope, search);
        }
        let tree = self.tree();
        match search_in(tree, scope, search).as_slice() {
            [id] => {
                let id = *id;
                Found { app: self, id, what: search.to_string() }
            }
            [] => panic!("no {search} {}; it holds:{}", scope.named, outline(tree, scope.node)),
            many => panic!(
                "{} of {search} {}, where one is wanted; it holds:{}",
                many.len(),
                scope.named,
                outline(tree, scope.node)
            ),
        }
    }

    /// Scrolls the window's lists until `search`, for a part of a row,
    /// finds something in `scope`: to the item of that `.row_name`, and
    /// else through each list from its start.
    fn seek(&mut self, scope: Scope<'_>, search: Search<'_>) {
        if !matches!(
            search.role,
            Role::ListItem
                | Role::Row
                | Role::RowHeader
                | Role::Cell
                | Role::TreeItem
                | Role::GridCell
        ) || self.reader_window() != self.engine().window()
        {
            return;
        }
        if matches!(search.name, Match::Whole(_)) {
            let named = |words: &str| search.name.takes(words);
            let host = &mut self.engine_mut().host;
            if host.seeking(|window, app| window.seek_named_row(app, named)) == Some(true) {
                self.show();
                if !search_in(self.tree(), scope, search).is_empty() {
                    return;
                }
            }
        }
        let host = &mut self.engine_mut().host;
        let lists = host.seeking(WindowHost::list_count).unwrap_or_default();
        for list in 0..lists {
            let mut from = 0;
            for _ in 0..SEEK_STEPS_MOST {
                let host = &mut self.engine_mut().host;
                let next = host.seeking(|window, app| window.seek_item(app, list, from)).flatten();
                let Some(next) = next else { break };
                from = next;
                self.show();
                if !search_in(self.tree(), scope, search).is_empty() {
                    return;
                }
            }
        }
    }

    /// Fails unless `search` finds nothing in `scope`.
    fn none(&mut self, scope: Scope<'_>, search: Search<'_>) {
        self.show();
        let tree = self.tree();
        let found = search_in(tree, scope, search);
        assert!(
            found.is_empty(),
            "{} of {search} {}, where none is wanted; it holds:{}",
            found.len(),
            scope.named,
            outline(tree, scope.node)
        );
    }

    /// The one element of `role` whose whole name is `name`.
    ///
    /// It searches the screen reader's tree, which holds the rows a list
    /// described: those in view and a screen above and below it, and the
    /// keyboard's. A search for a row or a cell that finds none there
    /// scrolls to it: to the item whose `.row_name` is `name`, and else
    /// through each list from its start, for as far as a few thousand
    /// rows, which is how a row of a list read by position is found. The
    /// lists stay where the search left them. [`TestApp::expect_none`] does
    /// not scroll: it says what the window has.
    ///
    /// # Panics
    ///
    /// When the window has none, or more than one: the message prints
    /// what the window holds.
    pub fn find(&mut self, role: Role, name: &str) -> Found<'_> {
        let node = self.window_node();
        let scope = Scope { node, itself: true, named: "in the window" };
        self.one(scope, Search { role, name: Match::Whole(name) })
    }

    /// The one element of `role` whose name holds `text`.
    ///
    /// # Panics
    ///
    /// When the window has none, or more than one.
    pub fn find_containing(&mut self, role: Role, text: &str) -> Found<'_> {
        let node = self.window_node();
        let scope = Scope { node, itself: true, named: "in the window" };
        self.one(scope, Search { role, name: Match::Containing(text) })
    }

    /// The element of `role` whose whole name is `name`, where the window has
    /// several: the one at `at` in the reading order, counted from 0. The
    /// second of two rows' buttons is `find_nth(Role::Button, "Remove", 1)`.
    /// Where the elements are what a test is about, give each a name or an ID
    /// of its own.
    ///
    /// # Panics
    ///
    /// When the window has not so many.
    pub fn find_nth(&mut self, role: Role, name: &str, at: usize) -> Found<'_> {
        self.show();
        let node = self.window_node();
        let scope = Scope { node, itself: true, named: "in the window" };
        let search = Search { role, name: Match::Whole(name) };
        let tree = self.tree();
        let found = search_in(tree, scope, search);
        let Some(&id) = found.get(at) else {
            panic!(
                "{} of {search} in the window, and number {at}, from 0, is wanted; it holds:{}",
                found.len(),
                outline(tree, node)
            );
        };
        Found { app: self, id, what: format!("{search}, number {at}") }
    }

    /// Passes when the window has exactly one element of `role` named
    /// `name`.
    ///
    /// # Panics
    ///
    /// When it has none, or more than one.
    pub fn expect(&mut self, role: Role, name: &str) {
        self.find(role, name);
    }

    /// Passes only when the window has no element of `role` named `name`.
    ///
    /// # Panics
    ///
    /// When it has one or more.
    pub fn expect_none(&mut self, role: Role, name: &str) {
        let node = self.window_node();
        let scope = Scope { node, itself: true, named: "in the window" };
        self.none(scope, Search { role, name: Match::Whole(name) });
    }

    /// Whether the window has an element of `role` named `name`, for a test
    /// that runs the app until something from outside shows in it.
    pub fn has(&mut self, role: Role, name: &str) -> bool {
        self.show();
        let scope = Scope { node: self.window_node(), itself: true, named: "in the window" };
        !search_in(self.tree(), scope, Search { role, name: Match::Whole(name) }).is_empty()
    }

    /// The names of every element of `role` in the window, in the reading
    /// order, as a person reads them: for a test that holds all of them to a
    /// rule, such as that a search finds each. An element with no name gives
    /// an empty one.
    pub fn names(&mut self, role: Role) -> Vec<String> {
        self.show();
        let scope = Scope { node: self.window_node(), itself: true, named: "in the window" };
        let tree = self.tree();
        let found = search_in(tree, scope, Search { role, name: Match::Containing("") });
        found.iter().filter_map(|id| Some(as_read(&tree.node(*id)?.name))).collect()
    }

    /// The one element of `role` named `name`, whose `find`, `expect` and
    /// the rest search only inside it.
    ///
    /// # Panics
    ///
    /// As [`TestApp::find`].
    pub fn within(&mut self, role: Role, name: &str) -> Found<'_> {
        self.find(role, name)
    }

    /// The element the app gave the ID `id` with `.id(..)`: the element
    /// itself when the screen reader reads it, or else the first inside
    /// it that the reader reads.
    ///
    /// # Panics
    ///
    /// When no element of the window's view, or more than one, has the
    /// ID, or the screen reader reads nothing of it.
    pub fn find_id<N: Hash + Eq + fmt::Debug + 'static>(&mut self, id: N) -> Found<'_> {
        self.show();
        let key = ElementKey::new(id);
        let engine = self.engine();
        let mut paths = Vec::new();
        if let Some(view) = engine.host.shown().view() {
            named_paths(view, &key, &mut Vec::new(), &mut paths);
        }
        let path = match paths.as_slice() {
            [path] => path,
            [] => panic!("no element of the window has the ID {key:?}"),
            many => panic!(
                "{} elements of the window have the ID {key:?}, where one is wanted",
                many.len()
            ),
        };
        let read = engine.host.shown().tree().node(path).and_then(first_read);
        let tree = self.tree();
        let Some(node) = read.and_then(|id| tree.node(id)) else {
            panic!("the screen reader reads nothing of the element with the ID {key:?}")
        };
        let (id, what) = (node.id, format!("the element with the ID {key:?}"));
        Found { app: self, id, what }
    }

    /// The element that has the keyboard's focus, if one in the window
    /// has it.
    pub fn focused(&mut self) -> Option<Found<'_>> {
        let node = focus_of(self.reader())?;
        let (id, what) = (node.id, described(node));
        Some(Found { app: self, id, what })
    }

    /// Has the screen reader ask `action` of the node `id`, described as
    /// `what`, and runs what follows.
    pub(super) fn ask(&mut self, id: u32, what: &str, action: Action) {
        let node = self.tree().node(id).unwrap_or_else(|| panic!("{what} is gone from the window"));
        // The number that the node has a named action of DukUI's own by.
        let named = |label: &'static str| {
            let env = self.engine().host.shown().tree().env();
            named_of(node, what, &env.text(&crate::Text::message(label)))
        };
        let (asked, offered, argument) = match action {
            Action::Default => (Asked::Press, Some(Offered::Press), String::new()),
            Action::Increment => (Asked::Increment, Some(Offered::Increment), String::new()),
            Action::Decrement => (Asked::Decrement, Some(Offered::Decrement), String::new()),
            Action::Focus => (Asked::Focus, None, String::new()),
            Action::ScrollIntoView => (Asked::Show, None, String::new()),
            Action::SetValue(value) => {
                (Asked::SetValue, Some(Offered::SetValue), value.to_string())
            }
            Action::SetText(text) => (Asked::SetValue, Some(Offered::SetValue), text),
            Action::SetSelection(bytes) => {
                let Some(argument) = selection(&node.lines, bytes.clone()) else {
                    panic!("{what} has no text at bytes {bytes:?} to select");
                };
                (Asked::SetSelection, Some(Offered::SetSelection), argument)
            }
            Action::ShowMenu => (Asked::ShowMenu, Some(Offered::ShowMenu), String::new()),
            Action::Expand => (Asked::Expand, Some(Offered::Expand), String::new()),
            Action::Collapse => (Asked::Collapse, Some(Offered::Collapse), String::new()),
            // Named actions, as a command is: the node's own name for them.
            Action::Play => (Asked::Run, None, named("dukui-image-play")),
            Action::Pause => (Asked::Run, None, named("dukui-image-pause")),
            Action::ShowTable => (Asked::Run, None, named("dukui-chart-show-table")),
            Action::Tick => {
                let ticked = is_checked(node);
                let label = if ticked { "dukui-untick-row" } else { "dukui-tick-row" };
                (Asked::Run, None, named(label))
            }
        };
        // The screen reader offers the focus and showing for every node,
        // and the rest only where the node says it takes them.
        if let Some(offered) = offered {
            assert!(
                node.actions.contains(&offered),
                "{what} does not take {offered:?}: the screen reader offers it only {:?}",
                node.actions
            );
        }
        self.send_asked(id, what, asked, &argument);
    }

    /// Sends what the screen reader asks of the node `id`, and shows what
    /// follows.
    fn send_asked(&mut self, id: u32, what: &str, asked: Asked, argument: &str) {
        let window = self.reader_window();
        let engine = self.engine_mut();
        assert!(
            engine.host.platform_mut().ask(window, id, asked, argument),
            "the screen reader could not ask {asked:?} of {what}"
        );
        self.show();
    }
}

/// The number that `node`, described as `what`, offers the action `name` by.
fn named_of(node: &Node, what: &str, name: &str) -> String {
    let name = as_read(name);
    let offered = node.commands.iter().find(|command| as_read(&command.name) == name);
    let Some(command) = offered else { panic!("{what} does not offer {name}") };
    command.id.clone()
}

/// The node of `tree` that has the keyboard's focus, unless the window
/// itself has it.
fn focus_of(tree: &Tree) -> Option<&Node> {
    let root = tree.root().map(|root| root.id);
    tree.focus().filter(|node| Some(node.id) != root)
}

/// The paths in `node`'s view, at `path`, of the elements named `key`.
fn named_paths(
    node: &ViewNode,
    key: &ElementKey,
    path: &mut Vec<usize>,
    found: &mut Vec<Vec<usize>>,
) {
    if node.name.as_ref() == Some(key) {
        found.push(path.clone());
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        named_paths(child, key, path, found);
        path.pop();
    }
}

/// The screen reader's node of `node`, or of the first widget inside it
/// that has one.
fn first_read(node: &Retained) -> Option<u32> {
    node.access_id.or_else(|| node.children.iter().find_map(first_read))
}

/// The four numbers the screen reader names a selection by, for `bytes`
/// of the text whose rows are `rows`: the row and the character of its
/// start, then of its end. The rows run on from one to the next, so a
/// byte past a row's end is in the next row.
fn selection(rows: &[String], bytes: std::ops::Range<usize>) -> Option<String> {
    let place = |byte: usize| {
        let mut before = 0;
        for (row, text) in rows.iter().enumerate() {
            let last = row + 1 == rows.len();
            if byte < before + text.len() || (last && byte == before + text.len()) {
                let within = text.get(..byte - before)?;
                return Some((row, within.chars().count()));
            }
            before += text.len();
        }
        None
    };
    let (row, at) = place(bytes.start)?;
    let (end_row, end) = place(bytes.end)?;
    Some(format!("{row} {at} {end_row} {end}"))
}

/// The names of the rows of `node` in `tree`, in order: its items, rows,
/// menu items and tree items, and those of what holds them, but not those inside a
/// row.
fn items_of(tree: &Tree, node: &Node) -> Vec<String> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    let mut walk: Vec<u32> = node.children.iter().rev().copied().collect();
    while let Some(id) = walk.pop() {
        let Some(node) = tree.node(id).filter(|_| seen.insert(id)) else { continue };
        if matches!(
            node.role,
            Reader::Item
                | Reader::Row
                | Reader::TreeItem
                | Reader::MenuItem
                | Reader::CheckMenuItem
                | Reader::RadioMenuItem
        ) {
            names.push(as_read(&node.name));
        } else {
            walk.extend(node.children.iter().rev());
        }
    }
    names
}

/// The text of `node` as it is drawn: its name, or the rows of its text
/// when it has no name.
fn raw_text_of(node: &Node) -> String {
    if node.name.is_empty() { node.lines.concat() } else { node.name.clone() }
}

/// The value of `node` as a person reads it: its value's words, or the
/// number of its range when it has no words for it.
fn value_of(node: &Node) -> String {
    match &node.range {
        Some(range) if node.value.is_empty() => {
            range.now.map_or_else(String::new, |now| now.to_string())
        }
        _ => as_read(&node.value),
    }
}

/// Whether a person can use `node` now.
fn is_enabled(node: &Node) -> bool {
    !node.is(State::Disabled)
}

/// Whether `node` is checked, on or pressed.
fn is_checked(node: &Node) -> bool {
    node.is(State::Checked) || node.is(State::Pressed)
}

/// Describes what moves an element, as [`Found::motion`] tells it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moving {
    /// Which of its properties moves.
    pub kind: MovingKind,
    /// Where the motion takes it: logical pixels for a place within its
    /// parent, a size and an offset, a fraction for an opacity and a scale,
    /// degrees clockwise for a rotation.
    pub target: f64,
}

/// Names a property of an element that `.animate(..)` and `.transition(..)`
/// move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MovingKind {
    /// Its place among its parent's content.
    Place,
    /// Its size, laid out at each frame.
    Size,
    /// Its opacity.
    Opacity,
    /// Its offset from its place.
    Offset,
    /// Its scale.
    Scale,
    /// Its rotation.
    Rotation,
}

/// Holds an element a test found, to read and act on as the screen reader
/// does.
/// Its own `find` and the rest search inside it.
pub struct Found<'a> {
    app: &'a mut TestApp,
    id: u32,
    /// How a failure names it.
    what: String,
}

impl fmt::Debug for Found<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Found").field("what", &self.what).field("node", &self.id).finish()
    }
}

impl<'a> Found<'a> {
    /// Its node in the screen reader's tree.
    fn node(&self) -> &Node {
        self.app
            .tree()
            .node(self.id)
            .unwrap_or_else(|| panic!("{} is gone from the window", self.what))
    }

    /// Its scope for a search inside it.
    fn scope(&self) -> (u32, String) {
        (self.id, format!("inside {}", self.what))
    }

    /// The test app it is in.
    pub(super) fn app(&mut self) -> &mut TestApp {
        self.app
    }

    /// Its node's number in the screen reader's tree.
    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    /// How a failure names it.
    pub(super) fn what(&self) -> &str {
        &self.what
    }

    /// The one element inside it of `role` whose whole name is `name`.
    ///
    /// # Panics
    ///
    /// When it holds none, or more than one.
    pub fn find(&mut self, role: Role, name: &str) -> Found<'_> {
        let (node, named) = self.scope();
        let scope = Scope { node, itself: false, named: &named };
        self.app.one(scope, Search { role, name: Match::Whole(name) })
    }

    /// The one element inside it of `role` whose name holds `text`.
    ///
    /// # Panics
    ///
    /// When it holds none, or more than one.
    pub fn find_containing(&mut self, role: Role, text: &str) -> Found<'_> {
        let (node, named) = self.scope();
        let scope = Scope { node, itself: false, named: &named };
        self.app.one(scope, Search { role, name: Match::Containing(text) })
    }

    /// Passes when it holds exactly one element of `role` named `name`.
    ///
    /// # Panics
    ///
    /// When it holds none, or more than one.
    pub fn expect(&mut self, role: Role, name: &str) {
        self.find(role, name);
    }

    /// Passes only when it holds no element of `role` named `name`.
    ///
    /// # Panics
    ///
    /// When it holds one or more.
    pub fn expect_none(&mut self, role: Role, name: &str) {
        let (node, named) = self.scope();
        let scope = Scope { node, itself: false, named: &named };
        self.app.none(scope, Search { role, name: Match::Whole(name) });
    }

    /// The names of its rows in order, as the screen reader reaches them:
    /// a list's items, a table's rows, or the items of a group, without
    /// those of a list inside a row.
    #[must_use]
    pub fn items(&self) -> Vec<String> {
        items_of(self.app.tree(), self.node())
    }

    /// The text the screen reader gets for it, as a person reads it: its
    /// name, or the rows of its text when it has no name.
    #[must_use]
    pub fn text(&self) -> String {
        as_read(&raw_text_of(self.node()))
    }

    /// Its text exactly as it is drawn, with Fluent's direction marks and
    /// the no-break spaces of formatting.
    #[must_use]
    pub fn raw_text(&self) -> String {
        raw_text_of(self.node())
    }

    /// Its value as the screen reader says it, as a person reads it: a
    /// field's text, or a slider's or a progress bar's value.
    #[must_use]
    pub fn value(&self) -> String {
        value_of(self.node())
    }

    /// Whether a person can use it now.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        is_enabled(self.node())
    }

    /// Whether it has the keyboard's focus.
    #[must_use]
    pub fn has_focus(&self) -> bool {
        focus_of(self.app.tree()).is_some_and(|node| node.id == self.id)
    }

    /// Whether it is checked, on or pressed: a check box, a switch, a
    /// radio button or a toggle button.
    #[must_use]
    pub fn is_checked(&self) -> bool {
        is_checked(self.node())
    }

    /// Whether it is partly checked, as a box that stands for several
    /// things of which some are ticked.
    #[must_use]
    pub fn is_partly_checked(&self) -> bool {
        self.node().is(State::Mixed)
    }

    /// What the screen reader says to describe it, after its name, as a
    /// person reads it.
    #[must_use]
    pub fn description(&self) -> String {
        as_read(&self.node().description)
    }

    /// Why it cannot be used, as the reader says it after its state: the
    /// reason a grayed item or button gives.
    #[must_use]
    pub fn reason(&self) -> String {
        as_read(&self.node().reason)
    }

    /// Whether it is selected, as a list's row is.
    #[must_use]
    pub fn is_selected(&self) -> bool {
        self.node().is(State::Selected)
    }

    /// Whether the reader says that something is being done to it, as to
    /// an item that is being deleted.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.node().is(State::Busy)
    }

    /// Whether what it holds shows, as an unfolded section's header.
    #[must_use]
    pub fn is_expanded(&self) -> bool {
        self.node().is(State::Expanded)
    }

    /// Where it is in the window, as the screen reader gets it: its left,
    /// top, width and height.
    #[must_use]
    pub fn place(&self) -> Option<[i32; 4]> {
        self.node().at
    }

    /// What moves it now, on the animation clock: the first of its
    /// motions that has not arrived, in the order of [`MovingKind`]'s
    /// variants (its place, then its size, opacity, offset, scale and
    /// rotation), with where that motion goes; none when it is still. A
    /// place's or an offset's target is the across one while that moves,
    /// else the down one; a size's the width while that moves, else the
    /// height. A test reads it after input, which leaves motions running,
    /// and sees none after [`TestApp::settle`].
    #[must_use]
    pub fn motion(&self) -> Option<Moving> {
        let tree = self.app.engine().host.shown().tree();
        let path = tree.path_of(accesskit::NodeId(u64::from(self.id)))?;
        let motion = tree.node(&path)?.motion.as_deref()?;
        let now = tree.motion().now;
        Channel::ALL.into_iter().find_map(|channel| {
            let moving = motion.running(channel, now)?;
            let kind = match channel {
                Channel::X | Channel::Y => MovingKind::Place,
                Channel::Width | Channel::Height => MovingKind::Size,
                Channel::Opacity => MovingKind::Opacity,
                Channel::OffsetX | Channel::OffsetY => MovingKind::Offset,
                Channel::Scale => MovingKind::Scale,
                Channel::Rotation => MovingKind::Rotation,
            };
            Some(Moving { kind, target: moving.target() })
        })
    }

    /// Its place among a list's rows, from 1, and how many there are, as
    /// the screen reader says them: "3 of 41". A tree's items count their
    /// parent's children.
    pub fn position(&mut self) -> Option<(usize, usize)> {
        self.written(crate::access::Node::position)
    }

    /// Its level in a tree, from 1 for the roots, as the screen reader says
    /// it.
    pub(crate) fn level(&mut self) -> Option<usize> {
        self.written(crate::access::Node::level)
    }

    /// What `read` makes of the node the element's widget wrote, before it
    /// went to the screen reader's tree.
    fn written<R>(&mut self, read: impl FnOnce(&crate::access::Node) -> Option<R>) -> Option<R> {
        fn find(
            nodes: &[crate::window_tree::access::AccessNode],
            id: u32,
        ) -> Option<&crate::access::Node> {
            nodes.iter().find_map(|node| {
                if node.id == id { Some(&*node.node) } else { find(&node.children, id) }
            })
        }
        let id = self.id;
        let nodes = self.app.engine_mut().host.shown_mut().tree_mut().access_nodes();
        find(&nodes, id).and_then(read)
    }

    /// Asks `action` of it as the screen reader sends it, and runs what
    /// follows.
    ///
    /// # Panics
    ///
    /// When it does not take the action, as the screen reader would not
    /// offer it.
    pub fn perform(&mut self, action: Action) {
        let what = self.what.clone();
        self.app.ask(self.id, &what, action);
    }

    /// Runs what it offers as `name` among its own actions, as the screen
    /// reader's list of them does: the press of a button in a list's row, or
    /// a command.
    ///
    /// # Panics
    ///
    /// When it offers nothing of that name.
    pub fn perform_named(&mut self, name: &str) {
        let (id, what) = (self.id, self.what.clone());
        let node = self.app.tree().node(id);
        let number = node.map(|node| named_of(node, &what, name));
        let Some(number) = number else { panic!("{what} is gone from the window") };
        self.app.send_asked(id, &what, Asked::Run, &number);
    }
}

#[cfg(test)]
mod tests {
    use reading::tree::{Range, Update};

    use super::*;
    use crate::inspector::read::role_name;
    use crate::{
        Attributes, Commands, Component, Cx, Element, IntoElement, Text, button, col, text,
    };

    /// A reader's tree of `nodes`, the first its root and its focus.
    fn tree_of(nodes: Vec<Node>) -> Tree {
        let mut tree = Tree::default();
        let root = nodes.first().map(|node| node.id);
        tree.apply(Update { root, focus: root, nodes, ..Update::default() });
        tree
    }

    fn node(id: u32, role: Reader, name: &str, children: &[u32]) -> Node {
        Node { id, role, name: name.to_owned(), children: children.to_vec(), ..Node::default() }
    }

    /// A window with a group "Today" of two items and a button, and an
    /// item "Rent" outside the group.
    fn window() -> Tree {
        tree_of(vec![
            node(1, Reader::Window, "Tasks", &[2, 5, 6]),
            node(2, Reader::Group, "Today", &[3, 4]),
            node(3, Reader::Item, "Pay \u{2068}rent\u{2069}", &[]),
            node(4, Reader::Button, "Add", &[]),
            node(5, Reader::Item, "Rent", &[]),
            node(6, Reader::Button, "Add\u{a0}more", &[]),
        ])
    }

    fn whole(role: Role, name: &str) -> Search<'_> {
        Search { role, name: Match::Whole(name) }
    }

    const WINDOW: Scope<'static> = Scope { node: 1, itself: true, named: "in the window" };

    #[test]
    fn every_role_reads_as_a_role_of_its_own() {
        let distinct: HashSet<String> = ROLES.iter().map(|(_, read)| format!("{read:?}")).collect();
        assert_eq!(distinct.len(), ROLES.len());
        assert_eq!(reader_role(Role::CheckBox), Reader::Check);
        assert_eq!(reader_role(Role::ListItem), Reader::Item);
        assert_eq!(role_name(Reader::Item), "Role::ListItem");
        assert_eq!(role_name(Reader::Terminal), "a node read as Terminal");
    }

    /// What was pressed, by its row.
    #[derive(Clone, Debug, PartialEq)]
    struct Remove(usize);

    impl Commands for Remove {
        fn id(&self) -> &'static str {
            "found.remove"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }

        fn message(&self) -> Option<Text> {
            Some(Text::verbatim("Remove"))
        }
    }

    /// Three rows, each with a button that has the same name.
    struct Rows(Option<usize>);

    impl Component for Rows {
        type Command = Remove;

        fn view(&self) -> Element<Remove> {
            let removed = self.0.map(|row| text(Text::from(format!("Row {row} went"))));
            col![removed, col((0..3).map(|row| button(Remove(row)).key(row)))].into_element()
        }

        fn run(&mut self, Remove(row): Remove, _cx: &mut Cx<Rows>) {
            self.0 = Some(row);
        }
    }

    #[test]
    fn one_of_several_with_a_name_is_found_by_its_place() {
        let mut app = TestApp::showing(Rows(None));
        app.find_nth(Role::Button, "Remove", 1).perform(Action::Default);
        app.expect(Role::Label, "Row 1 went");
    }

    #[test]
    #[should_panic(expected = "3 of")]
    fn one_past_the_last_with_a_name_is_not_found() {
        TestApp::showing(Rows(None)).find_nth(Role::Button, "Remove", 3);
    }

    #[test]
    fn text_is_compared_as_a_person_reads_it() {
        assert_eq!(as_read("Pin \u{2068}Plans\u{2069}"), "Pin Plans");
        assert_eq!(as_read("9:58\u{202f}PM\u{a0}today"), "9:58 PM today");
        assert!(Match::Whole("Pay rent").takes("Pay \u{2068}rent\u{2069}"));
        assert!(!Match::Whole("Pay").takes("Pay rent"));
        assert!(Match::Containing("ay r").takes("Pay \u{2068}rent\u{2069}"));
    }

    #[test]
    fn a_search_finds_by_role_and_whole_name_in_its_scope() {
        let tree = window();
        assert_eq!(search_in(&tree, WINDOW, whole(Role::ListItem, "Rent")), [5]);
        assert_eq!(search_in(&tree, WINDOW, whole(Role::ListItem, "Pay rent")), [3]);
        assert_eq!(search_in(&tree, WINDOW, whole(Role::Button, "Add more")), [6]);
        assert!(search_in(&tree, WINDOW, whole(Role::Button, "Rent")).is_empty());
        let containing = Search { role: Role::ListItem, name: Match::Containing("ent") };
        assert_eq!(search_in(&tree, WINDOW, containing), [3, 5]);
        let today = Scope { node: 2, itself: false, named: "inside the group" };
        assert!(search_in(&tree, today, whole(Role::ListItem, "Rent")).is_empty());
        assert_eq!(search_in(&tree, today, whole(Role::Button, "Add")), [4]);
        assert!(search_in(&tree, today, whole(Role::Group, "Today")).is_empty());
        assert_eq!(search_in(&tree, WINDOW, whole(Role::Window, "Tasks")), [1]);
    }

    #[test]
    fn the_focus_is_a_node_inside_the_window() {
        assert_eq!(focus_of(&window()), None, "the window itself has it");
        let mut tree = window();
        tree.apply(Update { focus: Some(4), ..Update::default() });
        assert_eq!(focus_of(&tree).map(|node| node.name.as_str()), Some("Add"));
    }

    #[test]
    fn a_failed_search_prints_the_tree_it_searched() {
        let printed = outline(&window(), 2);
        assert_eq!(
            printed,
            "\n  Role::Group \"Today\"\n    Role::ListItem \"Pay rent\"\n    Role::Button \"Add\""
        );
    }

    #[test]
    fn a_long_tree_is_printed_in_part() {
        let mut nodes = vec![node(1, Reader::Window, "Rows", &(2..=101).collect::<Vec<_>>())];
        nodes.extend((2..=101).map(|id| node(id, Reader::Item, "Row", &[])));
        let printed = outline(&tree_of(nodes), 1);
        assert_eq!(printed.lines().count(), 1 + OUTLINE_MOST + 1);
        assert!(printed.ends_with("and 41 more"), "{printed}");
    }

    #[test]
    fn a_node_is_described_by_role_name_value_and_state() {
        let mut slider = node(7, Reader::Slider, "Volume", &[]);
        slider.value = "40\u{a0}%".to_owned();
        slider.states = vec![State::Disabled];
        assert!(!is_enabled(&slider));
        assert_eq!(described(&slider), "Role::Slider \"Volume\", value \"40 %\", disabled");
    }

    #[test]
    fn items_are_the_rows_in_order_without_those_of_a_row() {
        let tree = tree_of(vec![
            node(1, Reader::List, "Notes", &[2, 3, 5]),
            node(2, Reader::Item, "Groceries", &[]),
            node(3, Reader::Group, "Pinned", &[4]),
            node(4, Reader::Item, "Plans", &[6]),
            node(5, Reader::Item, "Recipes", &[]),
            node(6, Reader::Item, "Inside plans", &[]),
        ]);
        let list = tree.node(1).expect("the list");
        assert_eq!(items_of(&tree, list), ["Groceries", "Plans", "Recipes"]);
    }

    #[test]
    fn reads_follow_the_screen_readers_node() {
        let mut label = node(1, Reader::Label, "", &[]);
        label.lines = vec!["Two ".to_owned(), "rows".to_owned()];
        assert_eq!(raw_text_of(&label), "Two rows");
        let named = node(2, Reader::Heading, "Count: \u{2068}1\u{2069}", &[]);
        assert_eq!(raw_text_of(&named), "Count: \u{2068}1\u{2069}");
        let mut bar = node(3, Reader::Progress, "Copying", &[]);
        bar.range = Some(Range { min: 0.0, max: 1.0, step: None, now: Some(0.5) });
        assert_eq!(value_of(&bar), "0.5");
        bar.value = "50\u{a0}%".to_owned();
        assert_eq!(value_of(&bar), "50 %");
        let mut check = node(4, Reader::Check, "Done", &[]);
        assert!(is_enabled(&check));
        assert!(!is_checked(&check));
        check.states = vec![State::Checked];
        assert!(is_checked(&check));
        let mut toggle = node(5, Reader::ToggleButton, "Bold", &[]);
        toggle.states = vec![State::Pressed];
        assert!(is_checked(&toggle));
    }

    #[test]
    fn a_selection_is_named_by_row_and_character() {
        let rows = ["Héllo ".to_owned(), "wörld".to_owned()];
        assert_eq!(selection(&rows, 0..3).as_deref(), Some("0 0 0 2"));
        // "é" and "ö" are two bytes each, and the second row starts at
        // byte 7.
        assert_eq!(selection(&rows, 3..10).as_deref(), Some("0 2 1 2"));
        assert_eq!(selection(&rows, 7..13).as_deref(), Some("1 0 1 5"));
        assert_eq!(selection(&rows, 2..3), None);
        assert_eq!(selection(&rows, 0..14), None);
    }
}
