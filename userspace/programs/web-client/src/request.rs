// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A request, from the app's first word to the answer.
//!
//! [`Request::send`] goes down these steps, each of which calls the next:
//! the answer that is kept ([`kept`]), the repeats (`repeated`), the
//! redirects (`followed`) and the transport. So every limit and rule holds
//! for each repeat and each redirect anew. Who began the command is asked
//! first, by [`outbound`], and again for each server that the request is
//! sent on to.

mod kept;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use dukui::outbound::{in_task, outbound};
use dukui::{Secret, Url as Address};
use reqwest::Method;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::Serialize;
use url::Url;

use crate::address::{self, host_of};
use crate::answer::{Answer, Incoming};
use crate::chance;
use crate::client::Client;
use crate::flights::Asked;
use crate::headers::{for_anybody, is_secret, only};
use crate::limits::{HEAD, HEADERS, PATIENCE, REDIRECTS, REPEATS};
use crate::pace::{self, Counter};
use crate::problem::{Detour, Problem};
use crate::transport::{Going, OnSent};

/// A request that an app makes of a [`Client`], and then sends with
/// [`send`](Request::send), [`stream`](Request::stream),
/// [`pages`](Request::pages) or [`download`](Request::download).
#[derive(Clone)]
#[must_use = "a request does nothing until it is sent"]
pub struct Request {
    pub(crate) client: Client,
    pub(crate) method: Method,
    /// Where it goes, or why it cannot be sent: the first thing that was
    /// wrong, which sending it tells.
    pub(crate) url: Result<Url, Problem>,
    headers: HeaderMap,
    body: Option<Bytes>,
    on_sent: Option<OnSent>,
    /// What it is signed with, which no error may tell and no file may hold,
    /// whoever says it.
    secrets: Vec<Secret>,
    account: Option<String>,
    pub(crate) most: u64,
    not_older_than: Duration,
    repeats: bool,
    /// Whether a redirect is an error.
    stays: bool,
    /// Whether it was asked already whether this may be sent.
    may_go: bool,
}

impl Request {
    pub(crate) fn new(client: &Client, method: Method, url: &Address) -> Request {
        let repeats = matches!(method, Method::GET | Method::PUT | Method::DELETE);
        let url = address::read(url.as_str());
        Request {
            client: client.clone(),
            method,
            secrets: url.as_ref().map_or_default(address::secrets_in),
            url,
            headers: HeaderMap::new(),
            body: None,
            on_sent: None,
            account: None,
            most: client.shared.limits.size,
            not_older_than: Duration::ZERO,
            repeats,
            stays: false,
            may_go: false,
        }
    }

    /// Adds a header. One that holds a token is added with
    /// [`secret_header`](Request::secret_header).
    pub fn header(mut self, name: &str, value: &str) -> Request {
        self.put(name, value, is_secret(name));
        self
    }

    /// Adds a header whose value goes to this server alone and into no error,
    /// log or file, such as `X-Api-Key`.
    pub fn secret_header(mut self, name: &str, value: &Secret) -> Request {
        self.put(name, value.expose_secret(), true);
        self
    }

    /// Signs the request with `token`, as most servers take it.
    pub fn bearer(mut self, token: &Secret) -> Request {
        self.put("authorization", &format!("Bearer {}", token.expose_secret()), true);
        self.secrets.push(token.clone());
        self
    }

    /// Signs the request with a name and a password.
    pub fn basic(mut self, name: &str, password: &Secret) -> Request {
        let packed = STANDARD.encode(format!("{name}:{}", password.expose_secret()));
        self.put("authorization", &format!("Basic {packed}"), true);
        self.secrets.extend([password.clone(), Secret::new(packed)]);
        self
    }

    /// Says whose request it is, in words that the app tells its accounts
    /// apart by. Answers to a request with a secret, be it in the address, are
    /// kept only when it has an account, and are given to requests of the same
    /// one alone.
    pub fn account(mut self, account: &str) -> Request {
        self.account = Some(account.to_owned());
        self
    }

