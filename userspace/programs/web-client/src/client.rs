// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client an app keeps: its connections, limits and kept answers, which
//! all its requests share.

use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use dukui::Url;
use reqwest::Method;

use crate::clock::Clock;
use crate::flights::Flights;
use crate::limits::{LONGEST, Limits};
use crate::pace::Holds;
use crate::request::Request;
use crate::store::Store;
use crate::transport::Transport;
use crate::web::Web;

/// Talks to servers. An app makes one and hands out copies of it, which share
/// its connections and what servers said of their limits.
///
/// ```
/// use web_client::Client;
///
/// // The name of the app and its version, which servers are told.
/// let client = Client::new("Recipes/1.0");
/// # let _ = client;
/// ```
#[derive(Clone)]
pub struct Client {
    pub(crate) shared: Arc<Shared>,
}

pub(crate) struct Shared {
    pub(crate) transport: Transport,
    pub(crate) clock: Clock,
    pub(crate) limits: Limits,
    pub(crate) in_the_clear: Vec<String>,
    pub(crate) store: Option<Store>,
    pub(crate) flights: Flights,
    pub(crate) holds: Holds,
    /// The files that downloads write.
    pub(crate) downloads: Mutex<HashSet<PathBuf>>,
    /// Whether nothing leaves the computer, so that there is nothing to
    /// refuse outside a task of an app.
    pub(crate) is_rehearsal: bool,
}

impl Client {
    /// A client that tells servers it is `agent`, such as `Recipes/1.0`, with
    /// the limits of [`Limits::default`] and no store.
    #[must_use]
    pub fn new(agent: &str) -> Client {
        Client::builder(agent).build()
    }

    /// Begins a client with more to say than [`Client::new`].
    #[must_use]
    pub fn builder(agent: &str) -> ClientBuilder {
        ClientBuilder {
            agent: agent.to_owned(),
            limits: Limits::default(),
            in_the_clear: Vec::new(),
            store: None,
        }
    }

    /// A request to read what is at `url`.
    pub fn get(&self, url: &Url) -> Request {
        Request::new(self, Method::GET, url)
    }

    /// A request to have the server take what the request carries.
    pub fn post(&self, url: &Url) -> Request {
        Request::new(self, Method::POST, url)
    }

    /// A request to change a part of what is at `url`.
    pub fn patch(&self, url: &Url) -> Request {
        Request::new(self, Method::PATCH, url)
    }

    /// A request to put what it carries at `url`.
    pub fn put(&self, url: &Url) -> Request {
        Request::new(self, Method::PUT, url)
    }

    /// A request to remove what is at `url`.
    pub fn delete(&self, url: &Url) -> Request {
        Request::new(self, Method::DELETE, url)
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").field("limits", &self.shared.limits).finish_non_exhaustive()
    }
}

/// A [`Client`] that is being made, by [`Client::builder`].
#[derive(Clone, Debug)]
pub struct ClientBuilder {
    agent: String,
    limits: Limits,
    in_the_clear: Vec<String>,
    store: Option<Store>,
}

impl ClientBuilder {
    /// Gives each request these limits, where it names none of its own. No
    /// time is longer than ten minutes.
    #[must_use]
    pub fn limits(mut self, limits: Limits) -> ClientBuilder {
        let (connect, quiet) = (limits.connect.min(LONGEST), limits.quiet.min(LONGEST));
        self.limits = Limits { connect, quiet, ..limits };
        self
    }

    /// Lets requests go to `host` over `http`, where everybody on the way can
    /// read and change them: a device in the house that knows no better.
    /// This computer itself needs no such word.
    #[must_use]
    pub fn in_the_clear_to(mut self, host: &str) -> ClientBuilder {
        self.in_the_clear.push(host.to_ascii_lowercase());
        self
    }

    /// Keeps answers that the server can be asked about again in `store`.
    #[must_use]
    pub fn store(mut self, store: Store) -> ClientBuilder {
        self.store = Some(store);
        self
    }

    /// The client.
    #[must_use]
    pub fn build(self) -> Client {
        let web = Web::new(&self.agent, self.limits);
        self.over(Transport::Web(web), Clock::Machine, false)
    }

    /// The client, whose requests `transport` carries.
    pub(crate) fn over(self, transport: Transport, clock: Clock, is_rehearsal: bool) -> Client {
        Client {
            shared: Arc::new(Shared {
                transport,
                clock,
                limits: self.limits,
                in_the_clear: self.in_the_clear,
                store: self.store,
                flights: Flights::default(),
                holds: Holds::default(),
                downloads: Mutex::default(),
                is_rehearsal,
            }),
        }
    }

    #[cfg(feature = "testing")]
    pub(crate) fn agent(&self) -> (&str, Limits) {
        (&self.agent, self.limits)
    }
}
