// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that gets an app its parser and keeps it: one for all the
//! app's texts, started with the first of them.
//!
//! The app's side only says that there is something to look at
//! ([`Link::call`]). The thread then compares each text with what the
//! parser was told ([`Talk`]), so an edit that comes while a large text is
//! still on its way is not lost, and a parser that ended is made good for by
//! telling the next one from the start. It sleeps while nothing happens, and
//! holds no parser when no text wants one.

use std::collections::BTreeMap;
use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use dukui_code_protocol::service::{SOCKET, ask};
use sysapi::deadline::Deadline;
use sysapi::net::connect_now;
use sysapi::poll::{PollFd, poll};

use crate::talk::{Talk, earlier};
use crate::text::Text;
use crate::{Plain, locked};

/// How long coded has to start a parser. It takes milliseconds.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long the texts stay plain before coded is asked again.
const AGAIN: Duration = Duration::from_mins(1);

/// How soon coded is asked again when it had given a parser before: it may
/// just be starting again. Each time it has none, it is given twice as long.
const SOON: Duration = Duration::from_millis(500);

/// How long a parser stays that no text needs. An app that merges one file after
/// the other has a text for a moment each time, and coded starts four parsers
/// for it in a minute and no more.
const KEPT: Duration = Duration::from_secs(20);

/// The texts of an app by their numbers.
pub(crate) type Texts = BTreeMap<u32, Arc<Mutex<Text>>>;

/// The way to the parser.
pub(crate) struct Link {
    socket: PathBuf,
    /// How long a parser stays that no text needs.
    kept: Duration,
    texts: Mutex<Numbered>,
    /// Wakes the thread; none where it could not start.
    bell: OnceLock<Option<PipeWriter>>,
    /// Whether the bell rang and the thread has not looked since.
    is_called: AtomicBool,
}

#[derive(Default)]
struct Numbered {
    texts: Texts,
    /// The number of the last one that was added.
    last: u32,
}

impl Link {
    /// The app's own, to coded.
    pub(crate) fn of_app() -> Arc<Link> {
        static LINK: LazyLock<Arc<Link>> = LazyLock::new(|| Link::to(Path::new(SOCKET), KEPT));
        Arc::clone(&LINK)
    }

    pub(crate) fn to(socket: &Path, kept: Duration) -> Arc<Link> {
        Arc::new(Link {
            socket: socket.to_owned(),
            kept,
            texts: Mutex::default(),
            bell: OnceLock::new(),
            is_called: AtomicBool::new(false),
        })
    }

    /// Adds a text, and gives it its number.
    pub(crate) fn add(self: &Arc<Link>, text: &Arc<Mutex<Text>>) -> u32 {
        let bell = self.bell.get_or_init(|| {
            let (heard, bell) = io::pipe().ok()?;
            let link = Arc::clone(self);
            let thread = thread::Builder::new().name("code colors".to_owned());
            thread.spawn(move || link.run(&heard)).ok()?;
            Some(bell)
        });
        if bell.is_none() {
            locked(text).refuse(Plain::NoService);
        }
        let mut texts = locked(&self.texts);
        texts.last += 1;
        let number = texts.last;
        texts.texts.insert(number, Arc::clone(text));
        number
    }

    pub(crate) fn remove(&self, number: u32) {
        locked(&self.texts).texts.remove(&number);
        self.call();
    }

    /// Has the thread look at the texts.
    pub(crate) fn call(&self) {
        if let Some(Some(mut bell)) = self.bell.get().map(Option::as_ref)
            && !self.is_called.swap(true, Ordering::AcqRel)
        {
            // The thread, which holds the other end, never ends.
            let _ = bell.write_all(&[1]);
        }
    }

