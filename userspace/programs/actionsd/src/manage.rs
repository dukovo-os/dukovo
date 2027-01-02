// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `actions` is told, made from what the person decided and from the
//! log, and what `actions remove` takes back.
//!
//! Clients and apps choose their own names, so every text passes
//! [`consent::plain()`] here. Two clients can have one name, as each program
//! started from a terminal is "Terminal's client": where they do, each is
//! printed with what tells it apart, and is taken back by that.

use std::collections::BTreeMap;

use actions::manage::{Grant, REPLY_MAX, Record, Refusal, Reply};
use consent::{Reach, plain};
use dukui_actions_protocol::What as Chain;
use serde_json::json;

use crate::catalog::Catalog;
use crate::grants::{Against, Covers, Grants, Listed, Which};
use crate::log::{self, Answered, By, Canceler, End, Said, What};
use crate::who::{AppKey, Identity};

/// The line of `reply`, without its newline. A record too long for a line
/// keeps its columns and is cut from what `--json` prints, and a client too
/// long for one keeps its apps without the titles of what they have.
pub fn line(reply: &Reply) -> String {
    let written = written(reply);
    match reply {
        Reply::Record(record) if written.len() >= REPLY_MAX => {
            let cut = json!({ "at": record.at, "cut": "too long to print" });
            self::written(&Reply::Record(Record { record: cut, ..record.clone() }))
        }
        // What each class has is said by its count then.
        Reply::Client(client) if written.len() >= REPLY_MAX => {
            let mut client = client.clone();
            for app in &mut client.apps {
                app.classes.iter_mut().for_each(|class| class.titles.clear());
            }
            self::written(&Reply::Client(client))
        }
        _ => written,
    }
}

