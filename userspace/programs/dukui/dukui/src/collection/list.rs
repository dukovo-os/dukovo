// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `list(items, row)` and its options (section 13.1).
//!
//! The builder keeps the component's two methods and the options, typed;
//! [`IntoElement`] turns them into a [`ListKind`], whose source hides the
//! types from the window tree. The list's element has no children of its
//! own: the window host fills it with the rows in view and a screen around
//! them, described by `row`, before the view is shown.

use std::cell::Cell;
use std::collections::HashSet;
use std::hash::Hash;
use std::rc::Rc;

use crate::controls::menu::empty_menu_of;
use crate::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::layout::{Edge, ScrollOptions, ScrollPosition, Snap};
use crate::style::Outline;
use crate::widget::{AnyWidget, BuildCx};
use crate::{Commands, Component, Keys, Text, Uses};

use super::arranging::Look;
use super::drag::Dragger;
use super::entries::Entry;
use super::marks::{Aids, AidsSource, ScrollMark};
use super::moves::Move;
use super::row_edit::row_edit;
use super::selecting::Selecting;
use super::selection::{Selection, SelectionChange};
use super::source::{
    Activate, IntoItems, IntoSections, Items, ItemsMethod, ListSource, SectionsMethod,
    SectionsSource, Snapshot, Source,
};
use super::steady::Pictures;
use super::ticks::{TickState, Ticked, Ticks};
use super::visible::Visible;
use super::widget::{EntryKey, ListWidget};

/// A list being described: `T` is the component whose methods it calls,
/// `I` its items, `K` their keys (the items themselves, unless
/// `.key_by` says otherwise) and `S` its sections' keys.
pub struct List<T: Component, I, K = I, S = ()> {
    pub(super) source: Source<T, T::Command, I, K, S>,
    pub(super) scrolling: ScrollOptions,
    pub(super) look: Look,
    /// Where the app's code made it.
    pub(super) made: MadeAt,
}

/// Shows the items `items` gives as a list, each as `row` describes it. Both are methods of the
/// component whose view shows the list, which DukUI calls for just the rows that come into view,
/// without calling `view` again.
///
/// `items` returns a slice borrowed from the component or a [`Keys`];
/// when it is the same `Keys` as last time, nothing changed.
#[track_caller]
pub fn list<T, I, M, R, E>(items: M, row: R) -> List<T, I>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    M: for<'a> ItemsMethod<'a, T, I> + 'static,
    R: Fn(&T, &I) -> E + 'static,
    E: IntoElement<T::Command>,
{
    let items = higher_ranked(move |component: &T| items.call(component).into_items());
    let source = Source {
        items: Rc::new(items),
        row: Rc::new(move |component: &T, item: &I| row(component, item).into_element()),
        key_of: Rc::new(I::clone),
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
    List {
        source,
        scrolling: ScrollOptions::default(),
        look: Look::default(),
        made: MadeAt::here(),
    }
}

/// What a table or a grid list takes of the list it is made of.
pub(super) struct Parts {
    pub(super) source: Rc<dyn ListSource>,
    pub(super) scrolling: ScrollOptions,
    pub(super) look: Look,
    pub(super) drag: Dragger,
    /// Where the app's code made the list.
    pub(super) made: MadeAt,
}

/// `items`, as a function of every lifetime of the component's borrow.
fn higher_ranked<T, I, F>(items: F) -> F
where
    F: for<'a> Fn(&'a T) -> Items<'a, I>,
{
    items
}

/// `sections`, as a function of every lifetime of the component's borrow.
fn higher_ranked_sections<T, S, F>(sections: F) -> F
where
    F: for<'a> Fn(&'a T) -> Vec<(S, usize)>,
{
    sections
}

