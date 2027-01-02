// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens as the question holds them (radix-display(2)): unlock-root
//! is the only holder there is this early, so its first change takes them
//! from the kernel's log, and closing its file gives them back for the boot
//! splash or consoled to take, as when no program had them.
//!
//! Each screen has two pictures, and the one not shown is drawn in, so that
//! nothing is seen half drawn, as sessiond(8) draws.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt as _;

use display::abi::{Buffer, DisplayEvent, EVENT_FRONT, EVENT_SCREEN, FORMAT_XRGB8888, Picture};
use display::outputs::{self, Found, Output};
use display::{Control, Holder, Unmade, wire};
use sysapi::kernel;
use sysapi::memory::{MemoryFile, SharedMapping};

const CONTROL: &str = "/devices/display/control";

/// The holder's file.
struct Lent(File);

impl Control for Lent {
    fn control(&self, request: u32, argument: u64, buffer: &mut [u8]) -> io::Result<u64> {
        kernel::control(&self.0, request, argument, buffer).map_err(kernel::io_error)
    }
}

/// A picture in a memory file.
struct Pic {
    number: u32,
    pixels: SharedMapping,
    row_bytes: usize,
    size: (u32, u32),
}

impl Pic {
    fn make(holder: &Holder<Lent>, card: u32, size: (u32, u32)) -> io::Result<Pic> {
        let (width, height) = size;
        let format = FORMAT_XRGB8888;
        let mut file = MemoryFile::new()?;
        let slot = file.slot();
        let asked = Buffer { file: slot, card, format, width, height, ..Buffer::default() };
        let (row_bytes, bytes) = holder.make_buffer(&asked)?;
        let pixels = file.map(usize::try_from(bytes).map_err(io::Error::other)?)?;
        let described =
            Picture { file: slot, card, format, width, height, row_bytes, ..Picture::default() };
        let number = holder.make_picture(&described)?;
        Ok(Pic { number, pixels, row_bytes: row_bytes as usize, size })
    }

    /// Copies `pixels`, `width * 4` bytes a row, into the picture.
    fn fill(&mut self, pixels: &[u8]) {
        let row = self.size.0 as usize * 4;
        let into = self.pixels.bytes_mut();
        for (y, from) in pixels.chunks_exact(row.max(4)).take(self.size.1 as usize).enumerate() {
            let at = y * self.row_bytes;
            if let Some(to) = into.get_mut(at..at + row) {
                to.copy_from_slice(from);
            }
        }
    }
}

struct Shown {
    output: Output,
    mode: u32,
    pics: [Pic; 2],
    /// Which of the two the last change named.
    showing: usize,
}

/// The screens.
pub struct Display {
    holder: Holder<Lent>,
    found: Found,
    screens: Vec<Shown>,
}

impl Display {
    /// The machine's screens.
    ///
    /// # Errors
    ///
    /// If there is no graphics card, or its file cannot be opened.
    pub fn open() -> io::Result<Display> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(CONTROL)?;
        let holder = Holder::new(Lent(file));
        let mut display = Display { holder, found: Found::default(), screens: Vec::new() };
        display.arrange()?;
        if !display.found.has_card() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "there is no graphics card"));
        }
        Ok(display)
    }

    /// The file to wait on for the layer's events.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.holder.file().0.as_fd()
    }

    /// The holder's slot, which input devices are tied to.
    pub fn slot(&self) -> u32 {
        kernel::slot_of(&self.holder.file().0)
    }

    /// Reads the layer's events, and whether one of them asks for the
    /// screens to be laid out and drawn anew.
    pub fn changed(&self) -> bool {
        let mut bytes = [0u8; 32 * size_of::<DisplayEvent>()];
        let mut changed = false;
        loop {
            match (&self.holder.file().0).read(&mut bytes) {
                Ok(read) if read > 0 => {
                    changed |= wire::events(&bytes[..read])
                        .any(|event| matches!(event.kind, EVENT_SCREEN | EVENT_FRONT));
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                _ => return changed,
            }
        }
    }

    /// Asks what screens there are and makes their pictures.
    ///
    /// # Errors
    ///
    /// What asking or making fails with.
    pub fn arrange(&mut self) -> io::Result<()> {
        self.found = Found::read(&self.holder)?;
        let mut screens = Vec::new();
        for output in outputs::outputs(&self.found) {
            let size = (output.mode.width, output.mode.height);
            let mode = self.holder.make_mode(&output.mode)?;
            let make = || Pic::make(&self.holder, output.card, size);
            screens.push(Shown { output, mode, pics: [make()?, make()?], showing: 0 });
        }
        for old in std::mem::replace(&mut self.screens, screens) {
            // One a screen still shows goes when it no longer does.
            let _ = self.holder.drop_object(old.mode);
            for pic in &old.pics {
                let _ = self.holder.drop_object(pic.number);
            }
        }
        Ok(())
    }

    /// Whether there is a screen to show anything on.
    pub fn any(&self) -> bool {
        !self.screens.is_empty()
    }

    /// Shows on each screen what `draw` gives for its number and size.
    ///
    /// # Errors
    ///
    /// The change's refusal.
    pub fn show(
        &mut self,
        mut draw: impl FnMut(usize, (u32, u32)) -> Vec<u8>,
    ) -> Result<(), Unmade> {
        for (at, screen) in self.screens.iter_mut().enumerate() {
            screen.showing = 1 - screen.showing;
            let size = screen.pics[screen.showing].size;
            screen.pics[screen.showing].fill(&draw(at, size));
        }
        let on: Vec<Output> = self.screens.iter().map(|screen| screen.output).collect();
        let made: Vec<(u32, u32)> =
            self.screens.iter().map(|s| (s.pics[s.showing].number, s.mode)).collect();
        self.holder.change(&mut outputs::change(&self.found, &on, &made))
    }
}
