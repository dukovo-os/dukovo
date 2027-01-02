// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What admind answers (ADRs 0514 and 0515): the order in which a request
//! is checked, the table of routes, and what each answer carries.
//!
//! A request meets these checks, and the first that fails answers it:
//!
//! 1. its method is `GET`, `HEAD` or `POST` and its address is at most 2
//!    KiB, before anything looks at what it asks for;
//! 2. its `Host` names this machine, or it is not answered (421: no other
//!    name's DNS may point a browser here);
//! 3. it brings an API token or a session cookie, not both, and a token
//!    only as one `Authorization: Bearer` header ([`caller`]);
//! 4. its address is a route's, an action's ([`actions`]), or a file's,
//!    or there is none;
//! 5. a token is only for the actions, the action list and the showing of
//!    an action, and authd must take it (401 for a token it does not);
//! 6. the route's access: a route for the signed in wants a session (401
//!    with the cookie cleared, once it has ended), and one that is not for a
//!    session that may only add a second step wants one that may do more;
//! 7. a request that changes anything passes the checks of [`guard`]:
//!    the session's three for the signed in, `Origin` and `Sec-Fetch-Site`
//!    for the sign-in routes, which also take their share of the ten an
//!    address may make in a minute; a token's request needs none, since a
//!    browser sends no token by itself;
//! 8. its body, which only a request that passed the checks above is
//!    allowed to send, is JSON and at most 64 KiB before sign-in and 1 MiB
//!    after;
//! 9. for an action, its arguments are checked, then whether the caller may
//!    ask for it ([`actions::authorize`]), before its command runs; for the
//!    showing of one, which runs nothing, the same arguments are checked,
//!    and a token needs the scope that reads the action's area.
//!
//! Every answer carries [`guard::headers`] and no `Server` header; an answer
//! of the API is `no-store`, a file `no-cache` with its `ETag`, and a
//! file the browser holds already is 304. [`sign_in`] holds the
//! routes that sign a browser in, [`session`] those of a signed-in session,
//! [`events`] a tab's stream, and [`account`] the person's own second steps,
//! tokens and preferences, which their worker asks authd or their files
//! for. [`openapi`](super::openapi) describes the table and the actions as
//! one OpenAPI document, which `GET /api/1/openapi.json` answers to
//! anyone.
//!
//! When a page gets an error it does not expect, the answer's `id` is in
//! [`errors`](super::errors), and `log admind` has the refusal with the
//! browser's address.

mod account;
pub(super) mod act;
mod changes;
mod clients;
mod events;
mod follow;
#[cfg(feature = "lab")]
mod lab;
mod mcp;
mod permission;
mod picture;
mod reports;
mod session;
mod sign_in;
mod signed_in;
mod tasks;
mod terminals;

use std::cell::RefCell;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::ops::Deref;
use std::rc::Rc;
use std::time::{Duration, Instant};

use accounts::console::Console;
use accounts::request::Answer;
use bytes::Bytes;
use http::header::{self, HeaderMap, HeaderName, HeaderValue};
use http::request::Parts;
use http::uri::Authority;
use http::{Method, Request, Response, StatusCode, Version};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Empty, Full, Limited};
use hyper::upgrade::OnUpgrade;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::actions::{self, Found, Params, Registered};
use super::authd;
use super::caller::{self, Bearer, TokenCall};
use super::errors::{self, Attempt, Failure, Kind};
use super::files::File;
use super::guard::{self, SESSION_COOKIE};
use super::limits::Held;
use super::link::Link;
use super::log;
use super::mcp::client::{self, Client, Door};
use super::openapi;
use super::reach;
use super::shared::{Shared, unix_now};

/// The longest address a request may ask for, with its query.
const ADDRESS_MAX: usize = 2048;

/// The most a body may hold before sign-in and after.
const BODY_MAX_ANONYMOUS: usize = 64 << 10;
const BODY_MAX_SIGNED_IN: usize = 1 << 20;

/// How long a body has to arrive.
const BODY_TIME: Duration = Duration::from_secs(10);

/// The most of a body that no answer reads which is read anyway, and let
/// go, so that a client still sending it can read the answer
/// (`read_the_rest`).
const UNREAD_MAX: usize = 16 << 20;

/// What an answer's body is: a few bytes, or a tab's stream of events.
pub type Body = UnsyncBoxBody<Bytes, Infallible>;

/// What a handler gives: an answer, or why there is none.
type Outcome = Result<Reply, Failure>;

/// A string from a browser that may go to authd or a worker: no NUL, which
/// would split a field of the request, and at most 4096 bytes.
#[derive(Default, Deserialize)]
#[serde(try_from = "String")]
struct Text(String);

