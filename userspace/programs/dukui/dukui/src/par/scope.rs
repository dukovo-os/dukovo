// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `scope`: closures that borrow from the caller, spawned from a closure or
//! from each other, all run before the scope returns.

use std::mem;
use std::sync::{Mutex, PoisonError};

use super::take_once;
use crate::pool;

/// Work spawned in a scope, which gets the scope to spawn more.
type Spawned<'env> = Box<dyn FnOnce(&Scope<'env>) + Send + 'env>;

/// Runs closures that borrow from the caller, all of them before [`scope`]
/// returns.
pub struct Scope<'env> {
    waiting: Mutex<Vec<Spawned<'env>>>,
}

impl<'env> Scope<'env> {
    /// Queues `work`, which runs before the scope returns, on the calling
    /// thread or a CPU worker. It starts once the closure given to `scope`
    /// has returned, or once the batch that spawned it has ended.
    pub fn spawn<W>(&self, work: W)
    where
        W: FnOnce(&Scope<'env>) + Send + 'env,
    {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).push(Box::new(work));
    }
}

/// Runs `body`, then everything it spawned and everything that spawned,
/// batch after batch until none is left; a batch is the pieces of one loop.
///
/// # Panics
///
/// Again with a panic of a spawned closure, once the batch it ran in ends.
pub fn scope<'env, R>(body: impl FnOnce(&Scope<'env>) -> R) -> R {
    let scope = Scope { waiting: Mutex::new(Vec::new()) };
    let result = body(&scope);
    loop {
        let batch = mem::take(&mut *scope.waiting.lock().unwrap_or_else(PoisonError::into_inner));
        if batch.is_empty() {
            return result;
        }
        let slots: Vec<_> = batch.into_iter().map(|work| Mutex::new(Some(work))).collect();
        let helpers = pool::workers().saturating_sub(1);
        pool::run_loop(pool::priority(), slots.len(), helpers, &|piece| {
            take_once(&slots[piece])(&scope);
        });
    }
}
