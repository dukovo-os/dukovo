// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Matching a view's elements to the last view's, so the state widgets keep
//! (hover, focus, a cursor, a scroll position) stays where the person left
//! it (section 8.7 of the design).
//!
//! Each new node takes the place of the last view's node with its key, or,
//! unkeyed, the one at the same place among the siblings of its kind. A
//! matched node keeps its widget's state; a value control whose target
//! changed starts fresh, as does every node that matched none.
//!
//! A parent whose kind keeps children (`ElementKind::keeps`, a page
//! stack) holds a child that leaves the view, keyed by one of its kept
//! keys, in its stash, out of every walk of the tree, and gives it back to
//! a later child with that key. In a deferred node's subtree (`deferred`),
//! siblings match by their `.id` before their place, and never one with
//! another `.id`; a node left unmatched among its siblings that has an
//! `.id` or a key, or holds one that does, goes to a pool, from which a
//! new node with the same `.id` or key anywhere in that subtree takes it,
//! as when a layout of one pane becomes one of two. What no node takes
//! leaves from the parent it was in.

use std::any::TypeId;
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::rc::Rc;

use dukui_render::geometry::{self, Rect};

use crate::deferred::is_deferred;
use crate::element::{Act, Kind, MadeAt, Node};
use crate::ids::InstanceId;
use crate::key::ElementKey;
use crate::log;
use crate::modifiers::Modifiers;
use crate::widget::{AnyWidget, Dirty};
use crate::window_tree::drawings::Drawing;
use crate::window_tree::live::Live;
use crate::window_tree::motion::NodeMotion;
use crate::window_tree::pass::Laid;

/// A widget as the last view left it, with where the last layout put it.
pub(crate) struct Retained {
    /// A number no other node of the app's windows has had, which the
    /// node keeps while later views match it: what the focus follows.
    pub(crate) serial: u64,
    identity: Identity,
    key: Option<ElementKey>,
    /// The `.id` of the element it last showed.
    id: Option<ElementKey>,
    target: Option<u64>,
    /// Its kind's name, for a debug build's messages.
    pub(crate) name: &'static str,
    /// The widget, which the window tree builds on the node's first show.
    pub(crate) state: Option<Box<dyn AnyWidget>>,
    pub(crate) children: Vec<Retained>,
    /// The children its kind keeps while they are out of the view, each
    /// by its key: never laid out, painted, hit, focused or described.
    pub(crate) stash: Vec<Stashed>,
    /// The modifiers of the element it last showed.
    pub(crate) modifiers: Rc<Modifiers>,
    /// Where the app's code made that element.
    pub(crate) made: MadeAt,
    /// The commands the element it last showed offers, which the screen
    /// reader runs by name.
    pub(crate) offers: Vec<Act>,
    /// The command its widget sends when it is pressed (a button's, a
    /// toggle's change), which a group read as one offers in its place.
    pub(crate) sends: Option<Act>,
    /// The number of its accessibility node, which it keeps while it
    /// lives, once it has one.
    pub(crate) access_id: Option<u32>,
    /// The numbers of the nodes its widget wrote for its parts, by each
    /// part's key and in the keys' order, which a part keeps while the
    /// widget writes it.
    pub(crate) part_ids: Vec<(u64, u32)>,
    /// Where it is in the window, in logical pixels on device pixels, as
    /// the layout placed it, before its transform.
    pub(crate) place: Rect,
    /// Where its widget lays out and draws: inside its padding, and before
    /// its quarter turns.
    pub(crate) content: Rect,
    /// Its move, scale and turn, in the window's space, if it has any.
    pub(crate) transform: Option<geometry::Transform>,
    /// Its quarter turns about its center, if it has any.
    pub(crate) turn: Option<geometry::Transform>,
    /// What must be done again for it or below it.
    pub(crate) dirty: Dirty,
    /// Whether the view that is coming moved a child of it or brought it
    /// back. It is in `dirty` too, with what was due before, but the nodes
    /// above know of this only once the widgets were updated.
    pub(crate) rearranged: bool,
    pub(crate) laid: Laid,
    /// What it last showed and the motions that run on it, while it has
    /// `.animate(..)` or `.transition(..)`.
    pub(crate) motion: Option<Box<NodeMotion>>,
    /// What its last paint drew, where it was one that keeps it.
    pub(crate) drawing: Drawing,
    /// Whether this paint drew its shadow before it, under what stands
    /// beside it.
    pub(crate) has_cast: Cell<bool>,
    /// What the reader was told of its words, while it is `.live(..)`.
    pub(crate) live: Option<Box<Live>>,
}

