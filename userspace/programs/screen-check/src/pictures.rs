// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures a screen is filled with, each of them made for one kind
//! of fault a person sees and no program does:
//!
//! - red, green, blue, white and black show a dot that stays dark or
//!   lit, and color or brightness that is not even;
//! - the gray ramp shows steps that run together, and bands;
//! - the grid shows a picture that is cut off, stretched or not sharp:
//!   its outermost pixels are white, with a red line inside them, so a
//!   screen that shows red at an edge and no white there has lost that
//!   edge;
//! - the color bars show colors that are swapped or missing.
//!
//! A picture is worked out from the screen's size alone, so that a boot
//! test on the host makes the same one and compares.

/// How many bytes a pixel is: blue, green, red and one that is not
/// read, as `wl_shm`'s `xrgb8888` has them.
pub const PIXEL: usize = 4;

/// How many steps the gray ramp has.
pub const RAMP_STEPS: u32 = 32;

/// How many pixels apart the lines of the grid are.
pub const GRID_STEP: u32 = 32;

/// The colors of the bars, left to right, as red, green and blue.
pub const BARS: [[u8; 3]; 8] = [
    [255, 255, 255],
    [255, 255, 0],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [0, 0, 255],
    [0, 0, 0],
];

/// The gray of the grid's lines.
const GRID_LINE: u8 = 128;

/// A picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    /// All red.
    Red,
    /// All green.
    Green,
    /// All blue.
    Blue,
    /// All white.
    White,
    /// All black.
    Black,
    /// Gray from black at the left to white at the right, in steps.
    Ramp,
    /// Lines one pixel wide, and the screen's edge marked.
    Grid,
    /// Eight bars of color.
    Bars,
}

impl Picture {
    /// The pictures, in the order they are shown.
    pub const ALL: [Picture; 8] = [
        Picture::Red,
        Picture::Green,
        Picture::Blue,
        Picture::White,
        Picture::Black,
        Picture::Ramp,
        Picture::Grid,
        Picture::Bars,
    ];

    /// The picture's name.
    pub const fn name(self) -> &'static str {
        match self {
            Picture::Red => "Red",
            Picture::Green => "Green",
            Picture::Blue => "Blue",
            Picture::White => "White",
            Picture::Black => "Black",
            Picture::Ramp => "Gray ramp",
            Picture::Grid => "Grid",
            Picture::Bars => "Color bars",
        }
    }

    /// What the screen should show, for a person who is told the
    /// picture and does not see it, or who wants to know what to look
    /// for.
    pub const fn shows(self) -> &'static str {
        match self {
            Picture::Red => "The whole screen should be red.",
            Picture::Green => "The whole screen should be green.",
            Picture::Blue => "The whole screen should be blue.",
            Picture::White => "The whole screen should be white.",
            Picture::Black => "The whole screen should be black.",
            Picture::Ramp => {
                "32 steps of gray, from black at the left to white at the right, each of them \
                 apart from the next."
            }
            Picture::Grid => {
                "Thin gray lines on black, with a white line at every edge of the screen and a \
                 red line just inside it."
            }
            Picture::Bars => {
                "Eight bars, from the left: white, yellow, cyan, green, magenta, red, blue and \
                 black."
            }
        }
    }

    /// The color of the pixel at (`x`, `y`) of the picture on a screen
    /// of `size` pixels, as red, green and blue.
    pub fn color((width, height): (u32, u32), picture: Picture, (x, y): (u32, u32)) -> [u8; 3] {
        match picture {
            Picture::Red => [255, 0, 0],
            Picture::Green => [0, 255, 0],
            Picture::Blue => [0, 0, 255],
            Picture::White => [255; 3],
            Picture::Black => [0; 3],
            Picture::Ramp => [gray(part(x, width, RAMP_STEPS)); 3],
            Picture::Grid => {
                // How far the pixel is from the nearest edge.
                let in_from = x.min(y).min(width - 1 - x).min(height - 1 - y);
                match in_from {
                    0 => [255; 3],
                    1 => [255, 0, 0],
                    _ if x % GRID_STEP == 0 || y % GRID_STEP == 0 => [GRID_LINE; 3],
                    _ => [0; 3],
                }
            }
            Picture::Bars => BARS[part(x, width, BARS.len() as u32) as usize],
        }
    }

    /// The picture's pixels for a screen of `size` pixels, row after
    /// row.
    pub fn pixels(self, size: (u32, u32)) -> Vec<u8> {
        let (width, height) = size;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * PIXEL);
        for y in 0..height {
            for x in 0..width {
                let [red, green, blue] = Picture::color(size, self, (x, y));
                pixels.extend_from_slice(&[blue, green, red, 255]);
            }
        }
        pixels
    }
}

