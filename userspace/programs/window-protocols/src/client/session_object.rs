// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_session_v1`: what it hears of the
//! person's session signing out and of a newer version of itself, and
//! what it answers a sign-out with.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind, request, string};
use crate::session::{MANAGER, manager, object};

/// What the window server told a program of the person's session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The session is signing out.
    SigningOut {
        /// Names this sign-out.
        serial: u32,
        /// Whether nothing can hold it.
        forced: bool,
    },
    /// The person canceled the sign-out of `serial`.
    SignOutCanceled {
        /// The sign-out's.
        serial: u32,
    },
    /// A newer version of the program is installed.
    Updated {
        /// The new version.
        version: String,
    },
    /// The answer to [`Session::verify_person`] `id`.
    Verified {
        /// The program's number for the request.
        id: u32,
        /// One of `dukovo_session_v1`'s results.
        result: u32,
        /// Why nobody could be asked, or nothing.
        reason: String,
    },
}

/// What the object heard since the program last looked.
#[derive(Debug, Default)]
struct Hears(Mutex<Vec<Told>>);

impl ObjectData for Hears {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let told = match (event.opcode, &event.args[..]) {
            (object::SIGNING_OUT, &[Argument::Uint(serial), Argument::Uint(forced)]) => {
                Some(Told::SigningOut { serial, forced: forced != 0 })
            }
            (object::SIGN_OUT_CANCELED, &[Argument::Uint(serial)]) => {
                Some(Told::SignOutCanceled { serial })
            }
            (object::UPDATED, [Argument::Str(Some(version))]) => {
                Some(Told::Updated { version: string(version) })
            }
            (
                object::VERIFIED,
                [Argument::Uint(id), Argument::Uint(result), Argument::Str(Some(reason))],
            ) => Some(Told::Verified { id: *id, result: *result, reason: string(reason) }),
            _ => None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A program's session object.
#[derive(Debug)]
pub struct Session {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl Session {
    /// Makes a session object with a manager bound from the global
    /// `global` of `registry` and let go again: the object outlives it.
    ///
    /// # Errors
    ///
    /// [`NotSent::Older`] from a window server with no session objects,
    /// which has version 1, and [`NotSent::Gone`] when the registry is.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<Session, NotSent> {
        if global.1 < 2 {
            return Err(NotSent::Older);
        }
        let manager_object = bind(backend, registry, global, &MANAGER)?;
        let hears = Arc::new(Hears::default());
        let get = [Argument::NewId(ObjectId::null())];
        let makes = Some(hears.clone() as Arc<dyn ObjectData>);
        let object = request(backend, &manager_object, manager::GET_SESSION, get, makes, None)?;
        request(backend, &manager_object, manager::DESTROY, [], None, None)?;
        Ok(Session { backend: backend.clone(), object, hears })
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<Told> {
        std::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Asks the session to confirm the person for the toplevel of
    /// `surface`, under the program's number `id`, saying `reason`; a yes
    /// at most `within_ms` old counts.
    ///
    /// # Errors
    ///
    /// When the object or the surface is gone, or `reason` holds a NUL.
    pub fn verify_person(
        &self,
        id: u32,
        surface: &ObjectId,
        reason: &str,
        within_ms: u32,
    ) -> Result<(), NotSent> {
        let reason = std::ffi::CString::new(reason).map_err(|_| NotSent::Gone)?;
        let args = [
            Argument::Uint(id),
            Argument::Object(surface.clone()),
            Argument::Str(Some(Box::new(reason))),
            Argument::Uint(within_ms),
        ];
        request(&self.backend, &self.object, object::VERIFY_PERSON, args, None, None).map(|_| ())
    }

    /// Says that the toplevel of `surface` holds the sign-out of
    /// `serial` back.
    ///
    /// # Errors
    ///
    /// When the object or the surface is gone.
    pub fn unsaved(&self, serial: u32, surface: &ObjectId) -> Result<(), NotSent> {
        let args = [Argument::Uint(serial), Argument::Object(surface.clone())];
        request(&self.backend, &self.object, object::UNSAVED, args, None, None).map(|_| ())
    }

    /// Says that the program has said all it will for the sign-out of
    /// `serial`.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn done(&self, serial: u32) -> Result<(), NotSent> {
        let args = [Argument::Uint(serial)];
        request(&self.backend, &self.object, object::DONE, args, None, None).map(|_| ())
    }
}
