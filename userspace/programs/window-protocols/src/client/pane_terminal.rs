// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The side of the Terminal in a pane of `dukovo_pane_terminal_v1`
//! (ADR 1476).

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with, request, string};
use crate::pane_terminal::{PANE_TERMINAL, Why, object};
use crate::terminal_pane::Answer;

/// What the window server told the Terminal of a pane.
#[derive(Debug)]
pub enum Told {
    /// The folder it is to open in.
    Folder {
        /// The path that the app named.
        path: String,
        /// The folder that the app has open.
        open: OwnedFd,
    },
    /// The app asks for a line at the prompt.
    Lay {
        /// The number to answer by.
        number: u32,
        /// The line.
        line: String,
        /// The name of the app.
        from: String,
    },
    /// It is in no pane any more.
    Left(Why),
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
        let mut args = event.args.into_iter();
        let told = match (event.opcode, args.next(), args.next(), args.next()) {
            (object::FOLDER, Some(Argument::Str(Some(path))), Some(Argument::Fd(open)), None) => {
                Some(Told::Folder { path: string(&path), open })
            }
            (
                object::LAY,
                Some(Argument::Uint(number)),
                Some(Argument::Str(Some(line))),
                Some(Argument::Str(Some(from))),
            ) => Some(Told::Lay { number, line: string(&line), from: string(&from) }),
            (object::LEFT, Some(Argument::Uint(why)), None, None) => Some(Told::Left(Why::of(why))),
            _ => None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The object of the Terminal in a pane.
#[derive(Debug)]
pub struct PaneTerminal {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl PaneTerminal {
    /// Binds the object from the global `global` of `registry`, which the
    /// window server offers to a Terminal that it had started for a pane and
    /// to no other program.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<PaneTerminal, NotSent> {
        let hears = Arc::new(Hears::default());
        let object = bind_with(backend, registry, global, &PANE_TERMINAL, hears.clone())?;
        Ok(PaneTerminal { backend: backend.clone(), object, hears })
    }

    /// Says that the xdg toplevel `window`, which has not shown yet, is the
    /// one for the pane.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn take(&self, window: &ObjectId) -> Result<(), NotSent> {
        self.says(object::TAKE, [Argument::Object(window.clone())])
    }

    /// Says that it opens in no folder such as it was given, and ends.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn no_folder(&self) -> Result<(), NotSent> {
        self.says(object::NO_FOLDER, [])
    }

    /// Says what became of the line `number`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn laid(&self, number: u32, answer: Answer) -> Result<(), NotSent> {
        self.says(object::LAID, [number, answer as u32].map(Argument::Uint))
    }

    /// Says that a command ended.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn command_ended(&self) -> Result<(), NotSent> {
        self.says(object::COMMAND_ENDED, [])
    }

    /// Says what it does now that it is in no pane: it `stays`, as something
    /// runs in it, or it ends.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn decides(&self, stays: bool) -> Result<(), NotSent> {
        self.says(if stays { object::STAYS } else { object::ENDS }, [])
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<Told> {
        core::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn says<const N: usize>(
        &self,
        opcode: u16,
        args: [Argument<ObjectId, std::os::fd::RawFd>; N],
    ) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn the_folder_and_a_line_are_told_as_they_came_and_what_is_no_event_is_not() {
        let (ours, folder) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let hears = Arc::new(Hears::default());
        let words = |words: &str| Argument::Str(Some(Box::new(CString::new(words).unwrap())));
        let event = |opcode: u16, args: Vec<Argument<ObjectId, OwnedFd>>| {
            let args = args.into_iter().collect();
            assert!(
                hears
                    .clone()
                    .event(&backend, Message { sender_id: ObjectId::null(), opcode, args })
                    .is_none()
            );
        };
        event(object::FOLDER, vec![words("/home/alex/draw"), Argument::Fd(folder.into())]);
        event(object::LAY, vec![Argument::Uint(3), words("make"), words("Draw")]);
        event(object::LEFT, vec![Argument::Uint(1)]);
        event(object::LEFT, vec![words("later")]);
        let told = core::mem::take(&mut *hears.0.lock().unwrap());
        let [Told::Folder { path, .. }, Told::Lay { number: 3, line, from }, Told::Left(why)] =
            &told[..]
        else {
            panic!("{told:?}")
        };
        assert_eq!((&**path, &**line, &**from), ("/home/alex/draw", "make", "Draw"));
        assert_eq!(*why, Why::NotAllowed);
    }
}
