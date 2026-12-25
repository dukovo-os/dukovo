// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The first moments of a machine taken up from its snapshot. Its clock
//! stands where it stood when the snapshot was taken, and the kernel's
//! random numbers would go on as they do in every machine taken up from the
//! same snapshot. The kernel seeds them anew by itself where the hypervisor
//! says that this happened (ADR 1253); the seed is for one that does not.

use std::time::Duration;

use radix_abi::clock;
use radix_abi::errors::Kernel;
use radix_abi::startup::SLOT_CLOCK;
use sysapi::kernel::SYS;

use crate::exchange;
use crate::service::SOCKET;

/// The bytes of a seed: a whole key of the kernel's generator.
const SEED: usize = 32;

/// How long the service has to answer. It serves one request at a time, and
/// none takes it longer than a few system calls.
const ANSWER: Duration = Duration::from_secs(10);

/// What the machine is told as it is taken up.
#[derive(Debug, PartialEq, Eq)]
pub struct Awake {
    /// The time, in seconds since 1970.
    seconds: u64,
    /// Random bytes that no other machine is given.
    seed: [u8; SEED],
}

impl Awake {
    /// The two words of a command line or a request.
    ///
    /// # Errors
    ///
    /// The words that say which of them is wrong.
    pub fn parse(seconds: &str, seed: &str) -> Result<Awake, String> {
        let seconds =
            seconds.parse().map_err(|_| "SECONDS is a number of seconds since 1970".to_string())?;
        let wrong = || format!("SEED is {} hexadecimal digits", 2 * SEED);
        if seed.len() != 2 * SEED || !seed.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return Err(wrong());
        }
        let mut bytes = [0; SEED];
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&seed[2 * at..2 * at + 2], 16).map_err(|_| wrong())?;
        }
        Ok(Awake { seconds, seed: bytes })
    }

    /// Sets the clock and mixes the seed into the kernel's random numbers,
    /// which takes the clock's capability.
    ///
    /// # Errors
    ///
    /// If the kernel takes the time or the seed not.
    pub fn carry_out(&self) -> Result<(), String> {
        std::fs::write("/devices/urandom", self.seed)
            .map_err(|err| format!("/devices/urandom: {err}"))?;
        let ns = self.seconds.saturating_mul(1_000_000_000);
        clock::set(&SYS, SLOT_CLOCK, ns).map_err(|status| match Kernel::from_status(status) {
            Some(Kernel::InvalidArgument) => {
                format!("the clock takes no time before 1980 or from 2500: {}", self.seconds)
            }
            _ => "the kernel does not let the service set the clock".into(),
        })
    }
}

/// `machine-awake`: has the service set the clock and mix the seed in.
///
/// # Errors
///
/// If an argument is wrong, or the service cannot be asked or fails.
pub fn ask(seconds: &str, seed: &str) -> Result<(), String> {
    Awake::parse(seconds, seed)?;
    exchange::ask(SOCKET, &format!("awake {seconds} {seed}"), ANSWER).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_is_64_hexadecimal_digits() {
        let awake = Awake::parse("1790000000", &"0fA1".repeat(16)).unwrap();
        assert_eq!(awake.seconds, 1_790_000_000);
        assert_eq!(awake.seed[..4], [0x0f, 0xa1, 0x0f, 0xa1]);
        for wrong in ["", "00", &"0".repeat(63), &"0".repeat(65), &"+1".repeat(32), &"é".repeat(32)]
        {
            assert_eq!(
                Awake::parse("1790000000", wrong),
                Err("SEED is 64 hexadecimal digits".into()),
                "{wrong}"
            );
        }
    }

    #[test]
    fn the_time_is_whole_seconds() {
        for wrong in ["", "-1", "1.5", "now"] {
            let why = Awake::parse(wrong, &"00".repeat(32)).unwrap_err();
            assert!(why.starts_with("SECONDS is"), "{wrong}: {why}");
        }
    }
}
