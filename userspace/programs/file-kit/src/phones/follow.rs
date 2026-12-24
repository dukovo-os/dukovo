// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that follows the phones. With none plugged in it waits for the
//! kernel to tell of a change to the devices, and phone-files need not run;
//! with one it is connected to phone-files and waits for what that says.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use file_work::lines;
use file_work::phones::{Ask, Phone, Say};
use futures_core::Stream;
use sysapi::poll::{PollFd, poll};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{News, Phones, connect};
use crate::bell::Bell;

/// How long phone-files is left alone after a connection that ended, at
/// first and at the most: twice as long after each that ended soon.
const REST: Duration = Duration::from_secs(1);
const REST_MAX: Duration = Duration::from_secs(30);

/// How often the devices are looked at where the kernel does not tell of
/// changes to them.
const LOOK: Duration = Duration::from_secs(2);

/// What the thread told.
pub(super) struct Followed {
    news: UnboundedReceiver<News>,
    bell: Option<Arc<Bell>>,
}

impl Followed {
    /// Starts the thread. Without one there is never a phone.
    pub(super) fn start(phones: Phones) -> Followed {
        let (to, news) = unbounded_channel();
        let started = Bell::new().map(Arc::new).and_then(|bell| {
            let follower = Follower { phones, bell: Arc::clone(&bell), to, told: None };
            let thread = std::thread::Builder::new().name("phones".to_owned());
            thread.spawn(move || follower.follow())?;
            Ok(bell)
        });
        Followed { news, bell: started.ok() }
    }
}

impl Stream for Followed {
    type Item = News;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<News>> {
        self.news.poll_recv(context)
    }
}

impl Drop for Followed {
    fn drop(&mut self) {
        self.news.close();
        if let Some(bell) = &self.bell {
            bell.ring();
        }
    }
}

struct Follower {
    phones: Phones,
    bell: Arc<Bell>,
    to: UnboundedSender<News>,
    told: Option<Arc<[Phone]>>,
}

/// Nobody listens any more.
struct Over;

impl Follower {
    fn follow(mut self) {
        let _: Result<(), Over> = self.until_over();
    }

    fn until_over(&mut self) -> Result<(), Over> {
        // A read never waits: only poll(2) does.
        let mut options = File::options();
        options.read(true).custom_flags(libc::O_NONBLOCK);
        let mut changes = options.open(&self.phones.changes).ok();
        let mut rest = REST;
        loop {
            // Before the look: what changes after it ends the wait.
            note(&mut changes);
            if self.phones.is_one_there() {
                let began = Instant::now();
                // What ends it is told by the log of phone-files.
                let _: io::Result<()> = self.listen(&mut changes)?;
                rest = if began.elapsed() > REST_MAX { REST } else { rest };
                self.tell(Vec::new())?;
                if self.phones.is_one_there() {
                    self.wait(None, Some(rest))?;
                    rest = (2 * rest).min(REST_MAX);
                }
            } else {
                rest = REST;
                self.tell(Vec::new())?;
                self.wait(changes.as_ref(), changes.is_none().then_some(LOOK))?;
            }
        }
    }

    /// Tells of the `phones` there are, if that is news.
    fn tell(&mut self, phones: Vec<Phone>) -> Result<(), Over> {
        if self.told.as_deref() != Some(&*phones) {
            let phones: Arc<[Phone]> = phones.into();
            self.told = Some(Arc::clone(&phones));
            self.to.send(News(phones)).map_err(|_| Over)?;
        }
        Ok(())
    }

    /// Waits for `other` or for as long as `time`.
    fn wait(&self, other: Option<&File>, time: Option<Duration>) -> Result<(), Over> {
        let mut fds = [
            PollFd::new(self.bell.fd(), libc::POLLIN),
            PollFd::optional(other.map(AsFd::as_fd), libc::POLLIN),
        ];
        // After a signal it is looked at all the same.
        let _ = poll(&mut fds, time);
        if self.to.is_closed() { Err(Over) } else { Ok(()) }
    }

    /// Tells what phone-files says, until it ends or no phone is plugged in.
    fn listen(&mut self, changes: &mut Option<File>) -> Result<io::Result<()>, Over> {
        let mut stream = match connect(&self.phones.socket, &Ask::Phones) {
            // It says nothing before it reads what is asked, so nothing is
            // in the reader.
            Ok(reader) => reader.into_inner(),
            Err(error) => return Ok(Err(error)),
        };
        let mut said = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let mut fds = [
                PollFd::new(self.bell.fd(), libc::POLLIN),
                PollFd::new(stream.as_fd(), libc::POLLIN),
                PollFd::optional(changes.as_ref().map(AsFd::as_fd), libc::POLLIN),
            ];
            let polled = poll(&mut fds, changes.is_none().then_some(LOOK));
            let [_, has_said, has_changed] = fds.map(|fd| fd.revents() != 0);
            if self.to.is_closed() {
                return Err(Over);
            }
            match polled {
                Err(error) if error.kind() != io::ErrorKind::Interrupted => return Ok(Err(error)),
                _ => {}
            }
            if has_said {
                match stream.read(&mut buffer) {
                    Ok(0) => return Ok(Ok(())),
                    Ok(count) => said.extend_from_slice(&buffer[..count]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Ok(Err(error)),
                }
                while let Some(end) = said.iter().position(|&byte| byte == b'\n') {
                    let line: Vec<u8> = said.drain(..=end).collect();
                    if let Ok(Some(Say::Phones(phones))) = lines::read(&mut line.as_slice()) {
                        self.tell(phones)?;
                    }
                }
                if said.len() > lines::LINE_MAX {
                    return Ok(Err(io::ErrorKind::InvalidData.into()));
                }
            }
            if has_changed || changes.is_none() {
                note(changes);
                if !self.phones.is_one_there() {
                    return Ok(Ok(()));
                }
            }
        }
    }
}

/// Reads the count of `changes`, so that it can be read again only after the
/// next. One that cannot be read would end each wait at once.
fn note(changes: &mut Option<File>) {
    let Some(file) = changes else { return };
    match file.read(&mut [0; 32]) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
        Err(_) => *changes = None,
    }
}
