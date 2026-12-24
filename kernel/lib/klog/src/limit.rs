// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A limit on what one source writes to the log.

use radix_sync::SpinLock;

/// Lets [`Limit::LINES`] lines through in each [`Limit::WINDOW_NS`]:
/// Linux's limit on its own messages, so that a dying disk or controller
/// does not drown the log.
pub struct Limit {
    /// When the present window began, and how many lines it let through.
    window: SpinLock<(u64, u32)>,
}

impl Limit {
    /// The lines of one window.
    pub const LINES: u32 = 10;
    /// How long a window is.
    pub const WINDOW_NS: u64 = 5_000_000_000;

    /// A limit that let nothing through yet.
    pub const fn new() -> Limit {
        Limit { window: SpinLock::new((0, 0)) }
    }

    /// Whether a line may be written at `now_ns`, by any clock that only
    /// goes forward. It counts as written if so.
    pub fn take(&self, now_ns: u64) -> bool {
        let mut window = self.window.lock();
        if now_ns.saturating_sub(window.0) >= Limit::WINDOW_NS {
            *window = (now_ns, 0);
        }
        if window.1 >= Limit::LINES {
            return false;
        }
        window.1 += 1;
        true
    }
}

impl Default for Limit {
    fn default() -> Limit {
        Limit::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_lets_so_many_lines_through() {
        let limit = Limit::new();
        let let_through = |now: u64| (0..100).filter(|_| limit.take(now)).count();
        assert_eq!(let_through(1_000), Limit::LINES as usize);
        assert_eq!(let_through(Limit::WINDOW_NS - 1), 0);
        assert_eq!(let_through(Limit::WINDOW_NS + 1_000), Limit::LINES as usize);
    }
}