impl TryFrom<String> for Text {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Text, &'static str> {
        if text.len() > 4096 {
            Err("a value is longer than 4096 bytes")
        } else if text.contains('\0') {
            Err("a value holds a NUL")
        } else {
            Ok(Text(text))
        }
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

/// What an answer says.
enum Content {
    Json(Value),
    /// JSON that is written already.
    Written(Bytes),
    File(File),
    /// An account's picture, with its content type.
    Picture(&'static str, Bytes),
    Events(events::Events),
    /// A follow of the log's events (ADR 0518).
    Follow(super::follow::Followed),
    /// The Terminal's socket, with its `Sec-WebSocket-Accept`: the
    /// connection is handed over once the answer, 101, is sent.
    Socket(String),
    /// A one-time link's text, as a file to keep.
    Once(crate::admind::once::OnceBody),
    /// The headers of a one-time link's text, of this length, for a `HEAD`.
    OnceHead(usize),
    /// Plain words for a phone: a one-time link that is not there.
    Plain(&'static str),
    /// No body: a notification an MCP client sent was taken.
    Nothing,
}

/// An answer, before its headers.
struct Reply {
    status: StatusCode,
    content: Content,
    cookies: Vec<String>,
    retry_after: Option<u64>,
}

impl Reply {
    /// A 200 with `value`.
    fn json(value: Value) -> Reply {
        Reply {
            status: StatusCode::OK,
            content: Content::Json(value),
            cookies: Vec::new(),
            retry_after: None,
        }
    }

    /// A 200 with `text`, JSON that is written already.
    fn written(text: Bytes) -> Reply {
        Reply {
            status: StatusCode::OK,
            content: Content::Written(text),
            cookies: Vec::new(),
            retry_after: None,
        }
    }

    /// A 200 with the picture `bytes` of content type `kind`.
    fn picture(kind: &'static str, bytes: Bytes) -> Reply {
        Reply {
            status: StatusCode::OK,
            content: Content::Picture(kind, bytes),
            cookies: Vec::new(),
            retry_after: None,
        }
    }

    /// The answer to a request that failed.
    fn failure(failure: &Failure) -> Reply {
        let status = StatusCode::from_u16(failure.kind.status())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        Reply {
            status,
            content: Content::Json(failure.body()),
            cookies: Vec::new(),
            retry_after: failure.retry_after,
        }
    }

    /// The 101 that hands the connection to the Terminal's socket, whose
    /// accept key is `accept`.
    fn socket(accept: String) -> Reply {
        Reply {
            status: StatusCode::SWITCHING_PROTOCOLS,
            content: Content::Socket(accept),
            cookies: Vec::new(),
            retry_after: None,
        }
    }

    /// The same, setting the cookie `cookie`.
    fn with_cookie(mut self, cookie: String) -> Reply {
        self.cookies.push(cookie);
        self
    }
}

/// How a request is used: what it takes from the table of routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verb {
    Get,
    Post,
    Head,
}

impl Verb {
    /// The verb of `method`, if admind answers it.
    fn of(method: &Method) -> Option<Verb> {
        match *method {
            Method::GET => Some(Verb::Get),
            Method::POST => Some(Verb::Post),
            Method::HEAD => Some(Verb::Head),
            _ => None,
        }
    }
}

/// Whom a route is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// Anyone, with no session: the files, and what the page asks first.
    Anyone,
    /// Anyone who is signing in: with the checks of a request that
    /// changes something, and at most ten a minute from an address.
    SignIn,
    /// A signed-in session, even one that may only add a second step.
    Limited,
    /// A signed-in session that may do all that is a person's.
    Full,
    /// What [`Access::Full`] allows, or an API token: the actions, their
    /// list and the showing of one.
    Api,
    /// An MCP client, by its token and by nothing else (ADR 0690).
    Client,
}

/// The routes of the API, and the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    File,
    Health,
    Fingerprint,
    OpenApi,
    SignIn,
    SignInCode,
    SignInNewPassword,
    SignInPasskeyOptions,
    SignInPasskey,
    Session,
    SignOut,
    Unlock,
    UnlockPasskeyOptions,
    UnlockExtend,
    Lock,
    PermissionQuestion,
    PermissionAnswer,
    PermissionPasskeyOptions,
    Events,
    Follow,
    ContainersFollow,
    Fresh,
    Steps,
    AppBegin,
    AppConfirm,
    AppRemove,
    PasskeyBegin,
    PasskeyAdd,
    PasskeyRemove,
    PasskeyRename,
    Codes,
    TrustedForget,
    TokenAdd,
    TokenRemove,
    Preferences,
    PreferencesChange,
    Actions,
    Show,
    Check,
    Changes,
    Change,
    Keep,
    PutBack,
    Tasks,
    Task,
    StopTask,
    Terminals,
    TerminalAdd,
    TerminalPanes,
    TerminalLayout,
    TerminalRename,
    TerminalEnd,
    PaneEnd,
    TerminalSocket,
    SignedIn,
    SignedInEnd,
    Picture,
    PictureSet,
    PictureRemove,
    Phone,
    Once,
    OnceHead,
    Mcp,
    Clients,
    ClientAdd,
    ClientRemove,
    ClientAreas,
    ClientRequests,
    ClientApprove,
    ClientRefuse,
    ClientHistory,
    #[cfg(feature = "lab")]
    TestElevate,
}

/// A route in the table.
#[derive(Debug)]
pub(super) struct Entry {
    pub(super) verb: Verb,
    pub(super) path: &'static str,
    pub(super) route: Route,
    pub(super) access: Access,
}

const fn entry(verb: Verb, path: &'static str, route: Route, access: Access) -> Entry {
    Entry { verb, path, route, access }
}

/// What a file is answered with, whoever asks.
const FILE: Entry = entry(Verb::Get, "", Route::File, Access::Anyone);

/// The address of a one-time link: with [`MCP`], the routes outside
/// `/api/`.
const ONCE: &str = "/once/{token}/report.txt";

/// The address of the MCP server (ADR 0690), where the clients' settings
/// expect one.
const MCP: &str = "/mcp";

