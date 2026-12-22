// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages' follows, as server-sent events ([`crate::admind::follow`]).
//!
//! - `GET /api/1/logs/follow` (ADR 0518), the Logs page's, takes `service`,
//!   `kernel`, `priority` and `grep` as `logs.read` does, checked by the
//!   same code, and `all=true` for the whole log.
//! - `GET /api/1/containers/follow` (ADR 1150), the Containers page's,
//!   takes `owner`, whose containers, `name` for one of them, `stats` for
//!   what they use, and `logs` with `lines` old ones for its log.
//!
//! The whole log and the machine's containers need an administrator's
//! unlocked session (ADM-122, ADM-106). As an elevated read, a follow must
//! come from the console's own page (ADM-109). A seventeenth is ADM-134,
//! with a wait of 30 seconds. A refusal is a JSON answer before the stream
//! begins; once it begins, its `ended` event says why it ends.

use accounts::console::What;
use http::StatusCode;
use serde::de::DeserializeOwned;

use super::{Content, Context, Live, Outcome, Reply, unlocked};
use crate::admind::actions::{self, Field, Params, containers, logs, show};
use crate::admind::errors::{Failure, Kind};
use crate::admind::follow::{self, Asked, FOLLOWS_MAX, RETRY_AFTER};
use crate::admind::shared::Shared;
use crate::admind::who::{self, Account};
use crate::log as log_command;

/// The arguments a follow's query gives, of `fields`.
///
/// # Errors
///
/// ADM-108 for a query that does not read.
fn arguments<T: DeserializeOwned>(query: &str, fields: &[Field]) -> Result<T, Failure> {
    let args = actions::query_arguments(Params::new(), query, fields)?;
    serde_json::from_value(args)
        .map_err(|err| Failure::new(Kind::BadRequest, format!("the follow's arguments: {err}")))
}

/// Whether the session `live` may follow what an administrator reads of
/// the pages of `area`.
///
/// # Errors
///
/// ADM-122 when its person is no administrator, ADM-106 when it is locked.
fn may_read_elevated(shared: &Shared, live: &Live, area: &str) -> Result<(), Failure> {
    let who = who::read(&shared.accounts, Account::Name(&live.name))
        .map_err(|why| Failure::new(Kind::Internal, why))?;
    actions::session_may_read_elevated(&live.name, who.admin, unlocked(shared, &live.cookie), area)
}

/// The command `words` as a person types it: with `elevate` for one that
/// runs as an administrator.
fn shown(words: &[String], elevated: bool) -> String {
    let line: Vec<String> = words.iter().map(|word| show::shell_word(word)).collect();
    let line = line.join(" ");
    if elevated { format!("elevate {line}") } else { line }
}

/// The refusal for a follow more than there may be.
fn too_many() -> Failure {
    let why = format!("the console has {FOLLOWS_MAX} follows already");
    Failure { retry_after: Some(RETRY_AFTER), ..Failure::new(Kind::TooManyFollows, why) }
}

/// `GET /api/1/logs/follow`: follows the log.
///
/// # Errors
///
/// ADM-108 for a query that does not read, ADM-125 for a filter that
/// cannot work, and as [`open`].
///
/// # Panics
///
/// Outside a `LocalSet`.
pub async fn log(cx: &Context<'_>, live: &Live) -> Outcome {
    super::act::from_the_console(cx)?;
    let follow: logs::Follow = arguments(&cx.query, &logs::Follow::FIELDS)?;
    follow.check().map_err(|bad| Failure::bad_value(bad.field, bad.why))?;
    let filter = follow.filter();
    let words =
        log_command::console_follow(&filter).map_err(|why| Failure::new(Kind::BadValue, why))?;
    open(cx, live, What::Log { all: follow.all, filter }, &words, logs::AREA).await
}

/// `GET /api/1/containers/follow`: follows what the person's containers or
/// the machine's use, and the log of one of them.
///
/// # Errors
///
/// ADM-108 for a query that does not read, ADM-125 for a value that cannot
/// work, and as [`open`].
///
/// # Panics
///
/// Outside a `LocalSet`.
pub async fn containers(cx: &Context<'_>, live: &Live) -> Outcome {
    super::act::from_the_console(cx)?;
    let follow: containers::Follow = arguments(&cx.query, &containers::Follow::FIELDS)?;
    let (asked, words) = follow.checked().map_err(|bad| Failure::bad_value(bad.field, bad.why))?;
    open(cx, live, What::Containers(asked), &words, containers::MACHINE_AREA).await
}

/// Has authd start the follow of `what`, whose command is `words`, for the
/// session `live`, and answers its stream. `area` is what one that runs as
/// an administrator reads.
///
/// # Errors
///
/// ADM-122 and ADM-106 for one that runs as an administrator, ADM-134 when
/// there are as many as there may be, authd's refusal.
async fn open(
    cx: &Context<'_>,
    live: &Live,
    what: What,
    words: &[String],
    area: &'static str,
) -> Outcome {
    if what.elevated() {
        may_read_elevated(cx.shared, live, area)?;
    }
    let (id, stop) =
        cx.shared.follows.borrow_mut().begin(&live.cookie, &what).ok_or_else(too_many)?;
    let shown = shown(words, what.elevated());
    let asked = Asked { cookie: live.cookie.clone(), authd: live.authd.clone(), what, shown };
    let body = follow::start(cx.shared, asked, id, stop).await.map_err(|failure| {
        if failure.kind == Kind::TooManyFollows {
            Failure { retry_after: Some(RETRY_AFTER), ..failure }
        } else {
            failure
        }
    })?;
    Ok(Reply {
        status: StatusCode::OK,
        content: Content::Follow(body),
        cookies: Vec::new(),
        retry_after: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admind::errors::{Attempt, refusal};

    #[test]
    fn the_command_is_shown_as_typed_with_elevate_for_the_whole_log() {
        let words: Vec<String> = ["log", "--grep", "timed out"].map(String::from).to_vec();
        assert_eq!(shown(&words, false), "log --grep 'timed out'");
        assert_eq!(shown(&words, true), "elevate log --grep 'timed out'");
    }

    #[test]
    fn a_seventeenth_follow_waits_thirty_seconds() {
        let refused = too_many();
        assert_eq!((refused.kind, refused.retry_after), (Kind::TooManyFollows, Some(30)));
        assert_eq!(refused.detail, "the console has 16 follows already");
    }

    #[test]
    fn refusals_of_authd_keep_their_ids() {
        let refused = refusal(Attempt::Other, "ADM-122: dave is not an administrator, and reads");
        assert_eq!(refused.kind, Kind::NotAdmin);
        let locked = refusal(Attempt::Other, "ADM-106: the session is locked: unlock it");
        assert_eq!(locked.kind, Kind::Locked);
    }
}
