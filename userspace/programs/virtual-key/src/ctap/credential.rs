// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! authenticatorMakeCredential and authenticatorGetAssertion (CTAP 2.1, 6.1
//! and 6.2), with the `hmac-secret` extension (12.5).
//!
//! No credential is stored. Its ID is its private key, encrypted under a
//! secret of this key's and bound to its relying party, so that an ID of
//! another key, another party or a changed one opens nothing.

use p256::SecretKey;
use zeroize::Zeroizing;

use super::client_pin::{ASSERT, MAKE};
use super::{
    AAGUID, Authenticator, LIST_MAX, Stop, array, bytes, integer, member, optional, required,
    status, text,
};
use crate::cbor::{self, Value, named, numbered};
use crate::{crypto, der};

const USER_PRESENT: u8 = 0x01;
const USER_VERIFIED: u8 = 0x04;
const ATTESTED: u8 = 0x40;
const EXTENSIONS: u8 = 0x80;

/// The first byte of a credential ID, which says how the rest is laid out:
/// an IV, the encrypted key, and a proof over these and the relying party.
const ID_VERSION: u8 = 1;
const ID_LENGTH: usize = 1 + 16 + 32 + 32;

pub struct Secrets {
    /// What credential IDs are encrypted under and proven with.
    pub encryption: Zeroizing<[u8; 32]>,
    pub proof: Zeroizing<[u8; 32]>,
    /// From which each credential's `hmac-secret` keys follow.
    pub derivation: Zeroizing<[u8; 32]>,
}

impl Secrets {
    fn wrap(&self, key: &SecretKey, rp_hash: &[u8; 32]) -> Vec<u8> {
        let iv = crypto::random::<16>();
        let scalar = Zeroizing::new(key.to_bytes());
        let encrypted =
            crypto::encrypt_cbc(&self.encryption, iv, &scalar).expect("a key is two whole blocks");
        let mut id = [&[ID_VERSION][..], &iv, &encrypted].concat();
        let proof = crypto::hmac(&*self.proof, &[&id, rp_hash]);
        id.extend(proof);
        id
    }

    /// The key in `id`, when this authenticator made it for this party.
    fn open(&self, id: &[u8], rp_hash: &[u8; 32]) -> Option<SecretKey> {
        if id.len() != ID_LENGTH || id[0] != ID_VERSION {
            return None;
        }
        let (body, proof) = id.split_at(ID_LENGTH - 32);
        if !crypto::same(&crypto::hmac(&*self.proof, &[body, rp_hash]), proof) {
            return None;
        }
        let iv = body[1..17].try_into().ok()?;
        let scalar = crypto::decrypt_cbc(&self.encryption, iv, &body[17..])?;
        SecretKey::from_slice(&scalar).ok()
    }

    /// The credential's `CredRandom`: one for a person who gave the PIN and
    /// another for a touch alone.
    fn credential_random(&self, id: &[u8], verified: bool) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(crypto::hmac(&*self.derivation, &[&[u8::from(verified)], id]))
    }
}

/// The first credential of a list of descriptors that is one of this key's
/// for this party, with its ID.
fn find_credential<'a>(
    secrets: &Secrets,
    list: Option<&'a Value>,
    rp_hash: &[u8; 32],
) -> Result<Option<(&'a [u8], SecretKey)>, Stop> {
    let Some(list) = list else { return Ok(None) };
    let list = array(list)?;
    if list.len() > LIST_MAX {
        return Err(status::LIMIT_EXCEEDED.into());
    }
    let mut found = None;
    for descriptor in list {
        let id = bytes(member(descriptor, "id")?)?;
        // Descriptors of types not known are passed over.
        if text(member(descriptor, "type")?)? == "public-key" && found.is_none() {
            found = secrets.open(id, rp_hash).map(|key| (id, key));
        }
    }
    Ok(found)
}

/// The `up`, `uv` and `rk` of a request's options, each as it was given.
fn options(parameters: &Value, key: i64) -> Result<[Option<bool>; 3], Stop> {
    let Some(options) = optional(parameters, key) else { return Ok([None; 3]) };
    if !matches!(options, Value::Map(_)) {
        return Err(status::CBOR_UNEXPECTED_TYPE.into());
    }
    let mut given = [None; 3];
    for (given, name) in given.iter_mut().zip(["up", "uv", "rk"]) {
        *given = match options.get(&Value::text(name)) {
            None => None,
            Some(Value::Bool(value)) => Some(*value),
            Some(_) => return Err(status::CBOR_UNEXPECTED_TYPE.into()),
        };
    }
    Ok(given)
}

