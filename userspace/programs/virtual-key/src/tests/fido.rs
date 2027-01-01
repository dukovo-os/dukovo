// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use p256::ecdsa::signature::hazmat::PrehashVerifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::{PublicKey, SecretKey};

use super::key;
use crate::cbor::{self, Value, named, numbered};
use crate::crypto::{self, Shared};
use crate::ctap::status;
use crate::{Options, VirtualKey};

const BROADCAST: u32 = 0xffff_ffff;
const PING: u8 = 0x81;
const INIT: u8 = 0x86;
const CBOR: u8 = 0x90;
const CANCEL: u8 = 0x91;
const KEEPALIVE: u8 = 0xbb;
const ERROR: u8 = 0xbf;

fn reports(channel: u32, command: u8, data: &[u8]) -> Vec<[u8; 64]> {
    let mut first = [0; 64];
    first[..4].copy_from_slice(&channel.to_be_bytes());
    first[4] = command;
    first[5..7].copy_from_slice(&(data.len() as u16).to_be_bytes());
    let head = data.len().min(57);
    first[7..7 + head].copy_from_slice(&data[..head]);
    let mut all = vec![first];
    for (sequence, part) in data[head..].chunks(59).enumerate() {
        let mut report = [0; 64];
        report[..4].copy_from_slice(&channel.to_be_bytes());
        report[4] = sequence as u8;
        report[5..5 + part.len()].copy_from_slice(part);
        all.push(report);
    }
    all
}

/// The next message from the key: its channel, command and data.
fn receive(key: &mut VirtualKey) -> Option<(u32, u8, Vec<u8>)> {
    let first = key.report_to_host()?;
    let channel = u32::from_be_bytes(first[..4].try_into().unwrap());
    let length = usize::from(u16::from_be_bytes([first[5], first[6]]));
    let mut data = first[7..7 + length.min(57)].to_vec();
    while data.len() < length {
        let next = key.report_to_host().unwrap();
        data.extend(&next[5..5 + (length - data.len()).min(59)]);
    }
    Some((channel, first[4], data))
}

fn send(key: &mut VirtualKey, channel: u32, command: u8, data: &[u8]) {
    for report in reports(channel, command, data) {
        key.report_from_host(&report);
    }
}

fn open(key: &mut VirtualKey) -> u32 {
    send(key, BROADCAST, INIT, b"12345678");
    let (_, command, data) = receive(key).unwrap();
    assert_eq!((command, &data[..8], data[12]), (INIT, &b"12345678"[..], 2));
    u32::from_be_bytes(data[8..12].try_into().unwrap())
}

#[test]
fn messages_of_every_length_cross_and_wrong_framing_is_refused() {
    let mut key = key(Options::default());
    let channel = open(&mut key);
    for length in [0, 57, 58, 116, 117, 7609] {
        let data: Vec<u8> = (0..length).map(|i| i as u8).collect();
        send(&mut key, channel, PING, &data);
        assert_eq!(receive(&mut key), Some((channel, PING, data)));
    }
    let error = |key: &mut VirtualKey, report: [u8; 64], code: u8| {
        key.report_from_host(&report);
        let (_, command, data) = receive(key).unwrap();
        assert_eq!((command, data), (ERROR, vec![code]));
    };
    let mut long = reports(channel, PING, &[]).remove(0);
    long[5..7].copy_from_slice(&7610_u16.to_be_bytes());
    error(&mut key, long, 0x03);
    error(&mut key, reports(channel + 1, PING, &[]).remove(0), 0x0b);
    error(&mut key, reports(BROADCAST, PING, &[]).remove(0), 0x0b);
    error(&mut key, reports(channel, 0x83, &[0; 7]).remove(0), 0x01);
    // A report out of order ends the message.
    let parts = reports(channel, PING, &[0; 200]);
    key.report_from_host(&parts[0]);
    error(&mut key, parts[2], 0x04);
    key.report_from_host(&parts[1]);
    assert_eq!(key.report_to_host(), None);
    // While one channel's message is under way, another is told to wait.
    let other = open(&mut key);
    key.report_from_host(&parts[0]);
    error(&mut key, reports(other, PING, b"x").remove(0), 0x06);
    // The rest never comes.
    key.tick(499);
    assert_eq!(key.report_to_host(), None);
    key.tick(1);
    assert_eq!(receive(&mut key), Some((channel, ERROR, vec![0x05])));
}

