// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Unix sockets on their way (ADR 0525): the rule that keeps a socket
//! sent among a send's files from coming to hold itself open, which no
//! process could then close.
//!
//! A socket keeps the queues it receives from (`Socket::each_kept`): a
//! connected stream socket the pipe it reads, a listening one the pipes
//! of the connections that wait for `accept`, a datagram socket its own
//! queue. Say that S holds T while T rides in a queue S keeps. A send of
//! a Unix socket T fails with too_many when
//!
//! - (a) a queue T keeps holds a Unix socket already, or
//! - (b) the queue the files go into is one that T keeps.
//!
//! Then no cycle of sockets holding each other can form. A send of T adds
//! only "holds T" for the keeper of the queue it goes into. By (a) T
//! holds nothing then, and by (b) the new link does not start at T, so
//! no cycle closes through T. Taking files out of a queue only takes
//! links away. Every check and the insertion that follows it happen
//! while [`SENDING`] is held, so two sends never each pass the check
//! against the state before the other. A queue changes keeper only when
//! `accept` gives a waiting connection its socket, which nothing can send
//! until it has it, and which nothing holds, so the move adds no cycle.
//!
//! [`SENDING`] is taken inside the target queue's lock, just before the
//! files go in, and held only while the kernel looks at its own state:
//! never across a wait, and never while a copy from or to a program's
//! memory, which can wait on a disk or a filesystem's server, is under
//! way. So the data that rides with the files is copied into the kernel
//! first, and a send that finds no room lets go, waits, and starts again
//! from the check.

use core::sync::atomic::Ordering;

use radix_abi::Status;
use radix_abi::errors::Kernel;
use radix_sync::{Mutex, MutexGuard};
use radix_vfs::{In, Slice};

use super::End;
use super::datagram::Inbox;
use crate::fs::patience::Patience;
use crate::fs::pipe::{self, ATOMIC, Files, Pipe};

/// Held while a send of Unix sockets checks the queues and puts them in.
static SENDING: Mutex<()> = Mutex::new(());

/// Holds [`SENDING`], for a check and the insertion after it. The caller
/// holds the target queue's lock, and waits for nothing until it lets
/// go.
pub(super) fn hold() -> MutexGuard<'static, ()> {
    SENDING.lock()
}

/// A queue, by identity: a pipe or a datagram socket's inbox.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Queue(usize);

impl Queue {
    pub(super) fn pipe(pipe: &Pipe) -> Queue {
        Queue(core::ptr::from_ref(pipe) as usize)
    }

    pub(super) fn inbox(inbox: &Inbox) -> Queue {
        Queue(core::ptr::from_ref(inbox) as usize)
    }
}

/// Checks the rule for each Unix socket among `files`, on their way into
/// `into`; called holding [`SENDING`]. A socket that cannot say which
/// queues it keeps yet, as `accept` is giving it its connection, fails
/// too.
pub(super) fn check(files: &Files, into: Queue) -> Result<(), Status> {
    for passed in files {
        let Some(socket) = passed.file().socket() else { continue };
        let mut refused = false;
        let said = socket.each_kept(&mut |queue, sockets| {
            refused |= queue == into || sockets > 0;
        });
        if !said || refused {
            return Err(Kernel::TooMany.status(0));
        }
    }
    Ok(())
}

/// `data` from byte `skip` on.
struct After<'a> {
    data: &'a dyn In,
    skip: usize,
}

impl In for After<'_> {
    fn len(&self) -> usize {
        self.data.len() - self.skip
    }

    fn get(&self, at: usize, out: &mut [u8]) -> radix_vfs::Result<()> {
        self.data.get(self.skip + at, out)
    }
}

/// Sends `data`, which holds a byte at least, on `end`'s connection with
/// `files`, among which a Unix socket rides, as `End::send` sends: its
/// first [`ATOMIC`] bytes go whole with the files once the rule lets them
/// in, and the rest after, as a write does. Waits for room as
/// `patience` says.
pub(super) fn send_stream(
    end: &End,
    data: &dyn In,
    files: Files,
    patience: Patience,
    signal: bool,
) -> Result<usize, Status> {
    if end.shut_write.load(Ordering::Acquire) {
        return pipe::broken(0, signal);
    }
    debug_assert!(!data.is_empty(), "a stream's files ride on a byte");
    let first = data.len().min(ATOMIC);
    let mut copied = pipe::storage(first)?;
    data.get(0, &mut copied).map_err(crate::fs::status)?;
    let mut files = Some(files);
    loop {
        // Let go once the call returns, after the pipe's lock.
        let mut held = None;
        let wrote = end.tx.write_admitted(&Slice(&copied), &mut files, signal, &mut |sent| {
            let sending = hold();
            check(sent, Queue::pipe(&end.tx))?;
            held = Some(sending);
            Ok(())
        });
        drop(held);
        match wrote {
            Ok(_) => break,
            Err(err) if err == Kernel::WouldBlock.status(0) && patience.waits() => {
                end.tx.wait_writable(first, patience)?;
            }
            Err(err) => return Err(err),
        }
    }
    if first == data.len() {
        return Ok(first);
    }
    // The rest as any write, which gives a short count rather than an
    // error once some has gone, and so raises no SIGPIPE, as on Linux.
    let rest = After { data, skip: first };
    Ok(first + end.tx.write_files(&rest, None, patience, false).unwrap_or(0))
}

