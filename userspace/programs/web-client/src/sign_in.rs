// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signing in with a code (RFC 8628, OAuth's device flow): the app shows a
//! short code, the person enters it on a page in their own browser, and the
//! app asks the server now and then whether they did.
//!
//! The app never sees a password, and the page is opened by the person alone.
//! An app shows the code with DukUI's [`code_sheet`](dukui::code_sheet), which
//! looks the same in every app.
//!
//! What is done with the tokens that came is in [`signed_in`](crate::signed_in).

use std::fmt;
use std::time::{Duration, SystemTime};

use dukui::{Reason, Secret, SignInCode, Text, Url, t};
use serde::Deserialize;
use serde_json::Value;

use crate::address;
use crate::answer::{Answer, SHORT, words_of};
use crate::client::Client;
use crate::problem::Problem;
use crate::request::Request;
use crate::signed_in::Tokens;

/// The kind of grant that a code is (RFC 8628, 3.4).
const WITH_CODE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// How long to wait between two questions where the server names no time, and
/// how much longer each time that it says that was too soon (RFC 8628, 3.5).
const INTERVAL: Duration = Duration::from_secs(5);

/// The longest wait between two questions, so that no server holds the person
/// for long after they entered the code.
const LONGEST_INTERVAL: Duration = Duration::from_mins(1);

/// The longest that a code is good for, whatever the server says.
const LONGEST_CODE: Duration = Duration::from_hours(1);

/// The most letters of a code. A person types it.
const CODE: usize = 32;

/// The most letters of the address of the page where they enter it. They type
/// that too, or read it to see where the code goes.
const PAGE: usize = 200;

/// How long before their end tokens are renewed at most.
const AHEAD: Duration = Duration::from_mins(5);

/// Why signing in did not work.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SignInProblem {
    /// The person said no in the browser.
    Refused,
    /// Nobody entered the code in time.
    RanOut,
    /// The server takes the tokens no more: the person has to sign in again.
    Over,
    /// The server does not do as RFC 8628 has it.
    Unclear {
        /// What the server said, in its own words, if it said something.
        says: Option<String>,
    },
    /// The server could not be asked.
    Web(Problem),
}

impl Reason for SignInProblem {
    fn reason(&self) -> Text {
        match self {
            SignInProblem::Refused => t!("web-client-sign-in-refused"),
            SignInProblem::RanOut => t!("web-client-sign-in-ran-out"),
            SignInProblem::Over => t!("web-client-sign-in-over"),
            SignInProblem::Unclear { says: None } => t!("web-client-sign-in-unclear"),
            SignInProblem::Unclear { says: Some(says) } => {
                t!("web-client-refused-says", why = t!("web-client-sign-in-unclear"), says = says)
            }
            SignInProblem::Web(problem) => problem.reason(),
        }
    }
}

impl fmt::Display for SignInProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason().in_english())
    }
}

impl std::error::Error for SignInProblem {}

impl From<Problem> for SignInProblem {
    fn from(problem: Problem) -> SignInProblem {
        SignInProblem::Web(problem)
    }
}

/// A server that people sign in to with a code.
///
/// ```
/// use dukui::Url;
/// use web_client::CodeSignIn;
///
/// # fn main() -> Result<(), dukui::UrlError> {
/// let server = CodeSignIn::new(
///     "recipes-app",
///     &Url::parse("https://example.org/login/device/code")?,
///     &Url::parse("https://example.org/login/oauth/access_token")?,
/// )
/// .rights(&["recipes:read", "profile"]);
/// # let _ = server;
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct CodeSignIn {
    pub(crate) app: String,
    codes: Url,
    pub(crate) tokens: Url,
    rights: Vec<String>,
}

/// A code for the person to enter, as [`CodeSignIn::start`] gives it.
#[derive(Clone, PartialEq)]
pub struct CodeToEnter {
    code: String,
    address: Url,
    ends: SystemTime,
    interval: Duration,
    device: Secret,
}

impl CodeToEnter {
    /// What the person enters, such as `WDJB-MJHT`.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The page where they enter it.
    #[must_use]
    pub fn address(&self) -> &Url {
        &self.address
    }

    /// When it runs out.
    #[must_use]
    pub fn ends(&self) -> SystemTime {
        self.ends
    }
}

