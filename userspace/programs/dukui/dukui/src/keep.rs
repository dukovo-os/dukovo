// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What DukUI keeps of a window's look without being asked (section 21.2
//! of the design): how far its named scrolls and lists are scrolled, the
//! cursor in its named text controls, the sizes of its named splits, the
//! columns of its named tables, how its command bars are arranged, and
//! which element had the focus.
//!
//! An element is known again by its name (`window_tree/kept.rs`): the text
//! of its `.id(..)`, after the keys of the pages it is in. An element
//! without an `.id` is not kept.
//!
//! - [`Place`] is what one window keeps, which comes back with the window.
//! - [`KindPlace`] is what the windows of one kind have in common: what a
//!   new window of the kind starts with, as the last one was left.
//!
//! A widget gives and takes its part with `AnyWidget::kept` and
//! `AnyWidget::take_kept`. The splits' sizes and the bars' arrangements
//! are read by more than one widget of a view and outlast the view, so
//! they are in tables of the window's ([`Here`]), which the host puts in
//! place before it builds or handles a window ([`enter`]). `restore.rs`
//! keeps it all in files.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::controls::Bars;
use crate::key::ElementKey;
use crate::layout::Splits;

/// How many elements a window keeps something of, its splits aside.
const MOST_ELEMENTS: usize = 512;

/// The longest name, in bytes: an app's names are short, and a longer one
/// holds data.
pub(crate) const LONGEST_NAME: usize = 512;

/// The text an element of the name `id` is known again by, or none for a
/// name too long to keep.
pub(crate) fn name_of(id: &ElementKey) -> Option<String> {
    let name = format!("{id:?}");
    (name.len() <= LONGEST_NAME).then_some(name)
}

/// What is kept of one element, each part of which one kind of widget has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct Kept {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) scroll: Option<ScrollPlace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rows: Option<RowPlace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) text: Option<TextPlace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) columns: Option<ColumnPlaces>,
    /// Whether the person opened a text that was cut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) open: Option<bool>,
}

/// How far a scroll is scrolled from its content's start, in logical
/// pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct ScrollPlace {
    pub(crate) across: f64,
    pub(crate) down: f64,
}

/// How far a list is scrolled: the row at its top, and how many logical
/// pixels of that row are above it. Rows are measured as they show, so
/// pixels from the list's start would name another place in the next run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct RowPlace {
    /// Counted as a file may hold it: one below zero is the first row.
    pub(crate) row: i64,
    pub(crate) into: f64,
}

/// The selection of a text control in bytes of its text, from the end that
/// stays to the end that moves, and how far it is scrolled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct TextPlace {
    /// Counted as a file may hold it: one below zero is the text's start.
    pub(crate) anchor: i64,
    pub(crate) cursor: i64,
    pub(crate) scroll: ScrollPlace,
}

impl TextPlace {
    /// What the inspector shows of it.
    pub(crate) fn inspect(self) -> Vec<(&'static str, String)> {
        let ScrollPlace { across, down } = self.scroll;
        vec![
            ("selection", format!("{} to {}", self.anchor, self.cursor)),
            ("scrolled", format!("{across:.0}, {down:.0}")),
        ]
    }
}

/// How the person arranged a table's columns, each by its name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct ColumnPlaces {
    /// The columns that come first, in their order.
    pub(crate) order: Vec<String>,
    pub(crate) columns: BTreeMap<String, ColumnPlace>,
}

/// What the person changed of one column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct ColumnPlace {
    /// In logical pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) hidden: Option<bool>,
}

/// The widths the person gave a split's panes in logical pixels, 0 for a
/// pane that takes its share, and which panes are folded.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct SplitPlace {
    pub(crate) widths: Vec<f64>,
    pub(crate) folded: Vec<bool>,
}

/// What one window keeps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct Place {
    /// What each element keeps, by its name.
    pub(crate) elements: BTreeMap<String, Kept>,
    /// The sizes of its splits, by the text of their keys.
    pub(crate) splits: BTreeMap<String, SplitPlace>,
    /// The name of the element that had the focus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) focus: Option<String>,
    /// Whether it was full screen, for a game's window alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) full_screen: Option<bool>,
}

impl Place {
    /// Keeps `kept` of the element named `name`, unless the window keeps
    /// as much as it may.
    pub(crate) fn keep(&mut self, name: &str, kept: &Kept) {
        follow(&mut self.elements, name, kept);
    }
}

