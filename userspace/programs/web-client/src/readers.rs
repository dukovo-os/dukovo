// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the crate reads of a server's words and of its own files, for the
//! fuzz target `web-client`. It is no app's: a change here breaks nobody.

use std::time::SystemTime;

use reqwest::Method;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use url::Url;

use crate::{address, headers, pace, store};

/// Headers as they come, without those that are none.
fn map(headers: &[(&str, &[u8])]) -> HeaderMap {
    let read = |(name, value): &(&str, &[u8])| {
        Some((name.parse::<HeaderName>().ok()?, HeaderValue::from_bytes(value).ok()?))
    };
    let mut map = HeaderMap::new();
    for (name, value) in headers.iter().filter_map(read).take(crate::limits::HEADERS) {
        map.append(name, value);
    }
    map
}

/// The page after the one that came from `from` with `headers`.
#[must_use]
pub fn next_page(headers: &[(&str, &[u8])], from: &Url) -> Option<Url> {
    headers::next_page(&map(headers), from)
}

/// Where an answer of `from` sends a request on to, and whether its body goes
/// along: a `POST` with one, or a `GET`.
#[must_use]
pub fn sent_on(from: &Url, posts: bool, status: u16, location: &str) -> Option<(Url, bool)> {
    let method = if posts { Method::POST } else { Method::GET };
    let onward = address::onward((from, &method), posts, (status, Some(location)));
    onward.ok()?.map(|onward| (onward.url, onward.with_body))
}

/// Until when a server that answered `status` with `headers` at `now` is left
/// alone.
#[must_use]
pub fn held_until(
    status: u16,
    headers: &[(&str, &[u8])],
    now: SystemTime,
) -> Option<Option<SystemTime>> {
    pace::no_more(status, &map(headers), now)
}

/// The file that an answer is kept in.
#[must_use]
pub fn kept(headers: &[(&str, &[u8])], body: &[u8]) -> Vec<u8> {
    let first_line = store::first_line(&map(headers), body).unwrap_or_default();
    [first_line.as_bytes(), body].concat()
}

/// The headers and the body of a kept answer.
pub type Kept = (Vec<(String, Vec<u8>)>, Vec<u8>);

/// What is in a file that an answer is kept in.
#[must_use]
pub fn read_kept(file: &[u8]) -> Option<Kept> {
    let (headers, body) = store::parts(file.to_vec()).ok()?;
    let headers = headers.iter().map(|(name, value)| (name.to_string(), value.as_bytes().to_vec()));
    Some((headers.collect(), body.to_vec()))
}
