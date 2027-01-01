// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sessions with the TPM whose commands and answers are proved, and whose
//! first parameter travels encrypted (part 1, 19 and 21).
//!
//! A session's key comes from a *salt* that this program makes with a
//! one-time key and the public half of the TPM's storage key, and that the
//! TPM works out with the secret half, which never leaves it. Whoever
//! listens learns neither. Each command and answer carries an HMAC over
//! what it says and both sides' latest nonces, so none can be changed or
//! played again.

use aes::cipher::{BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Block};
use hmac::{Hmac, Mac};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::tpm::{Tpm, command, handle, id};
use crate::wire::{Reader, Writer};
use crate::{Digest, Error};

/// What a session is for (`TPM_SE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// To show an object's password, without sending it.
    Password = 0,
    /// To show that a policy holds.
    Policy = 1,
}

/// A session's attributes (part 2, 8.4): it goes on after the command; the
/// first parameter of the command is encrypted, and of the answer.
const GO_ON: u8 = 0x01;
const COMMAND_ENCRYPTED: u8 = 0x20;
const ANSWER_ENCRYPTED: u8 = 0x40;

/// Which parameters of a command are secrets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    /// None.
    None,
    /// The first one of the command.
    Command,
    /// The first one of the answer.
    Answer,
}

/// An object in the TPM: its handle, and its name, which the proofs
/// cover. For one of the TPM's own handles, which have no public half, the
/// name is the handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    /// Its handle.
    pub handle: u32,
    /// Its name: the hash's number, and the digest of its public half.
    pub name: Vec<u8>,
}

/// The TPM's storage key, as a session needs it.
#[derive(Clone, Debug)]
pub struct StorageKey {
    /// It, in the TPM.
    pub object: Object,
    /// Its public half.
    pub public: PublicKey,
}

/// A session with the TPM.
pub struct Session {
    handle: u32,
    kind: Kind,
    key: Zeroizing<Digest>,
    /// The TPM's latest nonce.
    theirs: Vec<u8>,
}

impl Session {
    /// Starts a session salted with `storage`, the storage key.
    pub fn start(tpm: &mut Tpm, kind: Kind, storage: &StorageKey) -> Result<Session, Error> {
        let (salt, point) = salt(&storage.public)?;
        let ours = nonce()?;
        let mut parameters = Writer::new();
        parameters.sized(&ours).sized(&point).u8(kind as u8);
        // AES with 128 bits, in CFB mode.
        parameters.u16(0x0006).u16(128).u16(0x0043).u16(id::SHA256);
        let handles = [storage.object.handle, handle::NULL];
        let answer = tpm.plain(command::START_AUTH_SESSION, &handles, parameters.done())?;
        let mut read = answer.read();
        let (handle, theirs) = (read.u32()?, read.sized()?.to_vec());
        let mut key = Zeroizing::new([0; 32]);
        derive(&*salt, b"ATH", &theirs, &ours, &mut *key);
        Ok(Session { handle, kind, key, theirs })
    }

    /// Its handle, for the commands that say something in a policy's
    /// session.
    pub fn handle(&self) -> u32 {
        self.handle
    }

    /// Ends it.
    pub fn end(self, tpm: &mut Tpm) -> Result<(), Error> {
        tpm.flush(self.handle)
    }

    /// Sends a command on `object`, which this session shows the right to
    /// use, with its password `password`, and the parameters `first`, a
    /// sized buffer's bytes, and `rest`. Returns the answer: the handle, if
    /// the command `makes` one, and the parameters.
    #[allow(clippy::too_many_arguments)]
    pub fn send(
        &mut self,
        tpm: &mut Tpm,
        command: u32,
        object: &Object,
        password: &[u8],
        (first, rest): (Option<&[u8]>, &[u8]),
        secret: Secret,
        makes: bool,
    ) -> Result<(u32, Zeroizing<Vec<u8>>), Error> {
        let mut proving = Zeroizing::new(self.key.to_vec());
        proving.extend_from_slice(password);
        let ours = nonce()?;

        let mut parameters = Writer::new();
        if let Some(first) = first {
            let mut first = Zeroizing::new(first.to_vec());
            if secret == Secret::Command {
                feedback(&proving, &ours, &self.theirs, &mut first, true);
            }
            parameters.sized(&first);
        }
        parameters.bytes(rest);

        let attributes = match secret {
            Secret::None => GO_ON,
            Secret::Command => GO_ON | COMMAND_ENCRYPTED,
            Secret::Answer => GO_ON | ANSWER_ENCRYPTED,
        };
        let mut text = Sha256::new();
        text.update(command.to_be_bytes());
        text.update(&object.name);
        text.update(parameters.done());
        let proof = prove(&proving, &text.finalize(), &ours, &self.theirs, attributes);

        let mut body = Writer::new();
        body.u32(object.handle);
        body.u32((4 + 2 + ours.len() + 1 + 2 + proof.len()) as u32);
        body.u32(self.handle).sized(&ours).u8(attributes).sized(&proof);
        body.bytes(parameters.done());
        let answer = tpm.send(id::SESSIONS, command, body.done())?;
        self.take(answer.read(), command, &proving, &ours, secret, makes)
    }

