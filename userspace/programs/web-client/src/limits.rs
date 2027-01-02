// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What no server may take more of: time, bytes and turns.

use std::time::Duration;

/// How much a request may take. Every client has these limits, and nothing
/// turns one off: a server that is broken, or means harm, can neither hold an
/// app nor fill its memory.
///
/// ```
/// use std::time::Duration;
/// use web_client::Limits;
///
/// let patient = Limits { quiet: Duration::from_secs(60), ..Limits::default() };
/// # let _ = patient;
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How long it may take until the server's name is found, it answers the
    /// connection and its certificate is checked. 10 seconds.
    pub connect: Duration,
    /// How long nothing may come or go. 20 seconds.
    pub quiet: Duration,
    /// The most bytes of an answer, counted once they are unpacked. 32 MB. A
    /// request whose answer may be larger says so with
    /// [`Request::at_most`](crate::Request::at_most).
    pub size: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            connect: Duration::from_secs(10),
            quiet: Duration::from_secs(20),
            size: 32 * 1000 * 1000,
        }
    }
}

/// The most redirects one request follows, as curl and browsers allow at
/// least.
pub(crate) const REDIRECTS: usize = 10;

/// The most bytes of an answer's headers. Servers refuse more than 8 to 32 KB
/// of a client, and none needs as much to say about one answer.
pub(crate) const HEAD: usize = 64 * 1024;

/// The most headers of an answer.
pub(crate) const HEADERS: usize = 100;

/// The longest that an answer which is kept in memory may take. A server that
/// sends a byte now and then is never quiet for long.
pub(crate) const LONGEST: Duration = Duration::from_mins(10);

/// How often a request is made again at most.
pub(crate) const REPEATS: u32 = 4;

/// The longest wait for a server that is worth keeping a person for. With
/// more, the app hears until when the server takes no request.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);