    /// Carries `value` as JSON.
    pub fn json(mut self, value: &impl Serialize) -> Request {
        match serde_json::to_vec(value) {
            Ok(body) => self.body(body, "application/json"),
            Err(error) => {
                self.refuse(format!("the JSON: {error}"));
                self
            }
        }
    }

    /// Carries `fields` as a web page's form does.
    pub fn form(self, fields: &[(&str, &str)]) -> Request {
        let form =
            url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
        self.body(form, "application/x-www-form-urlencoded")
    }

    /// Carries `body`, which is of the type `kind`, such as `image/png`.
    pub fn body(mut self, body: impl Into<Bytes>, kind: &str) -> Request {
        self.body = Some(body.into());
        self.put("content-type", kind, false);
        self
    }

    /// Calls `heard` with how many bytes of the body went out and how many
    /// there are, as they go.
    pub fn on_sent(mut self, heard: impl Fn(u64, u64) + Send + Sync + 'static) -> Request {
        self.on_sent = Some(Arc::new(heard));
        self
    }

    /// Takes an answer of up to `bytes`, in place of the client's limit.
    pub fn at_most(mut self, bytes: u64) -> Request {
        self.most = bytes;
        self
    }

    /// Is content with an answer that is kept and for which the server said
    /// within this time that it holds. Without it the server is asked each
    /// time, which costs little: it only says that nothing changed.
    pub fn not_older_than(mut self, age: Duration) -> Request {
        self.not_older_than = age;
        self
    }

    /// Says that the request does no harm twice, so that it may be made again
    /// when its answer is lost. Reading, putting and removing are so anyway;
    /// a POST or a PATCH is only if the server makes it so.
    pub fn repeatable(mut self) -> Request {
        self.repeats = true;
        self
    }

    /// Goes to this server alone, and carries `secret` somewhere in its body.
    pub(crate) fn stays_with(mut self, secrets: &[&Secret]) -> Request {
        self.stays = true;
        self.secrets.extend(secrets.iter().map(|&secret| secret.clone()));
        self
    }

    fn put(&mut self, name: &str, value: &str, secret: bool) {
        if secret && !value.is_empty() {
            self.secrets.push(Secret::new(value));
        }
        let name = name.parse::<HeaderName>();
        match (name, HeaderValue::from_str(value)) {
            (Ok(name), Ok(mut value)) => {
                value.set_sensitive(secret);
                self.headers.insert(name, value);
            }
            (Ok(name), Err(_)) => self.refuse(format!("the value of the header {name}")),
            (Err(_), _) => self.refuse("the name of a header".to_owned()),
        }
    }

    fn refuse(&mut self, what: String) {
        if self.url.is_ok() {
            self.url = Err(Problem::Unsendable { what });
        }
    }

    /// Sends it and waits for the whole answer.
    ///
    /// # Errors
    ///
    /// A [`Problem`] when there is no answer, the server refuses, or a limit
    /// is reached.
    pub async fn send(mut self) -> Result<Answer, Problem> {
        self.ask_to_go().await?;
        if self.method != Method::GET {
            return self.whole(&[]).await;
        }
        let headers = self.headers.iter().map(|(name, value)| (name.clone(), value.clone()));
        let asked = Asked {
            address: self.url.clone()?.into(),
            account: self.account.clone(),
            headers: headers.collect(),
            most: self.most,
            not_older_than: self.not_older_than,
        };
        self.client.shared.flights.join(asked, self.kept_or_asked()).await
    }

    /// Sends it and waits only until the answer begins, which then comes in
    /// pieces. It is neither kept nor shared with another request.
    ///
    /// # Errors
    ///
    /// As [`send`](Request::send).
    pub async fn stream(mut self) -> Result<Incoming, Problem> {
        self.ask_to_go().await?;
        self.repeated(&[]).await
    }

    /// Asks whether whoever began this may have it sent.
    pub(crate) async fn ask_to_go(&mut self) -> Result<(), Problem> {
        if !self.may_go {
            self.may_be_sent_to(&self.url.clone()?).await?;
            self.may_go = true;
        }
        Ok(())
    }

