// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list's source: the app's functions it was given, behind a trait the
//! window tree calls without knowing their types (section 13.1).
//!
//! The window tree's list works on indices into its items. The source,
//! made again with each view, holds what that view gave: the methods that
//! read the items and describe a row, called with the component when the
//! window host fills the list, and the options whose commands it builds
//! from those indices: a selection's change, an activation, a move, what
//! is in view.

use std::any::Any;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use crate::access::Role;
use crate::command::{Commands, Route};
use crate::controls::menu::MenuArg;
use crate::drag::PlaceAny;
use crate::element::{Act, Element, Node};
use crate::key::ElementKey;
use crate::reconcile::Retained;
use crate::{Keys, Text};

use super::by_position::Needs;
use super::choice::{Choice, joined};
use super::drag::{Dragger, Spot};
use super::entries::Entry;
use super::grid::Grid;
use super::index::first_words;
use super::marks::{Aids, AidsSource, ScrollMark};
use super::moves::{Move, Place, Step};
use super::row_edit::{Renames, RowEdit};
use super::selecting::Selecting;
use super::selection::{Selection, SelectionChange};
use super::state::{Apart, RowLook};
use super::steady::{self, Pictures};
use super::ticks::{TickRun, TickState, Ticks, answering};
use super::tree::Branches;
use super::visible::Visible;

/// A list's items as one view read them, which the window tree keeps.
#[derive(Clone)]
pub(crate) struct Snapshot {
    /// The source's own record of the items, which only it reads.
    pub(crate) held: Rc<dyn Any>,
    /// How many items there are.
    pub(crate) len: usize,
    /// How many items each section holds, first to last, if the list has
    /// sections.
    pub(crate) sections: Option<Rc<[usize]>>,
    /// Whether the items differ from the snapshot they were compared with.
    pub(crate) changed: bool,
    /// Which positions of the items hold keys the snapshot they were compared
    /// with lacks, when both are one `Keys` changed a step at a time, as a
    /// `Sorted` changes its order; none when the two are not related, and
    /// every position may have changed.
    pub(crate) changes: Option<Rc<[Range<usize>]>>,
    /// Whether the app's order is another than this one, which a list whose
    /// rows hold still keeps until the person is done (`steady.rs`).
    pub(crate) waits: bool,
}

/// How a person selects in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selects {
    /// The list has no selection.
    Nothing,
    /// One row at a time.
    One,
    /// Any rows.
    Many,
}

/// A change a click or a key asks of the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gesture {
    /// The item alone, as a click or an arrow selects; it becomes the
    /// anchor.
    Only(usize),
    /// The item in or out, as Ctrl-click and Ctrl+Space do, and Space in a
    /// list that selects many rows.
    Toggle(usize),
    /// From the anchor to the item, as Shift-click and Shift+arrow do.
    Extend(usize),
    /// Every item, as Ctrl+A does.
    All,
    /// Every item that is not selected, in place of those that are.
    Others,
    /// No item, as a press where there is none asks.
    Nothing,
    /// The selected items after `folder` and before `end`, which a tree's
    /// collapse hides, give way to the folder.
    Collapse { folder: usize, end: usize },
}

/// How a list's sections fold.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Folds {
    /// They do not.
    Never,
    /// The widget keeps which are folded; these sections start folded.
    Widget(Vec<ElementKey>),
    /// The app keeps which are folded: these are.
    App(Vec<ElementKey>),
}

/// The key of a row whose item the snapshot lacks: a type of its own, so it
/// never equals an item's key, even a `usize` one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct NoItem(usize);

/// What the window tree asks of a list's source.
pub(crate) trait ListSource {
    /// The type of the component whose methods the list was given.
    fn owner_type(&self) -> &'static str;

    /// Reads the items with `owner`, the component whose view holds the
    /// list, comparing them with `last`; none when `owner` is not of
    /// [`ListSource::owner_type`]. While the rows hold still, `hold` has the
    /// pictures of those described, and the items keep the places they had.
    fn read(
        &self,
        owner: &dyn Any,
        last: Option<&Snapshot>,
        hold: Option<&Pictures>,
    ) -> Option<Snapshot>;

    /// Whether the rows hold still while the person is busy with them
    /// (`.steady`).
    fn steady(&self) -> bool {
        false
    }

    /// Whether the item `index` is one the app no longer has, whose row
    /// stays while the rows hold still.
    fn ended(&self, _snapshot: &Snapshot, _index: usize) -> bool {
        false
    }

    /// Describes `entry`, an item's row or a section's header, with
    /// `owner`.
    fn describe(&self, owner: &dyn Any, snapshot: &Snapshot, entry: Entry) -> Option<Rc<Node>>;

    /// What `.row_name` names the item `index`, if it was given.
    fn row_name(&self, owner: &dyn Any, snapshot: &Snapshot, index: usize) -> Option<Text>;

    /// Whether `.row_name` was given, so typing to find can read every
    /// item's name.
    fn names_rows(&self) -> bool;

    /// Whether letters are the window's shortcuts, and find no row.
    fn letters_act(&self) -> bool {
        false
    }

    /// The key the row of item `index` is keyed by.
    fn key(&self, snapshot: &Snapshot, index: usize) -> ElementKey;

    /// The index of the item whose key is `key`.
    fn position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize>;

    /// The index of the item whose key is `key`, which the snapshot this
    /// one was compared with held at `was`: found from what changed, in
    /// time in proportion to the change, where the source can.
    fn position_since(&self, snapshot: &Snapshot, key: &ElementKey, was: usize) -> Option<usize> {
        let _ = was;
        self.position(snapshot, key)
    }

    /// How wide the rows of a list that scrolls sideways (`wide.rs`) are in a
    /// view with `room` across, where that is known without measuring one:
    /// a table's columns say it.
    fn rows_width(&self, room: f64) -> Option<f64> {
        let _ = room;
        None
    }

    /// Tells `rows`, the nodes of the rows described, that they are moved
    /// sideways by `across` in a view `room` wide, for the part of each that
    /// stays where it is.
    fn moved_across(&self, across: f64, room: f64, rows: &mut [Retained]) {
        let _ = (across, room, rows);
    }

    /// How much of the view the part takes that stays while the rows move
    /// sideways, from the side that reading starts at.
    fn stays_across(&self) -> f64 {
        0.0
    }

    /// Whether the items of `now` are those of `last` with some more or
    /// fewer, whose keys name the same: not where another question was asked
    /// for them.
    fn goes_on(&self, last: &Snapshot, now: &Snapshot) -> bool {
        let _ = (last, now);
        true
    }

    /// The index of the item whose key is `key`, which the snapshot this
    /// one was compared with did not hold: looked for among what arrived,
    /// where the source can.
    fn position_if_arrived(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        self.position(snapshot, key)
    }

    /// The key of section `section`.
    fn section_key(&self, snapshot: &Snapshot, section: usize) -> Option<ElementKey>;

    /// How the list selects.
    fn selects(&self) -> Selects;

    /// Whether item `index` is selected.
    fn selected(&self, snapshot: &Snapshot, index: usize) -> bool;

