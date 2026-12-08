// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's pixels: the picture the painter draws, and the buffers
//! the window server reads it from.
//!
//! The picture is kept, so that only what changes is drawn again. A
//! buffer the window server is given cannot be written until it gives
//! the buffer back, so there are a few, and each is brought up to date
//! from the picture, by the rows that changed since it last showed,
//! before it is sent. The rows are written into the buffer's memory
//! file, which the window server has mapped (ADR 0851); the terminal
//! maps nothing.

use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use sysapi::memory::MemoryFile;
use wayland_client::QueueHandle;
use wayland_client::protocol::{wl_buffer, wl_shm, wl_surface};
use window_frame::{Canvas, Rect};

use crate::desktop::{Number, Told};

/// The bytes of a pixel.
const PIXEL: usize = 4;

/// The most buffers a window has: the one that shows, the one that is
/// sent, and one more for a window server that is slow to give one
/// back.
const BUFFERS_MOST: usize = 3;

/// A buffer.
#[derive(Debug)]
struct Buffer {
    number: u32,
    buffer: wl_buffer::WlBuffer,
    file: File,
    size: (i32, i32),
    /// The window server reads it.
    busy: bool,
    /// The rows that changed in the picture since this buffer was last
    /// written: from the first up to the one after the last.
    stale: Option<(i32, i32)>,
}

/// A window's picture and its buffers.
#[derive(Debug, Default)]
pub struct Pixels {
    size: (i32, i32),
    picture: Vec<u8>,
    buffers: Vec<Buffer>,
    /// What was drawn since the last picture sent.
    changed: Vec<Rect>,
    made: u32,
}

/// The rows `rows` and the rows of `rect` together.
fn with_rows(rows: Option<(i32, i32)>, rect: &Rect) -> Option<(i32, i32)> {
    Some(match rows {
        Some((from, to)) => (from.min(rect.y), to.max(rect.bottom())),
        None => (rect.y, rect.bottom()),
    })
}

impl Pixels {
    /// How wide and high the picture is, in pixels.
    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    /// Gives the picture the size `size`. A picture whose size changes
    /// is empty: all of it is to be drawn again.
    pub fn resize(&mut self, size: (i32, i32)) {
        let size = (size.0.max(1), size.1.max(1));
        if size == self.size {
            return;
        }
        self.size = size;
        self.picture = vec![0; size.0 as usize * size.1 as usize * PIXEL];
        self.changed.clear();
        // Buffers of the old size go: those the window server reads,
        // when it gives them back.
        self.buffers.retain(|buffer| {
            if !buffer.busy {
                buffer.buffer.destroy();
            }
            buffer.busy
        });
    }