/// Sends `data` as one record on `end`'s connection, which keeps records'
/// bounds (ADR 0633), with `files`, among which a Unix socket rides, as
/// `End::send` sends: whole, with the files, once the rule lets them in.
/// The record is copied into the kernel first, as a stream's first bytes
/// are. Waits for room as `patience` says.
pub(super) fn send_record(
    end: &End,
    data: &dyn In,
    files: Files,
    patience: Patience,
) -> Result<usize, Status> {
    if end.shut_write.load(Ordering::Acquire) {
        return pipe::broken(0, false);
    }
    // A record that can never fit is refused before it is copied.
    if data.len() > end.tx.size() {
        return Err(Kernel::MessageTooLong.status(0));
    }
    let mut copied = pipe::storage(data.len())?;
    data.get(0, &mut copied).map_err(crate::fs::status)?;
    let mut files = Some(files);
    loop {
        // Let go once the call returns, after the pipe's lock.
        let mut held = None;
        let wrote = end.tx.write_record_admitted(&Slice(&copied), &mut files, &mut |sent| {
            let sending = hold();
            check(sent, Queue::pipe(&end.tx))?;
            held = Some(sending);
            Ok(())
        });
        drop(held);
        match wrote {
            Err(err) if err == Kernel::WouldBlock.status(0) && patience.waits() => {
                end.tx.wait_writable(copied.len(), patience)?;
            }
            wrote => return wrote,
        }
    }
}

/// Puts `bytes` back in `pipe`, empty and big enough for them, as a
/// restore gives a queue again what it held (ADR 0957): as records of
/// `records`' lengths if it keeps their bounds, else as a stream, with
/// each of `riding`'s files, by place (the byte or record, counted from
/// the first, they ride on), going in through the rule for sockets on
/// their way as a send's do. busy if it does not fit at once.
pub(crate) fn fill(
    pipe: &Pipe,
    bytes: &[u8],
    records: Option<&[u64]>,
    riding: &mut dyn Iterator<Item = (u64, Files)>,
) -> Result<(), Status> {
    let busy = |err: Status| {
        if err == Kernel::WouldBlock.status(0) { Kernel::Busy.status(0) } else { err }
    };
    let mut next = riding.next();
    // Each piece goes with the files riding on its first byte or record.
    let put = |piece: &[u8], files: Option<Files>, record: bool| -> Result<(), Status> {
        let mut files = files.filter(|files| !files.is_empty());
        let queue = Queue::pipe(pipe);
        let mut admit = |sent: &Files| -> Result<(), Status> {
            let _sending = hold();
            check(sent, queue)
        };
        if record {
            pipe.write_record_admitted(&Slice(piece), &mut files, &mut admit).map_err(busy)?;
            return Ok(());
        }
        let mut done = 0;
        if files.is_some() {
            let first = piece.len().min(ATOMIC);
            done = pipe
                .write_admitted(&Slice(&piece[..first]), &mut files, false, &mut admit)
                .map_err(busy)?;
        }
        while done < piece.len() {
            done += pipe.write(&Slice(&piece[done..]), true, false).map_err(busy)?;
        }
        Ok(())
    };
    match records {
        Some(lengths) => {
            let mut at = 0usize;
            for (number, &length) in lengths.iter().enumerate() {
                let end = usize::try_from(length).ok().and_then(|length| at.checked_add(length));
                let record = end.and_then(|end| bytes.get(at..end));
                let record = record.ok_or(Kernel::InvalidArgument.status(0))?;
                let files = match next.take() {
                    Some((place, files)) if place == number as u64 => {
                        next = riding.next();
                        Some(files)
                    }
                    other => {
                        next = other;
                        None
                    }
                };
                put(record, files, true)?;
                at += record.len();
            }
        }
        None => {
            let mut at = 0usize;
            while at < bytes.len() {
                let files = match next.take() {
                    Some((place, files)) if place == at as u64 => {
                        next = riding.next();
                        Some(files)
                    }
                    other => {
                        next = other;
                        None
                    }
                };
                // Up to the byte the next files ride on.
                let end = next.as_ref().map_or(bytes.len(), |(place, _)| {
                    usize::try_from(*place).unwrap_or(usize::MAX).min(bytes.len())
                });
                if end <= at {
                    return Err(Kernel::InvalidArgument.status(0));
                }
                put(&bytes[at..end], files, false)?;
                at = end;
            }
        }
    }
    // Files on no byte or record that is there.
    if next.is_some() {
        return Err(Kernel::InvalidArgument.status(0));
    }
    Ok(())
}
