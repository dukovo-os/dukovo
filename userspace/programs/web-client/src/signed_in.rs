// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tokens of a person who is signed in, and new ones in time.
//!
//! [`SignedIn`] gets new tokens shortly before the old ones end. A server
//! takes back an old refresh token once it gave another, so a renewal goes on
//! to its end though the task that wanted the token is canceled, and the app
//! stores the new ones before anything uses them.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use dukui::Secret;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::address;
use crate::client::Client;
use crate::problem::Problem;
use crate::request::Request;
use crate::sign_in::{CodeSignIn, SignInProblem, TokenAnswer, question, unclear};

/// How long tokens that are still good are used on after a renewal that did
/// not work, before the next one: each makes all who want a token wait.
const PAUSE: Duration = Duration::from_secs(30);

/// What a server gives an app to act for the person with.
#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    pub(crate) access: Secret,
    pub(crate) refresh: Option<Secret>,
    pub(crate) rights: Vec<String>,
    pub(crate) ends: Option<SystemTime>,
    /// From when on another one is asked for.
    pub(crate) renew_from: Option<SystemTime>,
}

/// [`Tokens`] as they are written for the keyring.
#[derive(Serialize, Deserialize)]
struct Written {
    access: String,
    refresh: Option<String>,
    rights: Vec<String>,
    ends: Option<u64>,
    renew_from: Option<u64>,
}

impl Tokens {
    /// A token that the person made on the server's own page and gave to the
    /// app, which neither ends nor can be renewed.
    #[must_use]
    pub fn given(token: Secret) -> Tokens {
        Tokens { access: token, refresh: None, rights: Vec::new(), ends: None, renew_from: None }
    }

    /// What the app signs its requests with ([`Request::bearer`]).
    #[must_use]
    pub fn access(&self) -> &Secret {
        &self.access
    }

    /// The rights that the server gave, which may be fewer than the app asked
    /// for. Empty when it did not say.
    #[must_use]
    pub fn rights(&self) -> &[String] {
        &self.rights
    }

    /// When they end, if they do.
    #[must_use]
    pub fn ends(&self) -> Option<SystemTime> {
        self.ends
    }

    /// All of it as one secret, for an entry of the keyring.
    #[must_use]
    pub fn to_secret(&self) -> Secret {
        let seconds = |time: Option<SystemTime>| {
            Some(time?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs())
        };
        let written = Written {
            access: self.access.expose_secret().to_owned(),
            refresh: self.refresh.as_ref().map(|token| token.expose_secret().to_owned()),
            rights: self.rights.clone(),
            ends: seconds(self.ends),
            renew_from: seconds(self.renew_from),
        };
        // Texts and numbers are always JSON.
        Secret::new(serde_json::to_string(&written).unwrap_or_default())
    }

    /// The tokens in an entry that [`to_secret`](Tokens::to_secret) made, or
    /// nothing if it is none.
    #[must_use]
    pub fn from_secret(entry: &Secret) -> Option<Tokens> {
        let written: Written = serde_json::from_str(entry.expose_secret()).ok()?;
        let time = |seconds: Option<u64>| {
            SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds?))
        };
        Some(Tokens {
            access: Secret::new(written.access),
            refresh: written.refresh.map(Secret::new),
            rights: written.rights,
            ends: time(written.ends),
            renew_from: time(written.renew_from),
        })
    }
}

impl CodeSignIn {
    /// Gets other tokens for `tokens`, which are then no longer good.
    async fn renew(question: Request, tokens: Tokens) -> Result<Tokens, SignInProblem> {
        let clock = question.client.shared.clock.clone();
        let refresh: Vec<&Secret> = tokens.refresh.iter().collect();
        let answer = question.any_answer().await?;
        if matches!(answer.status(), 408 | 429 | 500..) {
            let host = address::host_of(&answer.from);
            return Err(Problem::Busy { host, until: None }.into());
        }
        let Ok(given) = serde_json::from_slice::<TokenAnswer>(answer.bytes()) else {
            return Err(unclear(&answer, &refresh));
        };
        match given.error.as_deref() {
            None => given
                .tokens(&tokens.rights, tokens.refresh.as_ref(), clock.now())
                .ok_or_else(|| unclear(&answer, &refresh)),
            // Not every server has the name that RFC 6749 gives it.
            Some("invalid_grant" | "bad_refresh_token") => Err(SignInProblem::Over),
            Some(_) => Err(unclear(&answer, &refresh)),
        }
    }

