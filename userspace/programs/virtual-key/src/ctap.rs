// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The authenticator (CTAP 2.1, section 6): ES256 credentials that live in
//! their own IDs, `hmac-secret`, and a PIN. It keeps no resident
//! credentials and has no fingerprint reader, and it cannot be reset.

mod client_pin;
mod credential;

use p256::SecretKey;
use zeroize::Zeroizing;

use crate::cbor::{self, Value, named, numbered};
use crate::crypto;

pub use client_pin::Token;

/// The status bytes of CTAP 2.1, table of section 8.2.
pub mod status {
    pub const OK: u8 = 0x00;
    pub const INVALID_COMMAND: u8 = 0x01;
    pub const INVALID_PARAMETER: u8 = 0x02;
    pub const INVALID_LENGTH: u8 = 0x03;
    pub const CBOR_UNEXPECTED_TYPE: u8 = 0x11;
    pub const INVALID_CBOR: u8 = 0x12;
    pub const MISSING_PARAMETER: u8 = 0x14;
    pub const LIMIT_EXCEEDED: u8 = 0x15;
    pub const CREDENTIAL_EXCLUDED: u8 = 0x19;
    pub const UNSUPPORTED_ALGORITHM: u8 = 0x26;
    pub const UNSUPPORTED_OPTION: u8 = 0x2b;
    pub const INVALID_OPTION: u8 = 0x2c;
    pub const KEEPALIVE_CANCEL: u8 = 0x2d;
    pub const NO_CREDENTIALS: u8 = 0x2e;
    pub const USER_ACTION_TIMEOUT: u8 = 0x2f;
    pub const NOT_ALLOWED: u8 = 0x30;
    pub const PIN_INVALID: u8 = 0x31;
    pub const PIN_BLOCKED: u8 = 0x32;
    pub const PIN_AUTH_INVALID: u8 = 0x33;
    pub const PIN_AUTH_BLOCKED: u8 = 0x34;
    pub const PIN_NOT_SET: u8 = 0x35;
    pub const PUAT_REQUIRED: u8 = 0x36;
    pub const PIN_POLICY_VIOLATION: u8 = 0x37;
    pub const INVALID_SUBCOMMAND: u8 = 0x3e;
    pub const UNAUTHORIZED_PERMISSION: u8 = 0x40;
}

/// The identifier of this model of authenticator.
const AAGUID: [u8; 16] = *b"Dukovo virtual k";
/// The most credentials a list may name, and the longest of their IDs.
const LIST_MAX: usize = 8;
const ID_MAX: i64 = 128;

/// Why a command stops: with a status, or until a touch.
pub enum Stop {
    Status(u8),
    Touch,
}

impl From<u8> for Stop {
    fn from(status: u8) -> Stop {
        Stop::Status(status)
    }
}

/// What came of a request.
pub enum Outcome {
    /// The status byte, and for `OK` the answer's CBOR.
    Reply(Vec<u8>),
    /// It needs a touch: the request is to be run again with one.
    Touch,
}

pub struct Authenticator {
    protocols: &'static [u8],
    /// The key's own secrets, from which each credential's follow.
    secrets: credential::Secrets,
    counter: u32,
    pin: client_pin::Pin,
    /// The key agreement key, new at each power-up and wrong PIN.
    agreement: SecretKey,
    token: Option<Token>,
    /// Whether it says of none of its credentials that it has it before the
    /// PIN was given, as `credProtect`'s third level asks.
    hides: bool,
}

impl Authenticator {
    pub fn new(pin: Option<&str>, protocols: &'static [u8], hides: bool) -> Authenticator {
        Authenticator {
            protocols,
            secrets: credential::Secrets {
                encryption: Zeroizing::new(crypto::random()),
                proof: Zeroizing::new(crypto::random()),
                derivation: Zeroizing::new(crypto::random()),
            },
            counter: 0,
            pin: client_pin::Pin::new(pin),
            agreement: crypto::new_key(),
            token: None,
            hides,
        }
    }

    pub fn power_lost(&mut self) {
        self.pin.power_lost();
        self.agreement = crypto::new_key();
        self.token = None;
    }

    pub fn tick(&mut self, ms: u64) {
        if let Some(token) = &mut self.token
            && !token.lives_on(ms)
        {
            self.token = None;
        }
    }

    /// Runs `request`, a command byte and its parameters. `touched` says that
    /// a finger was on the key for it. Nothing is changed by a run that ends
    /// in [`Outcome::Touch`] that running it again would change twice.
    pub fn handle(&mut self, request: &[u8], touched: bool) -> Outcome {
        match self.command(request, touched) {
            Ok(answer) => {
                let mut reply = vec![status::OK];
                if let Some(answer) = answer {
                    reply.extend(cbor::encode(&answer));
                }
                Outcome::Reply(reply)
            }
            Err(Stop::Status(status)) => Outcome::Reply(vec![status]),
            Err(Stop::Touch) => Outcome::Touch,
        }
    }

