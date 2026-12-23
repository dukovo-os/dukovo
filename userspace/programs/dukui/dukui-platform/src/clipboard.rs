// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard: what the person copied, offered by its kinds (MIME
//! types) and read one kind at a time through a pipe (section 16.5 of the
//! design).
//!
//! A [`Clipboard`] is the handle a platform gives the app's UI thread
//! ([`crate::Platform::clipboard`]). Setting the selection and reading it
//! are two different acts on the window server: the program offers the
//! kinds it holds and serves one kind's bytes when a reader asks, and a
//! reader learns the kinds first ([`crate::Event::Clipboard`]) and the
//! bytes of one kind only when it asks for them, which the window server
//! allows to the window with the keyboard and only a moment after its
//! input (section 45.4).
//!
//! [`Memory`] is the clipboard of the platform with no screen, which tests
//! read and fill. The window server's is in `wayland::clipboard`.

use std::fmt;
use std::io::{self, PipeReader, PipeWriter};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::PlatformError;

/// The kind that password managers and clipboard histories read as "do
/// not keep this" (the convention of KDE's Klipper, which other histories
/// follow). An offer marked sensitive carries it.
pub const SENSITIVE_HINT: &str = "x-kde-passwordManagerHint";

/// What the hint's kind holds when it is read.
const SENSITIVE_VALUE: &[u8] = b"secret";

/// One kind of what is on the clipboard, with its bytes.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Content {
    /// The kind, as a MIME type: `text/plain;charset=utf-8`.
    pub mime: String,
    /// The bytes of that kind.
    pub bytes: Vec<u8>,
}

/// What a program puts on the clipboard: the same thing in each kind it
/// can be read as.
#[derive(Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Offer {
    /// The kinds, in the order the program prefers them read.
    pub contents: Vec<Content>,
    /// The offer is a secret: it carries [`SENSITIVE_HINT`], so that
    /// clipboard histories leave it out.
    pub sensitive: bool,
}

impl Offer {
    /// The kinds the offer holds, as a reader is told them: the hint
    /// comes last.
    #[must_use]
    pub fn kinds(&self) -> Vec<String> {
        let held = self.contents.iter().map(|content| content.mime.clone());
        held.chain(self.sensitive.then(|| SENSITIVE_HINT.to_owned())).collect()
    }

    /// The bytes of the kind `mime`, if the offer holds it.
    #[must_use]
    pub fn bytes(&self, mime: &str) -> Option<&[u8]> {
        if self.sensitive && mime == SENSITIVE_HINT {
            return Some(SENSITIVE_VALUE);
        }
        self.contents.iter().find(|content| content.mime == mime).map(|content| &content.bytes[..])
    }
}

/// What an offer prints leaves out its bytes, which may be a password.
impl fmt::Debug for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kinds: Vec<(&str, usize)> = (self.contents.iter())
            .map(|content| (content.mime.as_str(), content.bytes.len()))
            .collect();
        f.debug_struct("Offer").field("kinds", &kinds).field("sensitive", &self.sensitive).finish()
    }
}

/// The clipboard of the platform an app's windows are on.
pub trait Clipboard: fmt::Debug + Send + Sync {
    /// Puts `offer` on the clipboard, in place of what was there, as the
    /// result of the window's last key or button press: the window server
    /// takes it only so.
    ///
    /// # Errors
    ///
    /// When the window server lacks a clipboard, no key or button was
    /// pressed in the app's windows yet, or the window server is gone.
    fn set(&self, offer: Offer) -> Result<(), PlatformError>;

    /// Takes away what [`Clipboard::set`] put there last, unless
    /// something was copied since. Does nothing when this program put
    /// nothing there.
    fn clear(&self);

    /// The kinds, as MIME types, that the clipboard holds now, without
    /// their bytes.
    fn kinds(&self) -> Vec<String>;

    /// Asks for the bytes of the kind `mime`, which the clipboard holds.
    /// They come through the pipe whose read end is returned, and its end
    /// is the end of the bytes: the reader may wait on the pipe for as
    /// long as the program that holds the clipboard takes.
    ///
    /// # Errors
    ///
    /// When the clipboard holds no such kind, the window server lacks a
    /// clipboard or is gone, or no pipe can be made.
    fn receive(&self, mime: &str) -> Result<PipeReader, PlatformError>;
}

/// The clipboard of a platform that has none.
#[derive(Debug)]
pub struct Lacking;

impl Clipboard for Lacking {
    fn set(&self, _offer: Offer) -> Result<(), PlatformError> {
        Err(PlatformError::Lacks("a clipboard"))
    }

    fn clear(&self) {}

    fn kinds(&self) -> Vec<String> {
        Vec::new()
    }

    fn receive(&self, _mime: &str) -> Result<PipeReader, PlatformError> {
        Err(PlatformError::Lacks("a clipboard"))
    }
}