/// Every route of the API; a `{name}` in an address is one part of it that
/// the handler reads as an argument. The second-step routes, `session`,
/// `sign-out` and `events` are those a session that may only add a second
/// step uses.
pub(super) const TABLE: &[Entry] = &[
    entry(Verb::Get, "/api/1/health", Route::Health, Access::Anyone),
    entry(Verb::Get, "/api/1/fingerprint", Route::Fingerprint, Access::Anyone),
    entry(Verb::Get, "/api/1/openapi.json", Route::OpenApi, Access::Anyone),
    entry(Verb::Post, "/api/1/sign-in", Route::SignIn, Access::SignIn),
    entry(Verb::Post, "/api/1/sign-in/code", Route::SignInCode, Access::SignIn),
    entry(Verb::Post, "/api/1/sign-in/new-password", Route::SignInNewPassword, Access::SignIn),
    entry(
        Verb::Post,
        "/api/1/sign-in/passkey/options",
        Route::SignInPasskeyOptions,
        Access::SignIn,
    ),
    entry(Verb::Post, "/api/1/sign-in/passkey", Route::SignInPasskey, Access::SignIn),
    entry(Verb::Get, "/api/1/session", Route::Session, Access::Limited),
    entry(Verb::Post, "/api/1/sign-out", Route::SignOut, Access::Limited),
    entry(Verb::Get, "/api/1/events", Route::Events, Access::Limited),
    entry(Verb::Post, "/api/1/unlock", Route::Unlock, Access::Full),
    entry(Verb::Post, "/api/1/unlock/passkey/options", Route::UnlockPasskeyOptions, Access::Full),
    entry(Verb::Post, "/api/1/unlock/extend", Route::UnlockExtend, Access::Full),
    entry(Verb::Post, "/api/1/lock", Route::Lock, Access::Full),
    // An app's permission, which a person allows with a proof of their own
    // and no token or AI client can (ADR 1430).
    entry(Verb::Post, "/api/1/permissions/question", Route::PermissionQuestion, Access::Full),
    entry(Verb::Post, "/api/1/permissions/answer", Route::PermissionAnswer, Access::Full),
    entry(
        Verb::Post,
        "/api/1/permissions/passkey/options",
        Route::PermissionPasskeyOptions,
        Access::Full,
    ),
    entry(Verb::Get, "/api/1/account/second-step", Route::Steps, Access::Limited),
    entry(Verb::Post, "/api/1/account/second-step/app/begin", Route::AppBegin, Access::Limited),
    entry(Verb::Post, "/api/1/account/second-step/app/confirm", Route::AppConfirm, Access::Limited),
    entry(Verb::Post, "/api/1/account/second-step/app/remove", Route::AppRemove, Access::Limited),
    entry(
        Verb::Post,
        "/api/1/account/second-step/passkey/begin",
        Route::PasskeyBegin,
        Access::Limited,
    ),
    entry(Verb::Post, "/api/1/account/second-step/passkey/add", Route::PasskeyAdd, Access::Limited),
    entry(
        Verb::Post,
        "/api/1/account/second-step/passkey/remove",
        Route::PasskeyRemove,
        Access::Limited,
    ),
    entry(
        Verb::Post,
        "/api/1/account/second-step/passkey/rename",
        Route::PasskeyRename,
        Access::Limited,
    ),
    entry(Verb::Post, "/api/1/account/second-step/codes", Route::Codes, Access::Limited),
    entry(
        Verb::Post,
        "/api/1/account/second-step/trusted/forget",
        Route::TrustedForget,
        Access::Limited,
    ),
    entry(Verb::Post, "/api/1/account/tokens/add", Route::TokenAdd, Access::Full),
    entry(Verb::Post, "/api/1/account/tokens/remove", Route::TokenRemove, Access::Full),
    // A person's own AI clients, and what the page for them asks
    // (ADR 0690).
    entry(Verb::Get, "/api/1/account/clients", Route::Clients, Access::Full),
    entry(Verb::Post, "/api/1/account/clients/add", Route::ClientAdd, Access::Full),
    entry(Verb::Post, "/api/1/account/clients/remove", Route::ClientRemove, Access::Full),
    entry(Verb::Get, "/api/1/clients/areas", Route::ClientAreas, Access::Full),
    entry(Verb::Get, "/api/1/clients/requests", Route::ClientRequests, Access::Full),
    entry(Verb::Post, "/api/1/clients/requests/{id}/approve", Route::ClientApprove, Access::Full),
    entry(Verb::Post, "/api/1/clients/requests/{id}/refuse", Route::ClientRefuse, Access::Full),
    entry(Verb::Get, "/api/1/clients/history", Route::ClientHistory, Access::Full),
    entry(Verb::Get, "/api/1/account/preferences", Route::Preferences, Access::Full),
    entry(Verb::Post, "/api/1/account/preferences", Route::PreferencesChange, Access::Full),
    entry(Verb::Get, "/api/1/actions", Route::Actions, Access::Api),
    entry(Verb::Post, "/api/1/show", Route::Show, Access::Api),
    entry(Verb::Post, "/api/1/check", Route::Check, Access::Api),
    entry(Verb::Get, "/api/1/changes", Route::Changes, Access::Full),
    entry(Verb::Get, "/api/1/changes/{id}", Route::Change, Access::Full),
    entry(Verb::Post, "/api/1/changes/{id}/keep", Route::Keep, Access::Full),
    entry(Verb::Post, "/api/1/changes/{id}/put-back", Route::PutBack, Access::Full),
    entry(Verb::Get, "/api/1/tasks", Route::Tasks, Access::Api),
    entry(Verb::Get, "/api/1/tasks/{id}", Route::Task, Access::Api),
    entry(Verb::Post, "/api/1/tasks/{id}/stop", Route::StopTask, Access::Api),
    entry(Verb::Get, "/api/1/terminals", Route::Terminals, Access::Full),
    entry(Verb::Post, "/api/1/terminals", Route::TerminalAdd, Access::Full),
    entry(Verb::Post, "/api/1/terminals/{id}/panes", Route::TerminalPanes, Access::Full),
    entry(Verb::Post, "/api/1/terminals/{id}/layout", Route::TerminalLayout, Access::Full),
    entry(Verb::Post, "/api/1/terminals/{id}/rename", Route::TerminalRename, Access::Full),
    entry(Verb::Post, "/api/1/terminals/{id}/end", Route::TerminalEnd, Access::Full),
    entry(Verb::Post, "/api/1/terminals/panes/{pane}/end", Route::PaneEnd, Access::Full),
    entry(Verb::Get, "/api/1/terminal", Route::TerminalSocket, Access::Full),
    entry(Verb::Get, "/api/1/accounts/{name}/sessions", Route::SignedIn, Access::Full),
    entry(Verb::Post, "/api/1/accounts/{name}/sessions/{id}/end", Route::SignedInEnd, Access::Full),
    entry(Verb::Get, "/api/1/accounts/{name}/picture", Route::Picture, Access::Full),
    entry(Verb::Post, "/api/1/accounts/{name}/picture", Route::PictureSet, Access::Full),
    entry(Verb::Post, "/api/1/accounts/{name}/picture/remove", Route::PictureRemove, Access::Full),
    entry(Verb::Get, "/api/1/logs/follow", Route::Follow, Access::Full),
    entry(Verb::Get, "/api/1/containers/follow", Route::ContainersFollow, Access::Full),
    entry(Verb::Get, "/api/1/console/fresh/{trial}", Route::Fresh, Access::Full),
    entry(Verb::Post, "/api/1/reports/drafts/{draft}/phone", Route::Phone, Access::Full),
    // A report's text, once, for a phone with no session (ADR 0568).
    entry(Verb::Get, ONCE, Route::Once, Access::Anyone),
    entry(Verb::Head, ONCE, Route::OnceHead, Access::Anyone),
    entry(Verb::Post, MCP, Route::Mcp, Access::Client),
    #[cfg(feature = "lab")]
    entry(Verb::Post, "/api/1/test/elevate", Route::TestElevate, Access::Full),
];

