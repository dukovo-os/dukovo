// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a value is made off the UI thread, by a future or by a closure that
//! waits in the kernel, before it is a task with an owner.

use std::future::Future;
use std::pin::Pin;

/// What makes one value on another thread, for work of DukUI's own and a
/// query's answer.
pub enum Making<O> {
    /// A future, on the async runtime.
    Awaits(Pin<Box<dyn Future<Output = O> + Send>>),
    /// A closure that waits in the kernel, on the blocking pool.
    Blocks(Box<dyn FnOnce() -> O + Send>),
}

impl<O: 'static> Making<O> {
    /// The same with what `make` makes of the value, on the same thread.
    pub(crate) fn then<P>(self, make: impl FnOnce(O) -> P + Send + 'static) -> Making<P> {
        match self {
            Making::Awaits(task) => Making::Awaits(Box::pin(async move { make(task.await) })),
            Making::Blocks(work) => Making::Blocks(Box::new(move || make(work()))),
        }
    }
}
