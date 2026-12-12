// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture's color profile to standard sRGB, by matrix and curves.
//!
//! moxcms reads the ICC profile; this module does the arithmetic. moxcms's
//! own transforms fuse a multiply and an add where the processor has a
//! fused instruction (`mlaf` in its `mlaf.rs`, `f_fmla` in pxfm's
//! `common.rs`), which changes the last bit of a float by processor, and its
//! look-up-table paths are compiled out here. So the conversion is written
//! in plain `f32` operations in a fixed order and takes every power from
//! `libm`, and its bytes are the same everywhere (ADR 1029, section 36.3 of
//! the DukUI design).
//!
//! A profile that is a matrix and three curves converts; one that carries a
//! look-up table, is not RGB over XYZ, or is unreadable does not, and the
//! picture is taken as sRGB.

use std::boxed::Box;
use std::vec;

use moxcms::{ColorProfile, DataColorSpace, ToneReprCurve};

/// Entries of the encode table, not counting the closing one.
const ENCODE_STEPS: usize = 4096;

/// The sRGB primaries, adapted to the PCS white (D50) as ICC profiles state
/// colorants: one row for each of X, Y and Z, one column for each of R, G
/// and B.
const BT709: [[f64; 3]; 3] = [
    [0.436_041_3, 0.385_112_9, 0.143_045_8],
    [0.222_484_5, 0.716_905_1, 0.060_610_4],
    [0.013_920_2, 0.097_067_2, 0.713_912_6],
];

/// BT.470 system B and G primaries (H.273 code point 5), adapted to D50.
const BT470BG: [[f64; 3]; 3] = [
    [0.455_245_9, 0.367_595_2, 0.141_358_8],
    [0.232_283_5, 0.707_820_9, 0.059_895_6],
    [0.014_533_3, 0.104_873_6, 0.705_493_1],
];

/// SMPTE 170M and 240M primaries (code points 6 and 7), adapted to D50.
const SMPTE170M: [[f64; 3]; 3] = [
    [0.416_291_4, 0.393_195_4, 0.154_713_2],
    [0.221_676_3, 0.703_281_5, 0.075_042_2],
    [0.013_646_0, 0.091_325_8, 0.719_928_2],
];

/// BT.2020 primaries (code point 9), adapted to D50.
const BT2020: [[f64; 3]; 3] = [
    [0.673_480_2, 0.165_671_2, 0.125_048_6],
    [0.279_042_6, 0.675_344_5, 0.045_612_9],
    [-0.001_933_5, 0.029_982_8, 0.796_850_6],
];

/// Display P3 primaries with the D65 white (code point 12), adapted to D50.
const DISPLAY_P3: [[f64; 3]; 3] = [
    [0.515_118_7, 0.291_977_8, 0.157_103_5],
    [0.241_189_2, 0.692_244_1, 0.066_566_8],
    [-0.001_050_5, 0.041_879_1, 0.784_071_3],
];

/// How a picture reaches standard sRGB.
pub(super) enum Route {
    /// The bytes already are sRGB.
    Standard,
    /// The bytes go through a matrix and curves.
    Convert(Box<Conversion>),
}

/// A picture's color encoding to 8-bit sRGB: each channel through its curve
/// to linear light, the matrix from the profile's primaries to sRGB's, and
/// sRGB's curve back.
pub(super) struct Conversion {
    linear: [[f32; 256]; 3],
    matrix: [[f32; 3]; 3],
    encode: Box<[f32]>,
}

