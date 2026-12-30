// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_tabs_v1`: which of its windows go together
//! as tabs, and what its Window menu asks for.

use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind, request};
use crate::tabs::{MANAGER, Mode, NAME_MOST, manager, object};

/// What the window server told of a window as a tab, in the order it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// The person asks for a new tab beside the window.
    NewTab,
    /// Where the window is among the tabs.
    Tabs(Among),
}

/// Where a window is among the tabs of its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Among {
    /// Which tab it is, counted from 0.
    pub place: u32,
    /// How many tabs the frame has.
    pub count: u32,
    /// How many windows in other frames go together with it.
    pub others: u32,
}

impl Default for Among {
    /// The only window of its frame, with no other to go together with.
    fn default() -> Among {
        Among { place: 0, count: 1, others: 0 }
    }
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
            (object::NEW_TAB, []) => Told::NewTab,
            (
                object::TABS,
                &[Argument::Uint(place), Argument::Uint(count), Argument::Uint(others)],
            ) => Told::Tabs(Among { place, count, others }),
            _ => return None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A window's tabs object.
#[derive(Debug)]
pub struct Tabs {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl Tabs {
    /// Makes the tabs object of `toplevel`, with a manager bound from the
    /// global `global` of `registry` and let go again.
    ///
    /// # Errors
    ///
    /// When the registry or the toplevel is gone.
    pub fn of(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
        toplevel: &ObjectId,
    ) -> Result<Tabs, NotSent> {
        let made = bind(backend, registry, global, &MANAGER)?;
        let hears = Arc::new(Hears::default());
        let get = [Argument::NewId(ObjectId::null()), Argument::Object(toplevel.clone())];
        let makes = Some(hears.clone() as Arc<dyn ObjectData>);
        let object = request(backend, &made, manager::GET_TABS, get, makes, None)?;
        request(backend, &made, manager::DESTROY, [], None, None)?;
        Ok(Tabs { backend: backend.clone(), object, hears })
    }

    /// What the window server told since this was last asked.
    pub fn told(&self) -> Vec<Told> {
        std::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn send<const N: usize>(
        &self,
        opcode: u16,
        args: [Argument<ObjectId, RawFd>; N],
    ) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// Says whether the window opens as a tab, what its bar shows
    /// ([`object::ALWAYS`], [`object::MAKES_TABS`]), and the name of the
    /// group of windows it goes together with.
    ///
    /// # Errors
    ///
    /// When the name is longer than [`NAME_MOST`] or has a zero byte, or the
    /// object is gone.
    pub fn set_group(&self, mode: Mode, flags: u32, name: &str) -> Result<(), NotSent> {
        if name.len() > NAME_MOST {
            return Err(NotSent::TooLong);
        }
        self.set_group_numbered(mode as u32, flags, name)
    }

    /// As [`Tabs::set_group`], with the number of the mode and a name of any
    /// length: the window server refuses what the protocol does not have.
    ///
    /// # Errors
    ///
    /// When the name has a zero byte, or the object is gone.
    pub fn set_group_numbered(&self, mode: u32, flags: u32, name: &str) -> Result<(), NotSent> {
        let name = CString::new(name).map_err(|_| NotSent::ZeroByte)?;
        let args =
            [Argument::Uint(mode), Argument::Uint(flags), Argument::Str(Some(Box::new(name)))];
        self.send(object::SET_GROUP, args)
    }

    /// Asks for the window to be the tab after the one of `sibling`, another
    /// toplevel of the program.
    ///
    /// # Errors
    ///
    /// When the object or the toplevel is gone.
    pub fn open_beside(&self, sibling: &ObjectId) -> Result<(), NotSent> {
        self.send(object::OPEN_BESIDE, [Argument::Object(sibling.clone())])
    }

    /// Asks for the tab after the one in front.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn show_next(&self) -> Result<(), NotSent> {
        self.send(object::SHOW_NEXT, [])
    }

    /// Asks for the tab before the one in front.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn show_previous(&self) -> Result<(), NotSent> {
        self.send(object::SHOW_PREVIOUS, [])
    }

    /// Asks for a frame of the window's own.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn move_out(&self) -> Result<(), NotSent> {
        self.send(object::MOVE_OUT, [])
    }

    /// Asks for every window of the group in this one's frame.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn merge_all(&self) -> Result<(), NotSent> {
        self.send(object::MERGE_ALL, [])
    }

    /// Destroys the object: the window is alone in its frame from here on.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn destroy(self) -> Result<(), NotSent> {
        self.send(object::DESTROY, [])
    }
}