    /// The question for new tokens, or nothing if they cannot be renewed.
    fn renewal(&self, client: &Client, tokens: &Tokens) -> Option<Request> {
        let refresh = tokens.refresh.as_ref()?;
        let fields = [
            ("client_id", self.app.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.expose_secret()),
        ];
        Some(question(client, &self.tokens, &fields, &[refresh]))
    }
}

/// Hears of the tokens that took the place of others.
type OnRenewed = Arc<dyn Fn(&Tokens) + Send + Sync>;

/// A person who is signed in: the tokens, and new ones in time. Copies share
/// them.
#[derive(Clone)]
pub struct SignedIn {
    server: CodeSignIn,
    client: Client,
    tokens: Arc<Mutex<Tokens>>,
    on_renewed: OnRenewed,
}

impl SignedIn {
    /// Keeps `tokens` of `server` and renews them with `client`. `store` is
    /// given each new ones before they are used, on a thread that may wait:
    /// it writes them to the keyring, or the person has to sign in again at
    /// the next start.
    pub fn new(
        server: CodeSignIn,
        client: &Client,
        tokens: Tokens,
        store: impl Fn(&Tokens) + Send + Sync + 'static,
    ) -> SignedIn {
        SignedIn {
            server,
            client: client.clone(),
            tokens: Arc::new(Mutex::new(tokens)),
            on_renewed: Arc::new(store),
        }
    }

    /// A token that is good now. If the one there is ends soon, this gets
    /// another first, and all who ask meanwhile wait for that one.
    ///
    /// # Errors
    ///
    /// [`SignInProblem::Over`] when the person has to sign in again, and why
    /// the server could not be asked when the token there is has ended.
    pub async fn token(&self) -> Result<Secret, SignInProblem> {
        let mut tokens = Arc::clone(&self.tokens).lock_owned().await;
        let now = self.client.shared.clock.now();
        if tokens.renew_from.is_none_or(|from| now < from) {
            return Ok(tokens.access.clone());
        }
        let has_ended = tokens.ends.is_some_and(|ends| ends <= now);
        let Some(mut question) = self.server.renewal(&self.client, &tokens) else {
            let good = (!has_ended).then(|| tokens.access.clone());
            return good.ok_or(SignInProblem::Over);
        };
        // Who began this is known in this task alone.
        question.ask_to_go().await?;
        let (store, clock) = (Arc::clone(&self.on_renewed), self.client.shared.clock.clone());
        let renewal = tokio::spawn(async move {
            let renewed = match CodeSignIn::renew(question, tokens.clone()).await {
                Ok(renewed) => renewed,
                // What there is still does.
                Err(SignInProblem::Web(_) | SignInProblem::Unclear { .. }) if !has_ended => {
                    let next = clock.now() + PAUSE;
                    tokens.renew_from = Some(tokens.ends.map_or(next, |ends| next.min(ends)));
                    return Ok(tokens.access.clone());
                }
                Err(problem) => return Err(problem),
            };
            let stored = renewed.clone();
            let _ = tokio::task::spawn_blocking(move || store(&stored)).await;
            *tokens = renewed;
            Ok(tokens.access.clone())
        });
        renewal.await.unwrap_or(Err(SignInProblem::Unclear { says: None }))
    }

    /// The tokens as they are, to look at their rights.
    pub async fn tokens(&self) -> Tokens {
        self.tokens.lock().await.clone()
    }
}

impl fmt::Debug for SignedIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedIn").field("server", &self.server).finish_non_exhaustive()
    }
}
