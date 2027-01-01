// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The JSON that keys, signatures and encrypted secrets travel in: as much
//! of RFC 7515 to 7518 and 7638 as Tang and Clevis use, which is one curve,
//! P-521, one signature, ES512, and one encryption, ECDH-ES with A256GCM.

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce, Tag};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p521::ecdsa::signature::{Signer, Verifier};
use p521::ecdsa::{Signature, SigningKey, VerifyingKey};
use p521::elliptic_curve::sec1::ToSec1Point;
use p521::{PublicKey, SecretKey};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::Error;
use crate::exchange::{COORDINATE, Shared};

/// The encryption of a bound secret.
const ENCRYPTION: &str = "A256GCM";

/// `bytes` as JOSE writes them.
pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// What [`encode`] wrote, as the text `value`.
pub fn decode(value: &Value, what: &'static str) -> Result<Vec<u8>, Error> {
    let text = value.as_str().ok_or(Error::Malformed(what))?;
    URL_SAFE_NO_PAD.decode(text).map_err(|_| Error::Malformed(what))
}

/// What a server's key is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// It signs the list of the server's keys.
    Signing,
    /// Clients make keys together with it.
    Exchange,
}

impl Use {
    /// The algorithm's name in a key of this use.
    fn algorithm(self) -> &'static str {
        match self {
            Use::Signing => "ES512",
            // Tang's own name for McCallum-Relyea.
            Use::Exchange => "ECMR",
        }
    }
}

/// A key of a server, whole or its public half.
#[derive(Clone)]
pub struct Jwk {
    /// What it is for.
    pub purpose: Use,
    /// Its public half.
    pub public: PublicKey,
    /// Its secret half, on the server alone.
    pub secret: Option<SecretKey>,
}

impl Jwk {
    /// The whole key of `secret`.
    pub fn new(purpose: Use, secret: SecretKey) -> Jwk {
        Jwk { purpose, public: secret.public_key(), secret: Some(secret) }
    }

    /// Reads a key; `None` for one of another kind, which a server may have
    /// beside those of this one.
    ///
    /// # Errors
    ///
    /// If it is one of this kind and does not hold together.
    pub fn read(value: &Value) -> Result<Option<Jwk>, Error> {
        if value["kty"] != "EC" || value["crv"] != "P-521" {
            return Ok(None);
        }
        let does = |operation: &str| {
            value["key_ops"].as_array().is_some_and(|all| all.iter().any(|one| one == operation))
        };
        let purpose = match value["alg"].as_str() {
            Some("ES512") if does("verify") => Use::Signing,
            Some("ECMR") if does("deriveKey") => Use::Exchange,
            _ => return Ok(None),
        };
        let public = read_point(value)?;
        let secret = match value.get("d") {
            None => None,
            Some(number) => {
                let bytes = Zeroizing::new(decode(number, "a key's secret half")?);
                let secret = (bytes.len() == COORDINATE)
                    .then(|| SecretKey::from_slice(&bytes).ok())
                    .flatten()
                    .filter(|secret| secret.public_key() == public)
                    .ok_or(Error::Malformed("a key's halves are not one key's"))?;
                Some(secret)
            }
        };
        Ok(Some(Jwk { purpose, public, secret }))
    }

    /// The public half, as an advertisement and a header have it.
    pub fn write(&self) -> Value {
        let mut value = write_point(&self.public);
        value["alg"] = self.purpose.algorithm().into();
        value["key_ops"] = match self.purpose {
            Use::Signing => json!(["verify"]),
            Use::Exchange => json!(["deriveKey"]),
        };
        value
    }

    /// The whole key, as Tang keeps one in a file; `None` without the secret
    /// half.
    pub fn write_whole(&self) -> Option<Zeroizing<String>> {
        let secret = Zeroizing::new(encode(&Zeroizing::new(self.secret.as_ref()?.to_bytes())));
        let mut value = self.write();
        if self.purpose == Use::Signing {
            value["key_ops"] = json!(["sign", "verify"]);
        }
        // Put in by hand, so that only this text holds the secret.
        let mut text = value.to_string();
        text.truncate(text.len() - 1);
        Some(Zeroizing::new(format!("{text},\"d\":\"{}\"}}", *secret)))
    }

    /// The name it goes by: RFC 7638's thumbprint with SHA-256.
    pub fn thumbprint(&self) -> String {
        encode(&Sha256::digest(thumbed(&self.public)))
    }

    /// Whether `name` is a thumbprint of it, with SHA-256 or with the SHA-1
    /// of Tang before version 8.
    pub fn is_named(&self, name: &str) -> bool {
        name == self.thumbprint() || name == encode(&sha1::Sha1::digest(thumbed(&self.public)))
    }
}

