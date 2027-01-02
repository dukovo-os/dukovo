// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which web views have something to take that is no change of their page's
//! model: the pointer's shape, the text cursor, a key the page had no use
//! for. The window hands each an [`Event::News`](crate::widget::Event::News)
//! after the batch in which their page heard of it.

use std::cell::RefCell;
use std::sync::Arc;

use super::link::Link;

thread_local! {
    /// The views that wait, by their widgets' numbers.
    static WAITING: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// The view that shows the page of `link` has something to take.
pub(super) fn wake(link: &Arc<Link>) {
    let Some(view) = link.waits_for_view() else { return };
    WAITING.with_borrow_mut(|waiting| {
        if !waiting.contains(&view) {
            waiting.push(view);
        }
    });
}

/// The views that wait and are `here`, which wait no more.
pub(crate) fn take(here: impl Fn(u64) -> bool) -> Vec<u64> {
    WAITING.with_borrow_mut(|waiting| waiting.extract_if(.., |view| here(*view)).collect())
}

/// The view numbered `view` went, and waits for nothing.
pub(super) fn forget(view: u64) {
    WAITING.with_borrow_mut(|waiting| waiting.retain(|other| *other != view));
}
