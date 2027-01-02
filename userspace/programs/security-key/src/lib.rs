// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Security keys on USB: CTAP2 over HID, with PINs and the secrets a key
//! derives.

#![forbid(unsafe_code)]

pub mod authdata;
pub mod cbor;
pub mod ctap;
pub mod device;
pub mod hid;
pub mod pin;

/// Fills `bytes` with random ones from the kernel.
fn random(bytes: &mut [u8]) -> Result<(), Error> {
    getrandom::fill(bytes).map_err(|err| Error::Device(std::io::Error::other(err.to_string())))
}

/// Why a key did not do what was asked. Its words, by `Display`, are for
/// the person whose key it is.
#[derive(Debug)]
pub enum Error {
    /// It could not be reached, or was unplugged.
    Device(std::io::Error),
    /// It answered what no key may.
    Answer,
    /// A key that speaks only the protocol from before CTAP2 (U2F).
    TooOld,
    /// It stayed busy with somebody else.
    Busy,
    /// It refused to carry a message, with this CTAPHID error.
    Transport(u8),
    /// It gave no answer in time.
    Timeout,
    /// Whoever asked does not want the answer any more.
    Cancelled,
    /// Nobody touched it in time.
    NoTouch,
    /// The person, or the key's own rules, said no.
    Refused,
    /// A PIN that no key takes: too short or too long.
    PinLength,
    /// A new PIN with fewer characters than this key wants.
    PinShort(usize),
    /// A new PIN that the key's own rules refuse, or an old one that they no
    /// longer accept.
    PinPolicy,
    /// A wrong PIN, and how many tries are left, if the key said.
    WrongPin(Option<u8>),
    /// Too many wrong PINs in a row: none is taken until it is plugged in
    /// again.
    PinReplug,
    /// Its PIN is blocked for good.
    PinBlocked,
    /// A PIN must be given.
    PinNeeded,
    /// It has no PIN.
    PinNotSet,
    /// It has a PIN already.
    PinAlreadySet,
    /// Its PIN must be changed before it is used.
    PinChangeNeeded,
    /// The finger was not recognized.
    Fingerprint,
    /// Its fingerprint reader gave up.
    FingerprintBlocked,
    /// It holds none of the credentials asked for.
    NoCredential,
    /// It holds one of the credentials it was not to hold.
    AlreadyRegistered,
    /// It has no room for another credential.
    Full,
    /// It derives no secrets (`hmac-secret`).
    NoSecrets,
    /// It cannot do what was asked.
    Unsupported,
    /// More than the key takes in one message.
    TooLarge,
    /// Another CTAP2 status, by its number.
    Status(u8),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Device(err) => {
                write!(f, "The security key cannot be reached ({err}). Plug it in again and retry.")
            }
            Error::Transport(code) => write!(
                f,
                "The security key did not take the message (error {code}). Plug it in again \
                 and retry."
            ),
            Error::PinShort(shortest) => {
                write!(f, "This security key wants a PIN of at least {shortest} characters.")
            }
            Error::WrongPin(Some(tries)) if *tries > 1 => {
                write!(f, "That PIN is wrong. {tries} tries are left.")
            }
            Error::Status(status) => write!(
                f,
                "The security key reported error 0x{status:02x}. Plug it in again and retry."
            ),
            other => f.write_str(other.words()),
        }
    }
}

impl Error {
    /// The words for what needs no number.
    fn words(&self) -> &'static str {
        match self {
            // `Display` has words of its own for these.
            Error::Device(_) | Error::Transport(_) | Error::Status(_) | Error::PinShort(_) => "",
            Error::Answer => {
                "The security key gave an answer that makes no sense. Plug it in again and retry."
            }
            Error::TooOld => "This security key is too old. Use one that supports FIDO2.",
            Error::Busy => "The security key is busy. Close what else is using it and retry.",
            Error::Timeout => "The security key did not answer. Plug it in again and retry.",
            Error::Cancelled => "Stopped before the security key answered.",
            Error::NoTouch => "The security key was not touched in time. Retry and touch it.",
            Error::Refused => "The security key refused. Retry and touch it when it blinks.",
            Error::PinLength => "A PIN is 4 to 63 characters long. Enter one that is.",
            Error::PinPolicy => "The security key does not accept that PIN. Choose another.",
            Error::WrongPin(Some(1)) => {
                "That PIN is wrong. One try is left: another wrong PIN blocks the key for good."
            }
            Error::WrongPin(_) => "That PIN is wrong. Try again.",
            Error::PinReplug => {
                "Too many wrong PINs. Unplug the security key, plug it in again and retry."
            }
            Error::PinBlocked => {
                "The PIN of this security key is blocked for good. Only a reset of the key, \
                 which erases it, unblocks it."
            }
            Error::PinNeeded => "Give the PIN of the security key.",
            Error::PinNotSet => "This security key has no PIN. Set one with: security-key pin",
            Error::PinAlreadySet => {
                "This security key has a PIN already. Change it with: security-key pin"
            }
            Error::PinChangeNeeded => {
                "This security key wants a new PIN. Change it with: security-key pin"
            }
            Error::Fingerprint => "The fingerprint was not recognized. Retry, or use the PIN.",
            Error::FingerprintBlocked => "The fingerprint reader is blocked. Use the PIN.",
            Error::NoCredential => {
                "This security key is not registered here. Use another key, or your password."
            }
            Error::AlreadyRegistered => "This security key is registered already.",
            Error::Full => "The security key is full. Use another key.",
            Error::NoSecrets => "This security key cannot unlock disks. Use another key.",
            Error::Unsupported => "This security key cannot do that. Use another key.",
            Error::TooLarge => "The request is too large for this security key. Use another key.",
        }
    }
}

impl std::error::Error for Error {}
