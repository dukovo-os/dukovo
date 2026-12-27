// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_drag_v1` (ADR 1227): which keys the person
//! holds while they drag something over it, and where the picture lies.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with};
use crate::drag::{DRAG, Held, object};

/// What the window server said of drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// The keys that are held while a drag is over the program.
    Held(Held),
    /// Where the drag's picture lies from the pointer: its corner, and its
    /// width and height, both zero where there is none.
    Picture((i32, i32), (i32, i32)),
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
            (object::HELD, &[Argument::Uint(bits)]) => Told::Held(Held::of(bits)),
            (
                object::PICTURE,
                &[Argument::Int(x), Argument::Int(y), Argument::Int(width), Argument::Int(height)],
            ) => Told::Picture((x, y), (width, height)),
            _ => return None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// What a program is told of drags by
/// (`protocols/dukovo-drag-v1.xml`).
#[derive(Debug)]
pub struct Drag {
    hears: Arc<Hears>,
}

impl Drag {
    /// Binds the object from the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(backend: &Backend, registry: &ObjectId, global: Global) -> Result<Drag, NotSent> {
        let hears = Arc::new(Hears::default());
        bind_with(backend, registry, global, &DRAG, hears.clone())?;
        Ok(Drag { hears })
    }

    /// What the window server said since this was last asked, in order.
    pub fn told(&self) -> Vec<Told> {
        std::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