    fn command(&mut self, request: &[u8], touched: bool) -> Result<Option<Value>, Stop> {
        let Some((&command, parameters)) = request.split_first() else {
            return Err(status::INVALID_LENGTH.into());
        };
        match command {
            0x01 => self.make_credential(&map(parameters)?, touched).map(Some),
            0x02 => self.get_assertion(&map(parameters)?, touched).map(Some),
            0x04 => nothing(parameters).map(|()| Some(self.info())),
            0x06 => self.client_pin(&map(parameters)?),
            // Reset and getNextAssertion: nothing here can be reset, and an
            // assertion is for one credential only.
            0x07 | 0x08 => Err(status::NOT_ALLOWED.into()),
            // Selection: a touch says that this is the key that is meant.
            0x0b => {
                nothing(parameters)?;
                if touched { Ok(None) } else { Err(Stop::Touch) }
            }
            _ => Err(status::INVALID_COMMAND.into()),
        }
    }

    /// authenticatorGetInfo.
    fn info(&self) -> Value {
        let texts = |texts: &[&str]| Value::Array(texts.iter().map(|t| Value::text(t)).collect());
        let options = named([
            ("rk", Value::Bool(false)),
            ("up", Value::Bool(true)),
            ("clientPin", Value::Bool(self.pin.is_set())),
            ("pinUvAuthToken", Value::Bool(true)),
        ]);
        let protocols = self.protocols.iter().map(|&p| Value::Integer(p.into())).collect();
        let es256 = named([("alg", Value::Integer(-7)), ("type", Value::text("public-key"))]);
        let extensions =
            if self.hides { &["credProtect", "hmac-secret"][..] } else { &["hmac-secret"] };
        numbered([
            (1, texts(&["FIDO_2_0", "FIDO_2_1"])),
            (2, texts(extensions)),
            (3, Value::bytes(&AAGUID)),
            (4, options),
            (5, Value::Integer(7609)),
            (6, Value::Array(protocols)),
            (7, Value::Integer(LIST_MAX as i64)),
            (8, Value::Integer(ID_MAX)),
            (9, texts(&["usb"])),
            (10, Value::Array(vec![es256])),
            // The shortest PIN, and the firmware's version.
            (13, Value::Integer(4)),
            (14, Value::Integer(1)),
        ])
    }

    /// The protocol a request names under `key`, if the key speaks it.
    fn protocol(&self, parameters: &Value, key: i64) -> Result<u8, Stop> {
        let named = integer(required(parameters, key)?)?;
        match u8::try_from(named) {
            Ok(protocol) if self.protocols.contains(&protocol) => Ok(protocol),
            _ => Err(status::INVALID_PARAMETER.into()),
        }
    }
}

/// The parameters of a command: one canonical map.
fn map(parameters: &[u8]) -> Result<Value, Stop> {
    match cbor::decode(parameters) {
        Some(value @ Value::Map(_)) => Ok(value),
        Some(_) => Err(status::CBOR_UNEXPECTED_TYPE.into()),
        None => Err(status::INVALID_CBOR.into()),
    }
}

fn nothing(parameters: &[u8]) -> Result<(), Stop> {
    if parameters.is_empty() { Ok(()) } else { Err(status::INVALID_LENGTH.into()) }
}

fn optional(map: &Value, key: i64) -> Option<&Value> {
    map.get(&Value::Integer(key))
}

fn required(map: &Value, key: i64) -> Result<&Value, Stop> {
    optional(map, key).ok_or(Stop::Status(status::MISSING_PARAMETER))
}

fn member<'a>(map: &'a Value, key: &str) -> Result<&'a Value, Stop> {
    map.get(&Value::text(key)).ok_or(Stop::Status(status::MISSING_PARAMETER))
}

fn wrong_type() -> Stop {
    Stop::Status(status::CBOR_UNEXPECTED_TYPE)
}

fn bytes(value: &Value) -> Result<&[u8], Stop> {
    match value {
        Value::Bytes(bytes) => Ok(bytes),
        _ => Err(wrong_type()),
    }
}

fn text(value: &Value) -> Result<&str, Stop> {
    match value {
        Value::Text(text) => Ok(text),
        _ => Err(wrong_type()),
    }
}

fn integer(value: &Value) -> Result<i64, Stop> {
    match value {
        Value::Integer(integer) => Ok(*integer),
        _ => Err(wrong_type()),
    }
}

fn array(value: &Value) -> Result<&[Value], Stop> {
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(wrong_type()),
    }
}