impl Retained {
    fn new(node: &Node) -> Retained {
        Retained {
            serial: next_serial(),
            identity: identity(node),
            key: node.key.clone(),
            id: node.name.clone(),
            target: target(node),
            name: node.kind.name(),
            state: None,
            children: Vec::new(),
            stash: Vec::new(),
            modifiers: Modifiers::none(),
            made: node.made,
            live: None,
            offers: Vec::new(),
            sends: None,
            access_id: None,
            part_ids: Vec::new(),
            place: Rect::default(),
            content: Rect::default(),
            transform: None,
            turn: None,
            dirty: Dirty::ALL,
            rearranged: false,
            laid: Laid::default(),
            motion: None,
            drawing: Drawing::default(),
            has_cast: Cell::new(false),
        }
    }

    /// The key of the element it last showed.
    pub(crate) fn key(&self) -> Option<&ElementKey> {
        self.key.as_ref()
    }

    /// The `.id` of the element it last showed.
    pub(crate) fn id(&self) -> Option<&ElementKey> {
        self.id.as_ref()
    }
}

impl fmt::Debug for Retained {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct(self.name)
            .field("key", &self.key)
            .field("place", &self.place)
            .field("children", &self.children)
            .finish_non_exhaustive()
    }
}

/// A kept child among all a window's: its parent's serial and its key, as
/// two stacks of one page type have children of the same keys.
pub(crate) type StashKey = (u64, ElementKey);

/// A child kept out of the view by its parent, with its key.
pub(crate) struct Stashed {
    pub(crate) key: ElementKey,
    pub(crate) node: Retained,
}

/// A node the last view had and the new one does not, which leaves with
/// its `.transition(..)`: the serial of the parent it was in, and the node.
pub(crate) struct Left {
    pub(crate) parent: u64,
    pub(crate) node: Retained,
}

/// What a reconcile did with the children parents keep, which the window
/// tree follows for the focus.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    /// Each child stashed, by its parent's serial and its key, with the
    /// serial of the widget in it that had the focus when it left, if one
    /// had.
    pub(crate) stashed: Vec<(StashKey, Option<u64>)>,
    /// The stashed children dropped, as their key left their parent's list
    /// or their parent left the view.
    pub(crate) dropped: Vec<StashKey>,
}

thread_local! {
    static NEXT_SERIAL: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

/// A new node's serial.
fn next_serial() -> u64 {
    NEXT_SERIAL.with(|next| next.replace(next.get() + 1))
}

/// The serial the next new node takes: every node made after this has
/// this serial or a higher one.
pub(crate) fn coming_serial() -> u64 {
    NEXT_SERIAL.with(std::cell::Cell::get)
}

/// What a node must be to take an old node's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Identity {
    Empty,
    Widget(TypeId),
    Part(InstanceId),
}

impl Retained {
    /// Whether it stands for nothing: `Element::empty()`, or the `None` of
    /// an optional element, that says no size or padding of its own.
    pub(crate) fn is_nothing(&self) -> bool {
        self.identity == Identity::Empty && self.modifiers == Modifiers::none()
    }
}

fn identity(node: &Node) -> Identity {
    match &node.kind {
        Kind::Empty => Identity::Empty,
        Kind::Widget(widget) => Identity::Widget((**widget).type_id()),
        Kind::Part(part) => Identity::Part(part.id),
    }
}

fn target(node: &Node) -> Option<u64> {
    match &node.kind {
        Kind::Widget(widget) => widget.target(),
        Kind::Empty | Kind::Part(_) => None,
    }
}

/// The widgets of the view whose root is `root`, matched to `last`, the
/// last view's. `owner` names the component in a debug build's warnings.
pub(crate) fn reconcile(last: Option<Retained>, root: &Rc<Node>, owner: &str) -> Retained {
    reconcile_keeping(last, root, owner, None, &mut Vec::new()).0
}

/// [`reconcile`], with what it did with the children parents keep:
/// `focused` is the serial of the widget with the focus, which a child
/// that leaves into its parent's stash may hold. The last view's nodes
/// that match none and have a `.transition(..)` go to `left`, so they can
/// leave with it.
pub(crate) fn reconcile_keeping(
    last: Option<Retained>,
    root: &Rc<Node>,
    owner: &str,
    focused: Option<u64>,
    left: &mut Vec<Left>,
) -> (Retained, Kept) {
    let last = last.filter(|last| last.identity == identity(root) && last.key == root.key);
    let made_from = coming_serial();
    let mut matching = Matching {
        owner,
        focused,
        kept: Kept::default(),
        pool: None,
        movers: Vec::new(),
        left,
        ended: Vec::new(),
        #[cfg(feature = "measure")]
        compared: 0,
    };
    // The root has no parent to leave from: a root of another target is
    // dropped.
    let mut retained = one(last, root, 0, &mut matching);
    if !matching.movers.is_empty() {
        take_movers(&mut retained, root, made_from, &mut matching);
        for left in std::mem::take(&mut matching.movers) {
            matching.let_leave(left.parent, left.node);
        }
    }
    measure!(crate::measure::compared(matching.compared));
    if !matching.ended.is_empty() {
        warn_of_begun_anew(&retained, made_from, &matching);
    }
    (retained, matching.kept)
}

