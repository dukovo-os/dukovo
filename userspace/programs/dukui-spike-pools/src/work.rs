//! Work that only computes: the stand-in for a tile drawn or a row
//! measured. A piece's result depends on its input alone, so results
//! joined in piece order are the same bits on any number of threads
//! (section 38.4), which the frame row checks.

use std::hint::black_box;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The result of one piece: `rounds` steps of a 64-bit mix seeded by the
/// piece's number. No memory is touched, so pieces never contend for
/// anything but the CPU.
pub fn piece(seed: u64, rounds: u32) -> u64 {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    for _ in 0..rounds {
        // xorshift64*, which a compiler cannot fold away.
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state = black_box(state.wrapping_mul(0x2545_f491_4f6c_dd1d));
    }
    state
}

/// The rounds of [`piece`] that take about one microsecond on this
/// machine, measured once at the first call on an idle machine: the
/// fastest of several tries, so a preemption does not inflate it.
fn rounds_per_micro() -> f64 {
    static ROUNDS: OnceLock<f64> = OnceLock::new();
    *ROUNDS.get_or_init(|| {
        const TRY: u32 = 200_000;
        let fastest = (0..15)
            .map(|seed| {
                let start = Instant::now();
                black_box(piece(seed, TRY));
                start.elapsed()
            })
            .min()
            .unwrap_or(Duration::from_millis(1));
        f64::from(TRY) / (fastest.as_nanos() as f64 / 1000.0)
    })
}

/// The rounds of [`piece`] that take about `length` alone on a CPU.
pub fn rounds_for(length: Duration) -> u32 {
    let rounds = rounds_per_micro() * length.as_nanos() as f64 / 1000.0;
    rounds.clamp(1.0, f64::from(u32::MAX)) as u32
}

/// Computes until `length` of wall time has passed, as a long job does
/// whatever CPU it gets.
pub fn compute_for(length: Duration) {
    let end = Instant::now() + length;
    let chunk = rounds_for(Duration::from_micros(50));
    let mut seed = 0;
    while Instant::now() < end {
        seed = piece(seed, chunk);
    }
    black_box(seed);
}
