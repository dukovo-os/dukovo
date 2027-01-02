// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why a request brought nothing, in words that an app can show as they are.
//!
//! A problem names the host alone and never the whole address, since a query
//! can hold what nobody else is to read. What the server said about it is cut
//! to a sentence, and nothing of it can hide or turn round the words beside
//! it. For a developer, `Display` says the same in English, with what the
//! server's data was read as far as.

use std::fmt;
use std::time::{Duration, SystemTime};

use dukui::format::{self, DurationStyle};
use dukui::outbound::OutboundError;
use dukui::{FileError, Reason, Text, t};

/// Why a request brought nothing.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Problem {
    /// The machine has no network.
    NoNetwork,
    /// No computer has the name.
    NameNotFound {
        /// The name.
        host: String,
    },
    /// The server does not take a connection.
    NotReached {
        /// The server.
        host: String,
    },
    /// The server could not prove that it is the one that was asked for.
    NotTrusted {
        /// The server.
        host: String,
        /// What is wrong with its certificate.
        why: Distrust,
    },
    /// The server was quiet for too long, or took too long for the whole.
    TooSlow {
        /// The server.
        host: String,
    },
    /// The connection ended before the answer did.
    BrokenOff {
        /// The server.
        host: String,
    },
    /// The server takes no more requests for a while, as it was asked too
    /// often or has too much to do.
    Busy {
        /// The server.
        host: String,
        /// Until when, if it said so.
        until: Option<SystemTime>,
    },
    /// The server says no.
    Refused {
        /// The server.
        host: String,
        /// HTTP's number for why, such as 404.
        status: u16,
        /// The server's own words, cut and without anything that is no text.
        says: Option<String>,
    },
    /// The answer is larger than the request allows.
    TooLarge {
        /// The server.
        host: String,
        /// The most bytes it might have had.
        most: u64,
    },
    /// What came is not what the server's own headers or the app expect.
    Unreadable {
        /// The server.
        host: String,
        /// What could not be read, for a developer.
        what: String,
    },
    /// The server sends the request on to where it may not go.
    SentOn {
        /// The server.
        host: String,
        /// Why it may not go there.
        why: Detour,
    },
    /// The address begins with `http://`, and the app did not say that this
    /// host may be talked to in the clear.
    InTheClear {
        /// The server.
        host: String,
    },
    /// The address is none of the web, or has a name and a password in it.
    BadAddress,
    /// The app's request cannot be written as HTTP has it.
    Unsendable {
        /// What cannot be written, for a developer.
        what: String,
    },
    /// Nothing may be sent for the one who began the command
    /// ([`outbound`](dukui::outbound::outbound)).
    NotAllowed(OutboundError),
    /// The file that the answer was to go into could not be written.
    File(FileError),
}

/// What is wrong with a server's certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Distrust {
    /// It is for another name.
    OtherName,
    /// It is out of date.
    Expired,
    /// It is not valid yet, as when the computer's clock is wrong.
    NotYet,
    /// Nobody that the computer trusts vouches for it.
    Unknown,
    /// It was taken back.
    Revoked,
    /// Something else.
    Other,
}

/// Why a request may not go where a server sends it on to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Detour {
    /// It was sent on more than ten times.
    TooOften,
    /// From `https` to an address that everybody on the way can read.
    InTheClear,
    /// What it carries was meant for the first server alone.
    Elsewhere,
    /// It is no address of the web.
    Nowhere,
}

