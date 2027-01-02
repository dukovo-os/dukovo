// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The token of a volume that a security key opens (ADR 0990), field for
//! field as systemd-cryptenroll(1) writes it on Linux, so that either
//! system opens what the other enrolled.
//!
//! The key derives a secret from the token's salt (CTAP2's `hmac-secret`),
//! and the secret's base64 is the keyslot's passphrase. systemd hands the
//! salt to the key as it is in the token, unhashed, and so does everything
//! here.
//!
//! A key has two secrets for each credential: one for when it checked the
//! person, by its PIN or its fingerprint reader, and one for when it did
//! not. They differ, so the token's flags say which of them the keyslot has.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use luks::Volume;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::tokens::Token;

/// The relying party of every credential that opens a volume: systemd's.
pub const RP: &str = "io.systemd.cryptsetup";

/// The token's type.
pub(crate) const TYPE: &str = "systemd-fido2";

/// The longest ID of a credential that CTAP2 lets a key give.
const LONGEST_ID: usize = 1023;

/// The bytes of a salt, and of the secret that a key derives from it.
pub const SALT: usize = 32;

/// The first second of the year 10000: no day after it has a name.
const NO_DAY: u64 = 253_402_300_800;

/// How a security key checks the person before it gives the secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// By its PIN.
    Pin,
    /// By its own fingerprint reader. Its PIN gives the same secret.
    Finger,
}

/// A security key's credential for a volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fido {
    /// The credential's ID, which only the key that made it can use.
    pub credential: Vec<u8>,
    /// What the secret is derived from.
    pub salt: [u8; SALT],
    /// Whether the key took its PIN for the secret.
    pub pin: bool,
    /// Whether it wanted to be touched.
    pub touch: bool,
    /// Whether its fingerprint reader checked the person for the secret.
    pub finger: bool,
    /// When it was added, in seconds since 1970. The field is Dukovo's own,
    /// which systemd passes over.
    pub added: Option<u64>,
}

impl Fido {
    /// Reads the token `value` of this type. `None` for one that is not as
    /// systemd writes it.
    pub(crate) fn read(value: &Value) -> Option<Fido> {
        let bytes = |field: &str| BASE64.decode(value.get(field)?.as_str()?).ok();
        // systemd 248 wrote none of the three. It had the secret that a key
        // gives without checking anybody.
        let flag = |field: &str| value.get(field).map_or(Some(false), Value::as_bool);
        if value.get("fido2-rp").is_some_and(|rp| rp.as_str() != Some(RP)) {
            return None;
        }
        let credential = bytes("fido2-credential")?;
        if credential.is_empty() || credential.len() > LONGEST_ID {
            return None;
        }
        Some(Fido {
            credential,
            salt: bytes("fido2-salt")?.try_into().ok()?,
            pin: flag("fido2-clientPin-required")?,
            touch: flag("fido2-up-required")?,
            finger: flag("fido2-uv-required")?,
            added: value.get("dukovo-added").and_then(Value::as_u64).filter(|at| *at < NO_DAY),
        })
    }

    /// The token as it is written, for the keyslot `keyslot`.
    pub(crate) fn token(&self, keyslot: u32) -> Value {
        let mut token = json!({
            "type": TYPE,
            "keyslots": [keyslot.to_string()],
            "fido2-credential": BASE64.encode(&self.credential),
            "fido2-salt": BASE64.encode(self.salt),
            "fido2-rp": RP,
            "fido2-clientPin-required": self.pin,
            "fido2-up-required": self.touch,
            "fido2-uv-required": self.finger,
        });
        if let Some(added) = self.added {
            token["dukovo-added"] = added.into();
        }
        token
    }

    /// How the key checks the person. `None` if it checks nobody, so that
    /// whoever holds it opens the volume: Linux can enroll a key so, and
    /// Dukovo opens nothing with it.
    #[must_use]
    pub fn check(&self) -> Option<Check> {
        if self.pin {
            Some(Check::Pin)
        } else if self.finger {
            Some(Check::Finger)
        } else {
            None
        }
    }
}

/// The security keys in the headers `volumes`, each once: the disks of a
/// mirror have the same.
pub fn keys<'a>(volumes: impl IntoIterator<Item = &'a Volume>) -> Vec<Fido> {
    let mut all: Vec<Fido> = Vec::new();
    for (_, token) in volumes.into_iter().flat_map(Volume::tokens) {
        if let Some(Token::SecurityKey(_, fido)) = Token::read(&token)
            && !all.contains(&fido)
        {
            all.push(*fido);
        }
    }
    all
}

/// The passphrase that `secret`, as a key derived it, is to a keyslot.
#[must_use]
pub fn passphrase(secret: &[u8]) -> Zeroizing<String> {
    Zeroizing::new(BASE64.encode(secret))
}

#[cfg(test)]
mod tests {
    use luks::{Hash, Kdf, KdfChoice, Memory, Options, Secret};