/// Shows where the code is entered and not the code: whoever has it while it
/// is good can answer for the person.
impl fmt::Debug for CodeToEnter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodeToEnter")
            .field("address", &self.address)
            .field("ends", &self.ends)
            .finish_non_exhaustive()
    }
}

/// What DukUI's [`code_sheet`](dukui::code_sheet) shows of it.
impl From<&CodeToEnter> for SignInCode {
    fn from(code: &CodeToEnter) -> SignInCode {
        SignInCode::new(&code.code, &code.address, code.ends)
    }
}

/// What a server answers to the question for a code.
#[derive(Deserialize)]
struct CodeAnswer {
    device_code: String,
    user_code: String,
    // Google's first servers have the other name.
    #[serde(alias = "verification_url")]
    verification_uri: String,
    expires_in: u64,
    interval: Option<u64>,
}

/// What a server answers to the question for tokens: them, or an error.
#[derive(Deserialize)]
pub(crate) struct TokenAnswer {
    access_token: Option<String>,
    token_type: Option<String>,
    refresh_token: Option<String>,
    scope: Option<String>,
    expires_in: Option<u64>,
    pub(crate) error: Option<String>,
    interval: Option<u64>,
}

impl CodeSignIn {
    /// The server that gives codes at `codes` and tokens at `tokens`, to the
    /// app that is called `app` there, its client ID. That is no secret.
    #[must_use]
    pub fn new(app: &str, codes: &Url, tokens: &Url) -> CodeSignIn {
        CodeSignIn {
            app: app.to_owned(),
            codes: codes.clone(),
            tokens: tokens.clone(),
            rights: Vec::new(),
        }
    }

    /// Asks for these rights, which the server calls scopes.
    #[must_use]
    pub fn rights(mut self, rights: &[&str]) -> CodeSignIn {
        self.rights = rights.iter().map(|&right| right.to_owned()).collect();
        self
    }

    /// Gets a code for the person to enter. The app shows it, and waits with
    /// [`wait`](CodeSignIn::wait) at the same time.
    ///
    /// # Errors
    ///
    /// When the server cannot be asked or gives no code.
    pub async fn start(&self, client: &Client) -> Result<CodeToEnter, SignInProblem> {
        let rights = self.rights.join(" ");
        let mut fields = vec![("client_id", self.app.as_str())];
        if !rights.is_empty() {
            fields.push(("scope", &rights));
        }
        let answer = question(client, &self.codes, &fields, &[]).any_answer().await?;
        let now = client.shared.clock.now();
        let read = || {
            let given: CodeAnswer = serde_json::from_slice(answer.bytes()).ok()?;
            let code = given.user_code.trim();
            let typed = |c: char| matches!(c, ' '..='~');
            if code.is_empty() || code.len() > CODE || !code.chars().all(typed) {
                return None;
            }
            // The person is sent there, so it is a page of the web.
            let page = address::read(&given.verification_uri).ok()?;
            let is_short = page.as_str().len() <= PAGE;
            if !is_short || !address::is_private(&page, &client.shared.in_the_clear) {
                return None;
            }
            let good_for = Duration::from_secs(given.expires_in).min(LONGEST_CODE);
            Some(CodeToEnter {
                code: code.to_owned(),
                address: Url::parse(page.as_str()).ok()?,
                ends: now + good_for,
                interval: interval(given.interval),
                device: Secret::new(given.device_code),
            })
        };
        read().ok_or_else(|| unclear(&answer, &[]))
    }