fn written(reply: &Reply) -> String {
    // A reply is strings, numbers and JSON, which always serializes. The
    // other arm only keeps the service from ending on it.
    serde_json::to_string(reply)
        .unwrap_or_else(|_| r#"{"say":"error","why":"the reply cannot be written"}"#.into())
}

/// What `actions` lists: what each client may do, an app a line, and then
/// what the person refused for good.
pub fn list(grants: &Grants, catalog: &Catalog) -> Vec<Reply> {
    let all = named(grants);
    let has_app = |client: &Identity| {
        all.iter()
            .any(|one| matches!(&one.listed.which, Which::Grant { client: of, .. } if of == client))
    };
    let mut replies: Vec<Reply> = Vec::new();
    for Shown { listed, name } in &all {
        let grant = |app: Option<String>| {
            Reply::Grant(Grant {
                client: name.clone(),
                app,
                name: plain(&listed.app),
                granted: listed.at,
                used: listed.used.filter(|used| *used > 0),
                relaxed: Vec::new(),
                always: Vec::new(),
            })
        };
        match &listed.which {
            // With an app, the app's line says it.
            Which::Use { client } if has_app(client) => {}
            Which::Use { .. } => replies.push(grant(None)),
            Which::Grant { app, .. } => replies.push(grant(Some(plain(&app.id)))),
            // These follow the line of their grant.
            Which::Relaxed { app, action, resource, .. } => {
                if let Some(Reply::Grant(grant)) = replies.last_mut() {
                    let title = plain(title(catalog, app, action));
                    grant.relaxed.push(match resource {
                        Some(resource) => format!("{title} ({})", plain(resource)),
                        None => title,
                    });
                }
            }
            Which::Always { app, action, sends, .. } => {
                if let Some(Reply::Grant(grant)) = replies.last_mut() {
                    let title = plain(title(catalog, app, action));
                    grant.always.push(format!("{title} ({})", plain(sends)));
                }
            }
            Which::No { covers, .. } => replies.push(Reply::Refusal(Refusal {
                client: name.clone(),
                what: refused(covers, &listed.app, |app, action| title(catalog, app, action)),
                at: Some(listed.at),
            })),
        }
    }
    replies
}

/// What `actions remove CLIENT [APP]` takes back when the person types it.
/// `client` is a name that `actions` prints, and `app` an app's ID or name,
/// both in any case. With no app it is all the client has, kept noes
/// included: its first grant, which takes its apps with it. With an app it
/// is the grant of that app, with what is relaxed for it, and the noes
/// about the app.
///
/// # Errors
///
/// In words for the person: there is nothing to take back, or more than one
/// client has this name, and then by which names each is taken back.
pub fn matching(grants: &Grants, client: &str, app: Option<&str>) -> Result<Vec<Listed>, String> {
    let of = called(grants, client);
    let mut identities: Vec<Identity> = Vec::new();
    for one in &of {
        if let Some(identity) = identity(&one.listed.which)
            && !identities.contains(&identity)
        {
            identities.push(identity);
        }
    }
    let client = plain(client);
    if identities.len() > 1 {
        let mut names: Vec<&str> = of.iter().map(|one| one.name.as_str()).collect();
        names.dedup();
        return Err(format!(
            "More than one client is called {client}. Name the one you mean: \"{}\".",
            names.join("\", \""),
        ));
    }
    let found: Vec<Listed> =
        of.into_iter().map(|one| one.listed).filter(|listed| is_about(listed, app)).collect();
    if found.is_empty() {
        let what = app.map_or_default(|app| format!(" in {}", plain(app)));
        return Err(format!(
            "There is nothing to take back from {client}{what}. `actions` lists what clients may do."
        ));
    }
    Ok(found)
}

/// What the same takes back when a program asks for it, which is let do
/// nothing but make less: what clients of this name may do, all of them if
/// there are several, and no kept no, which would have the person asked
/// again.
pub fn grants_of(grants: &Grants, client: &str, app: Option<&str>) -> Vec<Listed> {
    let mut found: Vec<Listed> = called(grants, client).into_iter().map(|one| one.listed).collect();
    found.retain(|one| !matches!(one.which, Which::No { .. }) && is_about(one, app));
    found
}

/// Everything there is to take back from the clients that `client` names.
fn called(grants: &Grants, client: &str) -> Vec<Shown> {
    let mut of = named(grants);
    of.retain(|one| same(&one.name, client) || same(&plain(&one.listed.client), client));
    of
}

/// Whether `listed` goes when `app` is taken back, or with none all a
/// client has.
fn is_about(listed: &Listed, app: Option<&str>) -> bool {
    let is = |key: &AppKey, wanted| same(&key.id, wanted) || same(&plain(&listed.app), wanted);
    match (&listed.which, app) {
        (Which::Use { .. } | Which::No { .. }, None) => true,
        (Which::Grant { app: key, .. }, Some(wanted)) => is(key, wanted),
        (Which::No { covers, .. }, Some(wanted)) => match covers {
            Covers::App { app: key } | Covers::Action { app: key, .. } => is(key, wanted),
            Covers::Everything | Covers::Words { .. } => false,
        },
        _ => false,
    }
}

fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// Whose open calls end when `which` is taken back, and in which app: all
/// its apps for none. Taking back a relaxed answer or a kept no ends none.
pub fn lost(which: &Which) -> Option<(&Identity, Option<&AppKey>)> {
    match which {
        Which::Use { client } => Some((client, None)),
        Which::Grant { client, app } => Some((client, Some(app))),
        Which::Relaxed { .. } | Which::Always { .. } | Which::No { .. } => None,
    }
}

/// What taking `listed` back did, in a sentence.
pub fn said(listed: &Listed) -> String {
    let (client, app) = (plain(&listed.client), plain(&listed.app));
    match &listed.which {
        Which::Use { .. } => format!("{client} may no longer use your apps."),
        Which::Grant { .. } => format!("{client} may no longer use {app}."),
        Which::Relaxed { action, .. } => {
            format!("{client} is asked about again for {} in {app}.", plain(action))
        }
        Which::Always { action, sends, .. } => format!(
            "What {client} changes through {} in {app} no longer always goes out ({}).",
            plain(action),
            plain(sends),
        ),
        Which::No { covers, .. } => {
            let what = refused(covers, &listed.app, |_, action| action);
            format!("{client} is no longer refused for good: {what}.")
        }
    }
}

/// `record` as the table of `actions log` shows it, with the whole record
/// for `--json`.
pub fn record(record: &log::Record) -> Reply {
    let client = match &record.by {
        By::Client { name, .. } => plain(name),
        By::App => "the app".into(),
        By::Person => "you".into(),
        By::Service => "actionsd".into(),
    };
    let app = record.app.as_ref().map_or_default(|app| plain(&app.key.id));
    let (action, result) = match &record.what {
        What::Call { action, end, said, .. } => (plain(action), ended(end, *said)),
        What::Read { what } => (String::new(), format!("read {}", plain(what))),
        What::Access { words, answer } => {
            let answer = answer.map_or_default(|answer| format!(": {}", answered(answer)));
            (String::new(), format!("asked for \"{}\"{answer}", plain(words)))
        }
        What::Card { asked, answer } => {
            (String::new(), format!("asked {}: {}", plain(asked), answered(*answer)))
        }
        What::Data { reach, command, answer, end, .. } => {
            let answer = match (answer, end) {
                (Some(answer), End::Done { .. }) => answered(*answer).into(),
                (None, End::Done { .. }) => "allowed without a card".into(),
                (_, end) => ended(end, Said::AtEnd),
            };
            let does = reaches(reach);
            (String::new(), format!("asked to {does} with `{}`: {answer}", plain(command)))
        }
        What::Chain { first, action, what } => {
            (plain(action.as_ref().unwrap_or(first)), chained(what))
        }
        What::TakenBack { what } => (String::new(), format!("took back: {}", plain(what))),
        What::Loosened { what } => (String::new(), format!("said: {}", plain(what))),
        What::Stopped { on: true } => (String::new(), "stopped every client".into()),
        What::Stopped { on: false } => (String::new(), "let clients go on".into()),
        What::More { calls, ran } => (String::new(), more(*calls, *ran, &record.by)),
        What::Full { changes: false } => (
            String::new(),
            "the log of this day (UTC) is full: calls that change nothing are only counted from \
             here on"
                .into(),
        ),
        What::Full { changes: true } => (
            String::new(),
            "the log of this day (UTC) is full: no client can change anything until the next \
             day begins"
                .into(),
        ),
        What::Lost { what } => (String::new(), format!("lost {}", plain(what))),
    };
    Reply::Record(Record {
        at: record.at,
        client,
        app,
        action,
        result,
        record: serde_json::to_value(record).unwrap_or_default(),
    })
}

/// What a count stands for.
fn more(calls: u32, ran: u32, by: &By) -> String {
    let when = if *by == By::Service { "that day" } else { "within the same minute" };
    format!(
        "{calls} more calls and reads {when}, which changed nothing and nobody was asked about: \
         {ran} answered"
    )
}

fn ended(end: &End, said: Said) -> String {
    let ended = match end {
        End::Done { .. } => "done".into(),
        End::Gave => "answered".into(),
        End::Not { why } => format!("not done: {}", plain(why)),
        End::Canceled { by, why } => {
            let by = match by {
                Canceler::Client => "the client",
                Canceler::App => "the app",
                Canceler::Person => "you",
                Canceler::Stop => "you, who stopped every client",
                Canceler::Program => "a program, which took the app back",
            };
            let why = why.as_ref().map_or_default(|why| format!(": {}", plain(why)));
            format!("canceled by {by}{why}")
        }
    };
    match said {
        Said::AtEnd => ended,
        Said::Nothing => format!("{ended}; the app did not say what it changed"),
        Said::Later => format!("{ended}, as the app said later"),
    }
}

/// What a command does with an app's data, in words.
fn reaches(reach: &Reach) -> String {
    match reach {
        Reach::Read => "read its data".into(),
        Reach::Change => "read and change its data".into(),
        Reach::Snapshot(name) => format!("read its data of the snapshot {}", plain(name)),
        Reach::Arguments { .. } => "run it".into(),
    }
}

fn answered(answer: Answered) -> &'static str {
    match answer {
        Answered::Refused => "refused",
        Answered::Allowed => "allowed",
        Answered::Relaxed => "allowed, and not to be asked again",
        Answered::Always => "allowed from now on",
        Answered::Never => "refused for good",
        Answered::AskManager => "left to your manager",
        Answered::Closed => "closed",
        Answered::Unanswered | Answered::Waited => "not answered",
        Answered::Away => "you were away",
        Answered::NotAllowed => "the system does not allow it",
    }
}

