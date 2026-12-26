// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How windowd reaches the display layer (radix-display(2)): its
//! requests, and pixels the renderer draws a picture's in.
//!
//! [`Card`] is the holder consoled lent. A picture's pixels are the
//! pages of a memory file, which the renderer maps and draws in, and
//! which the card reads at a beat or at any moment
//! (`CARD_SHARED_PAGES`): no frame is copied on its way to a screen.
//! windowd maps the same pages once more ([`Mapped`]), for what it
//! changes of a frame where the frame lies, as a color filter does
//! (ADR 0887): as cells, since the renderer draws in them too.
//!
//! The tests give [`crate::screens::Screens`] a link of their own, which
//! keeps each request and gives pixels of pixman's.

use std::cell::Cell;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use display::abi::{Buffer, FORMAT_XRGB8888, Picture};
use display::{Control, Holder};
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Fourcc, Modifier};
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer, PixmanTarget};
use sysapi::kernel;
use sysapi::memory::{MemoryFile, SharedCells};

/// Where in a memory file a program drew pixels that a card can show
/// from there: every pixel is four bytes, of which the card shows the
/// red, the green and the blue (`FORMAT_XRGB8888`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    /// Where in the file the first row starts.
    pub offset: u64,
    /// The width and the height in pixels.
    pub size: (u32, u32),
    /// The bytes from one row to the next.
    pub row_bytes: u32,
}

/// A holder's file, and the pixels of the pictures made on it.
pub trait Link: Control + Sized {
    /// What the renderer draws a picture's pixels through.
    type Pixels;

    /// Makes a picture of `format` and `size` (width, height) on `card`
    /// that the program draws itself. Returns its number and its
    /// pixels.
    ///
    /// # Errors
    ///
    /// What the layer's requests fail with, and ENOSPC or ENOMEM when
    /// the system has no room for the pixels.
    fn pixels(
        holder: &Holder<Self>,
        card: u32,
        format: u32,
        size: (u32, u32),
    ) -> io::Result<(u32, Self::Pixels)>;

    /// Makes a picture on `card` of the pixels a program drew at
    /// `source` of the memory file `file`, which the card reads where
    /// they are. Returns the picture's number.
    ///
    /// # Errors
    ///
    /// What the layer's request fails with: EINVAL for a file that is
    /// not a memory file or ends before the pixels do.
    fn brought(
        holder: &Holder<Self>,
        card: u32,
        file: BorrowedFd<'_>,
        source: &Source,
    ) -> io::Result<u32>;

    /// Has `change` change the pixels of a picture windowd drew, where
    /// they lie: it is given the picture's bytes, four a pixel, as
    /// cells, and the bytes from one row to the next. `renderer` is the
    /// one that drew in `pixels`, and draws nothing meanwhile.
    ///
    /// # Errors
    ///
    /// What the renderer fails with, for pixels that are reached
    /// through it.
    fn change(
        pixels: &mut Self::Pixels,
        renderer: &mut PixmanRenderer,
        change: &mut dyn FnMut(&[Cell<u8>], usize),
    ) -> Result<(), PixmanError>;
}

/// The pixels of a picture windowd draws: the pages of a memory file,
/// as the renderer draws in them, and as bytes.
pub struct Mapped {
    /// What the renderer maps and draws through.
    drawn_in: Dmabuf,
    /// The same pages, mapped once more.
    bytes: SharedCells,
    /// The bytes from one row to the next.
    row_bytes: usize,
}

impl Mapped {
    /// The pixels in `file`, which the display layer gave `all_bytes`
    /// bytes for a picture of `size` in `format`, its rows `row_bytes`
    /// apart.
    fn of(
        file: MemoryFile,
        format: u32,
        (width, height): (u32, u32),
        (row_bytes, all_bytes): (u32, u64),
    ) -> io::Result<Mapped> {
        let too_large = |_| io::Error::from_raw_os_error(libc::ENOMEM);
        // The renderer maps the file's pages and draws in them, on this
        // thread and when it is told to; this mapping is for what is
        // changed of a frame it has drawn.
        let (bytes, file) = file.map_and_give(usize::try_from(all_bytes).map_err(too_large)?)?;
        let unknown = || io::Error::new(io::ErrorKind::Unsupported, "a format pixman has not");
        let fourcc = Fourcc::try_from(format).map_err(|_| unknown())?;
        let size = (width as i32, height as i32);
        let mut pixels = Dmabuf::builder(size, fourcc, Modifier::Linear, DmabufFlags::empty());
        pixels.add_plane(file, 0, 0, row_bytes);
        let drawn_in = pixels.build().ok_or_else(|| io::Error::other("a picture with no plane"))?;
        Ok(Mapped { drawn_in, bytes, row_bytes: row_bytes as usize })
    }
}