    /// Takes the answer `read` apart, checks its proof, and decrypts its
    /// first parameter if that is the secret.
    fn take(
        &mut self,
        mut read: Reader<'_>,
        command: u32,
        proving: &[u8],
        ours: &[u8],
        secret: Secret,
        makes: bool,
    ) -> Result<(u32, Zeroizing<Vec<u8>>), Error> {
        let made = if makes { read.u32()? } else { 0 };
        let len = usize::try_from(read.u32()?).map_err(|_| Error::Answer)?;
        let parameters = read.bytes(len)?;
        let theirs = read.sized()?.to_vec();
        let attributes = read.u8()?;
        let proof = read.sized()?;
        read.end()?;

        let mut text = Sha256::new();
        text.update(0u32.to_be_bytes());
        text.update(command.to_be_bytes());
        text.update(parameters);
        let mut mac = mac(proving);
        mac.update(&text.finalize());
        mac.update(&theirs);
        mac.update(ours);
        mac.update(&[attributes]);
        // Compared in constant time.
        mac.verify_slice(proof).map_err(|_| Error::Forged)?;

        let mut parameters = Zeroizing::new(parameters.to_vec());
        if secret == Secret::Answer {
            if attributes & ANSWER_ENCRYPTED == 0 {
                return Err(Error::Forged);
            }
            let len = usize::from(Reader::new(&parameters).u16()?);
            let first = parameters.get_mut(2..2 + len).ok_or(Error::Answer)?;
            feedback(proving, &theirs, ours, first, false);
        }
        self.theirs = theirs;
        Ok((made, parameters))
    }

    /// What kind it is.
    pub fn kind(&self) -> Kind {
        self.kind
    }
}

/// A nonce of this side.
fn nonce() -> Result<[u8; 32], Error> {
    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce).map_err(|err| Error::Io(std::io::Error::other(err)))?;
    Ok(nonce)
}

/// An HMAC with `key`, which may be of any length.
fn mac(key: &[u8]) -> Hmac<Sha256> {
    // Only a key of a fixed length can be of the wrong one.
    <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).unwrap_or_else(|_| unreachable!())
}

/// The proof of a command (part 1, 19.6.5): an HMAC of its digest, both
/// nonces and the attributes.
fn prove(key: &[u8], text: &[u8], newer: &[u8], older: &[u8], attributes: u8) -> Digest {
    let mut mac = mac(key);
    mac.update(text);
    mac.update(newer);
    mac.update(older);
    mac.update(&[attributes]);
    mac.finalize().into_bytes().into()
}

/// A new salt, and what the TPM works it out from: the one-time key's
/// public half (part 1, C.6.1).
fn salt(storage: &PublicKey) -> Result<(Zeroizing<Digest>, Vec<u8>), Error> {
    let once = loop {
        let mut bytes = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *bytes).map_err(|err| Error::Io(std::io::Error::other(err)))?;
        // All but one in four billion are keys.
        if let Ok(key) = SecretKey::from_slice(&*bytes) {
            break key;
        }
    };
    let shared = p256::ecdh::diffie_hellman(once.to_nonzero_scalar(), storage.as_affine());
    let (x, y) = coordinates(&once.public_key());
    let (theirs, _) = coordinates(storage);
    // KDFe (part 1, 11.4.10.3): one round is as much as is needed.
    let mut hash = Sha256::new();
    hash.update(1u32.to_be_bytes());
    hash.update(shared.raw_secret_bytes());
    hash.update(b"SECRET\0");
    hash.update(x);
    hash.update(theirs);
    let salt = Zeroizing::new(hash.finalize().into());
    let mut point = Writer::new();
    point.sized(&x).sized(&y);
    Ok((salt, point.done().to_vec()))
}

/// The coordinates of `key`.
pub(crate) fn coordinates(key: &PublicKey) -> (Digest, Digest) {
    let bytes = key.to_sec1_point(false);
    let part = |at: usize| bytes.as_bytes().get(at..at + 32).and_then(|b| b.try_into().ok());
    // Not compressed: a byte of form, then both.
    (part(1).unwrap_or_default(), part(33).unwrap_or_default())
}

/// KDFa (part 1, 11.4.10.2): fills `out`, at most 64 bytes, from `key`, a
/// label and the two contexts.
fn derive(key: &[u8], label: &[u8], first: &[u8], second: &[u8], out: &mut [u8]) {
    let bits = (out.len() * 8) as u32;
    for (round, part) in (1u32..).zip(out.chunks_mut(32)) {
        let mut mac = mac(key);
        mac.update(&round.to_be_bytes());
        mac.update(label);
        mac.update(&[0]);
        mac.update(first);
        mac.update(second);
        mac.update(&bits.to_be_bytes());
        let block = Zeroizing::new(<Digest>::from(mac.finalize().into_bytes()));
        part.copy_from_slice(&block[..part.len()]);
    }
}

/// Encrypts or decrypts a parameter in place, with AES-128 in CFB mode
/// and a key for this one alone (part 1, 21.3): from the session's key and
/// both nonces, the newer one first.
fn feedback(key: &[u8], newer: &[u8], older: &[u8], bytes: &mut [u8], encrypt: bool) {
    let mut derived = Zeroizing::new([0; 32]);
    derive(key, b"CFB", newer, older, &mut *derived);
    let (key, start) = derived.split_at(16);
    let cipher = Aes128::new_from_slice(key).unwrap_or_else(|_| unreachable!());
    let mut last = Block::try_from(start).unwrap_or_default();
    for chunk in bytes.chunks_mut(16) {
        cipher.encrypt_block(&mut last);
        for (byte, pad) in chunk.iter_mut().zip(last.iter_mut()) {
            // The next block's start is this one's ciphertext.
            let plain = *byte;
            *byte ^= *pad;
            *pad = if encrypt { *byte } else { plain };
        }
    }
}