/// Warns of each game loop in `node`'s subtree that is made new in this
/// reconcile (its serial `made_from` or after) while one of its kind and key
/// ended: its element is at another place of the view, which most apps did
/// not mean, and with the loop the person's game began anew.
fn warn_of_begun_anew(node: &Retained, made_from: u64, matching: &Matching<'_>) {
    let is_like = |(identity, key): &(Identity, Option<ElementKey>)| {
        *identity == node.identity && *key == node.key
    };
    if node.serial >= made_from && matching.ended.iter().any(is_like) {
        let made = node.made.place().map_or_default(|made| format!(", made at {made},"));
        log::debug(format_args!(
            "{}: the {}{made} began anew, and its loop with it, as it is in another place of the \
             view than before; keep what is around it the same (`.overlay(..)` takes an `Option`), \
             or give each game a `.key(..)` of its own where it is to begin anew",
            matching.owner, node.name
        ));
    }
    node.children.iter().for_each(|child| warn_of_begun_anew(child, made_from, matching));
}

/// Warns, in a debug build, of each element of the window's view `root`
/// that has the `.transition_id(..)` of one before it: one that goes to
/// another place may then glide from where the other was.
pub(crate) fn warn_of_shared_transition_ids(root: &Node) {
    fn walk<'a>(node: &'a Node, seen: &mut HashMap<&'a ElementKey, &'a Node>) {
        if let Some(id) = &node.modifiers.transition_id
            && let Some(first) = seen.insert(id, node)
        {
            let made =
                |node: &Node| node.made.place().map_or_default(|made| format!(" made at {made}"));
            log::debug(format_args!(
                "the {}{} and the {}{} have the same `.transition_id({id:?})`, which names one \
                 element in the whole window; give each its own",
                first.kind.name(),
                made(first),
                node.kind.name(),
                made(node),
            ));
        }
        node.children.iter().for_each(|child| walk(child, seen));
    }
    if cfg!(debug_assertions) {
        walk(root, &mut HashMap::new());
    }
}

/// Where in `view` the element is that takes the place of the widget at
/// `path` of `last`, the last view, as [`reconcile`] matches the two; none
/// where a node at or above it has none there. A deferred node's child
/// that would come from the pool has none.
pub(crate) fn path_in(last: &Retained, view: &Node, path: &[usize]) -> Option<Vec<usize>> {
    let (mut old, mut new) = (last, view);
    let mut by_id = is_deferred(new);
    let mut found = Vec::with_capacity(path.len());
    for &index in path {
        let child = old.children.get(index)?;
        let id = child.id.as_ref().filter(|_| by_id);
        let alike = |other: &Retained| {
            other.identity == child.identity
                && other.key == child.key
                && (child.key.is_some() || other.id.as_ref().filter(|_| by_id) == id)
        };
        let takes = |node: &Node| {
            identity(node) == child.identity
                && node.key == child.key
                && (child.key.is_some() || node.name.as_ref().filter(|_| by_id) == id)
        };
        // Those with a key or an `.id` are matched first to first; the
        // rest by their place among their kind.
        let nth = match (&child.key, id) {
            (None, None) => old.children[..index].iter().filter(|other| alike(other)).count(),
            _ => 0,
        };
        let (at, node) =
            new.children.iter().enumerate().filter(|(_, node)| takes(node)).nth(nth)?;
        if target(node) != child.target {
            return None;
        }
        found.push(at);
        (old, new) = (child, node);
        by_id |= is_deferred(new);
    }
    Some(found)
}

/// What one reconcile carries down the tree.
struct Matching<'a> {
    owner: &'a str,
    focused: Option<u64>,
    kept: Kept,
    /// Inside a deferred node's subtree: what its nodes' siblings left,
    /// for a node elsewhere in it with the same `.id` or key.
    pool: Option<Vec<Left>>,
    /// The nodes that left with a `.transition_id(..)` on them or in them,
    /// for a node elsewhere in the window with the same one.
    movers: Vec<Left>,
    /// The nodes that leave with their transition.
    left: &'a mut Vec<Left>,
    /// The game loops that ended, for a debug build's warning.
    ended: Vec<(Identity, Option<ElementKey>)>,
    /// The elements compared with the last view's.
    #[cfg(feature = "measure")]
    compared: u64,
}

/// What a node is found by in a deferred node's pool: its `.id`, else its
/// key.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tag {
    Id(ElementKey),
    Key(ElementKey),
}

fn tag(id: Option<&ElementKey>, key: Option<&ElementKey>) -> Option<Tag> {
    id.map(|id| Tag::Id(id.clone())).or_else(|| key.map(|key| Tag::Key(key.clone())))
}