fn client_hash(value: &Value) -> Result<&[u8], Stop> {
    let hash = bytes(value)?;
    if hash.len() == 32 { Ok(hash) } else { Err(status::INVALID_LENGTH.into()) }
}

/// Whether the credential parameters name ES256.
fn offers_es256(parameters: &Value) -> Result<(), Stop> {
    let mut offered = false;
    for parameter in array(parameters)? {
        let algorithm = integer(member(parameter, "alg")?)?;
        offered |= text(member(parameter, "type")?)? == "public-key" && algorithm == -7;
    }
    if offered { Ok(()) } else { Err(status::UNSUPPORTED_ALGORITHM.into()) }
}

/// The relying party's ID, the user and the algorithms of a new credential,
/// which are checked though nothing is stored of them.
fn who(parameters: &Value) -> Result<&str, Stop> {
    let rp_id = text(member(required(parameters, 2)?, "id")?)?;
    let user = bytes(member(required(parameters, 3)?, "id")?)?;
    if user.is_empty() || user.len() > 64 {
        return Err(status::INVALID_LENGTH.into());
    }
    offers_es256(required(parameters, 4)?)?;
    Ok(rp_id)
}

impl Authenticator {
    /// Checks the request's proof of the PIN, when it has one. Returns
    /// whether the person is verified by it.
    fn verified(
        &mut self,
        parameters: &Value,
        keys: (i64, i64),
        hash: &[u8],
        permission: u8,
        rp_id: &str,
    ) -> Result<bool, Stop> {
        let Some(proof) = optional(parameters, keys.0) else { return Ok(false) };
        let protocol = self.protocol(parameters, keys.1)?;
        self.check_token(protocol, hash, bytes(proof)?, permission, rp_id)?;
        Ok(true)
    }

    pub(super) fn make_credential(
        &mut self,
        parameters: &Value,
        touched: bool,
    ) -> Result<Value, Stop> {
        if optional(parameters, 8).is_some_and(|proof| *proof == Value::Bytes(Vec::new())) {
            return Err(self.empty_proof(touched));
        }
        let hash = client_hash(required(parameters, 1)?)?;
        let rp_id = who(parameters)?;
        let [up, uv, rk] = options(parameters, 7)?;
        if rk == Some(true) {
            return Err(status::UNSUPPORTED_OPTION.into());
        }
        // `up` may not be turned off here, and there is no verification built
        // in that `uv` could ask for.
        let has_proof = optional(parameters, 8).is_some();
        if up == Some(false) || (uv == Some(true) && !has_proof) {
            return Err(status::INVALID_OPTION.into());
        }
        // Enterprise attestation.
        if optional(parameters, 10).is_some() {
            return Err(status::INVALID_PARAMETER.into());
        }
        if self.pin.is_set() && !has_proof {
            return Err(status::PUAT_REQUIRED.into());
        }
        let verified = self.verified(parameters, (8, 9), hash, MAKE, rp_id)?;
        let rp_hash = crypto::sha256(&[rp_id.as_bytes()]);
        let excluded = find_credential(&self.secrets, optional(parameters, 5), &rp_hash)?;
        if !touched {
            return Err(Stop::Touch);
        }
        // Said only after a touch, so that no program can find out in silence
        // which accounts the key holds.
        if excluded.is_some() {
            return Err(status::CREDENTIAL_EXCLUDED.into());
        }
        let secret_asked = optional(parameters, 6)
            .and_then(|extensions| extensions.get(&Value::text("hmac-secret")));
        let answer =
            self.attest(hash, &rp_hash, verified, secret_asked == Some(&Value::Bool(true)));
        self.use_up_token();
        Ok(answer)
    }

    /// A new credential, attested by its own key.
    fn attest(
        &mut self,
        hash: &[u8],
        rp_hash: &[u8; 32],
        verified: bool,
        with_secret: bool,
    ) -> Value {
        let key = crypto::new_key();
        let id = self.secrets.wrap(&key, rp_hash);
        let (x, y) = crypto::coordinates(&key.public_key());
        // A COSE key: EC2, ES256, P-256.
        let public = numbered([
            (1, Value::Integer(2)),
            (3, Value::Integer(-7)),
            (-1, Value::Integer(1)),
            (-2, Value::bytes(&x)),
            (-3, Value::bytes(&y)),
        ]);
        let mut attested = AAGUID.to_vec();
        attested.extend((id.len() as u16).to_be_bytes());
        attested.extend(&id);
        attested.extend(cbor::encode(&public));
        let mut flags = USER_PRESENT | ATTESTED | if verified { USER_VERIFIED } else { 0 };
        if with_secret {
            flags |= EXTENSIONS;
            attested.extend(cbor::encode(&named([("hmac-secret", Value::Bool(true))])));
        }
        let data = self.authenticator_data(rp_hash, flags, &attested);
        let signature = der::sign(&key, &crypto::sha256(&[&data, hash]));
        let statement = named([("alg", Value::Integer(-7)), ("sig", Value::Bytes(signature))]);
        numbered([(1, Value::text("packed")), (2, Value::Bytes(data)), (3, statement)])
    }

