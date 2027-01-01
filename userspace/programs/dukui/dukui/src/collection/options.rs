// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The options of a [`List`](super::List) that a table and a grid list
//! hand on to the list they are made of (section 13.1 of the design).
//!
//! Each builder keeps the list it wraps in a field `list`, and the macro
//! writes its methods, which call the list's and carry the builder's other
//! fields along, so a table and a grid list take `.selection`, `.sections`
//! and the rest as a list takes them.

/// Writes the options of a list for `$builder`, a struct of three type
/// parameters `<T, I, K, S>` with a field `list: List<T, I, K, S>` and the
/// other fields `$extra`, each of which moves to the builder the option
/// returns.
macro_rules! list_options {
    ($builder:ident { $($extra:ident),* }) => {
        impl<T: $crate::Component, I, K, S> $builder<T, I, K, S> {
            /// Keys the items by `key_of`, as a list's `.key_by` does.
            #[must_use]
            pub fn key_by<K2>(self, key_of: impl Fn(&I) -> K2 + 'static) -> $builder<T, I, K2, S>
            where
                K2: ::std::hash::Hash + Eq + Clone + ::std::fmt::Debug + Send + Sync + 'static,
            {
                $builder { list: self.list.key_by(key_of), $($extra: self.$extra),* }
            }
        }

        impl<T, I, K, S> $builder<T, I, K, S>
        where
            T: $crate::Component,
            I: Clone + PartialEq + 'static,
            K: ::std::hash::Hash + Eq + Clone + ::std::fmt::Debug + Send + Sync + 'static,
            S: ::std::hash::Hash + Eq + Clone + ::std::fmt::Debug + Send + Sync + 'static,
        {
            /// The items' version, as a list's `.version`.
            #[must_use]
            pub fn version(self, version: u64) -> $builder<T, I, K, S> {
                $builder { list: self.list.version(version), $($extra: self.$extra),* }
            }

            /// The selection the app holds, and the command each change is
            /// sent in, as a list's `.selection`.
            #[must_use]
            pub fn selection(
                self,
                selection: &$crate::Selection<K>,
                make: impl Fn($crate::SelectionChange<K>) -> T::Command + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.selection(selection, make), $($extra: self.$extra),* }
            }

            /// One item at a time is selected.
            #[must_use]
            pub fn single(self) -> $builder<T, I, K, S> {
                $builder { list: self.list.single(), $($extra: self.$extra),* }
            }

            /// Any items may be selected, the default.
            #[must_use]
            pub fn multiple(self) -> $builder<T, I, K, S> {
                $builder { list: self.list.multiple(), $($extra: self.$extra),* }
            }

            /// The command Enter, a double-click and a tap send for an
            /// item.
            #[must_use]
            pub fn on_activate<M>(
                self,
                make: impl $crate::collection::Activate<T, K, T::Command, M>,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.on_activate(make), $($extra: self.$extra),* }
            }

            /// What shows while there are no items.
            #[must_use]
            pub fn empty(
                self,
                element: impl $crate::IntoElement<T::Command>,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.empty(element), $($extra: self.$extra),* }
            }

            /// While `loading`, shows `rows` rows of placeholder as the content of
            /// an empty collection, each a row's height and never more than fill
            /// the view (section 12). It comes after `.empty(..)`, which it
            /// replaces while `loading` is true; the screen reader finds one
            /// "Loading" node.
            #[must_use]
            pub fn placeholder_rows(self, loading: bool, rows: usize) -> $builder<T, I, K, S> {
                $builder { list: self.list.placeholder_rows(loading, rows), $($extra: self.$extra),* }
            }

            /// Groups the items into sections, as a list's `.sections`.
            #[must_use]
            pub fn sections<S2, M, H, E>(self, sections: M, header: H) -> $builder<T, I, K, S2>
            where
                S2: ::std::hash::Hash + Eq + Clone + ::std::fmt::Debug + Send + Sync + 'static,
                M: for<'a> $crate::SectionsMethod<'a, T, S2> + 'static,
                H: Fn(&T, &S2) -> E + 'static,
                E: $crate::IntoElement<T::Command>,
            {
                $builder { list: self.list.sections(sections, header), $($extra: self.$extra),* }
            }

            /// Lets the person fold a section by its header.
            #[must_use]
            pub fn collapsible(self) -> $builder<T, I, K, S> {
                $builder { list: self.list.collapsible(), $($extra: self.$extra),* }
            }

            /// Folds these sections at first.
            #[must_use]
            pub fn initially_collapsed(
                self,
                sections: impl IntoIterator<Item = S>,
            ) -> $builder<T, I, K, S> {
                $builder {
                    list: self.list.initially_collapsed(sections),
                    $($extra: self.$extra),*
                }
            }

            /// Makes which sections are folded the app's state.
            #[must_use]
            pub fn collapsed(
                self,
                folded: &$crate::Keys<S>,
                make: impl Fn($crate::Keys<S>) -> T::Command + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.collapsed(folded, make), $($extra: self.$extra),* }
            }

            /// Sends what is in view when it settles, as a list's
            /// `.on_visible`.
            #[must_use]
            pub fn on_visible(
                self,
                make: impl Fn($crate::Visible<K>) -> T::Command + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.on_visible(make), $($extra: self.$extra),* }
            }

            /// Sends `command` once when the view comes near the end.
            #[must_use]
            pub fn on_near_end(self, command: T::Command) -> $builder<T, I, K, S> {
                $builder { list: self.list.on_near_end(command), $($extra: self.$extra),* }
            }

            /// Draws marks beside the scroll bar, as a list's `.marks`.
            #[must_use]
            pub fn marks(
                self,
                marks: impl Fn(&T) -> Vec<$crate::ScrollMark<T::Command>> + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.marks(marks), $($extra: self.$extra),* }
            }

            /// Shows a strip of the sections' names, as a list's
            /// `.section_index`.
            #[must_use]
            pub fn section_index(self) -> $builder<T, I, K, S> {
                $builder { list: self.list.section_index(), $($extra: self.$extra),* }
            }

            /// Lets the person zoom out to the sections, as a list's
            /// `.sections_zoom`.
            #[must_use]
            pub fn sections_zoom(self) -> $builder<T, I, K, S> {
                $builder { list: self.list.sections_zoom(), $($extra: self.$extra),* }
            }

            /// Sends where the person has scrolled.
            #[must_use]
            pub fn on_scroll(
                self,
                make: impl Fn($crate::layout::ScrollPosition) -> T::Command + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.on_scroll(make), $($extra: self.$extra),* }
            }

            /// Keeps the list at its end, or its start, as items come in
            /// or are sorted.
            #[must_use]
            pub fn anchor(self, edge: $crate::layout::Edge) -> $builder<T, I, K, S> {
                $builder { list: self.list.anchor(edge), $($extra: self.$extra),* }
            }

            /// Says what came at the end the rows are kept at, as a list's
            /// `.tells_new`.
            #[must_use]
            pub fn tells_new(
                self,
                words: impl Fn(usize) -> $crate::Text + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.tells_new(words), $($extra: self.$extra),* }
            }

            /// Lets the person drag the rows, as a list's `.drag`.
            #[must_use]
            pub fn drag(
                self,
                method: impl Fn(&T, &$crate::Keys<K>) -> $crate::drag::DragData + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.drag(method), $($extra: self.$extra),* }
            }

            /// Takes drops of `kinds`, as a list's `.drop`.
            #[must_use]
            pub fn drop<G, F>(self, kinds: &[$crate::drag::DataKind], make: F) -> $builder<T, I, K, S>
            where
                G: $crate::Commands,
                T::Command: $crate::Uses<G>,
                F: Fn($crate::drag::DropData) -> G + 'static,
            {
                $builder { list: self.list.drop(kinds, make), $($extra: self.$extra),* }
            }

            /// Asks which operation a drop at a place performs, as a
            /// list's `.accepts`.
            #[must_use]
            pub fn accepts(
                self,
                method: impl Fn(&T, &$crate::drag::DropOffer) -> Option<$crate::drag::DropOperation>
                    + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.accepts(method), $($extra: self.$extra),* }
            }

            /// Takes a drop onto an item or onto the whole, never between
            /// two, as a list's `.unordered_drops`.
            #[must_use]
            pub fn unordered_drops(self) -> $builder<T, I, K, S> {
                $builder { list: self.list.unordered_drops(), $($extra: self.$extra),* }
            }

            /// The operations it supports as a drop target, as a list's
            /// `.operations`.
            #[must_use]
            pub fn operations(
                self,
                operations: &[$crate::drag::DropOperation],
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.operations(operations), $($extra: self.$extra),* }
            }

            /// How the pointer chooses items beyond a press on one, as a
            /// list's `.selecting`.
            #[must_use]
            pub fn selecting(self, selecting: $crate::Selecting) -> $builder<T, I, K, S> {
                $builder { list: self.list.selecting(selecting), $($extra: self.$extra),* }
            }

            /// The command a press of the middle button on an item sends, as
            /// a list's `.on_middle_press`.
            #[must_use]
            pub fn on_middle_press(
                self,
                make: impl Fn(K) -> Option<T::Command> + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.on_middle_press(make), $($extra: self.$extra),* }
            }

            /// Sets items apart from the rest, fainter or busy, as a
            /// list's `.row_state`.
            #[must_use]
            pub fn row_state(
                self,
                state: impl Fn(&T, &I) -> $crate::RowState<T::Command> + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.row_state(state), $($extra: self.$extra),* }
            }

            /// Lets the person rename an item in place, as a list's
            /// `.edit_row`.
            #[must_use]
            pub fn edit_row<N: Into<$crate::Text>>(
                self,
                text_of: impl Fn(&T, &K) -> N + 'static,
                make: impl Fn(K, String) -> T::Command + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.edit_row(text_of, make), $($extra: self.$extra),* }
            }

            /// Lets the person rename an item in place as `edit` says, as a
            /// list's `.edit_row_with`.
            #[must_use]
            pub fn edit_row_with(
                self,
                edit: $crate::RowEdit<T, K, T::Command>,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.edit_row_with(edit), $($extra: self.$extra),* }
            }

            /// Draws `picture`'s element at the pointer for the items
            /// dragged, as a list's `.drag_preview`.
            #[must_use]
            pub fn drag_preview<E: $crate::IntoElement<T::Command>>(
                self,
                picture: impl Fn(&T, &$crate::Keys<K>) -> E + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.drag_preview(picture), $($extra: self.$extra),* }
            }

            /// The words under what is dragged of a drop here, as a list's
            /// `.drop_words`.
            #[must_use]
            pub fn drop_words(
                self,
                words: impl Fn(&T, &$crate::drag::DropOffer) -> $crate::Text + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.drop_words(words), $($extra: self.$extra),* }
            }

            /// Has a drag that rests on an item send a command, as a
            /// list's `.spring_loaded`.
            #[must_use]
            pub fn spring_loaded(
                self,
                make: impl Fn(&T, &K) -> Option<T::Command> + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.spring_loaded(make), $($extra: self.$extra),* }
            }

            /// Sends `command` when a drag leaves with nothing dropped
            /// after a rest opened something, as a list's `.spring_back`.
            #[must_use]
            pub fn spring_back(self, command: T::Command) -> $builder<T, I, K, S> {
                $builder { list: self.list.spring_back(command), $($extra: self.$extra),* }
            }

            /// Lets the secondary button drag the items as well, as a
            /// list's `.drag_with_secondary`.
            #[must_use]
            pub fn drag_with_secondary(self) -> $builder<T, I, K, S> {
                $builder { list: self.list.drag_with_secondary(), $($extra: self.$extra),* }
            }

            /// Opens `menu` for a press of the secondary button on no item,
            /// as a list's `.empty_menu`.
            #[must_use]
            pub fn empty_menu<M>(
                self,
                menu: impl $crate::controls::menu::IntoMenuSource<T::Command, M>,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.empty_menu(menu), $($extra: self.$extra),* }
            }

            /// Sends the steps the wheel turns with Ctrl held, as a list's
            /// `.on_zoom`.
            #[must_use]
            pub fn on_zoom(
                self,
                make: impl Fn(i32) -> T::Command + 'static,
            ) -> $builder<T, I, K, S> {
                $builder { list: self.list.on_zoom(make), $($extra: self.$extra),* }
            }

            /// Leaves room around the items that scrolls with them, as a
            /// list's `.inset`.
            #[must_use]
            pub fn inset(self, room: impl Into<$crate::layout::Gap>) -> $builder<T, I, K, S> {
                $builder { list: self.list.inset(room), $($extra: self.$extra),* }
            }

            /// Brings a coasting list to rest on an item's start or a
            /// page.
            #[must_use]
            pub fn snap(self, snap: $crate::layout::Snap) -> $builder<T, I, K, S> {
                $builder { list: self.list.snap(snap), $($extra: self.$extra),* }
            }
        }
    };
}

pub(super) use list_options;