/// What a request asks for: a route of the table, or an action with the
/// arguments its address gives.
enum Target {
    /// A route of the table, with the arguments its address gives.
    Route(&'static Entry, Params),
    Action(&'static dyn Registered, Params),
}

impl Target {
    fn access(&self) -> Access {
        match self {
            Target::Route(entry, _) => entry.access,
            Target::Action(..) => Access::Api,
        }
    }
}

/// What a request with `verb` for `path` asks for: a route of the table,
/// or else an action's address. An action is a `GET` or a `POST`, never a
/// `HEAD`, which would run a read for nothing.
fn target(
    actions: &'static [&'static dyn Registered],
    verb: Verb,
    path: &str,
) -> Result<Target, Failure> {
    let method = || no_method_of(verb);
    match lookup(verb, path) {
        Lookup::Found(entry, params) => return Ok(Target::Route(entry, params)),
        Lookup::WrongVerb => return Err(method()),
        Lookup::Missing => {}
    }
    match actions::find(actions, verb == Verb::Post, path) {
        Found::Action(_, _) if verb == Verb::Head => Err(method()),
        Found::Action(action, params) => Ok(Target::Action(action, params)),
        Found::WrongMethod => Err(method()),
        Found::None => Err(Failure::new(Kind::NoRoute, "the console has no such route")),
    }
}

/// The failure for a verb that the address does not take.
fn no_method_of(verb: Verb) -> Failure {
    let name = match verb {
        Verb::Get => "GET",
        Verb::Post => "POST",
        Verb::Head => "HEAD",
    };
    Failure::new(Kind::NoMethod, format!("{name} is not used here"))
}

/// What the table makes of a request.
#[derive(Debug)]
enum Lookup {
    Found(&'static Entry, Params),
    /// The address is a route's, which takes another verb.
    WrongVerb,
    /// No route has the address.
    Missing,
}

/// The route for `verb` and `path`: an address of the API must be in the
/// table, once for each verb it takes, whose `{name}` parts each take one
/// part of it; any other is a file's, which `GET` and `HEAD` ask for.
fn lookup(verb: Verb, path: &str) -> Lookup {
    let routed =
        path == "/api" || path.starts_with("/api/") || path.starts_with("/once/") || path == MCP;
    if !routed {
        return if verb == Verb::Post {
            Lookup::WrongVerb
        } else {
            Lookup::Found(&FILE, Params::new())
        };
    }
    let here =
        || TABLE.iter().filter_map(|entry| Some((entry, actions::matches(entry.path, path)?)));
    match here().find(|(entry, _)| entry.verb == verb) {
        Some((entry, params)) => Lookup::Found(entry, params),
        None if here().next().is_some() => Lookup::WrongVerb,
        None => Lookup::Missing,
    }
}

/// Whether `content_type` is JSON, as `application/json` with parameters
/// or without.
fn is_json(content_type: Option<&str>) -> bool {
    content_type
        .and_then(|text| text.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
}

/// The most a body may hold, for a request that is signed in or not.
fn body_limit(signed_in: bool) -> usize {
    if signed_in { BODY_MAX_SIGNED_IN } else { BODY_MAX_ANONYMOUS }
}

/// `text` as the log may show it: control characters as `?`, and at most
/// 64 characters, since a browser chooses it.
fn shown(text: &str) -> String {
    text.chars().take(64).map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// A session, as a request sees it.
struct Live {
    cookie: String,
    authd: String,
    name: String,
    needs_step: bool,
    csrf: [u8; 32],
    link: Link,
}

/// What a request knows of the connection it came by.
pub struct Connection {
    /// When admind accepted it.
    pub accepted: Instant,
    /// The address and port it came to, when known.
    pub to: Option<SocketAddr>,
    /// Its place, which the Terminal's socket takes over: none on HTTP/2,
    /// whose streams are not handed over, and in the tests.
    pub held: Option<Held>,
    /// Told when an answer asks that the connection end once it is sent.
    pub ending: tokio::sync::Notify,
}

impl Connection {
    /// A connection accepted now, that came to `to` and holds `held`.
    pub fn new(to: Option<SocketAddr>, held: Option<Held>) -> Connection {
        Connection { accepted: Instant::now(), to, held, ending: tokio::sync::Notify::new() }
    }

    /// Asks that the connection end once the answers under way are sent:
    /// the browser's next request opens a new one. It lets the
    /// connection's task take that up before the answer is made, so that
    /// on HTTP/2 the GOAWAY comes before the answer: a client that reads
    /// the answer knows the connection is ending, and does not send its
    /// next request on it while the GOAWAY is still on its way.
    async fn end_after(&self) {
        self.ending.notify_one();
        tokio::task::yield_now().await;
    }
}

/// What a handler knows of its request.
struct Context<'a> {
    shared: &'a Rc<Shared>,
    /// The browser's address, an IPv4 address as itself.
    peer: IpAddr,
    /// The address the request asks for, without its query.
    path: String,
    /// What a `{name}` in the route's address stands for.
    params: Params,
    /// The query of the address: what follows its `?`.
    query: String,
    /// The name or address the browser asked for, in lower case: the
    /// relying party of a passkey.
    host: String,
    /// The origin the browser is at.
    origin: String,
    body: Bytes,
    /// The trust cookie, if the browser sent one.
    trust: Option<String>,
    user_agent: String,
    /// The request's headers.
    headers: &'a HeaderMap,
    /// What hands the connection over, for the Terminal's socket.
    upgrade: RefCell<Option<OnUpgrade>>,
    /// The connection it came by.
    connection: Rc<Connection>,
    /// What the browser's `If-None-Match` lines say, as one list, if it
    /// sent any: the tags of the file it holds.
    if_none_match: Option<String>,
}

impl Context<'_> {
    /// The value of `name` in the address's query, if it is given and not
    /// empty. A value is not decoded: the routes that take one want
    /// numbers.
    fn query(&self, name: &str) -> Option<&str> {
        self.query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
            .filter(|value| !value.is_empty())
    }

    /// The number the address gives as `{id}`, for a change or a task.
    ///
    /// # Errors
    ///
    /// ADM-127 for what is not a number the console could have given.
    fn id(&self) -> Result<i64, Failure> {
        self.params
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| id.parse::<i64>().ok())
            .filter(|id| *id > 0)
            .ok_or_else(|| Failure::new(Kind::NotKept, "that is not a number the console gave"))
    }

    /// The body as the JSON `T`, or `T`'s default for a request with no
    /// body.
    fn optional_json<T: DeserializeOwned + Default>(&self) -> Result<T, Failure> {
        if self.body.is_empty() { Ok(T::default()) } else { self.json() }
    }

    /// The body as the JSON `T`.
    fn json<T: DeserializeOwned>(&self) -> Result<T, Failure> {
        serde_json::from_slice(&self.body).map_err(|err| {
            // The error's own words would repeat what the browser sent: a
            // password in a field of the wrong type.
            let what = match err.classify() {
                serde_json::error::Category::Syntax | serde_json::error::Category::Eof => {
                    "the body is not JSON"
                }
                _ => "the body is JSON, but not what this route takes",
            };
            Failure::new(Kind::BadRequest, what)
        })
    }
}

/// Asks authd `console` for a request, and gives the text of its answer,
/// or why it refused, as `attempt` was. `what` is how the log says what was
/// asked.
async fn ask(
    cx: &Context<'_>,
    console: Console,
    attempt: Attempt,
    what: &str,
) -> Result<String, Failure> {
    let asked = authd::ask(&cx.shared.authd, console, &[]).await;
    match asked.map_err(|why| Failure::new(Kind::AuthdSilent, why))?.0 {
        Answer::Done(text) => Ok(text),
        Answer::Refused(why) => Err(refused(cx, what, errors::refusal(attempt, &why))),
    }
}

/// The log's line for a refusal of `what`, which gives its failure back.
fn refused(cx: &Context<'_>, what: &str, failure: Failure) -> Failure {
    log(6, &format!("refused {what} from {}: {}", cx.peer, failure.kind.id()));
    failure
}

/// The failure for a session that is no more.
fn ended() -> Failure {
    Failure::new(Kind::SessionEnded, "this browser has no session, or it has ended")
}

/// The failure for the session of `cookie`, which is no more, saying why
/// when admind remembers: a tab that was not listening when it ended, as
/// one whose event stream was reconnecting, still says that you signed
/// out. The words follow the page's for the event stream's `session`.
fn ended_for(shared: &Shared, cookie: Option<&str>) -> Failure {
    let why = cookie.and_then(|cookie| shared.endings.borrow().reason_of_cookie(cookie));
    let detail = match why {
        Some("signed-out") => "you signed out",
        Some("expired") => "the session reached its time limit",
        Some("idle") => "no console tab was open for a while",
        Some("restarted") => "the console restarted",
        Some("worker") => "the process that works for your session stopped",
        Some("by-administrator") => "an administrator ended this session",
        Some("by-you") => "you ended this session from another browser",
        _ => return ended(),
    };
    Failure::new(Kind::SessionEnded, detail)
}

/// The session of `cookie`, as a request sees it; its last use is now.
fn live(shared: &Shared, cookie: &str) -> Option<Live> {
    shared.with_session(cookie, |session| {
        session.seen = Instant::now();
        Live {
            cookie: cookie.to_string(),
            authd: session.authd.clone(),
            name: session.name.clone(),
            needs_step: session.needs_step,
            csrf: session.csrf,
            link: session.worker.clone(),
        }
    })
}

/// Whether the session of `cookie` is unlocked now.
fn unlocked(shared: &Shared, cookie: &str) -> bool {
    let until = shared.with_session(cookie, |session| session.unlocked_until);
    until.flatten().is_some_and(|until| until > unix_now())
}

/// The value of the only header `name`, if there is exactly one and it
/// reads as text.
fn single<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()
}

