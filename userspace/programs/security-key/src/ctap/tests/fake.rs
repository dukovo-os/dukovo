// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small security key in software: CTAPHID and as much of CTAP2 as the
//! tests ask for. Its side of the PIN protocols is written from CTAP 2.1
//! and not with the code under test, and it refuses what a real key would.

use std::collections::VecDeque;
use std::io;
use std::time::Instant;

use aes::Aes256;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use hmac::{Hmac, KeyInit, Mac};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};

use crate::cbor::{self, Item};
use crate::hid::{REPORT, Reports};

pub const RP: &str = "login.dukovo";

/// An answer that no honest key gives.
#[derive(Clone, Copy, Debug)]
pub enum Lie {
    OtherRp,
    NotVerified,
    OtherCredential,
}

type Status = u8;

pub struct Fake {
    pub protocols: Vec<u64>,
    /// Whether it gives tokens with permissions.
    pub tokens: bool,
    /// Whether it has a fingerprint reader with a finger in it.
    pub reader: bool,
    pub pin: Option<String>,
    pub tries: u8,
    pub in_a_row: u8,
    pub min_pin: u64,
    pub force_change: bool,
    pub max_list: usize,
    pub credentials: Vec<Vec<u8>>,
    pub lie: Option<Lie>,
    pub touches: usize,
    /// The commands it was given.
    pub asked: Vec<u8>,
    token: Vec<u8>,
    request: Vec<u8>,
    length: usize,
    replies: VecDeque<[u8; REPORT]>,
}

/// What `hmac-secret` derives from `salt` for a credential.
pub fn derived(credential: &[u8], salt: &[u8]) -> Vec<u8> {
    hmac(credential, salt)
}

fn hmac(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
    mac.update(message);
    mac.finalize().into_bytes().to_vec()
}

/// The key's side of one agreement.
struct Shared {
    protocol: u64,
    proof: Vec<u8>,
    encryption: [u8; 32],
}

/// The key's private key of the agreement, fixed.
fn own_key() -> SecretKey {
    SecretKey::from_slice(&[0x11; 32]).unwrap()
}

impl Shared {
    fn new(protocol: u64, theirs: &[(Item<'_>, Item<'_>)]) -> Shared {
        let mut point = vec![4];
        point.extend(bytes(theirs, -2).unwrap());
        point.extend(bytes(theirs, -3).unwrap());
        let theirs = PublicKey::from_sec1_bytes(&point).unwrap();
        let agreed = p256::ecdh::diffie_hellman(own_key().to_nonzero_scalar(), theirs.as_affine());
        let z = agreed.raw_secret_bytes();
        let (proof, encryption) = if protocol == 1 {
            (Sha256::digest(z).to_vec(), Sha256::digest(z).into())
        } else {
            let extracted = hmac(&[0; 32], z);
            let proof = hmac(&extracted, b"CTAP2 HMAC key\x01");
            let encryption = hmac(&extracted, b"CTAP2 AES key\x01");
            (proof, encryption.try_into().unwrap())
        };
        Shared { protocol, proof, encryption }
    }

    fn open(&self, sealed: &[u8]) -> Vec<u8> {
        let (iv, sealed) = if self.protocol == 1 {
            ([0; 16], sealed)
        } else {
            let (iv, rest) = sealed.split_first_chunk::<16>().unwrap();
            (*iv, rest)
        };
        let mut plain = sealed.to_vec();
        cbc::Decryptor::<Aes256>::new(&self.encryption.into(), &iv.into())
            .decrypt_padded::<NoPadding>(&mut plain)
            .unwrap();
        plain
    }

    fn seal(&self, plain: &[u8]) -> Vec<u8> {
        let iv = if self.protocol == 1 { [0; 16] } else { [0x22; 16] };
        let mut sealed = plain.to_vec();
        cbc::Encryptor::<Aes256>::new(&self.encryption.into(), &iv.into())
            .encrypt_padded::<NoPadding>(&mut sealed, plain.len())
            .unwrap();
        if self.protocol == 1 { sealed } else { [&iv[..], &sealed].concat() }
    }
}

fn proof(protocol: u64, key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut proof = hmac(key, message);
    proof.truncate(if protocol == 1 { 16 } else { 32 });
    proof
}

type Pairs<'a> = [(Item<'a>, Item<'a>)];

fn get<'m, 'a>(map: &'m Pairs<'a>, number: i64) -> Option<&'m Item<'a>> {
    map.iter().find(|(key, _)| key.integer() == Some(number)).map(|(_, value)| value)
}

