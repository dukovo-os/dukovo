// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Colours as the eye weighs them, and the rule that turns a theme's
//! colours to the window colour a person chose (ADR 0872).
//!
//! A theme writes the colours of a frame as they were designed for one
//! window colour, its reference. For another window colour each of
//! them is turned: its hue goes round by the angle between the two
//! window colours, its strength grows or shrinks as theirs differ, and
//! its lightness takes a share of their difference. A highlight stays
//! a highlight and a shaded foot stays a foot, in the new colour. A
//! frame whose title would be hard to read is then made darker or
//! lighter, as little as it takes ([`Turn::readable`]).
//!
//! The space this is done in is OKLab, from Björn Ottosson's "A
//! perceptual color space for image processing" (2020), whose numbers
//! are free for any use: a lightness and two axes of colour in which
//! equal steps look equal, and in which a hue keeps its name as it
//! gets lighter or stronger.
//!
//! All of it is whole-number arithmetic with 30 bits after the point,
//! so that windowd and a test that draws the same frame on another
//! machine reach the same bytes.

use crate::canvas::Colour;

/// How many bits follow the point.
const POINT: u32 = 30;

/// One.
const ONE: i64 = 1 << POINT;

/// What a channel of a colour on a screen is in light, as 65535ths:
/// the sRGB curve at each of its 256 steps.
#[rustfmt::skip]
const LIGHT: [u16; 256] = [
    0, 20, 40, 60, 80, 99, 119, 139, 159, 179, 199, 219, 241,
    264, 288, 313, 340, 367, 396, 427, 458, 491, 526, 562, 599, 637,
    677, 718, 761, 805, 851, 898, 947, 997, 1048, 1101, 1156, 1212, 1270,
    1330, 1391, 1453, 1517, 1583, 1651, 1720, 1790, 1863, 1937, 2013, 2090, 2170,
    2250, 2333, 2418, 2504, 2592, 2681, 2773, 2866, 2961, 3058, 3157, 3258, 3360,
    3464, 3570, 3678, 3788, 3900, 4014, 4129, 4247, 4366, 4488, 4611, 4736, 4864,
    4993, 5124, 5257, 5392, 5530, 5669, 5810, 5953, 6099, 6246, 6395, 6547, 6700,
    6856, 7014, 7174, 7335, 7500, 7666, 7834, 8004, 8177, 8352, 8528, 8708, 8889,
    9072, 9258, 9445, 9635, 9828, 10022, 10219, 10417, 10619, 10822, 11028, 11235, 11446,
    11658, 11873, 12090, 12309, 12530, 12754, 12980, 13209, 13440, 13673, 13909, 14146, 14387,
    14629, 14874, 15122, 15371, 15623, 15878, 16135, 16394, 16656, 16920, 17187, 17456, 17727,
    18001, 18277, 18556, 18837, 19121, 19407, 19696, 19987, 20281, 20577, 20876, 21177, 21481,
    21787, 22096, 22407, 22721, 23038, 23357, 23678, 24002, 24329, 24658, 24990, 25325, 25662,
    26001, 26344, 26688, 27036, 27386, 27739, 28094, 28452, 28813, 29176, 29542, 29911, 30282,
    30656, 31033, 31412, 31794, 32179, 32567, 32957, 33350, 33745, 34143, 34544, 34948, 35355,
    35764, 36176, 36591, 37008, 37429, 37852, 38278, 38706, 39138, 39572, 40009, 40449, 40891,
    41337, 41785, 42236, 42690, 43147, 43606, 44069, 44534, 45002, 45473, 45947, 46423, 46903,
    47385, 47871, 48359, 48850, 49344, 49841, 50341, 50844, 51349, 51858, 52369, 52884, 53401,
    53921, 54445, 54971, 55500, 56032, 56567, 57105, 57646, 58190, 58737, 59287, 59840, 60396,
    60955, 61517, 62082, 62650, 63221, 63795, 64372, 64952, 65535,
];

