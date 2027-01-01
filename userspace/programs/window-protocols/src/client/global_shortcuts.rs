// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_global_shortcuts_v1` (ADR 1087): the
//! shortcuts it proposes, and what the window server answers and sends
//! when a key is pressed, or a button of the program's in Settings.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with, request, string, text};
use crate::global_shortcuts::{
    COMMAND_MOST, GLOBAL_SHORTCUTS, KEY_MOST, LABEL_MOST, Reason, object::*,
};

/// What the window server told a program of its shortcuts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The command has the key it proposed.
    Accepted {
        /// The command's ID.
        command: String,
        /// The key, as the window server keeps it.
        key: String,
    },
    /// The command has another key than it proposed.
    Changed {
        /// The command's ID.
        command: String,
        /// The key the person chose.
        key: String,
    },
    /// The command has no shortcut.
    Refused {
        /// The command's ID.
        command: String,
        /// Why.
        reason: Reason,
    },
    /// The key of the command went down.
    Pressed(String),
    /// The key of the command, or one of its modifiers, was let go.
    Released(String),
    /// The person pressed the command's button in Settings.
    Run(String),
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
            (ACCEPTED, [Argument::Str(Some(command)), Argument::Str(Some(key))]) => {
                Some(Told::Accepted { command: string(command), key: string(key) })
            }
            (CHANGED, [Argument::Str(Some(command)), Argument::Str(Some(key))]) => {
                Some(Told::Changed { command: string(command), key: string(key) })
            }
            (REFUSED, [Argument::Str(Some(command)), Argument::Uint(reason)]) => {
                Some(Told::Refused { command: string(command), reason: Reason::of(*reason) })
            }
            (PRESSED, [Argument::Str(Some(command))]) => Some(Told::Pressed(string(command))),
            (RELEASED, [Argument::Str(Some(command))]) => Some(Told::Released(string(command))),
            (RUN, [Argument::Str(Some(command))]) => Some(Told::Run(string(command))),
            _ => None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A program's object for proposing shortcuts.
#[derive(Debug)]
pub struct GlobalShortcuts {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl GlobalShortcuts {
    /// Binds the object from the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<GlobalShortcuts, NotSent> {
        let hears = Arc::new(Hears::default());
        let object = bind_with(backend, registry, global, &GLOBAL_SHORTCUTS, hears.clone())?;
        Ok(GlobalShortcuts { backend: backend.clone(), object, hears })
    }

    /// Proposes `key` for the command `command`, which `label` names
    /// to the person.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when a text is over the protocol's limit,
    /// [`NotSent::ZeroByte`] when one has a zero byte in it, and
    /// [`NotSent::Gone`] when the connection is.
    pub fn propose(&self, command: &str, label: &str, key: &str) -> Result<(), NotSent> {
        if command.len() > COMMAND_MOST || label.len() > LABEL_MOST || key.len() > KEY_MOST {
            return Err(NotSent::TooLong);
        }
        if [command, label, key].iter().any(|text| text.contains('\0')) {
            return Err(NotSent::ZeroByte);
        }
        let args = [command, label, key].map(text);
        request(&self.backend, &self.object, PROPOSE, args, None, None).map(|_| ())
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<Told> {
        core::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The program proposes no more: its shortcuts stop working.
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

    fn words(words: &str) -> Argument<ObjectId, OwnedFd> {
        Argument::Str(Some(Box::new(CString::new(words).unwrap())))
    }

    fn event(opcode: u16, args: Vec<Argument<ObjectId, OwnedFd>>) -> Message<ObjectId, OwnedFd> {
        Message { sender_id: ObjectId::null(), opcode, args: args.into_iter().collect() }
    }

    fn connected() -> (Backend, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (Backend::connect(ours).unwrap(), theirs)
    }

    #[test]
    fn what_the_window_server_sends_is_told_in_the_order_it_came() {
        let (backend, _theirs) = connected();
        let hears = Arc::new(Hears::default());
        let events = [
            event(ACCEPTED, vec![words("quick"), words("Ctrl+Alt+Space")]),
            event(CHANGED, vec![words("talk"), words("Ctrl+Alt+T")]),
            event(REFUSED, vec![words("shot"), Argument::Uint(Reason::Taken as u32)]),
            event(PRESSED, vec![words("quick")]),
            event(RELEASED, vec![words("quick")]),
            event(RUN, vec![words("log.open")]),
            // A message of another shape is no event of this object.
            event(PRESSED, vec![Argument::Uint(1)]),
        ];
        for event in events {
            assert!(hears.clone().event(&backend, event).is_none());
        }
        let told = hears.0.lock().unwrap().clone();
        let key = |command: &str, key: &str| (command.to_owned(), key.to_owned());
        let (quick, talk) = (key("quick", "Ctrl+Alt+Space"), key("talk", "Ctrl+Alt+T"));
        assert_eq!(
            told,
            vec![
                Told::Accepted { command: quick.0.clone(), key: quick.1 },
                Told::Changed { command: talk.0, key: talk.1 },
                Told::Refused { command: "shot".to_owned(), reason: Reason::Taken },
                Told::Pressed(quick.0.clone()),
                Told::Released(quick.0),
                Told::Run("log.open".to_owned()),
            ]
        );
    }

    #[test]
    fn a_text_over_the_limit_or_with_a_zero_byte_is_not_sent() {
        let (backend, _theirs) = connected();
        let shortcuts = GlobalShortcuts {
            backend,
            object: ObjectId::null(),
            hears: Arc::new(Hears::default()),
        };
        let long = "x".repeat(COMMAND_MOST + 1);
        assert_eq!(shortcuts.propose(&long, "Open", "Ctrl+Alt+O"), Err(NotSent::TooLong));
        let long = "x".repeat(LABEL_MOST + 1);
        assert_eq!(shortcuts.propose("open", &long, "Ctrl+Alt+O"), Err(NotSent::TooLong));
        let long = "x".repeat(KEY_MOST + 1);
        assert_eq!(shortcuts.propose("open", "Open", &long), Err(NotSent::TooLong));
        assert_eq!(shortcuts.propose("op\0en", "Open", "Ctrl+Alt+O"), Err(NotSent::ZeroByte));
        // Within the limits it goes as far as the object, which is gone.
        assert_eq!(shortcuts.propose("open", "Open", "Ctrl+Alt+O"), Err(NotSent::Gone));
    }
}
