// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keeps the sides and the result at the same lines while one of them is
//! scrolled.
//!
//! The two are widgets of their own. The one that the person scrolls leaves
//! here which line it shows first, and the other, which the window asks after
//! each layout whether it has something to do, takes it and scrolls there. What
//! a widget scrolls to for another is never handed on, so the two cannot chase
//! each other.

use std::cell::Cell;
use std::rc::Rc;

/// Which of the two views.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::controls) enum End {
    Sides,
    Result,
}

/// The first line in view: how many lines below the start of which region, and
/// how much of it is scrolled out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::controls) struct Top {
    pub(in crate::controls) region: usize,
    pub(in crate::controls) lines: f64,
}

/// What both views hold. Each view that the app describes brings a fresh one to
/// both.
#[derive(Clone, Debug, Default)]
pub(in crate::controls) struct Link(Rc<Cell<Option<(End, Top)>>>);

impl Link {
    /// The person scrolled `from` to `top`.
    pub(in crate::controls) fn lead(&self, from: End, top: Top) {
        self.0.set(Some((from, top)));
    }

    /// Whether the other view was scrolled, which `end` is to follow.
    pub(in crate::controls) fn leads(&self, end: End) -> bool {
        self.0.get().is_some_and(|(from, _)| from != end)
    }

    /// Where `end` is to scroll to, once.
    pub(in crate::controls) fn follow(&self, end: End) -> Option<Top> {
        let (_, top) = self.0.get().filter(|(from, _)| *from != end)?;
        self.0.set(None);
        Some(top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_follows_the_other_once_and_never_itself() {
        let link = Link::default();
        let top = Top { region: 3, lines: 1.5 };
        link.lead(End::Sides, top);
        assert!(link.leads(End::Result) && !link.leads(End::Sides));
        assert_eq!(link.follow(End::Sides), None);
        assert_eq!(link.follow(End::Result), Some(top));
        assert_eq!(link.follow(End::Result), None);
    }
}
