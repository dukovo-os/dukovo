// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a key server answers anyone (ADR 0983): the input is a method, a
//! path and a body, a line each. Each is answered, with one of the
//! statuses of the protocol, and never with a secret half of a key.

#![forbid(unsafe_code)]
#![no_main]

use std::sync::OnceLock;

use key_server::{Keys, Request, answer};
use libfuzzer_sys::fuzz_target;

/// A server's keys, made once.
fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let folder = std::env::temp_dir().join(format!("key-server-answer-{}", std::process::id()));
        let mut keys = Keys::open(&folder).expect("a folder for the keys");
        keys.make().expect("new keys");
        keys.rotate().expect("newer keys");
        keys
    })
}

fuzz_target!(|input: &[u8]| {
    let text = String::from_utf8_lossy(input);
    let mut lines = text.splitn(3, '\n');
    let mut next = || lines.next().unwrap_or_default().to_owned();
    let (method, mut path, body) = (next(), next(), next().into_bytes());
    // A number names one of the keys, which no input could.
    if let Some((place, number)) = path.rsplit_once('/')
        && let Ok(number) = number.parse::<usize>()
        && let Some(held) = keys().all().get(number)
    {
        path = format!("{place}/{}", held.key.thumbprint());
    }
    let reply = answer(keys(), &Request { method, path, body });
    assert!([200, 400, 404, 405].contains(&reply.status), "{}", reply.status);
    assert!(!String::from_utf8_lossy(&reply.body).contains("\"d\":"));
});
