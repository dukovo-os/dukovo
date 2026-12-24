// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How fast one CPU copies memory, which a report of a real machine names:
//! a whole window redrawn is bounded by it.

use std::hint::black_box;
use std::time::{Duration, Instant};

/// How much is copied: far more than a CPU's caches hold.
const BYTES: usize = 256_000_000;

/// How often it is copied. The best time is the machine's: the others had
/// something beside them.
const TIMES: u32 = 8;

/// The line `copy: N MB/s`, and the time of one copy as the lab's `measure`
/// step reads a benchmark's row.
pub fn measure() -> String {
    // Filled with something, so that each page is the program's own before
    // the clock runs.
    let from = vec![1_u8; BYTES];
    let mut to = vec![2_u8; BYTES];
    let mut best = Duration::MAX;
    for _ in 0..TIMES {
        let began = Instant::now();
        to.copy_from_slice(black_box(&from));
        black_box(&mut to);
        best = best.min(began.elapsed());
    }
    report(best)
}

/// What a best copy in `best` is told as.
fn report(best: Duration) -> String {
    format!(
        "copy: {} MB/s\nBENCH name=copy_256_mb ns={} iterations={TIMES}",
        rate(BYTES, best),
        best.as_nanos()
    )
}

/// The speed, in millions of bytes a second, at which `bytes` were copied
/// in `took`.
fn rate(bytes: usize, took: Duration) -> u128 {
    // A byte a nanosecond is 1000 MB/s.
    bytes as u128 * 1000 / took.as_nanos().max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_told_to_a_reader_and_to_the_lab() {
        assert_eq!(
            report(Duration::from_millis(16)),
            "copy: 16000 MB/s\nBENCH name=copy_256_mb ns=16000000 iterations=8"
        );
    }

    #[test]
    fn a_rate_is_millions_of_bytes_a_second() {
        assert_eq!(rate(256_000_000, Duration::from_millis(16)), 16_000);
        assert_eq!(rate(1, Duration::ZERO), 1000);
    }
}
