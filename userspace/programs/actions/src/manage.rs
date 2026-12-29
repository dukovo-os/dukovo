// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's own requests of actionsd(8): what `actions`, `actions
//! remove`, `actions log` and `actions remote` ask.
//!
//! After the greeting `manage` the command writes one [`Request`] as a line
//! of JSON. actionsd answers with lines of JSON, one [`Reply`] each, and the
//! last is [`Reply::End`] or [`Reply::Error`].

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::page::{self, Act, Page};

/// The longest line of a reply. A record of the log holds a summary of its
/// arguments, never the arguments whole.
pub const REPLY_MAX: usize = 1 << 20;

/// What a request that needs the person is told when a program makes it.
pub const TYPE_IT: &str = "Type this at the prompt of a terminal window yourself.";

/// What the person asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    /// What clients may do, and what was refused for good.
    List,
    /// Takes back what a client has, in one app or in all. Kept noes are
    /// included if the person typed it, and only then does the answer say
    /// what there was.
    Remove {
        /// The client's name, as [`Reply::Grant`] gives it.
        client: String,
        /// The app's ID or name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    /// The records of the log.
    Log {
        /// Only those from this time on, in seconds since 1970.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<u64>,
        /// Only those of this app, by its ID.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
        /// Only those of the client of this name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<String>,
    },
    /// Says whether clients from outside the desktop are let in, or turns
    /// that on or off.
    Remote {
        /// What to turn it to; none only asks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
    },
    /// Says whether every client is stopped, or stops them or lets them go
    /// on. Any program may stop them, and only the person lets them go on.
    Stop {
        /// Whether to stop them; none only asks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
    },
    /// The page of Settings about clients, again whenever it changes. This
    /// and the two after it are Settings' alone ([`crate::page`]).
    Page,
    /// All that the log has of what one client did, as the page shows it.
    Did {
        /// The client's key ([`page::Client::key`]).
        client: String,
    },
    /// Does what the person pressed on that page.
    Act {
        /// What.
        act: Act,
    },
}

/// One line of the answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Reply {
    /// What a client may do in an app.
    Grant(Grant),
    /// What the person refused a client for good.
    Refusal(Refusal),
    /// A record of the log, the oldest first.
    Record(Record),
    /// Whether clients from outside the desktop are let in.
    Remote {
        /// Whether they are.
        on: bool,
    },
    /// Whether every client is stopped.
    Stopped {
        /// Whether they are.
        on: bool,
    },
    /// Something that the person took back, in words, that the disk has not
    /// taken yet: it is back after the next start until it does.
    NotKept {
        /// The words.
        what: String,
    },
    /// What a request that changes something did, in words.
    Done {
        /// The words.
        said: String,
    },
    /// What the page of Settings says of all clients. Those follow.
    Page(Page),
    /// One of them.
    Client(Box<page::Client>),
    /// Something that the client did which was asked about, the oldest first.
    Did(page::Done),
    /// The request is not carried out, and why. It ends the answer.
    Error {
        /// Why, in words for the person.
        why: String,
    },
    /// The answer is whole.
    End,
}

/// What a client may do in an app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    /// The client's name.
    pub client: String,
    /// The app's ID; none for a client that may ask for apps and was granted
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The app's name, empty with no app.
    #[serde(default)]
    pub name: String,
    /// When it was granted, in seconds since 1970.
    pub granted: u64,
    /// When the client last used it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<u64>,
    /// The titles of the actions that run without a card.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relaxed: Vec<String>,
    /// What the client's marks may always do, in words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub always: Vec<String>,
}

/// What the person refused for good.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refusal {
    /// The client's name, or the name of who answers for it.
    pub client: String,
    /// What is refused, such as "every app" or "Notes: Delete".
    pub what: String,
    /// When, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
}

/// A record of the log, as the table shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// When, in seconds since 1970.
    pub at: u64,
    /// The client's name.
    pub client: String,
    /// The app's ID, empty when it is about none.
    #[serde(default)]
    pub app: String,
    /// The action's ID, empty when it is about none.
    #[serde(default)]
    pub action: String,
    /// What came of it, in words.
    pub result: String,
    /// The whole record, as the log keeps it, which `--json` prints.
    pub record: Value,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_request_is_one_line_that_reads_back() {
        for request in [
            Request::List,
            Request::Remove { client: "a\nb".into(), app: None },
            Request::Log { since: Some(1), app: Some("org.example.notes".into()), client: None },
            Request::Remote { on: Some(true) },
            Request::Page,
            Request::Did { client: "0f".into() },
            Request::Act { act: Act::Stop { client: "0f".into() } },
        ] {
            let line = serde_json::to_string(&request).unwrap();
            assert!(!line.contains('\n'), "{line}");
            assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), request);
        }
    }

    #[test]
    fn a_reply_says_which_it_is() {
        for (reply, said) in [
            (Reply::End, json!({ "say": "end" })),
            (Reply::Remote { on: false }, json!({ "say": "remote", "on": false })),
            (
                Reply::Refusal(Refusal { client: "c".into(), what: "every app".into(), at: None }),
                json!({ "say": "refusal", "client": "c", "what": "every app" }),
            ),
        ] {
            assert_eq!(serde_json::to_value(&reply).unwrap(), said);
            assert_eq!(serde_json::from_value::<Reply>(said).unwrap(), reply);
        }
    }

    #[test]
    fn a_request_with_a_word_too_many_is_refused() {
        let said = r#"{"ask":"remote","on":true,"for":"everyone"}"#;
        assert!(serde_json::from_str::<Request>(said).is_err());
    }
}
