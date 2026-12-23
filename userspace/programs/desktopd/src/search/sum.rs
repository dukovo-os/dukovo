// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sums typed into the search: `+ - * / ^`, percentages, remainders,
//! parentheses, a unary minus and decimal numbers.
//!
//! A `%` between two numbers is the remainder. Any other is a percentage:
//! 20% * 50 is 10, and 50 + 6% is 6 percent more than 50, as it is on a
//! pocket calculator.
//!
//! The arithmetic is in fractions of whole numbers, so that 0.1+0.2 is 0.3
//! and a third of 3 is 1. Only a power with a fraction as its exponent goes
//! through floating point, to 12 significant digits. A division by zero, a
//! number past what the fractions hold and a text that is only a number
//! give no result.

/// The most characters of a sum, and how deep its parts may nest.
const LENGTH_MOST: usize = 200;
const DEPTH_MOST: usize = 64;

/// The significant digits of a result that does not end, and the most
/// places after the point it is looked for in.
const DIGITS: usize = 12;
const PLACES_MOST: usize = 30;

/// A fraction in lowest terms, its denominator above 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fraction {
    num: i128,
    den: i128,
}

fn gcd(a: i128, b: i128) -> Option<i128> {
    let (mut a, mut b) = (a.checked_abs()?, b.checked_abs()?);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Some(a)
}

impl Fraction {
    const ONE: Fraction = Fraction { num: 1, den: 1 };
    const HUNDREDTH: Fraction = Fraction { num: 1, den: 100 };

    fn new(num: i128, den: i128) -> Option<Fraction> {
        if den == 0 {
            return None;
        }
        let by = gcd(num, den)?;
        let sign = den.signum();
        Some(Fraction { num: (num / by).checked_mul(sign)?, den: (den / by).checked_abs()? })
    }

    fn add(self, other: Fraction) -> Option<Fraction> {
        let by = gcd(self.den, other.den)?;
        let num = self
            .num
            .checked_mul(other.den / by)?
            .checked_add(other.num.checked_mul(self.den / by)?)?;
        Fraction::new(num, self.den.checked_mul(other.den / by)?)
    }

    fn negated(self) -> Option<Fraction> {
        Some(Fraction { num: self.num.checked_neg()?, den: self.den })
    }

    fn times(self, other: Fraction) -> Option<Fraction> {
        // Reduced across first, so that a product that fits does not
        // overflow on the way.
        let (a, b) = (gcd(self.num, other.den)?, gcd(other.num, self.den)?);
        Fraction::new(
            (self.num / a).checked_mul(other.num / b)?,
            (self.den / b).checked_mul(other.den / a)?,
        )
    }

    fn over(self, other: Fraction) -> Option<Fraction> {
        self.times(Fraction::new(other.den, other.num)?)
    }

    /// The remainder, with the sign of `self`.
    fn remainder(self, other: Fraction) -> Option<Fraction> {
        let quotient = self.over(other)?;
        let whole = Fraction { num: quotient.num / quotient.den, den: 1 };
        self.add(other.times(whole)?.negated()?)
    }

    fn power(self, exponent: Fraction) -> Option<Fraction> {
        if exponent.den != 1 {
            return self.near_power(exponent);
        }
        let mut base = if exponent.num < 0 { Fraction::ONE.over(self)? } else { self };
        let mut left = exponent.num.unsigned_abs();
        let mut result = Fraction::ONE;
        // By squaring, so that 1 to a vast power ends at once.
        while left > 0 {
            if left % 2 == 1 {
                result = result.times(base)?;
            }
            left /= 2;
            if left > 0 {
                base = base.times(base)?;
            }
        }
        Some(result)
    }

    /// A power with a fraction as exponent, which mostly has no exact value.
    fn near_power(self, exponent: Fraction) -> Option<Fraction> {
        // The nearest floating point is as good as the result can be.
        #[expect(clippy::cast_precision_loss, reason = "see above")]
        let float = |f: Fraction| f.num as f64 / f.den as f64;
        let value = float(self).powf(float(exponent));
        let text = format!("{value:.*e}", DIGITS - 1);
        let (mantissa, tens) = text.split_once('e')?;
        let tens: i32 = tens.parse().ok()?;
        let digits: i128 = mantissa.replace('.', "").parse().ok()?;
        let tens = tens - i32::try_from(DIGITS - 1).ok()?;
        let scale = Fraction { num: 10_i128.checked_pow(tens.unsigned_abs())?, den: 1 };
        let digits = Fraction { num: digits, den: 1 };
        if tens < 0 { digits.over(scale) } else { digits.times(scale) }
    }