fn chained(what: &Chain) -> String {
    match what {
        Chain::NotScriptable => "refused, as clients may not send it".into(),
        Chain::Unnamed { identifier } => {
            format!("refused {}, which the first command does not name", plain(identifier))
        }
        Chain::NotOpened { dialog } => format!("did not open the {} dialog", plain(dialog)),
        Chain::NotCopied => "left the clipboard as it was".into(),
    }
}

/// What a kept no covers, in words. `app` is the name of the app it is
/// about, and `title` gives what to call an action.
fn refused<'a>(
    covers: &'a Covers,
    app: &str,
    title: impl FnOnce(&'a AppKey, &'a str) -> &'a str,
) -> String {
    match covers {
        Covers::Everything => "every app".into(),
        Covers::Words { words } => format!("asking for \"{}\"", plain(words)),
        Covers::App { .. } => format!("being asked about {}", plain(app)),
        Covers::Action { app: key, action } => {
            format!("{}: {}", plain(app), plain(title(key, action)))
        }
    }
}

/// The title of an action, and its ID for one of an app that is gone.
fn title<'a>(catalog: &'a Catalog, app: &AppKey, action: &'a str) -> &'a str {
    catalog.texts(app).title(action).unwrap_or(action)
}

/// One thing the person decided, with the name its client is printed under.
struct Shown {
    listed: Listed,
    name: String,
}

