// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's two shared-memory buffers: which one a frame goes into,
//! and how much of it is written.
//!
//! The window server reads a buffer from the commit that attaches it
//! until it releases it, so a window draws into the other one. A buffer
//! that was not written for a frame is behind by what that frame
//! changed: the [`Ledger`] keeps, for each buffer, the rows that are
//! older than the last frame, so that a frame writes only those. Rows
//! are kept as one band, since a buffer's rows lie one after the other
//! in its file and a band is one write.
//!
//! The memory is a [`MemoryFile`] that is written with `write_at` and
//! never mapped, so the window needs no `unsafe`.

use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use sysapi::memory::MemoryFile;
use wayland_client::QueueHandle;
use wayland_client::protocol::{wl_buffer, wl_shm};

use super::Told;
use crate::{Rect, WindowId};

/// How many buffers a window has: one shows while the other is drawn.
pub(super) const BUFFERS: usize = 2;

/// The bytes of a pixel.
const PIXEL: usize = 4;

/// The rows of a buffer that are older than the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stale {
    /// None: the buffer holds the last frame.
    #[default]
    Nothing,
    /// From the first row up to the one before `end`.
    Rows {
        /// The first row.
        first: u32,
        /// One past the last row.
        end: u32,
    },
    /// Every row: the buffer was just made, or was not written for a
    /// frame that says nothing of what it changed.
    All,
}

impl Stale {
    /// What is stale with the rows of `rows` too.
    fn with(self, rows: &Range<u32>) -> Stale {
        if rows.is_empty() {
            return self;
        }
        match self {
            Stale::Nothing => Stale::Rows { first: rows.start, end: rows.end },
            Stale::Rows { first, end } => {
                Stale::Rows { first: first.min(rows.start), end: end.max(rows.end) }
            }
            Stale::All => Stale::All,
        }
    }

    /// The rows of a buffer `height` rows high that are stale.
    fn rows(self, height: u32) -> Range<u32> {
        match self {
            Stale::Nothing => 0..0,
            Stale::Rows { first, end } => first.min(height)..end.min(height),
            Stale::All => 0..height,
        }
    }
}

/// The rows a frame `height` rows high changed, from its damage: all of
/// them for a frame that names none.
fn damaged_rows(damage: &[Rect], height: u32) -> Range<u32> {
    if damage.is_empty() {
        return 0..height;
    }
    let rows = damage.iter().filter(|rect| rect.width > 0 && rect.height > 0);
    let first = rows.clone().map(|rect| rect.y).min().unwrap_or(0);
    let end = rows.map(|rect| rect.y.saturating_add(rect.height)).max().unwrap_or(0);
    first.min(height)..end.min(height)
}

/// What the window server and the window each know of one buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    /// The window server reads it.
    busy: bool,
    /// Its size in pixels, once it has one.
    size: Option<(u32, u32)>,
    stale: Stale,
}

/// Which of the window's buffers is free, and what each lacks of the
/// last frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Ledger {
    entries: [Entry; BUFFERS],
    /// The size of the last frame sent, whose damage the next frame's
    /// is told against.
    last: Option<(u32, u32)>,
}

impl Ledger {
    /// The buffer a frame of `size` is drawn into: a free one that has
    /// that size already, else any free one, which is then made anew.
    /// None while the window server reads them all.
    pub(super) fn choose(&self, size: (u32, u32)) -> Option<usize> {
        let free = |at: &usize| !self.entries[*at].busy;
        let same = |at: &usize| self.entries[*at].size == Some(size);
        (0..BUFFERS).filter(free).find(same).or_else(|| (0..BUFFERS).find(free))
    }

    /// Notes that the buffer `at` is written for a frame of `size`
    /// that changed `damage`, and sent: it is busy, and every other
    /// buffer is behind by what the frame changed. Returns the rows to
    /// write into the buffer.
    pub(super) fn send(&mut self, at: usize, size: (u32, u32), damage: &[Rect]) -> Range<u32> {
        let changed = damaged_rows(damage, size.1);
        let entry = &mut self.entries[at];
        if entry.size != Some(size) {
            *entry = Entry { size: Some(size), stale: Stale::All, ..*entry };
        }
        let rows = entry.stale.with(&changed).rows(size.1);
        *entry = Entry { busy: true, stale: Stale::Nothing, ..*entry };
        // A frame of another size than the last says nothing of what
        // it changed in the buffers of the last: they lack all of it.
        let resized = self.last.replace(size) != Some(size);
        for (other, entry) in self.entries.iter_mut().enumerate() {
            if other != at {
                entry.stale = if resized { Stale::All } else { entry.stale.with(&changed) };
            }
        }
        rows
    }