impl<T: Component, I, K, S> List<T, I, K, S> {
    /// Keys the items by `key_of`, for items that are not keys themselves:
    /// `.key_by(|note: &Note| note.id)`. It comes before the options that
    /// name keys (`.selection`, `.on_activate`, `.reorder`, `.on_visible`,
    /// `.edit_row`, `.drag`, `.spring_loaded`), which it would drop.
    #[must_use]
    pub fn key_by<K2>(self, key_of: impl Fn(&I) -> K2 + 'static) -> List<T, I, K2, S> {
        let Source {
            items,
            row,
            version,
            row_name,
            selecting,
            sections,
            on_near_end,
            empty,
            empty_menu,
            aids,
            row_state,
            on_zoom,
            steady,
            order,
            ..
        } = self.source;
        if self.source.selection.is_some()
            || self.source.on_activate.is_some()
            || self.source.reorder.is_some()
            || self.source.on_visible.is_some()
            || self.source.edit_row.is_some()
            || self.source.springs.is_some()
            || self.source.drag.drags()
            || self.source.ticks.is_some()
        {
            crate::log::bug(format_args!(
                "a list in the view of {} has `.key_by` after an option that names its keys, \
                 which it drops; `.key_by` comes first",
                std::any::type_name::<T>()
            ));
        }
        let source = Source {
            items,
            row,
            key_of: Rc::new(key_of),
            version,
            row_name,
            selection: None,
            selecting,
            ticks: None,
            single: self.source.single,
            letters_act: self.source.letters_act,
            on_activate: None,
            on_middle: None,
            on_walk: None,
            sections,
            reorder: None,
            on_visible: None,
            on_near_end,
            empty,
            empty_menu,
            aids,
            edit_row: None,
            row_state,
            springs: None,
            spring_back: None,
            on_zoom,
            drag: Dragger::default(),
            steady,
            order,
        };
        List { source, scrolling: self.scrolling, look: self.look, made: self.made }
    }
}

impl<T, I, K, S> List<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
{
    /// Tells the app of a bug when `option`, one that folds sections, comes
    /// with no `.sections` before it, which leaves it nothing to fold.
    pub(super) fn needs_sections(&self, option: &str) {
        if self.source.sections.is_none() {
            crate::log::bug(format_args!(
                "a list in the view of {} has `.{option}` but no `.sections` before it",
                std::any::type_name::<T>()
            ));
        }
    }

    /// The list's source and how it scrolls, for a table or a grid that
    /// wraps them.
    pub(super) fn into_parts(self) -> Parts {
        Parts {
            drag: self.source.drag.clone(),
            source: Rc::new(self.source),
            scrolling: self.scrolling,
            look: self.look,
            made: self.made,
        }
    }

    /// Puts a tick box at the start of each row and each section's header,
    /// which marks what an act is to take, such as the files of a commit or
    /// the messages to send again. `state_of`, a method of the component,
    /// says for a key whether it is off, partly or on; a header shows what
    /// its items say together. The app keeps the ticks: `make` gives the
    /// command with the keys and the state they are to have, on where they
    /// were partly on.
    ///
    /// A press on a box ticks, and a drag over boxes goes on with it; Shift
    /// and a press tick the rows from the last box pressed. Both take the
    /// rows they go over, and no header's whole section unless the section is
    /// folded. Space ticks the keyboard's row, or every chosen row where it
    /// is one of them. A box leaves the selection as it is; `.selecting`'s
    /// check boxes do not show beside these, and a busy row's box stays as it
    /// is. While `command_state` refuses the command for no keys at all, the
    /// boxes are dim, and who presses one hears why.
    ///
    /// `state_of` is asked at each view for the rows near the view, and for
    /// those of a section whose header is there until two of them differ, so
    /// it looks a key up and does no work of its own. It comes after
    /// `.key_by`.
    #[must_use]
    pub fn ticks(
        mut self,
        state_of: impl Fn(&T, &K) -> TickState + 'static,
        make: impl Fn(Keys<K>, bool) -> T::Command + 'static,
    ) -> Self {
        self.source.ticks = Some(Ticks::new(state_of, make));
        self
    }