/// Answers `request` from `peer`, on no connection of the server's: the
/// tests and the fuzz targets.
#[cfg(any(test, feature = "fuzz"))]
pub async fn handle<B>(
    shared: Rc<Shared>,
    peer: IpAddr,
    request: Request<B>,
) -> Result<Response<Body>, Infallible>
where
    B: http_body::Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    handle_on(shared, peer, Rc::new(Connection::new(None, None)), request).await
}

/// Answers `request` from `peer`, which came by `connection`.
pub async fn handle_on<B>(
    shared: Rc<Shared>,
    peer: IpAddr,
    connection: Rc<Connection>,
    request: Request<B>,
) -> Result<Response<Body>, Infallible>
where
    B: http_body::Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let (mut head, body) = request.into_parts();
    let upgrade = head.extensions.remove::<OnUpgrade>();
    let mut ends = false;
    let mut body = Some(body);
    let reply = match answer(&shared, peer, &head, &mut body, (upgrade, connection)).await {
        Ok(reply) => reply,
        Err(failure) => {
            ends = failure.kind == Kind::OldConnection;
            let said = [Kind::ForeignRequest, Kind::WrongHost, Kind::Wait, Kind::TokenRefused];
            if said.contains(&failure.kind) {
                shared.refused_request(peer, failure.kind.id(), &failure.detail);
            }
            let reply = Reply::failure(&failure);
            // A browser told its session has ended forgets its cookie, if
            // it sent one. One that sent none may still hold one that is
            // live: its SameSite kept it from a request another site's
            // page made, and the answer must not sign it out.
            let sent = brings_cookie(&head.headers, SESSION_COOKIE);
            if failure.kind == Kind::SessionEnded && sent {
                reply.with_cookie(guard::clear_cookie(SESSION_COOKIE))
            } else {
                reply
            }
        }
    };
    let mut response = render(&shared, reply);
    // A body the answer did not read is read to its end first, on HTTP/1.1,
    // where the client may still be sending it; HTTP/2 ends the stream.
    if let Some(unread) = body
        && head.version < Version::HTTP_2
        && !read_the_rest(&head.headers, unread).await
    {
        ends = true;
    }
    // An answer that ends its connection (`fresh`'s ADM-133) says so on
    // HTTP/1.1, and hyper closes the connection once it is sent; HTTP/2 has
    // no such header, and the GOAWAY that follows says it there.
    if ends && head.version < Version::HTTP_2 {
        response.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
    }
    Ok(response)
}

/// What a request is answered with, or why it is not; `handover` is what
/// the Terminal's socket takes the connection with, and the connection.
/// The body is taken from `body` only by the answers that read it.
async fn answer<B>(
    shared: &Rc<Shared>,
    peer: IpAddr,
    head: &Parts,
    body: &mut Option<B>,
    handover: (Option<OnUpgrade>, Rc<Connection>),
) -> Outcome
where
    B: http_body::Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let verb = verb_of(head)?;
    let (host, origin) = host_of(shared, head)?;
    let cookie = cookie_of(&head.headers, SESSION_COOKIE);
    let bearer = caller::bearer(&head.headers)?;
    if bearer.is_some() && cookie.is_some() {
        let why = "a request brings a token or a session, not both";
        return Err(Failure::new(Kind::BadRequest, why));
    }
    let target = target(shared.actions.get(), verb, head.uri.path())?;
    let access = target.access();
    // Each kind of token is taken at its own addresses, and says where
    // it belongs when it comes to the other's.
    let (token, client) = match bearer {
        Some(Bearer::Api(_)) if access == Access::Client => {
            let why = "an API token is for the API: an AI client's token, dkc_…, is for /mcp";
            return Err(Failure::new(Kind::ClientRefused, why));
        }
        Some(Bearer::Api(_)) if access != Access::Api => {
            let why = "an API token is for the actions and their list, not for this route";
            return Err(Failure::new(Kind::OutOfScope, why));
        }
        Some(Bearer::Api(token)) => (Some(caller::check(shared, peer, token).await?), None),
        Some(Bearer::Client(_)) if access != Access::Client => {
            let why = "an AI client's token is for /mcp, and for nothing else";
            return Err(Failure::new(Kind::ClientMayNot, why));
        }
        Some(Bearer::Client(token)) => {
            (None, Some(client::check(shared, Door::Https(peer), token).await?))
        }
        None if access == Access::Client => return Err(mcp::no_token()),
        None => (None, None),
    };
    let live = cookie.and_then(|cookie| live(shared, cookie));
    check(shared, peer, head, access, live.as_ref(), token.is_some(), &origin).map_err(
        |failure| {
            if matches!(failure.kind, Kind::SessionEnded) {
                ended_for(shared, cookie)
            } else {
                failure
            }
        },
    )?;
    let signed_in = matches!(access, Access::Limited | Access::Full | Access::Api);
    let body = if verb == Verb::Post {
        read_body(&head.headers, body, signed_in).await?
    } else {
        Bytes::new()
    };
    let params = match &target {
        Target::Route(_, params) => params.clone(),
        Target::Action(..) => Params::new(),
    };
    let cx = Context {
        shared,
        peer,
        path: head.uri.path().to_string(),
        params,
        query: head.uri.query().unwrap_or_default().to_string(),
        host,
        origin,
        body,
        trust: cookie_of(&head.headers, guard::TRUST_COOKIE).map(str::to_string),
        user_agent: single(&head.headers, &header::USER_AGENT).unwrap_or_default().to_string(),
        if_none_match: tags_held(&head.headers),
        headers: &head.headers,
        upgrade: RefCell::new(handover.0),
        connection: handover.1,
    };
    match target {
        Target::Route(entry, _) => dispatch(&cx, entry.route, live, token, client).await,
        Target::Action(action, params) => act::action(&cx, action, params, live, token).await,
    }
}

/// The failure for a method that the route does not take.
fn no_method(method: &Method) -> Failure {
    Failure::new(Kind::NoMethod, format!("{method} is not used here"))
}

