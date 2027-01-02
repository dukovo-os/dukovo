// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Answers: one that is there as a whole, and one that is still coming.
//!
//! Every byte of a body goes through [`Incoming::piece`], which unpacks it
//! and holds it to the request's limits. What a server says about a refusal
//! is made into a sentence in [`words_of`].

use std::fmt;
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use dukui::Secret;
use reqwest::header::HeaderMap;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::address::host_of;
use crate::clock::{Clock, Pulse};
use crate::headers::{is_secret, only};
use crate::limits::{LONGEST, Limits};
use crate::problem::Problem;
use crate::transport::{Arriving, Heard};
use crate::unpack::{Stuck, Unpacker};

/// An answer of a server.
#[derive(Clone)]
pub struct Answer {
    /// Where it came from, at the end of the redirects.
    pub(crate) from: Url,
    pub(crate) status: u16,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
    pub(crate) freshness: Freshness,
}

/// How new an [`Answer`] is.
#[derive(Clone, Debug, PartialEq)]
pub enum Freshness {
    /// The server just gave it.
    New,
    /// The app had it, and the server just said that it still holds.
    Unchanged,
    /// The app had it, and the server was not asked or did not answer.
    Kept {
        /// When the server last said that it holds.
        checked: SystemTime,
        /// Why the server did not answer, or nothing if the app asked for
        /// nothing newer ([`Request::not_older_than`](crate::Request::not_older_than)).
        because: Option<Problem>,
    },
}

impl Freshness {
    /// How long ago the server last said that the answer holds, which is no
    /// time for one that it just gave.
    #[must_use]
    pub fn age(&self) -> Duration {
        match self {
            Freshness::New | Freshness::Unchanged => Duration::ZERO,
            Freshness::Kept { checked, .. } => checked.elapsed().unwrap_or_default(),
        }
    }
}

impl Answer {
    /// HTTP's number for it, from 200 to 299.
    #[must_use]
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The value of the header `name`, if the answer has it once and it is
    /// text.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        only(&self.headers, name)
    }

    /// Its body.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.body
    }

    /// Its body as text.
    ///
    /// # Errors
    ///
    /// [`Problem::Unreadable`] if it is not in UTF-8.
    pub fn text(&self) -> Result<&str, Problem> {
        std::str::from_utf8(&self.body).map_err(|error| Problem::Unreadable {
            host: host_of(&self.from),
            what: format!("byte {} is no UTF-8", error.valid_up_to()),
        })
    }

    /// What its JSON says, read as a `T`.
    ///
    /// # Errors
    ///
    /// [`Problem::Unreadable`] if it is no JSON or has not what a `T` needs.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, Problem> {
        serde_json::from_slice(&self.body).map_err(|error| Problem::Unreadable {
            host: host_of(&self.from),
            // serde's own words quote the data, which may be anybody's.
            what: format!("JSON at line {}, column {}", error.line(), error.column()),
        })
    }

    /// Whether it is new, or how old.
    #[must_use]
    pub fn freshness(&self) -> &Freshness {
        &self.freshness
    }

    /// Whether one of `secrets` stands in its body, or in a header that does
    /// not count as a secret itself.
    pub(crate) fn repeats(&self, secrets: &[Secret]) -> bool {
        let body = String::from_utf8_lossy(&self.body);
        let plain = self.headers.iter().filter(|(name, _)| !is_secret(name.as_str()));
        let values: Vec<_> = plain.map(|(_, v)| String::from_utf8_lossy(v.as_bytes())).collect();
        to_look_for(secrets)
            .any(|secret| body.contains(secret) || values.iter().any(|v| v.contains(secret)))
    }
}

/// The texts of `secrets` that are worth looking for. What is shorter than
/// four letters is in many a text by chance, and keeps nobody out.
fn to_look_for(secrets: &[Secret]) -> impl Iterator<Item = &str> {
    secrets.iter().map(Secret::expose_secret).filter(|secret| secret.len() >= 4)
}

/// Shows how large the body is and not what it says.
impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answer")
            .field("host", &host_of(&self.from))
            .field("status", &self.status)
            .field("bytes", &self.body.len())
            .field("freshness", &self.freshness)
            .finish_non_exhaustive()
    }
}

/// An answer whose body is still coming, for one that is large or has no end.
pub struct Incoming {
    from: Url,
    host: String,
    status: u16,
    headers: HeaderMap,
    body: Arriving,
    unpacker: Option<Unpacker>,
    /// How many bytes it has, if the server said so.
    size: Option<u64>,
    /// How many bytes came over the network.
    came: u64,
    /// How many bytes that is unpacked.
    got: u64,
    ended: bool,
    limits: Limits,
    clock: Clock,
}

/// How an answer's body is packed.
fn is_packed(headers: &HeaderMap) -> Result<bool, String> {
    if !headers.contains_key("content-encoding") {
        return Ok(false);
    }
    match only(headers, "content-encoding").map(str::to_ascii_lowercase).as_deref() {
        Some("gzip" | "x-gzip") => Ok(true),
        Some("identity" | "") => Ok(false),
        _ => Err("it is packed in a way that was not asked for".to_owned()),
    }
}

