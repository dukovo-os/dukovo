// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whole numbers of any size. A board of 960 tiles can have more ways to lay
//! its mines than 128 bits count.

/// A number in words of 64 bits, the lowest first, with no leading zero word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Big(Vec<u64>);

impl Big {
    pub(super) fn from(number: u128) -> Big {
        let mut big = Big(vec![number as u64, (number >> 64) as u64]);
        big.trim();
        big
    }

    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }

    pub(super) fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn add(&mut self, other: &Big) {
        let mut carry = 0;
        for at in 0..other.0.len().max(self.0.len()) {
            if at == self.0.len() {
                self.0.push(0);
            }
            let sum =
                u128::from(self.0[at]) + u128::from(other.0.get(at).copied().unwrap_or(0)) + carry;
            self.0[at] = sum as u64;
            carry = sum >> 64;
        }
        if carry > 0 {
            self.0.push(carry as u64);
        }
    }

    pub(super) fn times(&self, other: &Big) -> Big {
        let mut words = vec![0u64; self.0.len() + other.0.len()];
        for (i, &a) in self.0.iter().enumerate() {
            let mut carry = 0;
            for (j, &b) in other.0.iter().enumerate() {
                // The most this can be is 2^128 - 1.
                let product = u128::from(a) * u128::from(b) + u128::from(words[i + j]) + carry;
                words[i + j] = product as u64;
                carry = product >> 64;
            }
            words[i + other.0.len()] = carry as u64;
        }
        let mut big = Big(words);
        big.trim();
        big
    }

    /// Divides by `divisor`, which is not 0, and drops the remainder.
    pub(super) fn divide(&mut self, divisor: u64) {
        let mut rest = 0;
        for word in self.0.iter_mut().rev() {
            let number = (rest << 64) | u128::from(*word);
            *word = (number / u128::from(divisor)) as u64;
            rest = number % u128::from(divisor);
        }
        self.trim();
    }

    /// The bits the number takes.
    pub(super) fn bits(&self) -> u32 {
        // A board's counts are a few hundred words at the very most.
        self.0.last().map_or(0, |top| self.0.len() as u32 * 64 - top.leading_zeros())
    }

    /// The number without its lowest `shift` bits, of which what is left fits
    /// 128.
    pub(super) fn shifted(&self, shift: u32) -> u128 {
        let word = |at: usize| u128::from(self.0.get(at).copied().unwrap_or(0));
        let (first, bits) = ((shift / 64) as usize, shift % 64);
        let low = word(first) | (word(first + 1) << 64);
        match bits {
            0 => low,
            _ => (low >> bits) | (word(first + 2) << (128 - bits)),
        }
    }
}

/// The ways to pick `count` of `of` things.
pub(super) fn choose(of: usize, count: usize) -> Big {
    if count > of {
        return Big::default();
    }
    let mut ways = Big::from(1);
    for at in 0..count.min(of - count) {
        // After each turn it is the ways to pick at + 1, a whole number.
        ways = ways.times(&Big::from((of - at) as u128));
        ways.divide(at as u64 + 1);
    }
    ways
}
