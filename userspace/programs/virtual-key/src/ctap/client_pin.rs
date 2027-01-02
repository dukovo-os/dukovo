// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! authenticatorClientPIN (CTAP 2.1, 6.5): the PIN, its 8 tries of which 3
//! in a row need the key pulled out, and the tokens that prove it was given.

use p256::PublicKey;
use zeroize::Zeroizing;

use super::{Authenticator, Stop, bytes, integer, optional, required, status, text};
use crate::cbor::{Value, numbered};
use crate::crypto::{self, Shared};

const RETRIES: u8 = 8;
/// Wrong PINs in a row after which only a new power-up helps.
const IN_A_ROW: u8 = 3;
/// What a new PIN is filled up to with zeroes.
const PADDED: usize = 64;
/// The shortest PIN, in characters.
const SHORTEST: usize = 4;

/// The permissions of a token: to make a credential, to assert one.
pub const MAKE: u8 = 0x01;
pub const ASSERT: u8 = 0x02;

/// A token not used within this many milliseconds dies, and each dies after
/// the second number (CTAP 2.1, 6.5.5.7).
const FIRST_USE_WITHIN: u64 = 30_000;
const LIVES: u64 = 600_000;

/// What the key stores of its PIN.
pub struct Pin {
    /// The left half of the PIN's SHA-256.
    hash: Option<Zeroizing<[u8; 16]>>,
    retries: u8,
    wrong_in_a_row: u8,
}

impl Pin {
    pub fn new(pin: Option<&str>) -> Pin {
        Pin { hash: pin.map(|pin| hash_of(pin.as_bytes())), retries: RETRIES, wrong_in_a_row: 0 }
    }

    pub fn is_set(&self) -> bool {
        self.hash.is_some()
    }

    pub fn power_lost(&mut self) {
        self.wrong_in_a_row = 0;
    }
}

fn hash_of(pin: &[u8]) -> Zeroizing<[u8; 16]> {
    let whole = Zeroizing::new(crypto::sha256(&[pin]));
    let mut left = Zeroizing::new([0; 16]);
    left.copy_from_slice(&whole[..16]);
    left
}

/// A pinUvAuthToken.
pub struct Token {
    secret: Zeroizing<[u8; 32]>,
    protocol: u8,
    permissions: u8,
    /// The relying party it is for: named when it was asked for, or else the
    /// first it was used for.
    rp_id: Option<String>,
    age: u64,
    used: bool,
}

impl Token {
    pub fn lives_on(&mut self, ms: u64) -> bool {
        self.age = self.age.saturating_add(ms);
        self.age < if self.used { LIVES } else { FIRST_USE_WITHIN }
    }
}

impl Authenticator {
    pub(super) fn client_pin(&mut self, parameters: &Value) -> Result<Option<Value>, Stop> {
        let subcommand = integer(required(parameters, 2)?)?;
        let protocol = match subcommand {
            // Asking for tries needs no protocol.
            1 | 7 => 0,
            _ => self.protocol(parameters, 1)?,
        };
        Ok(match subcommand {
            1 => Some(numbered([
                (3, Value::Integer(self.pin.retries.into())),
                (4, Value::Bool(self.pin.wrong_in_a_row >= IN_A_ROW)),
            ])),
            2 => Some(numbered([(1, self.key_agreement())])),
            3 => {
                self.set_pin(protocol, parameters)?;
                None
            }
            4 => {
                self.change_pin(protocol, parameters)?;
                None
            }
            5 | 9 => Some(numbered([(2, self.pin_token(protocol, parameters, subcommand == 9)?)])),
            // Tries of the built-in verification, which this key lacks.
            7 => Some(numbered([(5, Value::Integer(0))])),
            _ => return Err(status::INVALID_SUBCOMMAND.into()),
        })
    }

