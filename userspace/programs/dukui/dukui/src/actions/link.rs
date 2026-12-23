// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's connection to the service, actionsd(8), which brings the
//! clients' calls (ADR 1045).
//!
//! The UI thread never waits for the service. A thread of the connection's
//! own reads the frames that come and writes those the app sends, and the
//! two meet in [`Mail`]: the UI thread is woken when something was heard,
//! and takes it in its next turn. The first message of each side is its
//! hello, with the version of the protocol, and the service speaks after
//! it heard the app's.
//!
//! A connection ends when the service hangs up, when a frame does not read
//! or the service speaks another version, and when it leaves more than
//! [`UNWRITTEN_MOST`] unread. [`Link::over`] says which, and the app host
//! writes all but the first to the system's log.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dukui_actions_protocol::frame::{FRAME_MAX, Fault, Frames, frame};
use dukui_actions_protocol::{FromApp, ToApp, VERSION};
use dukui_platform::{EventLoop, Source, Waker};

/// The most bytes that wait to be written: eight of the longest messages.
/// The service reads what an app says as it comes, so one that leaves this
/// much has stopped, and the app does not keep more for it.
const UNWRITTEN_MOST: usize = 32 << 20;

/// How much may be heard and wait for the UI thread before the connection
/// is read no further: two of the longest messages, so that one can come
/// whole while the last one waits. The rest stays with the kernel, which
/// has the service wait.
const UNTAKEN_MOST: usize = 2 * FRAME_MAX;

/// How much is read at once.
const AT_ONCE: usize = 64 << 10;

/// How long the last messages may take to go once the app is done with the
/// connection. The service has them within a few milliseconds if it reads
/// at all.
const LAST_WITHIN: Duration = Duration::from_secs(1);

/// The connection, as the UI thread holds it.
#[derive(Debug)]
pub(crate) struct Link {
    mail: Arc<Mail>,
    /// The thread that reads and writes, with none for a connection within
    /// the process.
    carrier: Option<Carrier>,
}

/// The thread of a connection.
#[derive(Debug)]
struct Carrier {
    thread: JoinHandle<()>,
    nudge: Waker,
}

/// Why a connection is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    /// The service hung up.
    HungUp,
    /// It cannot go on, and why.
    Fault(String),
}

/// What waits between the UI thread and the thread of the connection.
#[derive(Debug)]
struct Mail {
    waiting: Mutex<Waiting>,
    /// Wakes the UI thread.
    app: Waker,
}

#[derive(Debug, Default)]
struct Waiting {
    /// What was heard, for the UI thread to take.
    heard: VecDeque<ToApp>,
    /// How many bytes came since it took the last.
    untaken: usize,
    /// The frames to write that the thread has not taken up.
    to_write: Vec<u8>,
    /// How many bytes of those, and of the ones it has taken up, are not
    /// written.
    unwritten: usize,
    /// The app is done with the connection.
    let_go: bool,
    over: Option<Over>,
}

impl Waiting {
    /// Whether there is room for more to be heard. A message that has yet
    /// to come whole leaves the UI thread nothing to take, so it is always
    /// read on.
    fn has_room(&self) -> bool {
        self.untaken < UNTAKEN_MOST || self.heard.is_empty()
    }
}

impl Mail {
    fn new(app: Waker) -> Arc<Mail> {
        Arc::new(Mail { waiting: Mutex::default(), app })
    }

    fn locked(&self) -> MutexGuard<'_, Waiting> {
        // Every change under the lock leaves it whole.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts what `heard` in `bytes` more bytes for the UI thread to take.
    fn put(&self, heard: Vec<ToApp>, bytes: usize) {
        let mut waiting = self.locked();
        waiting.untaken += bytes;
        if !heard.is_empty() {
            waiting.heard.extend(heard);
            drop(waiting);
            self.app.wake();
        }
    }