/// The most a value of [`LIGHT`] is.
const LIGHT_MOST: i64 = 65535;

/// From red, green and blue as light to what the eye's three kinds of
/// cone take in.
const TO_CONES: [[i64; 3]; 3] = [
    [442_619_434, 575_882_676, 55_239_714],
    [227_529_649, 730_895_571, 115_316_604],
    [94_814_047, 302_493_299, 676_434_479],
];

/// From the cube roots of the cones' shares to lightness and the two
/// axes of colour.
const TO_LAB: [[i64; 3]; 3] = [
    [225_973_536, 852_140_608, -4_372_327],
    [2_123_859_712, -2_607_681_024, 483_821_312],
    [27_814_248, 840_494_784, -868_308_992],
];

/// Back from lightness and the axes to the cube roots.
const FROM_LAB: [[i64; 3]; 3] = [
    [1_073_741_824, 425_564_448, 231_717_520],
    [1_073_741_824, -113_345_632, -68_562_896],
    [1_073_741_824, -96_082_904, -1_386_722_048],
];

/// Back from the cones' shares to red, green and blue as light.
const FROM_CONES: [[i64; 3]; 3] = [
    [4_377_368_028, -3_551_628_277, 248_002_073],
    [-1_361_974_937, 2_802_205_672, -366_488_911],
    [-4_505_513, -755_289_986, 1_833_537_324],
];

/// How much red, green and blue light each add to how bright a colour
/// is.
const BRIGHT: [i64; 3] = [228_277_512, 767_940_153, 77_524_160];

/// How far outside what a screen can show a colour may be and still
/// count as inside: rounding alone puts a grey this far out.
const SLACK: i64 = ONE >> 12;

/// How many times the search for the strongest colour a screen can
/// show halves its range.
const HALVINGS: u32 = 16;

/// The step a frame is made darker or lighter by for its title: a
/// 256th of all lightness.
const STEP: i64 = ONE >> 8;

/// The most steps a frame is moved for its title.
const STEPS_MOST: u32 = 160;

/// The square of the cosine of the widest angle at which two hues
/// count as close: 50 degrees.
const CLOSE: i128 = 443_644_256;

/// The square of the least strength at which a colour has a hue to
/// speak of: 0.04.
const FAINT: i128 = 1_717_987 << POINT;

/// The product of two numbers.
fn times(one: i64, other: i64) -> i64 {
    ((i128::from(one) * i128::from(other)) >> POINT) as i64
}

/// A table of three rows applied to three numbers.
fn through(table: &[[i64; 3]; 3], of: [i64; 3]) -> [i64; 3] {
    let row = |row: &[i64; 3]| times(row[0], of[0]) + times(row[1], of[1]) + times(row[2], of[2]);
    [row(&table[0]), row(&table[1]), row(&table[2])]
}

/// The largest number whose cube is not over `of`; nothing for a
/// number under nothing.
fn cube_root(of: i64) -> i64 {
    let of = u128::from(of.max(0).unsigned_abs()) << (2 * POINT);
    let mut root: u128 = 0;
    for bit in (0..=POINT + 1).rev() {
        let with = root | (1 << bit);
        if with * with * with <= of {
            root = with;
        }
    }
    root as i64
}

/// The largest number whose square is not over `of`.
fn square_root(of: u128) -> u128 {
    let mut root: u128 = 0;
    for bit in (0..64).rev() {
        let with = root | (1 << bit);
        if with * with <= of {
            root = with;
        }
    }
    root
}

/// A channel of a colour on a screen as light.
fn light_of(channel: u8) -> i64 {
    i64::from(LIGHT[usize::from(channel)]) * ONE / LIGHT_MOST
}