    /// Lets the person drag the rows: `method`, a method of the component,
    /// gives what the drag carries from the keys of the rows dragged, the
    /// selection when the pressed row is in it and that row alone when it
    /// is not (section 16.4). A press on no row, as on a section's header,
    /// starts no drag.
    #[must_use]
    pub fn drag(mut self, method: impl Fn(&T, &Keys<K>) -> DragData + 'static) -> Self {
        self.source.drag.drag(method);
        self
    }

    /// Takes drops of `kinds`: a drop that lands sends `make`'s command
    /// with the data, whose `place::<K, S>()` is where in the list it went
    /// (a `Place::Before` a row, `EndOf` a section or `End` between rows,
    /// and `On` a row that `.accepts` took a drop onto).
    #[must_use]
    pub fn drop<G, F>(mut self, kinds: &[DataKind], make: F) -> Self
    where
        G: Commands,
        T::Command: Uses<G>,
        F: Fn(DropData) -> G + 'static,
    {
        self.source.drag.drop::<T, G>(kinds, make);
        self
    }

    /// Asks `method`, a method of the component, while a drag is over the
    /// list, which operation a drop at the place the offer names
    /// (`offer.place::<K, S>()`) performs: the one the offer proposes,
    /// another both sides allow, or none for "not here". A list that asks
    /// offers the middle half of a row as `Place::On` it, as onto a
    /// folder; where the answer for that is none, the place between rows
    /// nearest the pointer is offered instead.
    #[must_use]
    pub fn accepts(
        mut self,
        method: impl Fn(&T, &DropOffer) -> Option<DropOperation> + 'static,
    ) -> Self {
        self.source.drag.accepts::<T>(method);
        self
    }

    /// Takes a drop onto a row or onto the list as a whole, never between
    /// two rows, for a list whose order is not the person's, as files by
    /// name are. A row takes it over all its height where `.accepts` says
    /// so; else, and beside the rows, it goes to `Place::End` and the
    /// whole list is outlined.
    #[must_use]
    pub fn unordered_drops(mut self) -> Self {
        self.source.drag.unordered();
        self
    }

    /// The operations the list supports as a drop target; all three when
    /// not given.
    #[must_use]
    pub fn operations(mut self, operations: &[DropOperation]) -> Self {
        self.source.drag.operations(operations);
        self
    }

    /// The items' version: DukUI compares the items with the last ones
    /// only when it moves, so a slice of a million keys costs nothing in a
    /// view where it did not change. The app bumps it whenever its list
    /// changes.
    #[must_use]
    pub fn version(mut self, version: u64) -> Self {
        self.source.version = Some(version);
        self
    }

    /// The selection, which the app holds, and the command each change is
    /// sent in, for `run` to apply with `selection.apply(change)`.
    #[must_use]
    pub fn selection(
        mut self,
        selection: &Selection<K>,
        make: impl Fn(SelectionChange<K>) -> T::Command + 'static,
    ) -> Self {
        self.source.selection = Some((selection.clone(), Rc::new(make)));
        self
    }

    /// One row at a time is selected.
    #[must_use]
    pub fn single(mut self) -> Self {
        self.source.single = true;
        self
    }

    /// Any rows may be selected, the default.
    #[must_use]
    pub fn multiple(mut self) -> Self {
        self.source.single = false;
        self
    }

    /// The command Enter, a double-click and a tap send for a row. `make`
    /// is a variant's name (`NotesCommand::Open`), a `move` closure that
    /// owns what it uses, or a method of the component
    /// (`Self::open_command`, a function of `&self` and the key `&K`), which
    /// DukUI calls with the component as the last view left it.
    #[must_use]
    pub fn on_activate<M>(mut self, make: impl Activate<T, K, T::Command, M>) -> Self {
        self.source.on_activate = Some(make.into_activation());
        self
    }