impl Conversion {
    /// The conversion from curves `curves` (`f32` to `f32`, one for each
    /// channel) and colorants `source` (XYZ under D50, one column for each
    /// channel). `None` where the colorants have no inverse or are not
    /// numbers.
    fn new(source: &[[f64; 3]; 3], curves: [&dyn Fn(f32) -> f32; 3]) -> Option<Box<Self>> {
        let inverse = invert(&BT709)?;
        let mut matrix = [[0.0f32; 3]; 3];
        for (row, inverse_row) in matrix.iter_mut().zip(&inverse) {
            for (column, entry) in row.iter_mut().enumerate() {
                let sum = inverse_row[0] * source[0][column]
                    + inverse_row[1] * source[1][column]
                    + inverse_row[2] * source[2][column];
                if !sum.is_finite() {
                    return None;
                }
                #[expect(clippy::cast_possible_truncation, reason = "the pipeline takes f32")]
                let sum = sum as f32;
                *entry = sum;
            }
        }
        let mut linear = [[0.0f32; 256]; 3];
        for (table, curve) in linear.iter_mut().zip(curves) {
            for (value, entry) in table.iter_mut().enumerate() {
                #[expect(clippy::cast_precision_loss, reason = "a byte is exact in f32")]
                let encoded = value as f32 / 255.0;
                *entry = unit(curve(encoded));
            }
        }
        let mut encode = vec![0.0f32; ENCODE_STEPS + 1].into_boxed_slice();
        for (step, entry) in encode.iter_mut().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "a step below 2^24 is exact in f32")]
            let light = step as f32 / ENCODE_STEPS as f32;
            *entry = srgb_encode(light);
        }
        Some(Box::new(Self { linear, matrix, encode }))
    }

    /// The sRGB bytes of the straight-alpha color `rgb`, rounded by the
    /// ordered-dither `threshold` (0 to 63) of the pixel's place.
    pub(super) fn apply(&self, rgb: [u8; 3], threshold: u8) -> [u8; 3] {
        let [r, g, b] = [0, 1, 2].map(|channel| self.linear[channel][usize::from(rgb[channel])]);
        let offset = (f32::from(threshold) * 2.0 + 1.0) / 128.0;
        self.matrix.map(|row| {
            let light = row[0] * r + row[1] * g + row[2] * b;
            let encoded = self.encode(unit(light));
            // The value is in 0 to 255.99, so the cast cannot truncate.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "see above"
            )]
            let byte = (encoded * 255.0 + offset).floor() as u8;
            byte
        })
    }

    /// sRGB's curve at `light` (0 to 1), by linear interpolation in a table.
    fn encode(&self, light: f32) -> f32 {
        let position = light * ENCODE_STEPS as f32;
        // The position is in 0 to 4096, so the cast neither truncates nor wraps.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
        let step = (position as usize).min(ENCODE_STEPS - 1);
        #[expect(clippy::cast_precision_loss, reason = "a step below 2^24 is exact in f32")]
        let fraction = position - step as f32;
        let (low, high) = (self.encode[step], self.encode[step + 1]);
        low + (high - low) * fraction
    }
}

/// How the bytes of an ICC profile convert, or `None` where they cannot.
pub(super) fn from_icc(bytes: &[u8]) -> Option<Route> {
    let profile = ColorProfile::new_from_slice(bytes).ok()?;
    if profile.color_space != DataColorSpace::Rgb
        || profile.pcs != DataColorSpace::Xyz
        || profile.lut_a_to_b_perceptual.is_some()
        || profile.lut_a_to_b_colorimetric.is_some()
        || profile.lut_a_to_b_saturation.is_some()
    {
        return None;
    }
    let (red, green, blue) =
        (profile.red_trc.as_ref()?, profile.green_trc.as_ref()?, profile.blue_trc.as_ref()?);
    let colorants = [profile.red_colorant, profile.green_colorant, profile.blue_colorant];
    let source =
        [0, 1, 2].map(|row| colorants.map(|colorant| [colorant.x, colorant.y, colorant.z][row]));
    let (red, green, blue) = (|x| curve(red, x), |x| curve(green, x), |x| curve(blue, x));
    Conversion::new(&source, [&red, &green, &blue]).map(Route::Convert)
}