    /// Notes that a frame went to the window server in a buffer that is
    /// none of these: they all lack it.
    pub(super) fn sent_elsewhere(&mut self) {
        for entry in &mut self.entries {
            entry.stale = Stale::All;
        }
    }

    /// Notes that the window server let go of the buffer `at`.
    pub(super) fn released(&mut self, at: usize) {
        self.entries[at].busy = false;
    }
}

/// A buffer, made of a file the window server maps. Dropping it
/// destroys it, so that the window server lets go of its memory: a
/// buffer is dropped only while the window server does not read it.
#[derive(Debug)]
struct Buffer {
    object: wl_buffer::WlBuffer,
    file: File,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.object.destroy();
    }
}

/// A window's buffers.
#[derive(Debug, Default)]
pub(super) struct Buffers {
    ledger: Ledger,
    buffers: [Option<Buffer>; BUFFERS],
    /// The bytes of the rows a frame writes, kept for the next frame.
    bytes: Vec<u8>,
}

impl Buffers {
    /// Takes the buffer a frame of `size` is drawn into, made anew if
    /// it has another size or none yet, and writes what it lacks of
    /// `pixels` into it. Returns its object, or none while the window
    /// server reads them all.
    ///
    /// # Errors
    ///
    /// When memory for a buffer cannot be had or written.
    pub(super) fn fill(
        &mut self,
        shm: &wl_shm::WlShm,
        window: WindowId,
        handle: &QueueHandle<Told>,
        size: (u32, u32),
        pixels: &[u32],
        damage: &[Rect],
    ) -> io::Result<Option<&wl_buffer::WlBuffer>> {
        let Some(at) = self.ledger.choose(size) else { return Ok(None) };
        if self.ledger.entries[at].size != Some(size) {
            self.buffers[at] = None;
        }
        if self.buffers[at].is_none() {
            self.buffers[at] = Some(make_buffer(shm, window, at, handle, size)?);
        }
        let rows = self.ledger.send(at, size, damage);
        let Some(buffer) = &self.buffers[at] else { return Ok(None) };
        let width = size.0 as usize;
        let (from, to) = (rows.start as usize * width, rows.end as usize * width);
        self.bytes.clear();
        self.bytes.extend(pixels[from..to].iter().flat_map(|pixel| pixel.to_ne_bytes()));
        buffer.file.write_all_at(&self.bytes, (from * PIXEL) as u64)?;
        Ok(Some(&buffer.object))
    }

    /// Notes that the window server let go of the buffer `at`.
    pub(super) fn released(&mut self, at: usize) {
        self.ledger.released(at);
    }

    /// Notes that a frame went to the window server in a buffer of
    /// another kind.
    pub(super) fn sent_elsewhere(&mut self) {
        self.ledger.sent_elsewhere();
    }
}