    fn run(&self, mut heard: &PipeReader) {
        let mut talk: Option<Talk> = None;
        // When coded is asked again, and whether that alone wakes the thread:
        // not on a system that has no coded.
        let mut again: Option<(Instant, bool)> = None;
        // How long until then, once a parser was lost.
        let mut soon: Option<Duration> = None;
        // When the parser goes, while no text needs it.
        let mut goes: Option<Instant> = None;
        loop {
            let texts = locked(&self.texts).texts.clone();
            let wants_parser = texts.values().any(|text| locked(text).wants_parser());
            goes = talk
                .as_ref()
                .filter(|_| !wants_parser)
                .map(|_| goes.unwrap_or_else(|| Instant::now() + self.kept));
            if !wants_parser {
                talk = talk.filter(|_| goes.is_some_and(|at| at > Instant::now()));
            } else if talk.is_none() && again.is_none_or(|(at, _)| at <= Instant::now()) {
                let parser = self.parser();
                again = match (&parser, soon.filter(|soon| *soon < AGAIN)) {
                    (Ok(Some(_)), _) => None,
                    (_, Some(wait)) => {
                        soon = Some(wait * 2);
                        Some((Instant::now() + wait, true))
                    }
                    (Ok(None), None) => Some((Instant::now() + AGAIN, true)),
                    (Err(_), None) => Some((Instant::now() + AGAIN, false)),
                };
                talk = parser.ok().flatten().map(|(coded, parser)| Talk::new(coded, parser));
                tell_all(&texts, |text| match again {
                    None => {
                        text.wait();
                        false
                    }
                    Some(_) => text.wants_parser() && text.refuse(Plain::NoService),
                });
            } else if talk.is_none() {
                // One that came in the meantime.
                tell_all(&texts, |text| text.wants_parser() && text.refuse(Plain::NoService));
            }
            let mut wakes = again.filter(|(_, wakes)| *wakes && wants_parser).map(|(at, _)| at);
            if let Some(told) = &mut talk {
                match told.tell(&texts) {
                    Ok(next) => wakes = earlier(next, goes),
                    Err(_) => {
                        told.end(&texts);
                        (talk, soon) = (None, Some(SOON));
                        continue;
                    }
                }
            }
            // The parser's side is looked at below, whatever was heard.
            if self.wait(&mut heard, talk.as_ref(), wakes).is_err() {
                return;
            }
            if let Some(told) = &mut talk
                && told.hear(&texts).is_err()
            {
                told.end(&texts);
                (talk, soon) = (None, Some(SOON));
            }
        }
    }

    /// Waits for the app, for the parser, or until `until`.
    fn wait(
        &self,
        heard: &mut &PipeReader,
        talk: Option<&Talk>,
        until: Option<Instant>,
    ) -> io::Result<()> {
        let events = talk.map_or(0, Talk::events);
        let mut fds = [
            PollFd::new(heard.as_fd(), libc::POLLIN),
            PollFd::optional(talk.map(|talk| talk.parser.as_fd()), events),
        ];
        let left = until.map(|until| until.saturating_duration_since(Instant::now()));
        match poll(&mut fds, left) {
            Ok(_) => {}
            Err(why) if why.kind() == io::ErrorKind::Interrupted => return Ok(()),
            Err(why) => return Err(why),
        }
        if fds[0].revents() != 0 {
            heard.read_exact(&mut [0])?;
            // Whoever calls from here on rings again, and what was changed
            // before is seen in the look that follows.
            self.is_called.store(false, Ordering::Release);
        }
        Ok(())
    }

    /// A parser, with the connection to coded that it lives as long as; none
    /// when there is none to have.
    fn parser(&self) -> io::Result<Option<(UnixStream, UnixStream)>> {
        let coded = connect_now(&self.socket)?;
        let Some(parser) = ask(Deadline::new(&coded, PATIENCE)?)? else { return Ok(None) };
        parser.set_nonblocking(true)?;
        Ok(Some((coded, parser)))
    }
}

/// Tells each text something, and the app of those that look different then.
fn tell_all(texts: &Texts, tell: impl Fn(&mut Text) -> bool) {
    for text in texts.values() {
        let mut text = locked(text);
        if tell(&mut text) {
            let draw = Arc::clone(&text.on_answer);
            drop(text);
            draw();
        }
    }
}
