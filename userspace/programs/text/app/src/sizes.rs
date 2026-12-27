// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file's size leaves room for (design section 9): everything up to
//! [`LARGE`], no colors and checks by themselves above it, and only a part
//! of a file that is over [`HUGE`] or over a quarter of the free memory.

use std::fs;

/// The size from which a text is not colored and checked by itself.
pub const LARGE: u64 = dukui_code::LARGE as u64;

/// The size from which the person is asked which part to read.
pub const HUGE: u64 = 200_000_000;

/// How much of a file is read as its end or its beginning.
pub const PART: u64 = 20_000_000;

/// The letters in one line from which the editor says that the text is all
/// in one line.
pub const LONG_LINE: usize = 10_000;

/// Which part of a file is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    /// All of it, if it is not too large.
    #[default]
    Whole,
    /// The last [`PART`] bytes.
    End,
    /// The first [`PART`] bytes.
    Beginning,
    /// All of it, whatever its size.
    All,
}

/// A file of which the person is to say which part they want.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Huge {
    /// The file's size in bytes.
    pub size: u64,
    /// The memory that is free, where the system says so.
    pub free: Option<u64>,
}

impl Huge {
    /// About how many bytes of memory the whole text takes: a tenth more
    /// than the file, for where its lines and pieces are.
    #[must_use]
    pub fn needs(self) -> u64 {
        self.size.saturating_add(self.size / 10)
    }
}

/// Whether a file of `size` bytes is one to ask about, when `free` bytes of
/// memory are.
#[must_use]
pub fn huge(size: u64, free: Option<u64>) -> Option<Huge> {
    let is_huge = size > HUGE || size > LARGE && free.is_some_and(|free| size > free / 4);
    is_huge.then_some(Huge { size, free })
}

/// The bytes of memory that programs can still have.
#[must_use]
pub fn free_memory() -> Option<u64> {
    available(&fs::read_to_string("/proc/meminfo").ok()?)
}

/// The `MemAvailable` of proc_meminfo(5), which counts in KiB.
fn available(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let count: u64 = line.trim().strip_suffix(" kB")?.parse().ok()?;
    count.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    use super::{HUGE, LARGE, available, huge};

    #[test]
    fn a_file_is_asked_about_when_it_is_huge_or_the_memory_is_short() {
        assert_eq!(huge(HUGE, None), None);
        assert!(huge(HUGE + 1, Some(u64::MAX)).is_some());
        assert!(huge(LARGE + 4, Some(LARGE * 4)).is_some());
        assert_eq!(huge(LARGE, Some(0)), None, "a small file opens whatever is free");
        assert_eq!(huge(HUGE + 10, None).unwrap().needs(), 220_000_011);
    }

    #[test]
    fn free_memory_is_what_the_system_says_programs_can_have() {
        let says = "MemTotal:  16 kB\nMemFree:   1 kB\nMemAvailable:       3 kB\n";
        assert_eq!(available(says), Some(3072));
        assert_eq!(available("MemTotal: 16 kB\n"), None);
    }
}