/// The channel whose light is nearest `light`.
fn channel_of(light: i64) -> u8 {
    let light = (light.clamp(0, ONE) * LIGHT_MOST + ONE / 2) / ONE;
    let above = LIGHT.partition_point(|&step| i64::from(step) < light).min(255);
    let below = above.saturating_sub(1);
    let nearer = if i64::from(LIGHT[above]) - light < light - i64::from(LIGHT[below]) {
        above
    } else {
        below
    };
    nearer as u8
}

/// A colour's red, green and blue as light.
fn lights_of(colour: Colour) -> [i64; 3] {
    [light_of(colour.red), light_of(colour.green), light_of(colour.blue)]
}

/// How bright a colour is: 0 for black, one for white.
fn brightness(colour: Colour) -> i64 {
    let [red, green, blue] = lights_of(colour);
    times(BRIGHT[0], red) + times(BRIGHT[1], green) + times(BRIGHT[2], blue)
}

/// Whether `words` stand out from `ground` at least `least` 10ths to
/// one, by the measure the web's accessibility guidelines use: each
/// colour's brightness and a 20th, the larger over the smaller.
pub fn reads(words: Colour, ground: Colour, least: u8) -> bool {
    let (one, other) = (brightness(words) + ONE / 20, brightness(ground) + ONE / 20);
    one.max(other) * 10 >= one.min(other) * i64::from(least)
}

/// A colour as lightness and two axes of colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lab {
    /// How light: 0 for black, one for white.
    light: i64,
    /// From green, below 0, to red.
    a: i64,
    /// From blue, below 0, to yellow.
    b: i64,
}

impl Lab {
    /// A colour of a screen.
    fn of(colour: Colour) -> Lab {
        let roots = through(&TO_CONES, lights_of(colour)).map(cube_root);
        let [light, a, b] = through(&TO_LAB, roots);
        Lab { light, a, b }
    }

    /// Its red, green and blue as light, which a screen can show only
    /// when each is between nothing and one.
    fn lights(self) -> [i64; 3] {
        let cubed = |root: i64| times(times(root, root), root);
        through(&FROM_CONES, through(&FROM_LAB, [self.light, self.a, self.b]).map(cubed))
    }

    /// Whether a screen can show it.
    fn fits(self) -> bool {
        self.lights().iter().all(|light| (-SLACK..=ONE + SLACK).contains(light))
    }

    /// The colour with `share` of its strength, of one.
    fn faded(self, share: i64) -> Lab {
        Lab { light: self.light, a: times(self.a, share), b: times(self.b, share) }
    }

    /// The square of how strong its colour is.
    fn strength(self) -> i128 {
        i128::from(self.a) * i128::from(self.a) + i128::from(self.b) * i128::from(self.b)
    }

    /// The colour of a screen nearest it: itself if a screen can show
    /// it, and else the strongest of its hue and lightness a screen
    /// can.
    fn colour(self, cover: u8) -> Colour {
        let mut shown = self;
        if !shown.fits() {
            // A grey always fits, so the answer lies between none of
            // the colour's strength and all of it.
            let (mut fits, mut over) = (0, ONE);
            for _ in 0..HALVINGS {
                let share = (fits + over) / 2;
                if self.faded(share).fits() {
                    fits = share;
                } else {
                    over = share;
                }
            }
            shown = self.faded(fits);
        }
        let [red, green, blue] = shown.lights().map(channel_of);
        Colour { red, green, blue, cover }
    }
}

/// Whether two colours are of hues a person could take for one
/// another: both have a hue to speak of, and the two lie within 50
/// degrees on the wheel.
pub fn close_in_hue(one: Colour, other: Colour) -> bool {
    let (one, other) = (Lab::of(one), Lab::of(other));
    if one.strength() < FAINT || other.strength() < FAINT {
        return false;
    }
    let along = i128::from(one.a) * i128::from(other.a) + i128::from(one.b) * i128::from(other.b);
    along > 0 && along * along >= ((one.strength() * other.strength()) >> POINT) * CLOSE
}