/// The computer's end: a channel, and the key's answers to CBOR requests.
struct Host {
    key: VirtualKey,
    channel: u32,
    protocol: u8,
}

impl Host {
    fn new(pin: Option<&'static str>, protocol: u8) -> Host {
        let mut key = key(Options { pin, ..Options::default() });
        let channel = open(&mut key);
        Host { key, channel, protocol }
    }

    fn send(&mut self, command: u8, parameters: Option<Value>) {
        let mut request = vec![command];
        if let Some(parameters) = parameters {
            request.extend(cbor::encode(&parameters));
        }
        send(&mut self.key, self.channel, CBOR, &request);
    }

    /// The status and the answer, after a touch if the key asks for one.
    fn answer(&mut self) -> (u8, Option<Value>) {
        if self.key.wants_touch() {
            self.key.touch();
        }
        let (_, command, data) = receive(&mut self.key).unwrap();
        assert_eq!(command, CBOR);
        (data[0], cbor::decode(&data[1..]))
    }

    fn call(&mut self, command: u8, parameters: Value) -> Result<Value, u8> {
        self.send(command, Some(parameters));
        match self.answer() {
            (status::OK, answer) => Ok(answer.unwrap_or(Value::Bool(true))),
            (status, _) => Err(status),
        }
    }

    fn client_pin(&mut self, subcommand: i64, more: Vec<(i64, Value)>) -> Result<Value, u8> {
        let mut pairs =
            vec![(1, Value::Integer(self.protocol.into())), (2, Value::Integer(subcommand))];
        pairs.extend(more);
        self.call(0x06, numbered(pairs))
    }

    /// The secret shared with the key, and this end's COSE key.
    fn agree(&mut self) -> (Shared, Value) {
        let answer = self.client_pin(2, Vec::new()).unwrap();
        let theirs = public(answer.get(&Value::Integer(1)).unwrap());
        let ours = crypto::new_key();
        let shared = Shared::new(self.protocol, &crypto::agreed(&ours, &theirs));
        (shared, cose(&ours))
    }

    /// Asks for a token with `permissions` at `rp_id`.
    fn token(&mut self, pin: &str, permissions: i64, rp_id: &str) -> Result<Vec<u8>, u8> {
        let (shared, ours) = self.agree();
        let hash = shared.encrypt(&crypto::sha256(&[pin.as_bytes()])[..16]).unwrap();
        let answer = self.client_pin(
            9,
            vec![
                (3, ours),
                (6, Value::Bytes(hash)),
                (9, Value::Integer(permissions)),
                (10, Value::text(rp_id)),
            ],
        )?;
        let Some(Value::Bytes(token)) = answer.get(&Value::Integer(2)) else { panic!() };
        Ok(shared.decrypt(token).unwrap().to_vec())
    }

    fn prove(&self, secret: &[u8], message: &[u8]) -> Value {
        let mut proof = crypto::hmac(secret, &[message]).to_vec();
        proof.truncate(if self.protocol == 1 { 16 } else { 32 });
        Value::Bytes(proof)
    }

    fn make(&mut self, token: Option<&[u8]>, excluded: &[Vec<u8>]) -> Result<Value, u8> {
        let mut pairs = vec![
            (1, Value::bytes(&HASH)),
            (2, named([("id", Value::text(RP))])),
            (3, named([("id", Value::bytes(b"user"))])),
            (
                4,
                Value::Array(vec![named([
                    ("alg", Value::Integer(-7)),
                    ("type", Value::text("public-key")),
                ])]),
            ),
            (5, descriptors(excluded)),
        ];
        if let Some(token) = token {
            pairs.push((8, self.prove(token, &HASH)));
            pairs.push((9, Value::Integer(self.protocol.into())));
        }
        self.call(0x01, numbered(pairs))
    }

    fn assert(
        &mut self,
        rp_id: &str,
        id: &[u8],
        token: Option<&[u8]>,
        extensions: Option<Value>,
    ) -> Result<Value, u8> {
        let mut pairs = vec![
            (1, Value::text(rp_id)),
            (2, Value::bytes(&HASH)),
            (3, descriptors(&[id.to_vec()])),
        ];
        if let Some(extensions) = extensions {
            pairs.push((4, extensions));
        }
        if let Some(token) = token {
            pairs.push((6, self.prove(token, &HASH)));
            pairs.push((7, Value::Integer(self.protocol.into())));
        }
        self.call(0x02, numbered(pairs))
    }