    /// Lets the person rename an item in place. F2, the standard Rename,
    /// a click on the text of a selected row after a pause, and
    /// `cx.edit_row` put a field over the row's first text, holding the
    /// name `text_of` gives for the item's key with all of it selected.
    /// Enter, a click outside it and the focus leaving it send the command
    /// `make` gives for the key and the text typed, once, unless the text
    /// is the name; Escape drops the draft. While `command_state` refuses
    /// the command, the field stays open with the reason under it.
    /// `text_of` is a method of the component (`Self::title_of`) or a
    /// closure of it and the key.
    #[must_use]
    pub fn edit_row<N: Into<Text>>(
        self,
        text_of: impl Fn(&T, &K) -> N + 'static,
        make: impl Fn(K, String) -> T::Command + 'static,
    ) -> Self {
        self.edit_row_with(row_edit(text_of, make))
    }

    /// What shows while there are no items.
    #[must_use]
    pub fn empty(mut self, element: impl IntoElement<T::Command>) -> Self {
        // Keyed, as the rows are that it takes the place of.
        let element = element.into_element();
        let keyed = element.node.key.is_some();
        self.source.empty = Some(if keyed { element } else { element.key("empty") });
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

    /// The name a person finds a row by, where it is not the row's first
    /// text: typing to find then searches every item by it, which is cheap
    /// as it builds no row.
    #[must_use]
    pub fn row_name<N: Into<Text>>(mut self, name: impl Fn(&T, &I) -> N + 'static) -> Self {
        self.source.row_name = Some(Rc::new(move |component, item| name(component, item).into()));
        self
    }

    /// Leaves the letters typed in it to the window's shortcuts, and finds no
    /// row by them: for a list whose chosen row a single letter does
    /// something with, as a mail's or a picture's to keep or not.
    #[must_use]
    pub fn letters_act(mut self) -> Self {
        self.source.letters_act = true;
        self
    }

    /// Groups the items into sections: `sections` gives each section's key
    /// and how many of the items, in order, are its, and `header`
    /// describes a section's header. It comes before the options that name
    /// sections (`.collapsible`, `.initially_collapsed`, `.collapsed`,
    /// `.reorder`): it drops a `.reorder` given before it.
    #[must_use]
    pub fn sections<S2, M, H, E>(self, sections: M, header: H) -> List<T, I, K, S2>
    where
        S2: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
        M: for<'a> SectionsMethod<'a, T, S2> + 'static,
        H: Fn(&T, &S2) -> E + 'static,
        E: IntoElement<T::Command>,
    {
        if self.source.reorder.is_some() {
            crate::log::bug(format_args!(
                "a list in the view of {} has `.reorder` before `.sections`, which drops it; \
                 `.sections` comes first",
                std::any::type_name::<T>()
            ));
        }
        let sections =
            higher_ranked_sections(move |component: &T| sections.call(component).into_sections());
        let mut drag = self.source.drag;
        drag.keep_order();
        let source = Source {
            items: self.source.items,
            row: self.source.row,
            key_of: self.source.key_of,
            version: self.source.version,
            row_name: self.source.row_name,
            selection: self.source.selection,
            selecting: self.source.selecting,
            ticks: self.source.ticks,
            single: self.source.single,
            letters_act: self.source.letters_act,
            on_activate: self.source.on_activate,
            on_middle: self.source.on_middle,
            on_walk: self.source.on_walk,
            sections: Some(SectionsSource {
                sections: Rc::new(sections),
                header: Rc::new(move |component, section| {
                    header(component, section).into_element()
                }),
                collapsible: false,
                initially_collapsed: Vec::new(),
                collapsed: None,
            }),
            reorder: None,
            on_visible: self.source.on_visible,
            on_near_end: self.source.on_near_end,
            empty: self.source.empty,
            empty_menu: self.source.empty_menu,
            aids: self.source.aids,
            edit_row: self.source.edit_row,
            row_state: self.source.row_state,
            springs: self.source.springs,
            spring_back: self.source.spring_back,
            on_zoom: self.source.on_zoom,
            drag,
            steady: self.source.steady,
            order: self.source.order,
        };
        List { source, scrolling: self.scrolling, look: self.look, made: self.made }
    }

    /// Lets the person fold a section by its header, with the arrow keys
    /// or a click. It comes after `.sections`.
    #[must_use]
    pub fn collapsible(mut self) -> Self {
        self.needs_sections("collapsible()");
        if let Some(sections) = &mut self.source.sections {
            sections.collapsible = true;
        }
        self
    }

    /// Folds these sections at first, while the widget keeps which are
    /// folded. It comes after `.sections`.
    #[must_use]
    pub fn initially_collapsed(mut self, sections: impl IntoIterator<Item = S>) -> Self {
        self.needs_sections("initially_collapsed");
        if let Some(kept) = &mut self.source.sections {
            kept.initially_collapsed = sections.into_iter().collect();
        }
        self
    }

    /// Makes which sections are folded the app's state: `folded` are, and
    /// `make` takes the new keys when the person folds or unfolds one. It
    /// comes after `.sections`.
    #[must_use]
    pub fn collapsed(
        mut self,
        folded: &Keys<S>,
        make: impl Fn(Keys<S>) -> T::Command + 'static,
    ) -> Self {
        self.needs_sections("collapsed");
        if let Some(sections) = &mut self.source.sections {
            sections.collapsed = Some((folded.clone(), Rc::new(make)));
        }
        self
    }

    /// Lets the person move rows, within their section in a list with
    /// sections, with Alt+Up and Alt+Down and by dragging them between the
    /// others; `make` gets each [`Move`]. The rows need no `.drag` for it.
    /// With one, a drag that ends between the rows of its own list sends
    /// the move and nothing else, and its `on_done` hears that nothing was
    /// dropped.
    #[must_use]
    pub fn reorder(mut self, make: impl Fn(Move<K, S>) -> T::Command + 'static) -> Self {
        let across = self.source.reorder.as_ref().is_some_and(|(_, across)| *across);
        self.source.reorder = Some((Rc::new(make), across));
        self.source.drag.reorder::<T, K>();
        self
    }

    /// Lets `.reorder`'s moves cross sections: Alt+Up at a section's top
    /// moves the rows to the end of the section above, and rows are dragged
    /// from one to another. It comes after `.reorder`.
    #[must_use]
    pub fn reorder_across_sections(mut self) -> Self {
        let Some((_, across)) = &mut self.source.reorder else {
            crate::log::bug(format_args!(
                "a list in the view of {} has `.reorder_across_sections()` but no `.reorder` \
                 before it",
                std::any::type_name::<T>()
            ));
            return self;
        };
        *across = true;
        self
    }

    /// Sends what is in view when it settles, and at most four times a
    /// second while the list scrolls.
    #[must_use]
    pub fn on_visible(mut self, make: impl Fn(Visible<K>) -> T::Command + 'static) -> Self {
        self.source.on_visible = Some(Rc::new(make));
        self
    }

    /// Sends `command` once when the view comes within two screens of the
    /// end, and again only once more items have arrived or others
    /// have replaced them.
    #[must_use]
    pub fn on_near_end(mut self, command: T::Command) -> Self {
        self.source.on_near_end = Some(command);
        self
    }

    /// Draws marks beside the scroll bar where something lies in the list,
    /// as an editor marks search matches and errors (section 11.6): `marks`
    /// is a method of the component that gives its [`ScrollMark`]s, each a
    /// place (a fraction, an item's key or a position), what it marks, and
    /// the command a click on it sends after scrolling to it. A mark whose
    /// item left the list is not drawn. While the thumb is dragged, the
    /// label of the place it is at shows beside it, and the reader hears a
    /// menu of the scroll bar that counts the marks by kind.
    #[must_use]
    pub fn marks(mut self, marks: impl Fn(&T) -> Vec<ScrollMark<T::Command>> + 'static) -> Self {
        self.source.aids.marks = Some(Rc::new(marks));
        self
    }

    /// Shows a strip of the sections' short names at the list's end edge:
    /// pressing or dragging along it jumps to a section, and the keyboard
    /// reaches it as a list of links after the list. A section's name is
    /// the first text of its header, shown whole when it is short and by
    /// its first character when it is not. It comes after `.sections`,
    /// and does nothing without them.
    #[must_use]
    pub fn section_index(mut self) -> Self {
        if self.source.sections.is_none() {
            crate::log::bug(format_args!(
                "a list in the view of {} has `.section_index()` but no `.sections`",
                std::any::type_name::<T>()
            ));
        }
        self.source.aids.section_index = true;
        self
    }

    /// Lets the person zoom out, with Zoom Out (Ctrl+Minus), to see only
    /// the sections' headers as a grid, and pick one to zoom back in at.
    #[must_use]
    pub fn sections_zoom(mut self) -> Self {
        if self.source.sections.is_none() {
            crate::log::bug(format_args!(
                "a list in the view of {} has `.sections_zoom()` but no `.sections`",
                std::any::type_name::<T>()
            ));
        }
        self.source.aids.sections_zoom = true;
        self
    }

    /// Sends where the person has scrolled, as a scroll's `.on_scroll`
    /// does (section 11.6).
    #[must_use]
    pub fn on_scroll(mut self, make: impl Fn(ScrollPosition) -> T::Command + 'static) -> Self {
        self.scrolling.on_scroll(make);
        self
    }

    /// Keeps the list at its end as items come in, as long as the
    /// person is there, as a chat or a log does. With `Edge::Top` it stays
    /// at its first row instead, whichever that is by then, as a list that
    /// is sorted while it shows does.
    #[must_use]
    pub fn anchor(mut self, edge: Edge) -> Self {
        self.scrolling.anchor = Some(edge);
        self
    }

    /// Says what came at the end the list is kept at by [`List::anchor`],
    /// which is the last row unless that names another edge: a log's
    /// `.tells_new(|lines| t!("log-new", count = lines))`.
    ///
    /// While the person is at that end the rows follow it, and a screen
    /// reader says `words` of what came, at most every ten seconds. Once
    /// the person scrolled away the rows stay where they are, and a button
    /// over them shows `words` of how many wait. A press on it goes to the
    /// end, as the End key does.
    #[must_use]
    pub fn tells_new(mut self, words: impl Fn(usize) -> Text + 'static) -> Self {
        self.scrolling.anchor.get_or_insert(Edge::Bottom);
        self.scrolling.tells_new = Some(Rc::new(words));
        self
    }

    /// Keeps the rows in their places while the person is busy with them,
    /// for a list whose order changes by itself, as one of programs by what
    /// they use does: while the pointer is over the rows, for a few seconds
    /// after a key moved the chosen row or a finger was on one, while a menu
    /// of a row is open or a drag runs. In a window without the keyboard a
    /// pointer that lies still holds them for a few seconds as well. What the
    /// rows show goes on changing; the row of an item that is gone stays,
    /// faint, and takes nothing; and items that came wait. Then the rows
    /// glide to the places that the app's order gives them.
    #[must_use]
    pub fn steady(mut self) -> Self {
        self.source.steady = true;
        self
    }

    /// Brings a coasting list to rest with a row's start at its top, or a
    /// page at a time.
    #[must_use]
    pub fn snap(mut self, snap: Snap) -> Self {
        self.scrolling.snap = Some(snap);
        self
    }
}

impl<T, I, K, S> IntoElement<T::Command> for List<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + std::fmt::Debug + Send + Sync + 'static,
{
    fn into_element(self) -> Element<T::Command> {
        self.into_parts().element()
    }
}

impl Parts {
    /// The element of a list of these parts, for the window host to fill.
    pub(super) fn element<C>(self) -> Element<C> {
        self.element_in(|list| list)
    }