    /// Waits until the person entered `code`, and gives the tokens. To stop
    /// waiting, the app cancels the task.
    ///
    /// # Errors
    ///
    /// [`SignInProblem::Refused`] when they say no,
    /// [`SignInProblem::RanOut`] when the code is no longer good, and others
    /// when the server cannot be trusted or does not know the code. That it
    /// cannot be reached for a while ends nothing.
    pub async fn wait(&self, client: &Client, code: &CodeToEnter) -> Result<Tokens, SignInProblem> {
        let clock = &client.shared.clock;
        let fields = [
            ("client_id", self.app.as_str()),
            ("device_code", code.device.expose_secret()),
            ("grant_type", WITH_CODE),
        ];
        let mut interval = code.interval;
        loop {
            let left = code.ends.duration_since(clock.now()).unwrap_or_default();
            if left <= interval {
                clock.sleep(left).await;
                return Err(SignInProblem::RanOut);
            }
            clock.sleep(interval).await;
            let question = question(client, &self.tokens, &fields, &[&code.device]);
            let answer = match question.any_answer().await {
                // Its trouble, and no word about the code.
                Ok(answer) if matches!(answer.status(), 408 | 429 | 500..) => {
                    interval = (interval * 2).min(LONGEST_INTERVAL);
                    continue;
                }
                Ok(answer) => answer,
                Err(problem) if problem.is_no_answer() => {
                    interval = (interval * 2).min(LONGEST_INTERVAL);
                    continue;
                }
                Err(problem) => return Err(problem.into()),
            };
            let Ok(given) = serde_json::from_slice::<TokenAnswer>(answer.bytes()) else {
                return Err(unclear(&answer, &[&code.device]));
            };
            match given.error.as_deref() {
                None => {
                    let tokens = given.tokens(&self.rights, None, clock.now());
                    return tokens.ok_or_else(|| unclear(&answer, &[&code.device]));
                }
                Some("authorization_pending") => {}
                Some("slow_down") => {
                    let named = given.interval.map_or_default(Duration::from_secs);
                    interval = (interval + INTERVAL).max(named).min(LONGEST_INTERVAL);
                }
                Some("access_denied") => return Err(SignInProblem::Refused),
                Some("expired_token") => return Err(SignInProblem::RanOut),
                Some(_) => return Err(unclear(&answer, &[&code.device])),
            }
        }
    }
}

/// A question to the server, which is never sent on to another: it may carry
/// what tokens are given for.
pub(crate) fn question(
    client: &Client,
    at: &Url,
    fields: &[(&str, &str)],
    secrets: &[&Secret],
) -> Request {
    client
        .post(at)
        // Some servers answer in the form of a form without it.
        .header("accept", "application/json")
        .form(fields)
        .at_most(SHORT)
        .stays_with(secrets)
}

fn interval(named: Option<u64>) -> Duration {
    named.map_or(INTERVAL, Duration::from_secs).clamp(Duration::from_secs(1), LONGEST_INTERVAL)
}

pub(crate) fn unclear(answer: &Answer, secrets: &[&Secret]) -> SignInProblem {
    // A success that is not understood may have tokens in it.
    let refused = !(200..300).contains(&answer.status()) || {
        serde_json::from_slice::<Value>(answer.bytes())
            .is_ok_and(|value| value.get("error").is_some())
    };
    let secrets: Vec<Secret> = secrets.iter().map(|&secret| secret.clone()).collect();
    let says = || {
        let kind = answer.header("content-type").unwrap_or_default();
        words_of(&kind.to_ascii_lowercase(), answer.text().ok()?, &secrets)
    };
    SignInProblem::Unclear { says: if refused { says() } else { None } }
}

impl TokenAnswer {
    /// The tokens, with the `rights` and the `refresh` token there were where
    /// the server names no others.
    pub(crate) fn tokens(
        self,
        rights: &[String],
        refresh: Option<&Secret>,
        now: SystemTime,
    ) -> Option<Tokens> {
        let access = self.access_token.filter(|token| !token.is_empty())?;
        // Another kind is used in another way than the app would.
        if self.token_type.is_some_and(|kind| !kind.eq_ignore_ascii_case("bearer")) {
            return None;
        }
        let good_for = self.expires_in.map(Duration::from_secs);
        let ends = good_for.and_then(|good_for| now.checked_add(good_for));
        let renew_from = good_for
            .and_then(|good_for| now.checked_add(good_for.saturating_sub(AHEAD.min(good_for / 5))));
        // RFC 6749 parts them by spaces, and some servers by commas.
        let given = self.scope.map(|scope| {
            scope.split([' ', ',']).filter(|one| !one.is_empty()).map(str::to_owned).collect()
        });
        Some(Tokens {
            access: Secret::new(access),
            refresh: self
                .refresh_token
                .filter(|token| !token.is_empty())
                .map(Secret::new)
                .or_else(|| refresh.cloned()),
            rights: given.unwrap_or_else(|| rights.to_vec()),
            ends,
            renew_from,
        })
    }
}
