// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Recorded answers in place of a server, for an app's tests.
//!
//! [`Recorded`] holds exchanges, from a file or written in the test, and makes
//! a [`Client`] that answers from them. Nothing goes over a network, and a
//! wait is over at once, while limits, repeats, kept answers and redirects
//! are those of a real client. A request that there is no answer for fails
//! the test, which says which it was ([`play`]).
//!
//! [`Recorder`] makes such a file from a real server ([`record`]), and leaves
//! out tokens, cookies and the names of accounts ([`clean`]).
//!
//! A file is TOML, so that a person can read and change it:
//!
//! ```toml
//! [[exchange]]
//! method = "GET"
//! address = "https://api.example.org/recipes?page=1"
//!
//! [exchange.asked]
//! accept = "application/json"
//!
//! [exchange.answer]
//! status = 200
//! headers = { etag = '"1"', link = '<?page=2>; rel="next"' }
//! body = '["Barley soup", "Flatbread"]'
//! ```

mod clean;
mod names;
mod packed;
pub(crate) mod play;
pub(crate) mod record;

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use serde::{Deserialize, Serialize};

pub use play::Recorded;
pub use record::Recorder;

#[cfg(doc)]
use crate::Client;

/// A file of exchanges.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tape {
    #[serde(default, rename = "exchange")]
    exchanges: Vec<Exchange>,
}

/// A request and its answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    method: String,
    address: String,
    /// The headers that the request must have; others do not matter.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    asked: BTreeMap<String, String>,
    answer: Reply,
}

/// What comes back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Reply {
    status: u16,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    /// The body of an answer that is no text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body_base64: Option<String>,
    /// How many seconds go by before the answer begins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    slow: Option<u64>,
    /// After how many bytes of the body the connection breaks off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    breaks_off_after: Option<usize>,
    /// There is no network, and so no answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    no_network: bool,
}

impl Exchange {
    /// A request `method` for `address`, and an empty answer with the status
    /// 200 until more is said.
    #[must_use]
    pub fn new(method: &str, address: &str) -> Exchange {
        Exchange {
            method: method.to_owned(),
            address: address.to_owned(),
            asked: BTreeMap::new(),
            answer: Reply {
                status: 200,
                headers: BTreeMap::new(),
                body: None,
                body_base64: None,
                slow: None,
                breaks_off_after: None,
                no_network: false,
            },
        }
    }

    /// A request to read `address`.
    #[must_use]
    pub fn get(address: &str) -> Exchange {
        Exchange::new("GET", address)
    }

    /// A request to have `address` take something.
    #[must_use]
    pub fn post(address: &str) -> Exchange {
        Exchange::new("POST", address)
    }

    /// The request must have the header `name` with this value.
    #[must_use]
    pub fn asked_with(mut self, name: &str, value: &str) -> Exchange {
        self.asked.insert(name.to_ascii_lowercase(), value.to_owned());
        self
    }

    /// The answer has this status, such as 429.
    #[must_use]
    pub fn status(mut self, status: u16) -> Exchange {
        self.answer.status = status;
        self
    }

    /// The answer has the header `name`.
    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Exchange {
        self.answer.headers.insert(name.to_ascii_lowercase(), value.to_owned());
        self
    }

    /// The answer is the JSON `text`.
    #[must_use]
    pub fn json(self, text: &str) -> Exchange {
        self.header("content-type", "application/json").body(text)
    }

    /// The answer is `text`.
    #[must_use]
    pub fn body(mut self, text: &str) -> Exchange {
        self.answer.body = Some(text.to_owned());
        self
    }

    /// The answer begins only after `time`, in whole seconds, which the test
    /// does not wait for.
    #[must_use]
    pub fn slow(mut self, time: Duration) -> Exchange {
        self.answer.slow = Some(time.as_secs());
        self
    }

    /// The connection breaks off after `bytes` of the body.
    #[must_use]
    pub fn breaking_off_after(mut self, bytes: usize) -> Exchange {
        self.answer.breaks_off_after = Some(bytes);
        self
    }

    /// There is no answer, as the machine has no network.
    #[must_use]
    pub fn without_network(mut self) -> Exchange {
        self.answer.no_network = true;
        self
    }

    /// The request in one line: `GET https://api.example.org/recipes`.
    fn line(&self) -> String {
        format!("{} {}", self.method, self.address)
    }
}

impl Reply {
    fn bytes(&self) -> Bytes {
        let packed = self.body_base64.as_ref().and_then(|text| STANDARD.decode(text).ok());
        packed.or_else(|| Some(self.body.clone()?.into_bytes())).unwrap_or_default().into()
    }
}

/// Reads the exchanges of the file `path`.
fn read(path: &Path) -> io::Result<Vec<Exchange>> {
    let text = std::fs::read_to_string(path)?;
    let wrong = |what: String| io::Error::new(io::ErrorKind::InvalidData, what);
    let tape: Tape = toml::from_str(&text).map_err(|error| wrong(error.to_string()))?;
    for exchange in &tape.exchanges {
        let packed = exchange.answer.body_base64.as_ref();
        if packed.is_some_and(|text| STANDARD.decode(text).is_err()) {
            return Err(wrong(format!("the body of {} is no base64", exchange.line())));
        }
    }
    Ok(tape.exchanges)
}
