// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the agent does with each request. Its keys are those of the
//! person's keyring, asked for anew at each list and signature so that a
//! locked keyring offers none, and those `ssh-add` gave it, which it holds
//! in memory. It offers those of smart cards after them, and leaves their
//! signatures to its caller, as a card takes its time.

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

use crate::cards::CardKey;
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
    /// The signature that was asked for, if the agent does not have the key
    /// and a smart card may. The frame is the refusal if none does.
    pub wanted: Option<Wanted>,
}

/// A signature by a key that the agent does not have.
pub struct Wanted {
    /// The public key, as SSH sends one.
    pub key: Vec<u8>,
    /// What to sign.
    pub data: Vec<u8>,
    /// Which hash, for RSA.
    pub flags: u32,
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

    /// Answers `request`. `cards` are the keys of smart cards, which it does
    /// not need for a signature.
    pub fn answer(
        &mut self,
        request: Request,
        vault: &mut dyn Vault,
        cards: &[CardKey],
        now: (Instant, SystemTime),
    ) -> Reply {
        self.held.retain(|held| !held.over(now));
        let mut delay = Duration::ZERO;
        let mut wanted = None;
        let frame = if self.locked.is_some() {
            match request {
                // A locked agent says it has no key, as OpenSSH's.
                Request::List => Some(protocol::frame(protocol::IDENTITIES_ANSWER, &[0; 4])),
                Request::Unlock(words) => self.unlock(&words, &mut delay),
                _ => None,
            }
        } else {
            self.unlocked(request, vault, cards, &mut wanted, now)
        };
        let frame = frame.unwrap_or_else(|| protocol::frame(protocol::FAILURE, &[]));
        Reply { frame, delay, wanted }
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
        cards: &[CardKey],
        wanted: &mut Option<Wanted>,
        now: (Instant, SystemTime),
    ) -> Option<Vec<u8>> {
        match request {
            Request::List => Some(self.list(vault, cards)),
            Request::Sign { key, data, flags } => {
                let wants = Wanted { key, data, flags };
                match self.sign_with(&wants, vault) {
                    Found::Here(signed) => signed,
                    Found::NotHere => {
                        *wanted = Some(wants);
                        None
                    }
                }
            }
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
                let stored = vault.keys().iter().any(|stored| stored.public == key)
                    || cards.iter().any(|card| card.public == key);
                if stored {
                    self.hidden.insert(key);
                }
                (stored || self.held.len() < before).then(done)
            }
            Request::RemoveAll => {
                self.held.clear();
                self.hidden.extend(vault.keys().into_iter().map(|stored| stored.public));
                self.hidden.extend(cards.iter().map(|card| card.public.clone()));
                Some(done())
            }
            Request::Lock(words) => {
                self.locked = Some(words);
                Some(done())
            }
            Request::Unlock(_) | Request::Unsupported => None,
        }
    }

    /// The keys offered: those in memory, then the keyring's, then the
    /// cards'.
    fn list(&self, vault: &mut dyn Vault, cards: &[CardKey]) -> Vec<u8> {
        let stored = vault.keys();
        let mut seen = HashSet::new();
        let held = self.held.iter().map(|held| (&held.public, held.comment.as_str()));
        let stored = stored.iter().map(|stored| (&stored.public, stored.name.as_str()));
        let cards = cards.iter().map(|card| (&card.public, card.comment.as_str()));
        let kept = stored.chain(cards).filter(|(public, _)| !self.hidden.contains(*public));
        let all = held.chain(kept);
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

    fn sign_with(&self, wanted: &Wanted, vault: &mut dyn Vault) -> Found {
        let Wanted { key: public, data, flags } = wanted;
        let signed = |field: Vec<u8>| protocol::frame(protocol::SIGN_RESPONSE, &field);
        if let Some(held) = self.held.iter().find(|held| held.public == *public) {
            return Found::Here(sign(&held.key, data, *flags).map(signed));
        }
        if self.hidden.contains(public) {
            return Found::Here(None);
        }
        let Some(stored) = vault.keys().into_iter().find(|stored| stored.public == *public) else {
            return Found::NotHere;
        };
        let field = vault.private(&stored.name).and_then(|private| {
            let private = PrivateKey::from_openssh(private.as_bytes()).ok()?;
            // The public line of an entry is the person's to write: the
            // signature must be by the key asked for.
            let same = public_of(private.key_data())? == *public;
            if same { sign(private.key_data(), data, *flags) } else { None }
        });
        Found::Here(field.map(signed))
    }
}

/// Whether the agent has a key.
enum Found {
    /// It does, and this came of it, or nothing.
    Here(Option<Vec<u8>>),
    /// It does not.
    NotHere,
}

fn done() -> Vec<u8> {
    protocol::frame(protocol::SUCCESS, &[])
}

#[cfg(test)]
pub(crate) mod tests;
