// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's pixels: the picture the game draws, and the buffers the
//! window server reads it from.
//!
//! The picture is kept, so that a game draws only what changes. A buffer
//! the window server is given cannot be written until it gives the
//! buffer back, so there are a few, and each is brought up to date from
//! the picture, by the rectangles that changed since it last showed,
//! before it is sent. The rectangles are written into the buffer's
//! memory file, which the window server has mapped (ADR 0851); the game
//! maps nothing. Only the rectangles the game said it changed are
//! written and told to the window server.

use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use sysapi::memory::MemoryFile;
use wayland_client::QueueHandle;
use wayland_client::protocol::{wl_buffer, wl_shm, wl_surface};
use window_frame::{Canvas, Rect};

use super::damage::Damage;
use super::desktop::Told;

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
    /// What changed in the picture since this buffer was last written.
    stale: Damage,
}

/// A window's picture and its buffers.
#[derive(Debug, Default)]
pub struct Pixels {
    size: (i32, i32),
    picture: Vec<u8>,
    buffers: Vec<Buffer>,
    /// What was drawn since the last picture sent.
    changed: Damage,
    /// Whether all of the picture is to be drawn: it has no size yet,
    /// has a new one, or is for another scheme.
    whole: bool,
    made: u32,
}

/// Writes the pixels of `rect` of `picture`, which is `wide` pixels
/// across, to the same place in `file`.
fn write_rect(file: &impl FileExt, picture: &[u8], wide: i32, rect: &Rect) -> io::Result<()> {
    let row = wide as usize * PIXEL;
    if rect.x == 0 && rect.w == wide {
        let (top, bottom) = (rect.y as usize * row, rect.bottom() as usize * row);
        return file.write_all_at(&picture[top..bottom], top as u64);
    }
    let (left, right) = (rect.x as usize * PIXEL, rect.right() as usize * PIXEL);
    for y in rect.y..rect.bottom() {
        let start = y as usize * row;
        file.write_all_at(&picture[start + left..start + right], (start + left) as u64)?;
    }
    Ok(())
}

impl Pixels {
    /// Gives the picture the size `size`. A picture whose size changes
    /// is empty: all of it is to be drawn again.
    pub fn resize(&mut self, size: (i32, i32)) {
        let size = (size.0.max(1), size.1.max(1));
        if size == self.size {
            return;
        }
        self.size = size;
        self.picture = vec![0; size.0 as usize * size.1 as usize * PIXEL];
        self.changed = Damage::default();
        self.whole = true;
        // Buffers of the old size go: those the window server reads,
        // when it gives them back.
        self.buffers.retain(|buffer| {
            if !buffer.busy {
                buffer.buffer.destroy();
            }
            buffer.busy
        });
    }

    /// Has all of the picture drawn again, as for another scheme.
    pub fn redo(&mut self) {
        self.whole = true;
    }

    /// Whether all of the picture is to be drawn.
    pub fn whole(&self) -> bool {
        self.whole
    }