    /// Whether the item `item` is selected, which is its row where a row
    /// holds one item.
    fn item_selected(&self, snapshot: &Snapshot, item: usize) -> bool {
        self.selected(snapshot, item)
    }

    /// The selected items, in the list's order.
    fn selected_indices(&self, snapshot: &Snapshot) -> Vec<usize>;

    /// What keeps the item `item` across snapshots, which is its row's key
    /// where a row holds one item.
    fn item_key(&self, snapshot: &Snapshot, item: usize) -> ElementKey {
        self.key(snapshot, item)
    }

    /// Where the item [`item_key`](Self::item_key) gave `key` for is.
    fn item_position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        self.position(snapshot, key)
    }

    /// The item Shift extends the selection from, if the items hold it.
    fn anchor(&self, _snapshot: &Snapshot) -> Option<usize> {
        None
    }

    /// The key of the item the selection starts from: its anchor, or else
    /// its first.
    fn selection_start(&self) -> Option<ElementKey> {
        None
    }

    /// The command that changes the selection as `gesture` asks, if any
    /// would change it.
    fn select(&self, snapshot: &Snapshot, gesture: Gesture) -> Option<Act>;

    /// Whether the rows have tick boxes (`.ticks`).
    fn ticks(&self) -> bool {
        false
    }

    /// The state of each of `groups` of items, in order from the first row,
    /// where the rows have tick boxes.
    fn tick_states(
        &self,
        _owner: &dyn Any,
        _snapshot: &Snapshot,
        _groups: &[Range<usize>],
    ) -> Vec<TickState> {
        Vec::new()
    }

    /// The command that gives the items of `runs` the state `on`, or with
    /// none turns them on unless all are.
    fn tick(
        &self,
        _owner: &dyn Any,
        _snapshot: &Snapshot,
        _runs: &[TickRun],
        _on: Option<bool>,
    ) -> Option<Act> {
        None
    }

    /// The command of `.ticks` with no keys, by which the app says whether
    /// it takes ticks at all.
    fn no_ticks(&self) -> Option<Act> {
        None
    }

    /// How the pointer chooses items (`.selecting`).
    fn selecting(&self) -> Selecting {
        Selecting::new()
    }

    /// The app's selection, a `Selection<K>` with its type hidden, which a
    /// [`Choice`] made later may meet.
    fn selection(&self) -> Option<Rc<dyn Any>> {
        None
    }

    /// The command that selects the items `choice` names, or none when that
    /// changes nothing.
    fn choose(&self, _snapshot: &Snapshot, _choice: &Choice<'_>) -> Option<Act> {
        None
    }

    /// The command `.on_middle_press` makes for the item `index`.
    fn middle(&self, _snapshot: &Snapshot, _index: usize) -> Option<Act> {
        None
    }

    /// The command `.on_walk` makes for the item `index`, where the keyboard
    /// goes from item to item with nothing selected.
    fn walk(&self, _snapshot: &Snapshot, _index: usize) -> Option<Act> {
        None
    }

    /// The command `.on_zoom` makes for so many `steps` of the wheel; none
    /// where the wheel scrolls with Ctrl held too.
    fn zoom(&self, _steps: i32) -> Option<Act> {
        None
    }

    /// The command that keeps the selection to the items: it unselects
    /// the keys the items no longer hold, if any selected key left
    /// (section 13.1), and selects every item where `select_all` asked
    /// for them and the selection lacks some.
    fn pruned(&self, snapshot: &Snapshot) -> Option<Act>;

    /// The command `.on_activate` makes for item `index`, when it was given
    /// a function of the key alone.
    fn activate(&self, snapshot: &Snapshot, index: usize) -> Option<Act>;

    /// The commands `.on_activate` makes with `owner` for the items among
    /// `entries`, when it was given a method of the component.
    fn activations(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        entries: &[Entry],
    ) -> Vec<(usize, Act)>;

    /// How the item `item` stands apart from the rest, as `.row_state`
    /// says of it with `owner`.
    fn look(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<RowLook>;

    /// Those of `items` that are busy, or ended.
    fn busy(&self, owner: &dyn Any, snapshot: &Snapshot, items: &[usize]) -> HashSet<usize> {
        let busy = |item: &usize| {
            self.look(owner, snapshot, *item)
                .is_some_and(|look| matches!(look.apart(), Apart::Busy | Apart::Ended))
        };
        items.iter().copied().filter(busy).collect()
    }

    /// Whether `.reorder` was given, and whether its moves may cross
    /// sections.
    fn reorders(&self) -> Option<bool>;

    /// The command that moves the items `moved` as `step` says.
    fn reorder(&self, snapshot: &Snapshot, moved: &[usize], step: Step) -> Option<Act>;

    /// The command `.on_visible` makes for the items `shown` and those
    /// `ahead`.
    fn visible(&self, snapshot: &Snapshot, shown: Range<usize>, ahead: Range<usize>)
    -> Option<Act>;

    /// The command of `.on_near_end`.
    fn near_end(&self) -> Option<Act>;

    /// How the sections fold.
    fn folds(&self) -> Folds;

    /// The command that tells the app the sections `folded` are folded,
    /// when the app keeps them.
    fn folded(&self, snapshot: &Snapshot, folded: &[usize]) -> Option<Act>;

    /// What shows when there are no items.
    fn empty(&self) -> Option<Rc<Node>>;

    /// The menu a press of the secondary button opens where there is no
    /// item.
    fn empty_menu(&self) -> Option<MenuArg> {
        None
    }

    /// What the reader hears an item's row is: a list's item, unless the
    /// source is a table's.
    fn item_role(&self) -> Role {
        Role::ListItem
    }

    /// What the reader hears the list is: a list, unless the source is a
    /// grid's. None where the list is not read as a node of its own, as a
    /// table's rows are the table's.
    fn list_role(&self) -> Option<Role> {
        Some(Role::List)
    }

    /// What a grid adds to a list, whose entries are then its rows: a
    /// click or a key chooses an item in a row by its cell. None for a
    /// list.
    fn grid(&self) -> Option<&dyn Grid> {
        None
    }

    /// The item at `cell` of the row `row`, which is the row itself in a
    /// list whose rows hold one item. A row that has fewer cells than
    /// `cell` gives its last item.
    fn item_of(&self, _snapshot: &Snapshot, row: usize, _cell: usize) -> usize {
        row
    }

    /// The row that holds the item `item`.
    fn row_of(&self, _snapshot: &Snapshot, item: usize) -> Option<usize> {
        Some(item)
    }

    /// How many items the list has, which is a row each unless the source
    /// is a grid's.
    fn items(&self, snapshot: &Snapshot) -> usize {
        snapshot.len
    }

    /// What a tree adds to a list: its items' levels and what expands
    /// them. None for a list.
    fn tree(&self) -> Option<&dyn Branches> {
        None
    }

    /// The marks and the sections' names the list's scroll aids need, read
    /// with the items.
    fn aids(&self, _owner: &dyn Any, _snapshot: &Snapshot) -> Aids {
        Aids::default()
    }

    /// Whether `.section_index()` was given.
    fn section_index(&self) -> bool {
        false
    }

    /// Whether `.sections_zoom()` was given.
    fn sections_zoom(&self) -> bool {
        false
    }

    /// How the person renames items in place, where `.edit_row` was given.
    fn renames(&self) -> Option<&dyn Renames> {
        None
    }

    /// The name typing to find knows the item `item` by, read with `owner`,
    /// where `names_rows`.
    fn item_name(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<Text> {
        self.row_name(owner, snapshot, item)
    }

    /// The keys of the items `indices`, a `Keys<K>` with its type hidden,
    /// which a drag's method is given.
    fn keys_of(&self, _snapshot: &Snapshot, _indices: &[usize]) -> Option<Rc<dyn Any>> {
        None
    }

    /// The place a drop at `spot` goes, as a `Place<K, S>` with its types
    /// hidden.
    fn place_of(&self, _snapshot: &Snapshot, _spot: Spot) -> Option<PlaceAny> {
        None
    }

    /// The command that puts the items `moved`, in order, at `spot`, in a
    /// list the person reorders.
    fn put(&self, _snapshot: &Snapshot, _moved: &[usize], _spot: Spot) -> Option<Act> {
        None
    }

    /// The indices of the items of `keys`, a list's `Keys` with their type
    /// hidden, in order.
    fn indices_of_keys(&self, _snapshot: &Snapshot, _keys: &dyn Any) -> Vec<usize> {
        Vec::new()
    }

    /// Whether `.spring_loaded` was given, which a drag that rests on an
    /// item asks.
    fn springs(&self) -> bool {
        false
    }

    /// The command `.spring_loaded` of `owner` gives for the item `item`,
    /// if a rest there opens it.
    fn spring(&self, _owner: &dyn Any, _snapshot: &Snapshot, _item: usize) -> Option<Act> {
        None
    }

    /// The command of `.spring_back`.
    fn spring_back(&self) -> Option<Act> {
        None
    }

    /// Whether a drop may land on a row, not only between rows: a tree's
    /// and a grid's always, a list's where its `.accepts` decides.
    fn drops_on_rows(&self) -> bool {
        false
    }

    /// Whether a drop may land between two rows (not `.unordered_drops`).
    fn drops_in_order(&self) -> bool {
        true
    }

    /// Whether the rows are dragged (`.drag`).
    fn drags(&self) -> bool {
        false
    }

    /// Whether every row is as tall as the tallest of those described, so
    /// that nothing is held for each.
    fn even(&self) -> bool {
        false
    }

    /// Whether something stands in the place of the row `index`, which is
    /// not here yet.
    fn stands_in(&self, _snapshot: &Snapshot, _index: usize) -> bool {
        false
    }

    /// The commands that ask for the rows among `shown`, and then among
    /// `ahead`, that are not here and that `needs` has not asked for by
    /// `now`.
    fn needs(
        &self,
        _snapshot: &Snapshot,
        _shown: Range<usize>,
        _ahead: Range<usize>,
        _needs: &mut Needs,
        _now: Duration,
    ) -> Vec<Act> {
        Vec::new()
    }
}

/// The items a list's `items` method gives: a slice borrowed from the
/// component, or a shared [`Keys`].
pub enum Items<'a, I> {
    /// Borrowed from the component; compared key by key with the last.
    Borrowed(&'a [I]),
    /// Shared; when it is the same `Keys` as last time, nothing changed.
    Shared(Keys<I>),
}

/// What a list's `items` method returns: anything that gives the items in
/// order, as a slice or a [`Keys`].
pub trait IntoItems<'a, I> {
    /// The items.
    fn into_items(self) -> Items<'a, I>;
}

