// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is in view (section 13.1): the [`Visible`] that `.on_visible`
//! sends, and how often a moving list sends it.
//!
//! A list sends what is in view when it comes to rest, at most four times
//! a second while it scrolls, and once more when its items change; a
//! list at rest sends nothing, so `.on_visible` costs nothing while the
//! view is still.

use std::any::Any;
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use crate::Keys;

/// The least time between two of a moving list's reports of what is in
/// view: four a second.
pub(crate) const REPORT_EVERY: Duration = Duration::from_millis(250);

/// Holds the items in view of a list, and those a screen beyond them in the way the person scrolls,
/// for loading ahead.
#[derive(Clone, PartialEq)]
pub struct Visible<K> {
    keys: Keys<K>,
    ahead: Keys<K>,
}

impl<K> Visible<K> {
    /// The items in view, in the list's order, and the ones `ahead` of
    /// them.
    pub(crate) fn new(keys: Keys<K>, ahead: Keys<K>) -> Visible<K> {
        Visible { keys, ahead }
    }

    /// The first item in view.
    #[must_use]
    pub fn first(&self) -> Option<&K> {
        self.keys.first()
    }

    /// The last item in view.
    #[must_use]
    pub fn last(&self) -> Option<&K> {
        self.keys.len().checked_sub(1).and_then(|last| self.keys.get(last))
    }

    /// The items in view, in the list's order.
    #[must_use]
    pub fn keys(&self) -> &Keys<K> {
        &self.keys
    }

    /// The items of a screen's worth beyond the view in the direction the
    /// person scrolls, nearest first.
    #[must_use]
    pub fn ahead(&self) -> &Keys<K> {
        &self.ahead
    }
}

impl<K: fmt::Debug> fmt::Debug for Visible<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Visible").field("keys", &self.keys).field("ahead", &self.ahead).finish()
    }
}

/// When a list sends what is in view next.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reports {
    /// What it last sent: the first and last entries in view.
    sent: Option<(usize, usize)>,
    /// When it last sent while moving, in nanoseconds.
    sent_at: Option<u64>,
    /// The changed items it last sent the view of, which it does not send
    /// again for their change alone.
    changed: Option<Weak<dyn Any>>,
}

impl Reports {
    /// Whether a list showing the entries `shown` at `now` sends them:
    /// at rest (`moving` false) when they differ from what it sent, and
    /// while moving at most every [`REPORT_EVERY`]. `changed` is the
    /// items when they changed, which sends them once more, once.
    pub(crate) fn due(
        &mut self,
        shown: (usize, usize),
        moving: bool,
        changed: Option<&Rc<dyn Any>>,
        now: u64,
    ) -> bool {
        let every = u64::try_from(REPORT_EVERY.as_nanos()).unwrap_or(u64::MAX);
        let new_items = changed.filter(|items| {
            !self.changed.as_ref().is_some_and(|sent| Weak::ptr_eq(sent, &Rc::downgrade(items)))
        });
        if self.sent == Some(shown) && new_items.is_none() {
            return false;
        }
        if moving && self.sent_at.is_some_and(|at| now.saturating_sub(at) < every) {
            return false;
        }
        self.sent = Some(shown);
        self.sent_at = moving.then_some(now);
        if let Some(items) = new_items {
            self.changed = Some(Rc::downgrade(items));
        }
        true
    }
}

crate::recording::kept::own_record!(Visible<K: crate::encoding::Value, Clone, Eq> {; value keys, ahead });

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_list_at_rest_reports_each_new_view_once_and_each_change_of_its_items_once() {
        let mut reports = Reports::default();
        assert!(reports.due((0, 9), false, None, 0));
        assert!(!reports.due((0, 9), false, None, 5 * MS), "nothing new");
        let items: Rc<dyn Any> = Rc::new(1);
        assert!(reports.due((0, 9), false, Some(&items), 6 * MS), "the items changed");
        assert!(!reports.due((0, 9), false, Some(&items), 7 * MS), "a layout after is no change");
        assert!(reports.due((3, 12), false, Some(&items), 8 * MS));
        let again: Rc<dyn Any> = Rc::new(2);
        assert!(reports.due((3, 12), false, Some(&again), 9 * MS), "the items changed again");
    }

    #[test]
    fn a_moving_list_reports_at_most_four_times_a_second_and_again_at_rest() {
        let mut reports = Reports::default();
        let mut sent = 0;
        for frame in 0..60_u64 {
            let first = usize::try_from(frame).unwrap();
            if reports.due((first, first + 9), true, None, frame * 16 * MS) {
                sent += 1;
            }
        }
        assert_eq!(sent, 4, "in a second of frames");
        assert!(reports.due((59, 68), false, None, 961 * MS), "it came to rest");
    }

    #[test]
    fn visible_reads_its_first_last_and_ahead() {
        let visible = Visible::new([3, 4, 5].into(), [6, 7].into());
        assert_eq!((visible.first(), visible.last()), (Some(&3), Some(&5)));
        assert_eq!(visible.ahead().len(), 2);
        assert_eq!(format!("{visible:?}"), "Visible { keys: [3, 4, 5], ahead: [6, 7] }");
    }
}
