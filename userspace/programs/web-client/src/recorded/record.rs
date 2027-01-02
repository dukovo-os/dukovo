// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Recording what a real server answers.
//!
//! The file goes into version control, so it is made of what is known to be
//! harmless, and not by taking away what is known to harm: of the headers,
//! only those on a list. Nothing of what a request carried is written. What
//! then is in the texts is cleaned in [`clean`](super::clean), which knows
//! from here what the requests were signed with, and refuses in doubt.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use dukui::Secret;
use reqwest::header::{HeaderMap, HeaderValue};

use super::{Exchange, clean};
use crate::client::{Client, ClientBuilder};
use crate::clock::{Clock, Pulse};
use crate::headers::{is_secret, only};
use crate::limits::Limits;
use crate::problem::Problem;
use crate::transport::{Arriving, Going, Heard, Transport};
use crate::web::Web;

/// The headers of a request that decide what comes back.
const ASKED: [&str; 3] = ["accept", "if-none-match", "range"];

/// The headers of an answer that say nothing of who asked. Those of a limit
/// begin with one of [`LIMITS`].
const ANSWERED: [&str; 10] = [
    "cache-control",
    "content-range",
    "content-type",
    "etag",
    "last-modified",
    "link",
    "location",
    "retry-after",
    "x-total",
    "x-total-count",
];
const LIMITS: [&str; 2] = ["ratelimit", "x-ratelimit"];

/// Records what a server answers, to be played by
/// [`Recorded`](super::Recorded).
///
/// ```no_run
/// use web_client::Client;
/// use web_client::recorded::Recorder;
///
/// # async fn record(url: dukui::Url, token: dukui::Secret) -> Result<(), Box<dyn std::error::Error>> {
/// let recorder = Recorder::new();
/// let client = recorder.client(Client::builder("Recipes/1.0"));
/// client.get(&url).bearer(&token).send().await?;
/// recorder.save("tests/recipes.toml")?;
/// # Ok(())
/// # }
/// ```
///
/// Look at the file before you share it. A name that a server writes in the
/// middle of a sentence is known only if it stands in a field too, and the
/// number of an account looks like any other.
#[derive(Debug, Default)]
pub struct Recorder {
    notes: Arc<Notes>,
}

/// What was recorded so far.
#[derive(Default)]
pub(crate) struct Notes(Mutex<Noted>);

#[derive(Default)]
struct Noted {
    exchanges: Vec<Exchange>,
    /// What the requests were signed with, and the cookies that came.
    secrets: Vec<Secret>,
    names: BTreeSet<String>,
}

impl std::fmt::Debug for Notes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notes").field("exchanges", &self.lock().exchanges.len()).finish()
    }
}

impl Recorder {
    /// Nothing is recorded yet.
    #[must_use]
    pub fn new() -> Recorder {
        Recorder::default()
    }

    /// The client that `builder` makes, whose answers are recorded. It talks
    /// to the real server, outside an app too: a small program of your own
    /// makes the recording.
    #[must_use]
    pub fn client(&self, builder: ClientBuilder) -> Client {
        let (agent, limits) = builder.agent();
        let web = Web::new(agent, limits);
        self.over(builder, web)
    }

    pub(crate) fn over(&self, builder: ClientBuilder, web: Web) -> Client {
        builder.over(Transport::Noted(web, Arc::clone(&self.notes)), Clock::Machine, true)
    }

    /// Replaces `name` wherever it stands, such as the name of an
    /// organization.
    #[must_use]
    pub fn hide(self, name: &str) -> Recorder {
        self.notes.lock().names.insert(name.to_owned());
        self
    }

    /// Writes what was recorded to the file `path`.
    ///
    /// # Errors
    ///
    /// If the file cannot be written, a secret or a name would be in it, or an
    /// answer cannot be looked through for them. The error says which.
    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let text = {
            let noted = self.notes.lock();
            clean::text_of(noted.exchanges.clone(), &noted.secrets, &noted.names)?
        };
        let about = "# Recorded from a server. Tokens are left out, and accounts have other \
                     names.\n\n";
        std::fs::write(path, format!("{about}{text}"))
    }
}