impl Matching<'_> {
    /// A node the view left from the parent numbered `parent`: into the
    /// pool inside a deferred node's subtree when another node may take it
    /// there, else gone, leaving with its transition when it has one.
    fn leave(&mut self, parent: u64, node: Retained) {
        match &mut self.pool {
            Some(pool) if tagged(&node) => pool.push(Left { parent, node }),
            _ => self.gone(parent, node),
        }
    }

    /// `node` gone from its place in the parent numbered `parent`: it may be
    /// at another one of the window, else it leaves.
    fn gone(&mut self, parent: u64, node: Retained) {
        if moves(&node) {
            self.movers.push(Left { parent, node });
        } else {
            self.let_leave(parent, node);
        }
    }

    /// `node` gone from the view for good: it leaves with its transition
    /// over the parent numbered `parent`, or is dropped.
    fn let_leave(&mut self, parent: u64, node: Retained) {
        self.drop_node(&node);
        if node.modifiers.transition.is_some() {
            self.left.push(Left { parent, node });
        }
    }

    /// Notes the stashed children and the game loops dropped with `node`.
    fn drop_node(&mut self, node: &Retained) {
        if cfg!(debug_assertions) && node.state.as_ref().is_some_and(|state| state.game().is_some())
        {
            self.ended.push((node.identity, node.key.clone()));
        }
        for stashed in &node.stash {
            self.kept.dropped.push((node.serial, stashed.key.clone()));
            self.drop_node(&stashed.node);
        }
        node.children.iter().for_each(|child| self.drop_node(child));
    }

    /// Puts `node`, which left its parent's view, in its parent's
    /// `stash` by `key`. Its reader numbers are given up: a stashed node
    /// is described nowhere, and takes new ones when it comes back.
    fn stash(
        &mut self,
        parent: u64,
        stash: &mut Vec<Stashed>,
        key: ElementKey,
        mut node: Retained,
    ) {
        // A child stashed earlier with the same key was a sibling that
        // shared it, which the debug build warned of; the newer one wins.
        if let Some(earlier) = stash.iter().position(|stashed| stashed.key == key) {
            let earlier = stash.remove(earlier);
            self.drop_node(&earlier.node);
        }
        let focused = self.focused.filter(|serial| holds(&node, *serial));
        crate::window_tree::access::forget_numbers(&mut node);
        self.kept.stashed.push(((parent, key.clone()), focused));
        stash.push(Stashed { key, node });
    }

    /// The pooled node that `node` may take, of its identity and target
    /// and tagged `tag`, the first in the order the subtree had them,
    /// taken from where it was in the pool.
    fn take_pooled(&mut self, node: &Node, tag: &Tag) -> Option<Retained> {
        let wanted = (identity(node), target(node));
        let fits = |pooled: &Retained| {
            (pooled.identity, pooled.target) == wanted
                && self::tag(pooled.id.as_ref(), pooled.key.as_ref()).as_ref() == Some(tag)
        };
        take_from(self.pool.as_mut()?, &fits)
    }

    /// The node of `node`'s identity and target that left its place with the
    /// `.transition_id(..)` that `node` has.
    fn take_mover(&mut self, node: &Node) -> Option<Retained> {
        let id = node.modifiers.transition_id.as_ref()?;
        let wanted = (identity(node), target(node));
        take_from(&mut self.movers, &|mover: &Retained| {
            (mover.identity, mover.target) == wanted
                && mover.modifiers.transition_id.as_ref() == Some(id)
        })
    }
}

/// The first node of those that `left`, or of their subtrees, that `fits`,
/// taken from where it was.
fn take_from(left: &mut Vec<Left>, fits: &impl Fn(&Retained) -> bool) -> Option<Retained> {
    if let Some(at) = left.iter().position(|left| fits(&left.node)) {
        return Some(left.remove(at).node);
    }
    left.iter_mut().find_map(|left| take_within(&mut left.node.children, fits))
}

/// Whether `node` or a node in it has a `.transition_id(..)`.
fn moves(node: &Retained) -> bool {
    node.modifiers.transition_id.is_some() || node.children.iter().any(moves)
}

/// Gives each node of `retained`'s subtree made new in this reconcile (its
/// serial `made_from` or after) the node with its `.transition_id(..)` that
/// left another place in the window, with all it kept. It moves from there.
fn take_movers(
    retained: &mut Retained,
    node: &Node,
    made_from: u64,
    matching: &mut Matching<'_>,
) -> bool {
    let mut taken = false;
    for (child, element) in retained.children.iter_mut().zip(&node.children) {
        if child.serial >= made_from
            && let Some(mut found) = matching.take_mover(element)
        {
            glide_from_its_place(&mut found);
            found.key.clone_from(&element.key);
            *child = one(Some(found), element, retained.serial, matching);
            mark_all(child);
            taken = true;
        }
        if take_movers(child, element, made_from, matching) {
            rearrange(child);
        }
    }
    taken
}

