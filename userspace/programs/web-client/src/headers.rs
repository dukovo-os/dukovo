// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is read out of headers: which of them hold a secret, which may go to
//! any server, and the address of the next page (RFC 8288).

use reqwest::header::HeaderMap;
use url::Url;

/// What the name of a header, a parameter or a field of JSON holds when its
/// value is a secret, without what stands between its words.
const SECRET: [&str; 18] = [
    "accesskey",
    "apikey",
    "authkey",
    "authorization",
    "cookie",
    "credential",
    "devicecode",
    "jwt",
    "passphrase",
    "passwd",
    "password",
    "privatekey",
    "secret",
    "session",
    "signature",
    "token",
    "usercode",
    "xauth",
];

/// Whether what is called `name` holds a secret: `Authorization`,
/// `PRIVATE-TOKEN`, `Set-Cookie`, `client_secret`, `privateKey`. One too many
/// costs little, so a name that is close counts.
pub(crate) fn is_secret(name: &str) -> bool {
    let letters = name.chars().filter(char::is_ascii_alphanumeric);
    let name: String = letters.map(|letter| letter.to_ascii_lowercase()).collect();
    SECRET.iter().any(|part| name.contains(part))
}

/// The headers that say what is asked for and nothing of who asks.
const FOR_ANYBODY: [&str; 7] = [
    "accept",
    "accept-encoding",
    "accept-language",
    "if-modified-since",
    "if-none-match",
    "if-range",
    "range",
];

/// What of `headers` may go to a server that the app did not ask, when one
/// that it asked sends the request on. What an app made for one server can
/// hold a secret under any name, so this is a list of what may go and not of
/// what may not.
pub(crate) fn for_anybody(headers: &HeaderMap) -> HeaderMap {
    headers
        .iter()
        .filter(|(name, value)| !value.is_sensitive() && FOR_ANYBODY.contains(&name.as_str()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// The value of the header `name` of `headers`, if it is there once and is
/// text.
pub(crate) fn only<'h>(headers: &'h HeaderMap, name: &str) -> Option<&'h str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    if values.next().is_some() { None } else { value.to_str().ok() }
}

/// The address of the page after the one that came from `from`, as the `Link`
/// headers of its answer say it with `rel=next`.
pub(crate) fn next_page(headers: &HeaderMap, from: &Url) -> Option<Url> {
    let links = headers.get_all("link").iter().filter_map(|value| value.to_str().ok());
    links.flat_map(next_links).find_map(|target| from.join(target).ok())
}

/// The targets of the links of `value` whose relation is `next`.
fn next_links(value: &str) -> impl Iterator<Item = &str> {
    let mut rest = value;
    std::iter::from_fn(move || {
        let (_, after) = rest.split_once('<')?;
        let (target, after) = after.split_once('>')?;
        let (is_next, left) = parameters(after);
        rest = left;
        Some(is_next.then_some(target))
    })
    .flatten()
}

/// Reads the parameters of a link, `; rel="next"; title="A, B"`: whether its
/// relation is `next`, and what is behind the comma that ends it.
fn parameters(text: &str) -> (bool, &str) {
    let mut is_next = false;
    let mut has_rel = false;
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', '\t']);
        let Some(parameter) = rest.strip_prefix(';') else {
            // A comma, the end, or what is no link's.
            return (is_next, rest.split_once(',').map_or("", |(_, left)| left));
        };
        let end = parameter.find(['=', ';', ',']).unwrap_or(parameter.len());
        let name = parameter[..end].trim();
        rest = &parameter[end..];
        let Some(value) = rest.strip_prefix('=') else { continue };
        let (value, left) = quoted_or_word(value.trim_start_matches([' ', '\t']));
        rest = left;
        // Only the first relation counts.
        if name.eq_ignore_ascii_case("rel") && !has_rel {
            has_rel = true;
            is_next = value.split(' ').any(|relation| relation.eq_ignore_ascii_case("next"));
        }
    }
}

/// A value and what is behind it. What a backslash stands before in quotes
/// keeps the backslash: no relation has one.
fn quoted_or_word(text: &str) -> (&str, &str) {
    let Some(inner) = text.strip_prefix('"') else {
        let end = text.find([';', ',']).unwrap_or(text.len());
        return (text[..end].trim_end(), &text[end..]);
    };
    let mut escaped = false;
    for (at, byte) in inner.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return (&inner[..at], &inner[at + 1..]),
            _ => {}
        }
    }
    (inner, "")
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;
    use crate::chance::Chances;

    fn next(links: &[&str]) -> Option<String> {
        let mut headers = HeaderMap::new();
        for link in links {
            headers.append("link", HeaderValue::from_str(link).unwrap());
        }
        let from = Url::parse("https://api.example/things?page=1").unwrap();
        next_page(&headers, &from).map(String::from)
    }

    #[test]
    fn the_next_page_is_found_among_the_links() {
        let second = Some("https://api.example/things?page=2".to_owned());
        for links in [
            &[r#"<https://api.example/things?page=2>; rel="next""#][..],
            &[r#"<https://api.example/things?page=9>; rel="last", </things?page=2>; rel=next"#],
            &[r#"<?page=0>; rel="prev"; title="a, b; rel=next", <?page=2>;rel="start next""#],
            &[r#"<?page=9>; rel="last""#, r#"<?page=2>; title="\"next\""; REL = "Next""#],
            &["<?page=8>, <?page=2> ; rel=next"],
            &["<?page=7>; rel=last; rel=next, <?page=2>; rel=next"],
        ] {
            assert_eq!(next(links), second, "{links:?}");
        }
        for links in [
            &[][..],
            &["nothing"],
            &["<?page=2>"],
            &["<?page=2>; rel=previous"],
            &["<?page=2"],
            &[r#"<?page=2>; title="rel=next"#],
            &["<https://[>; rel=next"],
        ] {
            assert_eq!(next(links), None, "{links:?}");
        }
    }

    #[test]
    fn a_header_that_is_there_twice_says_nothing() {
        let mut headers = HeaderMap::new();
        assert_eq!(only(&headers, "etag"), None);
        headers.append("etag", HeaderValue::from_static("\"1\""));
        assert_eq!(only(&headers, "etag"), Some("\"1\""));
        headers.append("etag", HeaderValue::from_static("\"2\""));
        assert_eq!(only(&headers, "etag"), None);
    }

    #[test]
    fn no_link_header_stops_the_reader_or_has_it_panic() {
        let pieces = ["<", ">", ";", ",", "\"", "\\", "rel", "=", "next", " ", "?a", "é", "\t"];
        let mut chances = Chances::new(7);
        for _ in 0..20_000 {
            let text: String = (0..chances.below(24)).map(|_| *chances.of(&pieces)).collect();
            let found = next_links(&text).count();
            assert!(found <= text.len(), "{text:?}");
        }
    }

    #[test]
    fn the_names_of_secrets_are_known_by_what_is_in_them() {
        for name in [
            "Authorization",
            "Proxy-Authorization",
            "PRIVATE-TOKEN",
            "X-Api-Key",
            "Set-Cookie",
            "client_secret",
            "refresh_token",
            "X-Amz-Signature",
            "X-Auth-Key",
            "privateKey",
            "device_code",
        ] {
            assert!(is_secret(name), "{name}");
        }
        for name in ["Accept", "ETag", "Link", "Content-Type", "X-RateLimit-Reset", "key"] {
            assert!(!is_secret(name), "{name}");
        }
    }
}
