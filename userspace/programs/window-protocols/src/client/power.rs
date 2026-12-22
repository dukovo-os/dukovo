// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_power_v1` (ADR 1183): hearing what powers
//! the machine and when it sleeps.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with, request};
use crate::power::{POWER, State, object};

/// What the window server told, in the order it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// What powers the machine and how much it is to use: once after the
    /// bind, and whenever it changes.
    State(State),
    /// The machine sleeps a moment from now.
    Sleep,
    /// It woke after this many seconds.
    Wake(u32),
}

/// What came and was not taken yet.
#[derive(Debug, Default)]
struct Hears(Mutex<Vec<Told>>);

impl ObjectData for Hears {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let told = match (event.opcode, &event.args[..]) {
            (object::STATE, &[Argument::Uint(source), Argument::Uint(r#use)]) => {
                Told::State(State::of(source, r#use))
            }
            (object::SLEEP, []) => Told::Sleep,
            (object::WAKE, &[Argument::Uint(seconds)]) => Told::Wake(seconds),
            _ => return None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The machine's power, as a program hears of it
/// (`protocols/dukovo-power-v1.xml`).
#[derive(Debug)]
pub struct Power {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl Power {
    /// Binds the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(backend: &Backend, registry: &ObjectId, global: Global) -> Result<Power, NotSent> {
        let hears = Arc::new(Hears::default());
        let object = bind_with(backend, registry, global, &POWER, hears.clone())?;
        Ok(Power { backend: backend.clone(), object, hears })
    }

    /// What the window server told since this was last asked.
    pub fn told(&self) -> Vec<Told> {
        std::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Stops hearing of the power.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn stop(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, object::DESTROY, [], None, None).map(|_| ())
    }
}
