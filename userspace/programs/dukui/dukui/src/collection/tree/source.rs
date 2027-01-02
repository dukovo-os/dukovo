// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tree's source: the app's functions, behind the trait the window tree
//! calls (section 13.3).
//!
//! A tree is a list over its visible items. Reading it walks the tree
//! ([`super::flatten`]) into a [`Keys`] of [`Node`]s and gives them to a
//! list [`Source`] over those nodes, which does everything a list's source
//! does: selection, activation, what is in view and typing to find. This
//! source adds what a tree alone has: the items' levels, which of them are
//! expanded, and the commands that expand them.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Debug;
use std::hash::Hash;
use std::ops::{ControlFlow, Range};
use std::rc::Rc;

use crate::access::Role;
use crate::command::{Commands, Route};
use crate::controls::menu::MenuArg;
use crate::drag::PlaceAny;
use crate::element::{Act, Node as Described};
use crate::key::ElementKey;
use crate::{Keys, Text};

use super::super::choice::Choice;
use super::super::drag::Spot;
use super::super::entries::Entry;
use super::super::marks::Aids;
use super::super::moves::{Move, Place, Step};
use super::super::row_edit::Renames;
use super::super::selecting::Selecting;
use super::super::source::{Folds, Gesture, Items, ListSource, Selects, Snapshot, Source};
use super::super::state::RowLook;
use super::super::steady::Pictures;
use super::super::ticks::{TickRun, TickState, answering};
use super::branches::Branches;
use super::children::TreeAnswer;
use super::flatten::{self, Branch, Contents, Node, Shape, branches_at_and_below, end_of_subtree};
use super::steady::Shown;

/// The most items under a folder that its box is read from: a deeper one,
/// as a whole disk is, stands for itself.
const MAX_UNDER: usize = 100_000;

/// A function that makes the app's command from what the person did.
type Make<A, C> = Rc<dyn Fn(A) -> C>;

/// A method that gives a tree's roots, for any borrow of the component.
pub(super) type RootsFn<T, K> = Rc<dyn for<'a> Fn(&'a T) -> Items<'a, K>>;

/// A method that answers for an item's children, for any borrow of the
/// component.
pub(super) type ChildrenFn<T, K> = Rc<dyn for<'a> Fn(&'a T, &K) -> TreeAnswer<'a, K>>;

/// The visible items a read leaves for the list source under it.
pub(super) type Handoff<K> = Rc<RefCell<Option<Keys<Node<K>>>>>;

/// What `children` said of the collapsed items whose rows were described,
/// for one snapshot.
pub(super) type Asked<K> = Rc<RefCell<HashMap<K, Shape>>>;

/// The answers the rows being described record into: those of the
/// snapshot the source describes for.
pub(super) type Describing<K> = Rc<RefCell<Option<Asked<K>>>>;

/// The branch `node` is, for the row being described: the walk's answer
/// for an expanded item, and for a collapsed one what `ask` says, which
/// the snapshot being described keeps so that the item's arrow, and what
/// expands it, find it again.
pub(super) fn asked_branch<K: Hash + Eq + Clone>(
    node: &Node<K>,
    describing: &Describing<K>,
    ask: impl FnOnce() -> Shape,
) -> Option<Branch> {
    let asked = describing.borrow().clone().unwrap_or_default();
    if node.shape == Shape::Unasked && !asked.borrow().contains_key(&node.key) {
        asked.borrow_mut().insert(node.key.clone(), ask());
    }
    node.branch(&asked.borrow())
}

/// What the app says under an expanded item without children, which the
/// rows being described read: the option for it comes after the rows'
/// function is made.
pub(super) type EmptyWords<T, K> = Rc<RefCell<Option<Box<dyn Fn(&T, &K) -> Option<Text>>>>>;

/// Where a tree's expansion lives.
pub(super) enum Kept<K, C> {
    /// In the widget: the items expanded are kept in the tree's snapshot.
    Widget,
    /// In the app: these items are expanded, and the function makes the
    /// command that tells the app the items expanded after a change.
    App(Keys<K>, Make<Keys<K>, C>),
}