/// What the windows of one kind have in common.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct KindPlace {
    /// How the person arranged the columns of each table, by its name.
    pub(crate) columns: BTreeMap<String, ColumnPlaces>,
    /// The sizes of the splits, by the text of their keys.
    pub(crate) splits: BTreeMap<String, SplitPlace>,
    pub(crate) bars: Bars,
    /// Whether the person left the last one full screen, of a game's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) full_screen: Option<bool>,
}

impl KindPlace {
    /// Takes over how the person arranged the window that keeps `place`.
    pub(crate) fn follow(&mut self, place: &Place) {
        for (name, kept) in &place.elements {
            if let Some(columns) = &kept.columns {
                follow(&mut self.columns, name, columns);
            }
        }
        for (name, split) in &place.splits {
            follow(&mut self.splits, name, split);
        }
        self.full_screen = place.full_screen.or(self.full_screen);
    }

    /// What a new window of the kind starts with.
    pub(crate) fn place(&self) -> Place {
        let kept =
            |columns: &ColumnPlaces| Kept { columns: Some(columns.clone()), ..Kept::default() };
        let elements = self.columns.iter().map(|(name, columns)| (name.clone(), kept(columns)));
        Place {
            elements: elements.collect(),
            splits: self.splits.clone(),
            focus: None,
            full_screen: self.full_screen,
        }
    }
}

/// Keeps `value` under `name`, unless `kept` is as full as it may be.
fn follow<T: Clone>(kept: &mut BTreeMap<String, T>, name: &str, value: &T) {
    if kept.len() < MOST_ELEMENTS || kept.contains_key(name) {
        kept.insert(name.to_owned(), value.clone());
    }
}

/// The tables of the window that is built or handled.
#[derive(Clone, Default)]
pub(crate) struct Here {
    pub(crate) splits: Rc<RefCell<Splits>>,
    /// The arrangements that every window of the kind has.
    pub(crate) bars: Rc<RefCell<Bars>>,
}

thread_local! {
    static HERE: RefCell<Here> = RefCell::default();
}

/// Puts the tables of the window that is built or handled next in place.
pub(crate) fn enter(here: &Here) {
    HERE.with_borrow_mut(|entered| {
        if !Rc::ptr_eq(&entered.splits, &here.splits) {
            entered.clone_from(here);
        }
    });
}

/// The sizes of the window's splits.
pub(crate) fn with_splits<R>(f: impl FnOnce(&mut Splits) -> R) -> R {
    HERE.with_borrow(|here| f(&mut here.splits.borrow_mut()))
}

/// The arrangements of the command bars of the window's kind.
pub(crate) fn with_bars<R>(f: impl FnOnce(&mut Bars) -> R) -> R {
    HERE.with_borrow(|here| f(&mut here.bars.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_window_starts_with_the_arrangement_and_not_the_place() {
        let mut place = Place { focus: Some("\"search\"".to_owned()), ..Place::default() };
        let scroll = Some(ScrollPlace { across: 0.0, down: 40.0 });
        place.keep("\"notes\"", &Kept { scroll, ..Kept::default() });
        let columns = ColumnPlaces { order: vec!["\"size\"".to_owned()], ..Default::default() };
        let files = Kept { scroll, columns: Some(columns.clone()), ..Kept::default() };
        place.keep("\"files\"", &files);
        let split = SplitPlace { widths: vec![200.0, 0.0], folded: vec![false, true] };
        place.splits.insert("\"panes\"".to_owned(), split);

        let mut kind = KindPlace::default();
        kind.follow(&place);
        let new = kind.place();
        assert_eq!(new.focus, None);
        assert_eq!(new.splits, place.splits);
        let files = Kept { columns: Some(columns), ..Kept::default() };
        assert_eq!(new.elements, BTreeMap::from([("\"files\"".to_owned(), files)]));
    }

    #[test]
    fn a_window_keeps_a_bounded_number_of_elements() {
        let mut place = Place::default();
        for number in 0..MOST_ELEMENTS + 10 {
            place.keep(&number.to_string(), &Kept::default());
        }
        assert_eq!(place.elements.len(), MOST_ELEMENTS);
        let kept = Kept { scroll: Some(ScrollPlace::default()), ..Kept::default() };
        place.keep("0", &kept);
        assert_eq!(place.elements["0"], kept, "one it keeps still changes");
    }

    #[test]
    fn a_name_that_holds_data_is_not_kept() {
        assert_eq!(name_of(&ElementKey::new("notes")).as_deref(), Some("\"notes\""));
        assert_eq!(name_of(&ElementKey::new("x".repeat(LONGEST_NAME))), None);
    }
}