    /// The outputs of `hmac-secret` for `salts`, and the flags.
    fn secrets(&mut self, id: &[u8], token: Option<&[u8]>, salts: &[u8]) -> (Vec<u8>, u8) {
        let (shared, ours) = self.agree();
        let sent = shared.encrypt(salts).unwrap();
        let proof = self.prove(shared.proof_key(), &sent);
        let input = numbered([
            (1, ours),
            (2, Value::Bytes(sent)),
            (3, proof),
            (4, Value::Integer(self.protocol.into())),
        ]);
        let extensions = Some(named([("hmac-secret", input)]));
        let answer = self.assert(RP, id, token, extensions).unwrap();
        let data = data_of(&answer);
        let extensions = cbor::decode(&data[37..]).unwrap();
        let Some(Value::Bytes(output)) = extensions.get(&Value::text("hmac-secret")) else {
            panic!()
        };
        (shared.decrypt(output).unwrap().to_vec(), data[32])
    }
}

const RP: &str = "example.org";
const HASH: [u8; 32] = [7; 32];

fn public(cose: &Value) -> PublicKey {
    let coordinate = |n| match cose.get(&Value::Integer(n)) {
        Some(Value::Bytes(bytes)) => bytes.clone(),
        _ => panic!("no coordinate"),
    };
    PublicKey::from_sec1_bytes(&[vec![4], coordinate(-2), coordinate(-3)].concat()).unwrap()
}

fn cose(key: &SecretKey) -> Value {
    let (x, y) = crypto::coordinates(&key.public_key());
    numbered([
        (1, Value::Integer(2)),
        (3, Value::Integer(-25)),
        (-1, Value::Integer(1)),
        (-2, Value::bytes(&x)),
        (-3, Value::bytes(&y)),
    ])
}

fn descriptors(ids: &[Vec<u8>]) -> Value {
    let one = |id: &Vec<u8>| named([("id", Value::bytes(id)), ("type", Value::text("public-key"))]);
    Value::Array(ids.iter().map(one).collect())
}

fn data_of(answer: &Value) -> Vec<u8> {
    let Some(Value::Bytes(data)) = answer.get(&Value::Integer(2)) else { panic!() };
    data.clone()
}

/// The credential's ID and public key from a registration.
fn registered(answer: &Value) -> (Vec<u8>, PublicKey) {
    let data = data_of(answer);
    let length = usize::from(u16::from_be_bytes([data[53], data[54]]));
    let id = data[55..55 + length].to_vec();
    (id, public(&cbor::decode(&data[55 + length..]).unwrap()))
}

/// Whether the DER signature is `key`'s over the data and the client hash.
pub(super) fn signed(key: &PublicKey, message: &[u8], der: &[u8]) -> bool {
    let mut numbers = [0; 64];
    let mut rest = &der[2..];
    for half in numbers.chunks_mut(32) {
        let (number, after) = rest[2..].split_at(usize::from(rest[1]));
        let digits = &number[usize::from(number[0] == 0)..];
        half[32 - digits.len()..].copy_from_slice(digits);
        rest = after;
    }
    let signature = Signature::from_slice(&numbers).unwrap();
    VerifyingKey::from(key).verify_prehash(&crypto::sha256(&[message]), &signature).is_ok()
}

#[test]
fn a_credential_signs_for_its_party_alone() {
    for protocol in [1, 2] {
        let mut host = Host::new(Some("1234"), protocol);
        // With a PIN set, none is made without it.
        assert_eq!(host.make(None, &[]), Err(status::PUAT_REQUIRED));
        let token = host.token("1234", 1, RP).unwrap();
        let (id, public) = registered(&host.make(Some(&token), &[]).unwrap());
        let token = host.token("1234", 2, RP).unwrap();
        let answer = host.assert(RP, &id, Some(&token), None).unwrap();
        let data = data_of(&answer);
        // Present and verified, and the counter went up.
        assert_eq!((data[32], &data[33..37]), (0x05, &[0, 0, 0, 2][..]));
        let Some(Value::Bytes(signature)) = answer.get(&Value::Integer(3)) else { panic!() };
        assert!(signed(&public, &[&data[..], &HASH].concat(), signature));
        assert_eq!(host.assert("other.org", &id, None, None), Err(status::NO_CREDENTIALS));
        let mut changed = id.clone();
        changed[20] ^= 1;
        assert_eq!(host.assert(RP, &changed, None, None), Err(status::NO_CREDENTIALS));
        let mut another = Host::new(None, protocol);
        assert_eq!(another.assert(RP, &id, None, None), Err(status::NO_CREDENTIALS));
        // What it holds stays when it is pulled out.
        host.key.replug();
        host.channel = open(&mut host.key);
        assert!(host.assert(RP, &id, None, None).is_ok());
    }
}