/// A change to the widget's expansion that waits for the next read of the
/// items, which has the component to ask for children.
#[derive(Clone, Debug)]
pub(super) enum Pending<K> {
    /// An item expands or collapses.
    Toggle(K, bool),
    /// An item and every branch below it expand.
    OpenAll(K),
}

/// The tree's items as one read took them: the list source's snapshot, and
/// what only a tree knows.
pub(super) struct Held<K> {
    /// What the list source made of the nodes.
    pub(super) inner: Snapshot,
    /// The visible items, in order.
    pub(super) rows: Keys<Node<K>>,
    /// The items the widget keeps expanded, when it does.
    opened: HashSet<K>,
    /// The items the app keeps expanded, when it does.
    app_opened: Option<HashSet<K>>,
    /// `.version`, as the walk that made `rows` had it.
    version: Option<u64>,
    /// The expanded items waiting for their children.
    loading: HashSet<K>,
    /// What the rows described since asked of collapsed items.
    pub(super) asked: Asked<K>,
    /// Changes the person made since, for the next read.
    pub(super) pending: RefCell<Vec<Pending<K>>>,
    /// The commands this read owes the app.
    pub(super) sends: Vec<Act>,
    /// The items the app no longer has, whose rows stay while the rows hold
    /// still.
    ended: HashSet<K>,
    /// How the person asked for the items to be sorted, in a table.
    order: Rc<[(ElementKey, bool)]>,
}

/// The app's functions of a tree and its options, as one view gave them.
/// `T` is the component, `C` its commands and `K` the items' keys.
pub(crate) struct TreeSource<T, C, K> {
    /// The list over the visible items, which holds the selection and the
    /// options a list has.
    pub(super) inner: Source<T, C, Node<K>, K, ()>,
    pub(super) roots: RootsFn<T, K>,
    pub(super) children: ChildrenFn<T, K>,
    /// What `read` gives the list source's items function, which takes
    /// only the component.
    pub(super) handoff: Handoff<K>,
    /// Where the rows described record what they ask of `children`.
    pub(super) describing: Describing<K>,
    pub(super) empty_words: EmptyWords<T, K>,
    pub(super) expansion: Kept<K, C>,
    pub(super) on_expand: Option<Make<K, C>>,
    pub(super) reorder: Option<Make<Move<K>, C>>,
    pub(super) version: Option<u64>,
}

impl<T, C, K> TreeSource<T, C, K>
where
    T: 'static,
    C: Commands,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    pub(super) fn held(snapshot: &Snapshot) -> Option<&Held<K>> {
        snapshot.held.downcast_ref::<Held<K>>()
    }

    /// The branch `node` is: the walk's answer for an expanded item, and
    /// for a collapsed one what its row asked.
    pub(super) fn branch(held: &Held<K>, node: &Node<K>) -> Option<Branch> {
        node.branch(&held.asked.borrow())
    }

    /// Gives `each` what the box of `top` stands for, which is the items
    /// without children under it, or itself where it has none, until `each`
    /// says to stop. What `known` has is given no walk. A folder with more
    /// than [`MAX_UNDER`] under it is told by what is returned: true.
    fn leaves(
        &self,
        component: &T,
        top: &K,
        known: impl Fn(&K) -> bool,
        mut each: impl FnMut(&K) -> ControlFlow<()>,
    ) -> bool {
        let (mut under, mut walked) = (vec![top.clone()], 0);
        while let Some(key) = under.pop() {
            walked += 1;
            if walked > MAX_UNDER {
                return true;
            }
            let children =
                if known(&key) { TreeAnswer::Leaf } else { (self.children)(component, &key) };
            match children {
                TreeAnswer::Keys(children) if flatten::count(&children) > 0 => {
                    let places = (0..flatten::count(&children)).rev();
                    under.extend(places.filter_map(|at| flatten::nth(&children, at).cloned()));
                }
                _ => {
                    if each(&key).is_break() {
                        return false;
                    }
                }
            }
        }
        false
    }

    pub(super) fn act(command: C) -> Act {
        Act::new(Rc::new(command), Route::Own)
    }

    /// The items the app keeps expanded, if it does.
    fn app_opened(&self) -> Option<HashSet<K>> {
        match &self.expansion {
            Kept::Widget => None,
            Kept::App(keys, _) => Some(keys.iter().cloned().collect()),
        }
    }

    /// The items expanded as the pending changes of `last` leave them, and
    /// the command that tells the app of an expansion it asked of every
    /// branch below an item.
    fn opened_after(&self, component: &T, last: Option<&Held<K>>) -> (HashSet<K>, Option<Act>) {
        let mut opened = last.map_or_else(HashSet::new, |last| last.opened.clone());
        let pending = last.map_or_else(Vec::new, |last| last.pending.borrow().clone());
        let children = |key: &K| (self.children)(component, key);
        let mut asked: Vec<K> = Vec::new();
        for change in pending {
            match (change, &self.expansion) {
                (Pending::Toggle(key, true), Kept::Widget) => {
                    opened.insert(key);
                }
                (Pending::Toggle(key, false), Kept::Widget) => {
                    opened.remove(&key);
                }
                (Pending::OpenAll(key), Kept::Widget) => {
                    opened.extend(branches_at_and_below(&key, &children));
                }
                (Pending::OpenAll(key), Kept::App(..)) => {
                    asked.extend(branches_at_and_below(&key, &children));
                }
                // The app's expansion changes by its own commands.
                (Pending::Toggle(..), Kept::App(..)) => {}
            }
        }
        let tell = match &self.expansion {
            Kept::App(keys, make) if !asked.is_empty() => {
                let have: HashSet<&K> = keys.iter().collect();
                let more: Vec<K> =
                    asked.iter().filter(|key| !have.contains(key)).cloned().collect();
                (!more.is_empty())
                    .then(|| keys.iter().cloned().chain(more).collect::<Keys<K>>())
                    .map(|expanded| Self::act(make(expanded)))
            }
            _ => None,
        };
        (opened, tell)
    }
}