/// Which of `parts` equal parts of a row `width` pixels wide the column
/// `x` is in.
fn part(x: u32, width: u32, parts: u32) -> u32 {
    let part = u64::from(x) * u64::from(parts) / u64::from(width.max(1));
    (part as u32).min(parts - 1)
}

/// The gray of step `step` of the ramp: black for the first, white for
/// the last.
fn gray(step: u32) -> u8 {
    (step * 255 / (RAMP_STEPS - 1)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixel at (`x`, `y`) of `pixels`, `width` pixels wide, as
    /// red, green and blue.
    fn at(pixels: &[u8], width: u32, (x, y): (u32, u32)) -> [u8; 3] {
        let index = (y * width + x) as usize * PIXEL;
        [pixels[index + 2], pixels[index + 1], pixels[index]]
    }

    #[test]
    fn a_plain_picture_is_one_color_to_the_last_pixel() {
        let size = (37, 11);
        for (picture, color) in [
            (Picture::Red, [255, 0, 0]),
            (Picture::Green, [0, 255, 0]),
            (Picture::Blue, [0, 0, 255]),
            (Picture::White, [255, 255, 255]),
            (Picture::Black, [0, 0, 0]),
        ] {
            let pixels = picture.pixels(size);
            assert_eq!(pixels.len(), 37 * 11 * PIXEL);
            let whole = [color[2], color[1], color[0], 255];
            assert!(pixels.as_chunks::<PIXEL>().0.iter().all(|pixel| *pixel == whole));
        }
    }

    #[test]
    fn the_ramp_goes_from_black_to_white_in_32_steps_of_one_width() {
        let pixels = Picture::Ramp.pixels((640, 2));
        assert_eq!(at(&pixels, 640, (0, 0)), [0; 3]);
        assert_eq!(at(&pixels, 640, (639, 1)), [255; 3]);
        // Each step is 20 pixels, and lighter than the one before.
        let row: Vec<u8> = (0..640).map(|x| at(&pixels, 640, (x, 0))[0]).collect();
        let steps: Vec<&[u8]> = row.chunk_by(|a, b| a == b).collect();
        assert_eq!(steps.len(), 32);
        assert!(steps.iter().all(|step| step.len() == 20));
        assert!(steps.windows(2).all(|pair| pair[0][0] < pair[1][0]));
        // A screen whose width 32 does not divide has all of them too.
        let narrow = Picture::Ramp.pixels((1366, 1));
        let grays: Vec<u8> = (0..1366).map(|x| at(&narrow, 1366, (x, 0))[0]).collect();
        assert_eq!(grays.chunk_by(|a, b| a == b).count(), 32);
    }

    #[test]
    fn the_grid_marks_the_screen_s_edge_white_with_red_inside() {
        let (width, height) = (200, 100);
        let pixels = Picture::Grid.pixels((width, height));
        let at = |spot| at(&pixels, width, spot);
        for corner in [(0, 0), (199, 0), (0, 99), (199, 99)] {
            assert_eq!(at(corner), [255; 3]);
        }
        for edge in [(50, 0), (50, 99), (0, 50), (199, 50)] {
            assert_eq!(at(edge), [255; 3]);
        }
        for inside in [(50, 1), (50, 98), (1, 50), (198, 50), (1, 1), (198, 98)] {
            assert_eq!(at(inside), [255, 0, 0]);
        }
        // The lines are one pixel wide, every 32 pixels.
        assert_eq!(at((32, 10)), [128; 3]);
        assert_eq!(at((31, 10)), [0; 3]);
        assert_eq!(at((33, 10)), [0; 3]);
        assert_eq!(at((10, 64)), [128; 3]);
        assert_eq!(at((10, 63)), [0; 3]);
        assert_eq!(at((96, 64)), [128; 3]);
    }

    #[test]
    fn the_bars_are_eight_colors_of_one_width() {
        let pixels = Picture::Bars.pixels((800, 1));
        for (bar, color) in BARS.iter().enumerate() {
            let left = bar as u32 * 100;
            assert_eq!(at(&pixels, 800, (left, 0)), *color);
            assert_eq!(at(&pixels, 800, (left + 99, 0)), *color);
        }
    }

    #[test]
    fn a_screen_of_one_pixel_has_its_pictures() {
        for picture in Picture::ALL {
            assert_eq!(picture.pixels((1, 1)).len(), PIXEL);
        }
        assert!(Picture::Grid.pixels((0, 0)).is_empty());
    }
}
