// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Marks on a list's scroll bar (sections 11.6 and 35.4).
//!
//! `.marks(method)` has the app say, with [`ScrollMark`]s, where something
//! lies in the list: a match, an error, a changed line, a named place. The
//! bar draws a tick for each place ([`bar`]); a click on one scrolls to
//! it, and while the thumb is dragged the label of the place it is at
//! shows beside it. The reader is given a menu of the scroll bar that
//! counts the marks by kind, "3 errors, 12 matches" ([`children`]).
//!
//! A tick is a layer of its own in a layered window, which the render
//! thread places by [`Constraint::Mark`](dukui_render::layer::Constraint)
//! as it places the thumb, so the two agree during a coast.

mod bar;
mod children;
mod mark;
mod parts;
mod scenes;
mod ticks;

#[cfg(all(test, feature = "testing"))]
mod tests;

use std::rc::Rc;

use crate::Text;

pub(crate) use bar::Marks;
pub(crate) use mark::Mark;
pub use mark::{MarkKind, ScrollMark};
pub(super) use parts::{Jump, Jumps, Part, part_node};
pub(crate) use scenes::{Look, Scenes};

/// The method that reads a component's marks.
pub(crate) type Method<T, C> = Rc<dyn Fn(&T) -> Vec<ScrollMark<C>>>;

/// A list's options for what sits beside its scroll bar and its rows, as
/// one view gave them; `T` is the component and `C` its commands.
pub(crate) struct AidsSource<T, C> {
    /// `.marks`'s method.
    pub(crate) marks: Option<Method<T, C>>,
    /// Whether `.section_index()` was given.
    pub(crate) section_index: bool,
    /// Whether `.sections_zoom()` was given.
    pub(crate) sections_zoom: bool,
}

impl<T, C> Default for AidsSource<T, C> {
    fn default() -> AidsSource<T, C> {
        AidsSource { marks: None, section_index: false, sections_zoom: false }
    }
}

/// What the window host reads for a list's scroll aids when it reads the
/// list's items.
#[derive(Clone, Default)]
pub(crate) struct Aids {
    /// The marks the app gave.
    pub(crate) marks: Vec<Mark>,
    /// The sections' names, as their headers' first texts, for the index.
    pub(crate) names: Vec<Text>,
}