impl Problem {
    /// HTTP's number for why the server said no, such as 404, if it did.
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        match self {
            Problem::Refused { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// Whether the server could not be asked, so that what an app has from
    /// last time is the best there is. A server that cannot prove who it is
    /// does not count: what is wrong then must be seen.
    #[must_use]
    pub fn is_no_answer(&self) -> bool {
        match self {
            Problem::NoNetwork
            | Problem::NameNotFound { .. }
            | Problem::NotReached { .. }
            | Problem::TooSlow { .. }
            | Problem::BrokenOff { .. }
            | Problem::Busy { .. } => true,
            Problem::NotTrusted { .. }
            | Problem::Refused { .. }
            | Problem::TooLarge { .. }
            | Problem::Unreadable { .. }
            | Problem::SentOn { .. }
            | Problem::InTheClear { .. }
            | Problem::BadAddress
            | Problem::Unsendable { .. }
            | Problem::NotAllowed(_)
            | Problem::File(_) => false,
        }
    }

    /// Whether it may be gone a moment later.
    pub(crate) fn may_pass(&self) -> bool {
        match self {
            Problem::NotReached { .. } | Problem::BrokenOff { .. } | Problem::Busy { .. } => true,
            // 408: the server waited too long for the request. The others:
            // what stands before the server, or the server itself, has a
            // moment's trouble.
            Problem::Refused { status, .. } => matches!(status, 408 | 502 | 503 | 504),
            _ => false,
        }
    }
}

impl Reason for Problem {
    fn reason(&self) -> Text {
        match self {
            Problem::NoNetwork => t!("web-client-no-network"),
            Problem::NameNotFound { host } => t!("web-client-name-not-found", host = host),
            Problem::NotReached { host } => t!("web-client-not-reached", host = host),
            Problem::NotTrusted { host, why } => distrusted(host, *why),
            Problem::TooSlow { host } => t!("web-client-too-slow", host = host),
            Problem::BrokenOff { host } => t!("web-client-broken-off", host = host),
            Problem::Busy { host, until } => match until.and_then(time_until) {
                Some(time) => t!("web-client-busy-until", host = host, time = time),
                None => t!("web-client-busy", host = host),
            },
            Problem::Refused { host, status, says } => refused(host, *status, says.as_deref()),
            Problem::TooLarge { host, most } => {
                t!("web-client-too-large", host = host, most = format::file_size(*most))
            }
            Problem::Unreadable { host, .. } => t!("web-client-unreadable", host = host),
            Problem::SentOn { host, .. } => t!("web-client-sent-on", host = host),
            Problem::InTheClear { host } => t!("web-client-in-the-clear", host = host),
            Problem::BadAddress => t!("web-client-bad-address"),
            Problem::Unsendable { .. } => t!("web-client-unsendable"),
            Problem::NotAllowed(refused) => refused.reason(),
            Problem::File(error) => error.reason(),
        }
    }
}

/// How long it is until `when`, in whole minutes from one minute on, or
/// nothing if it is over.
fn time_until(when: SystemTime) -> Option<Text> {
    let left = when.duration_since(SystemTime::now()).ok()?.as_secs() + 1;
    let whole = if left > 60 { left.div_ceil(60) * 60 } else { left };
    Some(format::duration(Duration::from_secs(whole), DurationStyle::Spoken))
}

fn distrusted(host: &str, why: Distrust) -> Text {
    match why {
        Distrust::OtherName => t!("web-client-other-name", host = host),
        Distrust::Expired => t!("web-client-expired", host = host),
        Distrust::NotYet => t!("web-client-not-yet", host = host),
        Distrust::Unknown | Distrust::Revoked | Distrust::Other => {
            t!("web-client-not-trusted", host = host)
        }
    }
}

fn refused(host: &str, status: u16, says: Option<&str>) -> Text {
    let why = match status {
        401 => t!("web-client-refused-sign-in", host = host),
        403 => t!("web-client-refused-right", host = host),
        404 | 410 => t!("web-client-refused-gone", host = host),
        500.. => t!("web-client-refused-trouble", host = host, status = i64::from(status)),
        _ => t!("web-client-refused", host = host, status = i64::from(status)),
    };
    match says {
        Some(says) => t!("web-client-refused-says", why = why, says = says),
        None => why,
    }
}

/// The same in English, for a developer.
impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason().in_english())?;
        match self {
            Problem::Unreadable { what, .. } | Problem::Unsendable { what } => {
                write!(f, " ({what})")
            }
            Problem::SentOn { why, .. } => write!(f, " ({why:?})"),
            Problem::NotTrusted { why, .. } => write!(f, " ({why:?})"),
            _ => Ok(()),
        }
    }
}

impl std::error::Error for Problem {}

impl From<OutboundError> for Problem {
    fn from(refused: OutboundError) -> Problem {
        Problem::NotAllowed(refused)
    }
}

impl From<FileError> for Problem {
    fn from(error: FileError) -> Problem {
        Problem::File(error)
    }
}

impl From<std::io::Error> for Problem {
    fn from(error: std::io::Error) -> Problem {
        Problem::File(error.into())
    }
}
