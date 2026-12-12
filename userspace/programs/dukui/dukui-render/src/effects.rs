// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shadows and blur (temporary stand-in until the effects land).

use vello_common::color::{AlphaColor, Srgb};

pub(crate) fn blur_coverage(_coverage: &mut [u8], _width: u16, _height: u16, _sigma: f64) {}

pub(crate) fn paint_coverage(
    coverage: &[u8],
    color: AlphaColor<Srgb>,
    _origin: (i32, i32),
    out: &mut [u8],
) {
    let premul = color.premultiply().to_rgba8().to_u8_array();
    for (pixel, &c) in out.chunks_exact_mut(4).zip(coverage) {
        for (o, p) in pixel.iter_mut().zip(premul) {
            *o = ((u16::from(p) * u16::from(c) + 127) / 255) as u8;
        }
    }
}

pub(crate) fn blur_pixels(
    _pixels: &mut [u8],
    _width: u16,
    _height: u16,
    _sigma: f64,
    _origin: (i32, i32),
) {
}