/// A buffer of `size` in memory of its own, which the window server
/// reads as the buffer number `at` of `window`.
fn make_buffer(
    shm: &wl_shm::WlShm,
    window: WindowId,
    at: usize,
    handle: &QueueHandle<Told>,
    size: (u32, u32),
) -> io::Result<Buffer> {
    let too_large = |_| io::Error::new(io::ErrorKind::InvalidInput, "the window is too large");
    let stride = i32::try_from(size.0 as usize * PIXEL).map_err(too_large)?;
    let bytes = i32::try_from(size.0 as usize * size.1 as usize * PIXEL).map_err(too_large)?;
    let width = i32::try_from(size.0).map_err(too_large)?;
    let height = i32::try_from(size.1).map_err(too_large)?;
    let mut memory = MemoryFile::new()?;
    memory.set_len(bytes as u64)?;
    let file = File::from(memory.into_fd()?);
    let pool = shm.create_pool(file.as_fd(), bytes, handle, ());
    let format = wl_shm::Format::Argb8888;
    let object = pool.create_buffer(0, width, height, stride, format, handle, (window, at));
    pool.destroy();
    Ok(Buffer { object, file })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (100, 50);

    fn rect(y: u32, height: u32) -> Rect {
        Rect { x: 0, y, width: 100, height }
    }

    #[test]
    fn a_frame_goes_into_a_free_buffer_and_none_while_both_are_read() {
        let mut ledger = Ledger::default();
        assert_eq!(ledger.choose(SIZE), Some(0));
        ledger.send(0, SIZE, &[]);
        assert_eq!(ledger.choose(SIZE), Some(1));
        ledger.send(1, SIZE, &[]);
        assert_eq!(ledger.choose(SIZE), None);
        ledger.released(0);
        assert_eq!(ledger.choose(SIZE), Some(0));
    }

    #[test]
    fn a_buffer_of_the_frame_s_size_is_chosen_before_one_that_must_be_made_anew() {
        let mut ledger = Ledger::default();
        ledger.send(0, (200, 100), &[]);
        ledger.send(1, SIZE, &[]);
        ledger.released(0);
        ledger.released(1);
        assert_eq!(ledger.choose(SIZE), Some(1));
        assert_eq!(ledger.choose((200, 100)), Some(0));
        assert_eq!(ledger.choose((10, 10)), Some(0));
    }

    #[test]
    fn a_new_buffer_is_written_whole_and_the_next_only_what_the_frames_changed() {
        let mut ledger = Ledger::default();
        assert_eq!(ledger.send(0, SIZE, &[rect(10, 5)]), 0..50);
        assert_eq!(ledger.send(1, SIZE, &[rect(20, 5)]), 0..50);
        ledger.released(0);
        ledger.released(1);
        // Buffer 0 lacks the second frame's rows, and its own third
        // frame's.
        assert_eq!(ledger.send(0, SIZE, &[rect(30, 5)]), 20..35);
        // Buffer 1 lacks what the third frame changed, and its own
        // fourth.
        assert_eq!(ledger.send(1, SIZE, &[rect(0, 2)]), 0..35);
    }

    #[test]
    fn a_frame_that_names_no_damage_changed_every_row() {
        let mut ledger = Ledger::default();
        ledger.send(0, SIZE, &[]);
        ledger.send(1, SIZE, &[rect(1, 1)]);
        ledger.released(0);
        assert_eq!(ledger.send(0, SIZE, &[]), 0..50);
        ledger.released(1);
        assert_eq!(ledger.send(1, SIZE, &[rect(3, 1)]), 0..50);
    }

    #[test]
    fn damage_beyond_the_frame_is_cut_and_empty_rectangles_change_nothing() {
        assert_eq!(damaged_rows(&[rect(40, 30)], 50), 40..50);
        assert_eq!(damaged_rows(&[rect(60, 5)], 50), 50..50);
        assert_eq!(damaged_rows(&[rect(5, 0)], 50), 0..0);
        assert_eq!(damaged_rows(&[rect(8, 2), rect(3, 1)], 50), 3..10);
    }

    #[test]
    fn a_buffer_of_a_new_size_is_written_whole() {
        let mut ledger = Ledger::default();
        ledger.send(0, SIZE, &[]);
        ledger.released(0);
        assert_eq!(ledger.send(0, (100, 60), &[rect(1, 1)]), 0..60);
    }

    #[test]
    fn a_frame_of_another_size_leaves_a_buffer_of_that_size_wholly_behind() {
        let mut ledger = Ledger::default();
        ledger.send(0, SIZE, &[]);
        ledger.send(1, (100, 60), &[]);
        ledger.released(0);
        ledger.released(1);
        // Back to the first size: buffer 1 is of the other size, and
        // buffer 0 holds a frame two frames old.
        ledger.send(0, SIZE, &[rect(1, 1)]);
        ledger.send(1, SIZE, &[rect(2, 1)]);
        ledger.released(0);
        assert_eq!(ledger.send(0, SIZE, &[rect(3, 1)]), 2..4);
        let mut resized = Ledger::default();
        resized.send(0, SIZE, &[]);
        resized.send(1, SIZE, &[]);
        resized.released(0);
        resized.released(1);
        // A frame of the first size comes between two of the second:
        // buffer 0 is of the second size, and lacks all of the frame
        // after it.
        resized.send(0, (100, 60), &[rect(1, 1)]);
        resized.send(1, SIZE, &[rect(1, 1)]);
        resized.released(0);
        assert_eq!(resized.send(0, (100, 60), &[rect(5, 1)]), 0..60);
    }

    #[test]
    fn a_frame_in_a_buffer_of_another_kind_leaves_every_buffer_behind() {
        let mut ledger = Ledger::default();
        ledger.send(0, SIZE, &[]);
        ledger.released(0);
        ledger.sent_elsewhere();
        assert_eq!(ledger.send(0, SIZE, &[rect(1, 1)]), 0..50);
    }
}