/// A pipe and the thread that writes `bytes` into it and closes it, so
/// that a reader that is slow to read never holds up the UI thread: a
/// pipe holds only so much. The read end is returned.
///
/// # Errors
///
/// When the pipe or the thread cannot be made.
pub(crate) fn pipe_with(bytes: Arc<[u8]>) -> io::Result<PipeReader> {
    let (reader, writer) = io::pipe()?;
    serve(writer, bytes)?;
    Ok(reader)
}

/// Writes `bytes` into `writer` on a thread of its own and closes it. A
/// reader that goes away early ends the write, which is its own doing.
///
/// # Errors
///
/// When the thread cannot be made.
pub(crate) fn serve(mut writer: PipeWriter, bytes: Arc<[u8]>) -> io::Result<()> {
    std::thread::Builder::new().name("clipboard-serve".into()).spawn(move || {
        // A reader that closed its end before the last byte wanted no
        // more of them.
        let _ = io::Write::write_all(&mut writer, &bytes);
    })?;
    Ok(())
}

/// The clipboard that tests read and fill, with no window server: what a
/// program sets is kept as it was offered, and what another program
/// copies is put there by [`Memory::put`].
///
/// As the primary selection ([`Memory::serving_later`]) it is stricter,
/// as windowd's is: a paste is served when the platform next turns, by
/// whoever holds the selection then, and while the person has
/// middle-click paste off every selection is refused.
#[derive(Debug, Default)]
pub struct Memory {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    offer: Option<Offer>,
    /// How many times the contents changed.
    generation: u64,
    /// The generation this program's last `set` made.
    ours: Option<u64>,
    /// The change was not yet told as an event.
    untold: bool,
    /// Whether a paste waits for the platform's next turn, as one of
    /// windowd's waits for the program that holds the selection to be
    /// asked and to answer.
    later: bool,
    /// The pastes that wait: each pipe, with the kind it asked for and
    /// the generation it asked of.
    asked: Vec<(PipeWriter, String, u64)>,
    /// Whether every selection is refused, as windowd's primary
    /// selection is while middle-click paste is off.
    refusing: bool,
}

impl Inner {
    fn replace(&mut self, offer: Option<Offer>) -> u64 {
        self.offer = offer;
        self.generation += 1;
        self.untold = true;
        self.generation
    }
}

impl Memory {
    /// A clipboard whose pastes are served when the platform next turns
    /// ([`Memory::serve_asked`]), as the primary selection's are: the
    /// app serves its own selection through windowd, a turn of its loop
    /// later, if it still holds it then.
    pub(crate) fn serving_later() -> Memory {
        let inner = Inner { later: true, ..Inner::default() };
        Memory { inner: Mutex::new(inner) }
    }

    /// Serves the pastes asked for since the last turn, each from what is
    /// held now if it is still what the paste asked of, and otherwise
    /// closes its pipe with nothing written, as a program does that no
    /// longer holds the selection.
    pub(crate) fn serve_asked(&self) {
        let mut inner = self.inner();
        for (pipe, mime, generation) in std::mem::take(&mut inner.asked) {
            let held = inner.offer.as_ref().filter(|_| generation == inner.generation);
            let bytes = held.and_then(|offer| offer.bytes(&mime)).map(Arc::<[u8]>::from);
            if let Some(bytes) = bytes {
                // A pipe that cannot be served is closed with it.
                let _ = serve(pipe, bytes);
            }
        }
    }

