// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the page says of a client: what it is, how much it did, how it is
//! asked about what, since when and until when.
//!
//! Settings and the desktop have sentences of their own for what there is to
//! do in them. Any other app has the same ones, with the titles of its
//! commands under them.

use std::time::{Duration, SystemTime};

use actions::page::{Actions, Answer, App, Class, Client, Done, Kind, Loosened, Until};
use consent::DESKTOP;
use dukui::prelude::*;

/// How many names stand in a sentence before the rest is a number.
const NAMES_MOST: usize = 4;

/// The time `at`, in seconds since 1970, where the person is.
pub(in crate::pages) fn time(at: u64) -> DateTime {
    let at = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(at));
    DateTime::from(at.unwrap_or(SystemTime::UNIX_EPOCH))
}

fn is_today(at: u64, now: DateTime) -> bool {
    time(at).date() == now.date()
}

pub(super) fn names<'a>(names: impl Iterator<Item = &'a str>) -> Text {
    Text::data(&names.take(NAMES_MOST).collect::<Vec<_>>().join(", "))
}

/// What `client` is and does now, below its name.
pub(super) fn is(client: &Client) -> Text {
    if let Some(app) = &client.works {
        return t!("ai-works-in", app = Text::data(app));
    }
    match &client.kind {
        Kind::App { .. } => t!("ai-is-app"),
        Kind::Plugin { app, .. } => t!("ai-is-plugin", app = Text::data(app)),
        Kind::Terminal => t!("ai-is-terminal"),
        Kind::Program => t!("ai-is-program"),
        Kind::Boxed { folders, .. } => {
            let first = folders.first().map_or("", String::as_str);
            let more = folders.len().saturating_sub(1);
            t!("ai-is-box", count = folders.len(), folder = Text::data(first), more = more)
        }
    }
}

/// The apps that `client` may use.
pub(super) fn may_use(client: &Client) -> Text {
    let apps = names(client.apps.iter().map(|app| app.name.as_str()));
    match client.apps.len().checked_sub(NAMES_MOST) {
        _ if client.apps.is_empty() => t!("ai-may-use-none"),
        Some(more @ 1..) => t!("ai-may-use-more", apps = apps, count = more),
        _ => apps,
    }
}

/// How much `client` did today, or else when it was used.
pub(super) fn did(client: &Client, now: DateTime) -> Text {
    match (client.today, client.used) {
        (1.., _) => t!("ai-today", count = client.today),
        (0, 0) => t!("ai-not-used"),
        (0, used) if is_today(used, now) => t!("ai-used-today"),
        (0, used) => t!("ai-used", day = format::month_day(time(used).date())),
    }
}

/// What there is to do of `class` in `app`.
pub(super) fn what(app: &App, class: Class) -> Text {
    let own = match (app.id.as_str(), class) {
        (crate::ID, Class::Looks) => Some(t!("ai-settings-looks")),
        (crate::ID, Class::Reads) => Some(t!("ai-settings-reads")),
        (crate::ID, Class::Changes) => Some(t!("ai-settings-changes")),
        (crate::ID, Class::AlwaysAsked) => Some(t!("ai-settings-asked")),
        (crate::ID, Class::NeverOffered) => Some(t!("ai-settings-never")),
        (DESKTOP, Class::Looks) => Some(t!("ai-desktop-looks")),
        (DESKTOP, Class::Reads) => Some(t!("ai-desktop-reads")),
        (DESKTOP, Class::Changes) => Some(t!("ai-desktop-changes")),
        (DESKTOP, Class::EachConversation) => Some(t!("ai-desktop-conversation")),
        (DESKTOP, Class::AlwaysAsked) => Some(t!("ai-desktop-asked")),
        (DESKTOP, Class::NeverOffered) => Some(t!("ai-desktop-never")),
        _ => None,
    };
    own.unwrap_or_else(|| match class {
        Class::Looks => t!("ai-class-looks"),
        Class::Reads => t!("ai-class-reads"),
        Class::Changes => t!("ai-class-changes"),
        Class::EachConversation => t!("ai-class-conversation"),
        Class::AlwaysAsked => t!("ai-class-asked"),
        Class::NeverOffered => t!("ai-class-never"),
    })
}

/// Whether `app` is one of the system's whose sentences say what there is to
/// do in it.
pub(super) fn is_ours(app: &App) -> bool {
    [crate::ID, DESKTOP].contains(&app.id.as_str())
}

/// The titles of what `actions` has.
pub(super) fn titles(actions: &Actions) -> Text {
    let titles = names(actions.titles.iter().map(String::as_str));
    match actions.count.checked_sub(NAMES_MOST) {
        Some(more @ 1..) => t!("ai-titles-more", titles = titles, count = more),
        _ => titles,
    }
}

/// How a client is asked about what of `app` is of `class`, where the person
/// has no say in that.
pub(super) fn asks(app: &App, class: Class) -> Text {
    match class {
        Class::Looks => t!("ai-looks"),
        Class::EachConversation => t!("ai-conversation"),
        Class::NeverOffered => t!("ai-never"),
        Class::AlwaysAsked if app.id == crate::ID => t!("ai-administrator"),
        Class::AlwaysAsked | Class::Reads | Class::Changes => t!("ai-asks"),
    }
}

/// Since when and until when what `loosened` says of `actions` holds.
pub(super) fn holds(actions: &Actions, loosened: &Loosened, now: DateTime) -> Text {
    let since = if is_today(loosened.since, now) {
        t!("ai-since-today")
    } else {
        t!("ai-since-day", day = format::month_day(time(loosened.since).date()))
    };
    let until = match loosened.until {
        Until::TakenBack => t!("ai-until-back"),
        Until::ClientEnds => t!("ai-until-ends"),
        Until::ConversationEnds => t!("ai-until-conversation"),
        Until::Locks { at } => t!("ai-until-locks", time = format::time(time(at).time())),
    };
    if loosened.count < actions.count {
        let (some, all) = (loosened.count, actions.count);
        t!("ai-loosened-some", some = some, all = all, since = since, until = until)
    } else {
        t!("ai-loosened", since = since, until = until)
    }
}

/// Who said yes or no to `done`, or what else became of it.
pub(super) fn answer(done: &Done) -> Text {
    match (done.answer, done.ran) {
        (Answer::Yes, true) => t!("ai-said-yes"),
        (Answer::NotAsked, true) => t!("ai-not-asked"),
        (Answer::Yes | Answer::NotAsked, false) => t!("ai-failed"),
        (Answer::No, _) => t!("ai-said-no"),
        (Answer::Unanswered, _) => t!("ai-not-answered"),
        (Answer::NotAllowed, _) => t!("ai-not-allowed"),
    }
}

/// When something was done: the time today, else the day.
pub(super) fn when(at: u64, now: DateTime) -> Text {
    let when = time(at);
    if is_today(at, now) { format::time(when.time()) } else { format::month_day(when.date()) }
}
