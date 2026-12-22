// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A terminal's side of `dukovo_typed_v1`: its word of the shell each
//! Enter went to.

use wayland_backend::client::{Backend, ObjectId};
use wayland_backend::protocol::Argument;

use super::{Global, NotSent, bind, request};
use crate::typed::{TYPED, object::ENTERED};

/// A terminal's object for saying where Enter went.
#[derive(Debug)]
pub struct TypedEnter {
    backend: Backend,
    object: ObjectId,
}

impl TypedEnter {
    /// Binds the object from the global `global` of `registry`, which
    /// the window server offers to a terminal the system started and to
    /// no other program.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<TypedEnter, NotSent> {
        let object = bind(backend, registry, global, &TYPED)?;
        Ok(TypedEnter { backend: backend.clone(), object })
    }

    /// Says that the Enter of the key event `serial` went to the shell
    /// on the pseudo-terminal of the file number `terminal`.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn entered(&self, serial: u32, terminal: u64) -> Result<(), NotSent> {
        let high = (terminal >> 32) as u32;
        // The low half is all the cast keeps.
        let low = terminal as u32;
        let args = [serial, high, low].map(Argument::Uint);
        request(&self.backend, &self.object, ENTERED, args, None, None).map(|_| ())
    }
}
