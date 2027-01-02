// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `tree(roots, children, row)` and its options (section 13.3).
//!
//! The builder keeps the component's three methods and the options,
//! typed; [`IntoElement`] turns them into the same [`ListKind`] a list
//! makes, whose source hides the types from the window tree.

use std::fmt::Debug;
use std::hash::Hash;
use std::rc::Rc;

use crate::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
use crate::element::{Element, IntoElement, MadeAt};
use crate::layout::{Edge, ScrollOptions, ScrollPosition, Snap};
use crate::{Commands, Component, Keys, Text, Uses};

use super::super::arranging::Look;
use super::super::drag::Dragger;
use super::super::list::{List, Parts};
use super::super::marks::{AidsSource, ScrollMark};
use super::super::moves::Move;
use super::super::selecting::Selecting;
use super::super::selection::{Selection, SelectionChange};
use super::super::source::{Activate, IntoItems, Items, ItemsMethod, Source};
use super::super::ticks::{TickState, Ticks};
use super::super::visible::Visible;
use super::children::{ChildrenMethod, IntoTreeChildren, TreeAnswer};
use super::flatten::{Node, Shape};
use super::row::tree_row;
use super::source::{
    ChildrenFn, Describing, EmptyWords, Handoff, Kept, RootsFn, TreeSource, asked_branch,
};

/// A tree being described: `T` is the component whose methods it calls and
/// `K` its items' keys.
pub struct Tree<T: Component, K> {
    pub(super) source: TreeSource<T, T::Command, K>,
    scrolling: ScrollOptions,
    pub(super) look: Look,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows the items `roots` gives as a tree, with each item's children answered by `children` and
/// each item described by `row`. All three are methods of the component whose view shows the tree,
/// which DukUI calls for just the items that show.
///
/// `roots` returns a slice borrowed from the component or a [`Keys`], as a
/// list's `items` do. `children` takes an item's key and answers with a
/// [`TreeChildren`](super::TreeChildren), or with a slice or a `Keys` of the
/// children where it has them. `row` describes the item with that key; the
/// tree draws its arrow and moves it in by its level.
#[track_caller]
pub fn tree<T, K, M, N, R, E>(roots: M, children: N, row: R) -> Tree<T, K>
where
    T: Component,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
    M: for<'a> ItemsMethod<'a, T, K> + 'static,
    N: for<'a> ChildrenMethod<'a, T, K> + 'static,
    R: Fn(&T, &K) -> E + 'static,
    E: IntoElement<T::Command>,
{
    let roots = rooted(move |component: &T| roots.call(component).into_items());
    let row = move |component: &T, key: &K, around: Around<'_, T::Command>| {
        around(row(component, key).into_element())
    };
    Tree { made: MadeAt::here(), ..tree_of(Rc::new(roots), children, row) }
}

/// Puts around what the app shows of an item what a tree does: the item's
/// arrow, and the room of its level.
pub(in crate::collection) type Around<'a, C> = &'a dyn Fn(Element<C>) -> Element<C>;

