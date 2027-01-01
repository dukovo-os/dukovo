// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The color math of CSS Color 4: transfer curves, the matrices between sRGB,
//! Display P3, XYZ (D65) and Oklab, and the gamut mapping that brings a color
//! inside a display's gamut by reducing Oklch chroma.
//!
//! Everything is plain IEEE arithmetic in `f64`, with `libm` for `pow`,
//! `cbrt`, `hypot`, `atan2`, `sin` and `cos`, so a color converts to the same
//! bits on every host (ADR 1029). The inverse matrices are computed at
//! compile time from the published forward ones, so the pairs agree exactly.

/// Three channels of a color in some space.
pub(super) type Vec3 = [f64; 3];
type Mat = [[f64; 3]; 3];

/// A space colors convert between.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Space {
    /// sRGB with its transfer curve.
    Srgb,
    /// Display P3 with sRGB's transfer curve.
    DisplayP3,
    /// sRGB primaries without a curve; channels above 1.0 are allowed.
    LinearSrgb,
    /// Oklab: lightness, then the green-red and blue-yellow axes.
    Oklab,
}

const SRGB_TO_XYZ: Mat = [
    [0.412_390_799_265_959_34, 0.357_584_339_383_878, 0.180_480_788_401_834_3],
    [0.212_639_005_871_510_27, 0.715_168_678_767_756, 0.072_192_315_360_733_71],
    [0.019_330_818_715_591_82, 0.119_194_779_794_625_98, 0.950_532_152_249_660_7],
];
const P3_TO_XYZ: Mat = [
    [0.486_570_948_648_216_2, 0.265_667_693_169_093_06, 0.198_217_285_234_362_5],
    [0.228_974_564_069_748_8, 0.691_738_521_836_506_4, 0.079_286_914_093_745],
    [0.0, 0.045_113_381_858_902_64, 1.043_944_368_900_976],
];
const XYZ_TO_LMS: Mat = [
    [0.819_022_437_996_703, 0.361_906_260_052_890_4, -0.128_873_781_520_987_9],
    [0.032_983_653_932_388_5, 0.929_286_861_586_343_4, 0.036_144_666_350_642_4],
    [0.048_177_189_359_630_8, 0.264_239_531_752_730_8, 0.633_547_828_469_430_9],
];
const LMS_TO_OKLAB: Mat = [
    [0.210_454_268_309_314, 0.793_617_774_702_305_4, -0.004_072_043_011_619_3],
    [1.977_998_532_431_168_4, -2.428_592_242_048_58, 0.450_593_709_617_411],
    [0.025_904_042_465_529_6, 0.782_771_712_457_529_6, -0.808_675_754_923_077_4],
];

const XYZ_TO_SRGB: Mat = invert(SRGB_TO_XYZ);
const XYZ_TO_P3: Mat = invert(P3_TO_XYZ);
const LMS_TO_XYZ: Mat = invert(XYZ_TO_LMS);
const OKLAB_TO_LMS: Mat = invert(LMS_TO_OKLAB);

/// The inverse by cofactors, which every matrix above has.
const fn invert(m: Mat) -> Mat {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = m[1][2] * m[2][0] - m[1][0] * m[2][2];
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    [
        [
            c00 / det,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) / det,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) / det,
        ],
        [
            c01 / det,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) / det,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) / det,
        ],
        [
            c02 / det,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) / det,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) / det,
        ],
    ]
}

fn apply(m: &Mat, v: Vec3) -> Vec3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// The sRGB curve's decode, mirrored below zero as CSS Color 4 extends it.
fn decode_channel(c: f64) -> f64 {
    let magnitude = c.abs();
    let linear = if magnitude <= 0.04045 {
        magnitude / 12.92
    } else {
        libm::pow((magnitude + 0.055) / 1.055, 2.4)
    };
    linear.copysign(c)
}

fn encode_channel(c: f64) -> f64 {
    let magnitude = c.abs();
    let encoded = if magnitude <= 0.003_130_8 {
        magnitude * 12.92
    } else {
        1.055 * libm::pow(magnitude, 1.0 / 2.4) - 0.055
    };
    encoded.copysign(c)
}

/// Brings `v` in `space` to XYZ (D65).
pub(super) fn to_xyz(space: Space, v: Vec3) -> Vec3 {
    match space {
        Space::Srgb => apply(&SRGB_TO_XYZ, v.map(decode_channel)),
        Space::DisplayP3 => apply(&P3_TO_XYZ, v.map(decode_channel)),
        Space::LinearSrgb => apply(&SRGB_TO_XYZ, v),
        Space::Oklab => {
            let lms = apply(&OKLAB_TO_LMS, v).map(|c| c * c * c);
            apply(&LMS_TO_XYZ, lms)
        }
    }
}

/// Brings an XYZ (D65) color to `space`.
pub(super) fn from_xyz(space: Space, xyz: Vec3) -> Vec3 {
    match space {
        Space::Srgb => apply(&XYZ_TO_SRGB, xyz).map(encode_channel),
        Space::DisplayP3 => apply(&XYZ_TO_P3, xyz).map(encode_channel),
        Space::LinearSrgb => apply(&XYZ_TO_SRGB, xyz),
        Space::Oklab => {
            let lms = apply(&XYZ_TO_LMS, xyz).map(libm::cbrt);
            apply(&LMS_TO_OKLAB, lms)
        }
    }
}

/// Converts `v` from one space to another.
pub(super) fn convert(from: Space, to: Space, v: Vec3) -> Vec3 {
    if from == to {
        return v;
    }
    from_xyz(to, to_xyz(from, v))
}

/// The slack CSS Color 4's `inGamut` allows for rounding.
const GAMUT_EPSILON: f64 = 0.000_075;

