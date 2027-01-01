// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tokens in the header of the system disk's volume (ADR 0979): JSON
//! that LUKS2 keeps room for, which cryptsetup on Linux keeps and shows.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use slots::Slot;
use tpm2::Digest;
use tpm2::seal::Sealed;

/// The registers a secret is sealed to (ADR 0979): the programs that the
/// firmware and the boot manager started, Secure Boot's state and keys, and
/// what the startup image measured of itself and of how it was asked to
/// start.
pub const REGISTERS: [u32; 3] = [4, 7, 11];

/// What those registers hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Values(pub [Digest; REGISTERS.len()]);

/// Which root the volume holds, and how the start asks for its passphrase:
/// the settings are on the root itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Root {
    /// The UUID of the Btrfs, as `root=UUID=` names it.
    pub uuid: String,
    /// The keyboard's layout, as `/system/settings/keyboard` has it; empty
    /// for the default.
    pub layout: String,
    /// The console's text size, as `accessibility.toml` has it; empty for
    /// the default.
    pub text_size: String,
    /// Whether its colors were those of high contrast.
    pub high_contrast: bool,
    /// Whether the screen reader was on.
    pub speech: bool,
}

/// A secret that the TPM gives back when a slot starts as it did before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret {
    /// The keyslot it opens.
    pub keyslot: u32,
    /// The slot it was sealed for.
    pub slot: Slot,
    /// What the registers must hold.
    pub values: Values,
    /// What only the TPM opens.
    pub sealed: Sealed,
    /// The salt of its PIN, if it asks for one ([`crate::machine::pin_proof`]).
    pub pin_salt: Option<[u8; 16]>,
}

/// A token of the system disk's volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// What the volume is.
    Root(Root),
    /// The keyslot the recovery key opens.
    Recovery(u32),
    /// The keyslot the machine's own key opens ([`crate::machine`]).
    Machine(u32),
    /// A secret of the TPM's, and its keyslot.
    Tpm(Box<Secret>),
}

/// The longest layout's or text size's name that is taken from a header.
const LONGEST_NAME: usize = 64;

/// A name of a setting from a header, which ends up on a screen and in a
/// search among the names there are.
fn name(value: &Value, field: &str) -> String {
    let name = value.get(field).and_then(Value::as_str).unwrap_or_default();
    let fine = name.len() <= LONGEST_NAME
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_ ().".contains(c));
    if fine { name.to_owned() } else { String::new() }
}

/// Whether `text` is a UUID in lowercase.
fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte),
        })
}

fn hex(bytes: &[u8]) -> String {
    let digit = |half: u8| char::from(b"0123456789abcdef"[usize::from(half)]);
    bytes.iter().flat_map(|byte| [digit(byte >> 4), digit(byte & 15)]).collect()
}

fn from_hex(text: &str) -> Option<Digest> {
    let digits: Option<Vec<u8>> =
        text.chars().map(|c| c.to_digit(16).map(|digit| digit as u8)).collect();
    let digits: [u8; 64] = digits?.try_into().ok()?;
    Some(std::array::from_fn(|i| digits[2 * i] << 4 | digits[2 * i + 1]))
}

/// The one keyslot a token names.
fn keyslot(value: &Value) -> Option<u32> {
    let [one] = value.get("keyslots")?.as_array()?.as_slice() else { return None };
    one.as_str()?.parse().ok()
}

impl Token {
    /// Reads a token; `None` for one of another program, or one that is not
    /// as Dukovo writes it.
    #[must_use]
    pub fn read(value: &Value) -> Option<Token> {
        let flag = |field: &str| value.get(field).and_then(Value::as_bool).unwrap_or_default();
        match value.get("type")?.as_str()? {
            "dukovo-root" => {
                let uuid = value.get("root")?.as_str().filter(|uuid| is_uuid(uuid))?;
                Some(Token::Root(Root {
                    uuid: uuid.to_owned(),
                    layout: name(value, "layout"),
                    text_size: name(value, "text_size"),
                    high_contrast: flag("high_contrast"),
                    speech: flag("speech"),
                }))
            }
            "dukovo-recovery" => keyslot(value).map(Token::Recovery),
            "dukovo-machine" => keyslot(value).map(Token::Machine),
            "dukovo-tpm" => secret(value).map(|secret| Token::Tpm(Box::new(secret))),
            _ => None,
        }
    }

