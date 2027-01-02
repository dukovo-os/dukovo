// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Answering requests from exchanges.
//!
//! Exchanges for one request are given in their order, and the last of them
//! from then on: an app that looks again sees no change. What was asked is
//! listed for the test to read.

use std::collections::VecDeque;
use std::fmt::Write;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

use super::{Exchange, read};
use crate::address::host_of;
use crate::client::{Client, ClientBuilder};
use crate::clock::{Clock, Pulse};
use crate::limits::Limits;
use crate::problem::Problem;
use crate::transport::{Arriving, Going, Heard, Transport};

/// How much of a body comes at a time.
const PIECE: usize = 1_000;

/// Recorded answers, and what was asked of them.
///
/// ```
/// use web_client::Client;
/// use web_client::recorded::{Exchange, Recorded};
///
/// let server = Recorded::new()
///     .answer(Exchange::get("https://api.example.org/recipes").json(r#"["Barley soup"]"#))
///     .answer(Exchange::get("https://api.example.org/recipes").status(503));
/// let client = server.client(Client::builder("Recipes/1.0"));
/// # let _ = client;
/// ```
///
/// When it is dropped it fails the test if a request had no answer, even if
/// the app took no notice.
#[derive(Debug)]
pub struct Recorded {
    player: Arc<Player>,
}

/// What a client of recorded answers asks.
#[derive(Debug, Default)]
pub(crate) struct Player(Mutex<Played>);

#[derive(Debug, Default)]
struct Played {
    exchanges: Vec<(Exchange, bool)>,
    asked: Vec<String>,
    unknown: Vec<String>,
}

impl Recorded {
    /// No answers yet.
    #[must_use]
    pub fn new() -> Recorded {
        Recorded { player: Arc::default() }
    }

    /// The answers in the file `path`.
    ///
    /// # Errors
    ///
    /// If the file cannot be read or is none of exchanges.
    pub fn read(path: impl AsRef<Path>) -> io::Result<Recorded> {
        Ok(read(path.as_ref())?.into_iter().fold(Recorded::new(), Recorded::answer))
    }

    /// Adds an answer behind those that there are.
    #[must_use]
    pub fn answer(self, exchange: Exchange) -> Recorded {
        self.player.lock().exchanges.push((exchange, false));
        self
    }

    /// The client that `builder` makes, which asks nothing but these answers.
    #[must_use]
    pub fn client(&self, builder: ClientBuilder) -> Client {
        let clock = Clock::Counted(Arc::new(Mutex::new(Duration::ZERO)));
        builder.over(Transport::Played(Arc::clone(&self.player)), clock, true)
    }

    /// The requests so far in their order, such as
    /// `GET https://api.example.org/recipes`.
    #[must_use]
    pub fn asked(&self) -> Vec<String> {
        self.player.lock().asked.clone()
    }

    /// The requests whose answer nobody asked for.
    #[must_use]
    pub fn not_asked(&self) -> Vec<String> {
        let played = self.player.lock();
        played.exchanges.iter().filter(|(_, given)| !given).map(|(one, _)| one.line()).collect()
    }
}

impl Default for Recorded {
    fn default() -> Recorded {
        Recorded::new()
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        let unknown = std::mem::take(&mut self.player.lock().unknown);
        assert!(
            unknown.is_empty() || std::thread::panicking(),
            "no answer is recorded for {}",
            unknown.join(", ")
        );
    }
}

impl Player {
    fn lock(&self) -> std::sync::MutexGuard<'_, Played> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) async fn answer(
        &self,
        going: &Going,
        limits: &Limits,
        clock: &Clock,
    ) -> Result<Heard, Problem> {
        let host = host_of(&going.url);
        let found = self.lock().next(going);
        let reply = match found {
            Ok(exchange) => exchange.answer,
            Err(why) => panic!("{why}"),
        };
        if let (Some(on_sent), Some(body)) = (&going.on_sent, &going.body) {
            on_sent(body.len() as u64, body.len() as u64);
        }
        if reply.no_network {
            return Err(Problem::NoNetwork);
        }
        let begins = clock.sleep(Duration::from_secs(reply.slow.unwrap_or(0)));
        if clock.within(limits.quiet, &Pulse::new(), begins).await.is_none() {
            return Err(Problem::TooSlow { host });
        }
        let mut headers = HeaderMap::new();
        for (name, value) in &reply.headers {
            match (name.parse::<HeaderName>(), HeaderValue::from_str(value)) {
                (Ok(name), Ok(value)) => headers.append(name, value),
                _ => panic!("{} has a header that is none: {name}", going.url),
            };
        }
        let bytes = reply.bytes();
        let end = reply.breaks_off_after.map_or(bytes.len(), |after| after.min(bytes.len()));
        let body = Playing {
            left: bytes.slice(..end).chunks(PIECE).map(Bytes::copy_from_slice).collect(),
            breaks_off: reply.breaks_off_after.is_some(),
        };
        Ok(Heard { status: reply.status, headers, body: Arriving::Played(body) })
    }
}

impl Played {
    /// The exchange that answers `going`, or what to say if there is none.
    fn next(&mut self, going: &Going) -> Result<Exchange, String> {
        let line = format!("{} {}", going.method, going.url);
        self.asked.push(line.clone());
        let fits = |exchange: &Exchange| {
            let has = |(name, value): (&String, &String)| {
                going.headers.get(name).is_some_and(|sent| sent == value.as_str())
            };
            exchange.line() == line && exchange.asked.iter().all(has)
        };
        let mut last = None;
        for (at, (exchange, given)) in self.exchanges.iter().enumerate() {
            if fits(exchange) {
                last = Some(at);
                if !given {
                    break;
                }
            }
        }
        if let Some(at) = last {
            self.exchanges[at].1 = true;
            return Ok(self.exchanges[at].0.clone());
        }
        let mut why = format!("no answer is recorded for {line}. There are answers for:");
        for (exchange, _) in &self.exchanges {
            let _ = write!(why, "\n  {}", exchange.line());
            for (name, value) in &exchange.asked {
                let _ = write!(why, ", with {name}: {value}");
            }
        }
        self.unknown.push(line);
        Err(why)
    }
}

/// A body that is played.
pub(crate) struct Playing {
    left: VecDeque<Bytes>,
    breaks_off: bool,
}

impl Playing {
    /// The body `bytes`, which came already.
    pub(crate) fn whole(bytes: Vec<u8>) -> Playing {
        Playing { left: VecDeque::from([bytes.into()]), breaks_off: false }
    }

    pub(crate) async fn piece(&mut self, host: &str) -> Result<Option<Bytes>, Problem> {
        match self.left.pop_front() {
            None if self.breaks_off => Err(Problem::BrokenOff { host: host.to_owned() }),
            piece => Ok(piece),
        }
    }
}
