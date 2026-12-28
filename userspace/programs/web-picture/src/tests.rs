// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::cell::Cell;
use std::io::{self, Cursor};
use std::net::{IpAddr, SocketAddr};
use std::time::Instant;

use super::{Answer, BYTES_MAX, Failure, answer_with, checked, fetch, is_public};

fn here(_: &str, port: u16, _: Instant) -> io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::new("93.184.216.34".parse().unwrap(), port)])
}

fn answered(status: u16, location: &str, body: &[u8]) -> io::Result<Answer> {
    Ok(Answer {
        status,
        location: (!location.is_empty()).then(|| location.to_owned()),
        body: Box::new(Cursor::new(body.to_vec())),
    })
}

const ADDRESS: Failure = Failure::Address;
const LOCAL: Failure = Failure::Local;
const UNREACHABLE: Failure = Failure::Unreachable;

#[test]
fn only_a_bounded_plain_https_address_is_taken() {
    let long = format!("https://example.org/{}", "a".repeat(3000));
    for address in [
        "http://example.org/a.png",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:image/png;base64,AA",
        "//example.org/a.png",
        "a.png",
        "",
        "https://",
        "https://user@example.org/a.png",
        "https://example.org/a\r\nCookie: 1",
        "https://example.org/a b",
        "https://example.org/\u{202e}gnp.exe",
        &long,
    ] {
        assert_eq!(checked(address).err(), Some(ADDRESS), "{address:?}");
    }
    assert!(checked("https://example.org/a.png?size=2").is_ok());
}

#[test]
fn only_addresses_on_the_internet_are_public() {
    for address in [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.5.4",
        "192.168.1.1",
        "169.254.169.254",
        "0.0.0.0",
        "100.64.0.1",
        "198.18.0.1",
        "224.0.0.1",
        "255.255.255.255",
        "240.0.0.1",
        "::1",
        "::",
        "fe80::1",
        "fc00::1",
        "fd12::1",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::ffff:192.168.0.1",
        "64:ff9b::a00:1",
        "2002:c0a8:101::",
        "2001:db8::1",
        "2001:0:1::1",
        "2001:2::1",
        "3fff:1::1",
        "192.88.99.1",
        "::127.0.0.1",
    ] {
        assert!(!is_public(address.parse::<IpAddr>().unwrap()), "{address}");
    }
    for address in ["93.184.216.34", "1.1.1.1", "2606:4700::1111", "64:ff9b::5db8:d822"] {
        assert!(is_public(address.parse::<IpAddr>().unwrap()), "{address}");
    }
}

#[test]
fn a_name_that_answers_with_this_network_is_never_connected_to() {
    let asked = Cell::new(0);
    let ask = |_: &_, _: &[SocketAddr], _| {
        asked.set(asked.get() + 1);
        answered(200, "", b"x")
    };
    for found in [&["127.0.0.1"][..], &["93.184.216.34", "192.168.0.1"]] {
        let resolve = |_: &str, port, _| {
            Ok(found.iter().map(|ip| SocketAddr::new(ip.parse().unwrap(), port)).collect())
        };
        assert_eq!(fetch("https://sly.example/a", &resolve, &ask), Err(LOCAL));
    }
    assert_eq!(asked.get(), 0);
}

#[test]
fn a_redirect_is_checked_as_the_first_address_was() {
    let to = |location: &'static str, resolve: super::Resolve<'_>| {
        let ask = move |url: &tuf::url::Url, _: &[SocketAddr], _| {
            if url.path() == "/a" { answered(302, location, b"") } else { answered(200, "", b"ok") }
        };
        fetch("https://example.org/a", resolve, &ask)
    };
    assert_eq!(to("/b", &here), Ok(b"ok".to_vec()));
    assert_eq!(to("http://example.org/b", &here), Err(ADDRESS));
    assert_eq!(to("file:///etc/passwd", &here).ok(), None);
    let router = |host: &str, port, _| {
        let ip = if host == "router" { "192.168.1.1" } else { "93.184.216.34" };
        Ok(vec![SocketAddr::new(ip.parse().unwrap(), port)])
    };
    assert_eq!(to("https://router/b", &router), Err(LOCAL));
}

#[test]
fn redirects_and_bytes_and_statuses_have_their_bounds() {
    let asked = Cell::new(0);
    let round = |_: &_, _: &[SocketAddr], _| {
        asked.set(asked.get() + 1);
        answered(301, "/again", b"")
    };
    assert_eq!(fetch("https://example.org/a", &here, &round), Err(UNREACHABLE));
    assert_eq!(asked.get(), 6);
    let endless = |_: &_, _: &[SocketAddr], _| {
        Ok(Answer { status: 200, location: None, body: Box::new(io::repeat(0)) })
    };
    let too_large = Failure::TooLarge;
    assert_eq!(fetch("https://example.org/a", &here, &endless), Err(too_large));
    let whole = vec![1; usize::try_from(BYTES_MAX).unwrap()];
    let most = |_: &_, _: &[SocketAddr], _| answered(200, "", &whole);
    assert_eq!(fetch("https://example.org/a", &here, &most).map(|bytes| bytes.len()), Ok(8 << 20));
    let not_there = |_: &_, _: &[SocketAddr], _| answered(404, "", b"no");
    assert_eq!(fetch("https://example.org/a", &here, &not_there), Err(UNREACHABLE));
}

#[test]
fn every_redirect_ends_at_the_time_of_the_first_request() {
    let ends = std::cell::RefCell::new(Vec::new());
    let round = |_: &_, _: &[SocketAddr], until| {
        ends.borrow_mut().push(until);
        answered(301, "/again", b"")
    };
    assert_eq!(fetch("https://example.org/a", &here, &round), Err(UNREACHABLE));
    let ends = ends.into_inner();
    assert!(ends.len() == 6 && ends.iter().all(|end| *end == ends[0]));
}

#[test]
fn the_answer_is_one_line_and_after_ok_the_bytes() {
    let said = |line: &[u8], got: Result<&[u8], Failure>| {
        let mut to = Vec::new();
        answer_with(line, &mut to, &|_| got.map(<[u8]>::to_vec)).unwrap();
        to
    };
    let line = b"https://example.org/a\n";
    assert_eq!(said(line, Ok(b"a\nb")), b"ok 3\na\nb");
    assert_eq!(said(line, Err(ADDRESS)), b"address\n");
    assert_eq!(said(line, Err(LOCAL)), b"local\n");
    assert_eq!(said(line, Err(UNREACHABLE)), b"unreachable\n");
    assert_eq!(said(line, Err(Failure::TooLarge)), b"too-large\n");
}

#[test]
fn a_line_that_holds_no_address_is_never_fetched() {
    let long = [&[b'a'; 9000][..], b"\n"].concat();
    for line in [&b""[..], b"https://example.org/a", b"\xff\n", &long] {
        let mut to = Vec::new();
        answer_with(line, &mut to, &|_| panic!("fetched")).unwrap();
        assert_eq!(to, b"address\n");
    }
}
