// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows written into memory that another program reads, as a window's
//! buffer is read by windowd as it composes (ADR 1079).
//!
//! An ordinary store to a line that is not in the cache reads the line
//! from memory before it writes it, so a pass that writes every row of
//! a window of 3840 by 2160 (33 MB) moves 99 MB. A non-temporal store
//! writes a whole line without that read: on the office desktop of
//! DukUI's speed table, a 4K frame's rows took 4.24 ms with ordinary
//! stores and 2.79 ms with non-temporal ones. A pass that fits in half
//! the last-level cache is better with ordinary stores, which leave its
//! rows in the cache for windowd's read: a 1080 frame's rows took 0.20
//! ms so and 0.35 ms the other way on a desktop with 16 MiB of cache.
//! [`RowWriter::for_pass`] chooses by the pass's size.
//!
//! On x86-64 the non-temporal store is `MOVNTDQ`. Such stores are not
//! ordered with the accesses after them, so each write that streams ends
//! with `SFENCE`: once it returns, its rows are written as an ordinary
//! store's are, and may be read, written again or handed to another
//! thread. Callers write many rows at once, so the fence is paid once a
//! span, not once a row. On
//! other processors every store is an ordinary one, until their ports
//! bring the line-zeroing instructions (AArch64's `DC ZVA`, RISC-V's
//! `cbo.zero`; docs/deferred.md).

#[cfg(target_arch = "x86_64")]
use std::sync::OnceLock;

/// Writes rows for one pass over memory another program reads.
#[derive(Clone, Copy, Debug)]
pub struct RowWriter {
    /// Whether its stores skip the cache.
    streaming: bool,
}

impl RowWriter {
    /// A writer for a pass that writes `bytes` in all, on this thread and
    /// any others that write the same pass: non-temporal stores if the
    /// pass is larger than half the last-level cache, or the cache's size
    /// is not known, and ordinary stores otherwise.
    #[must_use]
    pub fn for_pass(bytes: usize) -> RowWriter {
        RowWriter { streaming: streams(bytes) }
    }

    /// Whether its stores skip the cache.
    #[must_use]
    pub fn streams(&self) -> bool {
        self.streaming
    }

    /// Writes `from` into `to`, which is as long; the bytes are all in
    /// `to` when it returns, whichever stores wrote them.
    ///
    /// # Panics
    ///
    /// When the two are not the same length.
    pub fn write(self, to: &mut [u8], from: &[u8]) {
        assert_eq!(to.len(), from.len(), "a row written from a row of another length");
        #[cfg(target_arch = "x86_64")]
        if self.streaming {
            stream(to, from);
            return;
        }
        to.copy_from_slice(from);
    }
}

/// Whether a pass of `bytes` is written with non-temporal stores.
#[cfg(target_arch = "x86_64")]
fn streams(bytes: usize) -> bool {
    match cache() {
        Some(cache) => bytes > cache / 2,
        None => true,
    }
}

/// The size [`last_level_cache`] gave the first time it was asked for.
/// Some processors have two last-level caches of different sizes, and
/// CPUID tells of the one beside the CPU it runs on, so a second reading
/// could give another size.
#[cfg(target_arch = "x86_64")]
fn cache() -> Option<usize> {
    static CACHE: OnceLock<Option<usize>> = OnceLock::new();
    *CACHE.get_or_init(last_level_cache)
}

/// Whether a pass of `bytes` is written with non-temporal stores: never,
/// where the processor has none this module uses.
#[cfg(not(target_arch = "x86_64"))]
fn streams(_bytes: usize) -> bool {
    false
}

