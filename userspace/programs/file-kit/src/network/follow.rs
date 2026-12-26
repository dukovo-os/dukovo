// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The threads that follow the places and the computers.

use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_work::lines;
use file_work::network::{Ask, Computer, Computers, Kept, KeptList, Place, Say, WATCH};
use sysapi::poll::{PollFd, poll};
use tokio::sync::mpsc::UnboundedSender;

use super::Network;
use crate::bell::Bell;
use crate::following::{Watching, Woken};

/// How long whoever ended is left alone, at first and at the most: twice as
/// long after each time that was over soon.
const REST: Duration = Duration::from_secs(1);
const REST_MAX: Duration = Duration::from_secs(30);

/// How long changes to the computers are gathered: they answer all at once.
/// One that changes all the time holds up the others for the longest at the
/// most.
const GATHER: Duration = Duration::from_millis(150);
const GATHER_MAX: Duration = Duration::from_secs(1);

/// What the file `kept` has.
fn written(kept: &Path) -> KeptList {
    let list = fs::read(kept).ok();
    list.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Tells what is in the file `kept`, until nobody listens.
pub(super) fn kept(kept: &Path, bell: &Bell, to: &UnboundedSender<Arc<KeptList>>) {
    let mut watching = Watching::new([kept]);
    while to.send(written(kept).into()).is_ok() && watching.wait(bell, to, None) != Woken::Alone {}
}

/// Tells of the places as remote-files says they stand, until nobody
/// listens. Those in the file are told of while it does not answer.
pub(super) fn served(network: &Network, bell: &Bell, to: &UnboundedSender<Arc<[Place]>>) {
    let mut rest = Rest::new();
    loop {
        let said = connected(&network.socket, |stream| lines::write(stream, &Ask::Places));
        let ended = said.and_then(|stream| {
            each_line(&stream, bell, to, None, |line| {
                if let Some(line) = line
                    && let Ok(Say::Places(places)) = serde_json::from_slice(line)
                {
                    return to.send(places.into()).is_ok();
                }
                true
            })
        });
        // Why it ended is in the log of remote-files and of authd.
        drop(ended);
        let kept = written(&network.kept).places.iter().filter_map(Kept::place).collect();
        if to.send(kept).is_err() || rest.is_alone(bell, to) {
            return;
        }
    }
}

/// Tells of the computers that discoverd at `socket` finds, all but the one
/// called `own`, until nobody listens.
pub(super) fn computers(
    socket: &Path,
    own: &str,
    bell: &Bell,
    to: &UnboundedSender<Arc<[Computer]>>,
) {
    let mut rest = Rest::new();
    loop {
        let mut found = Computers::default();
        let mut is_new = true;
        let said = connected(socket, |stream| stream.write_all(WATCH.as_bytes()));
        let ended = said.and_then(|stream| {
            each_line(&stream, bell, to, Some(GATHER), |line| match line {
                Some(line) => {
                    is_new |= found.read(&String::from_utf8_lossy(line));
                    true
                }
                None => !std::mem::take(&mut is_new) || to.send(found.all(own).into()).is_ok(),
            })
        });
        drop(ended);
        if to.send(Arc::default()).is_err() || rest.is_alone(bell, to) {
            return;
        }
    }
}

/// The wait before somebody is asked again.
struct Rest {
    next: Duration,
    since: Instant,
}

impl Rest {
    fn new() -> Rest {
        Rest { next: REST, since: Instant::now() }
    }

    /// Waits, and says whether nobody listens to `to` any longer.
    fn is_alone<T>(&mut self, bell: &Bell, to: &UnboundedSender<T>) -> bool {
        if self.since.elapsed() > REST_MAX {
            self.next = REST;
        }
        let woken = Watching::new([]).wait(bell, to, Some(Instant::now() + self.next));
        self.next = (2 * self.next).min(REST_MAX);
        self.since = Instant::now();
        woken == Woken::Alone
    }
}

/// A connection to `socket` that was asked by `ask`.
fn connected(
    socket: &Path,
    ask: impl FnOnce(&mut UnixStream) -> io::Result<()>,
) -> io::Result<UnixStream> {
    let mut stream = UnixStream::connect(socket)?;
    ask(&mut stream)?;
    Ok(stream)
}

/// Gives each line that comes from `stream` to `take`, until that says no,
/// the other side ends or nobody listens to `to`. With `quiet` it is given
/// nothing as well, each time that nothing more came for so long, or that more
/// came all the time for [`GATHER_MAX`].
fn each_line<T>(
    mut stream: &UnixStream,
    bell: &Bell,
    to: &UnboundedSender<T>,
    quiet: Option<Duration>,
    mut take: impl FnMut(Option<&[u8]>) -> bool,
) -> io::Result<()> {
    let (mut said, mut buffer) = (Vec::new(), [0; 4096]);
    let mut waits = quiet;
    let mut since = None;
    loop {
        let mut fds =
            [PollFd::new(bell.fd(), libc::POLLIN), PollFd::new(stream.as_fd(), libc::POLLIN)];
        match poll(&mut fds, waits) {
            Err(error) if error.kind() != io::ErrorKind::Interrupted => return Err(error),
            _ => {}
        }
        let [is_rung, has_said] = fds.map(|fd| fd.revents() != 0);
        if is_rung {
            bell.heard();
        }
        if to.is_closed() {
            return Ok(());
        }
        if !has_said {
            // A signal says it once more, which changes nothing.
            since = None;
            if waits.take().is_some() && !take(None) {
                return Ok(());
            }
            continue;
        }
        waits = quiet;
        match stream.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => said.extend_from_slice(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        while let Some(end) = said.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = said.drain(..=end).collect();
            if !take(Some(&line)) {
                return Ok(());
            }
        }
        if said.len() > lines::LINE_MAX {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if since.get_or_insert_with(Instant::now).elapsed() >= GATHER_MAX {
            since = None;
            if waits.take().is_some() && !take(None) {
                return Ok(());
            }
        }
    }
}