    /// The fraction as a decimal number with `point` before its places.
    fn shown(self, point: char) -> Option<String> {
        let den = self.den.unsigned_abs();
        let num = self.num.unsigned_abs();
        let (mut whole, mut rest) = (num / den, num % den);
        let mut places = Vec::new();
        let mut significant = if whole == 0 { 0 } else { whole.to_string().len() };
        // A number that ends is shown to its end.
        let mut factors = den;
        for factor in [2, 5] {
            while factors.is_multiple_of(factor) {
                factors /= factor;
            }
        }
        let ends = factors == 1;
        while rest != 0
            && places.len() < PLACES_MOST
            && (ends || significant < DIGITS || places.is_empty())
        {
            rest = rest.checked_mul(10)?;
            let digit = u8::try_from(rest / den).ok()?;
            rest %= den;
            places.push(digit);
            significant += usize::from(significant > 0 || digit > 0);
        }
        // Half and more rounds away from zero.
        if rest >= den - rest {
            let mut carry = true;
            for digit in places.iter_mut().rev() {
                *digit = (*digit + u8::from(carry)) % 10;
                carry = carry && *digit == 0;
            }
            whole = whole.checked_add(u128::from(carry))?;
        }
        while places.last() == Some(&0) {
            places.pop();
        }
        // Too small to show is not zero.
        if whole == 0 && places.is_empty() && num != 0 {
            return None;
        }
        let sign = if self.num < 0 { "-" } else { "" };
        let mut shown = format!("{sign}{whole}");
        if !places.is_empty() {
            shown.push(point);
            shown.extend(places.iter().map(|&digit| char::from(b'0' + digit)));
        }
        Some(shown)
    }
}

struct Parser<'a> {
    rest: &'a [u8],
    point: u8,
    depth: usize,
    /// Whether two numbers were joined.
    worked: bool,
}

impl Parser<'_> {
    fn next(&mut self) -> Option<u8> {
        while self.rest.first() == Some(&b' ') {
            self.rest = &self.rest[1..];
        }
        self.rest.first().copied()
    }

    /// Takes the next character if it is one of `these`.
    fn take(&mut self, these: &[u8]) -> Option<u8> {
        let next = self.next().filter(|next| these.contains(next))?;
        self.rest = &self.rest[1..];
        Some(next)
    }

    fn deeper<T>(&mut self, part: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth == DEPTH_MOST {
            return None;
        }
        self.depth += 1;
        let out = part(self);
        self.depth -= 1;
        out
    }

    /// Takes a `%` that no number follows.
    fn percent(&mut self) -> bool {
        let Some((b'%', after)) = self.next().zip(self.rest.get(1..)) else { return false };
        let next = after.iter().find(|&&c| c != b' ');
        if next.is_some_and(|&c| c.is_ascii_digit() || c == b'(' || c == self.point) {
            return false;
        }
        self.rest = after;
        true
    }

    fn sum(&mut self) -> Option<Fraction> {
        let mut value = self.product()?.0;
        while let Some(sign) = self.take(b"+-") {
            let (other, percent) = self.product()?;
            let other = if percent { value.times(other)? } else { other };
            value = value.add(if sign == b'-' { other.negated()? } else { other })?;
            self.worked = true;
        }
        Some(value)
    }

    /// A product, and whether it is one percentage by itself.
    fn product(&mut self) -> Option<(Fraction, bool)> {
        let (mut value, mut percent) = self.part()?;
        while let Some(sign) = self.take(b"*/%") {
            let other = self.part()?.0;
            value = match sign {
                b'*' => value.times(other)?,
                b'/' => value.over(other)?,
                _ => value.remainder(other)?,
            };
            percent = false;
            self.worked = true;
        }
        Some((value, percent))
    }

    /// A part of a product, and whether it is a percentage.
    fn part(&mut self) -> Option<(Fraction, bool)> {
        let value = self.signed()?;
        if self.percent() {
            Some((value.times(Fraction::HUNDREDTH)?, true))
        } else {
            Some((value, false))
        }
    }

    /// A unary minus binds looser than a power: -2^2 is -4.
    fn signed(&mut self) -> Option<Fraction> {
        if self.take(b"-").is_some() {
            return self.deeper(Self::signed)?.negated();
        }
        let base = self.operand()?;
        if self.take(b"^").is_none() {
            return Some(base);
        }
        let exponent = self.deeper(Self::signed)?;
        self.worked = true;
        base.power(exponent)
    }

    fn operand(&mut self) -> Option<Fraction> {
        if self.take(b"(").is_some() {
            let value = self.deeper(Self::sum)?;
            self.take(b")")?;
            return Some(value);
        }
        self.next()?;
        let (mut num, mut den, mut digits, mut point) = (0_i128, 1_i128, 0, false);
        while let Some(&c) = self.rest.first() {
            if c.is_ascii_digit() {
                num = num.checked_mul(10)?.checked_add(i128::from(c - b'0'))?;
                if point {
                    den = den.checked_mul(10)?;
                }
                digits += 1;
            } else if c == self.point && !point {
                point = true;
            } else {
                break;
            }
            self.rest = &self.rest[1..];
        }
        if digits == 0 { None } else { Fraction::new(num, den) }
    }
}