/// Writes `from` into `to` with non-temporal stores, but for the bytes
/// before `to`'s first 16-byte boundary and after its last, which are
/// less than a store's width, and fences them, so that every access after
/// it, on any thread, sees them as it sees ordinary stores.
#[cfg(target_arch = "x86_64")]
#[expect(
    clippy::cast_ptr_alignment,
    reason = "`loadu` reads at any alignment, and each stored-to chunk starts on a 16-byte boundary"
)]
fn stream(to: &mut [u8], from: &[u8]) {
    use std::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_sfence, _mm_stream_si128};

    let head = to.as_ptr().align_offset(16).min(to.len());
    let (to_head, to) = to.split_at_mut(head);
    let (from_head, from) = from.split_at(head);
    to_head.copy_from_slice(from_head);
    let (to_body, to_tail) = to.as_chunks_mut::<16>();
    let (from_body, from_tail) = from.as_chunks::<16>();
    for (out, input) in to_body.iter_mut().zip(from_body) {
        // SAFETY: each chunk is 16 bytes; `input` may be read at any
        // alignment with `loadu`, and `out` starts on a 16-byte boundary,
        // as `MOVNTDQ` needs, since `to_body` begins at one and steps by
        // 16. SSE2 is in every x86-64 processor.
        unsafe {
            let value = _mm_loadu_si128(input.as_ptr().cast::<__m128i>());
            _mm_stream_si128(out.as_mut_ptr().cast::<__m128i>(), value);
        }
    }
    to_tail.copy_from_slice(from_tail);
    // SAFETY: SFENCE reads and writes no memory; SSE is in every x86-64
    // processor. It orders the stores above before every store after it,
    // as `_mm_stream_si128`'s contract asks before the memory is
    // reached again, here or on another thread; `to`'s borrow ends only
    // after it.
    unsafe { _mm_sfence() };
}

/// The size of the processor's last-level cache in bytes, as CPUID's
/// deterministic cache parameters give it: leaf 4 on Intel, leaf
/// 0x8000_001D on AMD; none where neither is offered, as under some
/// hypervisors.
#[cfg(target_arch = "x86_64")]
fn last_level_cache() -> Option<usize> {
    use std::arch::x86_64::__cpuid_count;

    const INTEL: u32 = 4;
    const AMD: u32 = 0x8000_001D;
    let leaf = if __cpuid_count(0, 0).eax >= INTEL && __cpuid_count(INTEL, 0).eax & 0x1F != 0 {
        INTEL
    } else if __cpuid_count(0x8000_0000, 0).eax >= AMD {
        AMD
    } else {
        return None;
    };
    // Each subleaf describes one cache until one of type 0, and none
    // describes more than a few: the bound stops a hypervisor's endless
    // list.
    let mut largest = None;
    for subleaf in 0..16 {
        let cache = __cpuid_count(leaf, subleaf);
        if cache.eax & 0x1F == 0 {
            break;
        }
        let level = (cache.eax >> 5) & 0x7;
        let ways = (cache.ebx >> 22) as usize + 1;
        let partitions = ((cache.ebx >> 12) & 0x3FF) as usize + 1;
        let line = (cache.ebx & 0xFFF) as usize + 1;
        let sets = cache.ecx as usize + 1;
        // A hypervisor's figures can be anything: a size past the
        // address space is no size.
        let Some(size) = ways
            .checked_mul(partitions)
            .and_then(|size| size.checked_mul(line))
            .and_then(|size| size.checked_mul(sets))
        else {
            continue;
        };
        if largest.is_none_or(|(most, _)| level >= most) {
            largest = Some((level, size));
        }
    }
    largest.map(|(_, size)| size)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of every length up to a few stores' worth, at every start a
    /// store's width allows, as damage narrower than a window writes.
    fn each_row(mut check: impl FnMut(usize, usize)) {
        for start in 0..20 {
            for len in [0, 1, 15, 16, 17, 31, 64, 100, 255, 4096 + 3] {
                check(start, len);
            }
        }
    }

    #[test]
    fn a_row_written_either_way_holds_what_ordinary_stores_write() {
        let from: Vec<u8> = (0..=255).cycle().take(8192).collect();
        for pass in [0, usize::MAX] {
            each_row(|start, len| {
                let mut to = vec![0xEEu8; 8192 + 32];
                RowWriter::for_pass(pass)
                    .write(&mut to[start..start + len], &from[start..start + len]);
                let mut expected = vec![0xEEu8; 8192 + 32];
                expected[start..start + len].copy_from_slice(&from[start..start + len]);
                assert_eq!(to, expected, "a row of {len} from {start}, a pass of {pass}");
            });
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn a_pass_larger_than_half_the_cache_skips_it_and_a_small_one_does_not() {
        assert!(RowWriter::for_pass(usize::MAX).streams());
        if let Some(cache) = cache() {
            assert!(cache >= 64 * 1024, "a last-level cache of {cache} bytes");
            assert!(!RowWriter::for_pass(cache / 2).streams());
            assert!(RowWriter::for_pass(cache / 2 + 1).streams());
        }
    }

    #[test]
    #[should_panic(expected = "another length")]
    fn a_row_of_another_length_is_refused() {
        RowWriter::for_pass(0).write(&mut [0u8; 2], &[1u8; 3]);
    }
}
