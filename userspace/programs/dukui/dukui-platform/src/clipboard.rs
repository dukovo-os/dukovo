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
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::fs::File;
use std::io::{self, PipeReader, PipeWriter, Write};
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::time::Instant;

#[cfg(any(target_os = "linux", target_os = "radix"))]
use sysapi::fd::set_nonblocking;
#[cfg(any(target_os = "linux", target_os = "radix"))]
use sysapi::poll::{PollFd, poll};

use crate::PlatformError;

/// The kind that password managers and clipboard histories read as "do
/// not keep this" (the convention of KDE's Klipper, which other histories
/// follow). An offer marked sensitive carries it.
pub const SENSITIVE_HINT: &str = "x-kde-passwordManagerHint";

/// What the hint's kind holds when it is read.
const SENSITIVE_VALUE: &[u8] = b"secret";

/// The bytes of one kind.
#[derive(Clone)]
pub enum Bytes {
    /// These.
    Held(Arc<[u8]>),
    /// Made each time a program reads the kind, on a thread of its own, so
    /// that making them may wait: what is good for one reader alone, as a
    /// ticket for files is, is made here. Nothing is what a reader takes
    /// for a refusal.
    Made(Arc<dyn Fn() -> Vec<u8> + Send + Sync>),
}

impl Bytes {
    /// The bytes, made now if they are made for each reader.
    #[must_use]
    pub fn get(&self) -> Arc<[u8]> {
        match self {
            Bytes::Held(bytes) => Arc::clone(bytes),
            Bytes::Made(make) => make().into(),
        }
    }
}

impl<B: Into<Arc<[u8]>>> From<B> for Bytes {
    fn from(bytes: B) -> Bytes {
        Bytes::Held(bytes.into())
    }
}

/// Bytes that are held are equal when they are the same, and what makes
/// bytes only to itself.
impl PartialEq for Bytes {
    fn eq(&self, other: &Bytes) -> bool {
        match (self, other) {
            (Bytes::Held(one), Bytes::Held(other)) => one == other,
            (Bytes::Made(one), Bytes::Made(other)) => Arc::ptr_eq(one, other),
            _ => false,
        }
    }
}

impl Eq for Bytes {}

/// Another process is told the bytes themselves, made now if they are made
/// for each reader.
#[cfg(feature = "serde")]
impl serde::Serialize for Bytes {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.get().serialize(serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Bytes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Bytes, D::Error> {
        Arc::deserialize(deserializer).map(Bytes::Held)
    }
}

/// How many there are alone, as they may be a password.
impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Bytes::Held(bytes) => write!(f, "{} bytes", bytes.len()),
            Bytes::Made(_) => f.write_str("made when read"),
        }
    }
}

/// One kind of what is on the clipboard, with its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Content {
    /// The kind, as a MIME type: `text/plain;charset=utf-8`.
    pub mime: String,
    /// The bytes of that kind.
    pub bytes: Bytes,
}

/// What a program puts on the clipboard, or gives to a drag: the same thing
/// in each kind it can be read as.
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
    pub fn bytes(&self, mime: &str) -> Option<Bytes> {
        if self.sensitive && mime == SENSITIVE_HINT {
            return Some(Bytes::Held(SENSITIVE_VALUE.into()));
        }
        let content = self.contents.iter().find(|content| content.mime == mime);
        content.map(|content| content.bytes.clone())
    }
}

/// What an offer prints leaves out its bytes, which may be a password.
impl fmt::Debug for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kinds: Vec<(&str, &Bytes)> =
            self.contents.iter().map(|content| (content.mime.as_str(), &content.bytes)).collect();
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

    /// Whether what is there now is what [`Clipboard::set`] put there last.
    fn is_own(&self) -> bool;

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

    fn is_own(&self) -> bool {
        false
    }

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
pub(crate) fn pipe_with(bytes: Bytes) -> io::Result<PipeReader> {
    let (reader, writer) = io::pipe()?;
    serve(writer, bytes)?;
    Ok(reader)
}

/// How long a reader has to take the whole of what it asked for: as long as
/// the desktop gives a program that writes out a copy. One that holds its
/// pipe open and reads nothing would keep the thread, and the bytes with
/// it, for as long as it runs.
const TAKEN_WITHIN: Duration = Duration::from_secs(10);

/// The most readers that are served at once. A paste is one, and the
/// desktop's history reads each kind of a copy in turn: this many are more
/// than there are programs that read at one time, and each holds a thread.
const SERVED_MOST: usize = 32;

/// The readers that this program serves.
static SERVED: Readers = Readers(AtomicUsize::new(0));

/// How many readers are served now.
struct Readers(AtomicUsize);

