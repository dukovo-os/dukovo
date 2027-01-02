// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`FileHandle`], a file open to be read and written in parts.
//!
//! The handle keeps its own place in the file and reads and writes at that
//! place, so it moves no offset that others share. One job on the blocking
//! pool runs at a time. A write is taken at once, and its error, if any, is
//! given by the next call, as tokio's files do: flush before trusting that
//! the bytes are in the file.

use std::fmt;
use std::fs::File;
use std::future::Future;
use std::io::{self, SeekFrom, Write};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use tokio::io::{AsyncRead, AsyncSeek, AsyncWrite, ReadBuf};

use super::FileError;
use super::job::Job;
use super::system::{read_at, write_all_at};

/// The most one job reads or writes.
const PART: usize = 256 << 10;

/// Says what a file is opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// To read it.
    Read,
    /// To read and to write it.
    ReadWrite,
    /// To add to its end.
    Append,
}

enum Busy {
    Idle,
    Reading(Job<io::Result<Vec<u8>>>),
    Writing(Job<io::Result<()>>),
    /// Finding where the end is, for a seek from it.
    Measuring(Job<io::Result<u64>>, i64),
}

/// Holds a file open for reading, writing or appending, which reads and
/// writes through tokio's [`AsyncRead`], [`AsyncSeek`] and [`AsyncWrite`]. Its
/// errors are `io::Error`s that hold a [`FileError`].
pub struct FileHandle {
    file: Arc<File>,
    access: Access,
    position: u64,
    busy: Busy,
    /// Read from the file and not yet taken, from `position` on.
    read: Vec<u8>,
    /// The error of a write that was already reported as taken.
    failed: Option<io::Error>,
}

impl FileHandle {
    pub(super) fn new(file: Arc<File>, access: Access) -> FileHandle {
        FileHandle { file, access, position: 0, busy: Busy::Idle, read: Vec::new(), failed: None }
    }

    /// The open file itself, for another process that is to have it.
    pub(crate) fn into_std(self) -> io::Result<File> {
        Arc::try_unwrap(self.file).or_else(|file| file.try_clone())
    }

    /// Waits until no write or seek is under way, then gives a failed
    /// write's error, once. A read under way is dropped: whatever follows
    /// it does not want its bytes.
    fn poll_idle(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.busy {
            Busy::Idle => {}
            Busy::Reading(_) => self.busy = Busy::Idle,
            Busy::Writing(job) => {
                let written = ready!(Pin::new(job).poll(context));
                self.busy = Busy::Idle;
                if let Err(error) = written {
                    self.failed = Some(wrapped(error));
                }
            }
            Busy::Measuring(job, from_end) => {
                let from_end = *from_end;
                let length = ready!(Pin::new(job).poll(context));
                self.busy = Busy::Idle;
                self.position = offset(length.map_err(wrapped)?, from_end)?;
            }
        }
        Poll::Ready(self.failed.take().map_or(Ok(()), Err))
    }
}

/// `error` as a handle gives it, holding what it means.
fn wrapped(error: io::Error) -> io::Error {
    FileError::from(error).into_io()
}

fn offset(from: u64, by: i64) -> io::Result<u64> {
    from.checked_add_signed(by).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "a seek to before the file's start")
    })
}

impl AsyncRead for FileHandle {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            if !self.read.is_empty() {
                let taken = self.read.len().min(buffer.remaining());
                buffer.put_slice(&self.read[..taken]);
                self.read.drain(..taken);
                self.position += taken as u64;
                return Poll::Ready(Ok(()));
            }
            if let Busy::Reading(job) = &mut self.busy {
                let read = ready!(Pin::new(job).poll(context));
                self.busy = Busy::Idle;
                self.read = read.map_err(wrapped)?;
                if self.read.is_empty() {
                    return Poll::Ready(Ok(()));
                }
                continue;
            }
            ready!(self.poll_idle(context))?;
            if buffer.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            let (file, position) = (Arc::clone(&self.file), self.position);
            let most = buffer.remaining().min(PART);
            self.busy = Busy::Reading(Job::start(move || {
                let mut part = vec![0; most];
                let read = read_at(&file, &mut part, position)?;
                part.truncate(read);
                Ok(part)
            }));
        }
    }
}

impl AsyncSeek for FileHandle {
    fn start_seek(mut self: Pin<&mut Self>, to: SeekFrom) -> io::Result<()> {
        if matches!(self.busy, Busy::Measuring(..)) {
            return Err(io::Error::other("another seek is under way"));
        }
        // What was read ahead is of the old place.
        self.read.clear();
        if matches!(self.busy, Busy::Reading(_)) {
            self.busy = Busy::Idle;
        }
        match to {
            SeekFrom::Start(to) => self.position = to,
            SeekFrom::Current(by) => self.position = offset(self.position, by)?,
            SeekFrom::End(by) => {
                // A write under way runs first, or the end would be short.
                if matches!(self.busy, Busy::Writing(_)) {
                    return Err(io::Error::other("flush before this seek"));
                }
                let file = Arc::clone(&self.file);
                let job = Job::start(move || Ok(file.metadata()?.len()));
                self.busy = Busy::Measuring(job, by);
            }
        }
        Ok(())
    }

    fn poll_complete(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<u64>> {
        ready!(self.poll_idle(context))?;
        Poll::Ready(Ok(self.position))
    }
}

impl AsyncWrite for FileHandle {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        ready!(self.poll_idle(context))?;
        if self.access == Access::Read {
            return Poll::Ready(Err(FileError::of(super::FileErrorKind::Denied).into_io()));
        }
        self.read.clear();
        let part = bytes[..bytes.len().min(PART)].to_vec();
        let taken = part.len();
        let (file, position) = (Arc::clone(&self.file), self.position);
        let append = self.access == Access::Append;
        let job = Job::start(move || {
            if append {
                // The system puts each write of an appending file at its end.
                (&*file).write_all(&part)
            } else {
                write_all_at(&file, &part, position)
            }
        });
        // The write was reported as done, so dropping the handle must not
        // take it back.
        self.busy = Busy::Writing(job.detached());
        self.position += taken as u64;
        Poll::Ready(Ok(taken))
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_idle(context)
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(context)
    }
}

impl fmt::Debug for FileHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileHandle")
            .field("access", &self.access)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}
