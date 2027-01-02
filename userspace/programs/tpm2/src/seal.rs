// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secrets sealed by the TPM: small blobs, kept on disk, that only the TPM
//! that made them opens, and only while a policy holds.

use p256::PublicKey;
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::Error;
use crate::policy::Policy;
use crate::session::{Kind, Object, Secret, Session, StorageKey};
use crate::tpm::{Tpm, command, handle, id, owned, selection};
use crate::wire::{Reader, Writer};

/// The longest secret a TPM seals (`MAX_SYM_DATA`).
pub const LONGEST: usize = 128;

/// The longest PIN: what the object's hash gives, which is the longest
/// password every TPM takes.
pub const LONGEST_PIN: usize = 32;

/// An object's attributes (part 2, 8.3): it stays in this TPM and under
/// this key; the TPM made its secret; its password suffices to use it;
/// wrong guesses at that do not count against the TPM; and it is a key
/// that decrypts other objects, and nothing else.
mod attribute {
    pub const FIXED: u32 = 1 << 1 | 1 << 4;
    pub const MADE_INSIDE: u32 = 1 << 5;
    pub const WITH_PASSWORD: u32 = 1 << 6;
    pub const NO_LOCKOUT: u32 = 1 << 10;
    pub const STORAGE: u32 = 1 << 16 | 1 << 17;
}

/// Kinds of objects, and the lack of an algorithm.
const KEYED_HASH: u16 = 0x0008;
const ELLIPTIC_CURVE: u16 = 0x0023;
const NO_ALGORITHM: u16 = 0x0010;
const P256: u16 = 0x0003;

/// A sealed secret: two parts that only its TPM makes sense of, and the
/// name of the storage key they are under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    /// The public part (`TPMT_PUBLIC`): its policy among others.
    pub public: Vec<u8>,
    /// The secret part, encrypted by the TPM (`TPM2B_PRIVATE`'s buffer).
    pub private: Vec<u8>,
    /// The storage key's name.
    pub storage: Vec<u8>,
}

/// Seals `secret`, at most [`LONGEST`] bytes, to `policy`, whose PIN, if it
/// asks for one, is `pin`.
pub fn seal(tpm: &mut Tpm, secret: &[u8], policy: &Policy, pin: &[u8]) -> Result<Sealed, Error> {
    if secret.len() > LONGEST || pin.len() > LONGEST_PIN || policy.pin == pin.is_empty() {
        return Err(Error::Io(std::io::ErrorKind::InvalidInput.into()));
    }
    let storage = storage_key(tpm)?;
    let mut session = Session::start(tpm, Kind::Password, &storage)?;

    let mut inside = Writer::new();
    inside.sized(password(pin)).sized(secret);
    let mut public = Writer::new();
    // Used by its policy alone. Wrong PINs count against the TPM, so that
    // it stops taking them; a secret without one is no reason to.
    let lockout = if policy.pin { 0 } else { attribute::NO_LOCKOUT };
    public.u16(KEYED_HASH).u16(id::SHA256).u32(attribute::FIXED | lockout);
    public.sized(&policy.digest()).u16(NO_ALGORITHM).u16(0);
    let mut rest = Writer::new();
    // Nothing from outside, and no registers noted in the record of its
    // making, which nobody reads.
    rest.sized(public.done()).u16(0).u32(0);

    let parameters = (Some(inside.done()), rest.done());
    let object = &storage.object;
    let (_, made) =
        session.send(tpm, command::CREATE, object, &[], parameters, Secret::Command, false)?;
    let mut read = Reader::new(&made);
    let private = read.sized()?.to_vec();
    let public = read.sized()?.to_vec();
    session.end(tpm)?;
    let name = storage.object.name.clone();
    tpm.flush(storage.object.handle)?;
    Ok(Sealed { public, private, storage: name })
}

/// Opens `sealed`, whose policy is of the registers `registers` and, if
/// `pin` is given, that PIN. Fails with [`Error::State`] while the
/// registers have other values than it was sealed to.
pub fn unseal(
    tpm: &mut Tpm,
    sealed: &Sealed,
    registers: &[u32],
    pin: Option<&[u8]>,
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let storage = storage_key(tpm)?;
    if storage.object.name != sealed.storage {
        return Err(Error::OtherTpm);
    }
    let mut session = Session::start(tpm, Kind::Password, &storage)?;
    let mut rest = Writer::new();
    rest.sized(&sealed.public);
    let parameters = (Some(&sealed.private[..]), rest.done());
    let (handle, _) =
        session.send(tpm, command::LOAD, &storage.object, &[], parameters, Secret::None, true)?;
    session.end(tpm)?;
    let object = Object { handle, name: name(&sealed.public) };

    let mut session = Session::start(tpm, Kind::Policy, &storage)?;
    let mut shown = Writer::new();
    // No digest of our own to compare with: the TPM takes what it has.
    shown.u16(0);
    selection(&mut shown, registers);
    tpm.plain(command::POLICY_PCR, &[session.handle()], shown.done())?;
    if pin.is_some() {
        tpm.plain(command::POLICY_AUTH_VALUE, &[session.handle()], &[])?;
    }
    let pin = password(pin.unwrap_or_default());
    let opened =
        session.send(tpm, command::UNSEAL, &object, pin, (None, &[]), Secret::Answer, false);
    // Leaves nothing behind, whatever came of it.
    let ended = session.end(tpm).and(tpm.flush(handle)).and(tpm.flush(storage.object.handle));
    let (_, opened) = opened?;
    ended?;
    let mut read = Reader::new(&opened);
    let secret = Zeroizing::new(read.sized()?.to_vec());
    read.end()?;
    Ok(secret)
}