impl core::fmt::Debug for Mapped {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Mapped { drawn_in, bytes, row_bytes } = self;
        let mut shown = f.debug_struct("Mapped");
        shown.field("drawn_in", drawn_in).field("bytes", &bytes.len());
        shown.field("row_bytes", row_bytes).finish()
    }
}

impl Bind<Mapped> for PixmanRenderer {
    fn bind<'a>(&mut self, target: &'a mut Mapped) -> Result<PixmanTarget<'a>, PixmanError> {
        self.bind(&mut target.drawn_in)
    }
}

/// The description of _/devices/display/control_ that consoled lent.
#[derive(Debug)]
pub struct Card(File);

impl Card {
    /// The holder `lent` is, whose events are read without waiting.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(lent: OwnedFd) -> io::Result<Card> {
        sysapi::fd::set_nonblocking(&lent, true)?;
        Ok(Card(File::from(lent)))
    }

    /// Reads the events that wait into `into`. Returns their bytes,
    /// which is 0 when none waits.
    ///
    /// # Errors
    ///
    /// What read(2) fails with but EAGAIN.
    pub fn events(&self, into: &mut [u8]) -> io::Result<usize> {
        match (&self.0).read(into) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(0),
            read => read,
        }
    }
}

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl Control for Card {
    fn control(&self, request: u32, argument: u64, buffer: &mut [u8]) -> io::Result<u64> {
        kernel::control(&self.0, request, argument, buffer).map_err(kernel::io_error)
    }
}

impl Link for Card {
    type Pixels = Mapped;

    fn pixels(
        holder: &Holder<Card>,
        card: u32,
        format: u32,
        (width, height): (u32, u32),
    ) -> io::Result<(u32, Mapped)> {
        let file = MemoryFile::new()?;
        let slot = file.slot();
        let asked = Buffer { file: slot, card, format, width, height, ..Buffer::default() };
        let (row_bytes, all_bytes) = holder.make_buffer(&asked)?;
        let described =
            Picture { file: slot, card, format, width, height, row_bytes, ..Picture::default() };
        let picture = holder.make_picture(&described)?;
        let pixels = Mapped::of(file, format, (width, height), (row_bytes, all_bytes))?;
        Ok((picture, pixels))
    }

    fn brought(
        holder: &Holder<Card>,
        card: u32,
        file: BorrowedFd<'_>,
        source: &Source,
    ) -> io::Result<u32> {
        let (width, height) = source.size;
        holder.make_picture(&Picture {
            file: kernel::slot_of(&file),
            card,
            format: FORMAT_XRGB8888,
            width,
            height,
            row_bytes: source.row_bytes,
            offset: source.offset,
            ..Picture::default()
        })
    }

    fn change(
        pixels: &mut Mapped,
        _renderer: &mut PixmanRenderer,
        change: &mut dyn FnMut(&[Cell<u8>], usize),
    ) -> Result<(), PixmanError> {
        // The renderer draws in the pages themselves, and has drawn by
        // the time it returns.
        change(pixels.bytes.cells(), pixels.row_bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_of_a_picture_the_renderer_draws_in_is_lent_for_a_change() {
        // As the display layer sizes a picture's file: 8 by 4 pixels,
        // with a pixel's bytes more after each row. On the build machine
        // the renderer draws in no file, so nothing is drawn here: the
        // boot tests see a filtered frame.
        let row_bytes = 36;
        let mut file = MemoryFile::new().unwrap();
        file.set_len(u64::from(row_bytes) * 4).unwrap();
        let rows = (row_bytes, u64::from(row_bytes) * 4);
        let mut pixels = Mapped::of(file, FORMAT_XRGB8888, (8, 4), rows).unwrap();
        let mut renderer = PixmanRenderer::new().unwrap();
        let seen = Cell::new(None);
        let change = &mut |bytes: &[Cell<u8>], row_bytes: usize| {
            seen.set(Some((bytes.len(), row_bytes, bytes[40].replace(9))));
        };
        Card::change(&mut pixels, &mut renderer, change).unwrap();
        assert_eq!(seen.get(), Some((36 * 4, 36, 0)));
        // What a change left is there for the next.
        Card::change(&mut pixels, &mut renderer, change).unwrap();
        assert_eq!(seen.get(), Some((36 * 4, 36, 9)));
        // A file with fewer bytes than the picture has is refused.
        let short = MemoryFile::new().unwrap();
        assert!(Mapped::of(short, FORMAT_XRGB8888, (8, 4), rows).is_err());
    }
}
