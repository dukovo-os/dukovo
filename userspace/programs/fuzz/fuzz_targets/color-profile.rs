// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ICC profiles of DukUI's pictures: the bytes of a profile, read by
//! moxcms and turned into the matrix and curves that convert a small
//! picture to sRGB. A profile either converts or leaves the picture sRGB;
//! it never panics, and the same profile on two pictures gives the same
//! answer.

#![forbid(unsafe_code)]
#![no_main]

use dukui_render::image::{Alpha, Image, Profile};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let profile = Profile::Icc(data.into());
    let pixels: Vec<u8> = (0..64u8).flat_map(|i| [i * 4, 255 - i * 4, i, 255 - i]).collect();
    for alpha in [Alpha::Straight, Alpha::Premultiplied] {
        let image = Image::new(8, 8, pixels.clone(), alpha).unwrap().with_profile(profile.clone());
        let used = image.profile_used();
        assert!(used == profile || used == Profile::Srgb);
        let again = Image::new(8, 8, pixels.clone(), alpha).unwrap().with_profile(profile.clone());
        assert_eq!(again.profile_used(), used);
    }
});