    /// The key's public point, as a COSE key.
    fn key_agreement(&self) -> Value {
        let (x, y) = crypto::coordinates(&self.agreement.public_key());
        // EC2, ECDH-ES+HKDF-256, P-256.
        numbered([
            (1, Value::Integer(2)),
            (3, Value::Integer(-25)),
            (-1, Value::Integer(1)),
            (-2, Value::bytes(&x)),
            (-3, Value::bytes(&y)),
        ])
    }

    /// The secret shared with the platform whose COSE key is `theirs`.
    pub(super) fn shared(&self, protocol: u8, theirs: &Value) -> Result<Shared, Stop> {
        if integer(required(theirs, 1)?)? != 2 || integer(required(theirs, -1)?)? != 1 {
            return Err(status::INVALID_PARAMETER.into());
        }
        let x = bytes(required(theirs, -2)?)?;
        let y = bytes(required(theirs, -3)?)?;
        if x.len() != 32 || y.len() != 32 {
            return Err(status::INVALID_PARAMETER.into());
        }
        let point = [&[4][..], x, y].concat();
        let theirs = PublicKey::from_sec1_bytes(&point)
            .map_err(|_| Stop::Status(status::INVALID_PARAMETER))?;
        Ok(Shared::new(protocol, &crypto::agreed(&self.agreement, &theirs)))
    }

    fn set_pin(&mut self, protocol: u8, parameters: &Value) -> Result<(), Stop> {
        let theirs = required(parameters, 3)?;
        let sent = bytes(required(parameters, 5)?)?;
        let proof = bytes(required(parameters, 4)?)?;
        // A PIN that is there is changed, never set over.
        if self.pin.is_set() {
            return Err(status::PIN_AUTH_INVALID.into());
        }
        let shared = self.shared(protocol, theirs)?;
        if !shared.verify(sent, proof) {
            return Err(status::PIN_AUTH_INVALID.into());
        }
        self.pin.hash = Some(new_pin(&shared, sent)?);
        self.pin.retries = RETRIES;
        Ok(())
    }

    fn change_pin(&mut self, protocol: u8, parameters: &Value) -> Result<(), Stop> {
        let theirs = required(parameters, 3)?;
        let proof = bytes(required(parameters, 4)?)?;
        let sent = bytes(required(parameters, 5)?)?;
        let old = bytes(required(parameters, 6)?)?;
        self.pin_may_be_tried()?;
        let shared = self.shared(protocol, theirs)?;
        if !shared.verify(&[sent, old].concat(), proof) {
            return Err(status::PIN_AUTH_INVALID.into());
        }
        self.try_pin(&shared, old)?;
        self.pin.hash = Some(new_pin(&shared, sent)?);
        self.token = None;
        Ok(())
    }

    fn pin_may_be_tried(&self) -> Result<(), Stop> {
        if !self.pin.is_set() {
            Err(status::PIN_NOT_SET.into())
        } else if self.pin.retries == 0 {
            Err(status::PIN_BLOCKED.into())
        } else if self.pin.wrong_in_a_row >= IN_A_ROW {
            Err(status::PIN_AUTH_BLOCKED.into())
        } else {
            Ok(())
        }
    }

    /// Spends a try on the encrypted PIN hash `sent`, and gives all tries
    /// back when it is right.
    fn try_pin(&mut self, shared: &Shared, sent: &[u8]) -> Result<(), Stop> {
        self.pin_may_be_tried()?;
        self.pin.retries -= 1;
        let given = shared.decrypt(sent);
        let right = match (&given, &self.pin.hash) {
            (Some(given), Some(hash)) => crypto::same(given, &**hash),
            _ => false,
        };
        if right {
            self.pin.retries = RETRIES;
            self.pin.wrong_in_a_row = 0;
            return Ok(());
        }
        self.agreement = crypto::new_key();
        self.pin.wrong_in_a_row += 1;
        Err(Stop::Status(if self.pin.retries == 0 {
            status::PIN_BLOCKED
        } else if self.pin.wrong_in_a_row >= IN_A_ROW {
            status::PIN_AUTH_BLOCKED
        } else {
            status::PIN_INVALID
        }))
    }

