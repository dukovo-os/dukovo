// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The addresses of queries' answers, `dukovo://PREFIX/QUERY-ID`, then
//! `/ID` for a query of one ID, then `?NAME=VALUE&...` for the arguments a
//! prompt filled in. What is not an unreserved character of RFC 3986 is
//! percent-encoded.

use std::fmt::{self, Write as _};
use std::str::FromStr;

use manifest::bundle::actions::ActionId;

/// What every address starts with.
pub const SCHEME: &str = "dukovo://";

/// The longest address read, and the most arguments one has: more than any
/// query takes.
const ADDRESS_MOST: usize = 64 << 10;
const ARGUMENTS_MOST: usize = 64;

/// An address of a query's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// The prefix the client has for the app.
    pub prefix: String,
    /// The query's ID.
    pub query: ActionId,
    /// The one ID it is asked about, or the document.
    pub id: Option<String>,
    /// The other arguments, as their JSON values, strings without quotes.
    pub arguments: Vec<(String, String)>,
}

/// Text that is not an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAnAddress;

fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~".contains(&byte)
}

/// `text` percent-encoded.
fn encode(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    for byte in text.bytes() {
        if unreserved(byte) {
            f.write_char(char::from(byte))?;
        } else {
            write!(f, "%{byte:02X}")?;
        }
    }
    Ok(())
}

/// `text` without its percent-encoding.
fn decode(text: &str) -> Result<String, NotAnAddress> {
    let mut bytes = Vec::new();
    let mut rest = text.bytes();
    let digit =
        |byte: Option<u8>| byte.and_then(|byte| char::from(byte).to_digit(16)).ok_or(NotAnAddress);
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let value = digit(rest.next())? * 16 + digit(rest.next())?;
            bytes.push(u8::try_from(value).map_err(|_| NotAnAddress)?);
        } else if unreserved(byte) || b"!$'()*+,;:@".contains(&byte) {
            bytes.push(byte);
        } else {
            return Err(NotAnAddress);
        }
    }
    String::from_utf8(bytes).map_err(|_| NotAnAddress)
}

impl FromStr for Address {
    type Err = NotAnAddress;

    fn from_str(text: &str) -> Result<Address, NotAnAddress> {
        if text.len() > ADDRESS_MOST {
            return Err(NotAnAddress);
        }
        let rest = text.strip_prefix(SCHEME).ok_or(NotAnAddress)?;
        let (path, query) = match rest.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (rest, None),
        };
        let mut parts = path.split('/');
        let (Some(prefix), Some(id_of_query)) = (parts.next(), parts.next()) else {
            return Err(NotAnAddress);
        };
        let id = parts.next().map(decode).transpose()?;
        let is_prefix = !prefix.is_empty()
            && prefix.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        let is_action = id_of_query.split_once('.').is_some_and(|(group, name)| {
            manifest::bundle::actions::is_kebab(group) && manifest::bundle::actions::is_kebab(name)
        });
        if !is_prefix || !is_action || parts.next().is_some() || id.as_deref() == Some("") {
            return Err(NotAnAddress);
        }
        let mut arguments = Vec::new();
        for pair in query.into_iter().flat_map(|query| query.split('&')) {
            let (name, value) = pair.split_once('=').ok_or(NotAnAddress)?;
            let name = decode(name)?;
            let twice = arguments.iter().any(|(known, _)| *known == name);
            if name.is_empty() || twice || arguments.len() == ARGUMENTS_MOST {
                return Err(NotAnAddress);
            }
            arguments.push((name, decode(value)?));
        }
        Ok(Address { prefix: prefix.into(), query: ActionId(id_of_query.into()), id, arguments })
    }
}

impl Address {
    /// Reads the address `text`.
    ///
    /// # Errors
    ///
    /// Text that is none.
    pub fn parse(text: &str) -> Result<Address, NotAnAddress> {
        text.parse()
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{SCHEME}{}/{}", self.prefix, self.query)?;
        if let Some(id) = &self.id {
            f.write_char('/')?;
            encode(f, id)?;
        }
        for (i, (name, value)) in self.arguments.iter().enumerate() {
            f.write_char(if i == 0 { '?' } else { '&' })?;
            encode(f, name)?;
            f.write_char('=')?;
            encode(f, value)?;
        }
        Ok(())
    }
}
