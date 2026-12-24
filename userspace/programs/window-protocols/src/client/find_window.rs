// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_find_window_v1` (ADR 1239): whether
//! another process has a window the person can be shown, and showing it.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with, halves, long, request};
use crate::find_window::{FIND_WINDOW, object};

/// What the window server answered of a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// The number of the process.
    pub process: u64,
    /// Whether there is a window to show the person.
    pub has: bool,
}

/// What came and was not taken yet.
#[derive(Debug, Default)]
struct Hears(Mutex<Vec<Found>>);

impl ObjectData for Hears {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        if let (object::FOUND, &[Argument::Uint(high), Argument::Uint(low), Argument::Uint(has)]) =
            (event.opcode, &event.args[..])
        {
            let found = Found { process: long(high, low), has: has != 0 };
            self.0.lock().unwrap_or_else(PoisonError::into_inner).push(found);
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// What finds the window of a process and shows it
/// (`protocols/dukovo-find-window-v1.xml`).
#[derive(Debug)]
pub struct FindWindow {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl FindWindow {
    /// Binds the object from the global `global` of `registry`, which the
    /// window server offers to the person's own programs alone.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<FindWindow, NotSent> {
        let hears = Arc::new(Hears::default());
        let object = bind_with(backend, registry, global, &FIND_WINDOW, hears.clone())?;
        Ok(FindWindow { backend: backend.clone(), object, hears })
    }

    /// Asks whether the process of the number `process` has a window to
    /// show, which [`FindWindow::found`] tells. The answers come in the
    /// order of the questions.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn find(&self, process: u64) -> Result<(), NotSent> {
        let args = halves(process);
        request(&self.backend, &self.object, object::FIND, args, None, None).map(|_| ())
    }

    /// Has the person be shown the window of the process of the number
    /// `process`, as they asked by the input event of `serial`.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn show(&self, process: u64, serial: u32) -> Result<(), NotSent> {
        let [high, low] = halves(process);
        let args = [high, low, Argument::Uint(serial)];
        request(&self.backend, &self.object, object::SHOW, args, None, None).map(|_| ())
    }

    /// What the window server answered since this was last asked, in order.
    pub fn found(&self) -> Vec<Found> {
        std::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
