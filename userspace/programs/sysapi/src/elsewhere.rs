// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What this crate offers on macOS and Windows: the few calls that DukUI
//! makes to preview an app on a developer's computer (ADR 1246), under
//! the names they have on Dukovo. Everything else is Dukovo's and
//! Linux's alone, so a program that needs it does not build here.

/// Memory: rows written for another program to read.
#[path = "memory"]
pub mod memory {
    pub mod rows;
}

/// Time: the monotonic clock.
pub mod time {
    use std::sync::LazyLock;
    use std::time::Instant;

    /// The monotonic clock in nanoseconds since this process first asked
    /// for it. Two readings of one process compare, which is all that a
    /// frame's planning asks of it.
    #[must_use]
    pub fn monotonic_ns() -> u64 {
        static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);
        // 2^64 nanoseconds are 584 years.
        u64::try_from(STARTED.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_monotonic_clock_goes_forward() {
            let before = super::monotonic_ns();
            std::thread::sleep(std::time::Duration::from_millis(2));
            assert!(super::monotonic_ns() >= before + 2_000_000);
        }
    }
}

/// Random bytes from the system's generator.
pub mod random {
    use std::io;

    /// Fills `bytes` with random bytes.
    ///
    /// # Errors
    ///
    /// What the system's generator fails with, which one that is set up
    /// does not.
    pub fn fill(bytes: &mut [u8]) -> io::Result<()> {
        getrandom::fill(bytes).map_err(io::Error::from)
    }

    /// `N` random bytes.
    ///
    /// # Errors
    ///
    /// As [`fill`]'s.
    pub fn bytes<const N: usize>() -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        fill(&mut bytes)?;
        Ok(bytes)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn two_draws_differ() {
            assert_ne!(super::bytes::<32>().unwrap(), super::bytes::<32>().unwrap());
        }
    }
}
