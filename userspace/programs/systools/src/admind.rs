// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! admind(8): the web console's server, Dukovo Admin (ADR 0514).
//!
//! `admind` listens for HTTPS on the port admin.toml(5) names, 9090 unless
//! it says another, with the certificate certd(8) gives it. It signs
//! people in through authd(8) and keeps their sessions, serves the
//! console's own files from `/system/resources/admin`, and answers the
//! pages' calls under `/api/1`. It holds no secret of anyone's: every
//! password, code, passkey and token is checked by authd, which also
//! decides who may unlock a session and what an unlocked session runs.
//!
//! `admind --worker` is what authd starts for each signed-in session, as
//! the person, without the bypass right, with its link to admind as
//! descriptor 0. It does what the person may do with their own rights.
//!
//! `admind --read` is what authd starts, as an administrator, for a read
//! of an MCP client's ([`read`], ADR 0691): it runs one of the console's
//! reads and nothing else.
//!
//! The parts:
//!
//! - [`serve`] listens, checks who may connect, speaks TLS and HTTP, and
//!   ends the sessions whose time is up;
//! - [`routes`] answers each request: the order of its checks, the sign-in
//!   and the session routes, the account's second step and preferences;
//! - [`actions`] is the list of what the API does, each read and change with
//!   its arguments, the command it runs and the forms it shows as, which
//!   admin(8) prints too; [`openapi`] describes the routes and the actions
//!   as one OpenAPI document (ADR 0545);
//! - [`guard`], [`reach`] and [`sessions`] are the security core: whom to
//!   answer, which requests may change anything, and what a session is;
//! - [`limits`] counts what keeps admind usable while anyone on the network
//!   may knock, and [`shared`] holds what the connections share;
//! - [`authd`], [`link`] and [`worker`] are the asking: authd's requests
//!   and the frames between admind and a session's worker;
//! - [`preferences`] is what a person prefers of the console, kept in
//!   their own `~/.config/dukovo-admin/settings.toml`, which their worker
//!   reads and writes (ADR 0516);
//! - [`errors`] is the table of error IDs, `ADM-101` and on, each with its
//!   status; [`files`], [`tls`] and [`webauthn`] read the console's files,
//!   the certificate and a browser's passkey JSON;
//! - [`store`] is the one SQLite file that keeps what a restart must not
//!   lose (ADR 0516): [`journal`] with [`audit`] and [`diff`] makes "What
//!   changed" from the console's own changes and the files changed by
//!   hand, and [`tasks`] runs the long actions, their progress and their
//!   logs;
//! - [`mcp`] is the console's MCP server, for the clients an
//!   administrator lets in (ADR 0690).
//!
//! When something is wrong, `log admind` has a line for each start, sign-in,
//! sign-out and refusal, with the browser's address and never a password,
//! code, cookie, token, ticket or challenge. A page that says
//! `ADM-NNN` has the error's ID in [`errors`]; the line says what authd or
//! the worker answered.
//!
//! SIGHUP (`service admind reload`) reads admin.toml and the certificate
//! again, for the connections that come after. SIGTERM ends the sessions
//! and stops; a task that runs then is hung up with admind, and ends as
//! stopped, "the console restarted", when admind starts again. The tests of what the console must refuse are in
//! `lab/tests/web-console`.
//!
//! Only the lab's build, made with the `lab` feature of systools, has
//! `POST /api/1/test/elevate`, which runs a command in an unlocked session
//! so that the lab can see what an elevated session does, and `lab.long`,
//! a long action for the tests of tasks. The build that ships has neither.

pub(crate) mod actions;
mod audit;
mod authd;
pub(crate) mod caller;
mod diff;
pub(crate) mod errors;
mod files;
pub(crate) mod follow;
// The console the tests of the routes use, which the console of a fuzz
// target (`crate::fuzz`) is made from too. Outside the tests, that is all
// it is for, and most of the rest goes unused.
#[cfg(any(test, feature = "fuzz"))]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) mod fixture;
mod guard;
pub(crate) mod journal;
mod limits;
mod link;
pub(crate) mod mcp;
mod once;
mod openapi;
pub(crate) mod preferences;
mod reach;
mod read;
pub(crate) mod reader;
pub(crate) mod routes;
mod run;
pub(crate) mod scopes;
mod serve;
mod sessions;
mod shared;
pub(crate) mod store;
mod tasks;
mod terminal;
mod tls;
mod trials;
pub(crate) mod webauthn;
pub(crate) mod websocket;
mod who;
mod worker;

pub(crate) use serve::ISSUE;

use crate::args::{Arg, Args};
use crate::util::Fail;

/// Whether [`log`] says nothing, which the console of a fuzz target asks
/// for: it answers millions of requests and no one reads its log.
#[cfg(feature = "fuzz")]
pub(crate) static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Says `text` in the log at syslog level `level`.
fn log(level: u8, text: &str) {
    #[cfg(feature = "fuzz")]
    if QUIET.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    eprintln!("<{level}>admind: {text}");
}

/// Says `text` in the audit log: authpriv's level 6, which logd keeps
/// with the security events that only root reads (ADR 0562).
fn audit(text: &str) {
    log(86, text);
}

/// admind(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let help = "Usage: admind [--worker | --read AREAS ACTION ARGUMENTS]";
    let Some(arg) = args.next()? else { return serve::run() };
    match arg {
        Arg::Long(long) if long == "help" => {
            println!("{help}");
            Ok(0)
        }
        Arg::Long(long) if long == "worker" => match args.next()? {
            None => worker::run(),
            Some(other) => Err(args.unknown(&other)),
        },
        Arg::Long(long) if long == "read" => read::main(args),
        other => Err(args.unknown(&other)),
    }
}
