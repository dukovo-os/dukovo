// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `testing::run` runs in: a component or a model.
//!
//! The two `run` methods take different contexts, and one function cannot
//! be generic over two traits, so `Owner` carries the kind as a type
//! parameter that inference fills in. The traits and kinds are public so
//! the signatures of `run` can name them, and they stay in this private
//! module because no test names them. A type that is both a `Component`
//! and a `Model` is ambiguous to `run`.

use crate::cx::{Cx, CxCore, ModelCx};
use crate::ids::{Address, InstanceId, ModelId};
use crate::{CommandState, Commands, Component, Model};

/// Marks a [`Model`] owner.
#[derive(Debug)]
pub enum ModelKind {}

/// Marks a [`Component`] owner.
#[derive(Debug)]
pub enum ComponentKind {}

/// What `run` records into, and `Effects` reads back: DukUI's own state
/// for one command, which a test never touches.
#[doc(hidden)]
pub struct Recording(pub(super) CxCore);

impl Recording {
    /// Where an owner's commands go.
    pub(super) fn address<K, T: Owner<K>>() -> Address {
        if T::IS_MODEL {
            Address::Model(ModelId::new())
        } else {
            Address::Instance(InstanceId::new())
        }
    }
}

/// A component or a model whose `run` `testing::run` can call. Every
/// `Component` and every `Model` is one.
pub trait Owner<Kind>: Sized {
    /// The owner's commands.
    type Command: Commands;

    /// Whether the owner is a model, whose commands go to a model's
    /// address; a component's go to an instance's.
    #[doc(hidden)]
    const IS_MODEL: bool;

    /// The owner's `command_state` for `command`.
    #[doc(hidden)]
    fn state_of(&self, command: &Self::Command) -> CommandState;

    /// The owner's `run`, in a context made from `core`.
    #[doc(hidden)]
    fn run_in(&mut self, command: Self::Command, recording: Recording) -> Recording;
}

impl<T: Model> Owner<ModelKind> for T {
    type Command = T::Command;

    const IS_MODEL: bool = true;

    fn state_of(&self, command: &T::Command) -> CommandState {
        Model::command_state(self, command)
    }

    fn run_in(&mut self, command: T::Command, recording: Recording) -> Recording {
        let mut cx = ModelCx::new(recording.0);
        Model::run(self, command, &mut cx);
        Recording(cx.into_core())
    }
}

impl<T: Component> Owner<ComponentKind> for T {
    type Command = T::Command;

    const IS_MODEL: bool = false;

    fn state_of(&self, command: &T::Command) -> CommandState {
        Component::command_state(self, command)
    }

    fn run_in(&mut self, command: T::Command, recording: Recording) -> Recording {
        let mut cx = Cx::new(recording.0);
        Component::run(self, command, &mut cx);
        Recording(cx.into_core())
    }
}
