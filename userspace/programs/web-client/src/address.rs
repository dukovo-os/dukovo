// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which addresses may be asked, and where a server may send a request on to.
//!
//! A request goes over `https`, or in the clear to this computer and to the
//! hosts that the app names. A name and a password in an address are refused:
//! an address ends up in logs and histories.

use dukui::Secret;
use reqwest::Method;
use url::{Host, Url};

use crate::headers::is_secret;
use crate::problem::{Detour, Problem};

/// The address `given` as it is asked.
pub(crate) fn read(given: &str) -> Result<Url, Problem> {
    let mut url = Url::parse(given).map_err(|_| Problem::BadAddress)?;
    let of_the_web = matches!(url.scheme(), "https" | "http") && url.host().is_some();
    if !of_the_web || !url.username().is_empty() || url.password().is_some() {
        return Err(Problem::BadAddress);
    }
    url.set_fragment(None);
    Ok(url)
}

/// The host of `url` as it is said.
pub(crate) fn host_of(url: &Url) -> String {
    url.host_str().unwrap_or_default().to_owned()
}

/// What `url` asks for under the name of a secret, such as `?access_token=..`.
pub(crate) fn secrets_in(url: &Url) -> Vec<Secret> {
    let asked = url.query_pairs().filter(|(name, value)| is_secret(name) && !value.is_empty());
    asked.map(|(_, value)| Secret::new(value)).collect()
}

/// Whether nobody on the way can read what goes to `url`, or the app said
/// that it does not matter for one of `in_the_clear`.
pub(crate) fn is_private(url: &Url, in_the_clear: &[String]) -> bool {
    url.scheme() == "https"
        || is_this_computer(url)
        || url.host_str().is_some_and(|host| in_the_clear.iter().any(|named| named == host))
}

/// Whether `url` leads to this computer, which its name says alone: what the
/// name server says of `localhost` is not asked (RFC 6761).
pub(crate) fn is_this_computer(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => is_localhost(name),
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// Whether `name` is this computer's own.
pub(crate) fn is_localhost(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    name == "localhost" || name.ends_with(".localhost")
}

/// A request as it goes on after a redirect.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Onward {
    pub(crate) url: Url,
    pub(crate) method: Method,
    /// Whether what it carried goes along.
    pub(crate) with_body: bool,
    /// Whether it is the same server, which alone may have the secrets.
    pub(crate) same_server: bool,
}