    /// Lets `draw` draw on the picture, and notes what it says changed;
    /// all of the picture if it is to be drawn whole.
    pub fn paint(&mut self, draw: impl FnOnce(&mut Canvas<'_>) -> Vec<Rect>) {
        let picture = Rect::new(0, 0, self.size.0, self.size.1);
        let rects = draw(&mut Canvas::over(picture, &mut self.picture));
        if std::mem::take(&mut self.whole) {
            self.changed.add(&picture, &picture);
            return;
        }
        for rect in &rects {
            self.changed.add(rect, &picture);
        }
    }

    /// Notes that all of the picture is to be sent, as for a window
    /// server that has none of it.
    pub fn resend(&mut self) {
        let picture = Rect::new(0, 0, self.size.0, self.size.1);
        self.changed.add(&picture, &picture);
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
        let buffer = pool.create_buffer(0, size.0, size.1, stride, format, handle, number);
        pool.destroy();
        // A buffer just made has nothing of the picture yet.
        let mut stale = Damage::default();
        let picture = Rect::new(0, 0, size.0, size.1);
        stale.add(&picture, &picture);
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
        surface: &wl_surface::WlSurface,
        shm: &wl_shm::WlShm,
        handle: &QueueHandle<Told>,
    ) -> io::Result<bool> {
        if self.changed.is_empty() {
            return Ok(false);
        }
        let Some(at) = self.free(shm, handle)? else {
            return Ok(false);
        };
        let picture = Rect::new(0, 0, self.size.0, self.size.1);
        let changed = self.changed.take();
        for buffer in &mut self.buffers {
            for rect in &changed {
                buffer.stale.add(rect, &picture);
            }
        }
        let buffer = &mut self.buffers[at];
        for rect in buffer.stale.take() {
            write_rect(&buffer.file, &self.picture, self.size.0, &rect)?;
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

    /// Lets every buffer go, as the window server is gone: its
    /// connection ends the objects, so nothing is asked of it. The
    /// picture is kept, to show again.
    pub fn forget_buffers(&mut self) {
        self.buffers.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A picture `wide` by `high` whose every byte is its own number
    /// from 1 to 250, over and over.
    fn picture(wide: i32, high: i32) -> Vec<u8> {
        (0..wide as usize * high as usize * PIXEL).map(|at| (at % 250) as u8 + 1).collect()
    }

    /// A file of `bytes` zeros, in a folder of the test's own.
    fn blank_file(name: &str, bytes: usize) -> (std::path::PathBuf, File) {
        let path = std::env::temp_dir().join(format!("game-kit-{name}-{}", std::process::id()));
        fs::write(&path, vec![0; bytes]).unwrap();
        let file = fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
        (path, file)
    }

    #[test]
    fn a_rectangle_is_written_to_its_place_in_the_file_and_nothing_else() {
        let picture = picture(6, 4);
        let (path, file) = blank_file("rect", picture.len());
        write_rect(&file, &picture, 6, &Rect::new(1, 1, 2, 2)).unwrap();
        let written = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        for y in 0..4 {
            for x in 0..6 {
                let at = (y * 6 + x) * PIXEL;
                let inside = (1..3).contains(&x) && (1..3).contains(&y);
                let expected = if inside { &picture[at..at + PIXEL] } else { &[0; PIXEL][..] };
                assert_eq!(&written[at..at + PIXEL], expected, "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn rows_across_the_whole_picture_are_one_write() {
        let picture = picture(5, 6);
        let (path, file) = blank_file("rows", picture.len());
        write_rect(&file, &picture, 5, &Rect::new(0, 2, 5, 3)).unwrap();
        let written = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let (top, bottom) = (2 * 5 * PIXEL, 5 * 5 * PIXEL);
        assert!(written[..top].iter().all(|byte| *byte == 0));
        assert_eq!(&written[top..bottom], &picture[top..bottom]);
        assert!(written[bottom..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_picture_whose_size_changes_is_empty_and_is_to_be_drawn_whole() {
        let mut pixels = Pixels::default();
        pixels.resize((10, 4));
        assert!(pixels.whole());
        assert_eq!(pixels.picture.len(), 10 * 4 * PIXEL);
        pixels.paint(|canvas| {
            canvas.fill(Rect::new(0, 0, 2, 2), window_frame::Colour::WHITE);
            Vec::new()
        });
        // Drawn whole: what the game said changed is all of it.
        assert!(!pixels.whole());
        assert_eq!(pixels.changed.take(), [Rect::new(0, 0, 10, 4)]);
        assert_eq!(pixels.picture[..4], [255; 4]);
        // The same size changes nothing; another size empties it again.
        pixels.resize((10, 4));
        assert!(!pixels.whole());
        pixels.resize((6, 4));
        assert!(pixels.whole());
        assert!(pixels.picture.iter().all(|byte| *byte == 0));
        assert_eq!(pixels.size, (6, 4));
    }

    #[test]
    fn what_the_game_says_it_changed_is_noted_within_the_picture() {
        let mut pixels = Pixels::default();
        pixels.resize((20, 10));
        pixels.paint(|_| Vec::new());
        assert!(pixels.changed());
        pixels.changed.take();
        pixels.paint(|_| vec![Rect::new(15, 8, 20, 20), Rect::new(0, 0, 3, 3)]);
        assert_eq!(pixels.changed.take(), [Rect::new(0, 0, 3, 3), Rect::new(15, 8, 5, 2)]);
        assert!(!pixels.changed());
    }

    #[test]
    fn a_picture_that_is_to_be_sent_again_is_all_changed() {
        let mut pixels = Pixels::default();
        pixels.resize((8, 5));
        pixels.paint(|_| Vec::new());
        pixels.changed.take();
        pixels.resend();
        assert_eq!(pixels.changed.take(), [Rect::new(0, 0, 8, 5)]);
    }

    #[test]
    fn a_window_of_no_size_has_a_picture_of_a_pixel() {
        let mut pixels = Pixels::default();
        pixels.resize((0, -3));
        assert_eq!(pixels.size, (1, 1));
    }
}
