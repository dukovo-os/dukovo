// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long the machine is given for what its start still has to do. QEMU
//! emulates the processor where the developer's computer has none of the
//! kind, and everything takes about ten times as long there. How long the
//! start has taken so far says which of the two it is.

use std::time::Duration;

/// Where the kernel says how long it has run (radix-proc(5)).
const UPTIME: &str = "/processes/uptime";

/// How many times as long as the system has been up it is given.
const TIMES: u32 = 4;

/// The most it is given: `dukovo` gives a whole first start 20 minutes on
/// an emulated processor.
const MOST: Duration = Duration::from_mins(15);

/// How long to wait for what takes a virtual machine less than `least`.
pub fn at_least(least: Duration) -> Duration {
    let text = std::fs::read_to_string(UPTIME).unwrap_or_default();
    given(least, up_in(&text).unwrap_or_default())
}

/// What a system that has been up for `up` is given.
fn given(least: Duration, up: Duration) -> Duration {
    (up * TIMES).clamp(least, MOST)
}

/// How long the system has been up, in the kernel's words.
fn up_in(text: &str) -> Option<Duration> {
    let ns = text.lines().find_map(|line| line.strip_prefix("uptime_ns: "))?;
    ns.trim().parse().ok().map(Duration::from_nanos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_that_took_long_is_given_longer() {
        let least = Duration::from_secs(120);
        let given = |up| given(least, Duration::from_secs(up)).as_secs();
        assert_eq!(given(9), 120, "a virtual machine");
        assert_eq!(given(90), 360, "an emulated processor");
        assert_eq!(given(86_400), 900, "a machine that has run for a day");
    }

    #[test]
    fn the_time_up_is_the_kernels() {
        assert_eq!(up_in("uptime_ns: 7200000000000\n"), Some(Duration::from_secs(7200)));
        assert_eq!(up_in(""), None);
    }
}
