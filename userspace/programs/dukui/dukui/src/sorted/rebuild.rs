// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `rebuild_later`: a new order made on the CPU pool, which takes effect
//! in the frame its task ends in (section 13.6 of the design).
//!
//! The task returns the new order to the UI thread through the runtime's
//! inbox as any compute task does (`task/shared.rs`). There its result
//! function applies what `update` answered meanwhile and puts the order
//! into a cell the `Sorted` shares with it. A `Sorted` reads the order in
//! that cell in place of its own once it holds one, and takes it in for
//! good at its next change, so a read of `keys()` never sees half a
//! rebuild and the app has nothing to call. The task's result builds the
//! window's views again, with or without the command `.then` names.

use std::borrow::Borrow;
use std::cell::RefCell;
use std::fmt;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use super::order::Order;
use super::{Answers, Sorted};
use crate::task::Spawning;
use crate::{Component, Cx, Keys};

/// A rebuild that was asked for and has not been taken into its `Sorted`.
pub(super) struct Pending<K, S, X> {
    shared: Arc<Shared<K, S, X>>,
}

/// What the `Sorted` and the task's result function share.
struct Shared<K, S, X> {
    /// The order the task made, once it has landed.
    landed: OnceLock<Order<K, S, X>>,
    /// What `update` answered before the order landed.
    answers: Mutex<Answers<K, S>>,
    /// Whether the `Sorted` stopped waiting for this order, as a newer
    /// rebuild took its place: it then lands as nothing and sends nothing.
    superseded: AtomicBool,
}

impl<K, S, X> Pending<K, S, X> {
    /// The order the task made, once it has landed.
    pub(super) fn landed(&self) -> Option<&Order<K, S, X>> {
        self.shared.landed.get()
    }

    /// Stops waiting for the order, which a newer rebuild replaces: the
    /// task's order lands as nothing and sends no command.
    pub(super) fn supersede(&self) {
        self.shared.superseded.store(true, Ordering::Relaxed);
    }

    /// The order the task made, which has landed.
    ///
    /// # Panics
    ///
    /// When it has not landed.
    pub(super) fn into_landed(self) -> Order<K, S, X> {
        // The task's result function holds the other handle until it
        // returns, and has returned by the time anything else reads.
        let shared = Arc::try_unwrap(self.shared)
            .unwrap_or_else(|_| unreachable!("a landed rebuild's task has ended"));
        shared.landed.into_inner().unwrap_or_else(|| unreachable!("only a landed order is taken"))
    }
}

impl<K, S, X> Shared<K, S, X> {
    fn answers(&self) -> MutexGuard<'_, Answers<K, S>> {
        // A panic while the answers were held leaves them whole: each
        // change to them is one insert or one take.
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<K: Hash + Eq + Clone, S, X> Pending<K, S, X> {
    /// Notes that `update` gave `key` the sort key `sort_key`, for the
    /// order that is yet to land.
    pub(super) fn answer(&self, key: &K, sort_key: Option<S>) {
        self.shared.answers().insert(key.clone(), sort_key);
    }
}

/// The command `.then` names, which the rebuild's result function takes
/// once the order has landed.
type Then<T, K> = Rc<RefCell<Option<Box<dyn FnOnce(Keys<K>) -> <T as Component>::Command>>>>;

/// A [`Sorted::rebuild_later`] that is running, whose task `.latest` and
/// `.then` may still set.
pub struct Rebuilding<'a, T: Component, K> {
    task: Spawning<'a, T::Command>,
    then: Then<T, K>,
}

impl<T: Component, K> Rebuilding<'_, T, K> {
    /// Runs only the newest of the rebuilds asked for under `key` while one
    /// runs, as `.latest` of a task does (section 18.1): the others are
    /// dropped without running.
    pub fn latest<Q: Hash + Eq + Send + fmt::Debug + 'static>(mut self, key: Q) -> Self {
        self.task.latest(key);
        self
    }

    /// Sends the command `make` builds from the new order's keys to `run`
    /// in the frame the order lands in, before the views are rebuilt, for
    /// anything else the window derives from the order. A rebuild that
    /// `.latest` dropped sends nothing.
    pub fn then(self, make: impl FnOnce(Keys<K>) -> T::Command + 'static) -> Self {
        *self.then.borrow_mut() = Some(Box::new(make));
        self
    }
}

