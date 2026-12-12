// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The identities the runtime knows components and models by.

use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

fn next() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A component's life: a window's root, or a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct InstanceId(u64);

impl InstanceId {
    pub(crate) fn new() -> InstanceId {
        InstanceId(next())
    }
}

/// A model's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ModelId(u64);

impl ModelId {
    pub(crate) fn new() -> ModelId {
        ModelId(next())
    }
}

/// Where a command goes: a component or a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Address {
    Instance(InstanceId),
    Model(ModelId),
}