/// What a theme's colours were designed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Designed {
    /// The window colour.
    pub colour: Colour,
    /// The intensity, of 100.
    pub intensity: u8,
    /// How much of the difference in lightness between a window colour
    /// and that one a turned colour takes, in 100ths.
    pub lightness: u8,
}

/// The turn from the colours a theme was designed in to those of one
/// window colour at one intensity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// Whether nothing changes: the window colour and the intensity
    /// are the ones the theme was designed for, and nothing was moved
    /// for a title.
    same: bool,
    /// The window colour.
    to: Lab,
    /// The colour the theme was designed for.
    from: Lab,
    /// How strong colours are to be, against the designed strength.
    strength: i64,
    /// The lightness every colour gains.
    lift: i64,
}

impl Turn {
    /// The turn to window colour `colour` at `intensity` of 100.
    pub fn new(designed: Designed, colour: Colour, intensity: u8) -> Turn {
        let (to, from) = (Lab::of(colour), Lab::of(designed.colour));
        // The intensity against the designed one, to the power of
        // three quarters, so that the upper end does not glare: the
        // root of the root of its cube.
        let ratio = u128::from(intensity) * u128::from(ONE.unsigned_abs())
            / u128::from(designed.intensity.max(1));
        let strength = square_root(square_root(ratio * ratio * ratio) << (POINT / 2));
        Turn {
            same: colour == designed.colour && intensity == designed.intensity,
            to,
            from,
            strength: strength as i64,
            lift: (to.light - from.light) * i64::from(designed.lightness) / 100,
        }
    }

    /// What a colour of the theme is in the window colour. Its cover
    /// stays.
    pub fn of(&self, colour: Colour) -> Colour {
        if self.same {
            return colour;
        }
        let entry = Lab::of(colour);
        let around = self.from.strength();
        // A theme designed for a grey has no hue to turn from.
        let (a, b) = if around == 0 {
            (entry.a, entry.b)
        } else {
            // As numbers with two parts: the colour times the window
            // colour, over the designed one.
            let (ea, eb) = (i128::from(entry.a), i128::from(entry.b));
            let (ta, tb) = (i128::from(self.to.a), i128::from(self.to.b));
            let (fa, fb) = (i128::from(self.from.a), i128::from(self.from.b));
            let (xa, xb) = (ea * ta - eb * tb, ea * tb + eb * ta);
            (((xa * fa + xb * fb) / around) as i64, ((xb * fa - xa * fb) / around) as i64)
        };
        let turned = Lab {
            light: (entry.light + self.lift).clamp(0, ONE),
            a: times(a, self.strength),
            b: times(b, self.strength),
        };
        turned.colour(colour.cover)
    }

    /// The turn with every colour `steps` 256ths of all lightness
    /// lighter, or darker below 0.
    #[must_use]
    pub fn lifted(self, steps: i32) -> Turn {
        Turn { same: self.same && steps == 0, lift: self.lift + STEP * i64::from(steps), ..self }
    }

