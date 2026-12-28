// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asks an SFTP server over a stream.
//!
//! Each request has a number, by which its answer is known, so that the
//! parts of a long read or write are on their way all at once. Whatever
//! goes wrong with the stream or with what comes over it ends the
//! connection: there is no telling where the next packet would begin, or
//! what an answer would be of. Every call after that fails with
//! `ENOTCONN`, and asks nothing.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::ops::Range;
use std::time::Instant;

use folder_server::Errno;

use crate::wire::{
    self, Attrs, Extensions, Limits, Name, PACKET_MAX, Reply, Request, Statvfs, Writer, kind,
    status,
};

/// The bytes of one read or write of a server that does not say what it
/// takes, which every server does (the draft, section 3).
const PART: u32 = 32 << 10;

/// The least and the most of one read or write, whatever a server says.
const PART_MIN: u64 = 1 << 10;
const PART_MAX: u64 = 255 << 10;

/// How many parts of a read or write are on the way at the most.
const PARTS_AT_ONCE: usize = 64;

/// What leads to a server's SFTP subsystem.
pub trait Stream: Read + Write + Send {
    /// Has what is read and written from here on fail with `TimedOut` once
    /// it is `until`, whatever has come by then.
    fn give_up_at(&mut self, until: Instant);
}

/// A connection to an SFTP server.
pub struct Client<S> {
    stream: S,
    /// The number of the last request.
    last: u32,
    /// The requests that have no answer yet, and those whose answer nobody
    /// waits for.
    waiting: HashSet<u32>,
    unheard: HashSet<u32>,
    is_over: bool,
    extensions: Extensions,
    read_part: u32,
    write_part: u32,
}

/// The error of a stream that failed.
fn stream_error(error: &io::Error) -> Errno {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => libc::ETIMEDOUT,
        _ => libc::ENOTCONN,
    }
}

/// The error that a status other than `OK` stands for.
fn status_error(code: u32) -> Errno {
    match code {
        status::NO_SUCH_FILE => libc::ENOENT,
        status::PERMISSION_DENIED => libc::EACCES,
        status::OP_UNSUPPORTED => libc::EOPNOTSUPP,
        status::NO_CONNECTION | status::CONNECTION_LOST => libc::ENOTCONN,
        _ => libc::EIO,
    }
}

/// The parts of `whole`, each `part` bytes long but the last.
fn parts(whole: Range<u64>, part: u32) -> VecDeque<Range<u64>> {
    let starts = whole.clone().step_by(part as usize);
    starts.map(|start| start..whole.end.min(start.saturating_add(part.into()))).collect()
}

/// How long the parts are for a server that takes `limit`.
fn part_of(limit: u64) -> u32 {
    if limit == 0 { PART } else { limit.clamp(PART_MIN, PART_MAX) as u32 }
}

impl<S: Stream> Client<S> {
    /// Opens the conversation with the server at the other end of `stream`,
    /// until `until` at the latest.
    ///
    /// # Errors
    ///
    /// `ETIMEDOUT`, `ENOTCONN` when the stream ends or what comes over it is
    /// not SFTP, and `EPROTONOSUPPORT` for a server that does not speak
    /// version 3.
    pub fn new(mut stream: S, until: Instant) -> Result<Client<S>, Errno> {
        stream.give_up_at(until);
        let mut client = Client {
            stream,
            last: 0,
            waiting: HashSet::new(),
            unheard: HashSet::new(),
            is_over: false,
            extensions: Extensions::default(),
            read_part: PART,
            write_part: PART,
        };
        client.send_bytes(&Writer::new(kind::INIT).u32(wire::VERSION).finish())?;
        let packet = client.receive_packet()?;
        let (version, extensions) = Extensions::read(&packet).map_err(|_| client.end())?;
        if version != wire::VERSION {
            return Err(libc::EPROTONOSUPPORT);
        }
        client.extensions = extensions;
        if extensions.limits {
            let answer = client.extended(Request::Limits)?;
            let limits = Limits::read(&answer).map_err(|_| client.end())?;
            client.read_part = part_of(limits.read);
            client.write_part = part_of(limits.write);
        }
        Ok(client)
    }

    /// Has the requests from here on end by `until`.
    pub(crate) fn begin(&mut self, until: Instant) {
        self.stream.give_up_at(until);
    }

    pub(crate) fn is_over(&self) -> bool {
        self.is_over
    }

    pub(crate) fn extensions(&self) -> Extensions {
        self.extensions
    }

    /// Ends the connection, and gives the error of that.
    fn end(&mut self) -> Errno {
        self.is_over = true;
        libc::ENOTCONN
    }

    fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), Errno> {
        if self.is_over {
            return Err(libc::ENOTCONN);
        }
        let sent = self.stream.write_all(bytes).and_then(|()| self.stream.flush());
        sent.map_err(|error| {
            self.is_over = true;
            stream_error(&error)
        })
    }

    fn receive_bytes(&mut self, length: usize) -> Result<Vec<u8>, Errno> {
        if self.is_over {
            return Err(libc::ENOTCONN);
        }
        let mut bytes = vec![0; length];
        self.stream.read_exact(&mut bytes).map_err(|error| {
            self.is_over = true;
            stream_error(&error)
        })?;
        Ok(bytes)
    }

    /// The next packet, without its length.
    fn receive_packet(&mut self) -> Result<Vec<u8>, Errno> {
        let length = self.receive_bytes(4)?;
        let length = length.iter().fold(0, |all, &byte| all << 8 | usize::from(byte));
        if length > PACKET_MAX {
            return Err(self.end());
        }
        self.receive_bytes(length)
    }

    fn send(&mut self, request: Request<'_>) -> Result<u32, Errno> {
        self.last = self.last.wrapping_add(1);
        self.send_bytes(&request.packet(self.last))?;
        self.waiting.insert(self.last);
        Ok(self.last)
    }

    /// The next answer, to whichever request that waits.
    fn receive(&mut self) -> Result<(u32, Reply), Errno> {
        loop {
            let packet = self.receive_packet()?;
            let (number, reply) = Reply::read(&packet).map_err(|_| self.end())?;
            if self.waiting.remove(&number) {
                return Ok((number, reply));
            }
            if !self.unheard.remove(&number) {
                return Err(self.end());
            }
        }
    }

    /// Asks `request`, with nothing else on the way, and takes of the answer
    /// what `pick` finds in it. A status in its place is its error.
    fn ask<T>(
        &mut self,
        request: Request<'_>,
        pick: impl FnOnce(Reply) -> Result<T, Reply>,
    ) -> Result<T, Errno> {
        self.send(request)?;
        let (_, reply) = self.receive()?;
        pick(reply).map_err(|other| self.refusal(&other))
    }

    /// The error of an answer that is not what was asked for.
    fn refusal(&mut self, reply: &Reply) -> Errno {
        match *reply {
            Reply::Status(code) if code != status::OK => status_error(code),
            _ => self.end(),
        }
    }

    fn done(&mut self, request: Request<'_>) -> Result<(), Errno> {
        self.ask(request, |reply| match reply {
            Reply::Status(status::OK) => Ok(()),
            other => Err(other),
        })
    }

    fn handle(&mut self, request: Request<'_>) -> Result<Vec<u8>, Errno> {
        self.ask(request, |reply| match reply {
            Reply::Handle(handle) => Ok(handle),
            other => Err(other),
        })
    }

    fn attrs(&mut self, request: Request<'_>) -> Result<Attrs, Errno> {
        self.ask(request, |reply| match reply {
            Reply::Attrs(attrs) => Ok(attrs),
            other => Err(other),
        })
    }

    /// The one name of an answer to `REALPATH` or `READLINK`.
    fn name(&mut self, request: Request<'_>) -> Result<Vec<u8>, Errno> {
        self.ask(request, |reply| match reply {
            Reply::Names(mut names) if names.len() == 1 => Ok(names.remove(0).name),
            other => Err(other),
        })
    }

    fn extended(&mut self, request: Request<'_>) -> Result<Vec<u8>, Errno> {
        self.ask(request, |reply| match reply {
            Reply::Extended(answer) => Ok(answer),
            other => Err(other),
        })
    }

    pub(crate) fn open(&mut self, path: &[u8], flags: u32, attrs: Attrs) -> Result<Vec<u8>, Errno> {
        self.handle(Request::Open { path, flags, attrs })
    }

    pub(crate) fn opendir(&mut self, path: &[u8]) -> Result<Vec<u8>, Errno> {
        self.handle(Request::Opendir(path))
    }

    /// The next names of an open folder, none at its end.
    pub(crate) fn readdir(&mut self, handle: &[u8]) -> Result<Option<Vec<Name>>, Errno> {
        self.ask(Request::Readdir(handle), |reply| match reply {
            // A server that gives no names and no end would be asked for good.
            Reply::Names(names) if !names.is_empty() => Ok(Some(names)),
            Reply::Status(status::EOF) => Ok(None),
            other => Err(other),
        })
    }

    pub(crate) fn close(&mut self, handle: &[u8]) -> Result<(), Errno> {
        self.done(Request::Close(handle))
    }

    /// Closes what was only read, and does not wait for the answer: it would
    /// say nothing that matters. A server that owes many is waited for.
    pub(crate) fn let_go(&mut self, handle: &[u8]) -> Result<(), Errno> {
        if self.unheard.len() >= PARTS_AT_ONCE {
            return self.close(handle);
        }
        let number = self.send(Request::Close(handle))?;
        self.waiting.remove(&number);
        self.unheard.insert(number);
        Ok(())
    }

    pub(crate) fn lstat(&mut self, path: &[u8]) -> Result<Attrs, Errno> {
        self.attrs(Request::Lstat(path))
    }

    pub(crate) fn stat(&mut self, path: &[u8]) -> Result<Attrs, Errno> {
        self.attrs(Request::Stat(path))
    }

    pub(crate) fn fstat(&mut self, handle: &[u8]) -> Result<Attrs, Errno> {
        self.attrs(Request::Fstat(handle))
    }

    pub(crate) fn setstat(&mut self, path: &[u8], attrs: Attrs) -> Result<(), Errno> {
        self.done(Request::Setstat { path, attrs })
    }

    pub(crate) fn fsetstat(&mut self, handle: &[u8], attrs: Attrs) -> Result<(), Errno> {
        self.done(Request::Fsetstat { handle, attrs })
    }

    pub(crate) fn remove(&mut self, path: &[u8]) -> Result<(), Errno> {
        self.done(Request::Remove(path))
    }

    pub(crate) fn mkdir(&mut self, path: &[u8], attrs: Attrs) -> Result<(), Errno> {
        self.done(Request::Mkdir { path, attrs })
    }

    pub(crate) fn rmdir(&mut self, path: &[u8]) -> Result<(), Errno> {
        self.done(Request::Rmdir(path))
    }

    pub(crate) fn realpath(&mut self, path: &[u8]) -> Result<Vec<u8>, Errno> {
        self.name(Request::Realpath(path))
    }

    pub(crate) fn readlink(&mut self, path: &[u8]) -> Result<Vec<u8>, Errno> {
        self.name(Request::Readlink(path))
    }

    pub(crate) fn symlink(&mut self, target: &[u8], link: &[u8]) -> Result<(), Errno> {
        self.done(Request::Symlink { target, link })
    }

    pub(crate) fn rename(&mut self, from: &[u8], to: &[u8]) -> Result<(), Errno> {
        self.done(Request::Rename { from, to })
    }

    pub(crate) fn posix_rename(&mut self, from: &[u8], to: &[u8]) -> Result<(), Errno> {
        self.done(Request::PosixRename { from, to })
    }

    pub(crate) fn hardlink(&mut self, from: &[u8], to: &[u8]) -> Result<(), Errno> {
        self.done(Request::Hardlink { from, to })
    }

    pub(crate) fn fsync(&mut self, handle: &[u8]) -> Result<(), Errno> {
        self.done(Request::Fsync(handle))
    }

    pub(crate) fn statvfs(&mut self, path: &[u8]) -> Result<Statvfs, Errno> {
        let answer = self.extended(Request::Statvfs(path))?;
        Statvfs::read(&answer).map_err(|_| self.end())
    }

    /// Reads up to `size` bytes of an open file from `offset` on: fewer only
    /// at its end.
    pub(crate) fn read(&mut self, handle: &[u8], offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
        let mut end = offset.checked_add(size.into()).ok_or(libc::EINVAL)?;
        let mut data = vec![0; size as usize];
        let request = |part: &Range<u64>| {
            // A part is no longer than PART_MAX.
            let length = (part.end - part.start) as u32;
            Request::Read { handle, offset: part.start, length }
        };
        self.transfer(parts(offset..end, self.read_part), request, |part, reply| match reply {
            Reply::Data(got) if got.len() as u64 > part.end - part.start => Err(Reply::Data(got)),
            Reply::Data(got) if !got.is_empty() => {
                let at = (part.start - offset) as usize;
                data[at..at + got.len()].copy_from_slice(&got);
                // A read may give less than asked before the file's end.
                let rest = part.start + got.len() as u64..part.end;
                Ok((!rest.is_empty()).then_some(rest))
            }
            Reply::Data(_) | Reply::Status(status::EOF) => {
                end = end.min(part.start);
                Ok(None)
            }
            other => Err(other),
        })?;
        data.truncate((end - offset) as usize);
        Ok(data)
    }

    /// Writes `data` to an open file from `offset` on.
    pub(crate) fn write(&mut self, handle: &[u8], offset: u64, data: &[u8]) -> Result<(), Errno> {
        let end = offset.checked_add(data.len() as u64).ok_or(libc::EINVAL)?;
        let request = |part: &Range<u64>| {
            let range = (part.start - offset) as usize..(part.end - offset) as usize;
            Request::Write { handle, offset: part.start, data: &data[range] }
        };
        self.transfer(parts(offset..end, self.write_part), request, |_, reply| match reply {
            Reply::Status(status::OK) => Ok(None),
            other => Err(other),
        })
    }

    /// Asks for each of `parts`, several at once, and gives each answer to
    /// `take`, which gives back what of the part is to be asked for again.
    /// After an error no more is asked, and the answers on the way are taken
    /// before it is returned.
    fn transfer<'a>(
        &mut self,
        mut parts: VecDeque<Range<u64>>,
        request: impl Fn(&Range<u64>) -> Request<'a>,
        mut take: impl FnMut(&Range<u64>, Reply) -> Result<Option<Range<u64>>, Reply>,
    ) -> Result<(), Errno> {
        let mut asked = HashMap::new();
        let mut failed = Ok(());
        loop {
            while asked.len() < PARTS_AT_ONCE
                && failed.is_ok()
                && let Some(part) = parts.pop_front()
            {
                asked.insert(self.send(request(&part))?, part);
            }
            if asked.is_empty() {
                return failed;
            }
            let (number, reply) = self.receive()?;
            let Some(part) = asked.remove(&number) else { return Err(self.end()) };
            match take(&part, reply) {
                Ok(rest) => parts.extend(rest),
                Err(other) => failed = failed.and(Err(self.refusal(&other))),
            }
        }
    }
}