impl<K, S, X> Sorted<K, S, X>
where
    K: Hash + Eq + Clone + Send + Sync + 'static,
    S: Ord + Send + Sync + 'static,
    X: PartialEq + Send + Sync + 'static,
{
    /// As [`rebuild`](Sorted::rebuild), as a task on the CPU pool. The
    /// order shown stays as it is until the new one lands, in the frame the
    /// task ends in, and the window's views are built again then; an
    /// [`update`](Sorted::update) meanwhile is applied to the new one as it
    /// lands. `keys` and `key_of` own what they read.
    pub fn rebuild_later<'a, T, I>(
        &mut self,
        cx: &'a mut Cx<T>,
        keys: I,
        key_of: impl Fn(&K) -> Option<S> + Send + 'static,
    ) -> Rebuilding<'a, T, K>
    where
        T: Component,
        I: IntoIterator + Send + 'static,
        I::Item: Borrow<K>,
    {
        self.forget_pending();
        self.start(cx, keys, key_of)
    }

    /// As [`rebuild_later`](Sorted::rebuild_later), for rows that came in an
    /// order that is asked for already: a rebuild that runs lands before
    /// this one, and only one that waits for that is dropped. Rows that come
    /// faster than all of them are sorted show so with each that lands,
    /// where every one would take the place of the last before it landed.
    /// All those of one `Sorted` have one key for `.latest`.
    pub(crate) fn rebuild_again<'a, T, I>(
        &mut self,
        cx: &'a mut Cx<T>,
        keys: I,
        key_of: impl Fn(&K) -> Option<S> + Send + 'static,
    ) -> Rebuilding<'a, T, K>
    where
        T: Component,
        I: IntoIterator + Send + 'static,
        I::Item: Borrow<K>,
    {
        self.adopt();
        if let Some(waiting) = self.next.take() {
            waiting.supersede();
        }
        self.start(cx, keys, key_of)
    }

    /// Starts a rebuild that lands after the one that is waited for, if one
    /// is.
    fn start<'a, T, I>(
        &mut self,
        cx: &'a mut Cx<T>,
        keys: I,
        key_of: impl Fn(&K) -> Option<S> + Send + 'static,
    ) -> Rebuilding<'a, T, K>
    where
        T: Component,
        I: IntoIterator + Send + 'static,
        I::Item: Borrow<K>,
    {
        let shared = Arc::new(Shared {
            landed: OnceLock::new(),
            answers: Mutex::default(),
            superseded: AtomicBool::new(false),
        });
        let pending = Pending { shared: Arc::clone(&shared) };
        if self.rebuilding.is_some() {
            self.next = Some(pending);
        } else {
            self.rebuilding = Some(pending);
        }
        let section_of = Arc::clone(&self.section_of);
        let make_order = {
            let section_of = Arc::clone(&section_of);
            move || {
                let keys = keys.into_iter().map(|key| key.borrow().clone());
                Order::build(keys, &key_of, &*section_of)
            }
        };
        let then: Then<T, K> = Rc::default();
        let land = {
            let then = Rc::clone(&then);
            move |mut order: Order<K, S, X>| {
                if shared.superseded.load(Ordering::Relaxed) {
                    return None;
                }
                for (key, sort_key) in std::mem::take(&mut *shared.answers()) {
                    order.apply(&key, sort_key, &*section_of);
                }
                let keys = order.keys.clone();
                if shared.landed.set(order).is_err() {
                    unreachable!("a rebuild's task ends once");
                }
                let make = then.borrow_mut().take()?;
                Some(make(keys))
            }
        };
        let task = cx.spawn_compute_landing(make_order, land);
        Rebuilding { task, then }
    }
}