/// How pixels coded by the H.273 `primaries` and `transfer` convert, or
/// `None` for a code point that is not standard dynamic range RGB.
pub(super) fn from_cicp(primaries: u8, transfer: u8) -> Option<Route> {
    if primaries == 1 && transfer == 13 {
        return Some(Route::Standard);
    }
    let source = match primaries {
        1 => &BT709,
        5 => &BT470BG,
        6 | 7 => &SMPTE170M,
        9 => &BT2020,
        12 => &DISPLAY_P3,
        _ => return None,
    };
    let to_light: fn(f32) -> f32 = match transfer {
        1 | 6 | 14 | 15 => bt709_decode,
        4 => |x| libm::powf(x, 2.2),
        5 => |x| libm::powf(x, 2.8),
        8 => |x| x,
        13 => srgb_decode,
        _ => return None,
    };
    Conversion::new(source, [&to_light; 3]).map(Route::Convert)
}

/// `x` held from 0 to 1, where not a number is 0.
fn unit(x: f32) -> f32 {
    if x > 0.0 { x.min(1.0) } else { 0.0 }
}

/// The inverse of `matrix`, or `None` where it has none.
fn invert(matrix: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *matrix;
    let adjugate = [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ];
    let determinant = a * adjugate[0][0] + b * adjugate[1][0] + c * adjugate[2][0];
    if determinant.abs() <= f64::EPSILON {
        return None;
    }
    Some(adjugate.map(|row| row.map(|entry| entry / determinant)))
}

/// An ICC curve at `x` (0 to 1): a table, a gamma or a parametric function.
fn curve(curve: &ToneReprCurve, x: f32) -> f32 {
    match curve {
        ToneReprCurve::Lut(table) => table_curve(table, x),
        ToneReprCurve::Parametric(parameters) => parametric_curve(parameters, x),
    }
}

/// A `curv` tag: no entries is the identity, one is a gamma in u8Fixed8, and
/// more are samples spread evenly over 0 to 1 and joined by lines.
fn table_curve(table: &[u16], x: f32) -> f32 {
    match table {
        [] => x,
        [gamma] => libm::powf(x, f32::from(*gamma) / 256.0),
        _ => {
            #[expect(clippy::cast_precision_loss, reason = "a table has at most 2^24 entries")]
            let position = x * (table.len() - 1) as f32;
            // The position is not negative, so the cast does not wrap.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "see above"
            )]
            let index = (position as usize).min(table.len() - 2);
            #[expect(clippy::cast_precision_loss, reason = "an index below 2^24 is exact in f32")]
            let fraction = position - index as f32;
            let (low, high) = (f32::from(table[index]), f32::from(table[index + 1]));
            (low + (high - low) * fraction) / 65535.0
        }
    }
}

/// A `para` tag's five function types (ICC.1 table 68), all written as the
/// seven-parameter form `(a x + b)^g + e` from `d` on and `c x + f` below.
fn parametric_curve(parameters: &[f32], x: f32) -> f32 {
    let (g, a, b, c, d, e, f) = match *parameters {
        [g] => (g, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0),
        [g, a, b] => (g, a, b, 0.0, -b / a, 0.0, 0.0),
        [g, a, b, c] => (g, a, b, 0.0, -b / a, c, c),
        [g, a, b, c, d] => (g, a, b, c, d, 0.0, 0.0),
        [g, a, b, c, d, e, f] => (g, a, b, c, d, e, f),
        _ => return x,
    };
    if x >= d { libm::powf(a * x + b, g) + e } else { c * x + f }
}

/// BT.709's curve from signal to light (H.273 transfer 1, 6, 14 and 15).
fn bt709_decode(signal: f32) -> f32 {
    if signal < 0.081 { signal / 4.5 } else { libm::powf((signal + 0.099) / 1.099, 1.0 / 0.45) }
}

/// sRGB's curve from signal to light.
fn srgb_decode(signal: f32) -> f32 {
    if signal <= 0.040_45 { signal / 12.92 } else { libm::powf((signal + 0.055) / 1.055, 2.4) }
}

/// sRGB's curve from light to signal.
fn srgb_encode(light: f32) -> f32 {
    if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * libm::powf(light, 1.0 / 2.4) - 0.055 }
}