/// The verb of a request whose method admind answers and whose address
/// is not too long.
fn verb_of(head: &Parts) -> Result<Verb, Failure> {
    let verb = Verb::of(&head.method).ok_or_else(|| no_method(&head.method))?;
    let address = head.uri.path_and_query().map_or(head.uri.path(), |parts| parts.as_str());
    if address.len() > ADDRESS_MAX {
        let why = format!("an address is at most {ADDRESS_MAX} bytes");
        return Err(Failure::new(Kind::BadRequest, why));
    }
    Ok(verb)
}

/// The value of the cookie `name`, if the request has it once.
pub(crate) fn cookie_of<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    guard::cookie(
        headers.get_all(header::COOKIE).iter().filter_map(|value| value.to_str().ok()),
        name,
    )
}

/// Whether the request brings the cookie `name` at all, once or more, and
/// whatever it holds.
fn brings_cookie(headers: &HeaderMap, name: &str) -> bool {
    headers.get_all(header::COOKIE).iter().filter_map(|value| value.to_str().ok()).any(|text| {
        text.split(';')
            .any(|pair| pair.trim_start().split_once('=').is_some_and(|(key, _)| key == name))
    })
}

/// The checks of a request for `entry` that come before its body is read,
/// as the module says; `live` is its session, if it has one.
fn check(
    shared: &Shared,
    peer: IpAddr,
    head: &Parts,
    access: Access,
    live: Option<&Live>,
    token: bool,
    origin: &str,
) -> Result<(), Failure> {
    let fetch_site = single(&head.headers, &HeaderName::from_static("sec-fetch-site"));
    let given_origin = single(&head.headers, &header::ORIGIN);
    match (access, live) {
        (Access::Anyone, _) => Ok(()),
        // authd took the token; a browser never sends one by itself, so a
        // request that brings one was made on purpose.
        (Access::Api, None) if token => Ok(()),
        // A client's token says who asks, and a page of another site
        // that has got hold of one is still not let in: a request that
        // names where it comes from must name the console.
        (Access::Client, _) => {
            let named = head.headers.get_all(header::ORIGIN).iter().count();
            if named > 0 && given_origin != Some(origin) {
                let why = "a request to /mcp that names an origin names the console's own";
                return Err(Failure::new(Kind::ForeignRequest, why));
            }
            Ok(())
        }
        (Access::SignIn, _) => {
            if let Some(why) = guard::sign_in_refusal(given_origin, fetch_site, origin) {
                return Err(Failure::new(Kind::ForeignRequest, why));
            }
            let tries = shared.tries.borrow_mut().take(reach::counted(peer), Instant::now());
            tries.map_err(|seconds| {
                Failure::wait("too many sign-in requests from this address", seconds)
            })
        }
        (Access::Limited | Access::Full | Access::Api, None) => Err(ended()),
        (Access::Full | Access::Api, Some(live)) if live.needs_step => Err(Failure::new(
            Kind::SecondStepOnly,
            "this session may add a second step and sign out, and nothing else yet",
        )),
        (Access::Limited | Access::Full | Access::Api, Some(live)) => {
            let token = single(&head.headers, &HeaderName::from_static(guard::CSRF_HEADER));
            let method = head.method.as_str();
            match guard::csrf_refusal(method, given_origin, fetch_site, token, origin, &live.csrf) {
                Some(why) => Err(Failure::new(Kind::ForeignRequest, why)),
                None => Ok(()),
            }
        }
    }
}

/// The description of the API, made at the first request for it and kept:
/// anyone may ask for it, however often.
fn description(cx: &Context<'_>) -> Outcome {
    let kept = &cx.shared.description;
    let text = match kept.get() {
        Some(text) => text.clone(),
        None => {
            let text = openapi::text(cx.shared.actions.get())
                .map_err(|err| Failure::new(Kind::Internal, err.to_string()))?;
            kept.get_or_init(|| text.into_boxed_slice().into()).clone()
        }
    };
    Ok(Reply::written(text))
}