fn named<'m, 'a>(map: &'m Pairs<'a>, name: &str) -> Option<&'m Item<'a>> {
    map.iter().find(|(key, _)| *key == Item::Text(name)).map(|(_, value)| value)
}

fn bytes<'a>(map: &Pairs<'a>, number: i64) -> Option<&'a [u8]> {
    match get(map, number) {
        Some(&Item::Bytes(bytes)) => Some(bytes),
        _ => None,
    }
}

/// The IDs of a list of credentials.
fn ids<'a>(list: Option<&Item<'a>>) -> Vec<&'a [u8]> {
    let Some(Item::Array(entries)) = list else { return Vec::new() };
    entries
        .iter()
        .map(|entry| {
            let Item::Map(entry) = entry else { panic!("not a descriptor") };
            let Some(&Item::Bytes(id)) = named(entry, "id") else { panic!("no id") };
            id
        })
        .collect()
}

fn answer(pairs: Vec<(i64, Item<'_>)>) -> Vec<u8> {
    let pairs = pairs.into_iter().map(|(key, value)| (Item::int(key), value)).collect();
    cbor::encode(&Item::Map(pairs))
}

impl Fake {
    pub fn new(protocols: &[u64]) -> Fake {
        Fake {
            protocols: protocols.to_vec(),
            tokens: true,
            reader: false,
            pin: None,
            tries: 8,
            in_a_row: 0,
            min_pin: 4,
            force_change: false,
            max_list: 8,
            credentials: Vec::new(),
            lie: None,
            touches: 0,
            asked: Vec::new(),
            token: vec![0x33; 32],
            request: Vec::new(),
            length: 0,
            replies: VecDeque::new(),
        }
    }

    fn info(&self) -> Vec<u8> {
        let mut options = vec![
            (Item::Text("up"), Item::Bool(true)),
            (Item::Text("clientPin"), Item::Bool(self.pin.is_some())),
            (Item::Text("pinUvAuthToken"), Item::Bool(self.tokens)),
        ];
        if self.reader {
            options.push((Item::Text("uv"), Item::Bool(true)));
        }
        let protocols = self.protocols.iter().map(|&p| Item::Unsigned(p)).collect();
        answer(vec![
            (1, Item::Array(vec![Item::Text("FIDO_2_1")])),
            (2, Item::Array(vec![Item::Text("hmac-secret")])),
            (3, Item::Bytes(&[7; 16])),
            (4, Item::Map(options)),
            (5, Item::int(2048)),
            (6, Item::Array(protocols)),
            (7, Item::Unsigned(self.max_list as u64)),
            (0x0c, Item::Bool(self.force_change)),
            (0x0d, Item::Unsigned(self.min_pin)),
        ])
    }

    /// Checks the PIN whose hash is sealed in `hash`, as a key counts tries.
    fn check_pin(&mut self, shared: &Shared, hash: &[u8]) -> Result<(), Status> {
        if self.tries == 0 {
            return Err(0x32);
        }
        if self.in_a_row == 3 {
            return Err(0x34);
        }
        self.tries -= 1;
        let pin = self.pin.as_ref().ok_or(0x35)?;
        if shared.open(hash) != Sha256::digest(pin.as_bytes())[..16] {
            self.in_a_row += 1;
            return Err(match (self.tries, self.in_a_row) {
                (0, _) => 0x32,
                (_, 3) => 0x34,
                _ => 0x31,
            });
        }
        (self.tries, self.in_a_row) = (8, 0);
        Ok(())
    }

    fn client_pin(&mut self, map: &Pairs<'_>) -> Result<Vec<u8>, Status> {
        let protocol = get(map, 1).and_then(Item::integer).unwrap() as u64;
        assert!(self.protocols.contains(&protocol));
        let subcommand = get(map, 2).and_then(Item::integer).unwrap();
        if subcommand == 1 {
            return Ok(answer(vec![(3, Item::Unsigned(self.tries.into()))]));
        }
        if subcommand == 2 {
            let point = own_key().public_key().to_sec1_point(false);
            let key = Item::Map(vec![
                (Item::int(1), Item::int(2)),
                (Item::int(3), Item::int(-25)),
                (Item::int(-1), Item::int(1)),
                (Item::int(-2), Item::Bytes(point.x().unwrap())),
                (Item::int(-3), Item::Bytes(point.y().unwrap())),
            ]);
            return Ok(answer(vec![(1, key)]));
        }
        let Some(Item::Map(theirs)) = get(map, 3) else { panic!("no key agreement") };
        let shared = Shared::new(protocol, theirs);
        match subcommand {
            3 | 4 => {
                let sealed = bytes(map, 5).unwrap();
                let mut signed = sealed.to_vec();
                if subcommand == 4 {
                    signed.extend(bytes(map, 6).unwrap());
                }
                if bytes(map, 4).unwrap() != proof(protocol, &shared.proof, &signed) {
                    return Err(0x33);
                }
                if subcommand == 4 {
                    self.check_pin(&shared, bytes(map, 6).unwrap())?;
                }
                let mut pin = shared.open(sealed);
                assert_eq!(pin.len(), 64);
                pin.truncate(pin.iter().position(|&b| b == 0).unwrap());
                self.pin = Some(String::from_utf8(pin).unwrap());
                Ok(Vec::new())
            }
            5 | 9 => {
                assert_eq!(subcommand == 9, self.tokens);
                if subcommand == 9 {
                    assert!(matches!(get(map, 9).and_then(Item::integer), Some(2 | 3)));
                    assert_eq!(get(map, 0x0a), Some(&Item::Text(RP)));
                }
                self.check_pin(&shared, bytes(map, 6).unwrap())?;
                Ok(answer(vec![(2, Item::Bytes(&shared.seal(&self.token)))]))
            }
            6 => {
                assert!(self.reader && self.tokens);
                Ok(answer(vec![(2, Item::Bytes(&shared.seal(&self.token)))]))
            }
            _ => Err(0x3e),
        }
    }

    /// Whether the person is checked: by the proof of `hash`, or by the
    /// reader that the options ask for.
    fn verified(
        &self,
        map: &Pairs<'_>,
        hash: &[u8],
        param: i64,
        options: i64,
    ) -> Result<bool, Status> {
        if let Some(given) = bytes(map, param) {
            let protocol = get(map, param + 1).and_then(Item::integer).unwrap() as u64;
            return if given == proof(protocol, &self.token, hash) { Ok(true) } else { Err(0x33) };
        }
        let uv = matches!(get(map, options), Some(Item::Map(o)) if named(o, "uv") == Some(&Item::Bool(true)));
        assert!(!uv || self.reader);
        Ok(uv)
    }

    fn auth_data(&self, flags: u8, rest: &[u8]) -> Vec<u8> {
        let rp = if matches!(self.lie, Some(Lie::OtherRp)) { "elsewhere" } else { RP };
        let mut data = Sha256::digest(rp.as_bytes()).to_vec();
        data.push(flags);
        data.extend(1u32.to_be_bytes());
        data.extend(rest);
        data
    }

    fn make(&mut self, map: &Pairs<'_>) -> Result<Vec<u8>, Status> {
        let hash = bytes(map, 1).unwrap();
        let verified = self.verified(map, hash, 8, 7)?;
        assert!(verified, "made without a check");
        let exclude = ids(get(map, 5));
        assert!(exclude.len() <= self.max_list);
        self.touches += 1;
        if exclude.iter().any(|id| self.credentials.iter().any(|c| c == id)) {
            return Err(0x19);
        }
        let id = vec![0x40 + self.credentials.len() as u8; 48];
        let mut attested = vec![7; 16];
        attested.extend(48u16.to_be_bytes());
        attested.extend(&id);
        attested.extend(cbor::encode(&Item::Map(vec![(Item::int(3), Item::int(-8))])));
        let secrets = Item::Map(vec![(Item::Text("hmac-secret"), Item::Bool(true))]);
        attested.extend(cbor::encode(&secrets));
        self.credentials.push(id);
        let data = self.auth_data(0xc5, &attested);
        Ok(answer(vec![(1, Item::Text("none")), (2, Item::Bytes(&data)), (3, Item::Map(vec![]))]))
    }

    fn assert(&mut self, map: &Pairs<'_>) -> Result<Vec<u8>, Status> {
        assert_eq!(get(map, 1), Some(&Item::Text(RP)));
        let hash = bytes(map, 2).unwrap();
        let allow = ids(get(map, 3));
        assert!(!allow.is_empty() && allow.len() <= self.max_list);
        let up = !matches!(get(map, 5), Some(Item::Map(o)) if named(o, "up") == Some(&Item::Bool(false)));
        let verified = self.verified(map, hash, 6, 5)?;
        let found = allow.iter().find(|id| self.credentials.iter().any(|c| c == *id));
        let Some(&id) = found else { return Err(0x2e) };
        let mut extensions = Vec::new();
        if let Some(Item::Map(input)) = get(map, 4) {
            assert!(up, "a secret without a touch");
            let Some(Item::Map(input)) = named(input, "hmac-secret") else { panic!("extension") };
            let Some(Item::Map(theirs)) = get(input, 1) else { panic!("no key agreement") };
            let protocol = get(input, 4).and_then(Item::integer).unwrap() as u64;
            let shared = Shared::new(protocol, theirs);
            let salt = bytes(input, 2).unwrap();
            assert_eq!(bytes(input, 3).unwrap(), proof(protocol, &shared.proof, salt));
            let secret = shared.seal(&derived(id, &shared.open(salt)));
            let output = Item::Map(vec![(Item::Text("hmac-secret"), Item::Bytes(&secret))]);
            extensions = cbor::encode(&output);
        }
        self.touches += usize::from(up);
        let mut flags = u8::from(up);
        if verified && !matches!(self.lie, Some(Lie::NotVerified)) {
            flags |= 0x04;
        }
        if !extensions.is_empty() {
            flags |= 0x80;
        }
        let data = self.auth_data(flags, &extensions);
        let other = [0xee; 32];
        let id = if matches!(self.lie, Some(Lie::OtherCredential)) { &other[..] } else { id };
        let credential = Item::Map(vec![
            (Item::Text("id"), Item::Bytes(id)),
            (Item::Text("type"), Item::Text("public-key")),
        ]);
        Ok(answer(vec![(1, credential), (2, Item::Bytes(&data)), (3, Item::Bytes(b"signed"))]))
    }

    /// One CTAP2 message: its status and what follows.
    fn carry_out(&mut self, message: &[u8]) -> Vec<u8> {
        let (&command, parameters) = message.split_first().unwrap();
        self.asked.push(command);
        let map = match cbor::decode_whole(parameters) {
            Ok(Item::Map(map)) => map,
            _ => Vec::new(),
        };
        // A real key may insist on the canonical form.
        if !parameters.is_empty() {
            assert_eq!(cbor::encode(&Item::Map(map.clone())), parameters);
        }
        let result = match command {
            0x01 => self.make(&map),
            0x02 => self.assert(&map),
            0x04 => Ok(self.info()),
            0x06 => self.client_pin(&map),
            _ => Err(0x01),
        };
        match result {
            Ok(body) => [&[0][..], &body].concat(),
            Err(status) => vec![status],
        }
    }

    fn reply(&mut self, id: [u8; 4], command: u8, data: &[u8]) {
        let mut report = [0; REPORT];
        report[..4].copy_from_slice(&id);
        report[4] = 0x80 | command;
        report[5..7].copy_from_slice(&(data.len() as u16).to_be_bytes());
        let (first, rest) = data.split_at(data.len().min(57));
        report[7..7 + first.len()].copy_from_slice(first);
        self.replies.push_back(report);
        for (sequence, part) in rest.chunks(59).enumerate() {
            report[4..].fill(0);
            report[4] = sequence as u8;
            report[5..5 + part.len()].copy_from_slice(part);
            self.replies.push_back(report);
        }
    }
}

impl Reports for &mut Fake {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        let id = [report[0], report[1], report[2], report[3]];
        if report[4] & 0x80 != 0 {
            self.length = usize::from(u16::from_be_bytes([report[5], report[6]]));
            self.request = report[7..7 + self.length.min(57)].to_vec();
        } else {
            let left = self.length - self.request.len();
            self.request.extend_from_slice(&report[5..5 + left.min(59)]);
        }
        if self.request.len() < self.length {
            return Ok(());
        }
        let request = std::mem::take(&mut self.request);
        if id == [0xff; 4] {
            let mut data = request;
            data.extend([0, 0, 0, 1, 2, 1, 0, 0, 0x04]);
            self.reply(id, 0x06, &data);
        } else {
            let before = self.touches;
            let reply = self.carry_out(&request);
            if self.touches > before {
                self.reply(id, 0x3b, &[2]);
            }
            self.reply(id, 0x10, &reply);
        }
        Ok(())
    }

    fn receive(&mut self, _: Instant) -> io::Result<Option<[u8; REPORT]>> {
        Ok(self.replies.pop_front())
    }
}
