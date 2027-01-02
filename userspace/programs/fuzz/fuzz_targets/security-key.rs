// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a security key answers, from arbitrary bytes: its reports, its
//! messages and its authenticator data.
//!
//! The input's first byte says what follows: whole messages, each after its
//! length in two bytes, which the target frames so that the CBOR in them is
//! reached, or reports as they come. The key is always given its channel,
//! then asked everything there is to ask.

#![forbid(unsafe_code)]
#![no_main]

use std::collections::VecDeque;
use std::io;
use std::time::Instant;

use libfuzzer_sys::fuzz_target;
use security_key::authdata::AuthData;
use security_key::cbor;
use security_key::ctap::{Ask, Key, Make};
use security_key::hid::{CBOR, REPORT, Reports};

/// A key that answers each message it is sent with the input's next.
struct Scripted<'a> {
    input: &'a [u8],
    framed: bool,
    waiting: VecDeque<[u8; REPORT]>,
    /// The bytes of the message being sent that are still to come.
    left: usize,
}

impl Scripted<'_> {
    fn reply(&mut self, id: &[u8], command: u8, data: &[u8]) {
        let mut report = [0; REPORT];
        report[..4].copy_from_slice(id);
        report[4] = 0x80 | command;
        let length = u16::try_from(data.len()).unwrap_or(u16::MAX);
        report[5..7].copy_from_slice(&length.to_be_bytes());
        let (first, rest) = data.split_at(data.len().min(57));
        report[7..7 + first.len()].copy_from_slice(first);
        self.waiting.push_back(report);
        for (sequence, part) in (0u8..).zip(rest.chunks(59).take(128)) {
            report[4..].fill(0);
            report[4] = sequence;
            report[5..5 + part.len()].copy_from_slice(part);
            self.waiting.push_back(report);
        }
    }

    /// The input's next message.
    fn next(&mut self) -> Option<&[u8]> {
        let (length, rest) = self.input.split_first_chunk()?;
        let length = usize::from(u16::from_le_bytes(*length)).min(rest.len());
        let (message, rest) = rest.split_at(length);
        self.input = rest;
        Some(message)
    }
}

impl Reports for Scripted<'_> {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        let id = &report[..4];
        if id == [0xff; 4] {
            let mut answer = report[7..15].to_vec();
            answer.extend([1, 2, 3, 4, 2, 0, 0, 0, 0x04]);
            self.reply(id, 0x06, &answer);
            return Ok(());
        }
        // The answer comes once the whole message is there.
        if report[4] & 0x80 != 0 {
            self.left = usize::from(u16::from_be_bytes([report[5], report[6]])).saturating_sub(57);
        } else {
            self.left = self.left.saturating_sub(59);
        }
        if self.left > 0 {
            return Ok(());
        }
        if self.framed {
            if let Some(message) = self.next().map(<[u8]>::to_vec) {
                self.reply(id, CBOR, &message);
            }
        } else {
            while let Some((report, rest)) = self.input.split_first_chunk() {
                self.waiting.push_back(*report);
                self.input = rest;
            }
        }
        Ok(())
    }

    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        // A look for what is left over, before a message is sent, must not
        // eat the answer to it.
        if until <= Instant::now() {
            return Ok(None);
        }
        Ok(self.waiting.pop_front())
    }
}

fuzz_target!(|data: &[u8]| {
    let _ = AuthData::parse(data);
    if let Ok(item) = cbor::decode_whole(data) {
        let written = cbor::encode(&item);
        let again = cbor::decode_whole(&written).expect("what is written is read");
        assert_eq!(cbor::encode(&again), written);
    }

    let Some((&mode, input)) = data.split_first() else { return };
    let key = Scripted { input, framed: mode & 1 == 0, waiting: VecDeque::new(), left: 0 };
    let Ok(mut key) = Key::open(key) else { return };
    let mut nobody = |_| {};
    let ids = [vec![1; 32], vec![2; 64], vec![3; 1023]];
    let (hash, salt) = ([4; 32], [5; 32]);
    let pin = (mode & 2 == 0).then_some("1234");
    let uv = pin.is_none();
    match mode >> 2 & 3 {
        0 => {
            let ask = Ask { rp: "r", client_hash: &hash, allow: &ids, salt: Some(&salt), uv };
            let _ = key.assert(&ask, pin, &mut nobody);
        }
        1 => {
            let make = Make {
                rp: "r",
                client_hash: &hash,
                user_id: b"1000",
                user_name: "sam",
                exclude: &ids,
                uv,
            };
            let _ = key.make(&make, pin, &mut nobody);
        }
        2 => {
            let _ = key.knows("r", &ids);
            let _ = key.pin_tries();
        }
        _ => {
            let _ = key.set_pin("1234");
            let _ = key.change_pin("1234", "5678");
        }
    }
});
