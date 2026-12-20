// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 256-bit unsigned integer that [`Decimal`](super::Decimal)'s sums,
//! products and quotients are computed in. A `Decimal` holds 96 bits and a
//! scale of up to 28 places, so lining up two scales or multiplying two
//! magnitudes needs up to 192 bits, and a quotient up to 282 before it is
//! known not to fit; 256 bits hold every case that can still give a
//! result, and the rest overflow here.

use std::cmp::Ordering;

/// An integer from 0 to 2^256 - 1, as four 64-bit limbs, the least
/// significant first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wide([u64; 4]);

impl Wide {
    pub(super) const ZERO: Wide = Wide([0; 4]);

    pub(super) fn from_u128(value: u128) -> Wide {
        Wide([low(value), low(value >> 64), 0, 0])
    }

    /// The value, unless it needs more than 128 bits.
    pub(super) fn to_u128(self) -> Option<u128> {
        let [a, b, c, d] = self.0;
        (c == 0 && d == 0).then(|| u128::from(a) | u128::from(b) << 64)
    }

    /// 10 to the power `exponent`, unless that needs more than 256 bits
    /// (an exponent past 77).
    pub(super) fn pow10(exponent: u32) -> Option<Wide> {
        let ten = Wide::from_u128(10);
        (0..exponent).try_fold(Wide::from_u128(1), |power, _| power.checked_mul(ten))
    }

    /// The product, unless it needs more than 256 bits.
    pub(super) fn checked_mul(self, other: Wide) -> Option<Wide> {
        let mut product = [0_u64; 8];
        for (i, &a) in self.0.iter().enumerate() {
            let mut carry = 0_u128;
            for (j, &b) in other.0.iter().enumerate() {
                // At most (2^64 - 1)^2 + 2 * (2^64 - 1), which is 2^128 - 1.
                let step = u128::from(a) * u128::from(b) + u128::from(product[i + j]) + carry;
                product[i + j] = low(step);
                carry = step >> 64;
            }
            // Rows before this one wrote no further than limb `i + 3`.
            product[i + 4] = low(carry);
        }
        let (kept, overflow) = product.split_at(4);
        overflow.iter().all(|&limb| limb == 0).then(|| Wide([kept[0], kept[1], kept[2], kept[3]]))
    }

    /// The sum, unless it needs more than 256 bits.
    pub(super) fn checked_add(self, other: Wide) -> Option<Wide> {
        let mut sum = [0_u64; 4];
        let mut carry = false;
        for (limb, (&a, &b)) in sum.iter_mut().zip(self.0.iter().zip(&other.0)) {
            let (partial, first) = a.overflowing_add(b);
            let (total, second) = partial.overflowing_add(u64::from(carry));
            *limb = total;
            carry = first || second;
        }
        (!carry).then_some(Wide(sum))
    }

    /// The difference of two values of which `self` is not the smaller.
    pub(super) fn minus(self, smaller: Wide) -> Wide {
        debug_assert!(self >= smaller, "a difference needs the larger value first");
        let mut difference = [0_u64; 4];
        let mut borrow = false;
        for (limb, (&a, &b)) in difference.iter_mut().zip(self.0.iter().zip(&smaller.0)) {
            let (partial, first) = a.overflowing_sub(b);
            let (total, second) = partial.overflowing_sub(u64::from(borrow));
            *limb = total;
            borrow = first || second;
        }
        Wide(difference)
    }

    /// The quotient and remainder of a division by `divisor`, which is
    /// not zero and is below 2^255, so that the remainder can be doubled.
    /// A bit-at-a-time division: slow, and obviously right.
    fn divrem(self, divisor: Wide) -> (Wide, Wide) {
        debug_assert!(divisor != Wide::ZERO && divisor.0[3] >> 63 == 0);
        let mut quotient = Wide::ZERO;
        let mut remainder = Wide::ZERO;
        for bit in (0..256).rev() {
            remainder = remainder.shifted_in(self.bit(bit));
            if remainder >= divisor {
                remainder = remainder.minus(divisor);
                quotient.0[bit / 64] |= 1 << (bit % 64);
            }
        }
        (quotient, remainder)
    }

    /// The quotient rounded to the nearest whole number, half to even.
    pub(super) fn divide_rounded(self, divisor: Wide) -> Wide {
        let (quotient, remainder) = self.divrem(divisor);
        // The remainder is below the divisor, so the difference is exact:
        // the remainder is past half the divisor when it is the larger.
        let round_up = match remainder.cmp(&divisor.minus(remainder)) {
            Ordering::Greater => true,
            Ordering::Equal => quotient.0[0] & 1 == 1,
            Ordering::Less => false,
        };
        if round_up { quotient.plus_one() } else { quotient }
    }