    /// The authenticator data of WebAuthn, which counts one signature more.
    fn authenticator_data(&mut self, rp_hash: &[u8; 32], flags: u8, rest: &[u8]) -> Vec<u8> {
        self.counter = self.counter.saturating_add(1);
        [&rp_hash[..], &[flags], &self.counter.to_be_bytes(), rest].concat()
    }

    pub(super) fn get_assertion(
        &mut self,
        parameters: &Value,
        touched: bool,
    ) -> Result<Value, Stop> {
        if optional(parameters, 6).is_some_and(|proof| *proof == Value::Bytes(Vec::new())) {
            return Err(self.empty_proof(touched));
        }
        let rp_id = text(required(parameters, 1)?)?;
        let hash = client_hash(required(parameters, 2)?)?;
        let [up, uv, rk] = options(parameters, 5)?;
        if rk.is_some() {
            return Err(status::UNSUPPORTED_OPTION.into());
        }
        if uv == Some(true) && optional(parameters, 6).is_none() {
            return Err(status::INVALID_OPTION.into());
        }
        let up = up.unwrap_or(true);
        let verified = self.verified(parameters, (6, 7), hash, ASSERT, rp_id)?;
        let rp_hash = crypto::sha256(&[rp_id.as_bytes()]);
        let found = find_credential(&self.secrets, optional(parameters, 3), &rp_hash)?;
        let found = found.filter(|_| verified || !self.hides);
        // With no credentials stored, only a list can name one.
        let (id, key) = found.ok_or(status::NO_CREDENTIALS)?;
        let secret = optional(parameters, 4)
            .and_then(|extensions| extensions.get(&Value::text("hmac-secret")));
        if secret.is_some() && !up {
            return Err(status::UNSUPPORTED_OPTION.into());
        }
        let secret = secret.map(|input| self.hmac_secret(input, id, verified)).transpose()?;
        if up && !touched {
            return Err(Stop::Touch);
        }
        let mut flags = if verified { USER_VERIFIED } else { 0 };
        flags |= if up { USER_PRESENT } else { 0 };
        let mut extensions = Vec::new();
        if let Some(output) = secret {
            flags |= EXTENSIONS;
            extensions = cbor::encode(&named([("hmac-secret", Value::Bytes(output))]));
        }
        let data = self.authenticator_data(&rp_hash, flags, &extensions);
        let signature = der::sign(&key, &crypto::sha256(&[&data, hash]));
        if up {
            self.use_up_token();
        }
        let credential = named([("id", Value::bytes(id)), ("type", Value::text("public-key"))]);
        Ok(numbered([(1, credential), (2, Value::Bytes(data)), (3, Value::Bytes(signature))]))
    }

    /// The `hmac-secret` output for the one or two salts of `input`,
    /// encrypted for the platform.
    fn hmac_secret(&self, input: &Value, id: &[u8], verified: bool) -> Result<Vec<u8>, Stop> {
        let protocol = match optional(input, 4) {
            // CTAP 2.0's platforms do not name the protocol they use.
            None if self.protocols.contains(&1) => 1,
            _ => self.protocol(input, 4)?,
        };
        let shared = self.shared(protocol, required(input, 1)?)?;
        let sent = bytes(required(input, 2)?)?;
        if !shared.verify(sent, bytes(required(input, 3)?)?) {
            return Err(status::PIN_AUTH_INVALID.into());
        }
        let salts = shared.decrypt(sent).filter(|salts| [32, 64].contains(&salts.len()));
        let salts = salts.ok_or(status::INVALID_LENGTH)?;
        let random = self.secrets.credential_random(id, verified);
        let output: Zeroizing<Vec<u8>> = Zeroizing::new(
            salts.chunks(32).flat_map(|salt| crypto::hmac(&*random, &[salt])).collect(),
        );
        shared.encrypt(&output).ok_or(Stop::Status(status::INVALID_LENGTH))
    }
}
