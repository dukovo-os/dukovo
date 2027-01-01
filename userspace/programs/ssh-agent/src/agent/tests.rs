// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use signature::Verifier;
use ssh_key::encoding::Decode;
use ssh_key::private::Ed25519Keypair;

use super::*;

/// A keyring of one Ed25519 key, which can be locked.
pub(crate) struct Ring {
    pub(crate) locked: bool,
}

fn private(seed: u8) -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
}

fn public(seed: u8) -> Vec<u8> {
    public_of(private(seed).key_data()).unwrap()
}

impl Vault for Ring {
    fn keys(&mut self) -> Vec<Stored> {
        let key = Stored { name: "work".into(), public: public(1) };
        if self.locked { Vec::new() } else { vec![key] }
    }

    fn private(&mut self, name: &str) -> Option<Zeroizing<String>> {
        let line = private(1).to_openssh(ssh_key::LineEnding::LF).ok()?;
        (!self.locked && name == "work").then_some(line)
    }
}

pub(crate) fn now() -> (Instant, SystemTime) {
    (Instant::now(), SystemTime::now())
}

fn ask(agent: &mut Agent, ring: &mut Ring, request: Request) -> Vec<u8> {
    agent.answer(request, ring, &[], now()).frame
}

/// How many keys are listed.
fn listed(agent: &mut Agent, ring: &mut Ring) -> u8 {
    ask(agent, ring, Request::List)[8]
}

fn add(seed: u8, lifetime: Option<u32>) -> Request {
    let key = Box::new(private(seed).key_data().clone());
    Request::Add { key, comment: "added".into(), lifetime }
}

fn sign_request(seed: u8) -> Request {
    Request::Sign { key: public(seed), data: b"session".to_vec(), flags: 0 }
}

/// Whether the answer is a signature of `session` by the key `seed`.
fn signed(answer: &[u8], seed: u8) -> bool {
    if answer[4] != protocol::SIGN_RESPONSE {
        return false;
    }
    let mut blob = &answer[9..];
    let signature = Signature::decode(&mut blob).unwrap();
    private(seed).public_key().key_data().verify(b"session", &signature).is_ok()
}

#[test]
fn the_keyrings_key_signs_until_the_keyring_is_locked() {
    let (mut agent, mut ring) = (Agent::default(), Ring { locked: false });
    assert_eq!(listed(&mut agent, &mut ring), 1);
    assert!(signed(&ask(&mut agent, &mut ring, sign_request(1)), 1));
    ring.locked = true;
    assert_eq!(listed(&mut agent, &mut ring), 0);
    assert_eq!(ask(&mut agent, &mut ring, sign_request(1))[4], protocol::FAILURE);
}

#[test]
fn an_added_key_goes_when_removed_and_when_its_time_is_over() {
    let (mut agent, mut ring) = (Agent::default(), Ring { locked: true });
    assert_eq!(ask(&mut agent, &mut ring, add(2, None))[4], protocol::SUCCESS);
    assert_eq!(ask(&mut agent, &mut ring, add(2, None))[4], protocol::SUCCESS);
    assert_eq!(listed(&mut agent, &mut ring), 1);
    assert!(signed(&ask(&mut agent, &mut ring, sign_request(2)), 2));
    let remove = || Request::Remove { key: public(2) };
    assert_eq!(ask(&mut agent, &mut ring, remove())[4], protocol::SUCCESS);
    assert_eq!(ask(&mut agent, &mut ring, remove())[4], protocol::FAILURE);
    assert!(!agent.holds_something(now()));

    ask(&mut agent, &mut ring, add(3, Some(60)));
    let later = (Instant::now(), SystemTime::now() + Duration::from_secs(61));
    assert!(agent.holds_something(now()));
    assert!(!agent.holds_something(later), "slept through its lifetime");
}

#[test]
fn a_removed_key_of_the_keyring_stays_hidden() {
    let (mut agent, mut ring) = (Agent::default(), Ring { locked: false });
    ask(&mut agent, &mut ring, Request::Remove { key: public(1) });
    assert_eq!(listed(&mut agent, &mut ring), 0);
    assert_eq!(ask(&mut agent, &mut ring, sign_request(1))[4], protocol::FAILURE);
}

#[test]
fn a_locked_agent_does_nothing_until_the_same_words() {
    let (mut agent, mut ring) = (Agent::default(), Ring { locked: false });
    let words = |text: &str| Zeroizing::new(text.as_bytes().to_vec());
    ask(&mut agent, &mut ring, Request::Lock(words("open sesame")));
    assert!(agent.holds_something(now()), "ending would unlock it");
    assert_eq!(listed(&mut agent, &mut ring), 0);
    assert_eq!(ask(&mut agent, &mut ring, sign_request(1))[4], protocol::FAILURE);
    assert_eq!(ask(&mut agent, &mut ring, add(2, None))[4], protocol::FAILURE);
    let wrong = agent.answer(Request::Unlock(words("open")), &mut ring, &[], now());
    assert_eq!(wrong.frame[4], protocol::FAILURE);
    assert!(wrong.delay > Duration::ZERO);
    let open = ask(&mut agent, &mut ring, Request::Unlock(words("open sesame")));
    assert_eq!((open[4], listed(&mut agent, &mut ring)), (protocol::SUCCESS, 1));
}

/// A 2048-bit key made for this test alone, and nowhere used.
const RSA: &str = include_str!("rsa-test-key");

/// The flags choose the hash; without one nothing is signed, as SHA-1's
/// form is not made.
#[test]
fn an_rsa_key_signs_with_the_hash_asked_for() {
    let key = PrivateKey::from_openssh(RSA.as_bytes()).unwrap();
    for (flags, hash) in
        [(protocol::RSA_SHA2_256, HashAlg::Sha256), (protocol::RSA_SHA2_512, HashAlg::Sha512)]
    {
        let field = sign(key.key_data(), b"session", flags).unwrap();
        let mut blob = &field[4..];
        let signature = Signature::decode(&mut blob).unwrap();
        assert_eq!(signature.algorithm(), Algorithm::Rsa { hash: Some(hash) });
        let KeypairData::Rsa(pair) = key.key_data() else { panic!() };
        let number = |n: &Mpint| BoxedUint::from_be_slice_vartime(n.as_positive_bytes().unwrap());
        let public = rsa::PublicKey::new(number(pair.public().n()), number(pair.public().e()));
        let public = public.unwrap();
        let bytes = signature.as_bytes();
        let sent = rsa::pkcs1v15::Signature::try_from(bytes).unwrap();
        let verified = match hash {
            HashAlg::Sha256 => {
                rsa::pkcs1v15::VerifyingKey::<Sha256>::new(public).verify(b"session", &sent)
            }
            _ => rsa::pkcs1v15::VerifyingKey::<Sha512>::new(public).verify(b"session", &sent),
        };
        assert!(verified.is_ok());
    }
    assert!(sign(key.key_data(), b"session", 0).is_none());
}
