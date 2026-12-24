// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How bright the picture behind the windows is, coarsely, so that a name
//! over a bright part of it gets a shade behind it.

use dukui::layout::Rect;

/// The parts the picture is taken in, across and down.
const ACROSS: usize = 64;
const DOWN: usize = 36;

/// How many pixels are passed over for each that is looked at, across and
/// down: a part has hundreds, of which the mean needs few.
const STEP: usize = 4;

/// The luminance above which white on it has less than 4.5 to 1.
const BRIGHT: f32 = 1.05 / 4.5 - 0.05;

/// The mean luminance of each part of a screen's picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Light(Vec<f32>);

impl Light {
    /// That of `pixels` of a picture `width` by `height`, four bytes each:
    /// blue, green, red and one that counts for nothing.
    #[must_use]
    pub fn of(pixels: &[u8], width: u32, height: u32) -> Light {
        let (width, height) = (width as usize, height as usize);
        let linear: Vec<f32> = (0..=u8::MAX).map(linear).collect();
        let mut sums = vec![(0.0_f32, 0_u32); ACROSS * DOWN];
        for y in (0..height).step_by(STEP) {
            for x in (0..width).step_by(STEP) {
                let at = (y * width + x) * 4;
                let Some(&[blue, green, red]) = pixels.get(at..at + 3) else { continue };
                let of = |channel: u8| linear[usize::from(channel)];
                let luminance = 0.2126 * of(red) + 0.7152 * of(green) + 0.0722 * of(blue);
                let part = &mut sums[y * DOWN / height * ACROSS + x * ACROSS / width];
                part.0 += luminance;
                part.1 += 1;
            }
        }
        Light(sums.into_iter().map(|(sum, many)| sum / many.max(1) as f32).collect())
    }

    /// Whether some part under `rect` is too bright for white letters,
    /// where `rect` is in shares of the screen's width and height.
    #[must_use]
    pub fn bright(&self, rect: Rect) -> bool {
        // A share is held within the screen before it counts parts.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let part = |share: f64, many: usize| ((share * many as f64) as usize).min(many - 1);
        let columns = part(rect.origin.x, ACROSS)..=part(rect.origin.x + rect.size.width, ACROSS);
        let rows = part(rect.origin.y, DOWN)..=part(rect.origin.y + rect.size.height, DOWN);
        rows.into_iter()
            .any(|row| columns.clone().any(|column| self.0[row * ACROSS + column] > BRIGHT))
    }
}

/// The linear light of an sRGB channel.
fn linear(channel: u8) -> f32 {
    let value = f32::from(channel) / 255.0;
    if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

#[cfg(test)]
mod tests {
    use dukui::layout::{Point, Size};

    use super::*;

    #[test]
    fn only_the_parts_where_white_reads_badly_are_bright() {
        let (width, height) = (256, 144);
        let mut pixels = Vec::new();
        for _ in 0..height {
            for x in 0..width {
                let gray = if x < width / 2 { 0x30 } else { 0xc0 };
                pixels.extend([gray, gray, gray, 0]);
            }
        }
        let light = Light::of(&pixels, width, height);
        let at = |x, y| Rect::new(Point::new(x, y), Size::new(0.1, 0.1));
        assert!(!light.bright(at(0.1, 0.1)));
        assert!(light.bright(at(0.8, 0.5)));
        assert!(light.bright(at(0.45, 0.5)), "a part of it lies on the bright half");
        assert!(!Light::of(&[], 0, 0).bright(at(0.5, 0.5)));
    }
}
