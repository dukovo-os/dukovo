// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_permissions_v1` (ADR 1270): the permissions
//! it asks for, where each stands, and what became of what it asked.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with, request, string, text};
use crate::permissions::{Outcome, PERMISSION_MOST, PERMISSIONS, REASON_MOST, State, object::*};

/// What the window server told a program of its permissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The permission stands so from now on.
    State {
        /// Its name.
        permission: String,
        /// Where it stands.
        state: State,
    },
    /// The oldest request for the permission is done with.
    Answered {
        /// Its name.
        permission: String,
        /// What became of the request.
        outcome: Outcome,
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
            (STATE, [Argument::Str(Some(permission)), Argument::Uint(state)]) => {
                Some(Told::State { permission: string(permission), state: State::of(*state) })
            }
            (ANSWERED, [Argument::Str(Some(permission)), Argument::Uint(outcome)]) => {
                let outcome = Outcome::of(*outcome);
                Some(Told::Answered { permission: string(permission), outcome })
            }
            _ => None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A program's object for asking for permissions.
#[derive(Debug)]
pub struct Permissions {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl Permissions {
    /// Binds the object from the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<Permissions, NotSent> {
        let hears = Arc::new(Hears::default());
        let object = bind_with(backend, registry, global, &PERMISSIONS, hears.clone())?;
        Ok(Permissions { backend: backend.clone(), object, hears })
    }

    /// Asks for `permission`, for `reason`, after the key or button event
    /// `serial`.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when a text is over the protocol's limit,
    /// [`NotSent::ZeroByte`] when one has a zero byte in it, and
    /// [`NotSent::Gone`] when the connection is.
    pub fn ask(&self, permission: &str, reason: &str, serial: u32) -> Result<(), NotSent> {
        if permission.len() > PERMISSION_MOST || reason.len() > REASON_MOST {
            return Err(NotSent::TooLong);
        }
        if [permission, reason].iter().any(|text| text.contains('\0')) {
            return Err(NotSent::ZeroByte);
        }
        let args = [text(permission), text(reason), Argument::Uint(serial)];
        request(&self.backend, &self.object, ASK, args, None, None).map(|_| ())
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<Told> {
        core::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The program asks no more: a card of its goes away.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn stop(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, DESTROY, [], None, None).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn what_the_window_server_sends_is_told_in_the_order_it_came() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let hears = Arc::new(Hears::default());
        let event = |opcode: u16, number: u32| {
            let permission = CString::new("screen.capture").unwrap();
            let args = [Argument::Str(Some(Box::new(permission))), Argument::Uint(number)];
            Message { sender_id: ObjectId::null(), opcode, args: args.into_iter().collect() }
        };
        for event in [event(STATE, 3), event(ANSWERED, 0), event(7, 0)] {
            assert!(hears.clone().event(&backend, event).is_none());
        }
        let permission = || "screen.capture".to_owned();
        let told = hears.0.lock().unwrap().clone();
        assert_eq!(
            told,
            [
                Told::State { permission: permission(), state: State::GrantedOnce },
                Told::Answered { permission: permission(), outcome: Outcome::Decided },
            ]
        );
    }

    #[test]
    fn a_text_over_the_limit_or_with_a_zero_byte_is_not_sent() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let object = ObjectId::null();
        let permissions = Permissions { backend, object, hears: Arc::new(Hears::default()) };
        let long = "x".repeat(PERMISSION_MOST + 1);
        assert_eq!(permissions.ask(&long, "To show it", 1), Err(NotSent::TooLong));
        let long = "x".repeat(REASON_MOST + 1);
        assert_eq!(permissions.ask("fonts", &long, 1), Err(NotSent::TooLong));
        assert_eq!(permissions.ask("fonts", "To\0show it", 1), Err(NotSent::ZeroByte));
        // Within the limits it goes as far as the object, which is gone.
        assert_eq!(permissions.ask("fonts", "To show it", 1), Err(NotSent::Gone));
    }
}