#[test]
fn a_token_allows_one_touch_what_it_was_asked_for() {
    let mut host = Host::new(Some("1234"), 2);
    let token = host.token("1234", 1, RP).unwrap();
    let (id, _) = registered(&host.make(Some(&token), &[]).unwrap());
    // Used up by the touch.
    assert_eq!(host.make(Some(&token), &[]), Err(status::PIN_AUTH_INVALID));
    // For making, not for asserting; and for its own party.
    let token = host.token("1234", 1, RP).unwrap();
    assert_eq!(host.assert(RP, &id, Some(&token), None), Err(status::PIN_AUTH_INVALID));
    let token = host.token("1234", 2, "other.org").unwrap();
    assert_eq!(host.assert(RP, &id, Some(&token), None), Err(status::PIN_AUTH_INVALID));
    // One that waits 30 s unused is gone.
    let token = host.token("1234", 2, RP).unwrap();
    host.key.tick(30_000);
    assert_eq!(host.assert(RP, &id, Some(&token), None), Err(status::PIN_AUTH_INVALID));
    assert_eq!(host.token("1234", 4, RP), Err(status::UNAUTHORIZED_PERMISSION));
}

#[test]
fn an_excluded_credential_is_said_only_after_a_touch() {
    let mut host = Host::new(None, 2);
    let (id, _) = registered(&host.make(None, &[]).unwrap());
    let excluded = numbered([
        (1, Value::bytes(&HASH)),
        (2, named([("id", Value::text(RP))])),
        (3, named([("id", Value::bytes(b"user"))])),
        (
            4,
            Value::Array(vec![named([
                ("alg", Value::Integer(-7)),
                ("type", Value::text("public-key")),
            ])]),
        ),
        (5, descriptors(&[id])),
    ]);
    host.send(0x01, Some(excluded));
    assert!(host.key.wants_touch());
    assert_eq!(host.answer().0, status::CREDENTIAL_EXCLUDED);
}

#[test]
fn without_a_touch_there_is_keepalive_then_nothing() {
    let mut host = Host::new(None, 2);
    let channel = host.channel;
    // Selection: waits for a touch.
    host.send(0x0b, None);
    assert!(host.key.wants_touch());
    assert_eq!(host.key.report_to_host(), None);
    host.key.tick(99);
    assert_eq!(host.key.report_to_host(), None);
    host.key.tick(1);
    assert_eq!(receive(&mut host.key), Some((channel, KEEPALIVE, vec![2])));
    let other = open(&mut host.key);
    send(&mut host.key, other, PING, b"x");
    assert_eq!(receive(&mut host.key), Some((other, ERROR, vec![0x06])));
    // Another channel cannot cancel it.
    send(&mut host.key, other, CANCEL, &[]);
    assert!(host.key.wants_touch());
    send(&mut host.key, channel, CANCEL, &[]);
    assert_eq!(receive(&mut host.key), Some((channel, CBOR, vec![status::KEEPALIVE_CANCEL])));
    host.send(0x0b, None);
    host.key.tick(29_999);
    assert_eq!(receive(&mut host.key), Some((channel, KEEPALIVE, vec![2])));
    host.key.tick(1);
    assert_eq!(receive(&mut host.key), Some((channel, CBOR, vec![status::USER_ACTION_TIMEOUT])));
    // A touch that comes late counts for nothing.
    host.key.touch();
    assert_eq!(host.key.report_to_host(), None);
}

#[test]
fn three_wrong_pins_need_a_replug_and_eight_block() {
    let mut host = Host::new(Some("1234"), 2);
    let retries =
        |host: &mut Host| host.client_pin(1, Vec::new()).unwrap().get(&Value::Integer(3)).cloned();
    for (wrong, expected) in [
        status::PIN_INVALID,
        status::PIN_INVALID,
        status::PIN_AUTH_BLOCKED,
        status::PIN_AUTH_BLOCKED,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(host.token("0000", 1, RP), Err(expected), "{wrong}");
    }
    // The fourth spent nothing, and the right PIN does not help.
    assert_eq!(retries(&mut host), Some(Value::Integer(5)));
    assert_eq!(host.token("1234", 1, RP), Err(status::PIN_AUTH_BLOCKED));
    host.key.replug();
    host.channel = open(&mut host.key);
    assert!(host.token("1234", 1, RP).is_ok());
    assert_eq!(retries(&mut host), Some(Value::Integer(8)));
    for _ in 0..7 {
        assert_ne!(host.token("0000", 1, RP), Err(status::PIN_BLOCKED));
        host.key.replug();
        host.channel = open(&mut host.key);
    }
    assert_eq!(host.token("0000", 1, RP), Err(status::PIN_BLOCKED));
    host.key.replug();
    host.channel = open(&mut host.key);
    assert_eq!(host.token("1234", 1, RP), Err(status::PIN_BLOCKED));
}