    /// The same where `whole` puts the list into the element that is the
    /// collection, as a table does under its header. The menu of the empty
    /// part is around all of it, so that who looks into the collection for
    /// its list finds that.
    pub(super) fn element_in<C>(self, whole: impl FnOnce(Element<C>) -> Element<C>) -> Element<C> {
        let Parts { source, scrolling, look, drag, made } = self;
        // A collection of things to arrange draws its ring inside its edges
        // (`paint_own_ring`).
        let own_ring = source.selecting().draws_frames();
        let empty_menu = source.empty_menu().map(|menu| (menu, Rc::new(Cell::new(false))));
        let on_nothing = empty_menu.as_ref().map(|(_, on_nothing)| Rc::clone(on_nothing));
        let kind = ListKind { source, scrolling, look, on_nothing, filled: None };
        let element = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
            .made(made)
            .modified(|modifiers| {
                modifiers.clip = Some(Outline::Rect);
                modifiers.own_ring = own_ring;
            });
        let element = whole(drag.apply(element));
        match empty_menu {
            Some((menu, on_nothing)) => empty_menu_of(element, menu, on_nothing),
            None => element,
        }
    }
}

/// A list's element: its source, and what the window host filled it with.
#[derive(Clone)]
pub(crate) struct ListKind {
    pub(crate) source: Rc<dyn ListSource>,
    pub(crate) scrolling: ScrollOptions,
    pub(crate) look: Look,
    /// Where it says of each press of the secondary button whether that was
    /// on no item, for `.empty_menu`.
    pub(crate) on_nothing: Option<Rc<Cell<bool>>>,
    pub(crate) filled: Option<Filled>,
}

/// What the window host read and described into a list's element: its
/// items, and the entry each child shows, in order.
#[derive(Clone)]
pub(crate) struct Filled {
    pub(crate) snapshot: Snapshot,
    pub(crate) entries: Vec<Entry>,
    /// What the scroll aids read with the items, when the host read the
    /// items anew.
    pub(crate) aids: Option<Rc<Aids>>,
    /// The commands `.on_activate` made for the items among the entries,
    /// by item, when it was given a method of the component.
    pub(crate) activations: Vec<(usize, Act)>,
    /// Which of the items among the entries are busy.
    pub(crate) busy: HashSet<usize>,
    /// The rows as they were described, in a list whose rows hold still.
    pub(crate) pictures: Rc<Pictures>,
    /// Where each entry's first text is, from its row's wrapper down, in a
    /// list that renames its rows (`.edit_row`): a click there after a
    /// pause renames the row.
    pub(crate) texts: Vec<Vec<Option<Vec<usize>>>>,
    /// What the app says of the rows' tick boxes.
    pub(crate) ticked: Rc<Ticked>,
}

impl ListKind {
    /// What `children`, the list's rows, show: each item's key, or its
    /// section's of a header, and where the element that shows it is below
    /// the list. A grid's row shows an item in each of its cells.
    pub(crate) fn items_in(&self, children: &[Rc<Node>]) -> Vec<(Vec<usize>, EntryKey)> {
        let Some(Filled { snapshot, entries, .. }) = &self.filled else { return Vec::new() };
        let source = &self.source;
        let mut items = Vec::new();
        for (child, (entry, row)) in entries.iter().zip(children).enumerate() {
            let at = match *entry {
                Entry::Item(at) => at,
                Entry::Header(section) => {
                    let key = source.section_key(snapshot, section);
                    items.extend(key.map(|key| (vec![child], EntryKey::Header(key))));
                    continue;
                }
            };
            let key_of = |cell| {
                EntryKey::Item(source.item_key(snapshot, source.item_of(snapshot, at, cell)))
            };
            match row.children.first() {
                Some(cells) if source.grid().is_some() => items
                    .extend((0..cells.children.len()).map(|at| (vec![child, 0, at], key_of(at)))),
                _ => items.push((vec![child], key_of(0))),
            }
        }
        items
    }
}

impl ElementKind for ListKind {
    fn name(&self) -> &'static str {
        "list"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ListWidget::new(self))
    }
}