impl<'a, I> IntoItems<'a, I> for &'a [I] {
    fn into_items(self) -> Items<'a, I> {
        Items::Borrowed(self)
    }
}

impl<'a, I> IntoItems<'a, I> for &'a Vec<I> {
    fn into_items(self) -> Items<'a, I> {
        Items::Borrowed(self)
    }
}

impl<'a, I> IntoItems<'a, I> for Keys<I> {
    fn into_items(self) -> Items<'a, I> {
        Items::Shared(self)
    }
}

impl<'a, I> IntoItems<'a, I> for &'a Keys<I> {
    fn into_items(self) -> Items<'a, I> {
        Items::Shared(self.clone())
    }
}

impl<'a, I: Clone> IntoItems<'a, I> for Vec<I> {
    fn into_items(self) -> Items<'a, I> {
        Items::Shared(Keys::from(self))
    }
}

/// A method of a component that gives a list's items, for any lifetime of
/// the component's borrow: `fn visible(&self) -> Keys<NoteId>` or
/// `fn notes(&self) -> &[Note]`.
pub trait ItemsMethod<'a, T: 'a, I> {
    /// What it returns.
    type Out: IntoItems<'a, I>;

    /// Calls it with `component`.
    fn call(&self, component: &'a T) -> Self::Out;
}

impl<'a, T: 'a, I, F, R> ItemsMethod<'a, T, I> for F
where
    F: Fn(&'a T) -> R,
    R: IntoItems<'a, I>,
{
    type Out = R;

    fn call(&self, component: &'a T) -> R {
        self(component)
    }
}

/// A list's sections, as its `sections` method gives them: each
/// section's key and how many of the items, in order, are its.
pub trait IntoSections<'a, S> {
    /// The sections.
    fn into_sections(self) -> Vec<(S, usize)>;
}

impl<'a, S: Clone> IntoSections<'a, S> for &'a [(S, usize)] {
    fn into_sections(self) -> Vec<(S, usize)> {
        self.to_vec()
    }
}

impl<'a, S: Clone> IntoSections<'a, S> for &'a Vec<(S, usize)> {
    fn into_sections(self) -> Vec<(S, usize)> {
        self.clone()
    }
}

impl<S> IntoSections<'_, S> for Vec<(S, usize)> {
    fn into_sections(self) -> Vec<(S, usize)> {
        self
    }
}

/// A method of a component that gives a list's sections.
pub trait SectionsMethod<'a, T: 'a, S> {
    /// What it returns.
    type Out: IntoSections<'a, S>;

    /// Calls it with `component`.
    fn call(&self, component: &'a T) -> Self::Out;
}

impl<'a, T: 'a, S, F, R> SectionsMethod<'a, T, S> for F
where
    F: Fn(&'a T) -> R,
    R: IntoSections<'a, S>,
{
    type Out = R;

    fn call(&self, component: &'a T) -> R {
        self(component)
    }
}

/// What `.on_activate` takes: a function that makes the command from a
/// row's key, as a variant's name or a `move` closure is, or a method of
/// the component that makes it from the component and the key.
///
/// `Marker` only tells the two apart for the compiler; a function fits
/// whichever shape it has.
pub trait Activate<T, K, C, Marker>: 'static {
    /// The function, kept in the list.
    #[doc(hidden)]
    fn into_activation(self) -> Activation<T, K, C>;
}

/// Marks the functions of the key alone.
#[doc(hidden)]
pub enum OfKey {}

/// Marks the methods of the component.
#[doc(hidden)]
pub enum OfComponent {}

impl<T, K, C, F: Fn(K) -> C + 'static> Activate<T, K, C, OfKey> for F {
    fn into_activation(self) -> Activation<T, K, C> {
        Activation::Key(Rc::new(self))
    }
}

