// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One tree for the reader of the developer's system, out of the trees of
//! the app's windows.
//!
//! The system knows one window. The root of its tree holds a node for each
//! window of the app's that shows, which places the window's own tree in the
//! picture. A reader's copy refuses a tree that comes out of turn, by ending
//! the program: a window's tree comes after the node that holds it, whole
//! the first time, and the focus is only in a window whose tree is there. So
//! the trees are kept here, and what the reader is told is worked out from
//! what it was told before.

use std::collections::{BTreeMap, HashMap, HashSet};

use accesskit::{
    ActionData, ActionRequest, Affine, Node, NodeId, Rect, Role, TreeId, TreeInfo, TreeUpdate,
    Uuid, Vec2,
};
use dukui_platform::{Area, WindowId};

use crate::desk::Placed;

/// The root's node. The node of a window has the window's number, which
/// begins at 1.
const ROOT: NodeId = NodeId(0);

/// How many windows that do not show have their trees kept: a tree comes
/// before its window shows, and a minimized one comes back. Those of menus
/// that closed go, the ones that showed longest ago first.
const HIDDEN_MOST: usize = 64;

/// How many nodes of a window are kept at least before those that left its
/// tree are looked for: a page of controls and its text.
const NODES_LEAST: usize = 4096;

/// How long a value is at most that a reader sets, in bytes: as long as one
/// that Dukovo's own sets.
const VALUE_MOST: usize = 1024;

/// The name a window's tree has in the joined one.
pub(super) fn tree_of(window: WindowId) -> TreeId {
    TreeId(Uuid::from_u128(window.0.into()))
}

/// The window whose tree is `tree`: none for the root's.
fn window_of(tree: TreeId) -> Option<WindowId> {
    let number = u32::try_from(tree.0.as_u128()).ok()?;
    (number != 0).then_some(WindowId(number))
}

/// What a reader asks for, and of which window. Nothing can be asked of the
/// root, which is the system's own window.
pub(super) fn ask_of(request: ActionRequest) -> Option<(WindowId, ActionRequest)> {
    let window = window_of(request.target_tree)?;
    let fits = !matches!(&request.data, Some(ActionData::Value(value)) if value.len() > VALUE_MOST);
    fits.then_some((window, ActionRequest { target_tree: TreeId::ROOT, ..request }))
}

/// The tree of a window, as the app has it.
#[derive(Debug)]
struct Kept {
    nodes: HashMap<NodeId, Node>,
    info: TreeInfo,
    focus: NodeId,
    /// The reader has all of it but `next`.
    told: bool,
    next: Vec<TreeUpdate>,
    /// The turn it last showed at, or came.
    shown: u64,
    /// How many nodes it has once those that left are looked for.
    full: usize,
}

impl Kept {
    fn new(nodes: Vec<(NodeId, Node)>, info: TreeInfo, focus: NodeId, shown: u64) -> Kept {
        let nodes: HashMap<NodeId, Node> = nodes.into_iter().collect();
        let full = NODES_LEAST.max(2 * nodes.len());
        Kept { nodes, info, focus, told: false, next: Vec::new(), shown, full }
    }

    /// Takes in what is new. An update names no node that left the tree.
    fn take(&mut self, update: &TreeUpdate) {
        self.nodes.extend(update.nodes.iter().cloned());
        self.focus = update.focus;
        if self.nodes.len() > self.full {
            self.prune();
            self.full = NODES_LEAST.max(2 * self.nodes.len());
        }
    }

    /// Forgets the nodes that the root no longer reaches.
    fn prune(&mut self) {
        let mut reached = HashSet::from([self.info.root]);
        let mut ahead = vec![self.info.root];
        while let Some(node) = ahead.pop().and_then(|id| self.nodes.get(&id)) {
            ahead.extend(node.children().iter().copied().filter(|child| reached.insert(*child)));
        }
        self.nodes.retain(|id, _| reached.contains(id));
    }

    /// All of it.
    fn whole(&mut self, window: WindowId) -> TreeUpdate {
        self.prune();
        TreeUpdate {
            nodes: self.nodes.iter().map(|(id, node)| (*id, node.clone())).collect(),
            tree: Some(self.info.clone()),
            tree_id: tree_of(window),
            focus: self.focus,
        }
    }
}

/// The root and the nodes of the windows that show.
#[derive(Clone, Debug, Default, PartialEq)]
struct Root {
    title: String,
    size: (u32, u32),
    zoom: f64,
    windows: Vec<(WindowId, Area)>,
    /// The window whose own focus counts.
    focus: Option<WindowId>,
}

impl Root {
    /// The update that makes the reader's root this one.
    fn update(&self) -> TreeUpdate {
        let node_of = |window: WindowId| NodeId(window.0.into());
        let mut root = Node::new(Role::Window);
        root.set_label(self.title.as_str());
        root.set_bounds(Rect::new(0.0, 0.0, self.size.0.into(), self.size.1.into()));
        root.set_children(
            self.windows.iter().map(|(window, _)| node_of(*window)).collect::<Vec<_>>(),
        );
        let mut nodes = vec![(ROOT, root)];
        for (window, area) in &self.windows {
            // The app counts in points from its window's corner.
            let corner = Vec2::new(area.x.into(), area.y.into());
            let mut node = Node::new(Role::GenericContainer);
            node.set_transform(Affine::translate(corner) * Affine::scale(self.zoom));
            let side = |pixels: u32| f64::from(pixels) / self.zoom;
            node.set_bounds(Rect::new(0.0, 0.0, side(area.width), side(area.height)));
            node.set_tree_id(tree_of(*window));
            nodes.push((node_of(*window), node));
        }
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: self.focus.map_or(ROOT, node_of),
        }
    }
}