/// Has `node`, which a view has in another parent, glide to its new place
/// from the one it had in the window: see [`NodeMotion::came_from`].
fn glide_from_its_place(node: &mut Retained) {
    let from = node.place.origin;
    if let Some(motion) = node.motion.as_mut().filter(|motion| motion.is_known()) {
        motion.came_from = Some(from);
    }
}

/// The first node of `nodes`' subtrees that `fits`, taken from where it
/// was.
fn take_within(nodes: &mut Vec<Retained>, fits: &impl Fn(&Retained) -> bool) -> Option<Retained> {
    if let Some(at) = nodes.iter().position(fits) {
        return Some(nodes.remove(at));
    }
    nodes.iter_mut().find_map(|node| take_within(&mut node.children, fits))
}

/// Whether `node` or a node in it has an `.id` or a key, which a node
/// elsewhere in a deferred view may take it by.
fn tagged(node: &Retained) -> bool {
    node.id.is_some() || node.key.is_some() || node.children.iter().any(tagged)
}

/// Whether the widget numbered `serial` is `node` or in it.
fn holds(node: &Retained, serial: u64) -> bool {
    node.serial == serial || node.children.iter().any(|child| holds(child, serial))
}

/// Marks `node`'s subtree to be laid out, painted and described again, as
/// a node back from a stash or a pool is: what it last laid out was in
/// another place, and another environment may have come meanwhile.
fn mark_all(node: &mut Retained) {
    rearrange(node);
    node.children.iter_mut().for_each(mark_all);
}

/// Has `node` laid out, painted and described again for what this view moved.
fn rearrange(node: &mut Retained) {
    node.dirty = Dirty::ALL;
    node.rearranged = true;
}

/// `node` matched to `last`, in the parent numbered `parent`.
fn one(last: Option<Retained>, node: &Node, parent: u64, matching: &mut Matching<'_>) -> Retained {
    let target = target(node);
    measure!(matching.compared += u64::from(last.is_some()));
    let (mut retained, last_children, last_stash) = match last {
        Some(mut last) if last.target == target => {
            let children = std::mem::take(&mut last.children);
            let stash = std::mem::take(&mut last.stash);
            (last, Some(children), stash)
        }
        // A value control acting on another target starts fresh, children
        // and all: they belong to the old target too, which a node of a
        // deferred view's other layout may still take.
        Some(last) => {
            matching.leave(parent, last);
            (Retained::new(node), None, Vec::new())
        }
        None => (Retained::new(node), None, Vec::new()),
    };
    retained.id.clone_from(&node.name);
    let deferred = is_deferred(node);
    let outer = if deferred { matching.pool.replace(Vec::new()) } else { None };
    let made_from = coming_serial();
    let (children, stash, mut moved) =
        children(last_children, last_stash, node, retained.serial, matching);
    retained.children = children;
    retained.stash = stash;
    if deferred {
        if matching.pool.as_ref().is_some_and(|pool| !pool.is_empty()) {
            moved |= adopt(&mut retained, node, made_from, matching);
        }
        // What no layout of the deferred node took leaves from where it was.
        let left = std::mem::replace(&mut matching.pool, outer).unwrap_or_default();
        left.into_iter().for_each(|left| matching.gone(left.parent, left.node));
    }
    // A child kept from another place among its siblings still holds the
    // place the last layout gave it there, so the node lays its children
    // out again even when their number and sizes are the same.
    if moved {
        rearrange(&mut retained);
    }
    retained
}

/// Gives each node of `retained`'s subtree made new in this reconcile
/// (its serial `made_from` or after) that has an `.id` or a key the node
/// of its identity and tag that the deferred node's last layout left.
/// Returns whether a child of `retained` itself was taken so.
fn adopt(
    retained: &mut Retained,
    node: &Node,
    made_from: u64,
    matching: &mut Matching<'_>,
) -> bool {
    let mut adopted = false;
    for (child, element) in retained.children.iter_mut().zip(&node.children) {
        if child.serial >= made_from
            && let Some(tag) = tag(element.name.as_ref(), element.key.as_ref())
            && let Some(mut found) = matching.take_pooled(element, &tag)
        {
            // Its motion's places are within the parent it left, and mean
            // nothing in this one: it shows at its new place at once, unless
            // its `.transition_id(..)` has it glide there.
            let id = &element.modifiers.transition_id;
            if id.is_some() && *id == found.modifiers.transition_id {
                glide_from_its_place(&mut found);
            } else {
                found.motion = None;
            }
            *child = one(Some(found), element, retained.serial, matching);
            mark_all(child);
            adopted = true;
        }
        if adopt(child, element, made_from, matching) {
            rearrange(child);
        }
    }
    adopted
}

