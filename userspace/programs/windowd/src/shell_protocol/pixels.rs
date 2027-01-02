// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pixels of a picture that desktopd, or an app that adds a launcher,
//! hands over in a memory file.
//!
//! The file is sealed against every change and as long as the picture, or
//! the program is ended for it. It is never mapped: the pixels are read into a
//! buffer of windowd's own, once it is known that the picture is wanted and
//! how large it may be.

use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;

use sysapi::memory::is_sealed;
use window_protocols::shell::manager;

use super::Fault;

/// How many bytes a pixel has.
const PIXEL: usize = 4;

/// Why the pixels of a file are not taken.
const BAD: Fault =
    Fault(manager::BAD_PICTURE, c"the picture is not in a sealed file that is long enough for it");

/// A picture in a file that has all of it and stays as it is.
#[derive(Debug)]
pub struct InFile {
    file: File,
    /// The bytes of a row's pixels, those from a row to the next, and how
    /// many rows there are.
    row: usize,
    stride: usize,
    height: usize,
}

impl InFile {
    /// The picture in `file` that is `width` wide and `height` high, with
    /// `stride` bytes from a row to the next.
    ///
    /// # Errors
    ///
    /// When the file is not sealed or does not hold it.
    pub fn new(file: OwnedFd, (width, height): (u32, u32), stride: u32) -> Result<InFile, Fault> {
        let [width, height, stride] = [width, height, stride].map(|length| length as usize);
        let row = width.checked_mul(PIXEL).filter(|row| *row <= stride).ok_or(BAD)?;
        let all = stride.checked_mul(height).ok_or(BAD)?;
        if !is_sealed(file.as_fd()) {
            return Err(BAD);
        }
        let file = File::from(file);
        let long = file.metadata().map_err(|_| BAD)?.len();
        if u64::try_from(all).map_or(true, |all| long < all) {
            return Err(BAD);
        }
        Ok(InFile { file, row, stride, height })
    }

    /// Its rows with nothing between them. What asks knows that they are no
    /// more than windowd has room for.
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    pub fn read(&self) -> Result<Vec<u8>, Fault> {
        // No more than the file is long.
        let mut pixels = vec![0; self.row * self.height];
        if self.row == self.stride {
            self.file.read_exact_at(&mut pixels, 0).map_err(|_| BAD)?;
            return Ok(pixels);
        }
        for (at, into) in pixels.chunks_exact_mut(self.row).enumerate() {
            self.file.read_exact_at(into, (at * self.stride) as u64).map_err(|_| BAD)?;
        }
        Ok(pixels)
    }
}
