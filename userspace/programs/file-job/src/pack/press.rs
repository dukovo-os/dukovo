// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The threads that pack pieces side by side.
//!
//! They end by themselves once nobody hands them any more, and nobody waits
//! for that: a job that is stopped ends at once, though a piece for 7Z may
//! take seconds.

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use super::shrink;
use super::zip::{Keys, Lock};

/// How a piece is packed.
pub(super) enum Way {
    /// For ZIP: with deflate, as the last piece of its file or not. The
    /// first piece of one that is locked has its key made, too.
    Deflate { is_last: bool, lock: Option<Lock> },
    /// As a frame of Zstandard.
    Zstd,
    /// As a part of an LZMA2 stream that needs nothing of those before it.
    Lzma2,
}

/// A piece that is to be packed.
pub(super) struct Asked {
    pub(super) raw: Vec<u8>,
    pub(super) way: Way,
}

/// A piece that is packed.
pub(super) struct Packed {
    pub(super) bytes: Vec<u8>,
    /// What it was, when it is no larger than the packed bytes.
    pub(super) raw: Option<Vec<u8>>,
    pub(super) keys: Option<Keys>,
}

impl Asked {
    fn pack(self) -> Packed {
        let Asked { raw, way } = self;
        match way {
            Way::Deflate { is_last, lock } => {
                let bytes = shrink::deflate(&raw, is_last);
                let keys = lock.map(|lock| lock.keys());
                let raw = (raw.len() <= bytes.len()).then_some(raw);
                Packed { bytes, raw, keys }
            }
            Way::Zstd => Packed { bytes: shrink::zstd(&raw), raw: None, keys: None },
            Way::Lzma2 => Packed { bytes: shrink::lzma2(&raw), raw: None, keys: None },
        }
    }
}

type Task = (Asked, Sender<Packed>);

/// Where the outcome of a piece arrives.
pub(super) struct Slot(Receiver<Packed>);

impl Slot {
    /// The packed piece, if it is there within `wait`.
    pub(super) fn wait(&self, wait: Duration) -> Option<Packed> {
        match self.0.recv_timeout(wait) {
            Ok(packed) => Some(packed),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => panic!("a thread that packs is gone"),
        }
    }
}

/// The threads.
pub(super) struct Press {
    tasks: Sender<Task>,
    threads: usize,
}

impl Press {
    pub(super) fn new(threads: usize) -> io::Result<Press> {
        let (tasks, to_do) = mpsc::channel::<Task>();
        let to_do = Arc::new(Mutex::new(to_do));
        for _ in 0..threads {
            let to_do = Arc::clone(&to_do);
            thread::Builder::new().name("pack".into()).spawn(move || {
                loop {
                    let task = to_do.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((asked, to)) = task else { return };
                    // It may not be wanted any more.
                    let _ = to.send(asked.pack());
                }
            })?;
        }
        Ok(Press { tasks, threads })
    }

    pub(super) fn threads(&self) -> usize {
        self.threads
    }

    pub(super) fn pack(&self, asked: Asked) -> Slot {
        let (to, slot) = mpsc::channel();
        // Without a thread the slot says so.
        let _ = self.tasks.send((asked, to));
        Slot(slot)
    }
}
