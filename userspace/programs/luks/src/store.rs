// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a header is read and written: a device or a file, or bytes in
//! memory, for a backup being read and for tests.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Seek, SeekFrom};
use std::os::unix::fs::FileExt;

/// A device that holds a volume.
pub trait Store {
    /// Fills `buffer` from the byte `offset` on.
    ///
    /// # Errors
    ///
    /// The device's, or one that ends before the buffer is full.
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<()>;

    /// Writes `bytes` at `offset`.
    ///
    /// # Errors
    ///
    /// The device's.
    fn write_at(&self, bytes: &[u8], offset: u64) -> io::Result<()>;

    /// Has what was written on the medium before it returns.
    ///
    /// # Errors
    ///
    /// The device's.
    fn flush(&self) -> io::Result<()>;

    /// The device's size in bytes.
    ///
    /// # Errors
    ///
    /// The device's.
    fn len(&self) -> io::Result<u64>;

    /// Whether it holds nothing.
    ///
    /// # Errors
    ///
    /// As [`Store::len`].
    fn is_empty(&self) -> io::Result<bool> {
        self.len().map(|len| len == 0)
    }
}

impl Store for File {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<()> {
        self.read_exact_at(buffer, offset)
    }

    fn write_at(&self, bytes: &[u8], offset: u64) -> io::Result<()> {
        self.write_all_at(bytes, offset)
    }

    fn flush(&self) -> io::Result<()> {
        self.sync_all()
    }

    fn len(&self) -> io::Result<u64> {
        // A block device's metadata says its length is 0.
        let mut file = self;
        file.seek(SeekFrom::End(0))
    }
}

/// A device in memory.
#[derive(Debug, Default)]
pub struct Memory(RefCell<Vec<u8>>);

impl Memory {
    /// What it holds.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.0.borrow().clone()
    }
}

impl From<Vec<u8>> for Memory {
    fn from(bytes: Vec<u8>) -> Memory {
        Memory(RefCell::new(bytes))
    }
}

/// The part of a device of `len` bytes that `count` bytes at `offset` are.
fn range(len: usize, offset: u64, count: usize) -> io::Result<std::ops::Range<usize>> {
    usize::try_from(offset)
        .ok()
        .and_then(|start| Some(start..start.checked_add(count)?))
        .filter(|range| range.end <= len)
        .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
}

impl Store for Memory {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<()> {
        let bytes = self.0.borrow();
        buffer.copy_from_slice(&bytes[range(bytes.len(), offset, buffer.len())?]);
        Ok(())
    }

    fn write_at(&self, bytes: &[u8], offset: u64) -> io::Result<()> {
        let mut held = self.0.borrow_mut();
        let range = range(held.len(), offset, bytes.len())?;
        held[range].copy_from_slice(bytes);
        Ok(())
    }

    fn flush(&self) -> io::Result<()> {
        Ok(())
    }

    fn len(&self) -> io::Result<u64> {
        Ok(self.0.borrow().len() as u64)
    }
}