/// A tree without options, whose `row` describes the row of an item and puts
/// what a tree has around the part of it that names the item.
pub(in crate::collection) fn tree_of<T, K, N>(
    roots: RootsFn<T, K>,
    children: N,
    row: impl Fn(&T, &K, Around<'_, T::Command>) -> Element<T::Command> + 'static,
) -> Tree<T, K>
where
    T: Component,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
    N: for<'a> ChildrenMethod<'a, T, K> + 'static,
{
    let children: ChildrenFn<T, K> = Rc::new(answering(move |component: &T, key: &K| {
        children.call(component, key).into_answer()
    }));
    // The list under the tree reads the items the tree walked, which its
    // source leaves here for the one call it makes of this function.
    let handoff: Handoff<K> = Rc::default();
    let walked = {
        let handoff = Rc::clone(&handoff);
        rooted(move |_: &T| Items::Shared(handoff.take().unwrap_or_default()))
    };
    let describing: Describing<K> = Rc::default();
    let empty_words: EmptyWords<T, K> = Rc::default();
    let row = {
        let (describing, children) = (Rc::clone(&describing), Rc::clone(&children));
        let empty_words = Rc::clone(&empty_words);
        move |component: &T, node: &Node<K>| {
            let ask = || Shape::of(&children(component, &node.key));
            let branch = asked_branch(node, &describing, ask);
            let empty = || empty_words.borrow().as_ref()?(component, &node.key);
            row(component, &node.key, &|content| tree_row(node, branch, content, empty))
        }
    };
    let inner = Source {
        items: Rc::new(walked),
        row: Rc::new(row),
        key_of: Rc::new(|node: &Node<K>| node.key.clone()),
        version: None,
        row_name: None,
        selection: None,
        selecting: Selecting::new(),
        ticks: None,
        single: false,
        letters_act: false,
        on_activate: None,
        on_middle: None,
        on_walk: None,
        sections: None,
        reorder: None,
        on_visible: None,
        on_near_end: None,
        empty: None,
        empty_menu: None,
        aids: AidsSource::default(),
        edit_row: None,
        row_state: None,
        springs: None,
        spring_back: None,
        on_zoom: None,
        drag: Dragger::default(),
        steady: false,
        order: Rc::default(),
    };
    let source = TreeSource {
        inner,
        roots,
        children,
        handoff,
        describing,
        empty_words,
        expansion: Kept::Widget,
        on_expand: None,
        reorder: None,
        version: None,
    };
    Tree {
        source,
        scrolling: ScrollOptions::default(),
        look: Look::default(),
        made: MadeAt::here(),
    }
}

/// `items`, as a function of every lifetime of the component's borrow.
fn rooted<T, K, F>(items: F) -> F
where
    F: for<'a> Fn(&'a T) -> Items<'a, K>,
{
    items
}

/// `children`, as a function of every lifetime of the component's borrow.
fn answering<T, K, F>(children: F) -> F
where
    F: for<'a> Fn(&'a T, &K) -> TreeAnswer<'a, K>,
{
    children
}

