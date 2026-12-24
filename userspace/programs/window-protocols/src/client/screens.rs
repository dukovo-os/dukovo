// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_screens_v1`: having a screen show its
//! number.

use std::ffi::CString;

use wayland_backend::client::{Backend, ObjectId};
use wayland_backend::protocol::Argument;

use super::{Global, NotSent, bind, request};
use crate::screens::{NAME_MOST, SCREENS, object};

/// The object through which screens are given numbers
/// (`protocols/dukovo-screens-v1.xml`).
#[derive(Debug)]
pub struct ScreenNumbers {
    backend: Backend,
    object: ObjectId,
}

impl ScreenNumbers {
    /// Binds the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<ScreenNumbers, NotSent> {
        let object = bind(backend, registry, global, &SCREENS)?;
        Ok(ScreenNumbers { backend: backend.clone(), object })
    }

    /// Has the screen named `screen` show `number` for a moment.
    ///
    /// # Errors
    ///
    /// When the object is gone, or the name is too long or has a zero
    /// byte in it.
    pub fn show_number(&self, screen: &str, number: u32) -> Result<(), NotSent> {
        if screen.len() > NAME_MOST {
            return Err(NotSent::TooLong);
        }
        let name = CString::new(screen).map_err(|_| NotSent::ZeroByte)?;
        let args = [Argument::Str(Some(Box::new(name))), Argument::Uint(number)];
        request(&self.backend, &self.object, object::SHOW_NUMBER, args, None, None).map(|_| ())
    }

    /// Lets go of the object.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn stop(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, object::DESTROY, [], None, None).map(|_| ())
    }
}