    /// Lets `draw` draw on the rows of the picture that `rect` is in,
    /// and notes that `rect` of it changed. What `draw` draws above or
    /// beneath those rows is not drawn.
    pub fn draw(&mut self, rect: Rect, draw: impl FnOnce(&mut Canvas<'_>)) {
        let rect = rect.shared(&Rect::new(0, 0, self.size.0, self.size.1));
        if rect.is_empty() {
            return;
        }
        let row = self.size.0 as usize * PIXEL;
        let rows = Rect::new(0, rect.y, self.size.0, rect.h);
        let bytes = &mut self.picture[rect.y as usize * row..rect.bottom() as usize * row];
        draw(&mut Canvas::over(rows, bytes));
        self.changed.push(rect);
    }

    /// The pixel at (`x`, `y`) of the picture: blue, green, red and
    /// cover.
    #[cfg(test)]
    pub(crate) fn at(&self, x: i32, y: i32) -> [u8; PIXEL] {
        let index = (y as usize * self.size.0 as usize + x as usize) * PIXEL;
        [0, 1, 2, 3].map(|byte| self.picture[index + byte])
    }

    /// What was drawn since the last picture sent: the first row of it
    /// and the row after the last.
    #[cfg(test)]
    pub(crate) fn changed_rows(&self) -> Option<(i32, i32)> {
        self.changed.iter().fold(None, with_rows)
    }

    /// Forgets what was drawn, as sending the picture does.
    #[cfg(test)]
    pub(crate) fn forget_changed(&mut self) {
        self.changed.clear();
    }

    /// Whether something was drawn that has not been sent.
    pub fn changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// A buffer of the picture's size the window server does not read:
    /// its place among the buffers. One is made while there are fewer
    /// than [`BUFFERS_MOST`].
    fn free(
        &mut self,
        window: Number,
        shm: &wl_shm::WlShm,
        handle: &QueueHandle<Told>,
    ) -> io::Result<Option<usize>> {
        let size = self.size;
        if let Some(at) = self.buffers.iter().position(|b| !b.busy && b.size == size) {
            return Ok(Some(at));
        }
        if self.buffers.len() >= BUFFERS_MOST {
            return Ok(None);
        }
        let bytes = self.picture.len();
        let mut memory = MemoryFile::new()?;
        memory.set_len(bytes as u64)?;
        let file = File::from(memory.into_fd()?);
        let too_large = |_| io::Error::new(io::ErrorKind::InvalidInput, "the window is too large");
        let pool =
            shm.create_pool(file.as_fd(), i32::try_from(bytes).map_err(too_large)?, handle, ());
        self.made += 1;
        let number = self.made;
        let stride = size.0 * PIXEL as i32;
        let format = wl_shm::Format::Argb8888;
        let buffer =
            pool.create_buffer(0, size.0, size.1, stride, format, handle, (window, number));
        pool.destroy();
        // A new buffer has nothing of the picture yet.
        let stale = Some((0, size.1));
        self.buffers.push(Buffer { number, buffer, file, size, busy: false, stale });
        Ok(Some(self.buffers.len() - 1))
    }

    /// Attaches the picture to `surface`, in a buffer brought up to
    /// date, and says what of it changed. Returns whether it did: not
    /// when nothing changed, and not while the window server reads
    /// every buffer, in which case the picture is sent when one comes
    /// back ([`Pixels::given_back`]).
    ///
    /// # Errors
    ///
    /// When a buffer's memory cannot be had or written.
    pub fn send(
        &mut self,
        window: Number,
        surface: &wl_surface::WlSurface,
        shm: &wl_shm::WlShm,
        handle: &QueueHandle<Told>,
    ) -> io::Result<bool> {
        if self.changed.is_empty() {
            return Ok(false);
        }
        let Some(at) = self.free(window, shm, handle)? else {
            return Ok(false);
        };
        let changed = std::mem::take(&mut self.changed);
        let rows = changed.iter().fold(None, with_rows);
        for buffer in &mut self.buffers {
            if let Some(rows) = rows {
                buffer.stale = with_rows(buffer.stale, &Rect::new(0, rows.0, 0, rows.1 - rows.0));
            }
        }
        let buffer = &mut self.buffers[at];
        if let Some((from, to)) = buffer.stale.take() {
            let row = self.size.0 as usize * PIXEL;
            let (from, to) = (from.max(0) as usize * row, to.min(self.size.1) as usize * row);
            buffer.file.write_all_at(&self.picture[from..to], from as u64)?;
        }
        buffer.busy = true;
        surface.attach(Some(&buffer.buffer), 0, 0);
        for rect in changed {
            surface.damage_buffer(rect.x, rect.y, rect.w, rect.h);
        }
        Ok(true)
    }

    /// The window server reads the buffer `number` no more.
    pub fn given_back(&mut self, number: u32) {
        let size = self.size;
        self.buffers.retain_mut(|buffer| {
            if buffer.number != number {
                return true;
            }
            buffer.busy = false;
            if buffer.size != size {
                buffer.buffer.destroy();
            }
            buffer.size == size
        });
    }

    /// Lets every buffer go, as the window does when it closes.
    pub fn close(&mut self) {
        for buffer in self.buffers.drain(..) {
            buffer.buffer.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use window_frame::Colour;

    use super::*;

    #[test]
    fn what_is_drawn_is_noted_within_the_picture() {
        let mut pixels = Pixels::default();
        pixels.resize((10, 4));
        assert!(!pixels.changed());
        pixels.draw(Rect::new(8, 2, 5, 5), |canvas| {
            assert_eq!(canvas.rect(), Rect::new(0, 2, 10, 2));
            canvas.fill(Rect::new(8, 0, 2, 4), Colour::WHITE);
        });
        assert_eq!(pixels.changed, [Rect::new(8, 2, 2, 2)]);
        // Only its rows were drawn on.
        assert_eq!((pixels.at(8, 1), pixels.at(8, 2)), ([0; 4], [255; 4]));
        // Nothing of the picture: nothing is drawn or noted.
        pixels.draw(Rect::new(20, 0, 5, 5), |_| panic!("drawn outside the picture"));
        assert_eq!(pixels.changed.len(), 1);
        // A new size empties the picture and what was noted.
        pixels.resize((6, 4));
        assert!(!pixels.changed());
        assert!(pixels.picture.iter().all(|byte| *byte == 0));
        assert_eq!(pixels.picture.len(), 6 * 4 * 4);
    }

    #[test]
    fn rows_that_changed_are_from_the_first_to_after_the_last() {
        let rows = with_rows(None, &Rect::new(3, 5, 2, 2));
        assert_eq!(rows, Some((5, 7)));
        assert_eq!(with_rows(rows, &Rect::new(0, 1, 9, 1)), Some((1, 7)));
        assert_eq!(with_rows(rows, &Rect::new(0, 6, 9, 9)), Some((5, 15)));
    }
}
