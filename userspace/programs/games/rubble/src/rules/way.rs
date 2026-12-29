// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way a ball flies, as an angle that whole numbers keep exactly.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

/// A degree.
pub(super) const DEGREE: i32 = 10;
/// The flattest way: 20 degrees over the ground.
pub(super) const FLATTEST: i32 = 70 * DEGREE;
/// The fraction bits of a sine.
const SINE_BITS: u32 = 30;
/// Half a turn's length on a circle of radius 1, with [`SINE_BITS`].
const PI: i64 = 3_373_259_426;

/// The sines of 0 to 90 degrees by tenths.
static SINES: [i32; 901] = sines();

/// Works the sines out from their series, x - x^3/3! + x^5/5! and so on, of
/// which nine terms are more than 30 bits can tell.
const fn sines() -> [i32; 901] {
    let mut sines = [0; 901];
    let mut tenths = 0;
    while tenths <= 900 {
        let x = tenths as i64 * PI / 1800;
        let square = (x * x) >> SINE_BITS;
        let (mut term, mut sum, mut n) = (x, x, 1);
        while n < 17 {
            term = -((term * square) >> SINE_BITS) / ((n + 1) * (n + 2));
            sum += term;
            n += 2;
        }
        sines[tenths] = sum as i32;
        tenths += 1;
    }
    sines
}

/// A way: how far off upright, to which side, and up or down. It is never
/// flatter than 20 degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Way {
    /// Off upright, in tenths of a degree, from 0 to 700.
    aside: u16,
    /// Whether it goes to the right.
    right: bool,
    /// Whether it goes up.
    up: bool,
}

impl Way {
    /// The way up that is `tenths` of a degree off upright, to the right of
    /// it or, below 0, to the left, or the flattest on that side.
    pub(super) fn up(tenths: i32) -> Way {
        Way { aside: tenths.abs().min(FLATTEST) as u16, right: tenths >= 0, up: true }
    }

    /// Off upright, in tenths of a degree: to the right, or, below 0, to the
    /// left.
    #[must_use]
    pub fn aside(self) -> i32 {
        if self.right { i32::from(self.aside) } else { -i32::from(self.aside) }
    }

    /// Whether it goes up.
    #[must_use]
    pub fn goes_up(self) -> bool {
        self.up
    }

    /// The way after a bounce off something that stands upright, or lies flat.
    pub(super) fn off(self, upright: bool) -> Way {
        if upright { Way { right: !self.right, ..self } } else { Way { up: !self.up, ..self } }
    }

    /// The way `tenths` of a degree further right, or left below 0, or the
    /// flattest there.
    pub(super) fn leaning(self, tenths: i32) -> Way {
        Way { up: self.up, ..Way::up(self.aside() + tenths) }
    }

    /// The way on the same side that is `tenths` of a degree flatter, or
    /// steeper below 0; none if that is flatter than the flattest or not
    /// that much off upright.
    pub(super) fn flatter(self, tenths: i32) -> Option<Way> {
        let aside = i32::from(self.aside) + tenths;
        let within = (tenths.abs()..=FLATTEST).contains(&aside);
        within.then_some(Way { aside: aside as u16, ..self })
    }

    /// How far `length` on this way goes to the right and down. Both are
    /// rounded toward 0, so a way and its mirror's go equally far.
    pub(super) fn go(self, length: i32) -> (i32, i32) {
        let part = |sine: i32| ((i64::from(length) * i64::from(sine)) >> SINE_BITS) as i32;
        let aside = usize::from(self.aside);
        let (x, y) = (part(SINES[aside]), part(SINES[900 - aside]));
        (if self.right { x } else { -x }, if self.up { -y } else { y })
    }
}

/// A kept way as it stands in a file, which somebody may have edited.
#[derive(Deserialize)]
#[serde(rename = "Way")]
struct Kept {
    aside: u16,
    right: bool,
    up: bool,
}

impl<'de> Deserialize<'de> for Way {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Way, D::Error> {
        let Kept { aside, right, up } = Kept::deserialize(deserializer)?;
        if i32::from(aside) > FLATTEST {
            return Err(D::Error::custom("a way is not flatter than 20 degrees"));
        }
        Ok(Way { aside, right, up })
    }
}