/// What a thumbprint is the hash of: what makes the key, in the order of
/// the names, without a space.
fn thumbed(public: &PublicKey) -> String {
    let [x, y] = coordinates(public);
    format!(r#"{{"crv":"P-521","kty":"EC","x":"{x}","y":"{y}"}}"#)
}

/// The two coordinates of `public`, encoded.
fn coordinates(public: &PublicKey) -> [String; 2] {
    let point = public.to_sec1_point(false);
    let bytes = &point.as_bytes()[1..];
    [encode(&bytes[..COORDINATE]), encode(&bytes[COORDINATE..])]
}

/// A point alone, as a client sends one.
pub fn write_point(public: &PublicKey) -> Value {
    let [x, y] = coordinates(public);
    json!({ "kty": "EC", "crv": "P-521", "x": x, "y": y })
}

/// The point of the key `value`, which is on the curve.
///
/// # Errors
///
/// If it is not, or is of another curve.
pub fn read_point(value: &Value) -> Result<PublicKey, Error> {
    const WHAT: &str = "a key's point";
    if value["kty"] != "EC" || value["crv"] != "P-521" {
        return Err(Error::Malformed("a key of another kind than P-521"));
    }
    let (x, y) = (decode(&value["x"], WHAT)?, decode(&value["y"], WHAT)?);
    if x.len() != COORDINATE || y.len() != COORDINATE {
        return Err(Error::Malformed(WHAT));
    }
    PublicKey::from_sec1_bytes(&[&[4], &x[..], &y[..]].concat()).map_err(|_| Error::Malformed(WHAT))
}

/// `payload` signed with each of `keys` (RFC 7515): the flattened form for
/// one, as Tang does, and the general one for more.
pub fn sign(payload: &[u8], keys: &[&Jwk]) -> Value {
    let payload = encode(payload);
    let protected = encode(br#"{"alg":"ES512","cty":"jwk-set+json"}"#);
    let signed = format!("{protected}.{payload}");
    let mut signatures: Vec<Value> = keys
        .iter()
        .filter_map(|key| key.secret.as_ref())
        .map(|secret| {
            let signature: Signature = SigningKey::from(secret).sign(signed.as_bytes());
            json!({ "protected": protected, "signature": encode(&signature.to_bytes()) })
        })
        .collect();
    if signatures.len() == 1
        && let Some(Value::Object(mut one)) = signatures.pop()
    {
        one.insert("payload".into(), payload.into());
        return Value::Object(one);
    }
    json!({ "payload": payload, "signatures": signatures })
}

/// A signed message, its signatures not checked yet.
#[derive(Clone)]
pub struct Signed {
    /// What was signed.
    pub payload: Vec<u8>,
    /// The bytes under each signature, and the signature.
    signatures: Vec<(String, Signature)>,
}

impl Signed {
    /// Reads either form. A signature of another kind is left out, as it
    /// proves nothing here.
    ///
    /// # Errors
    ///
    /// If it is neither.
    pub fn read(value: &Value) -> Result<Signed, Error> {
        const WHAT: &str = "a signed message";
        let payload = decode(&value["payload"], WHAT)?;
        let text = value["payload"].as_str().unwrap_or_default();
        let one = std::slice::from_ref(value);
        let all = value["signatures"].as_array().map_or(one, Vec::as_slice);
        let signatures = all
            .iter()
            .filter_map(|entry| {
                let header: Value =
                    serde_json::from_slice(&decode(&entry["protected"], WHAT).ok()?).ok()?;
                // An extension that has to be understood is none here.
                if header["alg"] != "ES512" || header.get("crit").is_some() {
                    return None;
                }
                let signature = decode(&entry["signature"], WHAT).ok()?;
                let signature = Signature::from_slice(&signature).ok()?;
                Some((format!("{}.{text}", entry["protected"].as_str()?), signature))
            })
            .collect();
        Ok(Signed { payload, signatures })
    }

    /// Whether `key` signed it.
    pub fn is_by(&self, key: &Jwk) -> bool {
        let verifier = VerifyingKey::from(&key.public);
        key.purpose == Use::Signing
            && self
                .signatures
                .iter()
                .any(|(bytes, signature)| verifier.verify(bytes.as_bytes(), signature).is_ok())
    }
}

/// The key that ECDH-ES makes of what two sides share, for A256GCM (RFC
/// 7518, section 4.6): one round of SHA-256 over it and the use's name.
fn encryption_key(shared: &Shared) -> Zeroizing<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(1_u32.to_be_bytes());
    hash.update(&shared[..]);
    hash.update(7_u32.to_be_bytes());
    hash.update(ENCRYPTION);
    // No names of the two sides, and the key's bits.
    hash.update(0_u32.to_be_bytes());
    hash.update(0_u32.to_be_bytes());
    hash.update(256_u32.to_be_bytes());
    let mut made = hash.finalize();
    let mut key = Zeroizing::new([0; 32]);
    key.copy_from_slice(&made);
    made.as_mut_slice().zeroize();
    key
}

/// `secret` encrypted with the key made of `shared` (RFC 7516), `header`
/// beside it in plain, which is checked with it.
///
/// # Errors
///
/// [`Error::NoRandom`].
pub fn encrypt(
    secret: &[u8],
    shared: &Shared,
    mut header: Map<String, Value>,
) -> Result<Value, Error> {
    header.insert("alg".into(), "ECDH-ES".into());
    header.insert("enc".into(), ENCRYPTION.into());
    let protected = encode(Value::Object(header).to_string().as_bytes());
    let mut nonce = [0; 12];
    getrandom::fill(&mut nonce).map_err(|_| Error::NoRandom)?;
    let key = encryption_key(shared);
    let mut text = Zeroizing::new(secret.to_vec());
    let tag = Aes256Gcm::new(<&Key<Aes256Gcm>>::from(&*key))
        .encrypt_inout_detached(
            &Nonce::from(nonce),
            protected.as_bytes(),
            text.as_mut_slice().into(),
        )
        .map_err(|_| Error::Malformed("the secret is too long"))?;
    Ok(json!({
        "protected": protected,
        "encrypted_key": "",
        "iv": encode(&nonce),
        "ciphertext": encode(&text),
        "tag": encode(&tag),
    }))
}

/// The header that [`encrypt`] put beside a secret.
///
/// # Errors
///
/// If it is not one of this encryption.
pub fn header(encrypted: &Value) -> Result<Value, Error> {
    const WHAT: &str = "an encrypted secret's header";
    let header: Value = serde_json::from_slice(&decode(&encrypted["protected"], WHAT)?)
        .map_err(|_| Error::Malformed(WHAT))?;
    let plain = ["crit", "zip", "apu", "apv"].iter().all(|name| header.get(name).is_none());
    if header["alg"] != "ECDH-ES" || header["enc"] != ENCRYPTION || !plain {
        return Err(Error::Malformed("encrypted in another way than Clevis's"));
    }
    Ok(header)
}

/// What [`encrypt`] encrypted.
///
/// # Errors
///
/// [`Error::Locked`] with another `shared` than it was encrypted with.
pub fn decrypt(encrypted: &Value, shared: &Shared) -> Result<Zeroizing<Vec<u8>>, Error> {
    const WHAT: &str = "an encrypted secret";
    let protected = encrypted["protected"].as_str().ok_or(Error::Malformed(WHAT))?;
    let nonce: [u8; 12] =
        decode(&encrypted["iv"], WHAT)?.try_into().map_err(|_| Error::Malformed(WHAT))?;
    let tag: [u8; 16] =
        decode(&encrypted["tag"], WHAT)?.try_into().map_err(|_| Error::Malformed(WHAT))?;
    let mut text = Zeroizing::new(decode(&encrypted["ciphertext"], WHAT)?);
    let key = encryption_key(shared);
    Aes256Gcm::new(<&Key<Aes256Gcm>>::from(&*key))
        .decrypt_inout_detached(
            &Nonce::from(nonce),
            protected.as_bytes(),
            text.as_mut_slice().into(),
            &Tag::from(tag),
        )
        .map_err(|_| Error::Locked)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange::new_key;

    /// RFC 7517's example key of this curve, in A.4 of RFC 7515.
    const EXAMPLE: &str = r#"{"kty":"EC","crv":"P-521","alg":"ES512","key_ops":["sign","verify"],
        "x":"AekpBQ8ST8a8VcfVOTNl353vSrDCLLJXmPk06wTjxrrjcBpXp5EOnYG_NjFZ6OvLFV1jSfS9tsz4qUxcWceqwQGk",
        "y":"ADSmRA43Z1DSNx_RvcLI87cdL07l6jQyyBXMoxVg_l2Th-x3S1WDhjDly79ajL4Kkd0AZMaZmh9ubmf63e3kyMj2",
        "d":"AY5pb7A0UFiB3RELSD64fTLOSV_jazdF7fLYyuTw8lOfRhWg6Y6rUrPAxerEzgdRhajnu0ferB0d53vM9mE15j2C"}"#;

    fn example() -> Jwk {
        Jwk::read(&serde_json::from_str(EXAMPLE).unwrap()).unwrap().unwrap()
    }

    #[test]
    fn rfc_7515_s_signature_of_this_curve_is_good() {
        // Appendix A.4, its compact form in parts.
        let signed = json!({
            "protected": "eyJhbGciOiJFUzUxMiJ9",
            "payload": "UGF5bG9hZA",
            "signature": "AdwMgeerwtHoh-l192l60hp9wAHZFVJbLfD_UxMi70cwnZOYaRI1bKPWROc-mZZqwqT2SI-KGDKB34XO0aw_7XdtAG8GaSwFKdCAPZgoXD2YBJZCPEX3xKpRwcdOO8KpEHwJjyqOgzDO7iKvU8vcnwNrmxYbSW9ERBXukOXolLzeO_Jn",
        });
        let read = Signed::read(&signed).unwrap();
        assert_eq!(read.payload, b"Payload");
        assert!(read.is_by(&example()));
        assert!(!read.is_by(&Jwk::new(Use::Signing, new_key().unwrap())));
        let mut changed = signed;
        changed["payload"] = encode(b"Payloae").into();
        assert!(!Signed::read(&changed).unwrap().is_by(&example()));
    }

    #[test]
    fn what_is_signed_here_is_good_in_both_forms() {
        let keys = [Jwk::new(Use::Signing, new_key().unwrap()), example()];
        for count in [1, 2] {
            let some: Vec<&Jwk> = keys.iter().take(count).collect();
            let message = sign(b"[1]", &some);
            assert_eq!(message.get("signatures").is_some(), count == 2);
            let read = Signed::read(&message).unwrap();
            assert!(some.iter().all(|key| read.is_by(key)));
            assert_eq!(read.is_by(&keys[1]), count == 2);
        }
    }

    #[test]
    fn a_header_that_must_be_understood_signs_nothing() {
        let key = example();
        let header = br#"{"alg":"ES512","crit":["b64"],"b64":false}"#;
        let (protected, payload) = (encode(header), encode(b"Payload"));
        let signature: Signature = SigningKey::from(key.secret.as_ref().unwrap())
            .sign(format!("{protected}.{payload}").as_bytes());
        let message = json!({
            "protected": protected, "payload": payload,
            "signature": encode(&signature.to_bytes()),
        });
        assert!(!Signed::read(&message).unwrap().is_by(&key));
    }

    #[test]
    fn a_key_is_read_as_it_was_written() {
        let key = Jwk::new(Use::Exchange, new_key().unwrap());
        let whole: Value = serde_json::from_str(&key.write_whole().unwrap()).unwrap();
        let read = Jwk::read(&whole).unwrap().unwrap();
        assert!(read.secret == key.secret && read.public == key.public);
        assert!(read.is_named(&key.thumbprint()) && !read.is_named(&example().thumbprint()));
        let public = key.write();
        assert!(public.get("d").is_none());
        assert!(Jwk::read(&public).unwrap().unwrap().secret.is_none());
    }

    #[test]
    fn keys_that_do_not_hold_together_are_refused() {
        let good: Value = serde_json::from_str(EXAMPLE).unwrap();
        let other = Jwk::new(Use::Signing, new_key().unwrap());
        let with = |name: &str, value: Value| {
            let mut key = good.clone();
            key[name] = value;
            Jwk::read(&key)
        };
        // Off the curve, short, and another key's secret half.
        assert!(with("x", other.write()["x"].clone()).is_err());
        assert!(with("x", "AekpBQ8S".into()).is_err());
        let whole: Value = serde_json::from_str(&other.write_whole().unwrap()).unwrap();
        assert!(with("d", whole["d"].clone()).is_err());
        // Another kind is none of ours.
        assert!(with("crv", "P-256".into()).unwrap().is_none());
        assert!(with("alg", "HS256".into()).unwrap().is_none());
        assert!(with("key_ops", json!(["deriveKey"])).unwrap().is_none());
    }

    #[test]
    fn what_was_encrypted_opens_with_the_same_key_alone() {
        let shared: Shared = Zeroizing::new([7; COORDINATE]);
        let other: Shared = Zeroizing::new([8; COORDINATE]);
        let mut extra = Map::new();
        extra.insert("kid".into(), "a".into());
        let encrypted = encrypt(b"a secret", &shared, extra).unwrap();
        assert_eq!(header(&encrypted).unwrap()["kid"], "a");
        assert_eq!(decrypt(&encrypted, &shared).unwrap()[..], b"a secret"[..]);
        assert_eq!(decrypt(&encrypted, &other).unwrap_err(), Error::Locked);
        // Its header is bound to it.
        let mut changed = encrypted.clone();
        changed["protected"] = encode(br#"{"alg":"ECDH-ES","enc":"A256GCM","kid":"b"}"#).into();
        assert_eq!(decrypt(&changed, &shared).unwrap_err(), Error::Locked);
    }
}