impl Notes {
    fn lock(&self) -> std::sync::MutexGuard<'_, Noted> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends `going` over `web` and notes what comes.
    pub(crate) async fn around(
        &self,
        web: &Web,
        mut going: Going,
        limits: &Limits,
        clock: &Clock,
    ) -> Result<Heard, Problem> {
        // What is written is what can be read.
        going.headers.insert("accept-encoding", HeaderValue::from_static("identity"));
        let (method, url, asked) = (going.method.clone(), going.url.clone(), going.headers.clone());
        let mut secrets = std::mem::take(&mut going.secrets);
        secrets.extend(secrets_of(&asked));
        secrets.extend(going.body.iter().flat_map(|body| secrets_carried(body)));
        let host = crate::address::host_of(&url);
        let mut heard = web.send(going, limits, clock).await?;
        let mut body = Vec::new();
        loop {
            let next = clock.within(limits.quiet, &Pulse::new(), heard.body.piece(&host)).await;
            let too_slow = || Problem::TooSlow { host: host.clone() };
            let Some(piece) = next.ok_or_else(too_slow)?? else { break };
            body.extend_from_slice(&piece);
            if body.len() as u64 > limits.size {
                return Err(Problem::TooLarge { host, most: limits.size });
            }
        }
        let mut exchange = Exchange::new(method.as_str(), url.as_str()).status(heard.status);
        exchange.asked = listed(&asked, |name| ASKED.contains(&name));
        exchange.answer.headers = listed(&heard.headers, |name| {
            ANSWERED.contains(&name) || LIMITS.iter().any(|limit| name.starts_with(limit))
        });
        // What is no text may hold anything, a name in a picture too.
        exchange.answer.body = std::str::from_utf8(&body).ok().map(str::to_owned);
        secrets.extend(secrets_of(&heard.headers));
        let mut noted = self.lock();
        noted.exchanges.push(exchange);
        noted.secrets.extend(secrets);
        drop(noted);
        Ok(Heard { body: Arriving::Played(super::play::Playing::whole(body)), ..heard })
    }
}

/// The headers that `wanted` names and that are there once.
fn listed(headers: &HeaderMap, wanted: impl Fn(&str) -> bool) -> BTreeMap<String, String> {
    let names = headers.keys().map(reqwest::header::HeaderName::as_str).filter(|name| wanted(name));
    names.filter_map(|name| Some((name.to_owned(), only(headers, name)?.to_owned()))).collect()
}

/// The secrets in `headers`: the whole value of each header that is one, what
/// is behind a word such as `Bearer`, and what is behind the name of a cookie.
fn secrets_of(headers: &HeaderMap) -> Vec<Secret> {
    fn parts(value: &str) -> [Option<&str>; 3] {
        let cookie = value.split(';').next().and_then(|first| first.split_once('='));
        [Some(value), value.split_once(' ').map(|(_, token)| token), cookie.map(|(_, id)| id)]
    }
    let signed = headers
        .iter()
        .filter(|(name, value)| value.is_sensitive() || is_secret(name.as_str()))
        .filter_map(|(_, value)| value.to_str().ok());
    signed.flat_map(parts).flatten().map(Secret::new).collect()
}

/// What `body`, a form that was sent, has under the name of a secret.
fn secrets_carried(body: &[u8]) -> Vec<Secret> {
    let fields = url::form_urlencoded::parse(body).filter(|(name, _)| is_secret(name));
    fields.map(|(_, value)| Secret::new(value)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_says_what_it_was_signed_with() {
        let mut headers = HeaderMap::new();
        let mut secret = HeaderValue::from_static("Bearer t0ken");
        secret.set_sensitive(true);
        headers.insert("authorization", secret);
        headers.insert("private-token", HeaderValue::from_static("pr1vate"));
        headers.insert("set-cookie", HeaderValue::from_static("id=c00kie; Path=/"));
        headers.insert("accept", HeaderValue::from_static("text/plain"));
        let secrets = secrets_of(&headers);
        let found: Vec<&str> = secrets.iter().map(Secret::expose_secret).collect();
        for secret in ["Bearer t0ken", "t0ken", "pr1vate", "c00kie"] {
            assert!(found.contains(&secret), "{secret} is not in {found:?}");
        }
        assert!(!found.contains(&"text/plain"));
        assert_eq!(listed(&headers, |name| ASKED.contains(&name)).len(), 1);
        let carried = secrets_carried(b"user=ada&password=pa%2F55&refresh_token=r3");
        assert_eq!(carried, [Secret::new("pa/55"), Secret::new("r3")]);
    }
}