#[test]
fn a_pin_is_set_once_and_changed_with_the_old_one() {
    let mut host = Host::new(None, 1);
    assert_eq!(host.token("1234", 1, RP), Err(status::PIN_NOT_SET));
    let new = |shared: &Shared, pin: &str| {
        let mut padded = [0; 64];
        padded[..pin.len()].copy_from_slice(pin.as_bytes());
        shared.encrypt(&padded).unwrap()
    };
    let set = |host: &mut Host, pin: &str| {
        let (shared, ours) = host.agree();
        let sent = new(&shared, pin);
        let proof = host.prove(shared.proof_key(), &sent);
        host.client_pin(3, vec![(3, ours), (4, proof), (5, Value::Bytes(sent))])
    };
    assert_eq!(set(&mut host, "123"), Err(status::PIN_POLICY_VIOLATION));
    assert!(set(&mut host, "1234").is_ok());
    assert_eq!(set(&mut host, "5678"), Err(status::PIN_AUTH_INVALID));
    let (shared, ours) = host.agree();
    let sent = new(&shared, "abcd");
    let old = shared.encrypt(&crypto::sha256(&[b"1234"])[..16]).unwrap();
    let proof = host.prove(shared.proof_key(), &[&sent[..], &old].concat());
    let pairs = vec![(3, ours), (4, proof), (5, Value::Bytes(sent)), (6, Value::Bytes(old))];
    assert!(host.client_pin(4, pairs).is_ok());
    assert_eq!(host.token("1234", 1, RP), Err(status::PIN_INVALID));
    assert!(host.token("abcd", 1, RP).is_ok());
}

#[test]
fn a_secret_follows_from_the_credential_the_salt_and_the_pin() {
    for protocol in [1, 2] {
        let mut host = Host::new(Some("1234"), protocol);
        let token = host.token("1234", 1, RP).unwrap();
        let (id, _) = registered(&host.make(Some(&token), &[]).unwrap());
        let (one, flags) = host.secrets(&id, None, &[1; 32]);
        assert_eq!((one.len(), flags), (32, 0x81));
        let (two, _) = host.secrets(&id, None, &[[1; 32], [2; 32]].concat());
        assert_eq!((two.len(), &two[..32]), (64, &one[..]));
        assert_ne!(&two[32..], &one[..]);
        // The PIN gives another secret than a touch alone.
        let token = host.token("1234", 2, RP).unwrap();
        let (verified, flags) = host.secrets(&id, Some(&token), &[1; 32]);
        assert_eq!(flags, 0x85);
        assert_ne!(verified, one);
    }
}

#[test]
fn what_no_platform_should_send_is_refused() {
    let mut host = Host::new(None, 2);
    let answers = |host: &mut Host, request: &[u8]| {
        send(&mut host.key, host.channel, CBOR, request);
        host.answer().0
    };
    // Keys out of order, a number longer than it needs, an open length, and
    // something after the map.
    for request in [
        &[0x02, 0xa2, 0x02, 0x00, 0x01, 0x00][..],
        &[0x02, 0xa1, 0x18, 0x01, 0x00],
        &[0x02, 0xbf, 0xff],
        &[0x02, 0xa0, 0x00],
    ] {
        assert_eq!(answers(&mut host, request), status::INVALID_CBOR, "{request:x?}");
    }
    assert_eq!(answers(&mut host, &[0x02, 0xa0]), status::MISSING_PARAMETER);
    // Reset, getNextAssertion, and a command there is none of.
    assert_eq!(answers(&mut host, &[0x07]), status::NOT_ALLOWED);
    assert_eq!(answers(&mut host, &[0x08]), status::NOT_ALLOWED);
    assert_eq!(answers(&mut host, &[0x41]), status::INVALID_COMMAND);
}