impl Incoming {
    /// The answer `heard` from `from`, held to `limits`.
    pub(crate) fn new(
        from: Url,
        heard: Heard,
        limits: Limits,
        clock: Clock,
    ) -> Result<Incoming, Problem> {
        let host = host_of(&from);
        let size: Option<u64> =
            only(&heard.headers, "content-length").and_then(|size| size.parse().ok());
        let packed = match is_packed(&heard.headers) {
            Ok(packed) => packed,
            // The body of a refusal is no more than a word about it, which
            // takes nothing away from the refusal when it cannot be read.
            Err(_) if !(200..300).contains(&heard.status) => false,
            Err(what) => return Err(Problem::Unreadable { host, what }),
        };
        if (200..300).contains(&heard.status) && size.is_some_and(|size| size > limits.size) {
            return Err(Problem::TooLarge { host, most: limits.size });
        }
        Ok(Incoming {
            from,
            host,
            status: heard.status,
            headers: heard.headers,
            body: heard.body,
            unpacker: packed.then(Unpacker::new),
            size: size.filter(|_| !packed),
            came: 0,
            got: 0,
            ended: false,
            limits,
            clock,
        })
    }

    /// HTTP's number for it, from 200 to 299.
    #[must_use]
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The value of the header `name`, if the answer has it once and it is
    /// text.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        only(&self.headers, name)
    }

    /// How many bytes the body has, if the server said so.
    #[must_use]
    pub fn size(&self) -> Option<u64> {
        self.size
    }

    /// How many bytes of it came so far.
    #[must_use]
    pub fn got(&self) -> u64 {
        self.got
    }

    /// The next piece of the body, or none when it is whole.
    ///
    /// # Errors
    ///
    /// When the connection breaks off, the server is quiet for too long, or
    /// the body grows over the limit.
    pub async fn piece(&mut self) -> Result<Option<Bytes>, Problem> {
        while !self.ended {
            let piece = match self.packed_piece().await? {
                Some(packed) => self.unpacked(&packed)?,
                None => {
                    self.ended = true;
                    self.last()?
                }
            };
            if !piece.is_empty() {
                return Ok(Some(piece));
            }
        }
        Ok(None)
    }

    /// The next bytes as they come over the network.
    async fn packed_piece(&mut self) -> Result<Option<Bytes>, Problem> {
        let (body, host) = (&mut self.body, &self.host);
        // A piece of no bytes is as good as quiet.
        let next = async {
            loop {
                match body.piece(host).await {
                    Ok(Some(piece)) if piece.is_empty() => {}
                    other => return other,
                }
            }
        };
        let next = self.clock.within(self.limits.quiet, &Pulse::new(), next).await;
        next.ok_or_else(|| Problem::TooSlow { host: self.host.clone() })?
    }

    fn unpacked(&mut self, packed: &Bytes) -> Result<Bytes, Problem> {
        self.came += packed.len() as u64;
        let room = self.limits.size - self.got;
        let piece = match &mut self.unpacker {
            // What is packed can also go on for ever and hold nothing.
            Some(_) if self.came > self.limits.size => Err(Stuck::TooLarge),
            Some(unpacker) => unpacker.push(packed, room),
            None if packed.len() as u64 > room => Err(Stuck::TooLarge),
            None => Ok(packed.clone()),
        };
        self.count(piece)
    }

    fn last(&mut self) -> Result<Bytes, Problem> {
        let room = self.limits.size - self.got;
        let left = match &mut self.unpacker {
            // An answer without a body says how it would be packed.
            Some(unpacker) if self.came > 0 => unpacker.finish(room),
            _ => Ok(Bytes::new()),
        };
        self.count(left)
    }

    fn count(&mut self, piece: Result<Bytes, Stuck>) -> Result<Bytes, Problem> {
        let host = || self.host.clone();
        let piece = piece.map_err(|stuck| match stuck {
            Stuck::TooLarge => Problem::TooLarge { host: host(), most: self.limits.size },
            Stuck::Broken => {
                Problem::Unreadable { host: host(), what: "it is no whole gzip".to_owned() }
            }
        })?;
        self.got += piece.len() as u64;
        Ok(piece)
    }

    /// The whole answer, once it came.
    pub(crate) async fn whole(mut self) -> Result<Answer, Problem> {
        let began = self.clock.steady();
        let mut body = Vec::new();
        while let Some(piece) = self.piece().await? {
            body.extend_from_slice(&piece);
            if self.clock.steady() - began > LONGEST {
                return Err(Problem::TooSlow { host: self.host });
            }
        }
        Ok(Answer {
            from: self.from,
            status: self.status,
            headers: self.headers,
            body: body.into(),
            freshness: Freshness::New,
        })
    }

    pub(crate) fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    /// Where it came from, at the end of the redirects.
    pub(crate) fn from(&self) -> &Url {
        &self.from
    }

    pub(crate) fn host(&self) -> &str {
        &self.host
    }

    pub(crate) fn is_packed(&self) -> bool {
        self.unpacker.is_some()
    }

    /// What the server says about why it refuses, if it says it in words and
    /// at once, with none of `secrets` in it.
    pub(crate) async fn words(mut self, secrets: &[Secret]) -> Option<String> {
        self.limits.size = SHORT;
        let kind = self.header("content-type").unwrap_or_default().to_ascii_lowercase();
        // That it refuses is known, and is not kept from the app for a byte
        // that comes now and then.
        let (clock, whole) = (self.clock.clone(), self.limits.quiet);
        let body = clock.within(whole, &Pulse::new(), self.whole()).await?.ok()?;
        words_of(&kind, body.text().ok()?, secrets)
    }
}

impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Incoming")
            .field("host", &self.host)
            .field("status", &self.status)
            .field("got", &self.got)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// The most bytes of an answer that is read for the sake of a few words.
pub(crate) const SHORT: u64 = 64 * 1024;

/// The most letters of a server's own words that are shown.
const WORDS: usize = 200;

/// The sentence in the body `text` of a refusal, whose type is `kind`: what
/// JSON has under one of the usual names, or plain text. A page of HTML is
/// none.
pub(crate) fn words_of(kind: &str, text: &str, secrets: &[Secret]) -> Option<String> {
    let said = if kind.contains("json") {
        let value: Value = serde_json::from_str(text).ok()?;
        sentence(&value)?.to_owned()
    } else if kind.starts_with("text/plain") {
        text.to_owned()
    } else {
        return None;
    };
    // A server may say what it was given.
    let said = to_look_for(secrets).fold(said, |said, secret| said.replace(secret, "…"));
    let plain = plain(&said);
    (!plain.is_empty()).then_some(plain)
}

/// The text that says what is wrong in `value`: OAuth's
/// `error_description`, RFC 9457's `detail` and `title`, and the names that
/// most others have.
fn sentence(value: &Value) -> Option<&str> {
    const NAMES: [&str; 6] = ["error_description", "message", "detail", "title", "error", "errors"];
    match value {
        Value::String(text) => Some(text),
        Value::Array(all) => all.first().and_then(sentence),
        Value::Object(fields) => NAMES.iter().find_map(|name| fields.get(*name).and_then(sentence)),
        _ => None,
    }
}

/// `said` in one line of [`WORDS`] letters at most, without characters that
/// hide text or turn its direction.
fn plain(said: &str) -> String {
    let shown = |c: &char| {
        !c.is_control()
            && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{61c}')
    };
    let spaced = said.split_whitespace().map(|word| word.chars().filter(shown).collect::<String>());
    let line = spaced.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(WORDS) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(kind: &str, text: &str) -> Option<String> {
        words_of(kind, text, &[Secret::new("5eca3e")])
    }

    #[test]
    fn a_server_s_own_words_are_found_where_servers_have_them() {
        let json = "application/json; charset=utf-8";
        for (text, said) in [
            (r#"{"message":"Bad credentials","documentation_url":"https://a"}"#, "Bad credentials"),
            (r#"{"message":{"name":["is taken"]},"error":"No"}"#, "No"),
            (
                r#"{"error":"invalid_grant","error_description":"The code ran out"}"#,
                "The code ran out",
            ),
            (r#"{"errors":[{"message":"Field is wrong"}]}"#, "Field is wrong"),
            (r#""No""#, "No"),
        ] {
            assert_eq!(words(json, text).as_deref(), Some(said), "{text}");
        }
        assert_eq!(words("text/plain", " Not \n today ").as_deref(), Some("Not today"));
        for (kind, text) in [
            (json, "{}"),
            (json, "not json"),
            (json, r#"{"message":7}"#),
            ("text/html", "<h1>No</h1>"),
            ("text/plain", " \u{200b}\n"),
            ("", "No"),
        ] {
            assert_eq!(words(kind, text), None, "{kind} {text}");
        }
    }

    #[test]
    fn a_server_s_words_are_cut_plain_and_without_the_secret_they_repeat() {
        let long = words("text/plain", &"é".repeat(900)).unwrap();
        assert_eq!(long.chars().count(), WORDS + 1);
        assert_eq!(
            words("text/plain", "token 5eca3e is\u{202e} wr\u{7}ong").as_deref(),
            Some("token … is wrong")
        );
    }

    #[test]
    fn no_debug_form_shows_what_an_answer_says() {
        let mut headers = HeaderMap::new();
        headers.insert("set-cookie", "id=5eca3e".parse().unwrap());
        let answer = Answer {
            from: Url::parse("https://a.example/?q=5eca3e").unwrap(),
            status: 200,
            headers,
            body: "5eca3e".into(),
            freshness: Freshness::New,
        };
        let shown = format!("{answer:?}");
        assert!(shown.contains("a.example") && !shown.contains("5eca3e"), "{shown}");
        let unread = answer.json::<Vec<u8>>().unwrap_err();
        assert!(!format!("{unread:?}{unread}").contains("5eca3e"));
    }
}
