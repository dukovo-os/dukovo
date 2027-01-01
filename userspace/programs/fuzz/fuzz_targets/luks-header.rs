// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The header of an encrypted disk (ADR 0975), which anyone can write on a
//! stick or a stolen disk, and which is read as root, at the start before
//! any other program runs. An input that begins with a brace is the JSON of
//! a LUKS2 header, which gets the rest of one with a right checksum; any
//! other is the start of the disk as it is. Nothing of it may panic:
//! reading it, showing it, and a passphrase tried on each keyslot, if the
//! header asks for no more than a moment of it. The keyslots stay inside
//! their place, and a token of Dukovo's reads back as it is written.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use luks::{Memory, Secret, Volume};
use ring::digest::{SHA256, digest};
use root_encryption::members::Member;
use root_encryption::tokens::Token;
use serde_json::Value;

/// The bytes of the disk.
const DISK: usize = 4 << 20;
/// The bytes of a copy of a LUKS2 header, and of it before its JSON.
const COPY: usize = 16 << 10;
const BINARY: usize = 4 << 10;
/// The most rounds and passes that a passphrase is tried with, and KiB of
/// memory.
const MOMENT: u64 = 64;

/// The disk that `input` is the header of.
fn disk(input: &[u8]) -> Vec<u8> {
    let mut disk = vec![0; DISK];
    if input.first() != Some(&b'{') || input.len() >= COPY - BINARY {
        let len = input.len().min(DISK);
        disk[..len].copy_from_slice(&input[..len]);
        return disk;
    }
    disk[..6].copy_from_slice(b"LUKS\xba\xbe");
    disk[6..8].copy_from_slice(&2_u16.to_be_bytes());
    disk[8..16].copy_from_slice(&(COPY as u64).to_be_bytes());
    disk[16..24].copy_from_slice(&1_u64.to_be_bytes());
    disk[72..78].copy_from_slice(b"sha256");
    disk[168..172].copy_from_slice(b"uuid");
    disk[BINARY..BINARY + input.len()].copy_from_slice(input);
    let checksum = digest(&SHA256, &disk[..COPY]);
    disk[448..480].copy_from_slice(checksum.as_ref());
    disk
}

/// Whether trying a passphrase on the LUKS2 header `json` takes a moment:
/// no number of rounds, passes or KiB in it is larger.
fn is_quick(json: &Value) -> bool {
    match json {
        Value::Object(fields) => fields.iter().all(|(name, value)| {
            let cost = matches!(name.as_str(), "iterations" | "time" | "memory");
            is_quick(value) && (!cost || value.as_u64().is_none_or(|n| n <= MOMENT))
        }),
        Value::Array(values) => values.iter().all(is_quick),
        _ => true,
    }
}

/// The same of the LUKS1 header `bytes`: its digest's rounds and those of
/// its eight keyslots.
fn is_quick_1(bytes: &[u8]) -> bool {
    let mut rounds = std::iter::once(164).chain((0..8).map(|slot| 212 + 48 * slot));
    rounds.all(|at| bytes[at..at + 3] == [0; 3])
}

fuzz_target!(|input: &[u8]| {
    let _ = luks::identify(input);
    let bytes = disk(input);
    let quick = match serde_json::from_slice::<Value>(input) {
        Ok(json) => is_quick(&json),
        Err(_) => bytes[6..8] == [0, 1] && is_quick_1(&bytes),
    };
    let store = Memory::from(bytes);
    let Ok(volume) = Volume::read_any(&store) else { return };
    let _ = (volume.version(), volume.uuid(), volume.label(), volume.flags(), volume.damaged());
    // LUKS1's goes up to its data, which the kernel looks for.
    assert!(volume.version() == 1 || volume.header_len() <= DISK as u64);
    assert!(volume.areas().iter().all(|area| area.end <= volume.header_len()));
    for (_, token) in volume.tokens() {
        if let Some(read) = Token::read(&token) {
            assert_eq!(Token::read(&read.write()), Some(read));
        }
    }
    if quick {
        let _ = volume.open(&store, Secret::Passphrase(b"a guess"), MOMENT);
    }
    if let Ok(member) = Member::read("sda3".into(), store) {
        assert!(member.passphrases().len() <= volume.slots().len());
        assert!(!member.is_open() && member.key().is_err());
    }
});