/// The trees of the app's windows, joined.
#[derive(Debug, Default)]
pub(super) struct Joint {
    kept: BTreeMap<WindowId, Kept>,
    placed: Vec<Placed>,
    title: String,
    size: (u32, u32),
    zoom: f64,
    /// The root the reader has.
    told: Option<Root>,
    /// How often other windows came to show.
    turn: u64,
}

impl Joint {
    /// The window has this title.
    pub fn set_title(&mut self, title: &str) {
        title.clone_into(&mut self.title);
    }

    /// The picture is this large, at `zoom` pixels to a point.
    pub fn set_picture(&mut self, size: (u32, u32), zoom: f64) {
        (self.size, self.zoom) = (size, zoom);
    }

    /// These windows show, the front one last.
    pub fn place(&mut self, placed: Vec<Placed>) {
        self.turn += 1;
        self.placed = placed;
        for placed in &self.placed {
            if let Some(kept) = self.kept.get_mut(&placed.window) {
                kept.shown = self.turn;
            }
        }
        // The app's first window can be minimized for as long as the person
        // likes, and is no menu.
        let menus = self.kept.iter().skip(1);
        let mut hidden: Vec<(u64, WindowId)> = menus
            .filter(|(_, kept)| kept.shown != self.turn)
            .map(|(window, kept)| (kept.shown, *window))
            .collect();
        hidden.sort_unstable();
        for (_, window) in hidden.iter().rev().skip(HIDDEN_MOST) {
            self.kept.remove(window);
        }
    }

    /// The app says this of the window's tree. What comes before the first
    /// whole tree is of one that was never told, and is dropped.
    pub fn hear(&mut self, window: WindowId, mut update: TreeUpdate) {
        if let Some(info) = update.tree.take() {
            self.kept.insert(window, Kept::new(update.nodes, info, update.focus, self.turn));
        } else if let Some(kept) = self.kept.get_mut(&window) {
            kept.take(&update);
            if kept.told {
                kept.next.push(TreeUpdate { tree_id: tree_of(window), ..update });
            }
        }
    }

    /// The reader has nothing of what it was told: it is another, or none
    /// is there.
    pub fn untold(&mut self) {
        self.told = None;
        for kept in self.kept.values_mut() {
            (kept.told, kept.next) = (false, Vec::new());
        }
    }

    /// Nothing is read: the trees are asked for again when something is.
    pub fn forget(&mut self) {
        self.told = None;
        self.kept.clear();
    }

    /// Tells the reader what is new through `give`, which asks for an update
    /// only while there is a reader. Where that is not the `same` one as
    /// before, it has nothing yet, and gets the root alone.
    pub fn tell(
        &mut self,
        same: impl Fn() -> bool,
        mut give: impl FnMut(&mut dyn FnMut() -> TreeUpdate),
    ) {
        let mut another = false;
        for update in self.updates() {
            let mut update = Some(update);
            give(&mut || {
                another |= !same();
                update.take().filter(|_| !another).unwrap_or_else(|| self.alone())
            });
        }
        if another {
            self.untold();
        }
    }

    /// The tree without any window, which a reader that has nothing takes
    /// at any time.
    fn alone(&self) -> TreeUpdate {
        Root { title: self.title.clone(), size: self.size, ..Root::default() }.update()
    }

    /// What the reader is to be told now, in this order.
    pub fn updates(&mut self) -> Vec<TreeUpdate> {
        let shows: Vec<&Placed> =
            self.placed.iter().filter(|placed| self.kept.contains_key(&placed.window)).collect();
        let root = Root {
            title: self.title.clone(),
            size: self.size,
            zoom: self.zoom,
            windows: shows.iter().map(|placed| (placed.window, placed.area)).collect(),
            focus: shows.iter().find(|placed| placed.keyboard).map(|placed| placed.window),
        };
        for (window, kept) in &mut self.kept {
            // The reader forgets a window that shows no longer.
            if !root.windows.iter().any(|(shown, _)| shown == window) {
                (kept.told, kept.next) = (false, Vec::new());
            }
        }
        let mut updates = Vec::new();
        let there = root.focus.filter(|window| self.kept[window].told);
        self.tell_root(Root { focus: there, ..root.clone() }, &mut updates);
        for (window, _) in &root.windows {
            let Some(kept) = self.kept.get_mut(window) else { continue };
            if std::mem::replace(&mut kept.told, true) {
                updates.append(&mut kept.next);
            } else {
                updates.push(kept.whole(*window));
            }
        }
        self.tell_root(root, &mut updates);
        updates
    }

    fn tell_root(&mut self, root: Root, updates: &mut Vec<TreeUpdate>) {
        if self.told.as_ref() != Some(&root) {
            updates.push(root.update());
            self.told = Some(root);
        }
    }
}

#[cfg(test)]
mod tests;
