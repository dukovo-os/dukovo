// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The routes that allow an app a permission (ADR 1430), as its first run
//! asks on a console's trusted prompt or the secure screen, which a server
//! without a screen has not.
//!
//! The page asks for the question's words, shows them, and sends the
//! person's yes with a proof of their own and the hash of the version the
//! words were about. authd checks the person and starts the programs, and
//! bundled finds the words and keeps the yes, so nothing here decides, and
//! nothing a page or a program sends is shown as an app's name.
//!
//! Only a session has these routes: an API token and an AI client can't
//! say yes for a person. Taking a permission away is an action like
//! others, `apps.revoke`.

use accounts::console::{Allowing, Console, Purpose};
use serde::Deserialize;
use serde_json::{Value, json};

use super::session::Proving;
use super::{Context, Live, Outcome, Reply, Text, ask, refused, shown};
use crate::admind::errors::{Attempt, Failure, Kind};
use crate::admind::run::{self, Ran};
use crate::admind::webauthn;

/// Whose access a permission is about.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Whose {
    /// The signed-in person's.
    Mine,
    /// The machine's, which is root's: an administrator's to allow.
    Machine,
}

/// A permission of an app, asked about.
#[derive(Deserialize)]
struct Asked {
    whose: Whose,
    id: Text,
    permission: Text,
}

/// What a yes, or the challenge of a passkey that is to prove one, is
/// about: a permission, as the version whose words were read asks for it.
#[derive(Deserialize)]
struct Allowed {
    whose: Whose,
    id: Text,
    permission: Text,
    /// The `list` of the question's words.
    list: Text,
}

impl Allowed {
    fn allowing(&self) -> Allowing {
        Allowing {
            machine: matches!(self.whose, Whose::Machine),
            id: self.id.to_string(),
            permission: self.permission.to_string(),
            list: self.list.to_string(),
        }
    }
}

/// `POST /api/1/permissions/question`: what to ask the person.
pub async fn question(cx: &Context<'_>, live: &Live) -> Outcome {
    let asked: Asked = cx.json()?;
    let console = Console::PermissionWords {
        session: live.authd.clone(),
        machine: matches!(asked.whose, Whose::Machine),
        id: asked.id.to_string(),
        permission: asked.permission.to_string(),
    };
    let ran = run::permission(cx.shared, &live.name, console, Attempt::Other).await?;
    done(&asked.id, &asked.permission, &ran)?;
    let words: Value = serde_json::from_str(&ran.output).map_err(|err| {
        Failure::new(Kind::Internal, format!("the question's words do not read: {err}"))
    })?;
    Ok(Reply::json(words))
}

/// `POST /api/1/permissions/answer`: the person's yes, and its proof,
/// which an unlocked session gives too.
pub async fn answer(cx: &Context<'_>, live: &Live) -> Outcome {
    #[derive(Deserialize)]
    struct Body {
        #[serde(flatten)]
        allowed: Allowed,
        proof: Proving,
    }
    let Body { allowed, proof } = cx.json()?;
    let (proof, attempt) = proof.proof(cx)?;
    let allowing = allowed.allowing();
    let what = format!(
        "{}'s yes to {} for {}",
        shown(&live.name),
        shown(&allowing.permission),
        shown(&allowing.id)
    );
    let console = Console::PermissionGive { session: live.authd.clone(), allowing, proof };
    let ran = run::permission(cx.shared, &live.name, console, attempt)
        .await
        .map_err(|failure| refused(cx, &what, failure))?;
    done(&allowed.id, &allowed.permission, &ran)?;
    Ok(Reply::json(json!({ "allowed": true })))
}

/// `POST /api/1/permissions/passkey/options`: what the browser asks a
/// passkey with, to prove this yes and no other.
pub async fn options(cx: &Context<'_>, live: &Live) -> Outcome {
    let allowed: Allowed = cx.json()?;
    let console = Console::Challenge {
        purpose: Purpose::Permission(live.authd.clone(), allowed.allowing()),
        relying_party: cx.host.clone(),
    };
    let what = format!("a passkey challenge for {}'s yes to an app", shown(&live.name));
    let text = ask(cx, console, Attempt::Passkey, &what).await?;
    // As for an unlock, the authenticator must have checked the person.
    Ok(Reply::json(webauthn::request_options(&text, &cx.host, "required")?))
}

/// Whether the program authd started for `permission` of app `id` ended
/// well.
///
/// # Errors
///
/// Its last line of error output, which bundled wrote. The command that
/// the failure names is the one a person can run: the program that ran
/// gives nothing to anyone but authd.
fn done(id: &str, permission: &str, ran: &Ran) -> Result<(), Failure> {
    if ran.status == 0 {
        return Ok(());
    }
    let argv = ["bundle", "grant", id, permission].map(String::from);
    Err(run::command_failed(&argv, &[], ran))
}
