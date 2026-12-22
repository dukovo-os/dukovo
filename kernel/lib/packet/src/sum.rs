// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Internet checksum (RFC 1071): the ones' complement sum of 16-bit
//! words, of which a header holds the complement.

/// The sum of `bytes` as big-endian words, the last one padded with a zero
/// when their number is odd. Parts of a packet are summed on their own, each
/// but the last of an even length, and joined with [`join`].
pub fn of(bytes: &[u8]) -> u16 {
    // The sum of words in the machine's byte order is the sum in the
    // other, its bytes swapped (RFC 1071, section 2), and a wider word is
    // as good as its parts. Four sums side by side keep the additions from
    // waiting for one another.
    let mut sums = [0u64; 4];
    let (blocks, rest) = bytes.as_chunks::<32>();
    for block in blocks {
        let (words, _) = block.as_chunks::<8>();
        for (sum, word) in sums.iter_mut().zip(words) {
            *sum = add(*sum, u64::from_ne_bytes(*word));
        }
    }
    let mut sum = sums.into_iter().fold(0, add);
    let (words, rest) = rest.as_chunks::<8>();
    for word in words {
        sum = add(sum, u64::from_ne_bytes(*word));
    }
    if !rest.is_empty() {
        let mut last = [0u8; 8];
        last[..rest.len()].copy_from_slice(rest);
        sum = add(sum, u64::from_ne_bytes(last));
    }
    fold(sum).to_be()
}

/// The ones' complement sum of two wide words: a carry out of the top
/// comes back in at the bottom.
fn add(a: u64, b: u64) -> u64 {
    let (sum, carry) = a.overflowing_add(b);
    sum.wrapping_add(u64::from(carry))
}

/// The sum of a wide word's four words.
fn fold(sum: u64) -> u16 {
    let sum = (sum >> 32) + (sum & 0xffff_ffff);
    let sum = (sum >> 16) + (sum & 0xffff);
    let sum = (sum >> 16) + (sum & 0xffff);
    let sum = (sum >> 16) + (sum & 0xffff);
    sum as u16
}

/// The sum of two sums.
pub fn join(a: u16, b: u16) -> u16 {
    let (sum, carry) = a.overflowing_add(b);
    sum + u16::from(carry)
}
