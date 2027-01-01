// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the agent does with each request. Its keys are those of the
//! person's keyring, asked for anew at each list and signature so that a
//! locked keyring offers none, and those `ssh-add` gave it, which it holds
//! in memory.

use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime};

use getrandom::SysRng;
use rsa::pkcs1v15::SigningKey;
use rsa::signature::SignatureEncoding;
use rsa::{BoxedUint, PrivateKey as RsaKey};
use sha2::{Sha256, Sha512};
use signature::{RandomizedSigner, Signer};
use ssh_key::encoding::Encode;
use ssh_key::private::{KeypairData, RsaKeypair};
use ssh_key::public::KeyData;
use ssh_key::{Algorithm, HashAlg, Mpint, PrivateKey, Signature};
use zeroize::Zeroizing;

use crate::protocol::{self, Request};

/// The most keys held in memory.
const HELD_MAX: usize = 256;

/// An SSH key of the keyring.
pub struct Stored {
    /// Its entry.
    pub name: String,
    /// Its public form, as SSH sends one.
    pub public: Vec<u8>,
}

/// The person's keyring, as the agent needs it.
pub trait Vault {
    /// Its SSH keys; none while it is locked.
    fn keys(&mut self) -> Vec<Stored>;
    /// The private key of the entry `name`, in OpenSSH's form.
    fn private(&mut self, name: &str) -> Option<Zeroizing<String>>;
}

/// A key `ssh-add` gave.
struct Held {
    key: Box<KeypairData>,
    public: Vec<u8>,
    comment: String,
    /// When it came, on both clocks: the steady one stands still while the
    /// machine sleeps, and the other can be set back.
    since: (Instant, SystemTime),
    lifetime: Option<Duration>,
}

impl Held {
    fn over(&self, now: (Instant, SystemTime)) -> bool {
        let Some(lifetime) = self.lifetime else { return false };
        now.0.saturating_duration_since(self.since.0) >= lifetime
            || now.1.duration_since(self.since.1).is_ok_and(|past| past >= lifetime)
    }
}

/// The agent's state.
#[derive(Default)]
pub struct Agent {
    held: Vec<Held>,
    /// Keys of the keyring that `ssh-add -d` named: not offered again.
    hidden: HashSet<Vec<u8>>,
    /// The words `ssh-add -x` locked it with.
    locked: Option<Zeroizing<Vec<u8>>>,
    /// Wrong words since it was locked.
    wrong: u32,
}

/// The answer to a request, and how long to wait before it is sent.
pub struct Reply {
    /// The frame.
    pub frame: Vec<u8>,
    /// For wrong words at an unlock, so that guessing is slow.
    pub delay: Duration,
}

/// The public form of `key`.
fn public_of(key: &KeypairData) -> Option<Vec<u8>> {
    let mut public = Vec::new();
    KeyData::try_from(key).ok()?.encode(&mut public).ok()?;
    Some(public)
}

/// `data` signed by the RSA key `key` with the hash the flags choose.
/// RSA's old SHA-1 form is not made.
fn sign_rsa(key: &RsaKeypair, data: &[u8], flags: u32) -> Option<Signature> {
    let number = |number: &Mpint| number.as_positive_bytes().map(BoxedUint::from_be_slice_vartime);
    let private = RsaKey::from_components(
        number(key.public().n())?,
        number(key.public().e())?,
        number(key.private().d())?,
        vec![number(key.private().p())?, number(key.private().q())?],
    )
    .ok()?;
    let (hash, signature) = if flags & protocol::RSA_SHA2_512 != 0 {
        let signing = SigningKey::<Sha512>::new(private);
        (HashAlg::Sha512, signing.try_sign_with_rng(&mut SysRng, data).ok()?)
    } else if flags & protocol::RSA_SHA2_256 != 0 {
        let signing = SigningKey::<Sha256>::new(private);
        (HashAlg::Sha256, signing.try_sign_with_rng(&mut SysRng, data).ok()?)
    } else {
        return None;
    };
    Signature::new(Algorithm::Rsa { hash: Some(hash) }, signature.to_vec()).ok()
}

/// `data` signed by `key`, as the answer's field.
fn sign(key: &KeypairData, data: &[u8], flags: u32) -> Option<Vec<u8>> {
    let signed = match key {
        KeypairData::Rsa(rsa) => sign_rsa(rsa, data, flags)?,
        other => other.try_sign(data).ok()?,
    };
    let mut blob = Vec::new();
    signed.encode(&mut blob).ok()?;
    let mut field = Vec::new();
    protocol::put_string(&mut field, &blob);
    Some(field)
}

/// Whether `a` and `b` are the same, looked at to their end whatever they
/// are.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |differ, (a, b)| differ | (a ^ b)) == 0
}

