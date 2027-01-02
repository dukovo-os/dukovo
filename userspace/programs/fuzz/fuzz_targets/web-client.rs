// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the `web-client` crate reads of a server: nothing panics, a redirect
//! leads from https to nothing else and takes a body to no other server, a
//! next page is an address, a server is left alone for a day at most, and a
//! kept answer comes back as it was written, and so does what is read of a
//! file that nobody wrote.
//!
//! The first two bytes are the status. The lines up to an empty one are
//! headers, `name: value`, and the rest is a body, or a whole file of the
//! store.

#![forbid(unsafe_code)]
#![no_main]

use std::time::{Duration, SystemTime};

use libfuzzer_sys::fuzz_target;
use url::Url;
use web_client::readers::{held_until, kept, next_page, read_kept, sent_on};

type Header<'a> = (&'a str, &'a [u8]);

/// The headers that `text` begins with, and what is behind them.
fn parts(mut text: &[u8]) -> (Vec<Header<'_>>, &[u8]) {
    let mut headers = Vec::new();
    while let Some(end) = text.iter().position(|&byte| byte == b'\n') {
        let line = &text[..end];
        text = &text[end + 1..];
        if line.is_empty() {
            break;
        }
        let Some(colon) = line.iter().position(|&byte| byte == b':') else { continue };
        if let Ok(name) = std::str::from_utf8(&line[..colon]) {
            headers.push((name, line[colon + 1..].trim_ascii()));
        }
    }
    (headers, text)
}

fn redirected(from: &Url, status: u16, headers: &[Header<'_>]) {
    let named = headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("location"));
    let Some(location) = named.and_then(|(_, to)| std::str::from_utf8(to).ok()) else { return };
    for posts in [false, true] {
        let Some((url, with_body)) = sent_on(from, posts, status, location) else { continue };
        assert!(url.scheme() == "https" || from.scheme() == "http" && url.scheme() == "http");
        assert!(url.has_host() && url.username().is_empty() && url.password().is_none());
        assert!(!with_body || posts && url.origin() == from.origin());
    }
}

/// Holds what is read of `file` to what it is once it is written.
fn stored(file: &[u8]) {
    let Some((headers, body)) = read_kept(file) else { return };
    let given: Vec<Header<'_>> = headers.iter().map(|(name, v)| (&**name, &**v)).collect();
    let (again, same_body) = read_kept(&kept(&given, &body)).expect("what was written is read");
    assert_eq!(same_body, body);
    // The names of secrets are left out, and no other.
    assert!(again.iter().all(|header| headers.contains(header)));
    assert_eq!(read_kept(&kept(&given, &body)), Some((again, body)));
}

fuzz_target!(|data: &[u8]| {
    let [high, low, text @ ..] = data else { return };
    let status = u16::from_be_bytes([*high, *low]);
    let (headers, body) = parts(text);

    for from in ["https://api.example.org/things?page=1", "http://localhost:8080/"] {
        let from = Url::parse(from).expect("an address");
        redirected(&from, status, &headers);
        if let Some(next) = next_page(&headers, &from) {
            redirected(&next, status, &headers);
        }
    }

    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_718_400);
    if let Some(Some(until)) = held_until(status, &headers, now) {
        assert!(until <= now + Duration::from_hours(24));
    }

    stored(body);
    stored(&kept(&headers, body));
});
