// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands for [`decoded_apart`] on a host that is neither Dukovo nor
//! Linux: it has no file-worker(8), and a preview there asks for none.

use super::Failure;
use crate::image::Image;

/// Nothing: the preview decodes the picture itself.
pub(in crate::image) fn decoded_apart(_: &[u8]) -> Result<Image, Failure> {
    Err(Failure::Unreadable)
}