    fn bit(self, index: usize) -> bool {
        self.0[index / 64] >> (index % 64) & 1 == 1
    }

    /// The value doubled, with `bit` as its lowest bit. The top bit must
    /// be clear.
    fn shifted_in(self, bit: bool) -> Wide {
        let mut limbs = self.0;
        let mut carry = u64::from(bit);
        for limb in &mut limbs {
            let top = *limb >> 63;
            *limb = *limb << 1 | carry;
            carry = top;
        }
        Wide(limbs)
    }

    /// One more. Only a quotient is incremented, and a quotient is below
    /// 2^255 when it has a remainder, since the divisor is then at least 2.
    fn plus_one(self) -> Wide {
        self.checked_add(Wide::from_u128(1)).expect("a quotient with a remainder is below 2^255")
    }
}

impl Ord for Wide {
    fn cmp(&self, other: &Wide) -> Ordering {
        self.0.iter().rev().cmp(other.0.iter().rev())
    }
}

impl PartialOrd for Wide {
    fn partial_cmp(&self, other: &Wide) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The low 64 bits.
fn low(value: u128) -> u64 {
    // Truncation is the point.
    value as u64
}

#[cfg(test)]
mod tests {
    use super::Wide;

    fn wide(value: u128) -> Wide {
        Wide::from_u128(value)
    }

    #[test]
    fn a_product_past_128_bits_is_kept() {
        let square = wide(u128::MAX).checked_mul(wide(u128::MAX)).unwrap();
        // (2^128 - 1)^2 = 2^256 - 2^129 + 1.
        assert_eq!(square.0, [1, 0, u64::MAX - 1, u64::MAX]);
        assert_eq!(square.to_u128(), None);
    }

    #[test]
    fn a_product_past_256_bits_overflows() {
        let big = wide(u128::MAX).checked_mul(wide(u128::MAX)).unwrap();
        assert_eq!(big.checked_mul(wide(2)), None);
        assert_eq!(big.checked_mul(wide(1)), Some(big));
        assert_eq!(big.checked_mul(Wide::ZERO), Some(Wide::ZERO));
    }

    #[test]
    fn powers_of_ten_are_exact_up_to_the_limit() {
        assert_eq!(Wide::pow10(0), Some(wide(1)));
        assert_eq!(Wide::pow10(38), Some(wide(10_u128.pow(38))));
        assert!(Wide::pow10(77).is_some());
        assert_eq!(Wide::pow10(78), None);
    }

    #[test]
    fn sums_and_differences_carry_and_borrow_across_limbs() {
        let sum = wide(u128::MAX).checked_add(wide(1)).unwrap();
        assert_eq!(sum.0, [0, 0, 1, 0]);
        assert_eq!(sum.minus(wide(1)), wide(u128::MAX));
        let top = Wide([u64::MAX; 4]);
        assert_eq!(top.checked_add(wide(1)), None);
    }

    #[test]
    fn division_gives_the_quotient_and_the_remainder() {
        let dividend =
            wide(u128::MAX).checked_mul(wide(1000)).unwrap().checked_add(wide(7)).unwrap();
        assert_eq!(dividend.divrem(wide(1000)), (wide(u128::MAX), wide(7)));
        assert_eq!(wide(5).divrem(wide(7)), (Wide::ZERO, wide(5)));
    }

    #[test]
    fn a_quotient_rounds_half_to_even() {
        // 5 / 2, 7 / 2: ties go to 2 and 4.
        assert_eq!(wide(5).divide_rounded(wide(2)), wide(2));
        assert_eq!(wide(7).divide_rounded(wide(2)), wide(4));
        // 10 / 4 = 2.5 ties to 2; 11 / 4 = 2.75 rounds to 3; 9 / 4 = 2.25 to 2.
        assert_eq!(wide(10).divide_rounded(wide(4)), wide(2));
        assert_eq!(wide(11).divide_rounded(wide(4)), wide(3));
        assert_eq!(wide(9).divide_rounded(wide(4)), wide(2));
    }

    #[test]
    fn values_order_by_their_most_significant_limb() {
        assert!(Wide([0, 0, 0, 1]) > Wide([u64::MAX, u64::MAX, u64::MAX, 0]));
        assert!(wide(2) > wide(1));
        assert_eq!(wide(3).cmp(&wide(3)), std::cmp::Ordering::Equal);
    }
}