/// Where the answer `status` with the header `Location: location` sends a
/// request for `from` on to, or nothing if it is no redirect.
pub(crate) fn onward(
    (from, method): (&Url, &Method),
    has_body: bool,
    (status, location): (u16, Option<&str>),
) -> Result<Option<Onward>, Detour> {
    if !matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Some(location) = location else { return Ok(None) };
    let url = from.join(location).map_err(|_| Detour::Nowhere)?;
    let url = read(url.as_str()).map_err(|_| Detour::Nowhere)?;
    if from.scheme() == "https" && url.scheme() != "https" {
        return Err(Detour::InTheClear);
    }
    // As browsers do (the Fetch standard, 4.4): a 303 is an address to read,
    // and so were 301 and 302 of a POST ever since.
    let reads = status == 303 && *method != Method::HEAD
        || matches!(status, 301 | 302) && *method == Method::POST;
    let with_body = has_body && !reads;
    let same_server = url.origin() == from.origin();
    if with_body && !same_server {
        return Err(Detour::Elsewhere);
    }
    let method = if reads { Method::GET } else { method.clone() };
    Ok(Some(Onward { url, method, with_body, same_server }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        read(text).unwrap()
    }

    fn sent_on(
        from: &str,
        method: &Method,
        status: u16,
        to: &str,
    ) -> Result<Option<Onward>, Detour> {
        let has_body = *method != Method::GET;
        onward((&url(from), method), has_body, (status, Some(to)))
    }

    #[test]
    fn an_address_is_one_of_the_web_and_holds_no_password() {
        assert_eq!(url("https://example.org/a#part").as_str(), "https://example.org/a");
        for text in [
            "ftp://example.org/",
            "file:///etc/passwd",
            "https://ada@example.org/",
            "https://ada:secret@example.org/",
            "https://:secret@example.org/",
            "example.org",
            "data:text/plain,a",
        ] {
            assert_eq!(read(text), Err(Problem::BadAddress), "{text}");
        }
    }

    #[test]
    fn a_secret_in_an_address_is_known_by_its_name() {
        let found = secrets_in(&url("https://a.example/?q=soup&access%5Ftoken=a%2Fb&token="));
        assert_eq!(found, [Secret::new("a/b")]);
    }

    #[test]
    fn only_this_computer_and_the_hosts_an_app_names_are_talked_to_in_the_clear() {
        let named = ["printer.local".to_owned()];
        for text in [
            "https://example.org/",
            "http://localhost:8080/",
            "http://app.localhost/",
            "http://127.0.0.1/",
            "http://127.9.9.9/",
            "http://[::1]/",
            "http://printer.local/",
            "http://PRINTER.local:631/",
        ] {
            assert!(is_private(&url(text), &named), "{text}");
        }
        for text in [
            "http://example.org/",
            "http://localhost.example.org/",
            "http://notlocalhost/",
            "http://10.0.0.1/",
            "http://a.printer.local/",
        ] {
            assert!(!is_private(&url(text), &named), "{text}");
        }
    }

    #[test]
    fn a_redirect_reads_or_repeats_as_browsers_do() {
        let (post, get) = (Method::POST, Method::GET);
        let to = |method: &Method, status| {
            let onward = sent_on("https://a.example/x", method, status, "/y").unwrap().unwrap();
            assert_eq!(onward.url, url("https://a.example/y"));
            (onward.method, onward.with_body)
        };
        for status in [301, 302, 303] {
            assert_eq!(to(&post, status), (Method::GET, false), "{status}");
        }
        for status in [307, 308] {
            assert_eq!(to(&post, status), (Method::POST, true), "{status}");
        }
        for status in [301, 302, 303, 307, 308] {
            assert_eq!(to(&get, status), (Method::GET, false), "{status}");
        }
        assert_eq!(to(&Method::DELETE, 302), (Method::DELETE, true));
        for status in [200, 300, 304, 305] {
            assert_eq!(sent_on("https://a.example/", &get, status, "/y"), Ok(None), "{status}");
        }
        assert_eq!(onward((&url("https://a.example/"), &get), false, (302, None)), Ok(None));
    }

    #[test]
    fn a_redirect_never_leads_into_the_clear_or_to_another_kind_of_address() {
        let get = Method::GET;
        let from = "https://a.example/";
        assert_eq!(sent_on(from, &get, 302, "http://a.example/"), Err(Detour::InTheClear));
        assert_eq!(sent_on(from, &get, 302, "http://localhost/"), Err(Detour::InTheClear));
        for to in
            ["file:///etc/passwd", "javascript:alert(1)", "https://ada:b@a.example/", "https://"]
        {
            assert_eq!(sent_on(from, &get, 302, to), Err(Detour::Nowhere), "{to}");
        }
    }

    #[test]
    fn another_host_port_or_scheme_is_another_server_and_gets_no_body() {
        let same = |from, to| sent_on(from, &Method::GET, 302, to).unwrap().unwrap().same_server;
        assert!(same("https://a.example/", "https://a.example:443/b"));
        assert!(!same("https://a.example/", "https://b.example/"));
        assert!(!same("https://a.example/", "//a.example.evil.example/"));
        assert!(!same("https://a.example/", "https://a.example:8443/"));
        assert!(!same("http://localhost/", "https://localhost/"));
        let post = |to| sent_on("https://a.example/", &Method::POST, 307, to);
        assert_eq!(post("https://b.example/"), Err(Detour::Elsewhere));
        assert!(post("https://a.example/b").unwrap().unwrap().with_body);
    }
}