/// The children of `node` matched to `last`, the children of the same node
/// in the last view, or `None` when the node is new or starts fresh, and
/// to `stash`, the children the node kept out of its last view; the
/// node's stash after this view; and whether a kept child is at another
/// index than in the last view. `parent` is the node's serial, over which
/// a child that leaves with its transition is drawn.
fn children(
    last: Option<Vec<Retained>>,
    mut stash: Vec<Stashed>,
    node: &Node,
    parent: u64,
    matching: &mut Matching<'_>,
) -> (Vec<Retained>, Vec<Stashed>, bool) {
    let owner = matching.owner;
    let new = &node.children;
    // A first view of a list has no earlier count to differ from.
    if let Some(last) = &last
        && node.from_iterator
        && last.len() != new.len()
        && new.iter().any(|child| child.key.is_none())
    {
        log::debug(format_args!(
            "{owner}: the {} children of a {} made from an iterator have no keys, and their number \
             changed from {} to {}; key each with `.key(..)`",
            new.len(),
            node.kind.name(),
            last.len(),
            new.len()
        ));
    }
    let last = last.unwrap_or_default();
    // In a deferred view a node's `.id` names it across layouts, so an
    // unkeyed sibling with one matches by it, and one without by its
    // place among the others without.
    let by_id = matching.pool.is_some();
    if stash.is_empty() && are_in_place(&last, new, by_id) {
        let matched = last.into_iter().zip(new);
        let matched = matched.map(|(last, child)| one(Some(last), child, parent, matching));
        return (matched.collect(), stash, false);
    }
    let duplicated = duplicated_keys(new);
    let mut keyed: HashMap<(Identity, ElementKey), usize> = HashMap::new();
    let mut named: HashMap<(Identity, ElementKey), usize> = HashMap::new();
    let mut unkeyed: HashMap<Identity, VecDeque<usize>> = HashMap::new();
    for (place, retained) in last.iter().enumerate() {
        match (&retained.key, &retained.id) {
            (Some(key), _) => {
                keyed.entry((retained.identity, key.clone())).or_insert(place);
            }
            (None, Some(id)) if by_id => {
                named.entry((retained.identity, id.clone())).or_insert(place);
            }
            (None, _) => unkeyed.entry(retained.identity).or_default().push_back(place),
        }
    }
    let mut last: Vec<Option<Retained>> = last.into_iter().map(Some).collect();
    let mut moved = false;
    let mut matched = Vec::with_capacity(new.len());
    for (at, child) in new.iter().enumerate() {
        let identity = identity(child);
        let place = match (&child.key, &child.name) {
            (Some(key), _) => {
                let place = keyed.remove(&(identity, key.clone()));
                if place.is_none() && duplicated.contains(key) {
                    log::debug(format_args!("{owner}: two siblings have the key {key:?}"));
                }
                place
            }
            (None, Some(id)) if by_id => named.remove(&(identity, id.clone())),
            (None, _) => unkeyed.get_mut(&identity).and_then(VecDeque::pop_front),
        };
        moved |= place.is_some_and(|place| place != at);
        let mut found = place.and_then(|place| last[place].take());
        if found.is_none()
            && let Some(key) = &child.key
            && let Some(back) = stash
                .iter()
                .position(|stashed| stashed.key == *key && stashed.node.identity == identity)
        {
            let mut back = stash.remove(back).node;
            mark_all(&mut back);
            moved = true;
            found = Some(back);
        }
        matched.push(one(found, child, parent, matching));
    }
    let keeps = match &node.kind {
        Kind::Widget(kind) => kind.keeps(),
        Kind::Empty | Kind::Part(_) => None,
    };
    for left in last.into_iter().flatten() {
        match (left.key.clone(), keeps) {
            (Some(key), Some(keeps)) if keeps.contains(&key) => {
                matching.stash(parent, &mut stash, key, left);
            }
            // A child back from the stash that leaves for good takes the
            // focus it held there with it.
            (Some(key), Some(_)) => {
                matching.kept.dropped.push((parent, key));
                matching.leave(parent, left);
            }
            _ => matching.leave(parent, left),
        }
    }
    let keeps = keeps.unwrap_or_default();
    let (kept, dropped): (Vec<Stashed>, Vec<Stashed>) =
        stash.into_iter().partition(|stashed| keeps.contains(&stashed.key));
    for gone in dropped {
        matching.kept.dropped.push((parent, gone.key));
        matching.drop_node(&gone.node);
    }
    (matched, kept, moved)
}