    /// The turn nearest this one in which `words`, which are not
    /// turned, stand out at least `least` 10ths to one from the turned
    /// colour of `under`: every colour darker under light words and
    /// lighter under dark ones, by the fewest steps.
    #[must_use]
    pub fn readable(self, words: Colour, under: Colour, least: u8) -> Turn {
        let step = if brightness(words) > brightness(self.of(under)) { -1 } else { 1 };
        let mut turn = self;
        for _ in 0..STEPS_MOST {
            if reads(words, turn.of(under), least) {
                break;
            }
            turn = turn.lifted(step);
        }
        turn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Twilight, which the built-in theme is designed for.
    const TWILIGHT: Colour = Colour::rgb(0x1d_4e94);

    /// The theme's design in its dark scheme.
    const DARK: Designed = Designed { colour: TWILIGHT, intensity: 42, lightness: 40 };

    /// And in its light scheme.
    const LIGHT_SCHEME: Designed = Designed { colour: TWILIGHT, intensity: 42, lightness: 20 };

    /// A colour of the theme, a window colour, an intensity, the share
    /// of lightness, steps of lift, and what the rule gives when it is
    /// worked with fractions.
    type Case = (u32, u32, u8, u8, i32, u32);

    /// Cases from the design's own working (plan/1.1/step7-design.md):
    /// the fill, lines and buttons of the dark and the light frame in
    /// several window colours.
    const CASES: [Case; 30] = [
        (0x1b_3558, 0x3a_3f46, 42, 40, 0, 0x2c_2e32),
        (0x5f_86b3, 0x3a_3f46, 42, 40, 0, 0x77_7c80),
        (0x3e_5c7e, 0xb4_547a, 42, 40, 0, 0x89_5a6f),
        (0xa9_bdd4, 0xb4_547a, 42, 40, 0, 0xe3_c3d0),
        (0xc9_d6e6, 0xb4_547a, 42, 40, 0, 0xf7_e1e9),
        (0x3e_5c7e, 0x1f_8a8a, 42, 40, 0, 0x49_7370),
        (0x1b_3558, 0x1f_8a8a, 42, 40, 0, 0x1e_4c4b),
        (0x5f_86b3, 0x44_596b, 42, 40, 0, 0x78_8894),
        (0xa9_bdd4, 0x44_596b, 42, 40, 0, 0xb7_bfc5),
        (0x3e_5c7e, 0x1d_4e94, 15, 40, 0, 0x4e_5b6b),
        (0x12_2640, 0x1d_4e94, 15, 40, 0, 0x1d_2632),
        (0x3e_5c7e, 0x1d_4e94, 85, 40, 0, 0x23_5b96),
        (0x12_2640, 0x1d_4e94, 85, 40, 0, 0x00_2451),
        (0x6c_87a6, 0x1d_4e94, 85, 40, 0, 0x58_88bd),
        (0x3e_5c7e, 0xc8_873a, 85, 40, 0, 0xa2_662a),
        (0x12_2640, 0xc8_873a, 85, 40, 0, 0x5b_3300),
        (0x3e_5c7e, 0x7a_3fd0, 42, 40, 0, 0x65_579d),
        (0x6c_87a6, 0x7a_3fd0, 42, 40, 0, 0x8f_85c4),
        (0x3e_5c7e, 0xff_e14d, 85, 40, 0, 0xaf_8d00),
        (0x6c_87a6, 0xff_e14d, 85, 40, 0, 0xdc_bd5a),
        (0xde_e6f0, 0x3d_85d6, 42, 20, 0, 0xe8_f2fd),
        (0x83_9ec4, 0x3d_85d6, 42, 20, 0, 0x87_aad4),
        (0x27_3a55, 0x3d_85d6, 42, 20, 0, 0x2a_4462),
        (0xae_c0d9, 0xc8_873a, 42, 20, 0, 0xe0_cab4),
        (0x1b_2a3d, 0xc8_873a, 42, 20, 0, 0x44_3120),
        (0xae_c0d9, 0x1d_4e94, 85, 20, 0, 0xa2_c1eb),
        (0x83_9ec4, 0x1d_4e94, 85, 20, 0, 0x70_9edf),
        (0xd4_ddeb, 0x3a_3f46, 42, 20, 0, 0xd7_d8d9),
        (0x3e_5c7e, 0xff_e14d, 42, 40, -23, 0x89_7537),
        (0xa9_bdd4, 0xff_e14d, 85, 40, -23, 0xf0_da99),
    ];

    /// The eight window colours of the built-in theme.
    const NAMED: [u32; 8] =
        [0x3d_85d6, 0x1d_4e94, 0x44_596b, 0x1f_8a8a, 0x4d_8f35, 0xc8_873a, 0xb4_547a, 0x3a_3f46];

    fn apart(one: Colour, other: Colour) -> u8 {
        one.red
            .abs_diff(other.red)
            .max(one.green.abs_diff(other.green))
            .max(one.blue.abs_diff(other.blue))
    }

    #[test]
    fn a_root_is_the_largest_whose_power_is_not_over() {
        assert_eq!(cube_root(ONE), ONE);
        assert_eq!(cube_root(ONE / 8), ONE / 2);
        assert_eq!(cube_root(0), 0);
        assert_eq!(cube_root(-5), 0);
        assert_eq!(square_root(144), 12);
        assert_eq!(square_root(143), 11);
    }

    #[test]
    fn a_channel_comes_back_from_its_light() {
        for channel in 0..=255 {
            assert_eq!(channel_of(light_of(channel)), channel);
        }
        assert_eq!(channel_of(-ONE), 0);
        assert_eq!(channel_of(2 * ONE), 255);
    }

    #[test]
    fn a_colour_comes_back_from_lightness_and_axes() {
        for value in [0, 0xff_ffff, 0x1d_4e94, 0x3e_5c7e, 0xc4_2e16, 0xff_e14d, 0x12_161e] {
            let colour = Colour::rgb(value);
            assert!(apart(Lab::of(colour).colour(255), colour) <= 1, "{value:06x}");
        }
        let white = Lab::of(Colour::WHITE);
        assert!((white.light - ONE).abs() < ONE >> 10 && white.a.abs() < ONE >> 10);
    }

    #[test]
    fn the_designed_colour_at_the_designed_intensity_changes_nothing() {
        let turn = Turn::new(DARK, TWILIGHT, 42);
        for value in [0x3e_5c7e, 0x1b_3558, 0x12_2640, 0x5f_86b3, 0xa9_bdd4, 0] {
            assert_eq!(turn.of(Colour::rgb(value)), Colour::rgb(value));
        }
        // And the arithmetic agrees, to a step of a channel, when it
        // is made to run.
        let ran = Turn { same: false, ..turn };
        for value in [0x3e_5c7e, 0x1b_3558, 0x12_2640, 0x5f_86b3, 0xa9_bdd4] {
            assert!(apart(ran.of(Colour::rgb(value)), Colour::rgb(value)) <= 1, "{value:06x}");
        }
    }

    #[test]
    fn the_rule_in_whole_numbers_agrees_with_the_rule_in_fractions() {
        for (colour, to, intensity, lightness, steps, want) in CASES {
            let designed = Designed { colour: TWILIGHT, intensity: 42, lightness };
            let turn = Turn::new(designed, Colour::rgb(to), intensity).lifted(steps);
            let got = turn.of(Colour::rgb(colour));
            assert!(
                apart(got, Colour::rgb(want)) <= 1,
                "{colour:06x} to {to:06x} at {intensity}: {got:?}, not {want:06x}"
            );
        }
    }

    #[test]
    fn a_turned_colour_keeps_its_cover() {
        let turn = Turn::new(DARK, Colour::rgb(0xc8_873a), 60);
        assert_eq!(turn.of(Colour::rgb(0x3e_5c7e).covering(89)).cover, 89);
    }

    #[test]
    fn a_grey_window_colour_makes_a_grey_frame() {
        let turn = Turn::new(DARK, Colour::rgb(0x80_8080), 42);
        let grey = turn.of(Colour::rgb(0x3e_5c7e));
        assert!(grey.red.abs_diff(grey.blue) <= 2 && grey.red.abs_diff(grey.green) <= 2);
    }

    #[test]
    fn white_words_read_on_the_dark_frame_of_every_named_colour() {
        let (title, top) = (Colour::WHITE, Colour::rgb(0x3e_5c7e));
        for named in NAMED {
            for intensity in [15, 42, 85] {
                let turn = Turn::new(DARK, Colour::rgb(named), intensity);
                assert_eq!(turn.readable(title, top, 45), turn, "{named:06x} at {intensity}");
                assert!(reads(title, turn.of(top), 45));
            }
        }
    }

    #[test]
    fn a_frame_too_light_for_its_title_is_darkened_until_it_reads() {
        let (title, top) = (Colour::WHITE, Colour::rgb(0x3e_5c7e));
        let turn = Turn::new(DARK, Colour::rgb(0xff_e14d), 42);
        assert!(!reads(title, turn.of(top), 45));
        let readable = turn.readable(title, top, 45);
        assert!(reads(title, readable.of(top), 45));
        // By the fewest steps: one fewer does not read.
        assert!(!reads(title, readable.lifted(1).of(top), 45));
        assert!(brightness(readable.of(top)) < brightness(turn.of(top)));
    }

    #[test]
    fn a_frame_too_dark_for_dark_words_is_lightened() {
        let (title, knee) = (Colour::rgb(0x14_181d), Colour::rgb(0xae_c0d9));
        let designed = Designed { lightness: 100, ..LIGHT_SCHEME };
        let turn = Turn::new(designed, Colour::BLACK, 42);
        assert!(!reads(title, turn.of(knee), 45));
        let readable = turn.readable(title, knee, 45);
        assert!(reads(title, readable.of(knee), 45));
        assert!(brightness(readable.of(knee)) > brightness(turn.of(knee)));
    }

    #[test]
    fn every_colour_at_every_intensity_gives_a_frame_whose_title_reads() {
        // A sweep of the colours a person can give, 16 steps a channel.
        for value in 0..4096_u32 {
            let colour = Colour {
                red: ((value >> 8) * 17) as u8,
                green: ((value >> 4 & 15) * 17) as u8,
                blue: ((value & 15) * 17) as u8,
                cover: 255,
            };
            for intensity in [15, 85] {
                let dark = Turn::new(DARK, colour, intensity);
                let top = Colour::rgb(0x3e_5c7e);
                assert!(reads(Colour::WHITE, dark.readable(Colour::WHITE, top, 45).of(top), 45));
                let light = Turn::new(LIGHT_SCHEME, colour, intensity);
                let (title, knee) = (Colour::rgb(0x14_181d), Colour::rgb(0xae_c0d9));
                assert!(reads(title, light.readable(title, knee, 45).of(knee), 45));
            }
        }
    }

    #[test]
    fn contrast_is_the_guidelines_measure() {
        // Black on white is 21 to one, and no more.
        assert!(reads(Colour::BLACK, Colour::WHITE, 210));
        assert!(!reads(Colour::BLACK, Colour::WHITE, 211));
        assert!(reads(Colour::WHITE, Colour::BLACK, 210));
        // The grey #767676 on white is the well-known 4.54.
        assert!(reads(Colour::rgb(0x76_7676), Colour::WHITE, 45));
        assert!(!reads(Colour::rgb(0x77_7777), Colour::WHITE, 45));
    }

    #[test]
    fn hues_are_close_within_fifty_degrees_and_only_with_a_hue() {
        let amber = Colour::rgb(0x9a_7230);
        // Duke and a yellow are near amber; Twilight, Fern and Orchid
        // are not.
        assert!(close_in_hue(Colour::rgb(0xc8_873a), amber));
        assert!(close_in_hue(Colour::rgb(0xff_e14d), amber));
        assert!(!close_in_hue(TWILIGHT, amber));
        assert!(!close_in_hue(Colour::rgb(0x4d_8f35), amber));
        assert!(!close_in_hue(Colour::rgb(0xb4_547a), amber));
        // Graphite and Steel have too little colour to be near any.
        assert!(!close_in_hue(Colour::rgb(0x3a_3f46), amber));
        assert!(!close_in_hue(Colour::rgb(0x80_8080), amber));
    }
}