impl<T, K, C, F: Fn(&T, &K) -> C + 'static> Activate<T, K, C, OfComponent> for F {
    fn into_activation(self) -> Activation<T, K, C> {
        Activation::Method(Rc::new(self))
    }
}

/// A method of the component that makes the command from a key.
type Method<T, K, C> = Rc<dyn Fn(&T, &K) -> C>;

/// The function `.on_activate` was given.
#[doc(hidden)]
pub enum Activation<T, K, C> {
    /// Made from the key alone, so it runs when the person activates a row.
    Key(Make<K, C>),
    /// Made from the component, which only the window host reaches: it runs
    /// as the rows are described, for each row in view, and the command waits
    /// in the list for the person.
    Method(Method<T, K, C>),
}

/// The items of a list as the source keeps them in a [`Snapshot`].
struct Held<I, K, S> {
    items: Keys<I>,
    version: Option<u64>,
    /// Each item's index by its key, made when first asked for, and
    /// shared with the snapshots after it whose items are the same.
    positions: Rc<OnceCell<HashMap<K, usize>>>,
    /// Every item's key, made when first asked for, and shared likewise.
    keys: Rc<OnceCell<Keys<K>>>,
    sections: Vec<S>,
    /// What changed since the items the last snapshot held, when the two
    /// are one `Keys` changed a step at a time.
    since: Option<Since<K>>,
    /// The items the app no longer has, whose rows stay while the rows hold
    /// still.
    ended: HashSet<K>,
    /// How the person asked for the items to be sorted, in a table.
    order: Rc<[(ElementKey, bool)]>,
}

/// The items as one read found them, before they are a snapshot.
struct Read<I, K, S> {
    items: Keys<I>,
    since: Option<Since<K>>,
    ended: HashSet<K>,
    sections: Vec<S>,
    counts: Option<Rc<[usize]>>,
    waits: bool,
}

/// What changed between two snapshots' items that are one `Keys` changed
/// a step at a time, found from the pieces they share: in time in
/// proportion to the change, however many items there are.
struct Since<K> {
    /// The positions of the last snapshot's items whose pieces these
    /// items lack, in order.
    dropped: Vec<Range<usize>>,
    /// The positions of these items whose pieces the last lacked, in
    /// order.
    added: Rc<[Range<usize>]>,
    /// The keys the last items held that these do not.
    lost: Vec<K>,
}

impl<K> Since<K> {
    /// Where the item the last snapshot held at `was` is, if its piece is
    /// one both share: the shared pieces in their order, past the added
    /// ones. A piece that moved elsewhere puts its items at another
    /// place, which the caller checks.
    fn moved(&self, was: usize) -> Option<usize> {
        let mut rank = was;
        for dropped in &self.dropped {
            if dropped.end <= was {
                rank -= dropped.len();
            } else if dropped.start <= was {
                return None;
            } else {
                break;
            }
        }
        let mut at = rank;
        for added in self.added.iter() {
            if added.start > at {
                break;
            }
            at += added.len();
        }
        Some(at)
    }
}

/// A method that gives a list's items, for any borrow of the component.
type ItemsFn<T, I> = Rc<dyn for<'a> Fn(&'a T) -> Items<'a, I>>;

/// A method that gives a list's sections, for any borrow of the component.
type SectionsFn<T, S> = Rc<dyn for<'a> Fn(&'a T) -> Vec<(S, usize)>>;

/// A method of the component that describes one item or section: its row,
/// its header or its name.
type Describe<T, I, R> = Rc<dyn Fn(&T, &I) -> R>;

/// A function that makes the app's command from what the person did.
type Make<A, C> = Rc<dyn Fn(A) -> C>;

/// The app's selection, and the maker of the commands that change it.
type Selected<K, C> = (Selection<K>, Make<SelectionChange<K>, C>);

/// `.reorder`'s maker, and whether its moves may cross sections.
type Reordering<K, S, C> = (Make<Move<K, S>, C>, bool);

/// The sections the app keeps folded, and the maker of the commands that
/// change them.
type Folding<S, C> = (Keys<S>, Make<Keys<S>, C>);

/// `.spring_loaded`'s method, which gives the command of an item, by its
/// key, that a drag rests on.
type Springs<T, K, C> = Rc<dyn Fn(&T, &K) -> Option<C>>;

/// A list's options and functions, as one view gave them. `T` is the
/// component, `C` its commands, `I` the items, `K` their keys and `S` the
/// sections' keys.
pub(crate) struct Source<T, C, I, K, S> {
    pub(crate) items: ItemsFn<T, I>,
    pub(crate) row: Describe<T, I, Element<C>>,
    pub(crate) key_of: Rc<dyn Fn(&I) -> K>,
    pub(crate) version: Option<u64>,
    pub(crate) row_name: Option<Describe<T, I, Text>>,
    pub(crate) selection: Option<Selected<K, C>>,
    pub(crate) selecting: Selecting,
    pub(super) ticks: Option<Ticks<T, C, K>>,
    pub(crate) single: bool,
    /// Letters are the window's shortcuts, and find no row.
    pub(crate) letters_act: bool,
    pub(crate) on_activate: Option<Activation<T, K, C>>,
    pub(crate) on_middle: Option<Make<K, Option<C>>>,
    pub(crate) on_walk: Option<Make<K, C>>,
    pub(crate) sections: Option<SectionsSource<T, C, S>>,
    pub(crate) reorder: Option<Reordering<K, S, C>>,
    pub(crate) on_visible: Option<Make<Visible<K>, C>>,
    pub(crate) on_near_end: Option<C>,
    pub(crate) empty: Option<Element<C>>,
    pub(crate) empty_menu: Option<MenuArg>,
    pub(crate) aids: AidsSource<T, C>,
    pub(crate) edit_row: Option<RowEdit<T, K, C>>,
    pub(crate) row_state: Option<Describe<T, I, Option<RowLook>>>,
    pub(crate) springs: Option<Springs<T, K, C>>,
    /// What tells the app that a drag left with nothing dropped after one
    /// of `springs`' commands.
    pub(crate) spring_back: Option<C>,
    pub(crate) on_zoom: Option<Make<i32, C>>,
    pub(crate) drag: Dragger,
    /// Whether the rows hold still while the person is busy with them.
    pub(crate) steady: bool,
    /// The keys the person sorted the items by, and whether each descends:
    /// another order asked for shows at once.
    pub(crate) order: Rc<[(ElementKey, bool)]>,
}

/// A list's sections, as `.sections` and the folding options gave them.
pub(crate) struct SectionsSource<T, C, S> {
    pub(crate) sections: SectionsFn<T, S>,
    pub(crate) header: Describe<T, S, Element<C>>,
    pub(crate) collapsible: bool,
    pub(crate) initially_collapsed: Vec<S>,
    pub(crate) collapsed: Option<Folding<S, C>>,
}