    /// The connection is over. The first reason stands.
    fn end(&self, over: Over) {
        self.locked().over.get_or_insert(over);
        self.app.wake();
    }
}

/// Makes messages of the service's bytes.
#[derive(Default)]
struct Ear {
    frames: Frames<ToApp>,
    /// The service said its hello.
    greeted: bool,
}

impl Ear {
    /// The messages that `bytes` make whole, but the service's hello, which
    /// ends here.
    ///
    /// # Errors
    ///
    /// Why the connection cannot go on, with the messages before that lost:
    /// what a service at fault asked for is not begun.
    fn hear(&mut self, bytes: &[u8]) -> Result<Vec<ToApp>, String> {
        self.frames.take(bytes);
        let mut heard = Vec::new();
        while let Some(message) = self.frames.message().map_err(|fault| fault.to_string())? {
            match message {
                ToApp::Hello { version } if self.greeted => {
                    return Err(format!("a second hello, of version {version}"));
                }
                ToApp::Hello { version } if (1..=VERSION).contains(&version) => {
                    self.greeted = true;
                }
                ToApp::Hello { version } => {
                    return Err(format!(
                        "version {version} of the protocol, and the app speaks up to {VERSION}"
                    ));
                }
                _ if !self.greeted => return Err("a message before its hello".to_owned()),
                message => heard.push(message),
            }
        }
        Ok(heard)
    }
}

impl Link {
    /// The connection `stream`, which wakes the app's loop with `app` when
    /// something was heard on it.
    ///
    /// # Errors
    ///
    /// When there is no descriptor or no thread for it.
    pub(crate) fn open(stream: UnixStream, app: Waker) -> io::Result<Link> {
        stream.set_nonblocking(true)?;
        let mut events = EventLoop::new()?;
        let (mail, nudge) = (Mail::new(app), events.waker());
        let to = Arc::clone(&mail);
        let thread = thread::Builder::new().name("clients".into()).spawn(move || {
            to.end(match carry(&stream, &mut events, &to) {
                Ok(()) => Over::HungUp,
                Err(why) => Over::Fault(why),
            });
        })?;
        Ok(Link { mail, carrier: Some(Carrier { thread, nudge }) })
    }

    /// Sends `message`, which is written as soon as the service reads.
    ///
    /// # Errors
    ///
    /// When it is longer than the service takes: nothing of it is sent.
    pub(crate) fn send(&self, message: &FromApp) -> Result<(), Fault> {
        let bytes = frame(message)?;
        let mut waiting = self.mail.locked();
        if waiting.over.is_some() {
            return Ok(());
        }
        waiting.unwritten += bytes.len();
        if waiting.unwritten > UNWRITTEN_MOST {
            let why = format!("it left more than {} MiB unread", UNWRITTEN_MOST >> 20);
            waiting.to_write = Vec::new();
            waiting.over = Some(Over::Fault(why));
        } else {
            waiting.to_write.extend(bytes);
        }
        drop(waiting);
        self.nudge();
        Ok(())
    }

    /// What was heard since the last call, in order.
    pub(crate) fn take(&self) -> Vec<ToApp> {
        let mut waiting = self.mail.locked();
        let rested = !waiting.has_room();
        waiting.untaken = 0;
        let heard = std::mem::take(&mut waiting.heard);
        drop(waiting);
        if rested {
            self.nudge();
        }
        heard.into()
    }

    /// Why the connection is over, once it is. What was heard before is
    /// still there to take.
    pub(crate) fn over(&self) -> Option<Over> {
        self.mail.locked().over.clone()
    }

    /// Lets the connection go as the app ends, once what waits is written
    /// or [`LAST_WITHIN`] passed: the answer to the call that quit the app
    /// is among it.
    pub(crate) fn finish(mut self) {
        self.let_go();
        if let Some(Carrier { thread, .. }) = self.carrier.take() {
            // A thread that panicked has said so.
            let _ = thread.join();
        }
    }