/// What `text` comes to, written with `decimal`, the point or comma of the
/// person's numbers; none when it is no sum or has no value.
#[must_use]
pub fn sum(text: &str, decimal: char) -> Option<String> {
    if text.chars().count() > LENGTH_MOST {
        return None;
    }
    let point = if decimal == ',' { b',' } else { b'.' };
    let mut parser = Parser { rest: text.trim().as_bytes(), point, depth: 0, worked: false };
    let value = parser.sum()?;
    if parser.next().is_some() || !parser.worked {
        return None;
    }
    value.shown(char::from(point))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_come_out_as_on_paper() {
        for (text, value) in [
            ("18*24", "432"),
            ("0.1+0.2", "0.3"),
            (" 2 + 3 * 4 ", "14"),
            ("(2+3)*4", "20"),
            ("-2^2", "-4"),
            ("(-2)^2", "4"),
            ("2^3^2", "512"),
            ("2^-2", "0.25"),
            ("7%3", "1"),
            ("-7%3", "-1"),
            ("7.5%2", "1.5"),
            ("7 % 3", "1"),
            ("7%(1+2)", "1"),
            ("18 * 24 + 6%", "457.92"),
            ("18*24+6%", "457.92"),
            ("200 - 10% - 10%", "162"),
            ("20% * 50", "10"),
            ("50*20%", "10"),
            ("50*20%+1", "11"),
            ("100+2*5%", "100.1"),
            ("(100+50%)/2", "75"),
            ("100%-50%", "0.5"),
            ("1/3", "0.333333333333"),
            ("2/3", "0.666666666667"),
            ("1/3*3", "1"),
            ("10/4", "2.5"),
            ("--3+1", "4"),
            ("9^0.5", "3"),
            ("2^0.5", "1.41421356237"),
            ("1^1000000000000", "1"),
            ("1/1000000000000000", "0.000000000000001"),
            ("999999999999.9999+0", "999999999999.9999"),
        ] {
            assert_eq!(sum(text, '.').as_deref(), Some(value), "{text}");
        }
    }

    #[test]
    fn the_persons_comma_is_read_and_written() {
        assert_eq!(sum("1,5*3", ',').as_deref(), Some("4,5"));
        assert_eq!(sum("1.5*3", ','), None);
        assert_eq!(sum("1,5*3", '.'), None);
    }

    #[test]
    fn what_is_no_sum_or_has_no_value_gives_nothing() {
        let deep = format!("{}1+1{}", "(".repeat(DEPTH_MOST + 1), ")".repeat(DEPTH_MOST + 1));
        let long = format!("1+{}", "1".repeat(LENGTH_MOST));
        for text in [
            "",
            "5",
            "-5",
            "(5)",
            "1.5",
            "1+",
            "+1",
            "1++2",
            "(1+2",
            "1+2)",
            "two+2",
            "1/0",
            "5%0",
            "5%",
            "-5%",
            "%",
            "1+%",
            "0^-1",
            "(-8)^0.5",
            "2^1000",
            "99999999999999999999999999999999999999*10",
            "1+999999999999999999999999999999999999999",
            &deep,
            &long,
        ] {
            assert_eq!(sum(text, '.'), None, "{text}");
        }
        let nested = format!("{}1+1{}", "(".repeat(DEPTH_MOST), ")".repeat(DEPTH_MOST));
        assert_eq!(sum(&nested, '.').as_deref(), Some("2"));
    }
}
