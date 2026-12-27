// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far findd(8) is with the index that files are found with, for the
//! page of Settings that shows it, and the word that has it built again.
//!
//! Following it starts findd if it does not run, as a search does. One that
//! ends, or is not there, is asked again ever more seldom.

use std::io;
use std::os::fd::AsFd;
use std::path::Path;
use std::time::{Duration, Instant};

use dukui::subscription::{self, Subscription};
use dukui::{Commands, Text, t};
use finding::ask::{Answer, Ask};
pub use finding::ask::{Does, Status, Waits};
use finding::client::{Answers, connect};
use sysapi::poll::{PollFd, poll, wait_readable};
use tokio::sync::mpsc::UnboundedSender;

use crate::bell::Bell;
use crate::following::{Following, Watching, Woken};

/// The wait before findd is asked again, which doubles from time to time.
const FIRST_WAIT: Duration = Duration::from_secs(1);
/// The longest of them.
const LONGEST_WAIT: Duration = Duration::from_mins(1);

/// How long findd may take to note that the index is to be built again.
const NOTES: Duration = Duration::from_secs(10);

/// Tells how the index is, at first and whenever that changes, with the
/// findd at `socket`; none when it does not say.
#[must_use]
pub fn news<C: Commands>(
    socket: &Path,
    make: impl Fn(Option<Status>) -> C + 'static,
) -> Subscription<C> {
    let socket = socket.to_owned();
    let id = ("file-kit.index", socket.clone());
    subscription::stream(id, move || {
        let socket = socket.clone();
        Following::start("index", move |bell, to| follow(&socket, bell, to))
    })
    .map(make)
}

/// Has the findd at `socket` throw its index away and build it again. It
/// waits until findd has noted that.
///
/// # Errors
///
/// When there is no findd, or it does not say so.
pub fn build_again(socket: &Path) -> io::Result<()> {
    let (mut asks, mut answers) = connect(socket)?;
    asks.ask(Ask::Again { folder: None })?;
    if !wait_readable(&answers, NOTES)? {
        return Err(io::ErrorKind::TimedOut.into());
    }
    match answers.next().ok_or(io::ErrorKind::UnexpectedEof)??.answer {
        Answer::Done(_) => Ok(()),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// Tells `to` how the index is until nobody listens.
fn follow(socket: &Path, bell: &Bell, to: &UnboundedSender<Option<Status>>) {
    let mut wait = FIRST_WAIT;
    let mut alone = Watching::new([]);
    while !to.is_closed() {
        let told = connect(socket).and_then(|(mut asks, mut answers)| {
            asks.ask(Ask::Status)?;
            Ok(hear(&mut answers, bell, to))
        });
        if told.is_ok_and(|told| told) {
            wait = FIRST_WAIT;
        }
        // Whoever listens knows from this that nobody says it any more.
        if to.send(None).is_err() {
            return;
        }
        if alone.wait(bell, to, Some(Instant::now() + wait)) == Woken::Alone {
            return;
        }
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}

/// Hands on what `answers` says until it ends or nobody listens. Whether
/// anything was said.
fn hear(answers: &mut Answers, bell: &Bell, to: &UnboundedSender<Option<Status>>) -> bool {
    let mut told = false;
    loop {
        if !answers.has_more() {
            let mut fds =
                [PollFd::new(bell.fd(), libc::POLLIN), PollFd::new(answers.as_fd(), libc::POLLIN)];
            // A signal is no news.
            let _ = poll(&mut fds, None);
            let [is_rung, is_said] = fds.map(|fd| fd.revents() != 0);
            if is_rung {
                bell.heard();
            }
            if to.is_closed() {
                return told;
            }
            if !is_said {
                continue;
            }
        }
        match answers.next() {
            Some(Ok(answered)) => {
                if let Answer::Status(status) = answered.answer {
                    told = true;
                    if to.send(Some(*status)).is_err() {
                        return told;
                    }
                }
            }
            Some(Err(_)) | None => return told,
        }
    }
}

/// Why no files are read now though there are more, for who sees how far it
/// is.
#[must_use]
pub fn waits_for(waits: Waits) -> Text {
    match waits {
        Waits::Battery => t!("file-kit-index-battery"),
        Waits::Saving => t!("file-kit-index-saving"),
        Waits::Full => t!("file-kit-index-full"),
        Waits::Large => t!("file-kit-index-large"),
        Waits::Drive => t!("file-kit-index-drive"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use finding::testing::{done, findd};

    use super::*;
    use crate::scratch::Scratch;

    fn status(read: u64) -> Status {
        Status { does: Does::Inside, read, unread: 9 - read, ..Status::default() }
    }

    #[test]
    fn it_is_followed_from_one_findd_to_the_next() {
        let scratch = Scratch::new();
        let socket = PathBuf::from(scratch.path("find"));
        let asked = AtomicU32::new(0);
        // It says two things and then has no answer more: the next question
        // ends the connection.
        findd(&socket, move |ask| {
            assert_eq!(*ask, Ask::Status);
            let first = u64::from(asked.fetch_add(1, Ordering::Relaxed));
            vec![
                (0, Answer::Status(status(first).into())),
                (5, Answer::Status(status(first + 1).into())),
            ]
        });
        let bell = Bell::new().unwrap();
        let (to, mut news) = tokio::sync::mpsc::unbounded_channel();
        std::thread::scope(|threads| {
            threads.spawn(|| follow(&socket, &bell, &to));
            assert_eq!(news.blocking_recv(), Some(Some(status(0))));
            assert_eq!(news.blocking_recv(), Some(Some(status(1))));
            news.close();
            bell.ring();
        });
    }

    #[test]
    fn who_follows_it_hears_that_nobody_says_it() {
        let scratch = Scratch::new();
        let bell = Bell::new().unwrap();
        let (to, mut news) = tokio::sync::mpsc::unbounded_channel();
        std::thread::scope(|threads| {
            threads.spawn(|| follow(Path::new(&scratch.path("find")), &bell, &to));
            assert_eq!(news.blocking_recv(), Some(None));
            news.close();
            bell.ring();
        });
    }

    #[test]
    fn it_is_built_again_once_findd_says_so() {
        let scratch = Scratch::new();
        let socket = PathBuf::from(scratch.path("find"));
        assert!(build_again(&socket).is_err());
        findd(&socket, |ask| {
            assert_eq!(*ask, Ask::Again { folder: None });
            vec![done(0)]
        });
        build_again(&socket).unwrap();
    }
}
