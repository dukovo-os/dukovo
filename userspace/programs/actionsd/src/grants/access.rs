// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one client may do, and what it read, which weakens what the person
//! relaxed.

use std::collections::VecDeque;
use std::time::Duration;

use consent::Note;
use dukui_actions_protocol::Digest;
use manifest::bundle::actions::SENDING;
use serde::{Deserialize, Serialize};

use super::keep;
use crate::catalog::App;
use crate::now::Now;
use crate::state::Conn;
use crate::who::AppKey;

/// How many apps a client is let use, and how many answers of each kind are
/// relaxed for it in one app. Each took a press of the person's; past that the
/// oldest goes, and is only asked for again.
const APPS_MOST: usize = 200;
const RELAXED_MOST: usize = 500;

/// How many of the apps it read a client is known to have read from, for
/// the notes. That it read at all is kept apart from it.
const READS_MOST: usize = 100;

/// How many of the apps it read a card names: more than a person reads.
const NOTES_MOST: usize = 8;

/// How long a client that lasts may go without a call before its grants
/// lapse, in seconds, and an "always" of any client's without use.
const LAPSES_AFTER: u64 = 90 * 86_400;

/// How long an answer relaxed for the person typing holds.
pub(super) const TYPED_FOR: Duration = Duration::from_hours(12);

/// How far behind, in seconds, the store may be on when a client last
/// called, so that not every call writes to the disk.
const BEHIND_MOST: u64 = 3600;

/// How many calls that carry nothing go in [`QUIET_IN`] on relaxed answers
/// into an app that can send data out, once the client read anything:
/// which calls, and when, says a little too.
const QUIET_CALLS: usize = 5;
const QUIET_IN: Duration = Duration::from_mins(1);

/// How many changes go in [`CHANGES_IN`] on relaxed answers, in all apps
/// together, before the person is asked whether that is meant: more than
/// anyone who watches would want to follow, and what a client does that runs
/// in a circle.
pub const CHANGES: u32 = 30;
const CHANGES_IN: Duration = Duration::from_mins(1);

/// What stands among the identifiers an app sends by when it can send data
/// out at all, which its permissions let it with no action that says so.
const ANY: &str = "any";

/// What one client may do.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Access {
    /// What the client is called.
    pub name: String,
    /// When the person let it use apps at all, in seconds since 1970;
    /// nothing after they took that back.
    pub uses_apps: Option<u64>,
    /// When it last called.
    pub called: u64,
    /// Its apps, in the order they were granted.
    pub apps: Vec<Granted>,
    /// The apps it read from, the last read last. They stay when the app is
    /// taken back, as what was read does.
    pub reads: Vec<Source>,
    /// Which of the reads of all clients its last one was, as
    /// [`Grants::reads`](super::Grants::reads) counts them.
    #[serde(skip)]
    pub last_read: u64,
    /// Whether it is outside the desktop's login session.
    #[serde(skip)]
    pub remote: bool,
    /// When it last made calls that carry nothing on relaxed answers.
    #[serde(skip)]
    quiet: VecDeque<(Duration, u64)>,
    /// When it last changed something on relaxed answers.
    #[serde(skip)]
    changes: VecDeque<(Duration, u64)>,
    /// When it last called, by the store.
    #[serde(skip)]
    pub stored: u64,
}

/// An app a client was let use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Granted {
    pub app: AppKey,
    pub name: String,
    /// When the person did, in seconds since 1970.
    pub at: u64,
    /// When the client last used it.
    pub used: u64,
    /// By what the app could send data out then.
    pub sends: Vec<String>,
    /// By what the client's own app could, if it is one.
    pub own: Vec<String>,
    /// The IDs of the actions clients could call then, and of those the
    /// person was told of since.
    pub offers: Vec<String>,
    /// Whether it lapsed, so that the person is asked for it again.
    pub lapsed: bool,
    /// What the person chose not to be asked again.
    pub relaxed: Vec<Relaxed>,
    /// The marks' cards the person always says yes to.
    pub always: Vec<Always>,
}

/// An action, or a resource of it, that a client may call with no card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Relaxed {
    pub action: String,
    /// The resource it may go on reading, for a subscription.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// What the action was when the person said so.
    pub terms: Digest,
    /// When they did, in seconds since 1970, and on the clock that never
    /// goes back. That one begins anew with the machine, and is read only
    /// for the person typing, whose answers are not stored.
    pub at: u64,
    #[serde(skip)]
    pub tick: Duration,
    /// The one conversation it holds in, for what the person never relaxes
    /// for longer.
    #[serde(skip)]
    pub conversation: Option<Conn>,
    /// Whether the client read from any app since. It is kept as this, and
    /// not found from two times, which a clock that was set would confuse.
    pub read_since: bool,
}