impl<T, K> Tree<T, K>
where
    T: Component,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    /// The items' version: while it and the items expanded stay as they
    /// are, DukUI keeps the items it walked and what `children` said of
    /// them, so a view that did not change the tree asks nothing again.
    /// The app bumps it whenever `roots` or an answer of `children`
    /// changes. Without it the tree walks its expanded items after every
    /// view.
    #[must_use]
    pub fn version(mut self, version: u64) -> Self {
        self.source.version = Some(version);
        self
    }

    /// The selection, which the app holds, and the command each change is
    /// sent in, for `run` to apply with `selection.apply(change)`. Shift
    /// extends through the rows as shown.
    #[must_use]
    pub fn selection(
        mut self,
        selection: &Selection<K>,
        make: impl Fn(SelectionChange<K>) -> T::Command + 'static,
    ) -> Self {
        self.source.inner.selection = Some((selection.clone(), Rc::new(make)));
        self
    }

    /// Puts a tick box at the start of each row, as a list's `.ticks`. A
    /// folder shows what the items without children under it say together,
    /// partly where they differ, and ticking it ticks them: the command has
    /// their keys, not the folder's. A folder that is empty or not loaded, or
    /// has more than 100,000 items under it, is ticked by its own key, which
    /// then stands for what is in it. A drag or a range over an open folder
    /// takes the rows it goes over and not the rest of the folder.
    #[must_use]
    pub fn ticks(
        mut self,
        state_of: impl Fn(&T, &K) -> TickState + 'static,
        make: impl Fn(Keys<K>, bool) -> T::Command + 'static,
    ) -> Self {
        self.source.inner.ticks = Some(Ticks::new(state_of, make));
        self
    }

    /// One row at a time is selected.
    #[must_use]
    pub fn single(mut self) -> Self {
        self.source.inner.single = true;
        self
    }

    /// Any rows may be selected, the default.
    #[must_use]
    pub fn multiple(mut self) -> Self {
        self.source.inner.single = false;
        self
    }

    /// The command Enter, a double-click and a tap send for an item, made
    /// from its key.
    #[must_use]
    pub fn on_activate<M>(mut self, make: impl Activate<T, K, T::Command, M>) -> Self {
        self.source.inner.on_activate = Some(make.into_activation());
        self
    }

    /// What shows while there are no items.
    #[must_use]
    pub fn empty(mut self, element: impl IntoElement<T::Command>) -> Self {
        self.source.inner.empty = Some(element.into_element());
        self
    }

    /// What an expanded item without children says under it, in place of
    /// "Empty": what the person can put there, say. `None` says "Empty".
    #[must_use]
    pub fn empty_item(self, words: impl Fn(&T, &K) -> Option<Text> + 'static) -> Self {
        *self.source.empty_words.borrow_mut() = Some(Box::new(words));
        self
    }

    /// While `loading`, shows `rows` rows of placeholder as the content of
    /// an empty collection, each a row's height and never more than fill
    /// the view (section 12). It comes after `.empty(..)`, which it
    /// replaces while `loading` is true; the screen reader finds one
    /// "Loading" node.
    #[must_use]
    pub fn placeholder_rows(self, loading: bool, rows: usize) -> Self {
        if loading { self.empty(crate::controls::placeholder::rows(rows)) } else { self }
    }

    /// The name a person finds an item by, where it is not its row's first
    /// text: typing to find searches the items shown by it.
    #[must_use]
    pub fn row_name<N: Into<Text>>(mut self, name: impl Fn(&T, &K) -> N + 'static) -> Self {
        self.source.inner.row_name =
            Some(Rc::new(move |component, node| name(component, &node.key).into()));
        self
    }

    /// Makes which items are expanded the app's state: `expanded` are, and
    /// `make` takes the new `Keys` when the person expands or collapses
    /// one, or expands all below one.
    #[must_use]
    pub fn expanded(
        mut self,
        expanded: &Keys<K>,
        make: impl Fn(Keys<K>) -> T::Command + 'static,
    ) -> Self {
        self.source.expansion = Kept::App(expanded.clone(), Rc::new(make));
        self
    }

    /// Sends the command `make` gives for an item whose children are
    /// loading, each time it is expanded, so the app starts loading them.
    /// It is not sent again while the answer stays `Loading` and the item
    /// stays expanded.
    #[must_use]
    pub fn on_expand(mut self, make: impl Fn(K) -> T::Command + 'static) -> Self {
        self.source.on_expand = Some(Rc::new(make));
        self
    }

    /// Lets the person move rows with Alt+Up and Alt+Down, and by dragging
    /// them between the others, as a list's `.reorder`; `make` gets each
    /// [`Move`]. By key, rows move past the row above or below as the tree
    /// shows it: `Place::Before` names the row they go in front of, and
    /// `Place::On` an expanded item they move into, as its first
    /// children. Dragged past the last row of a folder they go to its end,
    /// which is `Place::On` it too, and never under themselves.
    #[must_use]
    pub fn reorder(mut self, make: impl Fn(Move<K>) -> T::Command + 'static) -> Self {
        self.source.reorder = Some(Rc::new(make));
        self.source.inner.drag.reorder::<T, K>();
        self
    }

    /// Lets the person drag the rows, as a list's `.drag`.
    #[must_use]
    pub fn drag(mut self, method: impl Fn(&T, &Keys<K>) -> DragData + 'static) -> Self {
        self.source.inner.drag.drag(method);
        self
    }

    /// Takes drops of `kinds`, as a list's `.drop`: the data's
    /// `place::<K, ()>()` is `Place::On` a row (an item the dragged rows
    /// move into), `Before` a row or `End`.
    #[must_use]
    pub fn drop<G, F>(mut self, kinds: &[DataKind], make: F) -> Self
    where
        G: Commands,
        T::Command: Uses<G>,
        F: Fn(DropData) -> G + 'static,
    {
        self.source.inner.drag.drop::<T, G>(kinds, make);
        self
    }

    /// Asks which operation a drop at a place performs, as a list's
    /// `.accepts`; a refused drop onto a row is asked again between rows.
    /// A drag that rests on a collapsed branch for the system's spring
    /// time (600 ms, longer where the person's accessibility settings
    /// lengthen timeouts) expands it.
    #[must_use]
    pub fn accepts(
        mut self,
        method: impl Fn(&T, &DropOffer) -> Option<DropOperation> + 'static,
    ) -> Self {
        self.source.inner.drag.accepts::<T>(method);
        self
    }

    /// The operations the tree supports as a drop target, as a list's
    /// `.operations`.
    #[must_use]
    pub fn operations(mut self, operations: &[DropOperation]) -> Self {
        self.source.inner.drag.operations(operations);
        self
    }

    /// Sends what is in view when it settles, and at most four times a
    /// second while the tree scrolls.
    #[must_use]
    pub fn on_visible(mut self, make: impl Fn(Visible<K>) -> T::Command + 'static) -> Self {
        self.source.inner.on_visible = Some(Rc::new(make));
        self
    }

    /// Sends `command` once when the view comes within two screens of the
    /// end, and again only once more rows are shown or others have
    /// replaced them.
    #[must_use]
    pub fn on_near_end(mut self, command: T::Command) -> Self {
        self.source.inner.on_near_end = Some(command);
        self
    }

    /// Draws marks beside the scroll bar, as a list's `.marks`; a mark of an
    /// item that is not shown is not drawn.
    #[must_use]
    pub fn marks(mut self, marks: impl Fn(&T) -> Vec<ScrollMark<T::Command>> + 'static) -> Self {
        self.source.inner.aids.marks = Some(Rc::new(marks));
        self
    }

    /// Sends where the person has scrolled, as a scroll's `.on_scroll`
    /// does (section 11.6).
    #[must_use]
    pub fn on_scroll(mut self, make: impl Fn(ScrollPosition) -> T::Command + 'static) -> Self {
        self.scrolling.on_scroll(make);
        self
    }

    /// Keeps the tree at its end, or its start, as items come in, as long
    /// as the person is there.
    #[must_use]
    pub fn anchor(mut self, edge: Edge) -> Self {
        self.scrolling.anchor = Some(edge);
        self
    }

    /// Keeps the rows in their places while the person is busy with them, as
    /// a list's `.steady` does. What the person expands shows at once.
    #[must_use]
    pub fn steady(mut self) -> Self {
        self.source.inner.steady = true;
        self
    }

    /// Brings a coasting tree to rest with a row's start at its top, or a
    /// page at a time.
    #[must_use]
    pub fn snap(mut self, snap: Snap) -> Self {
        self.scrolling.snap = Some(snap);
        self
    }
}

