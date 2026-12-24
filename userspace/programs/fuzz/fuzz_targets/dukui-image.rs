// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's picture decoders: a file in any format DukUI reads, its header
//! probed, the picture decoded within a small box and its first frames
//! read, each converted from its profile as it is drawn. Each either
//! decodes or fails with its reason; none panics, a raster picture decodes
//! at the size its header gives, and a file past the limits is refused
//! before its pixels are made. `ob test fuzz` runs it under a cap on any
//! one allocation, so a decoder that sizes a buffer from what the file
//! claims beyond its checked header fails the run.

#![forbid(unsafe_code)]
#![no_main]

use dukui_render::image::{Format, Frames, Image, probe};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let header = probe(data);
    let still = Image::decode_within(data, 64, 64);
    if let Ok(image) = &still {
        // The profile reader and the conversion run on what the file gave.
        image.prepare();
    }
    if let (Ok(header), Ok(image)) = (&header, &still)
        // An SVG is drawn at any size, and an ICO holds several pictures,
        // of which the one for the box need not have the largest's shape.
        && !matches!(header.format(), Format::Svg | Format::Ico)
    {
        assert_eq!((image.width(), image.height()), header.size_within(64, 64));
    }
    if let Ok(frames) = Frames::new(data.into(), Some((32, 32))) {
        for frame in frames.take(8) {
            match frame {
                Ok(frame) => frame.image().prepare(),
                Err(_) => break,
            }
        }
    }
});
