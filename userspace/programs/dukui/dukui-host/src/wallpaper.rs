// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What lies behind the windows: Twilight in the dark theme, Daybreak in
//! the light one, and black in high contrast, as on a desktop whose
//! wallpaper nobody chose (desktopd(8)).

use dukui_platform::Scheme;
use dukui_render::image::{Image, probe};

/// Dukovo's own wallpapers.
const TWILIGHT: &[u8] = include_bytes!("../../../../wallpapers/twilight.svg");
const DAYBREAK: &[u8] = include_bytes!("../../../../wallpapers/daybreak.svg");

/// Black, which covers all.
const BLACK: u32 = 0xff00_0000;

/// The wallpaper of `scheme` on a screen of `width` by `height` pixels: it
/// fills the screen, and is cut at two sides where its shape is another.
pub(crate) fn pixels(scheme: Scheme, width: usize, height: usize) -> Vec<u32> {
    let mut screen = vec![BLACK; width * height];
    let bytes = match scheme {
        Scheme::Dark => TWILIGHT,
        Scheme::Light => DAYBREAK,
        Scheme::HighContrast => return screen,
    };
    let Some(image) = covering(bytes, width, height) else { return screen };
    let (across, down) = (usize::from(image.width()), usize::from(image.height()));
    let (left, top) = (across.saturating_sub(width) / 2, down.saturating_sub(height) / 2);
    let source = image.drawn_pixels().as_chunks::<4>().0;
    let rows = source.chunks_exact(across).skip(top);
    for (to, from) in screen.chunks_exact_mut(width).zip(rows) {
        for (to, [red, green, blue, _]) in to.iter_mut().zip(&from[left..]) {
            // The pictures cover all.
            *to = BLACK | u32::from(*red) << 16 | u32::from(*green) << 8 | u32::from(*blue);
        }
    }
    screen
}

/// The picture in `bytes` at the least size that covers the screen. None
/// for one past the size pictures may have, which no screen is.
fn covering(bytes: &[u8], width: usize, height: usize) -> Option<Image> {
    let header = probe(bytes).ok()?;
    let own = (usize::from(header.width()), usize::from(header.height()));
    let wide = width.max((own.0 * height).div_ceil(own.1));
    let high = height.max((own.1 * width).div_ceil(own.0));
    let side = |length: usize| u16::try_from(length).ok();
    Image::decode_within(bytes, side(wide)?, side(high)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_theme_has_its_wallpaper_over_all_of_the_screen() {
        for (width, height) in [(160, 90), (90, 160), (100, 100)] {
            let dark = pixels(Scheme::Dark, width, height);
            let light = pixels(Scheme::Light, width, height);
            assert_eq!((dark.len(), light.len()), (width * height, width * height));
            assert!(dark.iter().chain(&light).all(|pixel| pixel >> 24 == 0xff));
            let brightness = |pixels: &[u32]| -> u64 {
                pixels.iter().map(|pixel| u64::from(pixel >> 8 & 0xff)).sum()
            };
            assert!(brightness(&light) > 2 * brightness(&dark), "{width} by {height}");
            // No edge is left as it was before the picture lay over it.
            let last = height - 1;
            for at in [0, width - 1, last * width, last * width + width - 1] {
                assert_ne!((dark[at], light[at]), (BLACK, BLACK), "{width} by {height}: {at}");
            }
        }
    }

    #[test]
    fn high_contrast_has_a_black_desktop() {
        assert_eq!(pixels(Scheme::HighContrast, 3, 2), [BLACK; 6]);
    }
}
