// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How an app talks to a server (ADR 1478, and the handbook's page on apps
//! and servers): a [`Client`] with limits that nothing turns off, answers
//! kept for when there is no network, signing in with a code, and recorded
//! answers for the app's tests.
//!
//! ```
//! use serde::Deserialize;
//! use web_client::{Client, Problem};
//!
//! #[derive(Deserialize)]
//! struct Recipe {
//!     name: String,
//! }
//!
//! async fn recipes(client: Client, url: dukui::Url) -> Result<Vec<Recipe>, Problem> {
//!     client.get(&url).header("accept", "application/json").send().await?.json()
//! }
//! ```
//!
//! An app runs it in a task (`cx.spawn`), and shows a [`Problem`] as its
//! `Reason`. Before each request the client asks DukUI whether whoever began
//! the command may have something sent ([`outbound`](dukui::outbound::outbound)),
//! so an app calls nothing for that and nothing is sent outside a task.
//!
//! # What an app in the sandbox sees of the network
//!
//! - **Whether it has one.** `network.outbound` in the manifest gives it
//!   sockets of its own; without it a connection fails as on a machine
//!   without a network.
//! - **The authorities** that the computer trusts, with those that its
//!   administrator added, as the file `/etc/ssl/certs/ca-certificates.crt`
//!   (ADR 0192). No list is built in.
//! - **No proxy.** An app starts with a clean environment (ADR 0225), and the
//!   system has no setting for one. Where the variables `https_proxy`,
//!   `http_proxy`, `all_proxy` and `no_proxy` are set, as on a developer's
//!   computer, they count.
//! - **Whether it costs money**, by `dukui::system::network()`, which reads
//!   one line that netd(8) writes (ADRs 0486 and 1174). That is for the app
//!   to ask before it starts something large: what is large for the person is
//!   nothing a client knows.
//!
//! # Where to look when it misbehaves
//!
//! `request` has the order of the steps. What failed on the way is told apart
//! in `web::problem_of`; why an answer is not kept, in `store::may_be_kept`
//! and `Request::place`; why a server is not asked, in `pace`. A [`Problem`]
//! prints more for a developer than its `Reason` says to a person.

#![forbid(unsafe_code)]

mod address;
mod answer;
mod chance;
mod client;
mod clock;
mod download;
mod flights;
mod headers;
mod limits;
mod pace;
mod pages;
mod problem;
#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod readers;
#[cfg(feature = "testing")]
pub mod recorded;
mod request;
#[cfg(test)]
mod scratch;
mod sign_in;
mod signed_in;
mod store;
#[cfg(test)]
mod tests;
mod transport;
mod unpack;
mod web;

pub use answer::{Answer, Freshness, Incoming};
pub use client::{Client, ClientBuilder};
pub use limits::Limits;
pub use pages::{PageStream, Pages};
pub use problem::{Detour, Distrust, Problem};
pub use request::Request;
pub use sign_in::{CodeSignIn, CodeToEnter, SignInProblem};
pub use signed_in::{SignedIn, Tokens};
pub use store::Store;

dukui::library!("web-client");