/// One of the readers that are served, until it is dropped.
struct Reader(&'static Readers);

impl Readers {
    /// Takes one more in, unless there are [`SERVED_MOST`].
    fn one_more(&'static self) -> Option<Reader> {
        let more = |now| (now < SERVED_MOST).then_some(now + 1);
        let before = self.0.try_update(Ordering::Relaxed, Ordering::Relaxed, more);
        before.is_ok().then_some(Reader(self))
    }

    /// As [`serve`], one of these.
    fn serve(&'static self, writer: PipeWriter, bytes: Bytes) -> io::Result<()> {
        let reader = self.one_more().ok_or_else(|| {
            let why = format!("{SERVED_MOST} readers of the clipboard are served already");
            io::Error::new(io::ErrorKind::ResourceBusy, why)
        })?;
        std::thread::Builder::new().name("clipboard-serve".into()).spawn(move || {
            // A reader that closed its end before the last byte, or took
            // too long, wanted no more of them.
            let _ = write_within(writer, &bytes.get(), TAKEN_WITHIN);
            drop(reader);
        })?;
        Ok(())
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Writes `bytes` into `writer` on a thread of its own and closes it. A
/// reader that goes away early ends the write, which is its own doing, and
/// so does one that has not taken them all after [`TAKEN_WITHIN`]: it finds
/// the end of the pipe early. Where [`SERVED_MOST`] readers are served the
/// pipe is closed at once.
///
/// # Errors
///
/// When the thread cannot be made, or that many are served.
pub(crate) fn serve(writer: PipeWriter, bytes: Bytes) -> io::Result<()> {
    SERVED.serve(writer, bytes)
}

/// Writes `bytes` into the pipe `writer`, whose reader has `within` for
/// them all, and closes it.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn write_within(writer: PipeWriter, mut bytes: &[u8], within: Duration) -> io::Result<()> {
    let until = Instant::now() + within;
    let writer = OwnedFd::from(writer);
    set_nonblocking(&writer, true)?;
    let mut pipe = File::from(writer);
    while !bytes.is_empty() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let done = match pipe.write(bytes) {
            Ok(written) => {
                bytes = &bytes[written..];
                Ok(())
            }
            Err(full) if full.kind() == io::ErrorKind::WouldBlock => {
                poll(&mut [PollFd::new(pipe.as_fd(), libc::POLLOUT)], Some(left)).map(drop)
            }
            Err(error) => Err(error),
        };
        done.or_else(|error| match error.kind() {
            io::ErrorKind::Interrupted => Ok(()),
            _ => Err(error),
        })?;
    }
    Ok(())
}

/// Writes `bytes` into the pipe `writer` and closes it. On a developer's
/// system the reader is the app itself, which takes as long as it needs.
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
fn write_within(mut writer: PipeWriter, bytes: &[u8], _within: Duration) -> io::Result<()> {
    writer.write_all(bytes)?;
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
            if let Some(bytes) = held.and_then(|offer| offer.bytes(&mime)) {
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

    fn is_own(&self) -> bool {
        let inner = self.inner();
        inner.offer.is_some() && inner.ours == Some(inner.generation)
    }

    fn kinds(&self) -> Vec<String> {
        self.inner().offer.as_ref().map_or_default(Offer::kinds)
    }

    fn receive(&self, mime: &str) -> Result<PipeReader, PlatformError> {
        let mut inner = self.inner();
        let bytes = inner.offer.as_ref().and_then(|offer| offer.bytes(mime));
        let bytes = bytes.ok_or_else(|| {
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
        let content =
            Content { mime: "text/plain".into(), bytes: words.as_bytes().to_vec().into() };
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
            contents: vec![Content { mime: "image/png".into(), bytes: big.clone().into() }],
            sensitive: false,
        };
        memory.set(offer).unwrap();
        assert_eq!(read(memory.receive("image/png").unwrap()), big);
    }

    #[test]
    fn a_kind_that_is_made_when_read_is_made_for_each_reader() {
        let made = Mutex::new(0_u8);
        let make = move || {
            let mut made = made.lock().unwrap();
            *made += 1;
            vec![*made]
        };
        let bytes = Bytes::Made(Arc::new(make));
        let memory = Memory::default();
        let contents = vec![Content { mime: "application/x-ticket".into(), bytes }];
        memory.set(Offer { contents, sensitive: false }).unwrap();
        for wanted in [[1], [2]] {
            assert_eq!(read(memory.receive("application/x-ticket").unwrap()), wanted);
        }
    }

    #[test]
    fn a_reader_that_reads_nothing_is_given_up_after_its_time_and_one_that_is_gone_at_once() {
        let more_than_a_pipe_holds = vec![7_u8; 1 << 20];
        let write = |writer: io::PipeWriter, within| {
            let done = write_within(writer, &more_than_a_pipe_holds, within);
            done.unwrap_err().kind()
        };
        let (mut reader, writer) = io::pipe().unwrap();
        assert_eq!(write(writer, Duration::from_millis(30)), io::ErrorKind::TimedOut);
        // What it was given is there yet, and then the end.
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert!(!bytes.is_empty() && bytes.len() < more_than_a_pipe_holds.len());
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        assert_eq!(write(writer, Duration::from_secs(60)), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn a_reader_beyond_the_most_finds_its_pipe_closed_and_has_its_turn_when_another_is_done() {
        static READERS: Readers = Readers(AtomicUsize::new(0));
        let big = Bytes::Held(vec![7_u8; 1 << 20].into());
        let asks = || {
            let (reader, writer) = io::pipe().unwrap();
            let served = READERS.serve(writer, big.clone()).is_ok();
            (reader, served)
        };
        let mut held: Vec<PipeReader> = Vec::new();
        for _ in 0..SERVED_MOST {
            let (reader, served) = asks();
            assert!(served);
            held.push(reader);
        }
        let (reader, served) = asks();
        assert!(!served);
        assert_eq!(read(reader), b"");
        assert_eq!(read(held.pop().unwrap()).len(), big.get().len());
        // The thread closes the pipe a moment before it counts itself out.
        let until = Instant::now() + Duration::from_secs(10);
        while !asks().1 {
            assert!(Instant::now() < until, "the reader that is done is still counted");
            std::thread::yield_now();
        }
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
        assert_eq!(offer.bytes(SENSITIVE_HINT), Some(b"secret".to_vec().into()));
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
        assert!(memory.is_own());
        memory.put(text("theirs"));
        assert!(!memory.is_own());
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
