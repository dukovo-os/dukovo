// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture from the web, decoded in a process without rights.

use std::fs::File;
use std::sync::OnceLock;

use file_work::inside::Nothing;
use sysapi::memory::MemoryFile;

use super::{Failure, SIDE};
use crate::image::{Alpha, Image, ImageError};
use crate::log;

/// The picture whose file `bytes` are, decoded by file-worker(8), which
/// can reach nothing but the way back.
pub(in crate::image) fn decoded_apart(bytes: &[u8]) -> Result<Image, Failure> {
    static WORKERS: OnceLock<file_inside::Workers> = OnceLock::new();
    let file = File::from(MemoryFile::sealed_with([bytes]).map_err(|_| Failure::Unreadable)?);
    let pixels = WORKERS
        .get_or_init(file_inside::Workers::new)
        .picture(&file, "picture", u32::from(SIDE))
        .map_err(undecoded)?;
    let side = |side: u32| u16::try_from(side).map_err(|_| Failure::Image(ImageError::TooLarge));
    let (width, height) = (side(pixels.picture.width)?, side(pixels.picture.height)?);
    Image::new(width, height, pixels.bytes, Alpha::Premultiplied).map_err(Failure::Image)
}

/// Why file-worker(8) gave no picture. That none could be started, or none
/// answered in time, is no fault of the file, and may pass.
pub(super) fn undecoded(why: Nothing) -> Failure {
    match why {
        Nothing::TooLarge => Failure::Image(ImageError::TooLarge),
        Nothing::Unknown => Failure::Image(ImageError::Unknown),
        Nothing::Busy | Nothing::Unread => {
            log::info(format_args!("a picture from the web waits for file-worker(8): {why:?}"));
            Failure::Unreadable
        }
        _ => Failure::Image(ImageError::Damaged),
    }
}
