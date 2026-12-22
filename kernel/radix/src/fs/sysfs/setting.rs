// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file of one number that root may write: the setting it shows, or, for
//! one that shows nothing, something to do.
//!
//! A write takes a number, with or without an end of line, and ends when
//! the change was made; it fails with why it was not. As with any generated
//! file, what a handle reads is what held when it was opened.

use core::any::Any;
use core::fmt;

use radix_vfs::mem::{self, KArc, KBox};
use radix_vfs::synthetic::{Generator, read_bytes};
use radix_vfs::{Access, Error, In, Kind, Node, NodeRef, Out, Result, Stat, Text, next_id};

/// The longest number a write takes, with its end of line.
const LONGEST: usize = 4;

/// Makes the change a number written asks for.
type Change = KBox<dyn Fn(u8) -> Result<()> + Send + Sync>;

/// What a file and its handles share.
struct Shared {
    id: u64,
    /// Writes the setting; `None` for a file that only takes one.
    show: Option<Generator>,
    change: Change,
}

/// A file that shows what `show` writes and gives `change` each number
/// written.
pub(super) fn setting(
    show: impl Fn(&mut Text) -> fmt::Result + Send + Sync + 'static,
    change: impl Fn(u8) -> Result<()> + Send + Sync + 'static,
) -> Result<NodeRef> {
    let show: Generator = mem::boxed(show)?;
    make(Some(show), mem::boxed(change)?)
}

/// A file that does `what` when `1` is written.
pub(super) fn trigger(what: impl Fn() -> Result<()> + Send + Sync + 'static) -> Result<NodeRef> {
    let change = move |number| if number == 1 { what() } else { Err(Error::InvalidArgument) };
    make(None, mem::boxed(change)?)
}

fn make(show: Option<Generator>, change: Change) -> Result<NodeRef> {
    Ok(mem::arc(File(mem::arc(Shared { id: next_id(), show, change })?))?)
}

impl Shared {
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: if self.show.is_some() { 0o644 } else { 0o200 } }
    }

    /// The setting as it is now.
    fn text(&self) -> Result<Text> {
        let mut text = Text::new();
        if let Some(show) = &self.show {
            let written = show(&mut text);
            if text.failed() {
                return Err(Error::NoMemory);
            }
            written.map_err(|_| Error::Io)?;
        }
        Ok(text)
    }

    /// Makes the change `data` asks for; a write has nowhere else to go,
    /// wherever it is made.
    fn write(&self, data: &dyn In) -> Result<usize> {
        let len = data.len();
        let mut bytes = [0; LONGEST];
        let line = bytes.get_mut(..len).ok_or(Error::InvalidArgument)?;
        data.get(0, line)?;
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let number = core::str::from_utf8(line).ok().and_then(|text| text.parse().ok());
        (self.change)(number.ok_or(Error::InvalidArgument)?)?;
        Ok(len)
    }

    fn stat(&self, size: usize) -> Stat {
        let now = radix_vfs::now();
        Stat {
            kind: Kind::File,
            size: size as u64,
            allocated: 0,
            id: self.id,
            created: now,
            modified: now,
            accessed: now,
            changed: now,
            links: 1,
            device: 0,
        }
    }
}

/// Cutting the file to nothing, which a shell's `>` asks for, changes
/// nothing.
fn cut(size: u64) -> Result<()> {
    if size == 0 { Ok(()) } else { Err(Error::NotSupported) }
}

/// The file.
struct File(KArc<Shared>);

impl Node for File {
    fn access(&self) -> Access {
        self.0.access()
    }

    fn stat(&self) -> Stat {
        self.0.stat(0)
    }

    fn open(&self, _want: u16) -> Result<Option<NodeRef>> {
        let text = self.0.text()?;
        Ok(Some(mem::arc(Handle { shared: self.0.clone(), text })?))
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        read_bytes(self.0.text()?.bytes(), offset, out)
    }

    fn write(&self, _offset: u64, data: &dyn In) -> Result<usize> {
        self.0.write(data)
    }

    fn set_size(&self, size: u64) -> Result<()> {
        cut(size)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The file as one handle has it.
struct Handle {
    shared: KArc<Shared>,
    text: Text,
}

impl Node for Handle {
    fn access(&self) -> Access {
        self.shared.access()
    }

    fn stat(&self) -> Stat {
        self.shared.stat(self.text.bytes().len())
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        read_bytes(self.text.bytes(), offset, out)
    }

    fn write(&self, _offset: u64, data: &dyn In) -> Result<usize> {
        self.shared.write(data)
    }

    fn set_size(&self, size: u64) -> Result<()> {
        cut(size)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