    fn let_go(&self) {
        self.mail.locked().let_go = true;
        self.nudge();
    }

    fn nudge(&self) {
        if let Some(carrier) = &self.carrier {
            carrier.nudge.wake();
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// Reads and writes `stream` until it is over: the service hung up, or the
/// app let it go.
///
/// # Errors
///
/// Why it cannot go on.
fn carry(stream: &UnixStream, events: &mut EventLoop, mail: &Mail) -> Result<(), String> {
    let mut ear = Ear::default();
    let mut bytes = vec![0; AT_ONCE];
    let (mut writing, mut written) = (Vec::new(), 0);
    let mut until = None;
    loop {
        let reads = {
            let mut waiting = mail.locked();
            if waiting.over.is_some() {
                return Ok(());
            }
            if written == writing.len() {
                writing = std::mem::take(&mut waiting.to_write);
                written = 0;
            }
            if waiting.let_go {
                until.get_or_insert_with(|| Instant::now() + LAST_WITHIN);
            }
            waiting.has_room() && !waiting.let_go
        };
        let writes = written < writing.len();
        if until.is_some_and(|until| !writes || until <= Instant::now()) {
            return Ok(());
        }
        let fd = stream.as_fd();
        let mut source = match (reads, writes) {
            (true, true) => Some(Source::read_write(fd)),
            (true, false) => Some(Source::read(fd)),
            (false, true) => Some(Source::write(fd)),
            (false, false) => None,
        };
        events.wait(source.as_mut_slice(), until).map_err(|error| error.to_string())?;
        let Some(source) = source else { continue };
        if source.readable() {
            let mut from = stream;
            match from.read(&mut bytes) {
                Ok(0) => return Ok(()),
                Ok(came) => mail.put(ear.hear(&bytes[..came])?, came),
                Err(error) => passes(&error)?,
            }
        }
        if source.writable() && writes {
            let mut to = stream;
            match to.write(&writing[written..]) {
                Ok(went) => {
                    written += went;
                    mail.locked().unwritten -= went;
                }
                Err(error) if error.kind() == ErrorKind::BrokenPipe => return Ok(()),
                Err(error) => passes(&error)?,
            }
        }
    }
}

/// Whether `error` only says to try again.
fn passes(error: &io::Error) -> Result<(), String> {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::Interrupted => Ok(()),
        _ => Err(error.to_string()),
    }
}

/// The service's end of a connection within a test's process: the same
/// frames, with no socket and no thread between.
#[cfg(any(test, feature = "testing"))]
pub(crate) struct Far {
    mail: Arc<Mail>,
    ear: Ear,
    frames: Frames<FromApp>,
}

#[cfg(any(test, feature = "testing"))]
impl Far {
    /// A connection and its other end, on which the service has said its
    /// hello.
    pub(crate) fn pair(app: Waker) -> (Link, Far) {
        let mail = Mail::new(app);
        let mut far =
            Far { mail: Arc::clone(&mail), ear: Ear::default(), frames: Frames::default() };
        far.say(&ToApp::Hello { version: VERSION });
        (Link { mail, carrier: None }, far)
    }

    /// The service says `message`.
    pub(crate) fn say(&mut self, message: &ToApp) {
        let bytes = frame(message).unwrap();
        match self.ear.hear(&bytes) {
            Ok(heard) => self.mail.put(heard, bytes.len()),
            Err(why) => self.mail.end(Over::Fault(why)),
        }
    }

    /// What the app said since the last call.
    pub(crate) fn hears(&mut self) -> Vec<FromApp> {
        let bytes = {
            let mut waiting = self.mail.locked();
            waiting.unwritten = 0;
            std::mem::take(&mut waiting.to_write)
        };
        self.frames.take(&bytes);
        std::iter::from_fn(|| self.frames.message().unwrap()).collect()
    }

    /// The service hangs up.
    #[cfg(test)]
    pub(crate) fn hang_up(&self) {
        self.mail.end(Over::HungUp);
    }

    /// Whether the app let the connection go.
    #[cfg(test)]
    pub(crate) fn was_let_go(&self) -> bool {
        self.mail.locked().let_go
    }
}

#[cfg(test)]
mod tests {
    use dukui_actions_protocol::{Client, Watched};

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(20);

    /// A connection over a pair of sockets, the service's end of it and the
    /// app's loop.
    fn connected() -> (Link, UnixStream, EventLoop) {
        let (near, far) = UnixStream::pair().unwrap();
        let events = EventLoop::new().unwrap();
        (Link::open(near, events.waker()).unwrap(), far, events)
    }

    fn hello() -> ToApp {
        ToApp::Hello { version: VERSION }
    }

    fn cancel(call: u64) -> ToApp {
        ToApp::Cancel { call }
    }

    fn said(to: &mut UnixStream, message: &ToApp) {
        to.write_all(&frame(message).unwrap()).unwrap();
    }

    /// Waits in the app's loop until `found` gives something.
    fn once<T>(events: &mut EventLoop, mut found: impl FnMut() -> Option<T>) -> T {
        let until = Instant::now() + PATIENCE;
        loop {
            if let Some(found) = found() {
                return found;
            }
            assert!(Instant::now() < until, "nothing came");
            events.wait(&mut [], Some(until)).unwrap();
        }
    }

    fn next(link: &Link, events: &mut EventLoop) -> Vec<ToApp> {
        once(events, || Some(link.take()).filter(|heard| !heard.is_empty()))
    }

    fn end(link: &Link, events: &mut EventLoop) -> Over {
        once(events, || link.over())
    }

    /// The next message of the app's that comes to `from`.
    fn read(from: &mut UnixStream, frames: &mut Frames<FromApp>) -> FromApp {
        let mut bytes = vec![0; 4096];
        loop {
            if let Some(message) = frames.message().unwrap() {
                return message;
            }
            let came = from.read(&mut bytes).unwrap();
            assert_ne!(came, 0, "the app hung up");
            frames.take(&bytes[..came]);
        }
    }

    #[test]
    fn the_app_hears_what_the_service_says_after_its_hello_and_answers() {
        let (link, mut service, mut events) = connected();
        said(&mut service, &hello());
        // One message that comes in two pieces, with another behind it.
        let bytes: Vec<u8> =
            [cancel(1), cancel(2)].iter().flat_map(|m| frame(m).unwrap()).collect();
        service.write_all(&bytes[..7]).unwrap();
        service.write_all(&bytes[7..]).unwrap();
        let mut heard = next(&link, &mut events);
        while heard.len() < 2 {
            heard.extend(next(&link, &mut events));
        }
        assert_eq!(heard, [cancel(1), cancel(2)]);
        let mut frames = Frames::default();
        for queries in [vec![1], vec![2, 3]] {
            link.send(&FromApp::Changed { queries: queries.clone() }).unwrap();
            assert_eq!(read(&mut service, &mut frames), FromApp::Changed { queries });
        }
        drop(service);
        assert_eq!(end(&link, &mut events), Over::HungUp);
    }

    #[test]
    fn what_does_not_read_ends_the_connection_and_says_why() {
        let unread = |bytes: &[u8]| {
            let (link, mut service, mut events) = connected();
            // The app may hang up before all of it went.
            let _ = service.write_all(bytes);
            let Over::Fault(why) = end(&link, &mut events) else { panic!("no fault") };
            assert!(link.take().is_empty(), "nothing of it is begun");
            why
        };
        let framed = |message: &ToApp| frame(message).unwrap();
        assert!(unread(b"\x02\0\0\0{}").starts_with("a message that does not read"));
        assert!(unread(&u32::MAX.to_le_bytes()).contains("bytes, and at most"));
        assert_eq!(unread(&framed(&cancel(1))), "a message before its hello");
        let twice = [framed(&hello()), framed(&hello())].concat();
        assert_eq!(unread(&twice), "a second hello, of version 1");
        for version in [0, VERSION + 1] {
            let why = unread(&framed(&ToApp::Hello { version }));
            assert!(why.contains(&format!("version {version} of the protocol")), "{why}");
        }
    }

    #[test]
    fn a_service_that_reads_nothing_is_given_up_and_the_app_never_waits() {
        let (link, _service, mut events) = connected();
        let text = "x".repeat(1 << 20);
        let long = FromApp::Progress { call: 1, part: None, text };
        // What the kernel holds of it is beside the most.
        for _ in 0..40 {
            link.send(&long).unwrap();
        }
        let Over::Fault(why) = end(&link, &mut events) else { panic!("it hung up") };
        assert_eq!(why, "it left more than 32 MiB unread");
    }

    #[test]
    fn a_message_longer_than_the_service_takes_is_not_sent() {
        let (link, mut service, _events) = connected();
        let long = FromApp::Progress { call: 1, part: None, text: "x".repeat(FRAME_MAX) };
        assert!(matches!(link.send(&long), Err(Fault::Long(_))));
        link.send(&FromApp::Changed { queries: vec![1] }).unwrap();
        let next = read(&mut service, &mut Frames::default());
        assert_eq!(next, FromApp::Changed { queries: vec![1] });
    }

    #[test]
    fn an_app_that_takes_nothing_has_the_service_wait_and_loses_nothing() {
        let (link, mut service, mut events) = connected();
        service.set_nonblocking(true).unwrap();
        let client = Client { number: 1, name: "Terminal's client".into() };
        let query = Watched {
            number: client.number,
            query: "x".repeat(1 << 20),
            arguments: dukui_actions_protocol::Arguments::new(),
        };
        let long = frame(&ToApp::Watch { queries: vec![query] }).unwrap();
        let mut bytes = frame(&hello()).unwrap();
        for _ in 0..32 {
            bytes.extend(&long);
        }
        // Written until the app reads no more of it: for a while nothing
        // more goes.
        let (mut went, mut still) = (0, Instant::now());
        while went < bytes.len() && still.elapsed() < Duration::from_millis(300) {
            match service.write(&bytes[went..]) {
                Ok(more) => (went, still) = (went + more, Instant::now()),
                Err(error) => assert_eq!(error.kind(), ErrorKind::WouldBlock),
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(went > UNTAKEN_MOST && went < bytes.len(), "{went} went");
        service.set_nonblocking(false).unwrap();
        let writer = thread::spawn(move || {
            service.write_all(&bytes[went..]).unwrap();
            service
        });
        let mut heard = 0;
        while heard < 32 {
            heard += next(&link, &mut events).len();
        }
        writer.join().unwrap();
    }

    #[test]
    fn an_app_that_ends_has_its_last_messages_written_first() {
        let (link, mut service, _events) = connected();
        let text = "x".repeat(1 << 20);
        let long = FromApp::Progress { call: 1, part: None, text };
        let reader = thread::spawn(move || {
            let (mut frames, mut bytes) = (Frames::<FromApp>::default(), Vec::new());
            service.read_to_end(&mut bytes).unwrap();
            frames.take(&bytes);
            std::iter::from_fn(|| frames.message().unwrap()).count()
        });
        for _ in 0..4 {
            link.send(&long).unwrap();
        }
        link.finish();
        assert_eq!(reader.join().unwrap(), 4);
    }

    #[test]
    fn an_app_that_ends_waits_for_a_service_that_does_not_read_no_longer_than_it_says() {
        let (link, _service, _events) = connected();
        let text = "x".repeat(3 << 20);
        link.send(&FromApp::Progress { call: 1, part: None, text }).unwrap();
        let began = Instant::now();
        link.finish();
        assert!(began.elapsed() >= LAST_WITHIN && began.elapsed() < PATIENCE);
    }
}