    async fn may_be_sent_to(&self, url: &Url) -> Result<(), Problem> {
        let shared = &self.client.shared;
        if !address::is_private(url, &shared.in_the_clear) {
            return Err(Problem::InTheClear { host: host_of(url) });
        }
        if shared.is_rehearsal && !in_task() {
            return Ok(());
        }
        let address = Address::parse(url.as_str()).map_err(|_| Problem::BadAddress)?;
        Ok(outbound(&address).await?)
    }

    /// The whole answer to the request with the headers `more`. One that
    /// breaks off on the way is asked for again as one that does not begin.
    async fn whole(&self, more: &[(HeaderName, HeaderValue)]) -> Result<Answer, Problem> {
        let mut number = 0;
        loop {
            let answer = match self.once(more).await {
                Ok(incoming) => incoming.whole().await,
                Err(problem) => Err(problem),
            };
            match answer {
                Ok(answer) => return Ok(answer),
                Err(problem) => self.before_again(problem, &mut number).await?,
            }
        }
    }

    /// The beginning of the answer to the request with the headers `more`.
    pub(crate) async fn repeated(
        &self,
        more: &[(HeaderName, HeaderValue)],
    ) -> Result<Incoming, Problem> {
        let mut number = 0;
        loop {
            match self.once(more).await {
                Ok(incoming) => return Ok(incoming),
                Err(problem) => self.before_again(problem, &mut number).await?,
            }
        }
    }

    /// Waits as long as is kind before the request is made again after
    /// `problem`, which is given back when it is not made again.
    pub(crate) async fn before_again(
        &self,
        problem: Problem,
        number: &mut u32,
    ) -> Result<(), Problem> {
        let clock = &self.client.shared.clock;
        let named = match &problem {
            Problem::Busy { until, .. } => *until,
            _ => None,
        };
        let is_long = named.is_some_and(|until| {
            until.duration_since(clock.now()).is_ok_and(|left| left > PATIENCE)
        });
        if !self.repeats || !problem.may_pass() || is_long || *number == REPEATS {
            return Err(problem);
        }
        *number += 1;
        // Where the server said when, `turn` waits for it.
        if named.is_none() {
            clock.sleep(pace::backoff(*number, chance::share())).await;
        }
        Ok(())
    }

    /// Waits until the server takes requests again, if it said when and that
    /// is soon.
    async fn turn(&self, url: &Url) -> Result<(), Problem> {
        let (holds, clock) = (&self.client.shared.holds, &self.client.shared.clock);
        let counter = Counter::of(url, self.account.as_deref());
        while let Some(left) = holds.left(&counter, clock.now()) {
            if left > PATIENCE {
                let until = clock.now().checked_add(left);
                return Err(Problem::Busy { host: host_of(url), until });
            }
            // Others wait for the same moment.
            clock.sleep(left + Duration::from_secs(1).mul_f64(chance::share())).await;
        }
        Ok(())
    }

    /// Makes the request once, and gives its answer if the server does not
    /// refuse.
    pub(crate) async fn once(
        &self,
        more: &[(HeaderName, HeaderValue)],
    ) -> Result<Incoming, Problem> {
        let incoming = self.followed(self.url.clone()?, more).await?;
        let status = incoming.status();
        let now = self.client.shared.clock.now();
        let no_more = pace::no_more(status, incoming.headers(), now);
        if let Some(Some(until)) = no_more {
            // It speaks for itself, and not for the one that sent us on to it.
            let counter = Counter::of(incoming.from(), self.account.as_deref());
            self.client.shared.holds.hold(counter, until, now);
        }
        let host = host_of(incoming.from());
        let asked_whether_it_holds = more.iter().any(|(name, _)| name.as_str().starts_with("if-"));
        match (status, no_more) {
            (200..=299, _) => Ok(incoming),
            (304, _) if asked_whether_it_holds => Ok(incoming),
            (_, Some(until)) => Err(Problem::Busy { host, until }),
            _ => {
                let says = incoming.words(&self.secrets).await;
                Err(Problem::Refused { host, status, says })
            }
        }
    }