/// Has the handler of `route` answer, for the session `live` if it has one,
/// the API token `token`, or the MCP client `client`.
async fn dispatch(
    cx: &Context<'_>,
    route: Route,
    live: Option<Live>,
    token: Option<TokenCall>,
    client: Option<Client>,
) -> Outcome {
    match (route, live) {
        (Route::File, _) => file(cx),
        (Route::Health, _) => Ok(Reply::json(json!({ "ok": true }))),
        (Route::Fingerprint, _) => Ok(fingerprint(cx)),
        (Route::OpenApi, _) => description(cx),
        (Route::SignIn, _) => sign_in::password(cx).await,
        (Route::SignInCode, _) => sign_in::code(cx).await,
        (Route::SignInNewPassword, _) => sign_in::new_password(cx).await,
        (Route::SignInPasskeyOptions, _) => sign_in::passkey_options(cx).await,
        (Route::SignInPasskey, _) => sign_in::passkey(cx).await,
        (Route::Session, Some(live)) => session::show(cx, &live).await,
        (Route::SignOut, Some(live)) => session::sign_out(cx, &live),
        (Route::Events, Some(live)) => events::open(cx, &live),
        (Route::Unlock, Some(live)) => session::unlock(cx, &live).await,
        (Route::UnlockPasskeyOptions, Some(live)) => session::unlock_options(cx, &live).await,
        (Route::UnlockExtend, Some(live)) => session::extend(cx, &live).await,
        (Route::Lock, Some(live)) => session::lock(cx, &live).await,
        (Route::PermissionQuestion, Some(live)) => permission::question(cx, &live).await,
        (Route::PermissionAnswer, Some(live)) => permission::answer(cx, &live).await,
        (Route::PermissionPasskeyOptions, Some(live)) => permission::options(cx, &live).await,
        (Route::Steps, Some(live)) => account::steps(&live).await,
        (Route::AppBegin, Some(live)) => account::app_begin(cx, &live).await,
        (Route::AppConfirm, Some(live)) => account::app_confirm(cx, &live).await,
        (Route::AppRemove, Some(live)) => account::app_remove(cx, &live).await,
        (Route::PasskeyBegin, Some(live)) => account::passkey_begin(cx, &live).await,
        (Route::PasskeyAdd, Some(live)) => account::passkey_add(cx, &live).await,
        (Route::PasskeyRemove, Some(live)) => account::passkey_remove(cx, &live).await,
        (Route::PasskeyRename, Some(live)) => account::passkey_rename(cx, &live).await,
        (Route::Codes, Some(live)) => account::codes(cx, &live).await,
        (Route::TrustedForget, Some(live)) => account::trusted_forget(&live).await,
        (Route::TokenAdd, Some(live)) => account::token_add(cx, &live).await,
        (Route::TokenRemove, Some(live)) => account::token_remove(cx, &live).await,
        (Route::Preferences, Some(live)) => account::preferences(cx, &live).await,
        (Route::PreferencesChange, Some(live)) => account::preferences_change(cx, &live).await,
        // For a session or a token, which `check` has let through.
        (Route::Actions, _) => actions::listing(cx.shared.actions.get())
            .map(|text| Reply::written(text.into()))
            .map_err(|err| Failure::new(Kind::Internal, err.to_string())),
        (Route::Show, _) => act::show(cx, token.as_ref()),
        (Route::Check, live) => act::check(cx, live, token).await,
        (Route::Changes, Some(live)) => changes::list(cx, &live),
        (Route::Change, Some(live)) => changes::one(cx, &live),
        (Route::Keep, Some(live)) => changes::keep(cx, &live),
        (Route::PutBack, Some(live)) => changes::put_back(cx, &live).await,
        (Route::Tasks, live) => tasks::list(cx, live.as_ref(), token.as_ref()),
        (Route::Task, live) => tasks::one(cx, live.as_ref(), token.as_ref()),
        (Route::StopTask, live) => tasks::stop(cx, live.as_ref(), token.as_ref()),
        (Route::Terminals, Some(live)) => terminals::list(cx, &live),
        (Route::TerminalAdd, Some(live)) => terminals::add(cx, &live).await,
        (Route::TerminalPanes, Some(live)) => terminals::add_pane(cx, &live).await,
        (Route::TerminalLayout, Some(live)) => terminals::layout(cx, &live),
        (Route::TerminalRename, Some(live)) => terminals::rename(cx, &live),
        (Route::TerminalEnd, Some(live)) => terminals::end(cx, &live),
        (Route::PaneEnd, Some(live)) => terminals::end_pane(cx, &live),
        (Route::TerminalSocket, Some(live)) => terminals::open(cx, &live),
        (Route::SignedIn, Some(live)) => signed_in::list(cx, &live),
        (Route::SignedInEnd, Some(live)) => signed_in::end(cx, &live),
        (Route::Picture, Some(live)) => picture::show(cx, &live),
        (Route::PictureSet, Some(live)) => picture::set(cx, &live).await,
        (Route::PictureRemove, Some(live)) => picture::remove(cx, &live).await,
        (Route::Follow, Some(live)) => follow::log(cx, &live).await,
        (Route::ContainersFollow, Some(live)) => follow::containers(cx, &live).await,
        (Route::Fresh, Some(_)) => session::fresh(cx).await,
        (Route::Phone, Some(live)) => reports::phone(cx, &live).await,
        (Route::Once, _) => reports::fetch(cx, false),
        (Route::OnceHead, _) => reports::fetch(cx, true),
        (Route::Mcp, _) => mcp::post(cx, client).await,
        (Route::Clients, Some(live)) => account::clients(cx, &live).await,
        (Route::ClientAdd, Some(live)) => account::client_add(cx, &live).await,
        (Route::ClientRemove, Some(live)) => account::client_remove(cx, &live).await,
        (Route::ClientAreas, Some(live)) => clients::areas(cx, &live),
        (Route::ClientRequests, Some(live)) => clients::requests(cx, &live).await,
        (Route::ClientApprove, Some(live)) => clients::approve(cx, live).await,
        (Route::ClientRefuse, Some(live)) => clients::refuse(cx, &live),
        (Route::ClientHistory, Some(live)) => clients::history(cx, &live),
        #[cfg(feature = "lab")]
        (Route::TestElevate, Some(live)) => lab::elevate(cx, &live).await,
        // A route of the signed in, for a session that has ended, which
        // `check` has refused already.
        (_, None) => Err(ended()),
    }
}

/// The host a request names, with its port: the `Host` header on
/// HTTP/1.1; on HTTP/2 its `:authority`, which hyper puts in the URI, or a
/// `Host` header when it has none. A `Host` header beside an `:authority`
/// must name the same (RFC 9113 8.3.1), and a request with two names is
/// none of this machine's.
fn host_named(head: &Parts) -> Option<&str> {
    let header = single(&head.headers, &header::HOST);
    if head.version != Version::HTTP_2 {
        return header;
    }
    match (head.uri.authority().map(Authority::as_str), header) {
        (Some(authority), Some(header)) if !authority.eq_ignore_ascii_case(header) => None,
        (Some(authority), _) => Some(authority),
        (None, header) => header,
    }
}

/// The host a request asks for and the origin that makes, if the host is
/// this machine's.
fn host_of(shared: &Shared, head: &Parts) -> Result<(String, String), Failure> {
    let wrong = || Failure::new(Kind::WrongHost, "this is not the name of this machine");
    let header = host_named(head).ok_or_else(wrong)?;
    let known = || {
        let identity = shared.identity.borrow();
        guard::host(header, &identity.names, &identity.addresses)
    };
    let found = match known() {
        Some(found) => Some(found),
        None if shared.read_identity_for_miss() => known(),
        None => None,
    };
    let (host, port) = found.ok_or_else(wrong)?;
    let host = host.to_ascii_lowercase();
    let origin = guard::origin(&host, port);
    Ok((host, origin))
}

/// The body of a request that changes something, if it is JSON and not
/// too long, or not there. A body refused before it is read stays in
/// `body`.
async fn read_body<B>(
    headers: &HeaderMap,
    body: &mut Option<B>,
    signed_in: bool,
) -> Result<Bytes, Failure>
where
    B: http_body::Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    if body.as_ref().is_none_or(http_body::Body::is_end_stream) {
        return Ok(Bytes::new());
    }
    let declared =
        single(headers, &header::CONTENT_LENGTH).and_then(|text| text.parse::<usize>().ok());
    // A POST with no body over HTTP/2 is HEADERS, with a length of 0 and no
    // type, and then an empty DATA frame that ends the stream: until that
    // frame is read the body is not at its end. What is left of it stays in
    // `body` for `read_the_rest`.
    if declared == Some(0) {
        return Ok(Bytes::new());
    }
    if !is_json(single(headers, &header::CONTENT_TYPE)) {
        return Err(Failure::new(Kind::NotJson, "a body is JSON, with the type application/json"));
    }
    let limit = body_limit(signed_in);
    let too_big = || Failure::new(Kind::TooBig, format!("a body is at most {limit} bytes here"));
    if declared.is_some_and(|length| length > limit) {
        return Err(too_big());
    }
    let Some(body) = body.take() else {
        return Ok(Bytes::new());
    };
    match tokio::time::timeout(BODY_TIME, Limited::new(body, limit).collect()).await {
        Ok(Ok(collected)) => Ok(collected.to_bytes()),
        Ok(Err(err)) if err.is::<http_body_util::LengthLimitError>() => Err(too_big()),
        Ok(Err(_)) => Err(Failure::new(Kind::BadRequest, "the body did not arrive whole")),
        Err(_) => Err(Failure::new(Kind::BadRequest, "the body did not arrive in time")),
    }
}

