// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_launchers_v1` (ADR 1408): the launchers it
//! adds to the menus, and what the window server answers.

use std::os::fd::{AsRawFd as _, OwnedFd};
use std::sync::{Arc, Mutex, PoisonError};

use sysapi::memory::MemoryFile;
use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with, request, string, text};
use crate::launchers::{ID_MOST, LAUNCHERS, Reason, SIDES, TEXT_MOST, object::*};

/// What the window server told a program of the launchers its app added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The app has the launcher of this ID.
    Listed(String),
    /// Every launcher it has was listed.
    Ready,
    /// The launcher of this ID is in the menus.
    Added(String),
    /// The launcher is not added, changed or removed.
    Refused {
        /// Its ID.
        id: String,
        /// Why.
        reason: Reason,
    },
    /// The launcher of this ID is gone: the person removed it, or the
    /// program did. [`Launchers::let_go`] says that the program knows.
    Removed(String),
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
            (LISTED, [Argument::Str(Some(id))]) => Some(Told::Listed(string(id))),
            (READY, []) => Some(Told::Ready),
            (ADDED, [Argument::Str(Some(id))]) => Some(Told::Added(string(id))),
            (REFUSED, [Argument::Str(Some(id)), Argument::Uint(reason)]) => {
                Some(Told::Refused { id: string(id), reason: Reason::of(*reason) })
            }
            (REMOVED, [Argument::Str(Some(id))]) => Some(Told::Removed(string(id))),
            _ => None,
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A picture of a launcher: `side` times `side` pixels of four bytes, blue,
/// green, red and how much it covers, with the colors times that.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    /// How many pixels it has on a side, one of [`SIDES`].
    pub side: u32,
    /// The pixels, row after row.
    pub pixels: &'a [u8],
}

/// A program's object for the launchers that its app adds.
#[derive(Debug)]
pub struct Launchers {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl Launchers {
    /// Binds the object from the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<Launchers, NotSent> {
        let hears = Arc::new(Hears::default());
        let object = bind_with(backend, registry, global, &LAUNCHERS, hears.clone())?;
        Ok(Launchers { backend: backend.clone(), object, hears })
    }

    /// Adds the launcher `id`, or changes the app's launcher of that ID:
    /// people call it `name`, and `summary` is what the app says it is.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when a text or the picture is over the
    /// protocol's limit or the picture is not its side's pixels,
    /// [`NotSent::ZeroByte`] when a text has a zero byte in it, and
    /// [`NotSent::Gone`] when the connection is, or there is no memory for
    /// the picture.
    pub fn add(
        &self,
        id: &str,
        (name, summary): (&str, &str),
        picture: Picture<'_>,
    ) -> Result<(), NotSent> {
        let Picture { side, pixels } = picture;
        let bytes = side.checked_mul(side).and_then(|all| all.checked_mul(4));
        let whole = bytes.is_some_and(|bytes| bytes as usize == pixels.len());
        if [name, summary].iter().any(|text| text.len() > TEXT_MOST)
            || id.len() > ID_MOST
            || !SIDES.contains(&side)
            || !whole
        {
            return Err(NotSent::TooLong);
        }
        if [id, name, summary].iter().any(|text| text.contains('\0')) {
            return Err(NotSent::ZeroByte);
        }
        let file = MemoryFile::sealed_with([pixels]).map_err(|_| NotSent::Gone)?;
        let texts = [id, name, summary].map(text);
        let args = texts.into_iter().chain([Argument::Fd(file.as_raw_fd()), Argument::Uint(side)]);
        request(&self.backend, &self.object, ADD, args, None, None).map(|_| ())
    }

    /// Removes the app's launcher `id`.
    ///
    /// # Errors
    ///
    /// As [`Launchers::add`].
    pub fn remove(&self, id: &str) -> Result<(), NotSent> {
        self.of(REMOVE, id)
    }

    /// Says that the program let go of what it kept for the launcher `id`,
    /// which [`Told::Removed`] said is gone. Until then the app is told so
    /// each time it binds the object.
    ///
    /// # Errors
    ///
    /// As [`Launchers::add`].
    pub fn let_go(&self, id: &str) -> Result<(), NotSent> {
        self.of(LET_GO, id)
    }

    /// Sends the request `opcode`, whose one argument is the launcher `id`.
    fn of(&self, opcode: u16, id: &str) -> Result<(), NotSent> {
        if id.len() > ID_MOST {
            return Err(NotSent::TooLong);
        }
        if id.contains('\0') {
            return Err(NotSent::ZeroByte);
        }
        request(&self.backend, &self.object, opcode, [text(id)], None, None).map(|_| ())
    }

    /// What the window server told since this was last asked, in the order
    /// it was told.
    pub fn told(&self) -> Vec<Told> {
        core::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The program hears no more of its app's launchers, which stay. What
    /// the person was asked and has not answered is taken back.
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
            event(LISTED, vec![words("maps")]),
            event(READY, vec![]),
            event(ADDED, vec![words("mail")]),
            event(REFUSED, vec![words("news"), Argument::Uint(Reason::Full as u32)]),
            event(REMOVED, vec![words("maps")]),
            // A message of another shape is no event of this object.
            event(ADDED, vec![Argument::Uint(1)]),
        ];
        for event in events {
            assert!(hears.clone().event(&backend, event).is_none());
        }
        let told = hears.0.lock().unwrap().clone();
        assert_eq!(
            told,
            [
                Told::Listed("maps".into()),
                Told::Ready,
                Told::Added("mail".into()),
                Told::Refused { id: "news".into(), reason: Reason::Full },
                Told::Removed("maps".into()),
            ]
        );
    }

    #[test]
    fn what_the_window_server_would_end_the_program_for_is_not_sent() {
        let (backend, _theirs) = connected();
        let launchers =
            Launchers { backend, object: ObjectId::null(), hears: Arc::new(Hears::default()) };
        let pixels = vec![0; 64 * 64 * 4];
        let add = |id: &str, name: &str, side: u32, pixels: &[u8]| {
            launchers.add(id, (name, ""), Picture { side, pixels })
        };
        let long = "x".repeat(TEXT_MOST + 1);
        assert_eq!(add(&long, "Maps", 64, &pixels), Err(NotSent::TooLong));
        assert_eq!(add("maps", &long, 64, &pixels), Err(NotSent::TooLong));
        assert_eq!(add("maps", "Maps", 63, &pixels), Err(NotSent::TooLong));
        for side in [0, 31, 257, u32::MAX] {
            let pixels = vec![0; if side < 300 { side * side * 4 } else { 0 } as usize];
            assert_eq!(add("maps", "Maps", side, &pixels), Err(NotSent::TooLong), "{side}");
        }
        assert_eq!(add("ma\0ps", "Maps", 64, &pixels), Err(NotSent::ZeroByte));
        assert_eq!(launchers.remove(&long), Err(NotSent::TooLong));
        assert_eq!(launchers.remove("ma\0ps"), Err(NotSent::ZeroByte));
        assert_eq!(launchers.let_go("ma\0ps"), Err(NotSent::ZeroByte));
        // Within the limits it goes as far as the object, which is gone.
        assert_eq!(add("maps", "Maps", 64, &pixels), Err(NotSent::Gone));
        assert_eq!(launchers.remove("maps"), Err(NotSent::Gone));
    }
}