    /// Follows the redirects from `url` to the answer.
    async fn followed(
        &self,
        mut url: Url,
        more: &[(HeaderName, HeaderValue)],
    ) -> Result<Incoming, Problem> {
        let shared = &self.client.shared;
        let limits = crate::Limits { size: self.most, ..shared.limits };
        let mut headers = self.headers.clone();
        headers.entry("accept-encoding").or_insert(HeaderValue::from_static("gzip"));
        headers.extend(more.iter().cloned());
        let (mut method, mut body) = (self.method.clone(), self.body.clone());
        for _ in 0..=REDIRECTS {
            self.turn(&url).await?;
            let going = Going {
                method: method.clone(),
                url: url.clone(),
                headers: headers.clone(),
                body: body.clone(),
                on_sent: self.on_sent.clone(),
                #[cfg(feature = "testing")]
                secrets: self.secrets.clone(),
            };
            let host = host_of(&url);
            let heard = shared.transport.send(going, &limits, &shared.clock).await?;
            // HTTP/2 counts the bytes alone.
            if head_size(&heard.headers) > HEAD || heard.headers.len() > HEADERS {
                let what = "its headers are too large".to_owned();
                return Err(Problem::Unreadable { host, what });
            }
            let location = only(&heard.headers, "location");
            let onward = address::onward((&url, &method), body.is_some(), (heard.status, location));
            let refuse = |why| Problem::SentOn { host: host.clone(), why };
            let Some(onward) = onward.map_err(refuse)? else {
                return Incoming::new(url, heard, limits, shared.clock.clone());
            };
            if self.stays {
                return Err(refuse(Detour::Elsewhere));
            }
            if !onward.same_server {
                // They stay away for good, also if the next redirect leads
                // back: who sent the request on chose where.
                headers = for_anybody(&headers);
                self.may_be_sent_to(&onward.url).await?;
            }
            if !onward.with_body {
                body = None;
                headers.remove("content-type");
            }
            (url, method) = (onward.url, onward.method);
        }
        Err(Problem::SentOn { host: host_of(&url), why: Detour::TooOften })
    }

    /// The same request for `next`, a page that the answer from `named_by`
    /// names. What it is signed with and what it carries go along only while
    /// the server that the app asked is the one that answers and the one that
    /// is named: another, which a redirect led to, chooses no address for them.
    pub(crate) fn onward_to(&self, next: &Url, named_by: &Url) -> Result<Request, Problem> {
        let from = self.url.clone()?;
        let refuse = |why| Problem::SentOn { host: host_of(named_by), why };
        let next = address::read(next.as_str()).map_err(|_| refuse(Detour::Nowhere))?;
        if named_by.scheme() == "https" && next.scheme() != "https" {
            return Err(refuse(Detour::InTheClear));
        }
        let mut request = self.clone();
        if [next.origin(), named_by.origin()].iter().any(|origin| *origin != from.origin()) {
            if request.body.is_some() {
                return Err(refuse(Detour::Elsewhere));
            }
            request.headers = for_anybody(&request.headers);
            request.may_go = false;
        }
        request.url = Ok(next);
        Ok(request)
    }

    /// Sends it once and gives the answer whatever it says, for a server that
    /// refuses in words the caller knows.
    pub(crate) async fn any_answer(mut self) -> Result<Answer, Problem> {
        self.ask_to_go().await?;
        self.followed(self.url.clone()?, &[]).await?.whole().await
    }
}

fn head_size(headers: &HeaderMap) -> usize {
    // A line has a colon, a space and its end.
    headers.iter().map(|(name, value)| name.as_str().len() + value.len() + 4).sum()
}

/// Shows where it goes, without what the address asks, and that it is signed.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("host", &self.url.as_ref().map(host_of))
            .field("signed", &!self.secrets.is_empty())
            .finish_non_exhaustive()
    }
}