/// The password the TPM sees for `pin`: it takes zeros at the end for
/// nothing, in its sessions too (part 1, 19.6.5).
fn password(pin: &[u8]) -> &[u8] {
    let end = pin.iter().rposition(|&byte| byte != 0).map_or(0, |at| at + 1);
    &pin[..end]
}

/// The name of the object whose public part is `public`.
fn name(public: &[u8]) -> Vec<u8> {
    let mut name = id::SHA256.to_be_bytes().to_vec();
    name.extend_from_slice(&Sha256::digest(public));
    name
}

/// The name of the storage key as it is now, which a secret that
/// [`unseal`] can open has in [`Sealed::storage`]: clearing the TPM makes
/// it another.
///
/// # Errors
///
/// As [`seal`] until the secret would be sealed.
pub fn storage_name(tpm: &mut Tpm) -> Result<Vec<u8>, Error> {
    let storage = storage_key(tpm)?;
    tpm.flush(storage.object.handle)?;
    Ok(storage.object.name)
}

/// The TPM's storage key, which everything sealed is under: made anew from
/// the owner's seed each time, and the same each time until the TPM is
/// cleared. It is the key the TCG's provisioning guidance describes (7.5.1,
/// template H-2's shape): an elliptic curve key on P-256.
fn storage_key(tpm: &mut Tpm) -> Result<StorageKey, Error> {
    let mut public = Writer::new();
    public.u16(ELLIPTIC_CURVE).u16(id::SHA256);
    public.u32(
        attribute::FIXED
            | attribute::MADE_INSIDE
            | attribute::WITH_PASSWORD
            | attribute::NO_LOCKOUT
            | attribute::STORAGE,
    );
    // No policy; AES-128 in CFB mode for what is under it; no scheme; the
    // curve; no key derivation; and a point of zeros, for no other key.
    public.u16(0).u16(0x0006).u16(128).u16(0x0043).u16(NO_ALGORITHM);
    public.u16(P256).u16(NO_ALGORITHM).sized(&[0; 32]).sized(&[0; 32]);
    let mut parameters = Writer::new();
    // No password and no data of its own; the public part; nothing from
    // outside; no registers.
    parameters.sized(&[0; 4]).sized(public.done()).u16(0).u32(0);
    let (handle, made) = tpm
        .with_empty_password(command::CREATE_PRIMARY, handle::OWNER, true, parameters.done())
        .map_err(owned)?;
    let public = Reader::new(&made).sized()?;
    let key = storage_public(public);
    let Ok(key) = key else {
        tpm.flush(handle)?;
        return Err(Error::Answer);
    };
    Ok(StorageKey { object: Object { handle, name: name(public) }, public: key })
}

/// The point of the storage key whose public part is `public`; fails if it
/// is not on the curve.
fn storage_public(public: &[u8]) -> Result<PublicKey, Error> {
    let mut read = Reader::new(public);
    if (read.u16()?, read.u16()?) != (ELLIPTIC_CURVE, id::SHA256) {
        return Err(Error::Answer);
    }
    let _attributes = read.u32()?;
    let _policy = read.sized()?;
    // The cipher's three numbers, no scheme, the curve, no derivation.
    for expected in [0x0006, 128, 0x0043, NO_ALGORITHM, P256, NO_ALGORITHM] {
        if read.u16()? != expected {
            return Err(Error::Answer);
        }
    }
    let (x, y) = (read.sized()?, read.sized()?);
    read.end()?;
    // A coordinate may come without its zeros at the front.
    let mut point = [0; 65];
    point[0] = 4;
    let (left, right) = point[1..].split_at_mut(32);
    for (place, part) in [(left, x), (right, y)] {
        let start = place.len().checked_sub(part.len()).ok_or(Error::Answer)?;
        place[start..].copy_from_slice(part);
    }
    PublicKey::from_sec1_bytes(&point).map_err(|_| Error::Answer)
}
