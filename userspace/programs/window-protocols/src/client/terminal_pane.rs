// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's side of `dukovo_terminal_pane_v1` (ADR 1476): the system's
//! Terminal in a place of its window.

use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind, request, text};
use crate::terminal_pane::{Answer, FOLDER_MOST, LINE_MOST, PANE, PANES, State, pane, panes};

/// What the window server told an app of one of its panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// There is this of a Terminal from now on.
    State(State),
    /// What became of the line of this number.
    Answer(u32, Answer),
    /// A command ended in it: what the app shows may be old.
    CommandEnded,
    /// The person closed it. What runs in it goes on.
    ClosedByPerson,
}

/// What a pane heard since the app last looked.
#[derive(Debug, Default)]
struct Hears(Mutex<Vec<Told>>);

impl ObjectData for Hears {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let told = match (event.opcode, &event.args[..]) {
            (pane::STATE, &[Argument::Uint(state)]) => Some(Told::State(State::of(state))),
            (pane::ANSWER, &[Argument::Uint(number), Argument::Uint(answer)]) => {
                Some(Told::Answer(number, Answer::of(answer)))
            }
            (pane::COMMAND_ENDED, []) => Some(Told::CommandEnded),
            (pane::CLOSED_BY_PERSON, []) => Some(Told::ClosedByPerson),
            _ => None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// An app's object for making panes.
#[derive(Debug)]
pub struct TerminalPanes {
    backend: Backend,
    object: ObjectId,
}

impl TerminalPanes {
    /// Binds the object from the global `global` of `registry`, which the
    /// window server offers to apps.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<TerminalPanes, NotSent> {
        let object = bind(backend, registry, global, &PANES)?;
        Ok(TerminalPanes { backend: backend.clone(), object })
    }

    /// Makes a pane of the window whose own surface is `surface`, with no
    /// Terminal in it yet. The app has no more than
    /// [`PANES_MOST`](crate::terminal_pane::PANES_MOST).
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn pane(&self, surface: &ObjectId) -> Result<TerminalPane, NotSent> {
        let hears = Arc::new(Hears::default());
        let args = [Argument::NewId(ObjectId::null()), Argument::Object(surface.clone())];
        let made = Some((&PANE, PANE.version));
        let data = Some(hears.clone() as Arc<dyn ObjectData>);
        let object = request(&self.backend, &self.object, panes::PANE, args, data, made)?;
        Ok(TerminalPane { backend: self.backend.clone(), object, hears })
    }
}

/// One Terminal in a window of an app.
#[derive(Debug)]
pub struct TerminalPane {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl TerminalPane {
    /// Asks for a Terminal in the folder that is open as `open`, whose path
    /// is `folder`, after the key or button event `serial`, or with 0 after
    /// the person's yes to the permission.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when the path is over the protocol's limit,
    /// [`NotSent::ZeroByte`] when it has a zero byte in it, and
    /// [`NotSent::Gone`] when the connection is.
    pub fn open(&self, folder: &str, open: BorrowedFd<'_>, serial: u32) -> Result<(), NotSent> {
        is_good(folder, FOLDER_MOST)?;
        let args = [text(folder), Argument::Fd(open.as_raw_fd()), Argument::Uint(serial)];
        self.asks(pane::OPEN, args)
    }

    /// Names the place of the Terminal: its corner from that of the window's
    /// geometry, and its width and height. It counts with what the app draws
    /// next. One of no size puts the Terminal away.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn place(&self, x: i32, y: i32, width: i32, height: i32) -> Result<(), NotSent> {
        self.asks(pane::PLACE, [x, y, width, height].map(Argument::Int))
    }

    /// Asks for the line `line` at the prompt, after the event `serial`. What
    /// became of it is told by `number`.
    ///
    /// # Errors
    ///
    /// As [`TerminalPane::open`], of the line.
    pub fn line(&self, number: u32, line: &str, serial: u32) -> Result<(), NotSent> {
        is_good(line, LINE_MOST)?;
        self.asks(pane::LINE, [Argument::Uint(number), text(line), Argument::Uint(serial)])
    }

    /// Asks, after the event `serial`, for the Terminal back that the person
    /// gave a window of its own.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn take_back(&self, serial: u32) -> Result<(), NotSent> {
        self.asks(pane::TAKE_BACK, [Argument::Uint(serial)])
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<Told> {
        core::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The app lets go of the pane. What runs in its Terminal goes on, in a
    /// window of its own.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn close(self) -> Result<(), NotSent> {
        self.asks(pane::DESTROY, [])
    }

    fn asks<const N: usize>(
        &self,
        opcode: u16,
        args: [Argument<ObjectId, std::os::fd::RawFd>; N],
    ) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }
}

/// Whether the window server takes `text`, which is to have no more than
/// `most` bytes: it ends the connection of who sends another.
fn is_good(text: &str, most: usize) -> Result<(), NotSent> {
    match text {
        _ if text.len() > most => Err(NotSent::TooLong),
        _ if text.contains('\0') => Err(NotSent::ZeroByte),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn what_the_window_server_sends_is_told_in_the_order_it_came() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let hears = Arc::new(Hears::default());
        let event = |opcode: u16, numbers: &[u32]| Message {
            sender_id: ObjectId::null(),
            opcode,
            args: numbers.iter().copied().map(Argument::Uint).collect(),
        };
        let sent = [
            event(pane::STATE, &[2]),
            event(pane::ANSWER, &[7, 0]),
            event(pane::COMMAND_ENDED, &[]),
            event(pane::CLOSED_BY_PERSON, &[]),
            event(9, &[]),
        ];
        for event in sent {
            assert!(hears.clone().event(&backend, event).is_none());
        }
        let told = hears.0.lock().unwrap().clone();
        let there = Told::Answer(7, Answer::There);
        let (shown, ended) = (Told::State(State::Shown), Told::CommandEnded);
        assert_eq!(told, [shown, there, ended, Told::ClosedByPerson]);
    }

    #[test]
    fn a_text_that_the_window_server_would_end_the_connection_for_is_not_sent() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let (object, hears) = (ObjectId::null(), Arc::new(Hears::default()));
        let pane = TerminalPane { backend, object, hears };
        let long = "x".repeat(FOLDER_MOST + 1);
        assert_eq!(pane.open(&long, theirs.as_fd(), 1), Err(NotSent::TooLong));
        assert_eq!(pane.open("/a\0b", theirs.as_fd(), 1), Err(NotSent::ZeroByte));
        assert_eq!(pane.line(1, &"x".repeat(LINE_MOST + 1), 1), Err(NotSent::TooLong));
        assert_eq!(pane.line(1, "git\0status", 1), Err(NotSent::ZeroByte));
        // Within the limits it goes as far as the object, which is gone.
        assert_eq!(pane.line(1, "git status", 1), Err(NotSent::Gone));
    }
}