impl<T, C, I, K, S> Source<T, C, I, K, S>
where
    T: 'static,
    C: Commands,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
{
    /// The items `snapshot` holds; none when another kind of source made
    /// it, as when a view gives the list items of another type.
    fn held(snapshot: &Snapshot) -> Option<&Held<I, K, S>> {
        snapshot.held.downcast_ref::<Held<I, K, S>>()
    }

    /// The place `spot` is in the items held, by their keys.
    fn place(&self, held: &Held<I, K, S>, spot: Spot) -> Option<Place<K, S>> {
        let key = |index: usize| held.items.get(index).map(|item| (self.key_of)(item));
        Some(match spot {
            Spot::Before(index) => Place::Before(key(index)?),
            Spot::On(index) => Place::On(key(index)?),
            Spot::EndOf(section) => Place::EndOf(held.sections.get(section)?.clone()),
            Spot::End => Place::End,
        })
    }

    /// The keys of the items `indices` that the app still has, in their
    /// order.
    fn keys_at(&self, held: &Held<I, K, S>, indices: impl Iterator<Item = usize>) -> Keys<K> {
        indices.filter_map(|index| self.live(held, index)).map(|item| (self.key_of)(item)).collect()
    }

    /// The item `index`, unless the app no longer has it: its component
    /// must not be asked of it then.
    fn live<'a>(&self, held: &'a Held<I, K, S>, index: usize) -> Option<&'a I> {
        let item = held.items.get(index)?;
        (held.ended.is_empty() || !held.ended.contains(&(self.key_of)(item))).then_some(item)
    }

    /// Every item's key, shared with the items when they are the keys,
    /// and else made once for the snapshot and the ones after it whose
    /// items are the same.
    fn all_keys(&self, held: &Held<I, K, S>) -> Keys<K> {
        if let Some(keys) = (&held.items as &dyn Any).downcast_ref::<Keys<K>>()
            && held.ended.is_empty()
        {
            return keys.clone();
        }
        held.keys.get_or_init(|| self.keys_at(held, 0..held.items.len())).clone()
    }

    /// What changed from the items `last` to `items`, when the two are one
    /// `Keys` changed a step at a time: none when they are not.
    fn since(&self, items: &Keys<I>, last: &Keys<I>) -> Option<Since<K>> {
        let added = items.changes_since(last)?;
        let dropped = last.changes_since(items)?;
        let keys_in = |keys: &Keys<I>, ranges: &[Range<usize>]| -> Vec<K> {
            let positions = ranges.iter().flat_map(Range::clone);
            positions.filter_map(|at| keys.get(at)).map(|item| (self.key_of)(item)).collect()
        };
        // A key in a piece the new items lack is in one of their added
        // pieces if they still hold it.
        let present: HashSet<K> = keys_in(items, &added).into_iter().collect();
        let mut lost = keys_in(last, &dropped);
        lost.retain(|key| !present.contains(key));
        Some(Since { dropped, added: Rc::from(added), lost })
    }

    /// What the component `owner` gives as its items, and what changed in
    /// them since `last`. Items of one `Keys` are compared by the pieces
    /// they share, in time in proportion to the change; others key by key.
    fn items_now(
        &self,
        owner: &T,
        last: Option<&Held<I, K, S>>,
        unchanged_version: bool,
    ) -> (Keys<I>, Option<Since<K>>) {
        match ((self.items)(owner), last) {
            (_, Some(last)) if unchanged_version => (last.items.clone(), None),
            (Items::Shared(items), Some(last)) if items.same_list(&last.items) => (items, None),
            (Items::Shared(items), Some(last)) => match self.since(&items, &last.items) {
                Some(since)
                    if since.added.is_empty()
                        && since.dropped.is_empty()
                        && items.len() == last.items.len() =>
                {
                    (last.items.clone(), None)
                }
                Some(since) => (items, Some(since)),
                None if same_items(items.len(), items.iter(), &last.items) => {
                    (last.items.clone(), None)
                }
                None => (items, None),
            },
            (Items::Borrowed(items), Some(last))
                if same_items(items.len(), items.iter(), &last.items) =>
            {
                (last.items.clone(), None)
            }
            (Items::Shared(items), None) => (items, None),
            (Items::Borrowed(items), _) => (Keys::from(items.to_vec()), None),
        }
    }

    /// The sections the component `owner` gives for `items` of them, their
    /// keys and how many items each holds.
    fn sections_now(&self, owner: &T, items: usize) -> (Vec<S>, Option<Rc<[usize]>>) {
        let Some(sections) = &self.sections else { return (Vec::new(), None) };
        let (keys, counts): (Vec<S>, Vec<usize>) = (sections.sections)(owner).into_iter().unzip();
        if cfg!(debug_assertions) && counts.iter().sum::<usize>() != items {
            crate::log::bug(format_args!(
                "the sections of a list in the view of {} count {} items, and its items are {items}",
                std::any::type_name::<T>(),
                counts.iter().sum::<usize>(),
            ));
        }
        (keys, Some(Rc::from(counts)))
    }

    /// `ListSource::read`, for items of which the caller knows that the app
    /// no longer has those of `ended`.
    pub(super) fn read_with(
        &self,
        owner: &dyn Any,
        shown: Option<&Snapshot>,
        hold: Option<&Pictures>,
        ended: HashSet<K>,
    ) -> Option<Snapshot> {
        let owner = owner.downcast_ref::<T>()?;
        let last = shown.and_then(Self::held);
        // Rows that held still show another order than the one of their
        // version.
        let waited = shown.is_some_and(|shown| shown.waits);
        let same_version = self.version.is_some()
            && last.is_some_and(|last| last.version == self.version)
            && (hold.is_some() || !waited);
        let (items, since) = self.items_now(owner, last, same_version);
        // Another order that the person asked for shows at once.
        let holds = last.zip(hold).filter(|(last, _)| last.order == self.order);
        let kept = holds.filter(|_| !same_version && !items.is_empty()).and_then(|(last, hold)| {
            let lost = since.as_ref().map(|since| (since.dropped.as_slice(), &since.lost));
            steady::kept(&items, &last.items, &*self.key_of, lost, hold)
        });
        let read = match (kept, last) {
            (Some(kept), Some(last)) => {
                let counts = shown.and_then(|shown| shown.sections.as_deref());
                let sections = last.sections.clone();
                let counts = counts.map(|counts| Rc::from(steady::without(counts, &kept.dropped)));
                let since = self.since(&kept.items, &last.items);
                Read { items: kept.items, since, ended: kept.ended, sections, counts, waits: true }
            }
            (_, Some(last)) if same_version && waited => Read {
                items,
                since,
                ended: last.ended.clone(),
                sections: last.sections.clone(),
                counts: shown.and_then(|shown| shown.sections.clone()),
                waits: true,
            },
            _ => {
                let (sections, counts) = self.sections_now(owner, items.len());
                Read { items, since, ended, sections, counts, waits: false }
            }
        };
        Some(self.snapshot_of(read, last))
    }

    /// The snapshot of the items `read`, after those of `last`.
    fn snapshot_of(&self, read: Read<I, K, S>, last: Option<&Held<I, K, S>>) -> Snapshot {
        let Read { items, since, ended, sections, counts, waits } = read;
        let changed = !last.is_some_and(|last| last.items.same_list(&items));
        let changes = since.as_ref().map(|since| Rc::clone(&since.added));
        let (positions, keys) = match last {
            Some(last) if !changed => (Rc::clone(&last.positions), Rc::clone(&last.keys)),
            _ => (Rc::default(), Rc::default()),
        };
        let (len, version, order) = (items.len(), self.version, Rc::clone(&self.order));
        let held = Held { items, version, positions, keys, sections, since, ended, order };
        Snapshot { held: Rc::new(held), len, sections: counts, changed, changes, waits }
    }

    fn positions<'a>(&self, held: &'a Held<I, K, S>) -> &'a HashMap<K, usize> {
        held.positions.get_or_init(|| {
            held.items
                .iter()
                .enumerate()
                .map(|(index, item)| ((self.key_of)(item), index))
                .collect()
        })
    }

    /// The indices of the items `selection` holds, in order.
    fn indices_of(&self, held: &Held<I, K, S>, selection: &Selection<K>) -> Vec<usize> {
        if selection.keys().is_empty() {
            // The places of a million items take longer than a frame.
            return Vec::new();
        }
        let positions = self.positions(held);
        let mut indices: Vec<usize> =
            selection.keys().iter().filter_map(|key| positions.get(key).copied()).collect();
        indices.sort_unstable();
        indices
    }

    fn act(command: C) -> Act {
        Act::new(Rc::new(command), Route::Own)
    }

    /// The selection after `gesture`, as keys in the list's order, and
    /// its anchor.
    fn gestured(
        &self,
        held: &Held<I, K, S>,
        selection: &Selection<K>,
        gesture: Gesture,
    ) -> Option<(Keys<K>, Option<K>)> {
        let key = |index: usize| self.live(held, index).map(|item| (self.key_of)(item));
        let one = |index: usize| key(index).map(|key| (Keys::from([key.clone()]), Some(key)));
        if self.single {
            // One row at a time: an extension or Ctrl+A selects no more.
            return match gesture {
                Gesture::Only(index) | Gesture::Extend(index) => one(index),
                Gesture::Toggle(index)
                    if key(index).is_some_and(|key| selection.contains(&key)) =>
                {
                    Some((Keys::new(), None))
                }
                Gesture::Toggle(index) => one(index),
                Gesture::All | Gesture::Others => None,
                Gesture::Nothing => Some((Keys::new(), None)),
                Gesture::Collapse { folder, .. } => one(folder),
            };
        }
        match gesture {
            Gesture::Only(index) => one(index),
            Gesture::Toggle(index) => {
                let toggled = key(index)?;
                let mut indices = self.indices_of(held, selection);
                match indices.iter().position(|at| *at == index) {
                    Some(found) => {
                        indices.remove(found);
                    }
                    None => indices.push(index),
                }
                indices.sort_unstable();
                Some((self.keys_at(held, indices.into_iter()), Some(toggled)))
            }
            Gesture::Extend(index) => {
                let positions = self.positions(held);
                let anchor = selection.anchor().and_then(|anchor| positions.get(anchor).copied());
                let from = anchor.unwrap_or(index);
                let range = from.min(index)..from.max(index) + 1;
                Some((self.keys_at(held, range), key(from)))
            }
            Gesture::All => Some((self.all_keys(held), selection.anchor().cloned())),
            Gesture::Others => {
                let all = self.all_keys(held);
                let others = all.iter().filter(|key| !selection.contains(key)).cloned().collect();
                // The start stays, though it is not selected now, as that of
                // an item taken out does: the keyboard goes on from there.
                Some((others, selection.anchor().or_else(|| selection.first()).cloned()))
            }
            Gesture::Nothing => Some((Keys::new(), None)),
            Gesture::Collapse { folder, end } => {
                let positions = self.positions(held);
                let hidden = |at: usize| at > folder && at < end;
                let mut indices: Vec<usize> = selection
                    .keys()
                    .iter()
                    .filter_map(|key| positions.get(key).copied())
                    .filter(|at| !hidden(*at) && *at != folder)
                    .collect();
                indices.push(folder);
                indices.sort_unstable();
                let anchor = selection
                    .anchor()
                    .filter(|key| !positions.get(*key).is_some_and(|at| hidden(*at)))
                    .cloned()
                    .or_else(|| key(folder));
                Some((self.keys_at(held, indices.into_iter()), anchor))
            }
        }
    }
}

