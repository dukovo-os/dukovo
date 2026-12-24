// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_taskbar_v1`: what its button on the
//! taskbar says.

use wayland_backend::client::{Backend, ObjectId};
use wayland_backend::protocol::Argument;

use super::{Global, NotSent, bind, request};
use crate::shell::Progress;
use crate::taskbar::{TASKBAR, numbers};

/// A program's taskbar object.
#[derive(Debug)]
pub struct Taskbar {
    backend: Backend,
    object: ObjectId,
}

impl Taskbar {
    /// Binds the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// [`NotSent::Gone`] when the registry is.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<Taskbar, NotSent> {
        let object = bind(backend, registry, global, &TASKBAR)?;
        Ok(Taskbar { backend: backend.clone(), object })
    }

    fn send<const N: usize>(
        &self,
        opcode: u16,
        args: [Argument<ObjectId, std::os::fd::RawFd>; N],
    ) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// Says that something in the window of `toplevel` is `done` of 1000.
    ///
    /// # Errors
    ///
    /// When the object or the toplevel is gone.
    pub fn set_progress(
        &self,
        toplevel: &ObjectId,
        kind: Progress,
        done: u32,
    ) -> Result<(), NotSent> {
        self.set_progress_numbered(toplevel, kind as u32, done)
    }

    /// As [`Taskbar::set_progress`], with the number of the kind, which the
    /// window server refuses when it names none.
    ///
    /// # Errors
    ///
    /// When the object or the toplevel is gone.
    pub fn set_progress_numbered(
        &self,
        toplevel: &ObjectId,
        kind: u32,
        done: u32,
    ) -> Result<(), NotSent> {
        let args = [Argument::Object(toplevel.clone()), Argument::Uint(kind), Argument::Uint(done)];
        self.send(numbers::SET_PROGRESS, args)
    }

    /// Puts `count` on the button of the program; 0 takes it away.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn set_badge(&self, count: u32) -> Result<(), NotSent> {
        self.send(numbers::SET_BADGE, [Argument::Uint(count)])
    }

    /// Has the button of the window of `toplevel` ask for the person.
    ///
    /// # Errors
    ///
    /// When the object or the toplevel is gone.
    pub fn request_attention(&self, toplevel: &ObjectId) -> Result<(), NotSent> {
        self.send(numbers::REQUEST_ATTENTION, [Argument::Object(toplevel.clone())])
    }
}