/// Reads `body`, which no answer read, to its end, and lets it go, as a
/// web server's lingering close does: a client that sends a body before it
/// reads the answer, as most do, would otherwise wait for a connection that
/// takes no more from it, until it gives up, and never read the answer that
/// refused it. A body longer than [`UNREAD_MAX`], or one that has not
/// arrived after [`BODY_TIME`], is not read, nor is one whose client waits
/// for `100 Continue` before it sends it, which reading would ask for. Says
/// whether the body was read to its end: if not, the connection ends with
/// the answer.
async fn read_the_rest<B>(headers: &HeaderMap, body: B) -> bool
where
    B: http_body::Body<Data = Bytes>,
{
    if body.is_end_stream() {
        return true;
    }
    let waits = headers
        .get_all(header::EXPECT)
        .iter()
        .any(|value| value.as_bytes().eq_ignore_ascii_case(b"100-continue"));
    let declared =
        single(headers, &header::CONTENT_LENGTH).and_then(|text| text.parse::<usize>().ok());
    if waits || declared.is_some_and(|length| length > UNREAD_MAX) {
        return false;
    }
    let mut body = std::pin::pin!(body);
    let mut left = UNREAD_MAX;
    let until = tokio::time::Instant::now() + BODY_TIME;
    loop {
        match tokio::time::timeout_at(until, body.frame()).await {
            Ok(None) => return true,
            Ok(Some(Ok(frame))) => {
                let length = frame.data_ref().map_or(0, Bytes::len);
                if length > left {
                    return false;
                }
                left -= length;
            }
            Ok(Some(Err(_))) | Err(_) => return false,
        }
    }
}

/// The entity tags a request's `If-None-Match` lines list, as one list,
/// or None when it has none that read as text.
fn tags_held(headers: &HeaderMap) -> Option<String> {
    let lines: Vec<&str> = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|line| line.to_str().ok())
        .collect();
    (!lines.is_empty()).then(|| lines.join(", "))
}

/// The console's file for the address asked for, read from the disk, or
/// 304 with no body when the browser holds it already: the file's `ETag`
/// is among the tags it sent. A 304 has the file's headers, which
/// [`render`] gives it. A file that no longer reads as the manifest lists
/// it is not served, and the log says why.
fn file(cx: &Context<'_>) -> Outcome {
    let no_page = || Failure::new(Kind::NoRoute, "the console has no such page");
    let Some(listed) = cx.shared.files.get(&cx.path) else {
        return Err(no_page());
    };
    let held = cx.if_none_match.as_deref().is_some_and(|tags| listed.matches(tags));
    let file = if held {
        listed.held()
    } else {
        cx.shared.files.load(listed).map_err(|why| {
            log(4, &format!("the console's files: {why}"));
            no_page()
        })?
    };
    Ok(Reply {
        status: if held { StatusCode::NOT_MODIFIED } else { StatusCode::OK },
        content: Content::File(file),
        cookies: Vec::new(),
        retry_after: None,
    })
}

/// What a page shows the first time it is opened: the machine's name and
/// its certificate's fingerprint, to compare with the browser's warning.
fn fingerprint(cx: &Context<'_>) -> Reply {
    let host = cx.shared.identity.borrow().host.clone();
    let fingerprint = cx.shared.certificate.borrow().fingerprint.clone();
    Reply::json(json!({ "host": host, "fingerprint": fingerprint }))
}

/// `reply` as the response that goes out, with the headers every answer
/// carries.
fn render(shared: &Shared, reply: Reply) -> Response<Body> {
    if let Content::Socket(accept) = &reply.content {
        return switching(shared, accept);
    }
    let mut etag = None;
    let mut once = None;
    let (kind, caching, body) = match reply.content {
        Content::Json(value) => (
            Some("application/json"),
            "no-store",
            Full::new(Bytes::from(value.to_string())).boxed_unsync(),
        ),
        Content::Written(text) => {
            (Some("application/json"), "no-store", Full::new(text).boxed_unsync())
        }
        Content::File(file) => {
            etag = HeaderValue::from_str(&file.etag).ok();
            // A 304 names the file by its tag and carries none of it, and
            // none of what its bytes are.
            if reply.status == StatusCode::NOT_MODIFIED {
                (None, "no-cache", Full::new(Bytes::new()).boxed_unsync())
            } else {
                (Some(file.content_type), "no-cache", Full::new(file.bytes).boxed_unsync())
            }
        }
        Content::Picture(kind, bytes) => {
            (Some(kind), "private, no-cache", Full::new(bytes).boxed_unsync())
        }
        Content::Events(events) => (Some("text/event-stream"), "no-store", events.boxed_unsync()),
        Content::Follow(body) => (Some("text/event-stream"), "no-store", body.boxed_unsync()),
        Content::Socket(_) | Content::Nothing => (None, "no-store", Empty::new().boxed_unsync()),
        Content::Once(body) => {
            once = Some(None);
            (Some(PLAIN), "no-store", body.boxed_unsync())
        }
        Content::OnceHead(length) => {
            once = Some(Some(length));
            (Some(PLAIN), "no-store", Empty::new().boxed_unsync())
        }
        Content::Plain(words) => {
            (Some(PLAIN), "no-store", Full::new(Bytes::from(words)).boxed_unsync())
        }
    };
    let mut response = Response::new(body);
    *response.status_mut() = reply.status;
    let headers = response.headers_mut();
    for (key, value) in guard::headers(shared.authority()) {
        headers.insert(HeaderName::from_static(key), HeaderValue::from_static(value));
    }
    if let Some(kind) = kind {
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(caching));
    if let Some(etag) = etag {
        headers.insert(header::ETAG, etag);
    }
    for cookie in reply.cookies {
        if let Ok(value) = HeaderValue::from_str(&cookie) {
            headers.append(header::SET_COOKIE, value);
        }
    }
    if let Some(seconds) = reply.retry_after {
        headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    }
    if kind == Some(PLAIN) {
        // A report's text and the words for a phone are not a page: they
        // run nothing and load nothing.
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'"),
        );
    }
    if let Some(head) = once {
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment; filename=\"report.txt\""),
        );
        if let Some(length) = head {
            headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
        }
    }
    response
}

/// The type of a report's text and of plain words.
const PLAIN: &str = "text/plain; charset=utf-8";

/// The 101 that hands a connection to the Terminal's socket: its accept
/// key, its one protocol, and no extension, so no compression.
fn switching(shared: &Shared, accept: &str) -> Response<Body> {
    let mut response = Response::new(Empty::new().boxed_unsync());
    *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let headers = response.headers_mut();
    for (key, value) in guard::headers(shared.authority()) {
        headers.insert(HeaderName::from_static(key), HeaderValue::from_static(value));
    }
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    if let Ok(accept) = HeaderValue::from_str(accept) {
        headers.insert(header::SEC_WEBSOCKET_ACCEPT, accept);
    }
    headers.insert(
        header::SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_static(super::websocket::PROTOCOL),
    );
    response
}

#[cfg(test)]
mod tests;