/// The client that `which` is about, if it is one client: a no against a
/// plug-in's name, or against whoever answers for a program, is about each
/// that comes.
fn identity(which: &Which) -> Option<Identity> {
    match which {
        Which::Use { client }
        | Which::Grant { client, .. }
        | Which::Relaxed { client, .. }
        | Which::Always { client, .. } => Some(client.clone()),
        Which::No { against: Against::App { app }, .. } => Some(Identity::App(app.clone())),
        Which::No { against: Against::Shell { shell }, .. } => {
            Some(Identity::Typed { shell: *shell })
        }
        Which::No { against: Against::Page { app, site }, .. } => {
            Some(Identity::Page { app: app.clone(), site: site.clone() })
        }
        Which::No { against: Against::Boxed { boxed }, .. } => Some(Identity::Boxed(boxed.clone())),
        Which::No { against: Against::Plugin { .. } | Against::Owner { .. }, .. } => None,
    }
}

/// What each client that may do something is called, two of one name with what
/// tells them apart.
pub fn names(grants: &Grants) -> BTreeMap<Identity, String> {
    let names = named(grants).into_iter();
    names.filter_map(|one| Some((identity(&one.listed.which)?, one.name))).collect()
}

/// Everything there is to take back, each with its client's name, told
/// apart where two clients have one.
fn named(grants: &Grants) -> Vec<Shown> {
    let listed = grants.list();
    let bare: Vec<String> = listed.iter().map(|one| plain(&one.client).to_lowercase()).collect();
    let identities: Vec<Option<Identity>> = listed.iter().map(|one| identity(&one.which)).collect();
    let shared = |name: &str| {
        let mut of = bare.iter().zip(&identities).filter(|(other, _)| *other == name);
        let first = of.by_ref().find_map(|(_, identity)| identity.as_ref());
        first.is_some() && of.any(|(_, other)| other.is_some() && other.as_ref() != first)
    };
    listed
        .into_iter()
        .zip(identities.iter().zip(&bare))
        .map(|(listed, (identity, low))| {
            let mut name = plain(&listed.client);
            if shared(low) {
                let mark = match identity {
                    Some(Identity::App(app) | Identity::Page { app, .. }) => plain(&app.id),
                    Some(Identity::Typed { shell }) => format!("shell {shell}"),
                    Some(Identity::Process { process } | Identity::Plugin { process, .. }) => {
                        format!("process {process}")
                    }
                    Some(Identity::Boxed(boxed)) => {
                        let first = boxed.folders.first().map(|folder| folder.path.as_str());
                        let program = boxed.program.join(" ");
                        let what = [first.unwrap_or_default(), &program].join(" ");
                        plain(what.trim_end())
                    }
                    None => "refused".into(),
                };
                name = format!("{name} ({mark})");
            }
            Shown { listed, name }
        })
        .collect()
}

#[cfg(test)]
mod tests;