impl<T, C, I, K, S> ListSource for Source<T, C, I, K, S>
where
    T: 'static,
    C: Commands,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
{
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn read(
        &self,
        owner: &dyn Any,
        last: Option<&Snapshot>,
        hold: Option<&Pictures>,
    ) -> Option<Snapshot> {
        self.read_with(owner, last, hold, HashSet::new())
    }

    fn steady(&self) -> bool {
        self.steady
    }

    fn ended(&self, snapshot: &Snapshot, index: usize) -> bool {
        Self::held(snapshot).is_some_and(|held| self.live(held, index).is_none())
    }

    fn describe(&self, owner: &dyn Any, snapshot: &Snapshot, entry: Entry) -> Option<Rc<Node>> {
        let owner = owner.downcast_ref::<T>()?;
        let held = Self::held(snapshot)?;
        match entry {
            Entry::Item(index) => {
                let row = (self.row)(owner, self.live(held, index)?).node;
                crate::controls::note_row(&row);
                Some(row)
            }
            Entry::Header(section) => {
                let sections = self.sections.as_ref()?;
                Some((sections.header)(owner, held.sections.get(section)?).node)
            }
        }
    }

    fn row_name(&self, owner: &dyn Any, snapshot: &Snapshot, index: usize) -> Option<Text> {
        let (owner, row_name) = (owner.downcast_ref::<T>()?, self.row_name.as_ref()?);
        Some(row_name(owner, self.live(Self::held(snapshot)?, index)?))
    }

    fn names_rows(&self) -> bool {
        self.row_name.is_some()
    }

    fn letters_act(&self) -> bool {
        self.letters_act
    }

    fn key(&self, snapshot: &Snapshot, index: usize) -> ElementKey {
        match Self::held(snapshot).and_then(|held| held.items.get(index)) {
            Some(item) => ElementKey::new((self.key_of)(item)),
            None => ElementKey::new(NoItem(index)),
        }
    }

    fn position(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        let held = Self::held(snapshot)?;
        self.positions(held).get(key.downcast::<K>()?).copied()
    }

    fn position_if_arrived(&self, snapshot: &Snapshot, key: &ElementKey) -> Option<usize> {
        let held = Self::held(snapshot)?;
        let Some(since) = &held.since else {
            return snapshot.changed.then(|| self.position(snapshot, key)).flatten();
        };
        let wanted = key.downcast::<K>()?;
        since
            .added
            .iter()
            .flat_map(Range::clone)
            .find(|at| held.items.get(*at).is_some_and(|item| (self.key_of)(item) == *wanted))
    }

    fn position_since(&self, snapshot: &Snapshot, key: &ElementKey, was: usize) -> Option<usize> {
        let held = Self::held(snapshot)?;
        let wanted = key.downcast::<K>()?;
        let holds =
            |at: usize| held.items.get(at).is_some_and(|item| (self.key_of)(item) == *wanted);
        match &held.since {
            Some(since) => {
                if let Some(at) = since.moved(was).filter(|at| holds(*at)) {
                    return Some(at);
                }
                // A key whose piece changed is among the added positions,
                // unless the items lost it.
                if let Some(at) = since.added.iter().flat_map(Range::clone).find(|at| holds(*at)) {
                    return Some(at);
                }
                if since.lost.contains(wanted) {
                    return None;
                }
            }
            None if !snapshot.changed && holds(was) => return Some(was),
            None => {}
        }
        // Its piece moved whole, or the items are not one `Keys` changed
        // a step at a time: every key is looked up once.
        self.positions(held).get(wanted).copied()
    }

    fn section_key(&self, snapshot: &Snapshot, section: usize) -> Option<ElementKey> {
        Self::held(snapshot)?.sections.get(section).cloned().map(ElementKey::new)
    }

    fn selects(&self) -> Selects {
        match (&self.selection, self.single) {
            (None, _) => Selects::Nothing,
            (Some(_), true) => Selects::One,
            (Some(_), false) => Selects::Many,
        }
    }

    fn selected(&self, snapshot: &Snapshot, index: usize) -> bool {
        let Some((selection, _)) = &self.selection else { return false };
        Self::held(snapshot)
            .and_then(|held| held.items.get(index))
            .is_some_and(|item| selection.contains(&(self.key_of)(item)))
    }

    fn selected_indices(&self, snapshot: &Snapshot) -> Vec<usize> {
        let Some((selection, _)) = &self.selection else { return Vec::new() };
        Self::held(snapshot).map_or_else(Vec::new, |held| self.indices_of(held, selection))
    }

    fn anchor(&self, snapshot: &Snapshot) -> Option<usize> {
        let (selection, _) = self.selection.as_ref()?;
        let anchor = selection.anchor()?;
        self.positions(Self::held(snapshot)?).get(anchor).copied()
    }

    fn selection_start(&self) -> Option<ElementKey> {
        let (selection, _) = self.selection.as_ref()?;
        selection.anchor().or_else(|| selection.first()).cloned().map(ElementKey::new)
    }

    fn select(&self, snapshot: &Snapshot, gesture: Gesture) -> Option<Act> {
        let (selection, make) = self.selection.as_ref()?;
        let held = Self::held(snapshot)?;
        let (keys, anchor) = self.gestured(held, selection, gesture)?;
        if keys == selection.keys() && anchor.as_ref() == selection.anchor() {
            return None;
        }
        let change = Selection::change(keys, anchor, self.all_keys(held));
        Some(Self::act(make(change)))
    }

    fn selecting(&self) -> Selecting {
        self.selecting
    }

    fn ticks(&self) -> bool {
        self.ticks.is_some()
    }

    fn tick_states(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        groups: &[Range<usize>],
    ) -> Vec<TickState> {
        let (Some(ticks), Some(held)) = (&self.ticks, Self::held(snapshot)) else {
            return Vec::new();
        };
        let state = |index| ticks.state(owner, &(self.key_of)(held.items.get(index)?));
        groups.iter().map(|items| TickState::of(items.clone().filter_map(state))).collect()
    }

    fn tick(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        runs: &[TickRun],
        on: Option<bool>,
    ) -> Option<Act> {
        let (ticks, held) = (self.ticks.as_ref()?, Self::held(snapshot)?);
        let keys = answering(self, owner, snapshot, runs)
            .into_iter()
            .filter_map(|index| held.items.get(index))
            .map(|item| (self.key_of)(item))
            .collect();
        ticks.command(owner, keys, on).map(Self::act)
    }

    fn no_ticks(&self) -> Option<Act> {
        self.ticks.as_ref().map(|ticks| Self::act((ticks.make)(Keys::default(), true)))
    }

    fn selection(&self) -> Option<Rc<dyn Any>> {
        self.selection.as_ref().map(|(selection, _)| Rc::new(selection.clone()) as Rc<dyn Any>)
    }

    fn choose(&self, snapshot: &Snapshot, choice: &Choice<'_>) -> Option<Act> {
        let (selection, make) = self.selection.as_ref()?;
        let held = Self::held(snapshot)?;
        let beside = choice
            .beside
            .and_then(|(before, join)| Some((before.downcast_ref::<Selection<K>>()?, join)));
        let keys = match beside {
            None => self.keys_at(held, choice.items.iter().flat_map(Range::clone)),
            Some((before, join)) => {
                let before = self.indices_of(held, before);
                self.keys_at(held, joined(&before, choice.items, join).into_iter())
            }
        };
        let key = |index: usize| held.items.get(index).map(|item| (self.key_of)(item));
        let anchor = choice
            .anchor
            .and_then(key)
            .or_else(|| beside.and_then(|(before, _)| before.anchor().cloned()));
        if keys == selection.keys() && anchor.as_ref() == selection.anchor() {
            return None;
        }
        Some(Self::act(make(Selection::change(keys, anchor, self.all_keys(held)))))
    }

    fn middle(&self, snapshot: &Snapshot, index: usize) -> Option<Act> {
        let make = self.on_middle.as_ref()?;
        let item = self.live(Self::held(snapshot)?, index)?;
        make((self.key_of)(item)).map(Self::act)
    }

    fn walk(&self, snapshot: &Snapshot, index: usize) -> Option<Act> {
        let make = self.on_walk.as_ref()?;
        let item = Self::held(snapshot)?.items.get(index)?;
        Some(Self::act(make((self.key_of)(item))))
    }

    fn zoom(&self, steps: i32) -> Option<Act> {
        self.on_zoom.as_ref().map(|make| Self::act(make(steps)))
    }

    fn pruned(&self, snapshot: &Snapshot) -> Option<Act> {
        let (selection, make) = self.selection.as_ref()?;
        let held = Self::held(snapshot)?;
        if let Some(all) = selection.all_of(|| self.all_keys(held)) {
            return Some(Self::act(make(all)));
        }
        if selection.is_empty() || (!snapshot.changed && held.ended.is_empty()) {
            return None;
        }
        // The keys the items lost are known from what changed, without
        // looking at every item; else each selected key is looked up.
        let mut lost: HashSet<K> = match &held.since {
            Some(since) => {
                since.lost.iter().filter(|key| selection.contains(key)).cloned().collect()
            }
            None if !snapshot.changed => HashSet::new(),
            None => {
                let positions = self.positions(held);
                let selected = selection.keys();
                selected.iter().filter(|key| !positions.contains_key(*key)).cloned().collect()
            }
        };
        lost.extend(held.ended.iter().filter(|key| selection.contains(key)).cloned());
        if lost.is_empty() {
            return None;
        }
        let change = selection.without(&lost, self.all_keys(held));
        Some(Self::act(make(change)))
    }

    fn activate(&self, snapshot: &Snapshot, index: usize) -> Option<Act> {
        let Some(Activation::Key(make)) = &self.on_activate else { return None };
        let item = self.live(Self::held(snapshot)?, index)?;
        Some(Self::act(make((self.key_of)(item))))
    }

    fn activations(
        &self,
        owner: &dyn Any,
        snapshot: &Snapshot,
        entries: &[Entry],
    ) -> Vec<(usize, Act)> {
        let (Some(Activation::Method(make)), Some(owner), Some(held)) =
            (&self.on_activate, owner.downcast_ref::<T>(), Self::held(snapshot))
        else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item(index) => {
                    let key = (self.key_of)(self.live(held, *index)?);
                    Some((*index, Self::act(make(owner, &key))))
                }
                Entry::Header(_) => None,
            })
            .collect()
    }

    fn look(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<RowLook> {
        let held = Self::held(snapshot)?;
        let Some(item) = self.live(held, item) else { return Some(RowLook::ended()) };
        let (owner, state) = (owner.downcast_ref::<T>()?, self.row_state.as_ref()?);
        state(owner, item)
    }

    fn reorders(&self) -> Option<bool> {
        self.reorder.as_ref().map(|(_, across)| *across)
    }

    fn reorder(&self, snapshot: &Snapshot, moved: &[usize], step: Step) -> Option<Act> {
        let (make, _) = self.reorder.as_ref()?;
        let held = Self::held(snapshot)?;
        let key = |index: usize| held.items.get(index).map(|item| (self.key_of)(item));
        let section = |section: usize| held.sections.get(section).cloned();
        let to = match step {
            Step::Before(index) => Place::Before(key(index)?),
            Step::EndOf(at) => Place::EndOf(section(at)?),
            Step::End => Place::End,
        };
        let keys = self.keys_at(held, moved.iter().copied());
        Some(Self::act(make(Move { keys, to })))
    }

    fn visible(
        &self,
        snapshot: &Snapshot,
        shown: Range<usize>,
        ahead: Range<usize>,
    ) -> Option<Act> {
        let make = self.on_visible.as_ref()?;
        let held = Self::held(snapshot)?;
        let visible = Visible::new(self.keys_at(held, shown), self.keys_at(held, ahead));
        Some(Self::act(make(visible)))
    }

    fn near_end(&self) -> Option<Act> {
        self.on_near_end.clone().map(Self::act)
    }

    fn folds(&self) -> Folds {
        let Some(sections) = self.sections.as_ref().filter(|sections| sections.collapsible) else {
            return Folds::Never;
        };
        match &sections.collapsed {
            Some((folded, _)) => Folds::App(folded.iter().cloned().map(ElementKey::new).collect()),
            None => Folds::Widget(
                sections.initially_collapsed.iter().cloned().map(ElementKey::new).collect(),
            ),
        }
    }

    fn folded(&self, snapshot: &Snapshot, folded: &[usize]) -> Option<Act> {
        let (_, make) = self.sections.as_ref()?.collapsed.as_ref()?;
        let held = Self::held(snapshot)?;
        let keys: Keys<S> =
            folded.iter().filter_map(|at| held.sections.get(*at).cloned()).collect();
        Some(Self::act(make(keys)))
    }

    fn empty(&self) -> Option<Rc<Node>> {
        self.empty.as_ref().map(|element| Rc::clone(&element.node))
    }

    fn aids(&self, owner: &dyn Any, snapshot: &Snapshot) -> Aids {
        let Some(owner) = owner.downcast_ref::<T>() else { return Aids::default() };
        let marks = self.aids.marks.as_ref().map_or_else(Vec::new, |marks| {
            marks(owner).into_iter().map(ScrollMark::erase).collect()
        });
        let sections = snapshot.sections.as_ref().map_or(0, |counts| counts.len());
        let names = if self.aids.section_index {
            (0..sections)
                .map(|section| {
                    let header = self.describe(owner, snapshot, Entry::Header(section));
                    // A header with no text is named by its number.
                    header
                        .and_then(|node| first_words(&node))
                        .unwrap_or_else(|| Text::data(&(section + 1).to_string()))
                })
                .collect()
        } else {
            Vec::new()
        };
        Aids { marks, names }
    }

    fn section_index(&self) -> bool {
        self.aids.section_index
    }

    fn sections_zoom(&self) -> bool {
        self.aids.sections_zoom
    }

    fn renames(&self) -> Option<&dyn Renames> {
        self.edit_row.as_ref().map(|edit| edit as &dyn Renames)
    }

    fn keys_of(&self, snapshot: &Snapshot, indices: &[usize]) -> Option<Rc<dyn Any>> {
        let held = Self::held(snapshot)?;
        Some(Rc::new(self.keys_at(held, indices.iter().copied())))
    }

    fn place_of(&self, snapshot: &Snapshot, spot: Spot) -> Option<PlaceAny> {
        Some(PlaceAny::of(self.place(Self::held(snapshot)?, spot)?))
    }

    fn empty_menu(&self) -> Option<MenuArg> {
        self.empty_menu.clone()
    }

    fn put(&self, snapshot: &Snapshot, moved: &[usize], spot: Spot) -> Option<Act> {
        let (make, _) = self.reorder.as_ref()?;
        let held = Self::held(snapshot)?;
        let to = self.place(held, spot)?;
        Some(Self::act(make(Move { keys: self.keys_at(held, moved.iter().copied()), to })))
    }

    fn indices_of_keys(&self, snapshot: &Snapshot, keys: &dyn Any) -> Vec<usize> {
        let (Some(held), Some(keys)) = (Self::held(snapshot), keys.downcast_ref::<Keys<K>>())
        else {
            return Vec::new();
        };
        let positions = self.positions(held);
        let mut indices: Vec<usize> =
            keys.iter().filter_map(|key| positions.get(key).copied()).collect();
        indices.sort_unstable();
        indices
    }

    fn springs(&self) -> bool {
        self.springs.is_some()
    }

    fn spring(&self, owner: &dyn Any, snapshot: &Snapshot, item: usize) -> Option<Act> {
        let (springs, owner) = (self.springs.as_ref()?, owner.downcast_ref::<T>()?);
        let key = (self.key_of)(self.live(Self::held(snapshot)?, item)?);
        springs(owner, &key).map(Self::act)
    }

    fn spring_back(&self) -> Option<Act> {
        self.spring_back.clone().map(Self::act)
    }

    fn drops_on_rows(&self) -> bool {
        self.drag.asks() || self.springs.is_some()
    }

    fn drops_in_order(&self) -> bool {
        self.drag.drops_in_order()
    }

    fn drags(&self) -> bool {
        self.drag.drags()
    }
}

/// Whether the `count` items of `items` are what `last` holds, in the
/// same order.
fn same_items<'a, I: PartialEq + 'a>(
    count: usize,
    items: impl Iterator<Item = &'a I>,
    last: &Keys<I>,
) -> bool {
    count == last.len() && items.eq(last.iter())
}
