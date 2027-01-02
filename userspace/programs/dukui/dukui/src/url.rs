// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Web addresses, as commands carry them and as a page's origin names it
//! (sections 9.4 and 42.2).

use std::error::Error;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use http::Uri;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// What begins an address of mail, which has no `//` before its host.
const MAIL: &str = "mailto:";

/// A web address with a scheme and a host, `https://example.org/notes`, or
/// one of mail, `mailto:ada@example.org`, whose host is the part after the
/// `@`. It reads back exactly as it was given; two addresses are the same
/// when their text is. [`origin`](Url::origin) gives the part that section
/// 42.2's checks compare.
#[derive(Clone)]
pub struct Url {
    text: Box<str>,
    parts: Uri,
}

/// Why a text is not a [`Url`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UrlError(Problem);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    Malformed,
    NoScheme,
    NoHost,
}

impl Url {
    /// The address `text` names.
    ///
    /// # Errors
    ///
    /// If `text` is not an address, or names no scheme or no host: a path
    /// alone, `example.org:80` or `file:///home` is not a web address.
    pub fn parse(text: &str) -> Result<Url, UrlError> {
        let start = text.get(..MAIL.len()).filter(|start| start.eq_ignore_ascii_case(MAIL));
        let mail = start.map(|_| &text[MAIL.len()..]).filter(|rest| !rest.starts_with('/'));
        // One of mail is taken apart as if it had the `//` of the others.
        let parts = mail.map_or_else(|| text.parse(), |rest| format!("{MAIL}//{rest}").parse());
        let parts: Uri = parts.map_err(|_| UrlError(Problem::Malformed))?;
        if parts.scheme().is_none() {
            return Err(UrlError(Problem::NoScheme));
        }
        if parts.host().is_none_or(str::is_empty) {
            return Err(UrlError(Problem::NoHost));
        }
        Ok(Url { text: text.into(), parts })
    }

    /// The address as it was given.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Its scheme, as it was given: `https`.
    #[must_use]
    pub fn scheme(&self) -> &str {
        self.parts.scheme_str().unwrap_or_default()
    }

    /// Its host, as it was given: `example.org`, or `[::1]` for an IPv6
    /// address.
    #[must_use]
    pub fn host(&self) -> &str {
        self.parts.host().unwrap_or_default()
    }

    /// The port it names, when it names one.
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        self.parts.port_u16()
    }

    /// Its path: `/notes`, and `/` when it names none.
    #[must_use]
    pub fn path(&self) -> &str {
        match self.parts.path() {
            "" => "/",
            path => path,
        }
    }

    /// Its origin: the scheme, host and port alone, in lower case and
    /// without a port that is the scheme's own (`https://example.org`
    /// for `HTTPS://Example.org:443/notes`), so two addresses of one site
    /// have one origin.
    #[must_use]
    pub fn origin(&self) -> Url {
        let scheme = self.scheme().to_ascii_lowercase();
        let host = self.host().to_ascii_lowercase();
        let own_port = match scheme.as_str() {
            "http" | "ws" => Some(80),
            "https" | "wss" => Some(443),
            _ => None,
        };
        let text = match self.port() {
            Some(port) if Some(port) != own_port => format!("{scheme}://{host}:{port}"),
            _ => format!("{scheme}://{host}"),
        };
        // Lower case and a port taken away leave a valid address valid.
        Url::parse(&text).unwrap_or_else(|_| self.clone())
    }
}

impl PartialEq for Url {
    fn eq(&self, other: &Url) -> bool {
        self.text == other.text
    }
}

impl Eq for Url {}

impl Hash for Url {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl fmt::Debug for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Url").field(&self.text).finish()
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl FromStr for Url {
    type Err = UrlError;

    fn from_str(text: &str) -> Result<Url, UrlError> {
        Url::parse(text)
    }
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Problem::Malformed => "it is not a web address",
            Problem::NoScheme => "it does not begin with https:// or another scheme",
            Problem::NoHost => "it names no computer after its scheme",
        })
    }
}

impl Error for UrlError {}

/// Written as its text, as a command and a file carry it.
impl Serialize for Url {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Url {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Url, D::Error> {
        let text = String::deserialize(deserializer)?;
        Url::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::Url;

    #[test]
    fn an_address_reads_back_as_given() {
        let url = Url::parse("https://Example.org:8443/notes?q=1").unwrap();
        assert_eq!(url.as_str(), "https://Example.org:8443/notes?q=1");
        assert_eq!(url.to_string(), url.as_str());
        assert_eq!((url.scheme(), url.host(), url.port()), ("https", "Example.org", Some(8443)));
        assert_eq!(url.path(), "/notes");
        assert_eq!(Url::parse("https://example.org").unwrap().path(), "/");
    }

    #[test]
    fn an_address_names_a_scheme_and_a_host() {
        for text in ["/notes", "example.org:80", "file:///home", "https://", "not an address"] {
            assert!(Url::parse(text).is_err(), "{text}");
        }
        assert_eq!(
            Url::parse("/notes").unwrap_err().to_string(),
            "it does not begin with https:// or another scheme"
        );
    }

    #[test]
    fn an_address_of_mail_has_the_host_after_its_sign() {
        let url = Url::parse("mailto:ada@Example.org?subject=Hello").unwrap();
        assert_eq!(url.as_str(), "mailto:ada@Example.org?subject=Hello");
        assert_eq!((url.scheme(), url.host()), ("mailto", "Example.org"));
        assert_ne!(url.origin(), Url::parse("https://example.org").unwrap());
        for text in ["mailto:", "mailto:?subject=Hello", "mailto:/etc", "mailto:a b@c.org"] {
            assert!(Url::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn an_origin_is_scheme_host_and_a_port_of_its_own() {
        let origin = |text: &str| Url::parse(text).unwrap().origin().to_string();
        assert_eq!(origin("HTTPS://Example.org:443/notes"), "https://example.org");
        assert_eq!(origin("http://example.org:8080/a?b"), "http://example.org:8080");
        assert_eq!(origin("http://user@example.org/"), "http://example.org");
        assert_eq!(origin("https://[::1]:9000/"), "https://[::1]:9000");
    }
}