/// Whether each of the children `new` matches the one at its place in `last`,
/// `by_id` too: nothing came, went or changed places, as in most views, and
/// no table of the children is needed to match them.
fn are_in_place(last: &[Retained], new: &[Rc<Node>], by_id: bool) -> bool {
    last.len() == new.len()
        && last.iter().zip(new).all(|(last, new)| {
            last.identity == identity(new)
                && last.key == new.key
                && (!by_id || last.key.is_some() || last.id == new.name)
        })
}

/// The keys that more than one of `nodes` has. Only a debug build's warning
/// reads them, so a release build skips the scan.
fn duplicated_keys(nodes: &[Rc<Node>]) -> HashSet<&ElementKey> {
    let mut duplicated = HashSet::new();
    if cfg!(debug_assertions) {
        let mut seen = HashSet::new();
        for key in nodes.iter().filter_map(|node| node.key.as_ref()) {
            if !seen.insert(key) {
                duplicated.insert(key);
            }
        }
    }
    duplicated
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::rc::Rc;

    use super::{Retained, path_in, reconcile};
    use crate::element::test_kind::{boxed, field, listed};
    use crate::element::{Element, IntoElement, Node};
    use crate::log;
    use crate::rng::Rng;
    use crate::widget::probe::Stamp;

    type E = Element<()>;

    fn root(children: Vec<E>) -> Rc<Node> {
        listed("list", children).node
    }

    /// Gives each retained node a widget that holds `value`.
    fn stamp(retained: &mut Retained, value: u64) {
        retained.state = Some(Box::new(Stamp(value)));
    }

    fn state(retained: &Retained) -> Option<u64> {
        let widget: &dyn Any = &**retained.state.as_ref()?;
        widget.downcast_ref::<Stamp>().map(|stamp| stamp.0)
    }

    #[test]
    fn keyed_rows_keep_their_state_when_they_move() {
        let view = |keys: &[u64]| {
            root(keys.iter().map(|key| boxed::<()>("row", vec![]).key(*key)).collect())
        };
        let mut retained = reconcile(None, &view(&[1, 2, 3]), "List");
        for row in &mut retained.children {
            let key = format!("{:?}", row.key.as_ref().unwrap()).parse().unwrap();
            stamp(row, key);
        }
        let moved = reconcile(Some(retained), &view(&[3, 1, 4]), "List");
        let states: Vec<Option<u64>> = moved.children.iter().map(state).collect();
        assert_eq!(states, [Some(3), Some(1), None]);
    }

    #[test]
    fn unkeyed_siblings_match_by_place_among_their_kind() {
        let first = root(vec![boxed("a", vec![]), field(7), boxed("a", vec![])]);
        let mut retained = reconcile(None, &first, "Form");
        stamp(&mut retained.children[0], 1);
        stamp(&mut retained.children[1], 2);
        stamp(&mut retained.children[2], 3);
        // A field gone from between the boxes leaves each box its own.
        let second = root(vec![boxed("a", vec![]), boxed("a", vec![])]);
        let retained = reconcile(Some(retained), &second, "Form");
        let states: Vec<Option<u64>> = retained.children.iter().map(state).collect();
        assert_eq!(states, [Some(1), Some(3)]);
        let _ = log::take();
    }

    #[test]
    fn a_value_control_with_another_target_starts_fresh() {
        let mut retained = reconcile(None, &root(vec![field(1)]), "Editor");
        stamp(&mut retained.children[0], 9);
        let same = reconcile(Some(retained), &root(vec![field(1)]), "Editor");
        assert_eq!(state(&same.children[0]), Some(9));
        let other = reconcile(Some(same), &root(vec![field(2)]), "Editor");
        assert_eq!(state(&other.children[0]), None);
        let _ = log::take();
    }

    #[test]
    fn unkeyed_rows_from_an_iterator_that_change_in_number_are_warned_of() {
        let _ = log::take();
        let retained = reconcile(None, &root(vec![boxed("row", vec![])]), "List");
        assert_eq!(log::take(), Vec::<String>::new(), "a first show has no count to differ from");
        let _ = reconcile(
            Some(retained),
            &root(vec![boxed("row", vec![]), boxed("row", vec![])]),
            "List",
        );
        let lines = log::take();
        assert!(lines.iter().any(|line| line.contains("have no keys")), "{lines:?}");
    }

    #[test]
    fn a_first_show_of_an_unkeyed_list_from_an_iterator_logs_nothing() {
        let _ = log::take();
        let rows = || root(vec![boxed("row", vec![]), boxed("row", vec![])]);
        let retained = reconcile(None, &rows(), "List");
        assert_eq!(log::take(), Vec::<String>::new());
        // The same count in a retained list is no change either.
        let _ = reconcile(Some(retained), &rows(), "List");
        assert_eq!(log::take(), Vec::<String>::new());
    }

    /// A random tree of keyed boxes, each keyed by a number unique in the
    /// whole tree, so its state can be checked wherever it moves.
    fn random_tree(rng: &mut Rng, next_key: &mut u64) -> Vec<(u64, Vec<u64>)> {
        let rows = rng.next_u64() % 6;
        (0..rows)
            .map(|_| {
                *next_key += 1;
                let key = *next_key;
                let children = (0..rng.next_u64() % 3)
                    .map(|_| {
                        *next_key += 1;
                        *next_key
                    })
                    .collect();
                (key, children)
            })
            .collect()
    }

    fn build(tree: &[(u64, Vec<u64>)]) -> Rc<Node> {
        root(
            tree.iter()
                .map(|(key, children)| {
                    let children = children
                        .iter()
                        .map(|child| boxed::<()>("cell", vec![]).key(*child))
                        .collect();
                    listed("row", children).key(*key)
                })
                .collect(),
        )
    }

    fn stamp_all(retained: &mut Retained) {
        if let Some(key) = &retained.key {
            let key: u64 = format!("{key:?}").parse().unwrap();
            stamp(retained, key);
        }
        retained.children.iter_mut().for_each(stamp_all);
    }

    fn check_all(retained: &Retained, kept: &[u64]) {
        if let Some(key) = &retained.key {
            let key: u64 = format!("{key:?}").parse().unwrap();
            let expected = kept.contains(&key).then_some(key);
            assert_eq!(state(retained), expected, "key {key}");
        }
        retained.children.iter().for_each(|child| check_all(child, kept));
    }

    /// The path of each of `retained`'s nodes, by its serial.
    fn paths(retained: &Retained, at: &mut Vec<usize>, into: &mut Vec<(u64, Vec<usize>)>) {
        into.push((retained.serial, at.clone()));
        for (index, child) in retained.children.iter().enumerate() {
            at.push(index);
            paths(child, at, into);
            at.pop();
        }
    }

    /// A random view, some of whose nodes have a key, an `.id` or a
    /// target.
    fn random_view(rng: &mut Rng, depth: u32) -> E {
        let count = if depth == 0 { 0 } else { rng.next_u64() % 4 };
        let mut keys: Vec<u64> = (0..6).collect();
        let children = (0..count)
            .map(|_| {
                let child = random_view(rng, depth - 1);
                match rng.next_u64() % 4 {
                    0 => child.key(keys.swap_remove((rng.next_u64() % keys.len() as u64) as usize)),
                    1 => child.id(rng.next_u64() % 3),
                    _ => child,
                }
            })
            .collect();
        match rng.next_u64() % 5 {
            0 => field(rng.next_u64() % 2),
            1 => E::empty(),
            _ => boxed("box", children),
        }
    }

    #[test]
    fn path_in_finds_each_widget_where_the_next_view_puts_it() {
        let mut rng = Rng::seeded(873);
        let mut found = 0;
        for _ in 0..2_000 {
            let mut view = || {
                let children = (0..3).map(|_| random_view(&mut rng, 2)).collect();
                boxed::<()>("root", children).node
            };
            let (first, second) = (view(), view());
            let last = reconcile(None, &first, "Random");
            let mut before = Vec::new();
            paths(&last, &mut Vec::new(), &mut before);
            let foretold: Vec<Option<Vec<usize>>> =
                before.iter().map(|(_, path)| path_in(&last, &second, path)).collect();
            let mut after = Vec::new();
            paths(&reconcile(Some(last), &second, "Random"), &mut Vec::new(), &mut after);
            for ((serial, path), foretold) in before.iter().zip(foretold) {
                let now = after.iter().find(|(kept, _)| kept == serial).map(|(_, now)| now.clone());
                assert_eq!(foretold, now, "the widget at {path:?}");
                found += usize::from(now.is_some());
            }
        }
        assert!(found > 4_000, "only {found} widgets were kept");
        let _ = log::take();
    }

    #[test]
    fn keyed_widgets_keep_their_state_through_random_changes() {
        let mut rng = Rng::seeded(461);
        for _ in 0..200 {
            let mut next_key = 0;
            let mut tree = random_tree(&mut rng, &mut next_key);
            let mut retained = reconcile(None, &build(&tree), "Random");
            stamp_all(&mut retained);
            let before: Vec<u64> = tree
                .iter()
                .flat_map(|(key, children)| [*key].into_iter().chain(children.iter().copied()))
                .collect();
            // Shuffle the rows, drop some, add new ones, shuffle cells.
            for place in (1..tree.len()).rev() {
                tree.swap(place, (rng.next_u64() % (place as u64 + 1)) as usize);
            }
            tree.retain(|_| !rng.next_u64().is_multiple_of(4));
            tree.extend(random_tree(&mut rng, &mut next_key));
            for (_, children) in &mut tree {
                children.reverse();
            }
            let retained = reconcile(Some(retained), &build(&tree), "Random");
            check_all(&retained, &before);
        }
        let _ = log::take();
    }
}