    /// Has every selection refused, or taken again: refused, what is held
    /// is dropped, and what is set or put after is canceled, as windowd
    /// does with the primary selection while the person has middle-click
    /// paste off.
    pub(crate) fn set_refusing(&self, refusing: bool) {
        let mut inner = self.inner();
        inner.refusing = refusing;
        if refusing && inner.offer.is_some() {
            inner.replace(None);
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        // The contents stay whole if a thread panicked holding the lock:
        // each change is one assignment.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is on the clipboard, with its bytes.
    #[must_use]
    pub fn contents(&self) -> Option<Offer> {
        self.inner().offer.clone()
    }

    /// Puts `offer` on the clipboard as another program's copy, unless
    /// every selection is refused.
    pub fn put(&self, offer: Offer) {
        let mut inner = self.inner();
        if !inner.refusing {
            inner.replace(Some(offer));
        }
    }

    /// Whether the contents changed since this was last asked, which is
    /// when the platform tells the app.
    pub(crate) fn take_change(&self) -> Option<Vec<String>> {
        let mut inner = self.inner();
        let untold = std::mem::take(&mut inner.untold);
        untold.then(|| inner.offer.as_ref().map_or_default(Offer::kinds))
    }
}

impl Clipboard for Memory {
    fn set(&self, offer: Offer) -> Result<(), PlatformError> {
        let mut inner = self.inner();
        // A refused selection is canceled, which the program learns of
        // only later and leaves without an error.
        if !inner.refusing {
            let generation = inner.replace(Some(offer));
            inner.ours = Some(generation);
        }
        Ok(())
    }

    fn clear(&self) {
        let mut inner = self.inner();
        if inner.ours == Some(inner.generation) {
            inner.replace(None);
        }
    }

    fn kinds(&self) -> Vec<String> {
        self.inner().offer.as_ref().map_or_default(Offer::kinds)
    }

    fn receive(&self, mime: &str) -> Result<PipeReader, PlatformError> {
        let mut inner = self.inner();
        let bytes = inner.offer.as_ref().and_then(|offer| offer.bytes(mime));
        let bytes = bytes.map(Arc::<[u8]>::from).ok_or_else(|| {
            PlatformError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                format!("the clipboard holds no {mime}"),
            ))
        })?;
        if inner.later {
            let (reader, writer) = io::pipe()?;
            let generation = inner.generation;
            inner.asked.push((writer, mime.to_owned(), generation));
            return Ok(reader);
        }
        drop(inner);
        Ok(pipe_with(bytes)?)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn text(words: &str) -> Offer {
        let content = Content { mime: "text/plain".into(), bytes: words.as_bytes().to_vec() };
        Offer { contents: vec![content], sensitive: false }
    }

    fn read(mut pipe: PipeReader) -> Vec<u8> {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn a_kind_comes_through_a_pipe_whatever_its_size() {
        let memory = Memory::default();
        let big = vec![7_u8; 300_000];
        let offer = Offer {
            contents: vec![Content { mime: "image/png".into(), bytes: big.clone() }],
            sensitive: false,
        };
        memory.set(offer).unwrap();
        assert_eq!(read(memory.receive("image/png").unwrap()), big);
    }

    #[test]
    fn a_kind_the_clipboard_does_not_hold_is_refused() {
        let memory = Memory::default();
        memory.set(text("a")).unwrap();
        assert!(memory.receive("image/png").is_err());
    }

    #[test]
    fn a_sensitive_offer_tells_the_hint_last_and_serves_it() {
        let offer = Offer { sensitive: true, ..text("hunter2") };
        assert_eq!(offer.kinds(), ["text/plain", SENSITIVE_HINT]);
        assert_eq!(offer.bytes(SENSITIVE_HINT), Some(&b"secret"[..]));
        assert_eq!(text("plain").bytes(SENSITIVE_HINT), None);
    }

    #[test]
    fn what_an_offer_prints_leaves_out_its_bytes() {
        let printed = format!("{:?}", Offer { sensitive: true, ..text("hunter2") });
        assert!(!printed.contains("hunter2") && !printed.contains("104"), "{printed}");
        assert!(printed.contains("text/plain"), "{printed}");
    }

    #[test]
    fn a_change_is_told_once() {
        let memory = Memory::default();
        assert_eq!(memory.take_change(), None);
        memory.put(text("a"));
        assert_eq!(memory.take_change(), Some(vec!["text/plain".to_owned()]));
        assert_eq!(memory.take_change(), None);
    }

    #[test]
    fn clearing_takes_away_only_what_this_program_set() {
        let memory = Memory::default();
        memory.set(text("mine")).unwrap();
        memory.clear();
        assert_eq!(memory.contents(), None);
        memory.set(text("mine")).unwrap();
        memory.put(text("theirs"));
        memory.clear();
        assert_eq!(memory.contents(), Some(text("theirs")));
    }

    #[test]
    fn a_paste_served_later_is_served_from_what_is_held_then() {
        let memory = Memory::serving_later();
        memory.set(text("mine")).unwrap();
        let asked = memory.receive("text/plain").unwrap();
        memory.serve_asked();
        assert_eq!(read(asked), b"mine");
        // The program that selected took it back before it was asked to
        // serve: nobody serves the paste.
        let asked = memory.receive("text/plain").unwrap();
        memory.clear();
        memory.serve_asked();
        assert_eq!(read(asked), b"");
    }

    #[test]
    fn a_refusing_clipboard_drops_what_it_held_and_cancels_each_selection() {
        let memory = Memory::default();
        memory.set(text("mine")).unwrap();
        memory.set_refusing(true);
        assert_eq!(memory.contents(), None);
        memory.set(text("again")).unwrap();
        memory.put(text("theirs"));
        assert_eq!((memory.contents(), memory.kinds()), (None, Vec::new()));
        assert!(memory.receive("text/plain").is_err());
        memory.set_refusing(false);
        memory.set(text("taken")).unwrap();
        assert_eq!(memory.contents(), Some(text("taken")));
    }

    #[test]
    fn a_platform_with_no_clipboard_refuses() {
        assert!(Lacking.set(Offer::default()).is_err());
        assert!(Lacking.receive("text/plain").is_err());
        assert!(Lacking.kinds().is_empty());
    }
}
