// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What other computers answer discoverd(8)'s WS-Discovery with (netproto's
//! `wsd`): any bytes, as a ProbeMatches message or a description, are read
//! or refused, nothing panics, what is read is bounded and prints as it is,
//! and only the address that answered is ever asked.

#![forbid(unsafe_code)]
#![no_main]

use std::net::Ipv4Addr;

use libfuzzer_sys::fuzz_target;
use netproto::wsd;

/// The probe the seeds answer.
const PROBE: &str = "urn:uuid:11111111-2222-4333-8444-555555555555";

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let from = Ipv4Addr::new(192, 168, 1, 5);
    for found in wsd::probe_matches(&text, PROBE) {
        let fields = [&found.endpoint, &found.types, &found.xaddrs];
        assert!(fields.iter().all(|f| f.len() <= 1024 && !f.contains(char::is_control)));
        if let Some((address, path)) = wsd::description_at(&found.xaddrs, from) {
            assert_eq!(*address.ip(), from);
            let request = wsd::get_request(address, path, &found.endpoint, PROBE, PROBE);
            let head = request.split("\r\n\r\n").next().unwrap_or_default();
            assert_eq!(head.lines().count(), 5);
        }
    }
    if let Some(name) = wsd::computer_name(data) {
        assert!(name.chars().count() <= 63 && !name.contains(char::is_control));
    }
});