impl<T, K> IntoElement<T::Command> for Tree<T, K>
where
    T: Component,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    fn into_element(self) -> Element<T::Command> {
        self.into_parts().element()
    }
}

impl<T, K> Tree<T, K>
where
    T: Component,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    /// The tree with the options that a list of its top items was given.
    pub(in crate::collection) fn with_options_of(mut self, list: List<T, K>) -> Tree<T, K> {
        let List { source: given, scrolling, look, made } = list;
        if given.reorder.is_some() {
            crate::log::bug(format_args!(
                "a table of a tree in the view of {} has `.reorder`, which only a tree has",
                std::any::type_name::<T>()
            ));
        }
        self.source.version = given.version;
        let inner = &mut self.source.inner;
        inner.row_name = given.row_name.map(|name| {
            let named = move |component: &T, node: &Node<K>| name(component, &node.key);
            Rc::new(named) as _
        });
        inner.row_state = given.row_state.map(|state| {
            let stated = move |component: &T, node: &Node<K>| state(component, &node.key);
            Rc::new(stated) as _
        });
        inner.selection = given.selection;
        inner.selecting = given.selecting;
        inner.ticks = given.ticks;
        inner.single = given.single;
        inner.letters_act = given.letters_act;
        inner.on_activate = given.on_activate;
        inner.on_middle = given.on_middle;
        inner.on_visible = given.on_visible;
        inner.on_near_end = given.on_near_end;
        inner.empty = given.empty;
        inner.empty_menu = given.empty_menu;
        inner.aids = given.aids;
        inner.edit_row = given.edit_row;
        inner.springs = given.springs;
        inner.spring_back = given.spring_back;
        inner.on_zoom = given.on_zoom;
        inner.drag = given.drag;
        inner.steady = given.steady;
        inner.order = given.order;
        Tree { scrolling, look, made, ..self }
    }

    /// The tree's source and how it scrolls, for a table that wraps them.
    pub(in crate::collection) fn into_parts(self) -> Parts {
        let Tree { source, scrolling, look, made } = self;
        let drag = source.inner.drag.clone();
        Parts { source: Rc::new(source), scrolling, look, drag, made }
    }
}
