// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the UI thread's runtime shares with the handles an app holds: the
//! app's models for `Shared::of_app`, the reads `.get()` notes, the memo
//! table of the view being described, and the parts and models that were
//! made or dropped since the runtime last looked.
//!
//! The runtime owns its state and passes it through its own calls; only
//! what an app's code reaches without a `cx` (a handle's `get`, a `Part`'s
//! drop, `memo`) goes through here, each borrow brief and never held
//! across a call into the app.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::element::Memos;
use crate::ids::{InstanceId, ModelId};
use crate::model::AnyModel;

#[derive(Default)]
struct Context {
    /// The app's one model of each type, as `Rc<ModelCell<T>>`.
    app_models: HashMap<TypeId, Rc<dyn Any>>,
    /// The models read since the runtime began noting, if it is noting.
    reads: Option<Vec<ModelId>>,
    /// The memo table of the component whose view runs.
    memos: Option<Memos>,
    born: Vec<Weak<dyn AnyModel>>,
    born_parts: Vec<InstanceId>,
    ended_models: Vec<ModelId>,
    ended_parts: Vec<InstanceId>,
}

thread_local! {
    /// The running app's context; `None` outside one, as in a unit test
    /// that builds a component by hand.
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// Calls `f` with the context, when an app runs on this thread and the
/// context is not borrowed: a handle dropped while the runtime is being
/// torn down finds it gone, and needs to tell no one.
fn with<R>(f: impl FnOnce(&mut Context) -> R) -> Option<R> {
    CONTEXT.try_with(|context| context.try_borrow_mut().ok()?.as_mut().map(f)).ok().flatten()
}

/// Begins the app's context on this thread.
///
/// # Panics
///
/// If an app runs on this thread already.
pub(crate) fn begin() {
    CONTEXT.with_borrow_mut(|context| {
        assert!(context.is_none(), "one DukUI app runs on a thread at a time");
        *context = Some(Context::default());
    });
}

/// Ends the app's context, and drops its models after the context is gone,
/// so their drops find nothing to tell.
pub(crate) fn end() {
    let context = CONTEXT.with_borrow_mut(Option::take);
    drop(context);
}

pub(crate) fn is_running() -> bool {
    with(|_| ()).is_some()
}

pub(crate) fn add_app_model(model: TypeId, cell: Rc<dyn Any>) {
    with(|context| context.app_models.insert(model, cell));
}

pub(crate) fn app_model(model: TypeId) -> Option<Rc<dyn Any>> {
    with(|context| context.app_models.get(&model).cloned()).flatten()
}

/// Notes reads from now until [`stop_reads`].
pub(crate) fn start_reads() {
    with(|context| context.reads = Some(Vec::new()));
}

pub(crate) fn note_read(model: ModelId) {
    with(|context| {
        if let Some(reads) = &mut context.reads
            && !reads.contains(&model)
        {
            reads.push(model);
        }
    });
}

pub(crate) fn stop_reads() -> Vec<ModelId> {
    with(|context| context.reads.take()).flatten().unwrap_or_default()
}

pub(crate) fn set_memos(memos: Option<Memos>) -> Option<Memos> {
    with(|context| std::mem::replace(&mut context.memos, memos)).flatten()
}

/// Calls `f` with the memo table of the view being described, if one is.
/// `f` must not call into the app: the table is out of the context while
/// it runs.
pub(crate) fn with_memos<R>(f: impl FnOnce(&mut Memos) -> R) -> Option<R> {
    let mut memos = with(|context| context.memos.take()).flatten()?;
    let result = f(&mut memos);
    with(|context| context.memos = Some(memos));
    Some(result)
}

pub(crate) fn model_born(model: Weak<dyn AnyModel>) {
    with(|context| context.born.push(model));
}

pub(crate) fn model_ended(model: ModelId) {
    with(|context| context.ended_models.push(model));
}

pub(crate) fn part_born(part: InstanceId) {
    with(|context| context.born_parts.push(part));
}

pub(crate) fn part_ended(part: InstanceId) {
    with(|context| context.ended_parts.push(part));
}

/// The models and parts made, and the models and parts dropped, since the
/// last call.
#[derive(Default)]
pub(crate) struct Lives {
    pub(crate) born: Vec<Weak<dyn AnyModel>>,
    pub(crate) born_parts: Vec<InstanceId>,
    pub(crate) ended_models: Vec<ModelId>,
    pub(crate) ended_parts: Vec<InstanceId>,
}

impl Lives {
    pub(crate) fn is_empty(&self) -> bool {
        self.born.is_empty()
            && self.born_parts.is_empty()
            && self.ended_models.is_empty()
            && self.ended_parts.is_empty()
    }
}

/// Takes what [`Lives`] holds.
pub(crate) fn take_lives() -> Lives {
    with(|context| Lives {
        born: std::mem::take(&mut context.born),
        born_parts: std::mem::take(&mut context.born_parts),
        ended_models: std::mem::take(&mut context.ended_models),
        ended_parts: std::mem::take(&mut context.ended_parts),
    })
    .unwrap_or_default()
}
