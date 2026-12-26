// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Files`], a folder's files as they are read.

use std::collections::VecDeque;
use std::fmt;
use std::fs::{self, DirEntry, ReadDir};
use std::future::poll_fn;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;

use super::job::Job;
use super::{FileError, FileRef, Seen};

/// How many entries one job reads.
const BATCH: usize = 256;

type Found = Result<FileRef, FileError>;

/// The folder as far as it is read.
struct Reading {
    folder: FileRef,
    entries: ReadDir,
}

enum Source {
    Unopened(FileRef),
    Open(Box<Reading>),
    /// A job holds the folder and reads the next batch.
    Busy(Job<(Source, VecDeque<Found>)>),
    Done,
}

/// Gives the files and folders in a folder ([`FileRef::children`]), one at
/// a time, in no set order. An entry that cannot be read gives its error and
/// the rest follow. Entries are read a batch at a time, as they are asked
/// for, and reading stops when this is dropped.
pub struct Files {
    source: Source,
    ready: VecDeque<Found>,
}

impl Files {
    pub(super) fn new(folder: FileRef) -> Files {
        Files { source: Source::Unopened(folder), ready: VecDeque::new() }
    }

    /// The next file, or `None` after the last.
    pub async fn next(&mut self) -> Option<Result<FileRef, FileError>> {
        poll_fn(|context| Pin::new(&mut *self).poll_next(context)).await
    }

    /// [`Files::next`], on a thread of the blocking pool.
    pub fn next_blocking(&mut self) -> Option<Result<FileRef, FileError>> {
        while self.ready.is_empty() {
            let source = std::mem::replace(&mut self.source, Source::Done);
            // A job already under way reads from a future; this form is
            // for a caller that has none, so there is no such job.
            if matches!(source, Source::Done | Source::Busy(_)) {
                return None;
            }
            (self.source, self.ready) = source.read_batch();
        }
        self.ready.pop_front()
    }
}

impl Stream for Files {
    type Item = Result<FileRef, FileError>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Found>> {
        loop {
            if let Some(file) = self.ready.pop_front() {
                return Poll::Ready(Some(file));
            }
            match std::mem::replace(&mut self.source, Source::Done) {
                Source::Done => return Poll::Ready(None),
                Source::Busy(mut job) => match Pin::new(&mut job).poll(context) {
                    Poll::Ready(read) => (self.source, self.ready) = read,
                    Poll::Pending => {
                        self.source = Source::Busy(job);
                        return Poll::Pending;
                    }
                },
                waiting => self.source = Source::Busy(Job::start(move || waiting.read_batch())),
            }
        }
    }
}

impl Source {
    /// Reads up to a batch of entries, on a pool thread.
    fn read_batch(self) -> (Source, VecDeque<Found>) {
        let mut reading = match self {
            Source::Unopened(folder) => match open(folder) {
                Ok(reading) => Box::new(reading),
                Err(error) => return (Source::Done, VecDeque::from([Err(error)])),
            },
            Source::Open(reading) => reading,
            Source::Busy(_) | Source::Done => return (Source::Done, VecDeque::new()),
        };
        let mut batch = VecDeque::with_capacity(BATCH);
        for _ in 0..BATCH {
            match reading.entries.next() {
                Some(Ok(entry)) => batch.push_back(reading.file(&entry)),
                // An error of the listing itself ends it: asking again may
                // give the same error for good.
                Some(Err(error)) => {
                    batch.push_back(Err(error.into()));
                    return (Source::Done, batch);
                }
                None => return (Source::Done, batch),
            }
        }
        (Source::Open(reading), batch)
    }
}

fn open(folder: FileRef) -> Result<Reading, FileError> {
    let entries = fs::read_dir(folder.folder_path()?)?;
    Ok(Reading { folder, entries })
}

impl Reading {
    fn file(&self, entry: &DirEntry) -> Found {
        let mut metadata = entry.metadata()?;
        // A link is the file it leads to. One that leads nowhere is still
        // listed, and its calls say what is wrong.
        if metadata.is_symlink()
            && let Ok(target) = fs::metadata(entry.path())
        {
            metadata = target;
        }
        Ok(self.folder.under(entry.file_name().into(), Seen::of(&metadata)))
    }
}

impl fmt::Debug for Files {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Files").finish_non_exhaustive()
    }
}