    /// getPinToken and getPinUvAuthTokenUsingPinWithPermissions: the token,
    /// encrypted.
    fn pin_token(
        &mut self,
        protocol: u8,
        parameters: &Value,
        with_permissions: bool,
    ) -> Result<Value, Stop> {
        let theirs = required(parameters, 3)?;
        let sent = bytes(required(parameters, 6)?)?;
        let (permissions, rp_id) = if with_permissions {
            permissions(parameters)?
        } else if optional(parameters, 9).is_some() || optional(parameters, 10).is_some() {
            return Err(status::INVALID_PARAMETER.into());
        } else {
            (MAKE | ASSERT, None)
        };
        self.pin_may_be_tried()?;
        let shared = self.shared(protocol, theirs)?;
        self.try_pin(&shared, sent)?;
        let secret = Zeroizing::new(crypto::random::<32>());
        let encrypted = shared.encrypt(&*secret).ok_or(status::INVALID_PARAMETER)?;
        self.token = Some(Token { secret, protocol, permissions, rp_id, age: 0, used: false });
        Ok(Value::Bytes(encrypted))
    }

    /// Checks that `proof` of `message` was made with the token, and that the
    /// token allows `permission` at `rp_id`.
    pub(super) fn check_token(
        &mut self,
        protocol: u8,
        message: &[u8],
        proof: &[u8],
        permission: u8,
        rp_id: &str,
    ) -> Result<(), Stop> {
        let refused = Stop::Status(status::PIN_AUTH_INVALID);
        let Some(token) = &mut self.token else { return Err(refused) };
        if token.protocol != protocol
            || !crypto::verify(protocol, &*token.secret, message, proof)
            || token.permissions & permission == 0
            || token.rp_id.as_deref().is_some_and(|bound| bound != rp_id)
        {
            return Err(refused);
        }
        token.rp_id = Some(rp_id.to_string());
        token.used = true;
        Ok(())
    }

    /// A touch was spent with the token: it allows nothing more.
    pub(super) fn use_up_token(&mut self) {
        if let Some(token) = &mut self.token {
            token.permissions = 0;
        }
    }

    /// A request with an empty proof asks which key the person means: a touch
    /// answers, with whether this one has a PIN.
    pub(super) fn empty_proof(&self, touched: bool) -> Stop {
        if !touched {
            Stop::Touch
        } else if self.pin.is_set() {
            Stop::Status(status::PIN_INVALID)
        } else {
            Stop::Status(status::PIN_NOT_SET)
        }
    }
}

/// The permissions and relying party a request asks a token for.
fn permissions(parameters: &Value) -> Result<(u8, Option<String>), Stop> {
    let asked = integer(required(parameters, 9)?)?;
    if asked <= 0 {
        return Err(status::INVALID_PARAMETER.into());
    }
    if asked & !i64::from(MAKE | ASSERT) != 0 {
        return Err(status::UNAUTHORIZED_PERMISSION.into());
    }
    // Both permissions this key knows are for one relying party.
    let rp_id = text(required(parameters, 10)?)?;
    Ok((u8::try_from(asked).unwrap_or(0), Some(rp_id.to_string())))
}

/// The hash of the new PIN in `sent`.
fn new_pin(shared: &Shared, sent: &[u8]) -> Result<Zeroizing<[u8; 16]>, Stop> {
    let padded = shared.decrypt(sent).filter(|plain| plain.len() == PADDED);
    let padded = padded.ok_or(status::INVALID_PARAMETER)?;
    let length = padded.iter().position(|&byte| byte == 0);
    let pin = length.and_then(|length| core::str::from_utf8(&padded[..length]).ok());
    match pin {
        Some(pin) if pin.chars().count() >= SHORTEST => Ok(hash_of(pin.as_bytes())),
        _ => Err(status::PIN_POLICY_VIOLATION.into()),
    }
}