impl Agent {
    /// Whether it must go on running with nobody connected: a key in
    /// memory, or a lock, which its end would undo.
    pub fn holds_something(&mut self, now: (Instant, SystemTime)) -> bool {
        self.held.retain(|held| !held.over(now));
        !self.held.is_empty() || self.locked.is_some()
    }

    /// Answers `request`.
    pub fn answer(
        &mut self,
        request: Request,
        vault: &mut dyn Vault,
        now: (Instant, SystemTime),
    ) -> Reply {
        self.held.retain(|held| !held.over(now));
        let mut delay = Duration::ZERO;
        let frame = if self.locked.is_some() {
            match request {
                // A locked agent says it has no key, as OpenSSH's.
                Request::List => Some(protocol::frame(protocol::IDENTITIES_ANSWER, &[0; 4])),
                Request::Unlock(words) => self.unlock(&words, &mut delay),
                _ => None,
            }
        } else {
            self.unlocked(request, vault, now)
        };
        let frame = frame.unwrap_or_else(|| protocol::frame(protocol::FAILURE, &[]));
        Reply { frame, delay }
    }

    fn unlock(&mut self, words: &[u8], delay: &mut Duration) -> Option<Vec<u8>> {
        if self.locked.as_ref().is_some_and(|locked| same(locked, words)) {
            self.locked = None;
            self.wrong = 0;
            return Some(done());
        }
        self.wrong = self.wrong.saturating_add(1);
        *delay = Duration::from_millis(100) * self.wrong.min(100);
        None
    }

    /// `None` is a refusal.
    fn unlocked(
        &mut self,
        request: Request,
        vault: &mut dyn Vault,
        now: (Instant, SystemTime),
    ) -> Option<Vec<u8>> {
        match request {
            Request::List => Some(self.list(vault)),
            Request::Sign { key, data, flags } => self.sign_with(&key, &data, flags, vault),
            Request::Add { key, comment, lifetime } => {
                let public = public_of(&key)?;
                self.held.retain(|held| held.public != public);
                if self.held.len() >= HELD_MAX {
                    return None;
                }
                let lifetime = lifetime.map(|seconds| Duration::from_secs(seconds.into()));
                self.held.push(Held { key, public, comment, since: now, lifetime });
                Some(done())
            }
            Request::Remove { key } => {
                let before = self.held.len();
                self.held.retain(|held| held.public != key);
                let stored = vault.keys().iter().any(|stored| stored.public == key);
                if stored {
                    self.hidden.insert(key);
                }
                (stored || self.held.len() < before).then(done)
            }
            Request::RemoveAll => {
                self.held.clear();
                self.hidden.extend(vault.keys().into_iter().map(|stored| stored.public));
                Some(done())
            }
            Request::Lock(words) => {
                self.locked = Some(words);
                Some(done())
            }
            Request::Unlock(_) | Request::Unsupported => None,
        }
    }

    /// The keys offered: those in memory, then the keyring's.
    fn list(&self, vault: &mut dyn Vault) -> Vec<u8> {
        let stored = vault.keys();
        let mut seen = HashSet::new();
        let held = self.held.iter().map(|held| (&held.public, held.comment.as_str()));
        let kept = stored.iter().filter(|stored| !self.hidden.contains(&stored.public));
        let all = held.chain(kept.map(|stored| (&stored.public, stored.name.as_str())));
        let mut keys = Vec::new();
        let mut count = 0u32;
        for (public, comment) in all.filter(|(public, _)| seen.insert(*public)) {
            let mut one = Vec::new();
            protocol::put_string(&mut one, public);
            protocol::put_string(&mut one, comment.as_bytes());
            // A list that a client would not read is cut short.
            if keys.len() + one.len() + 5 > protocol::FRAME_MAX {
                break;
            }
            keys.append(&mut one);
            count += 1;
        }
        let fields = [&count.to_be_bytes()[..], &keys].concat();
        protocol::frame(protocol::IDENTITIES_ANSWER, &fields)
    }

    fn sign_with(
        &self,
        public: &[u8],
        data: &[u8],
        flags: u32,
        vault: &mut dyn Vault,
    ) -> Option<Vec<u8>> {
        let field = if let Some(held) = self.held.iter().find(|held| held.public == public) {
            sign(&held.key, data, flags)?
        } else {
            if self.hidden.contains(public) {
                return None;
            }
            let stored = vault.keys().into_iter().find(|stored| stored.public == public)?;
            let private = PrivateKey::from_openssh(vault.private(&stored.name)?.as_bytes()).ok()?;
            // The public line of an entry is the person's to write: the
            // signature must be by the key asked for.
            if public_of(private.key_data())? != public {
                return None;
            }
            sign(private.key_data(), data, flags)?
        };
        Some(protocol::frame(protocol::SIGN_RESPONSE, &field))
    }
}

fn done() -> Vec<u8> {
    protocol::frame(protocol::SUCCESS, &[])
}

#[cfg(test)]
mod tests;