    use super::*;
    use crate::members::{add_with, remove_with};

    /// The token as systemd 257's `enroll_fido2` builds it, and as
    /// `cryptsetup luksDump --dump-json-metadata` shows it.
    const SYSTEMDS: &str = r#"{
        "type": "systemd-fido2",
        "keyslots": ["1"],
        "fido2-credential": "8J+UkSBhIGNyZWRlbnRpYWwgSUQ=",
        "fido2-salt": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        "fido2-rp": "io.systemd.cryptsetup",
        "fido2-clientPin-required": true,
        "fido2-up-required": true,
        "fido2-uv-required": false
    }"#;

    fn systemds() -> Value {
        serde_json::from_str(SYSTEMDS).unwrap()
    }

    #[test]
    fn systemds_token_is_read_and_written_as_it_is() {
        let fido = Fido::read(&systemds()).unwrap();
        assert_eq!(fido.credential, "\u{1f511} a credential ID".as_bytes());
        assert_eq!(fido.salt, std::array::from_fn(|at| at as u8));
        assert_eq!((fido.check(), fido.touch, fido.added), (Some(Check::Pin), true, None));
        assert_eq!(fido.token(1), systemds());
        let token = Token::read(&systemds()).unwrap();
        assert_eq!((token.keyslot(), token.write()), (Some(1), systemds()));
    }

    #[test]
    fn the_flags_say_how_the_person_is_checked() {
        let with = |pin: Value, finger: Value| {
            let mut token = systemds();
            token["fido2-clientPin-required"] = pin;
            token["fido2-uv-required"] = finger;
            Fido::read(&token).map(|fido| fido.check())
        };
        assert_eq!(with(false.into(), true.into()), Some(Some(Check::Finger)));
        assert_eq!(with(true.into(), true.into()), Some(Some(Check::Pin)));
        assert_eq!(with(false.into(), false.into()), Some(None));
        // What systemd takes for no token of its own is none here.
        assert_eq!(with("yes".into(), false.into()), None);
        let mut old = systemds();
        for field in ["fido2-rp", "fido2-clientPin-required", "fido2-up-required"] {
            old.as_object_mut().unwrap().remove(field);
        }
        assert_eq!(Fido::read(&old).unwrap().check(), None);
    }

    #[test]
    fn what_a_stranger_wrote_is_bounded() {
        let with = |field: &str, value: Value| {
            let mut token = systemds();
            token[field] = value;
            Fido::read(&token)
        };
        // Another relying party's credential is no business of a disk's.
        assert_eq!(with("fido2-rp", "dukovo.local".into()), None);
        assert_eq!(with("fido2-salt", BASE64.encode([1; 64]).into()), None);
        assert_eq!(with("fido2-salt", "AAEC".into()), None);
        assert_eq!(with("fido2-credential", "".into()), None);
        assert_eq!(with("fido2-credential", BASE64.encode([1; 1024]).into()), None);
        assert!(with("fido2-credential", BASE64.encode([1; 1023]).into()).is_some());
        assert_eq!(with("dukovo-added", u64::MAX.into()).unwrap().added, None);
        assert_eq!(with("dukovo-added", 1_798_761_600.into()).unwrap().added, Some(1_798_761_600));
    }

    /// The keyslot is the one that libcryptsetup opens with the token's
    /// passphrase, and a token that is not used stays.
    #[test]
    fn a_keyslot_opens_with_the_secrets_base64_and_goes_with_its_token() {
        let store = Memory::from(vec![0; 32 << 20]);
        let (mut volume, key) = Volume::create(&store, &Options::default()).unwrap();
        let fast = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
        volume.add_slot(&store, &key, Secret::Passphrase(b"one"), &fast).unwrap();
        let fido = Fido { added: Some(7), ..Fido::read(&systemds()).unwrap() };
        let secret = passphrase(&[0xfb; 32]);
        assert_eq!(*secret, "+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/v7+/s=");
        let token = |keyslot| Token::SecurityKey(keyslot, Box::new(fido.clone()));
        add_with(&mut volume, &store, &key, secret.as_bytes(), token).unwrap();
        let unused = json!({ "type": TYPE, "keyslots": [], "fido2-credential": "AA==",
            "fido2-salt": "AA==" });
        volume.set_token(&store, None, unused.clone()).unwrap();

        let mut read = Volume::read(&store).unwrap();
        assert_eq!(keys([&read, &read]), [fido]);
        let typed = Secret::Passphrase(secret.as_bytes());
        assert_eq!(read.open(&store, typed, 1 << 20).unwrap().1, 1);
        remove_with(&mut read, &store, |token| matches!(token, Token::SecurityKey(..))).unwrap();
        let read = Volume::read(&store).unwrap();
        assert!(read.open(&store, typed, 1 << 20).is_err() && keys([&read]).is_empty());
        assert_eq!(read.tokens().len(), 1);
    }
}
