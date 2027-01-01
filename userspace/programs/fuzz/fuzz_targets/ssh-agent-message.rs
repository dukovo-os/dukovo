// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program asks the SSH agent (ADR 0987): a message without its
//! length. What reads is answered with one whole frame.

#![forbid(unsafe_code)]
#![no_main]

use std::time::{Instant, SystemTime};

use libfuzzer_sys::fuzz_target;
use ssh_agent::agent::{Agent, Stored, Vault};
use ssh_agent::protocol;

/// A keyring with nothing in it. There is no card either.
struct Empty;

impl Vault for Empty {
    fn keys(&mut self) -> Vec<Stored> {
        Vec::new()
    }

    fn private(&mut self, _name: &str) -> Option<zeroize::Zeroizing<String>> {
        None
    }
}

fuzz_target!(|input: &[u8]| {
    let Ok(request) = protocol::parse(input) else { return };
    let now = (Instant::now(), SystemTime::now());
    let reply = Agent::default().answer(request, &mut Empty, &[], now).frame;
    let length = reply.first_chunk::<4>().map(|length| u32::from_be_bytes(*length) as usize);
    assert_eq!(length, Some(reply.len() - 4));
});
