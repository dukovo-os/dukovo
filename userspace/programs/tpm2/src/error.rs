// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why the TPM did not do something.

use std::{fmt, io};

/// Why the TPM did not do something.
#[derive(Debug)]
pub enum Error {
    /// The computer has no TPM that Dukovo uses.
    Absent,
    /// Another program held it all the while.
    Busy,
    /// The device failed.
    Io(io::Error),
    /// Its answer makes no sense.
    Answer,
    /// An answer of a session came without its proof, or with a wrong one:
    /// something between the TPM and the processor changes what they say.
    Forged,
    /// The storage key is not the one a secret was sealed under: another
    /// TPM, one that was cleared since, or something that plays it.
    OtherTpm,
    /// The registers are not as the secret asks.
    State,
    /// The PIN is wrong.
    Pin,
    /// Too many wrong PINs: it takes none for a while.
    LockedOut,
    /// Its owner has set a password, as another system may have.
    Owned,
    /// What was asked is turned off in it.
    Disabled,
    /// Any other answer but success: its response code (part 2, 6.6).
    Code(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Absent => "this computer has no TPM 2.0 that Dukovo uses",
            Error::Busy => "another program is using the TPM",
            Error::Io(err) => return write!(f, "the TPM cannot be reached: {err}"),
            Error::Answer => "the TPM gave an answer that makes no sense",
            Error::Forged => "an answer of the TPM was changed on its way",
            Error::OtherTpm => "the secret was sealed by another TPM, or the TPM was cleared since",
            Error::State => "the computer did not start as it did when the secret was sealed",
            Error::Pin => "the PIN is wrong",
            Error::LockedOut => "the TPM takes no PIN for now, after too many wrong ones",
            Error::Owned => "the TPM has an owner's password that another system set",
            Error::Disabled => "the TPM's owner or the firmware turned this off",
            Error::Code(code) => return write!(f, "the TPM refused, with code {code:#x}"),
        })
    }
}

impl std::error::Error for Error {}

/// Answers of the first format, numbered without the handle, session or
/// parameter they are about.
mod format_one {
    pub const AUTH_FAIL: u32 = 0x08e;
    pub const POLICY_FAIL: u32 = 0x09d;
    pub const BAD_AUTH: u32 = 0x0a2;
}

/// Answers of the older format.
mod format_zero {
    pub const DISABLED: u32 = 0x120;
    pub const PCR_CHANGED: u32 = 0x128;
    pub const LOCKOUT: u32 = 0x921;
}

/// Answers that say to send the command again: it yielded, tests itself,
/// spares its memory or had no time.
const AGAIN: [u32; 4] = [0x908, 0x90a, 0x920, 0x922];

/// That the TPM has not been started: the firmware and the kernel both
/// left it.
pub(crate) const INITIALIZE: u32 = 0x100;

/// Whether the response code `code` says to send the command again.
pub(crate) fn is_again(code: u32) -> bool {
    AGAIN.contains(&code)
}

impl Error {
    /// What the response code `code`, not success, means.
    pub(crate) fn from_code(code: u32) -> Error {
        // Format one (bit 7): the error is in the low six bits; bit 6 and
        // those above 7 say what it is about.
        if code & 0x80 != 0 {
            return match code & 0x0bf {
                format_one::AUTH_FAIL | format_one::BAD_AUTH => Error::Pin,
                format_one::POLICY_FAIL => Error::State,
                _ => Error::Code(code),
            };
        }
        match code {
            format_zero::LOCKOUT => Error::LockedOut,
            format_zero::PCR_CHANGED => Error::State,
            format_zero::DISABLED => Error::Disabled,
            _ => Error::Code(code),
        }
    }
}
