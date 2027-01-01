// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tokens in the header of the system disk's volume (ADR 0979): JSON
//! that LUKS2 keeps room for, which cryptsetup on Linux keeps and shows.
//! One of a key server (ADR 0983) is as Clevis writes it on Linux, and one
//! of a security key ([`crate::fido`]) as systemd does.

use std::net::{IpAddr, Ipv4Addr};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use key_server::Binding;
use netproto::cidr::Cidr;
use serde_json::{Value, json};
use slots::Slot;
use tpm2::Digest;
use tpm2::seal::Sealed;

use crate::fido::{self, Fido};

/// The registers a secret is sealed to (ADR 0979): the programs that the
/// firmware and the boot manager started, Secure Boot's state and keys, and
/// what the startup image measured of itself and of how it was asked to
/// start.
pub const REGISTERS: [u32; 3] = [4, 7, 11];

/// What those registers hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Values(pub [Digest; REGISTERS.len()]);

/// How the start reaches a key server (ADR 0983), as the settings on the
/// root say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// The card's hardware address, as `/kernel/class/net` shows it.
    pub card: String,
    /// The address it has and the router behind which the others are, or
    /// `None` to ask a DHCP server for them.
    pub address: Option<(Cidr, Option<Ipv4Addr>)>,
    /// The DNS servers it asks, besides those of the DHCP server.
    pub dns: Vec<IpAddr>,
}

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
    /// The network of a key server, once the disks have one.
    pub network: Option<Network>,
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
    /// The keyslot that a secret opens which a key server helps to have
    /// again.
    KeyServer(u32, Box<Binding>),
    /// The keyslot that a secret opens which a security key derives.
    SecurityKey(u32, Box<Fido>),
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

/// The most DNS servers that are taken from a header.
const MOST_DNS: usize = 4;

/// The network in a root's token.
fn network(value: &Value) -> Option<Network> {
    let text = |field: &str| value.get(field).and_then(Value::as_str);
    let card = text("card").filter(|card| {
        card.len() == 17 && card.bytes().all(|byte| byte == b':' || byte.is_ascii_hexdigit())
    })?;
    let address = match text("address")? {
        "dhcp" => None,
        address => {
            let router = text("router").map(str::parse).transpose().ok()?;
            Some((Cidr::parse(address)?, router))
        }
    };
    let dns = value.get("dns").and_then(Value::as_array).into_iter().flatten();
    let dns = dns.filter_map(|server| server.as_str()?.parse().ok()).take(MOST_DNS).collect();
    Some(Network { card: card.to_owned(), address, dns })
}

impl Network {
    fn write(&self) -> Value {
        let dns: Vec<String> = self.dns.iter().map(IpAddr::to_string).collect();
        let mut network = json!({ "card": self.card, "address": "dhcp", "dns": dns });
        if let Some((address, router)) = self.address {
            network["address"] = address.to_string().into();
            if let Some(router) = router {
                network["router"] = router.to_string().into();
            }
        }
        network
    }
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
                    network: value.get("network").and_then(network),
                }))
            }
            "dukovo-recovery" => keyslot(value).map(Token::Recovery),
            "dukovo-machine" => keyslot(value).map(Token::Machine),
            "dukovo-tpm" => secret(value).map(|secret| Token::Tpm(Box::new(secret))),
            "clevis" => {
                let binding = Binding::read(value).ok()??;
                Some(Token::KeyServer(keyslot(value)?, Box::new(binding)))
            }
            fido::TYPE => {
                let fido = Fido::read(value)?;
                Some(Token::SecurityKey(keyslot(value)?, Box::new(fido)))
            }
            _ => None,
        }
    }

    /// The token as it is written.
    #[must_use]
    pub fn write(&self) -> Value {
        match self {
            Token::Root(root) => {
                let mut token = json!({
                    "type": "dukovo-root",
                    "keyslots": [],
                    "root": root.uuid,
                    "layout": root.layout,
                    "text_size": root.text_size,
                    "high_contrast": root.high_contrast,
                    "speech": root.speech,
                });
                if let Some(network) = &root.network {
                    token["network"] = network.write();
                }
                token
            }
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
            Token::KeyServer(keyslot, binding) => binding.token(*keyslot),
            Token::SecurityKey(keyslot, fido) => fido.token(*keyslot),
        }
    }

    /// The keyslot it names, which no person types a passphrase for.
    #[must_use]
    pub fn keyslot(&self) -> Option<u32> {
        match self {
            Token::Root(_) => None,
            Token::Recovery(keyslot) | Token::Machine(keyslot) => Some(*keyslot),
            Token::Tpm(secret) => Some(secret.keyslot),
            Token::KeyServer(keyslot, _) | Token::SecurityKey(keyslot, _) => Some(*keyslot),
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
        let root = Root {
            uuid: UUID.into(),
            layout: "de-latin1".into(),
            text_size: "larger".into(),
            high_contrast: true,
            speech: false,
            network: None,
        };
        let network = |address| Network {
            card: "52:54:00:12:34:56".into(),
            address,
            dns: vec!["10.0.0.1".parse().unwrap(), "2001:db8::1".parse().unwrap()],
        };
        let fixed = (Cidr::parse("10.0.0.5/24").unwrap(), Some(Ipv4Addr::new(10, 0, 0, 1)));
        let routed = (Cidr::parse("10.0.0.5/24").unwrap(), None);
        let fido = Fido {
            credential: vec![5; 64],
            salt: [6; 32],
            pin: true,
            touch: true,
            finger: true,
            added: Some(1_798_761_600),
        };
        vec![
            Token::SecurityKey(4, Box::new(fido)),
            Token::Root(Root { network: Some(network(None)), ..root.clone() }),
            Token::Root(Root { network: Some(network(Some(fixed))), ..root.clone() }),
            Token::Root(Root { network: Some(network(Some(routed))), ..root.clone() }),
            Token::Root(root),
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
        let hostile = json!({ "card": "52:54:00:12:34:56", "address": "10.0.0.5/99" });
        assert_eq!(network(&hostile), None);
        let many = json!({ "card": "52:54:00:12:34:56", "address": "dhcp",
            "dns": ["x", "10.0.0.1", "10.0.0.2", "10.0.0.3", "10.0.0.4", "10.0.0.5"] });
        assert_eq!(network(&many).unwrap().dns.len(), MOST_DNS);
        let two = json!({ "type": "dukovo-machine", "keyslots": ["1", "2"] });
        assert_eq!(Token::read(&two), None);
        assert_eq!(Token::read(&json!({ "type": "systemd-tpm2", "keyslots": ["1"] })), None);
    }
}