impl<T, C, K> ListSource for TreeSource<T, C, K>
where
    T: 'static,
    C: Commands,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn read(
        &self,
        owner: &dyn Any,
        shown: Option<&Snapshot>,
        hold: Option<&Pictures>,
    ) -> Option<Snapshot> {
        let component = owner.downcast_ref::<T>()?;
        let last = shown.and_then(Self::held);
        let waited = shown.is_some_and(|shown| shown.waits);
        let (opened, told) = self.opened_after(component, last);
        let app_opened = self.app_opened();
        let mut sends: Vec<Act> = told.into_iter().collect();
        // With the version and the expansion of the last walk, `children`
        // answers as it did then.
        let kept = last.filter(|last| {
            self.version.is_some()
                && self.version == last.version
                && (hold.is_some() || !waited)
                && opened == last.opened
                && app_opened == last.app_opened
        });
        let (mut ended, mut waits) = (HashSet::new(), false);
        let (rows, loading, asked) = match kept {
            Some(last) => {
                (ended, waits) = (last.ended.clone(), waited);
                (last.rows.clone(), last.loading.clone(), Rc::clone(&last.asked))
            }
            None => {
                let still = hold
                    .zip(last.filter(|last| last.order == self.inner.order))
                    .map(|(pictures, last)| Shown::of(&last.rows, pictures));
                let still = still.as_ref();
                let is_open = |key: &K| {
                    still
                        .and_then(|still| still.was_open(key))
                        .unwrap_or_else(|| app_opened.as_ref().unwrap_or(&opened).contains(key))
                };
                let roots = (self.roots)(component);
                let flat = flatten::flatten(
                    match still {
                        Some(still) => still.roots(roots),
                        None => roots,
                    },
                    &|key| match still {
                        Some(still) => still.answer(key, || (self.children)(component, key)),
                        None => (self.children)(component, key),
                    },
                    &is_open,
                    self.owner_type(),
                );
                if let Some(still) = still {
                    (ended, waits) = still.told();
                }
                if let Some(make) = &self.on_expand {
                    // An item that was not waiting at the last read has just
                    // been expanded, or has just come into view expanded.
                    let fresh = |key: &&K| last.is_none_or(|last| !last.loading.contains(*key));
                    sends.extend(
                        flat.rows
                            .iter()
                            .map(|row| &row.key)
                            .filter(|key| flat.loading.contains(*key))
                            .filter(fresh)
                            .map(|key| Self::act(make(key.clone()))),
                    );
                }
                (Keys::from(flat.rows), flat.loading, Rc::default())
            }
        };
        self.handoff.replace(Some(rows.clone()));
        let inner = self.inner.read_with(owner, last.map(|last| &last.inner), None, ended.clone());
        self.handoff.replace(None);
        let inner = inner?;
        let (len, changed) = (inner.len, inner.changed);
        let held = Held {
            inner,
            rows,
            opened,
            app_opened,
            version: self.version,
            loading,
            asked,
            pending: RefCell::new(Vec::new()),
            sends,
            ended,
            order: Rc::clone(&self.inner.order),
        };
        // Rows walked anew may have changed anywhere.
        Some(Snapshot { held: Rc::new(held), len, sections: None, changed, changes: None, waits })
    }

    fn steady(&self) -> bool {
        self.inner.steady()
    }

    fn ended(&self, snapshot: &Snapshot, index: usize) -> bool {
        Self::held(snapshot).is_some_and(|held| self.inner.ended(&held.inner, index))
    }

    fn describe(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        entry: Entry,
    ) -> Option<Rc<Described>> {
        let held = Self::held(snapshot)?;
        self.describing.replace(Some(Rc::clone(&held.asked)));
        let described = self.inner.describe(owner, &held.inner, entry);
        self.describing.replace(None);
        described
    }

    fn row_name(&self, owner: &dyn Any, snapshot: &Snapshot, index: usize) -> Option<Text> {
        self.inner.row_name(owner, &Self::held(snapshot)?.inner, index)
    }

    fn names_rows(&self) -> bool {
        self.inner.names_rows()
    }

    fn key(&self, snapshot: &Snapshot, index: usize) -> ElementKey {
        match Self::held(snapshot) {
            Some(held) => self.inner.key(&held.inner, index),
            None => ElementKey::new(index),
        }
    }

    fn position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        self.inner.position(&Self::held(snapshot)?.inner, key)
    }

    fn section_key(&self, _snapshot: &Snapshot, _section: usize) -> Option<ElementKey> {
        None
    }

    fn selects(&self) -> Selects {
        self.inner.selects()
    }

    fn selected(&self, snapshot: &Snapshot, index: usize) -> bool {
        Self::held(snapshot).is_some_and(|held| self.inner.selected(&held.inner, index))
    }

    fn selected_indices(&self, snapshot: &Snapshot) -> Vec<usize> {
        Self::held(snapshot).map_or_else(Vec::new, |held| self.inner.selected_indices(&held.inner))
    }

    fn anchor(&self, snapshot: &Snapshot) -> Option<usize> {
        self.inner.anchor(&Self::held(snapshot)?.inner)
    }

    fn selection_start(&self) -> Option<ElementKey> {
        self.inner.selection_start()
    }

    fn select(&self, snapshot: &Snapshot, gesture: Gesture) -> Option<Act> {
        self.inner.select(&Self::held(snapshot)?.inner, gesture)
    }

    fn selecting(&self) -> Selecting {
        self.inner.selecting()
    }

    fn ticks(&self) -> bool {
        self.inner.ticks()
    }

    fn tick_states(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        groups: &[Range<usize>],
    ) -> Vec<TickState> {
        let (Some(ticks), Some(held), Some(component)) =
            (&self.inner.ticks, Self::held(snapshot), owner.downcast_ref::<T>())
        else {
            return Vec::new();
        };
        // From the last row up, so that a folder finds the states of those in
        // it, and no item is looked at for each of the folders around it.
        let mut known: HashMap<&K, TickState> = HashMap::new();
        for row in groups.iter().rev().flat_map(|group| group.clone().rev()) {
            let Some(Node { key, .. }) = held.rows.get(row) else { continue };
            let mut state: Option<TickState> = None;
            let deep = self.leaves(
                component,
                key,
                |key| known.contains_key(key),
                |leaf| {
                    let one = known.get(leaf).copied().or_else(|| ticks.state(owner, leaf));
                    let all = TickState::of(state.into_iter().chain(one));
                    state = Some(all);
                    if all == TickState::Partly {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                },
            );
            let own = if deep { ticks.state(owner, key) } else { state };
            known.insert(key, own.unwrap_or_default());
        }
        let state = |row: usize| known.get(&held.rows.get(row)?.key).copied();
        groups.iter().map(|group| TickState::of(group.clone().filter_map(state))).collect()
    }

    fn tick(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        runs: &[TickRun],
        on: Option<bool>,
    ) -> Option<Act> {
        let (ticks, held) = (self.inner.ticks.as_ref()?, Self::held(snapshot)?);
        let component = owner.downcast_ref::<T>()?;
        // A folder and an item in it may both be among the rows.
        let (mut seen, mut keys) = (HashSet::new(), Vec::new());
        for row in answering(self, owner, snapshot, runs) {
            let Some(Node { key, .. }) = held.rows.get(row) else { continue };
            let mut under = Vec::new();
            let deep = self.leaves(
                component,
                key,
                |_| false,
                |leaf| {
                    under.push(leaf.clone());
                    ControlFlow::Continue(())
                },
            );
            if deep {
                under = vec![key.clone()];
            }
            keys.extend(under.into_iter().filter(|key| seen.insert(key.clone())));
        }
        ticks.command(owner, keys, on).map(Self::act)
    }

    fn no_ticks(&self) -> Option<Act> {
        self.inner.no_ticks()
    }

    fn selection(&self) -> Option<Rc<dyn Any>> {
        self.inner.selection()
    }

    fn choose(&self, snapshot: &Snapshot, choice: &Choice<'_>) -> Option<Act> {
        self.inner.choose(&Self::held(snapshot)?.inner, choice)
    }

    fn middle(&self, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.inner.middle(&Self::held(snapshot)?.inner, item)
    }

    fn walk(&self, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.inner.walk(&Self::held(snapshot)?.inner, item)
    }

    fn pruned(&self, snapshot: &Snapshot) -> Option<Act> {
        self.inner.pruned(&Self::held(snapshot)?.inner)
    }

    fn activate(&self, snapshot: &Snapshot, index: usize) -> Option<Act> {
        self.inner.activate(&Self::held(snapshot)?.inner, index)
    }

    fn look(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<RowLook> {
        self.inner.look(owner, &Self::held(snapshot)?.inner, item)
    }

    fn activations(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        entries: &[Entry],
    ) -> Vec<(usize, Act)> {
        Self::held(snapshot)
            .map_or_else(Vec::new, |held| self.inner.activations(owner, &held.inner, entries))
    }

    fn renames(&self) -> Option<&dyn Renames> {
        self.inner.renames()
    }

    fn keys_of(&self, snapshot: &Snapshot, indices: &[usize]) -> Option<Rc<dyn Any>> {
        let rows = &Self::held(snapshot)?.rows;
        let keys: Keys<K> = indices
            .iter()
            .filter_map(|index| rows.get(*index))
            .map(|row| row.key.clone())
            .collect();
        Some(Rc::new(keys))
    }

    fn place_of(&self, snapshot: &Snapshot, spot: Spot) -> Option<PlaceAny> {
        Some(PlaceAny::of(Self::place(&Self::held(snapshot)?.rows, spot)?))
    }

    fn empty_menu(&self) -> Option<MenuArg> {
        self.inner.empty_menu()
    }

    fn put(&self, snapshot: &Snapshot, moved: &[usize], spot: Spot) -> Option<Act> {
        let make = self.reorder.as_ref()?;
        let rows = &Self::held(snapshot)?.rows;
        // An item takes its descendants along, and does not go under itself.
        let under = |at: usize| {
            moved.iter().any(|index| (*index..end_of_subtree(rows, *index)).contains(&at))
        };
        let into = match spot {
            Spot::Before(at) => flatten::parent(rows, at),
            Spot::On(at) => Some(at),
            Spot::End | Spot::EndOf(_) => None,
        };
        if into.is_some_and(under) {
            return None;
        }
        let to = Self::place(rows, spot)?;
        let keys = moved.iter().filter_map(|index| rows.get(*index)).map(|row| row.key.clone());
        Some(Self::act(make(Move { keys: keys.collect(), to })))
    }

    fn indices_of_keys(&self, snapshot: &Snapshot, keys: &dyn Any) -> Vec<usize> {
        Self::held(snapshot)
            .map_or_else(Vec::new, |held| self.inner.indices_of_keys(&held.inner, keys))
    }

    fn springs(&self) -> bool {
        self.inner.springs()
    }

    fn spring(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<Act> {
        self.inner.spring(owner, &Self::held(snapshot)?.inner, item)
    }

    fn spring_back(&self) -> Option<Act> {
        self.inner.spring_back()
    }

    fn drops_on_rows(&self) -> bool {
        true
    }

    fn drags(&self) -> bool {
        self.inner.drags()
    }

    fn reorders(&self) -> Option<bool> {
        self.reorder.as_ref().map(|_| false)
    }

    fn reorder(&self, snapshot: &Snapshot, moved: &[usize], step: Step) -> Option<Act> {
        let make = self.reorder.as_ref()?;
        let rows = &Self::held(snapshot)?.rows;
        let key = |index: usize| rows.get(index).map(|row| row.key.clone());
        let to = match step {
            Step::Before(at) if moved.last().is_some_and(|last| at > *last) => {
                Self::below(rows, moved)?
            }
            Step::Before(at) => Place::Before(key(at)?),
            Step::End => Self::below(rows, moved)?,
            // A tree has no sections to end.
            Step::EndOf(_) => return None,
        };
        let keys: Keys<K> = moved.iter().filter_map(|index| key(*index)).collect();
        Some(Self::act(make(Move { keys, to })))
    }

    fn visible(
        &self,
        snapshot: &Snapshot,
        shown: Range<usize>,
        ahead: Range<usize>,
    ) -> Option<Act> {
        self.inner.visible(&Self::held(snapshot)?.inner, shown, ahead)
    }

    fn near_end(&self) -> Option<Act> {
        self.inner.near_end()
    }

    fn folds(&self) -> Folds {
        Folds::Never
    }

    fn folded(&self, _snapshot: &Snapshot, _folded: &[usize]) -> Option<Act> {
        None
    }

    fn empty(&self) -> Option<Rc<Described>> {
        self.inner.empty()
    }

    fn aids(&self, owner: &dyn Any, snapshot: &Snapshot) -> Aids {
        Self::held(snapshot).map_or_else(Aids::default, |held| self.inner.aids(owner, &held.inner))
    }

    fn item_role(&self) -> Role {
        Role::TreeItem
    }

    fn list_role(&self) -> Option<Role> {
        Some(Role::Tree)
    }

    fn tree(&self) -> Option<&dyn Branches> {
        Some(self)
    }
}

impl<T, C, K> TreeSource<T, C, K>
where
    T: 'static,
    C: Commands,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    /// The place `spot` is among `rows`, by their keys.
    fn place(rows: &Keys<Node<K>>, spot: Spot) -> Option<Place<K>> {
        let key = |index: usize| rows.get(index).map(|row| row.key.clone());
        Some(match spot {
            Spot::Before(index) => Place::Before(key(index)?),
            Spot::On(index) => Place::On(key(index)?),
            Spot::End => Place::End,
            // A tree has no sections to end.
            Spot::EndOf(_) => return None,
        })
    }

    /// Where rows moved down go: past the row below them, which is the one
    /// after the last row of the moved subtrees, since an item takes its
    /// descendants along. Below an expanded item with children they go
    /// into it; otherwise they go after its whole subtree, as its sibling.
    /// None where nothing is below.
    fn below(rows: &Keys<Node<K>>, moved: &[usize]) -> Option<Place<K>> {
        let below = moved.iter().map(|index| end_of_subtree(rows, *index)).max()?;
        let row = rows.get(below)?;
        if Self::holds_children(rows, below) {
            return Some(Place::On(row.key.clone()));
        }
        // A place before a row is beside it, so only a sibling says "after
        // the row below": past the last one, a row at a higher level would
        // take the moved rows out of their folder.
        let sibling = rows.get(end_of_subtree(rows, below)).filter(|next| next.level == row.level);
        if let Some(next) = sibling {
            return Some(Place::Before(next.key.clone()));
        }
        let folder = flatten::parent(rows, below).and_then(|at| rows.get(at));
        Some(folder.map_or(Place::End, |folder| Place::On(folder.key.clone())))
    }

    /// Whether the row `index` is expanded with children under it.
    fn holds_children(rows: &Keys<Node<K>>, index: usize) -> bool {
        rows.get(index).is_some_and(|row| row.open && row.shape == Shape::Holds(Contents::Children))
    }
}
