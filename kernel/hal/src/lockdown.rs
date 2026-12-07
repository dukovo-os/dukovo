// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lockdown under Secure Boot (ADR 0968): while the firmware checks what it
//! starts, the kernel keeps anyone, root included, from changing the
//! running kernel, as Linux's lockdown does at its integrity level.
//!
//! The architecture raises it at boot, before the kernel reads its command
//! line: from the startup stub's tag in the boot information, which says
//! Secure Boot is on or that the stub could not read it (taken as on), and
//! again once the firmware's runtime services work, from the firmware's
//! own `SecureBoot`. It is never lowered. Under it the command line's
//! flags that weaken the kernel are ignored ([`crate::cmdline`]), and Spark
//! gives device cards only to the system's own drivers, reading
//! `/kernel/security/lockdown`.
//!
//! The log says why it is on (`Lockdown: on (integrity): Secure Boot is
//! on`) and names each flag it ignored (`Lockdown: ignored the flag
//! kdb`).

use core::fmt;
use core::sync::atomic::{AtomicU8, Ordering};

/// How locked down the kernel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lockdown {
    /// Nothing is refused: Secure Boot is off.
    Off,
    /// Nothing may change the running kernel: Linux's `integrity`.
    Integrity,
}

/// Why the kernel locked down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// The startup stub found Secure Boot on.
    SecureBoot = 1,
    /// The startup stub could not read whether Secure Boot is on.
    Unread = 2,
    /// The firmware's `SecureBoot` is 1, though the boot loader did not say
    /// so: GRUB, which gives no word of it.
    Firmware = 3,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Reason::SecureBoot => "Secure Boot is on",
            Reason::Unread => "the startup stub could not read whether Secure Boot is on",
            Reason::Firmware => "the firmware says Secure Boot is on",
        })
    }
}

/// The kernel's lockdown: 0 while it is off, otherwise the [`Reason`] it
/// was raised for. A number and not a reference: the first raise is made
/// before the kernel's image moves to its random place, and an address
/// taken then would point at the image's old one.
struct State(AtomicU8);

impl State {
    fn lockdown(&self) -> Lockdown {
        if self.0.load(Ordering::Relaxed) == 0 { Lockdown::Off } else { Lockdown::Integrity }
    }

    fn reason(&self) -> Option<Reason> {
        match self.0.load(Ordering::Relaxed) {
            1 => Some(Reason::SecureBoot),
            2 => Some(Reason::Unread),
            3 => Some(Reason::Firmware),
            _ => None,
        }
    }

    fn raise(&self, reason: Reason) {
        // The exchange fails only when lockdown is on already, which keeps
        // the reason it was first raised for.
        let _ = self.0.compare_exchange(0, reason as u8, Ordering::Relaxed, Ordering::Relaxed);
    }
}

static STATE: State = State(AtomicU8::new(0));

/// How locked down the kernel is now.
pub fn lockdown() -> Lockdown {
    STATE.lockdown()
}

/// Why the kernel is locked down, or `None` while it is not.
pub fn reason() -> Option<Reason> {
    STATE.reason()
}

/// Locks the kernel down for `reason`. A kernel locked down already keeps
/// the reason it was first raised for; nothing lowers it.
pub fn raise(reason: Reason) {
    STATE.raise(reason);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockdown_is_raised_once_and_keeps_its_first_reason() {
        let state = State(AtomicU8::new(0));
        assert_eq!((state.lockdown(), state.reason()), (Lockdown::Off, None));
        state.raise(Reason::Unread);
        state.raise(Reason::SecureBoot);
        assert_eq!((state.lockdown(), state.reason()), (Lockdown::Integrity, Some(Reason::Unread)));
    }

    #[test]
    fn each_reason_reads_back_as_itself() {
        for reason in [Reason::SecureBoot, Reason::Unread, Reason::Firmware] {
            let state = State(AtomicU8::new(0));
            state.raise(reason);
            assert_eq!(state.reason(), Some(reason));
        }
    }
}
