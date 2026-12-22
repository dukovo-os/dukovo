// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text a client carries and cannot read or change: a list's cursor and
//! an elicitation's `requestState`. Each is sealed with AES-256-GCM under
//! a key that lives only as long as the [`Sealer`], with the client's
//! identity as associated data, so another client cannot use it.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

/// The longest sealed text that is opened.
const SEALED_MAX: usize = 16 * 1024;

/// The system gave no random bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoRandom;

/// Bytes from the system's random generator.
///
/// # Errors
///
/// When the system gives none.
pub fn random<const N: usize>() -> Result<[u8; N], NoRandom> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| NoRandom)?;
    Ok(bytes)
}

/// A key that seals.
#[derive(Debug)]
pub struct Sealer {
    key: LessSafeKey,
}

impl Sealer {
    /// A sealer with a key of its own.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes for the key.
    pub fn new() -> Result<Sealer, NoRandom> {
        let bytes: [u8; 32] = random()?;
        let key = UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| NoRandom)?;
        Ok(Sealer { key: LessSafeKey::new(key) })
    }

    /// `plain` sealed to `audience`, as text.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes for the nonce.
    pub fn seal(&self, audience: &[u8], plain: &[u8]) -> Result<String, NoRandom> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let mut sealed = plain.to_vec();
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(audience),
                &mut sealed,
            )
            .map_err(|_| NoRandom)?;
        let mut whole = nonce.to_vec();
        whole.append(&mut sealed);
        Ok(URL_SAFE_NO_PAD.encode(whole))
    }

    /// What `text` holds, when this sealer sealed it to `audience`.
    pub fn open(&self, audience: &[u8], text: &str) -> Option<Vec<u8>> {
        if text.len() > SEALED_MAX {
            return None;
        }
        let mut whole = URL_SAFE_NO_PAD.decode(text).ok()?;
        if whole.len() < NONCE_LEN {
            return None;
        }
        let mut sealed = whole.split_off(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(&whole).ok()?;
        let plain = self.key.open_in_place(nonce, Aad::from(audience), &mut sealed).ok()?;
        Some(plain.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sealed_opens_for_its_audience_and_sealer_alone() {
        let sealer = Sealer::new().expect("random bytes");
        let sealed = sealer.seal(b"helper", b"page 2").expect("random bytes");
        assert_eq!(sealer.open(b"helper", &sealed), Some(b"page 2".to_vec()));
        assert_eq!(sealer.open(b"other", &sealed), None);
        assert_eq!(Sealer::new().expect("random bytes").open(b"helper", &sealed), None);
        let mut changed = sealed.clone().into_bytes();
        changed[20] = if changed[20] == b'A' { b'B' } else { b'A' };
        let changed = String::from_utf8(changed).expect("text");
        assert_eq!(sealer.open(b"helper", &changed), None);
        for wrong in ["", "AAAA", "not base64!", &"A".repeat(SEALED_MAX + 1)] {
            assert_eq!(sealer.open(b"helper", wrong), None, "{}", wrong.len());
        }
    }
}