/// A yes for good to what an action's marks would be sent by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Always {
    /// The action that leaves the marks.
    pub action: String,
    /// The identifier of `uses` it is for, one of those that send.
    pub sends: String,
    pub terms: Digest,
    pub at: u64,
    #[serde(skip)]
    pub tick: Duration,
    pub used: u64,
}

/// An app a client read from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    pub app: AppKey,
    pub name: String,
    /// When it last did, in seconds since 1970.
    pub at: u64,
}

impl Access {
    /// The person does not let the client use apps any more.
    pub fn take_back(&mut self) {
        self.uses_apps = None;
        self.apps.clear();
    }

    /// The client calls. Returns whether the store is to hear of it.
    pub fn calls(&mut self, lasts: bool, now: Now) -> bool {
        let lapses = lasts && self.lapses(now);
        self.called = now.wall;
        lapses || self.stored.abs_diff(now.wall) >= BEHIND_MOST
    }

    /// Whether the client, one that lasts, has not called for too long.
    pub fn is_over(&self, now: Now) -> bool {
        now.wall.saturating_sub(self.called) >= LAPSES_AFTER
    }

    /// Has the grants lapse if the client has not called for too long.
    pub fn lapses(&mut self, now: Now) -> bool {
        if !self.is_over(now) {
            return false;
        }
        for granted in &mut self.apps {
            granted.lapsed = true;
            granted.relaxed.clear();
            granted.always.clear();
        }
        true
    }

    /// Has what was relaxed for the person typing end after its time.
    pub fn expire(&mut self, now: Now) {
        let holds = |since: Duration| now.tick.saturating_sub(since) < TYPED_FOR;
        for granted in &mut self.apps {
            granted.relaxed.retain(|relaxed| holds(relaxed.tick));
            granted.always.retain(|always| holds(always.tick));
        }
    }

    /// Has everything relaxed end.
    pub fn unrelax(&mut self) {
        for granted in &mut self.apps {
            granted.unrelax();
        }
    }

    pub fn app(&mut self, app: &AppKey) -> Option<&mut Granted> {
        self.apps.iter_mut().find(|granted| granted.app == *app)
    }

    /// The person let the client use an app.
    pub fn grant(&mut self, granted: Granted) {
        match self.app(&granted.app) {
            // It keeps its place, by which its tools are named, and what is
            // relaxed, which is held against each action itself.
            Some(kept) => {
                *kept = Granted {
                    relaxed: std::mem::take(&mut kept.relaxed),
                    always: std::mem::take(&mut kept.always),
                    ..granted
                };
            }
            None => keep(&mut self.apps, granted, APPS_MOST),
        }
    }

    /// The client read from `app`, which was the read `count` of all.
    /// Returns whether that weakens an answer, which the store is to hear
    /// of.
    pub fn read(&mut self, app: &App, count: u64, now: Now) -> bool {
        let first = self.reads.is_empty();
        self.last_read = count;
        self.reads.retain(|read| read.app != app.key);
        let read = Source { app: app.key.clone(), name: app.name.clone(), at: now.wall };
        keep(&mut self.reads, read, READS_MOST);
        let mut weakens = first;
        for granted in &mut self.apps {
            for relaxed in &mut granted.relaxed {
                weakens |= !relaxed.read_since;
                relaxed.read_since = true;
            }
            weakens |= !granted.always.is_empty();
            granted.always.clear();
        }
        weakens
    }

    /// Where the client read, the last first, for a card.
    pub fn read_from(&self, now: Now) -> Vec<Note> {
        let last = self.reads.iter().rev().take(NOTES_MOST);
        last.map(|read| Note::ReadFrom {
            app: read.name.clone(),
            ago: now.wall.saturating_sub(read.at),
        })
        .collect()
    }

    /// Whether the call `number`, which carries nothing, goes, which counts
    /// it.
    pub fn goes_quietly(&mut self, tick: Duration, number: u64) -> bool {
        goes_among(&mut self.quiet, QUIET_CALLS, QUIET_IN, (tick, number))
    }

    /// Whether the change that the call `number` makes goes on a relaxed
    /// answer, which counts it.
    pub fn changes_on(&mut self, tick: Duration, number: u64) -> bool {
        goes_among(&mut self.changes, CHANGES as usize, CHANGES_IN, (tick, number))
    }

    /// The person was asked whether so many changes are meant, and they are.
    pub fn changes_are_meant(&mut self) {
        self.changes.clear();
    }

