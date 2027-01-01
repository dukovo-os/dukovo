// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why something was not done: the word for the program that asked, and the
//! sentence for the person. What a key or a card did is said in the words of
//! its crate.

use keysd::protocol::{No, Request, Why};
use security_key::Error as KeyError;
use smart_card::Error as CardError;

pub const LAST_TRY_OF_KEY: &str = "One PIN try is left. Type the PIN carefully: a wrong one \
                                   blocks the security key for good.";
pub const LOCKED: &str = "The card is locked. Unlock it with: security-key unlock";
pub const EACH_TIME: &str = "This key of the card wants the PIN each time. Enter it and retry.";
pub const IN_USE: &str =
    "Somebody else has this card unlocked. Take it out and put it back to use it.";
pub const NO_SUCH_KEY: &str = "No card with this key is in a reader. Put the card in and retry.";
pub const NOT_HERE: &str = "Security keys and smart cards work only for the person at this \
                            computer. Sign in at its screen or console and retry.";
pub const SYSTEM_ONLY: &str = "Only the system itself may ask for this.";
pub const SEVERAL_KEYS: &str =
    "More than one security key is plugged in. Leave only the one you want to use and retry.";
pub const SEVERAL_CARDS: &str =
    "More than one card is plugged in. Leave only the one you want to use and retry.";
pub const NO_CARD: &str = "There is no smart card in this computer. Put your card in and retry.";
pub const NOT_PLUGGED_IN: &str = "No security key was plugged in in time. Plug yours in and retry.";
pub const NOT_REGISTERED: &str =
    "No security key that is plugged in is registered here. Use another key, or your password.";
pub const NO_SUCH_DEVICE: &str =
    "No security key or card reader has that name. See them with: security-key";
pub const CARD_HAS_PIN: &str =
    "A smart card comes with a PIN. Change it with: security-key pin, and give the old one first.";
pub const BUSY: &str = "It is busy with another request. Wait for that to end and retry.";
pub const TOO_MANY: &str =
    "Too many programs use security keys and smart cards at once. Close one and retry.";
pub const TOO_LONG: &str = "The security key took too long. Unplug it, plug it in again and retry.";
pub const MALFORMED: &str = "The program asked for something that keysd does not know.";

/// What `err` of a security key says of `request`, or of a question that is
/// no request's.
pub fn key(err: &KeyError, request: Option<&Request>) -> No {
    let sets_pin = matches!(request, Some(Request::SetPin { .. } | Request::ChangePin { .. }));
    let why = match err {
        // The new one may be meant: another try of the old one is no help.
        KeyError::PinLength if sets_pin => Why::Failed,
        KeyError::WrongPin(_) | KeyError::PinLength => Why::PinWrong,
        KeyError::PinReplug | KeyError::PinBlocked => Why::PinBlocked,
        KeyError::PinNotSet | KeyError::PinChangeNeeded => Why::PinUnset,
        // A finger that the key does not take leaves the PIN.
        KeyError::PinNeeded | KeyError::Fingerprint | KeyError::FingerprintBlocked => {
            Why::PinNeeded
        }
        KeyError::NoCredential => Why::Absent,
        KeyError::AlreadyRegistered => Why::Registered,
        KeyError::NoTouch => Why::Timeout,
        KeyError::Busy => Why::Busy,
        KeyError::Cancelled => return No::new(Why::Timeout, TOO_LONG),
        _ => Why::Failed,
    };
    No::new(why, err)
}

/// What `err` of a smart card says of a request that `sets_pin` or not.
pub fn card(err: &CardError, sets_pin: bool) -> No {
    let why = match err {
        CardError::PinShape if sets_pin => Why::Failed,
        CardError::PinWrong(_) | CardError::PinShape | CardError::LastTry => Why::PinWrong,
        CardError::PinBlocked => Why::PinBlocked,
        CardError::PinNeeded => Why::PinNeeded,
        CardError::NoCard | CardError::Removed | CardError::Unplugged | CardError::NotFound => {
            Why::Absent
        }
        _ => Why::Failed,
    };
    No::new(why, err)
}