    /// The token as it is written.
    #[must_use]
    pub fn write(&self) -> Value {
        match self {
            Token::Root(root) => json!({
                "type": "dukovo-root",
                "keyslots": [],
                "root": root.uuid,
                "layout": root.layout,
                "text_size": root.text_size,
                "high_contrast": root.high_contrast,
                "speech": root.speech,
            }),
            Token::Recovery(keyslot) => {
                json!({ "type": "dukovo-recovery", "keyslots": [keyslot.to_string()] })
            }
            Token::Machine(keyslot) => {
                json!({ "type": "dukovo-machine", "keyslots": [keyslot.to_string()] })
            }
            Token::Tpm(secret) => {
                let values: serde_json::Map<String, Value> = REGISTERS
                    .iter()
                    .zip(&secret.values.0)
                    .map(|(number, value)| (number.to_string(), hex(value).into()))
                    .collect();
                let mut token = json!({
                    "type": "dukovo-tpm",
                    "keyslots": [secret.keyslot.to_string()],
                    "slot": secret.slot.letter(),
                    "values": values,
                    "public": BASE64.encode(&secret.sealed.public),
                    "private": BASE64.encode(&secret.sealed.private),
                    "storage": BASE64.encode(&secret.sealed.storage),
                });
                if let Some(salt) = secret.pin_salt {
                    token["pin_salt"] = BASE64.encode(salt).into();
                }
                token
            }
        }
    }

    /// The keyslot it names, which no person types a passphrase for.
    #[must_use]
    pub fn keyslot(&self) -> Option<u32> {
        match self {
            Token::Root(_) => None,
            Token::Recovery(keyslot) | Token::Machine(keyslot) => Some(*keyslot),
            Token::Tpm(secret) => Some(secret.keyslot),
        }
    }
}

/// Reads a token of a sealed secret.
fn secret(value: &Value) -> Option<Secret> {
    let bytes = |field: &str| BASE64.decode(value.get(field)?.as_str()?).ok();
    let values = value.get("values")?;
    let mut read = Values([[0; 32]; REGISTERS.len()]);
    for (number, into) in REGISTERS.iter().zip(&mut read.0) {
        *into = from_hex(values.get(number.to_string())?.as_str()?)?;
    }
    let pin_salt = match value.get("pin_salt") {
        Some(_) => Some(bytes("pin_salt")?.try_into().ok()?),
        None => None,
    };
    Some(Secret {
        keyslot: keyslot(value)?,
        slot: Slot::named(value.get("slot")?.as_str()?)?,
        values: read,
        sealed: Sealed {
            public: bytes("public")?,
            private: bytes("private")?,
            storage: bytes("storage")?,
        },
        pin_salt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a";

    fn all() -> Vec<Token> {
        let secret = Secret {
            keyslot: 3,
            slot: Slot::B,
            values: Values([[1; 32], [0xfe; 32], [3; 32]]),
            sealed: Sealed { public: vec![1, 2], private: vec![3; 200], storage: vec![4; 34] },
            pin_salt: Some([9; 16]),
        };
        vec![
            Token::Root(Root {
                uuid: UUID.into(),
                layout: "de-latin1".into(),
                text_size: "larger".into(),
                high_contrast: true,
                speech: false,
            }),
            Token::Recovery(1),
            Token::Machine(31),
            Token::Tpm(Box::new(Secret { pin_salt: None, ..secret.clone() })),
            Token::Tpm(Box::new(secret)),
        ]
    }

    #[test]
    fn each_token_reads_back() {
        for token in all() {
            assert_eq!(Token::read(&token.write()), Some(token));
        }
    }

    /// Any field gone or of another form: no token, or one that says less.
    #[test]
    fn a_token_that_was_changed_does_no_harm() {
        for token in all() {
            let written = token.write();
            // That of a root's token names no keyslots is the header's own.
            let of_header = |field: &str| token.keyslot().is_none() && field == "keyslots";
            for field in written.as_object().unwrap().keys().filter(|field| !of_header(field)) {
                for other in [Value::Null, json!(7), json!("\u{1b}[2J"), json!([7]), json!({})] {
                    // No flag is the same as one that is not set.
                    if written[field] == false {
                        continue;
                    }
                    let mut changed = written.clone();
                    changed[field] = other;
                    let read = Token::read(&changed);
                    assert_ne!(read.as_ref(), Some(&token), "{field}");
                    if let Some(Token::Root(root)) = read {
                        assert!(root.uuid == UUID && !root.layout.contains('\u{1b}'));
                    }
                }
            }
        }
        let two = json!({ "type": "dukovo-machine", "keyslots": ["1", "2"] });
        assert_eq!(Token::read(&two), None);
        assert_eq!(Token::read(&json!({ "type": "systemd-tpm2", "keyslots": ["1"] })), None);
    }
}