/// The relative luminance of a linear sRGB color: 1.0 is the display's white.
pub(super) fn luminance(linear_srgb: Vec3) -> f64 {
    let row = &SRGB_TO_XYZ[1];
    row[0] * linear_srgb[0] + row[1] * linear_srgb[1] + row[2] * linear_srgb[2]
}

/// Whether every channel of an encoded color lies in 0 to 1.
pub(super) fn in_gamut(v: Vec3) -> bool {
    v.iter().all(|c| *c >= -GAMUT_EPSILON && *c <= 1.0 + GAMUT_EPSILON)
}

fn clip(v: Vec3) -> Vec3 {
    v.map(|c| c.clamp(0.0, 1.0))
}

/// CSS Color 4's just noticeable difference in Oklab distance.
const JND: f64 = 0.02;
/// How close the bisection brings chroma and the clipped color's distance to
/// the JND. CSS Color 4 suggests 0.0001; a hundredth of that keeps the result
/// smooth enough in a dark channel, where the sRGB curve is steep, that a
/// gradient through mapped colors has no visible steps.
const CHROMA_EPSILON: f64 = 0.000_001;

fn distance(a: Vec3, b: Vec3) -> f64 {
    let (dl, da, db) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    libm::sqrt(dl * dl + da * da + db * db)
}

/// Brings an Oklab color into the gamut of `target` (`Srgb` or `DisplayP3`)
/// by reducing its Oklch chroma until the clipped color is within the just
/// noticeable difference of it, as CSS Color 4 specifies. Lightness and hue
/// stay; the result is encoded in `target`.
pub(super) fn map_into_gamut(lab: Vec3, target: Space) -> Vec3 {
    let [lightness, a, b] = lab;
    if lightness >= 1.0 {
        return [1.0; 3];
    }
    if lightness <= 0.0 {
        return [0.0; 3];
    }
    let encoded = |lab: Vec3| convert(Space::Oklab, target, lab);
    if in_gamut(encoded(lab)) {
        return clip(encoded(lab));
    }
    let chroma = libm::hypot(a, b);
    let hue = libm::atan2(b, a);
    let at_chroma = |c: f64| [lightness, c * libm::cos(hue), c * libm::sin(hue)];
    let mut clipped = clip(encoded(lab));
    if distance(convert(target, Space::Oklab, clipped), lab) < JND {
        return clipped;
    }
    let (mut low, mut high) = (0.0, chroma);
    let mut low_in_gamut = true;
    while high - low > CHROMA_EPSILON {
        let middle = (low + high) / 2.0;
        let candidate = at_chroma(middle);
        let candidate_encoded = encoded(candidate);
        if low_in_gamut && in_gamut(candidate_encoded) {
            low = middle;
            continue;
        }
        clipped = clip(candidate_encoded);
        let error = distance(convert(target, Space::Oklab, clipped), candidate);
        if error < JND {
            if JND - error < CHROMA_EPSILON {
                return clipped;
            }
            low_in_gamut = false;
            low = middle;
        } else {
            high = middle;
        }
    }
    clipped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3, tolerance: f64) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
    }

    #[test]
    fn white_is_lightness_one_without_chroma() {
        let lab = convert(Space::Srgb, Space::Oklab, [1.0; 3]);
        assert!(close(lab, [1.0, 0.0, 0.0], 1e-4), "{lab:?}");
    }

    #[test]
    fn srgb_primaries_match_the_published_oklab_values() {
        let red = convert(Space::Srgb, Space::Oklab, [1.0, 0.0, 0.0]);
        assert!(close(red, [0.62796, 0.22486, 0.12585], 1e-4), "{red:?}");
        let blue = convert(Space::Srgb, Space::Oklab, [0.0, 0.0, 1.0]);
        assert!(close(blue, [0.45201, -0.03246, -0.31153], 1e-4), "{blue:?}");
        let yellow = convert(Space::Srgb, Space::Oklab, [1.0, 1.0, 0.0]);
        assert!(close(yellow, [0.96798, -0.07137, 0.19857], 1e-4), "{yellow:?}");
    }

    #[test]
    fn display_p3_primaries_are_outside_srgb_as_css_publishes() {
        let red = convert(Space::DisplayP3, Space::Srgb, [1.0, 0.0, 0.0]);
        assert!(close(red, [1.0930, -0.2267, -0.1501], 1e-3), "{red:?}");
        let green = convert(Space::DisplayP3, Space::Srgb, [0.0, 1.0, 0.0]);
        assert!(close(green, [-0.5116, 1.0183, -0.3107], 1e-3), "{green:?}");
    }

    #[test]
    fn spaces_round_trip() {
        for space in [Space::Srgb, Space::DisplayP3, Space::LinearSrgb] {
            let v = [0.12, 0.56, 1.0];
            let back = convert(Space::Oklab, space, convert(space, Space::Oklab, v));
            assert!(close(back, v, 1e-9), "{space:?} {back:?}");
        }
    }

    #[test]
    fn gamut_mapping_keeps_lightness_and_hue_and_lands_inside() {
        let p3_red = convert(Space::DisplayP3, Space::Oklab, [1.0, 0.0, 0.0]);
        let mapped = map_into_gamut(p3_red, Space::Srgb);
        assert!(in_gamut(mapped), "{mapped:?}");
        let lab = convert(Space::Srgb, Space::Oklab, mapped);
        let hue = |l: Vec3| libm::atan2(l[2], l[1]);
        assert!((hue(lab) - hue(p3_red)).abs() < 1e-3, "{} {}", hue(lab), hue(p3_red));
        assert!((lab[0] - p3_red[0]).abs() < 0.02);
        let chroma = |l: Vec3| libm::hypot(l[1], l[2]);
        assert!(chroma(lab) < chroma(p3_red));
    }
}