    /// The conversation `conversation` of the client ended.
    pub fn conversation_ended(&mut self, conversation: Conn) {
        for granted in &mut self.apps {
            granted.relaxed.retain(|relaxed| relaxed.conversation != Some(conversation));
        }
    }

    /// The same without what holds in one conversation alone, which is for
    /// no file.
    pub fn lasting(&self) -> Access {
        let mut lasting = self.clone();
        for granted in &mut lasting.apps {
            granted.relaxed.retain(|relaxed| relaxed.conversation.is_none());
        }
        lasting
    }
}

/// Whether the call `number` goes at `tick` with those that `went` in the
/// time `within`, `most` at most, and counts it if it does. One that is
/// among them goes still, and is not counted again.
fn goes_among(
    went: &mut VecDeque<(Duration, u64)>,
    most: usize,
    within: Duration,
    (tick, number): (Duration, u64),
) -> bool {
    while went.front().is_some_and(|(made, _)| *made + within <= tick) {
        went.pop_front();
    }
    if went.iter().any(|(_, counted)| *counted == number) {
        return true;
    }
    let goes = went.len() < most;
    if goes {
        went.push_back((tick, number));
    }
    goes
}

impl Granted {
    /// The grant of `app` as it is, to a client that is the app `own` or
    /// none.
    pub fn new(app: &App, own: Option<&App>, now: Now) -> Granted {
        Granted {
            app: app.key.clone(),
            name: app.name.clone(),
            at: now.wall,
            used: now.wall,
            sends: sends(app),
            own: own.map_or_default(sends),
            offers: callable(app).map(str::to_owned).collect(),
            lapsed: false,
            relaxed: Vec::new(),
            always: Vec::new(),
        }
    }

    /// Whether it holds for `app` and `own` as they are: neither an update
    /// of the one nor of the other added a way to send data out.
    pub fn holds(&self, app: &App, own: Option<&App>) -> bool {
        let within = |had: &[String], has: Vec<String>| has.iter().all(|one| had.contains(one));
        !self.lapsed
            && within(&self.sends, sends(app))
            && within(&self.own, own.map_or_default(sends))
    }

    /// The IDs of the actions that an update of `app` lets clients call
    /// since, and that the person was not told of.
    pub fn added(&self, app: &App) -> Vec<String> {
        let had = |id: &&str| self.offers.iter().any(|had| had == id);
        callable(app).filter(|id| !had(id)).map(str::to_owned).collect()
    }

    /// The person was told on a card, which they said yes to, that `app`
    /// has the actions `added` since.
    pub fn tells(&mut self, app: &App, added: &[String]) {
        self.offers.retain(|id| callable(app).any(|has| has == id));
        self.offers.extend_from_slice(added);
    }

    /// The yes for good to what the marks of `action` would be sent by, if
    /// it is of these `terms` and was used in the last 90 days.
    pub fn always(&mut self, action: &str, sends: &str, terms: &Digest, now: Now) -> bool {
        let kept = self.always.iter_mut().find(|always| {
            always.action == action
                && always.sends == sends
                && always.terms == *terms
                && now.wall.saturating_sub(always.used) < LAPSES_AFTER
        });
        kept.map(|always| always.used = now.wall).is_some()
    }

    pub fn relax(&mut self, relaxed: Relaxed) {
        self.relaxed.retain(|one| {
            one.action != relaxed.action
                || one.resource != relaxed.resource
                || one.conversation != relaxed.conversation
        });
        keep(&mut self.relaxed, relaxed, RELAXED_MOST);
    }

    pub fn allow_always(&mut self, always: Always) {
        self.always.retain(|one| one.action != always.action || one.sends != always.sends);
        keep(&mut self.always, always, RELAXED_MOST);
    }

    /// Has everything relaxed for it end. Returns whether anything was.
    pub fn unrelax(&mut self) -> bool {
        let had = !self.relaxed.is_empty() || !self.always.is_empty();
        self.relaxed.clear();
        self.always.clear();
        had
    }
}

/// The IDs of the actions of `app` that clients may call.
fn callable(app: &App) -> impl Iterator<Item = &str> {
    app.actions.list.iter().filter(|action| action.scriptable).map(|action| action.id.0.as_str())
}

/// By what `app` can send data out.
fn sends(app: &App) -> Vec<String> {
    let used = app.actions.list.iter().flat_map(|action| &action.uses);
    let sending = used.map(|used| used.0.as_str()).filter(|used| SENDING.contains(used));
    let mut sends: Vec<String> = sending.map(str::to_owned).collect();
    if app.actions.sends_out {
        sends.push(ANY.to_owned());
    }
    sends.sort();
    sends.dedup();
    sends
}
