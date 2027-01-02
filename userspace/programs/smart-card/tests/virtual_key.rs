// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A whole card in a reader in software, at each of the levels at which a
//! reader exchanges commands.

#![forbid(unsafe_code)]

use std::io;
use std::time::Instant;

use p256::ecdsa::signature::hazmat::PrehashVerifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey as _;
use smart_card::Error;
use smart_card::ccid::{Pipe, Reader};
use smart_card::piv::{Algorithm, Piv, PivKey, Slot, Tries};
use virtual_key::{Level, Options, VirtualKey};

struct Plugged(VirtualKey);

impl Pipe for Plugged {
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        self.0.card_from_host(message);
        Ok(())
    }

    fn read(&mut self, into: &mut [u8], _until: Instant) -> io::Result<usize> {
        let message = self.0.card_to_host().ok_or(io::ErrorKind::TimedOut)?;
        into[..message.len()].copy_from_slice(&message);
        Ok(message.len())
    }
}

/// The class descriptor within the configuration descriptor.
fn descriptor(key: &VirtualKey) -> Vec<u8> {
    let whole = key.configuration_descriptor();
    let at = whole.windows(2).position(|pair| pair == [54, 0x21]).unwrap();
    whole[at..at + 54].to_vec()
}

fn piv(level: Level) -> Piv<Reader<Plugged>> {
    let key = VirtualKey::new(Options { fido: false, level, ..Options::default() });
    let descriptor = descriptor(&key);
    let mut reader = Reader::new(Plugged(key), &descriptor).unwrap();
    assert!(reader.is_present().unwrap());
    reader.power_on().unwrap();
    Piv::open(reader).unwrap()
}

const LEVELS: [Level; 4] = [Level::ShortApdu, Level::ExtendedApdu, Level::TpduT0, Level::TpduT1];

fn key_in(keys: &[PivKey], slot: Slot) -> &PivKey {
    keys.iter().find(|key| key.slot == slot).unwrap()
}

#[test]
fn a_card_signs_and_agrees_after_its_pin_at_every_level() {
    for level in LEVELS {
        let mut piv = piv(level);
        let keys = piv.keys().unwrap();
        let signing = key_in(&keys, Slot::AUTHENTICATION);
        assert_eq!(signing.algorithm, Algorithm::P256, "{level:?}");
        let digest = [0x5a; 32];
        let locked = piv.sign(signing.slot, signing.algorithm, &digest);
        assert!(matches!(locked, Err(Error::PinNeeded)), "{level:?}");
        assert_eq!(piv.tries().unwrap(), Tries::Left(3));
        piv.verify(b"123456", false).unwrap();
        let signature = piv.sign(signing.slot, signing.algorithm, &digest).unwrap();
        let public = VerifyingKey::from_public_key_der(&signing.public).unwrap();
        public.verify_prehash(&digest, &Signature::from_der(&signature).unwrap()).unwrap();

        // The other side of an agreement: what it works out itself.
        let other = key_in(&keys, Slot::KEY_MANAGEMENT);
        let theirs = p256::PublicKey::from_public_key_der(&other.public).unwrap();
        let ours = p256::SecretKey::from_slice(&[0x17; 32]).unwrap();
        let point = ours.public_key().to_sec1_bytes();
        let expected = p256::ecdh::diffie_hellman(ours.to_nonzero_scalar(), theirs.as_affine());
        let shared = piv.decrypt(other.slot, other.algorithm, &point).unwrap();
        assert_eq!(shared[..], expected.raw_secret_bytes()[..], "{level:?}");
    }
}

#[test]
fn the_last_try_is_kept_unless_somebody_means_to_spend_it() {
    let mut piv = piv(Level::TpduT1);
    assert!(matches!(piv.verify(b"12345", false), Err(Error::PinShape)));
    assert!(matches!(piv.verify(b"000000", false), Err(Error::PinWrong(2))));
    assert!(matches!(piv.change_pin(b"000000", b"654321", false), Err(Error::PinWrong(1))));
    assert!(matches!(piv.verify(b"123456", false), Err(Error::LastTry)));
    piv.change_pin(b"123456", b"654321", true).unwrap();
    piv.verify(b"654321", false).unwrap();
    // A card that lost its power wants its PIN again.
    piv.card_mut().power_on().unwrap();
    let mut piv = Piv::open(piv.into_card()).unwrap();
    assert_eq!(piv.tries().unwrap(), Tries::Left(3));
    for left in [2, 1] {
        assert!(matches!(piv.verify(b"000000", true), Err(Error::PinWrong(n)) if n == left));
    }
    assert!(matches!(piv.verify(b"000000", true), Err(Error::PinBlocked)));
    assert!(matches!(piv.verify(b"654321", true), Err(Error::PinBlocked)));
}
