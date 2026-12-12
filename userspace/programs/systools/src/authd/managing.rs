// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd does for managed accounts (ADRs 1110 to 1113): it reads and
//! changes their rules, keeps their asks, checks each sign-in against
//! their places and hours, and freezes a person whose hours are over.
//!
//! When a managed person's hours end, authd freezes their resource
//! domain (ADR 0941), so that what they run waits, with nothing closed or
//! lost; more time, or their next window, thaws it. Ten and two minutes
//! before the end, a notification says so; the person cannot thaw
//! themselves, as their sessions hold their domain without the control
//! right (ADR 0630). authd looks again at the next moment that matters to
//! someone signed in, and not at all while no managed person is.
//!
//! A manager who is not root gives their password to change rules or to
//! answer, unless their terminal pane typed it in the last 15 minutes, as
//! for elevate: a person at a manager's open terminal changes nothing.
//! Each change and each answer is in the audit log, and the managed
//! person is told of it, by a notification and at their next sign-in.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use accounts::User;
use accounts::managed::{Installs, MANAGERS_MAX, Place, Preset, RulesChange};
use accounts::request::{self, Answer, InstallCheck};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use super::asks::{self, Ask, Asks, Install, State, What};
use super::managed::{Allowed, Managed, Rules};
use super::{Authd, Files, Notices, Pane, Peer, shown};
use crate::notifyd::{self, Urgency};
use crate::{elevate, util};

/// The minutes before the end of a person's hours at which they are told.
const WARNINGS: [i64; 2] = [10, 2];

/// How long authd waits for a person's threads to stop as it freezes
/// them. Those still in a call then stop when it returns.
const FREEZE_WAIT: Duration = Duration::from_secs(1);

/// What authd did about the time of a managed person with a session.
#[derive(Clone, Copy, Debug, Default)]
struct Time {
    /// The end they were told of, and the fewest minutes they were told.
    told: Option<(i64, i64)>,
    /// Whether their domain is frozen.
    frozen: bool,
    /// While it is, when their hours start again, if a window comes.
    until: Option<i64>,
}

/// The time of the managed people with a session.
#[derive(Debug, Default)]
pub(super) struct Times {
    people: HashMap<u32, Time>,
    /// The people with a domain when authd last looked.
    seen: Vec<u32>,
    /// When to look again, in seconds since 1970.
    next: Option<i64>,
    /// Whether a rule or an answer changed since authd looked.
    changed: bool,
}

impl Times {
    /// Has authd look at everyone's time again at its next turn: their
    /// rules changed.
    pub(super) fn look_again(&mut self) {
        self.changed = true;
    }

    /// The people whose programs are paused past their hours, each with
    /// when their hours start again.
    pub(super) fn frozen(&self) -> impl Iterator<Item = (u32, Option<i64>)> + '_ {
        self.people
            .iter()
            .filter(|(_, time)| time.frozen)
            .map(|(&number, time)| (number, time.until))
    }
}

/// A managed account's rules, as `user rules --json` prints them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RulesShown {
    /// The document's format: 1.
    pub format: u32,
    /// The account.
    pub account: String,
    /// Its managers' names.
    pub managers: Vec<String>,
    /// The preset its rules are, or `custom`.
    pub preset: String,
    /// What it may install: `allowed`, `ask` or `never`.
    pub installs: String,
    /// Where it signs in.
    pub places: Vec<String>,
    /// Its sign-in windows, as `mon-fri 07:00-20:00`; none for any time.
    pub hours: Vec<String>,
    /// The end of the more time a manager gave, in Unix milliseconds.
    pub more_until_ms: Option<i64>,
    /// Until when it may be signed in now, or null when at any time or not
    /// now.
    pub allowed_until_ms: Option<i64>,
    /// When it may sign in next, when it may not now.
    pub next_start_ms: Option<i64>,
    /// Whether its programs are paused for its hours.
    pub frozen: bool,
    /// The IDs of the bundles a manager said yes to.
    pub approved: Vec<String>,
}

/// The asks, as `user asks --json` prints them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AsksShown {
    /// The document's format: 1.
    pub format: u32,
    /// The asks, oldest first.
    pub asks: Vec<AskShown>,
}

/// An ask, as `user asks --json` prints it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AskShown {
    /// Its number, which `user answer` takes.
    pub id: u64,
    /// The account that asked.
    pub account: String,
    /// `install` or `time`.
    pub kind: String,
    /// `waiting`, `yes`, `no` or `lapsed`.
    pub state: String,
    /// When it was asked, in Unix milliseconds.
    pub asked_ms: i64,
    /// When it was answered or lapsed.
    pub answered_ms: Option<i64>,
    /// Who answered it.
    pub by: Option<String>,
    /// The bundle, for an install.
    pub install: Option<InstallShown>,
    /// The minutes, for more time.
    pub minutes: Option<u32>,
}

/// A bundle asked for, as `user asks --json` prints it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct InstallShown {
    /// Its ID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its publisher's name.
    pub publisher: String,
    /// What it asks for.
    pub asks_for: Vec<String>,
    /// Whether it updates a version the person has.
    pub update: bool,
}

/// Seconds since 1970, now.
fn wall_now() -> i64 {
    i64::try_from(util::now_ns() / 1_000_000_000).unwrap_or(i64::MAX)
}

/// The machine's time zone, which hours are in: UTC when it cannot be
/// read, which the log says.
fn zone() -> TimeZone {
    crate::timerd::next::load_zone(None).unwrap_or_else(|why| {
        eprintln!("authd: {why}; sign-in hours are read in UTC");
        TimeZone::UTC
    })
}

/// A moment in words for a person: "20:00 today", "07:00 tomorrow", or
/// "07:00 on Monday".
fn when_words(at: i64, now: i64) -> String {
    let day = |seconds: i64| util::local_time(seconds, "%Y-%m-%d");
    let time = util::local_time(at, "%H:%M");
    if day(at) == day(now) {
        format!("{time} today")
    } else if day(at) == day(now + 24 * 60 * 60) {
        format!("{time} tomorrow")
    } else {
        format!("{time} on {}", util::local_time(at, "%A"))
    }
}

/// Where `place` is, in words after "signs in".
fn place_words(place: Place) -> &'static str {
    match place {
        Place::Screen => "at this machine",
        Place::Ssh => "over SSH",
        Place::Shares => "to the shared folders",
    }
}

/// Sends a notification, from a thread of its own, so that authd waits
/// for no other service: one that is not sent is said in the log.
pub(super) fn notify(title: String, body: String) {
    let sent = std::thread::Builder::new().name("notify".into()).spawn(move || {
        if let Err(fail) = notifyd::send("authd", &title, &body, Urgency::Normal) {
            eprintln!("authd: a notification was not sent: {}", fail.message);
        }
    });
    if let Err(err) = sent {
        eprintln!("authd: a notification was not sent: {err}");
    }
}

/// Adds the notice `text` for each of `names`, for their next sign-in.
fn add_notices(names: &[String], text: &str) {
    let mut notices = Notices::read();
    for name in names {
        notices.add(name, text);
    }
    if let Err(why) = notices.write() {
        eprintln!("authd: {why}");
    }
}

/// The names of the accounts `numbers` names, in order; a number with no
/// account is left out.
fn names(files: &Files, numbers: &[u32]) -> Vec<String> {
    numbers
        .iter()
        .filter_map(|&n| files.users.entries().find(|u| u.uid == n))
        .map(|u| u.name.clone())
        .collect()
}

/// Whether `user` may sign in at `place` now: always when the account is
/// not managed. The refusal says why and what a manager can do. A file of
/// managed accounts that cannot be read refuses no one, so that an
/// administrator can still sign in to mend it; the log says so.
pub(super) fn may_sign_in(user: &User, place: Place) -> Result<(), String> {
    let managed = match Managed::read() {
        Ok(managed) => managed,
        Err(why) => {
            eprintln!("authd: {why}; no sign-in is checked against managed accounts' rules");
            return Ok(());
        }
    };
    let Some(rules) = managed.rules(user.uid) else { return Ok(()) };
    let name = &user.name;
    if !rules.places.has(place) {
        return Err(format!(
            "{name} does not sign in {}: a manager allows it with user rules {name} --places \
             (ACC-109)",
            place_words(place)
        ));
    }
    let now = wall_now();
    match rules.allowed(now, &zone()) {
        Allowed::Always | Allowed::Until(_) => Ok(()),
        Allowed::NotUntil(next) => {
            let from = next.map_or_else(String::new, |at| format!(" from {}", when_words(at, now)));
            Err(format!(
                "{name} may sign in{from}; a manager can give more time with user rules {name} \
                 --more (ACC-109)"
            ))
        }
    }
}

/// Whether `user` is in their hours now: always when the account is not
/// managed, or its rules cannot be read.
pub(super) fn in_hours(user: &User) -> bool {
    let Some(rules) = Managed::read().ok().and_then(|managed| managed.rules(user.uid)) else {
        return true;
    };
    !matches!(rules.allowed(wall_now(), &zone()), Allowed::NotUntil(_))
}

/// The line a managed person with hours is told as they sign in: until
/// when they may stay.
pub(super) fn hours_line(user: &User) -> Option<String> {
    let rules = Managed::read().ok()?.rules(user.uid)?;
    let now = wall_now();
    match rules.allowed(now, &zone()) {
        Allowed::Until(end) => {
            Some(format!("You may use this account until {}.", when_words(end, now)))
        }
        Allowed::Always | Allowed::NotUntil(_) => None,
    }
}

/// Checks the managers named for `account`: one to [`MANAGERS_MAX`]
/// people's accounts, none of them managed or `account` itself; their
/// numbers.
///
/// # Errors
///
/// What is wrong with one of them, in words.
pub(super) fn check_managers(
    files: &Files,
    managed: &Managed,
    account: &str,
    named: &[String],
) -> Result<Vec<u32>, String> {
    if named.len() > MANAGERS_MAX {
        return Err(format!("an account has at most {MANAGERS_MAX} managers (ACC-107)"));
    }
    let mut numbers = Vec::new();
    for name in named {
        let Some(manager) = files.user(name).filter(|u| u.is_person()) else {
            return Err(format!(
                "there is no person's account {} to manage (ACC-107)",
                shown(name)
            ));
        };
        if files.is_guest(manager) {
            return Err(super::guest::NO_MANAGING.into());
        }
        if name == account {
            return Err(format!("{name} cannot manage itself (ACC-107)"));
        }
        if managed.rules(manager.uid).is_some() {
            return Err(format!(
                "{name} is managed itself, and a managed account manages none (ACC-107)"
            ));
        }
        if !numbers.contains(&manager.uid) {
            numbers.push(manager.uid);
        }
    }
    Ok(numbers)
}

/// Why `user` cannot be removed: it is the last manager of another
/// account.
pub(super) fn leaves_unmanaged(
    files: &Files,
    managed: &Managed,
    user: &User,
) -> Result<(), String> {
    for number in managed.managed_by(user.uid) {
        let only = managed.rules(number).is_some_and(|rules| rules.managers == [user.uid]);
        if only {
            let other = names(files, &[number]).pop().unwrap_or_else(|| number.to_string());
            return Err(format!(
                "{} is the only manager of {other}: name another with user set {other} --managers, \
                 or make {other} a Standard account with --not-managed, first (ACC-108)",
                user.name
            ));
        }
    }
    Ok(())
}

/// What `rules` say, for `user rules`.
fn shown_rules(files: &Files, user: &User, rules: &Rules, frozen: bool) -> RulesShown {
    let now = wall_now();
    let (allowed_until, next_start) = match rules.allowed(now, &zone()) {
        Allowed::Always => (None, None),
        Allowed::Until(end) => (Some(end), None),
        Allowed::NotUntil(start) => (None, start),
    };
    let ms = |seconds: i64| seconds.saturating_mul(1000);
    RulesShown {
        format: 1,
        account: user.name.clone(),
        managers: names(files, &rules.managers),
        preset: Preset::of(rules.installs, rules.places, &rules.hours)
            .map_or("custom", Preset::word)
            .into(),
        installs: rules.installs.word().into(),
        places: rules.places.list().map(|place| place.word().to_string()).collect(),
        hours: rules.hours.iter().map(ToString::to_string).collect(),
        more_until_ms: rules.more_until.filter(|&until| until > now).map(ms),
        allowed_until_ms: allowed_until.map(ms),
        next_start_ms: next_start.map(ms),
        frozen,
        approved: rules.approved.iter().map(|(id, _)| id.clone()).collect(),
    }
}

/// An ask, for `user asks`.
fn shown_ask(files: &Files, ask: &Ask) -> AskShown {
    let name = |number: u32| names(files, &[number]).pop().unwrap_or_else(|| number.to_string());
    let (kind, install, minutes) = match &ask.what {
        What::Install { install } => {
            let shown = InstallShown {
                id: install.id.clone(),
                name: install.name.clone(),
                version: install.version.clone(),
                publisher: install.publisher.clone(),
                asks_for: install.asks_for.clone(),
                update: install.update,
            };
            ("install", Some(shown), None)
        }
        What::Time { minutes } => ("time", None, Some(*minutes)),
    };
    let state = match ask.state {
        State::Waiting => "waiting",
        State::Yes => "yes",
        State::No => "no",
        State::Lapsed => "lapsed",
    };
    AskShown {
        id: ask.id,
        account: name(ask.account),
        kind: kind.into(),
        state: state.into(),
        asked_ms: ask.asked.saturating_mul(1000),
        answered_ms: ask.answered.map(|at| at.saturating_mul(1000)),
        by: ask.by.map(name),
        install,
        minutes,
    }
}

/// What an ask asks for, in words: "to install Meander 1.4.0" or "for 30
/// more minutes".
fn ask_words(what: &What) -> String {
    match what {
        What::Install { install } if install.update => {
            format!("to update {} to {}, which asks for more", install.name, install.version)
        }
        What::Install { install } => format!("to install {} {}", install.name, install.version),
        What::Time { minutes } => format!("for {minutes} more minutes"),
    }
}

/// The end of the more time `minutes` gives from `now`: past the end of
/// the hours `now` is in, if it is in them.
fn more_until(rules: &Rules, minutes: u32, now: i64, zone: &TimeZone) -> i64 {
    let from = match rules.allowed(now, zone) {
        Allowed::Until(end) => end,
        Allowed::Always | Allowed::NotUntil(_) => now,
    };
    from.saturating_add(i64::from(minutes) * 60)
}

/// Asks the managers of `peer`'s account for `minutes` more.
pub(super) fn ask_time(files: &Files, minutes: u32, peer: Peer) -> Answer {
    let Some(user) = files.users.entries().find(|u| u.uid == peer.user).cloned() else {
        return Answer::Refused(format!("user {} has no account", peer.user));
    };
    let rules = match Managed::read() {
        Ok(managed) => managed.rules(user.uid),
        Err(why) => return Answer::Refused(why),
    };
    let Some(rules) = rules else {
        return Answer::Refused("only a managed account asks for more time".into());
    };
    if rules.hours.is_empty() {
        return Answer::Refused("you have no sign-in hours, so no time to ask past".into());
    }
    file_ask(files, &user, &rules, What::Time { minutes })
}

/// Files `what` for `user`, whose rules are `rules`, and tells their
/// managers.
fn file_ask(files: &Files, user: &User, rules: &Rules, what: What) -> Answer {
    let mut asks = match Asks::read() {
        Ok(asks) => asks,
        Err(why) => return Answer::Refused(why),
    };
    let wall = wall_now();
    asks.tidy(wall);
    let words = ask_words(&what);
    // Asked again, it is the ask that waits, which its managers were told
    // of: they are not told again.
    let again = asks.waiting_for(user.uid, &what);
    let id = match asks.file(user.uid, what, wall) {
        Ok(id) => id,
        Err(why) => return Answer::Refused(why),
    };
    if let Err(why) = asks.write() {
        return Answer::Refused(why);
    }
    if again.is_some() {
        return Answer::Done(format!("{}{id}", request::ASKED));
    }
    let name = &user.name;
    audit!("{name} ({}) asks {words}: ask {id}", user.uid);
    let managers = names(files, &rules.managers);
    let text = format!("{name} asks {words}: user answer {id} yes, or no (ask {id})");
    add_notices(&managers, &text);
    notify(format!("{name} asks {words}"), format!("Answer with user answer {id} yes, or no."));
    Answer::Done(format!("{}{id}", request::ASKED))
}

/// Whether the person a bundle is to be installed for may install it:
/// bundled's to ask (ADR 1113).
pub(super) fn install_check(files: &Files, check: &InstallCheck, peer: Peer) -> Answer {
    if !peer.is_root() {
        return Answer::Refused("only bundled, which runs as root, asks this".into());
    }
    let Some(user) =
        files.users.entries().find(|u| u.uid == check.number && u.is_person()).cloned()
    else {
        return Answer::Done(request::INSTALL_ALLOWED.into());
    };
    if files.is_guest(&user) {
        return Answer::Refused(super::guest::NO_INSTALLS.into());
    }
    let rules = match Managed::read() {
        Ok(managed) => managed.rules(user.uid),
        Err(why) => return Answer::Refused(why),
    };
    let Some(rules) = rules else { return Answer::Done(request::INSTALL_ALLOWED.into()) };
    match rules.installs {
        Installs::Allowed => Answer::Done(request::INSTALL_ALLOWED.into()),
        Installs::Never => Answer::Refused(format!(
            "{}'s managers do not allow installs on this account (ACC-109)",
            user.name
        )),
        Installs::Ask => {
            let approved =
                rules.approved.iter().any(|(id, key)| *id == check.id && *key == check.key);
            let version = rules
                .approved_versions
                .iter()
                .any(|(id, version)| *id == check.id && *version == check.version);
            if approved && (!check.update || version) {
                return Answer::Done(request::INSTALL_ALLOWED.into());
            }
            let install = Install {
                id: check.id.clone(),
                key: check.key.clone(),
                name: check.name.clone(),
                version: check.version.clone(),
                publisher: check.publisher.clone(),
                asks_for: check.asks_for.clone(),
                update: check.update,
            };
            file_ask(files, &user, &rules, What::Install { install })
        }
    }
}

/// The asks `peer` may see: their own, those of the accounts they
/// manage, and every one for root.
pub(super) fn asks(files: &Files, peer: Peer) -> Answer {
    let (mut asks, managed) = match (Asks::read(), Managed::read()) {
        (Ok(asks), Ok(managed)) => (asks, managed),
        (Err(why), _) | (_, Err(why)) => return Answer::Refused(why),
    };
    if asks.tidy(wall_now())
        && let Err(why) = asks.write()
    {
        eprintln!("authd: {why}");
    }
    let managed_by = managed.managed_by(peer.user);
    let shown: Vec<AskShown> = asks
        .of(|account| peer.is_root() || account == peer.user || managed_by.contains(&account))
        .into_iter()
        .map(|ask| shown_ask(files, ask))
        .collect();
    match serde_json::to_string(&AsksShown { format: 1, asks: shown }) {
        Ok(json) => Answer::Done(json),
        Err(err) => Answer::Refused(format!("cannot write the asks: {err}")),
    }
}

impl Authd {
    /// Checks the password of `peer`, a manager who is not root, as
    /// elevate does: none when their pane typed it in the last 15
    /// minutes. A right one unlocks their pane for 15 minutes.
    fn manager_password(
        &mut self,
        files: &Files,
        password: Option<&[u8]>,
        ask: bool,
        peer: Peer,
        now: Instant,
    ) -> Result<(), (Answer, Instant)> {
        if peer.is_root() {
            return Ok(());
        }
        let Some(manager) = files.users.entries().find(|u| u.uid == peer.user).cloned() else {
            return Err((Answer::Refused(format!("user {} has no account", peer.user)), now));
        };
        let pane = Pane::of(peer);
        let typed = self.authorize(files, &manager, pane.as_ref(), password, ask, peer, now)?;
        if typed && let Some(pane) = pane {
            self.unlocked.insert(pane, now + elevate::UNLOCKED_FOR);
        }
        Ok(())
    }

    /// The rules of `name`, or with `change`, changes them: see
    /// [`Request::Rules`](request::Request::Rules).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn rules(
        &mut self,
        files: &Files,
        name: &str,
        change: Option<&RulesChange>,
        password: Option<&[u8]>,
        ask: bool,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let refused = |why: String| (Answer::Refused(why), now);
        let Some(user) = files.user(name).cloned() else {
            return refused(format!("there is no account {} (ACC-101)", shown(name)));
        };
        let mut managed = match Managed::read() {
            Ok(managed) => managed,
            Err(why) => return refused(why),
        };
        let rules = managed.rules(user.uid);
        if let Some(why) = not_told(name, user.uid, rules.as_ref(), change.is_some(), peer) {
            return refused(why);
        }
        let manages = rules.as_ref().is_some_and(|rules| rules.managers.contains(&peer.user));
        let Some(rules) = rules else {
            return refused(format!(
                "{name} is not managed: user set {name} --managers NAME makes it managed (ACC-106)"
            ));
        };
        let Some(change) = change else {
            let frozen = self.times.people.get(&user.uid).is_some_and(|time| time.frozen);
            let shown = shown_rules(files, &user, &rules, frozen);
            return match serde_json::to_string(&shown) {
                Ok(json) => (Answer::Done(json), now),
                Err(err) => refused(format!("cannot write the rules: {err}")),
            };
        };
        if !(peer.is_root() || manages) {
            return refused(format!("only {name}'s managers, and root, change its rules"));
        }
        if let Err(answer) = self.manager_password(files, password, ask, peer, now) {
            return answer;
        }
        let mut said = managed.change(user.uid, change);
        if let Some(minutes) = change.more {
            let wall = wall_now();
            if minutes == 0 {
                managed.set_more_until(user.uid, None);
                said.push("no more time".into());
            } else {
                let until = more_until(&rules, minutes, wall, &zone());
                managed.set_more_until(user.uid, Some(until));
                said.push(format!("more time until {}", when_words(until, wall)));
            }
        }
        if said.is_empty() {
            return (Answer::Done("nothing changed".into()), now);
        }
        if let Err(why) = managed.write() {
            return refused(why);
        }
        let by = util::user_name(peer.user);
        let said = said.join(", ");
        audit!(
            "changed the rules of {name} ({}): {said}, for process {} (user {})",
            user.uid,
            peer.process,
            peer.user
        );
        let text = format!("{by} changed your rules: {said}.");
        add_notices(std::slice::from_ref(&user.name), &text);
        notify(format!("{by} changed {name}'s rules"), said.clone());
        self.times.changed = true;
        (Answer::Done(said), now)
    }

    /// Answers the ask `id`: root's, or a manager's of the account that
    /// asked.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn answer_ask(
        &mut self,
        files: &Files,
        id: u64,
        yes: bool,
        password: Option<&[u8]>,
        ask: bool,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let refused = |why: String| (Answer::Refused(why), now);
        let (mut asks, mut managed) = match (Asks::read(), Managed::read()) {
            (Ok(asks), Ok(managed)) => (asks, managed),
            (Err(why), _) | (_, Err(why)) => return refused(why),
        };
        let wall = wall_now();
        asks.tidy(wall);
        let Some(account) = asks.get(id).map(|ask| ask.account) else {
            return refused(asks::no_ask(id));
        };
        let Some(rules) = managed.rules(account) else {
            return refused(format!("ask {id} is of an account that is not managed now"));
        };
        if !(peer.is_root() || rules.managers.contains(&peer.user)) {
            return refused(format!("only the asker's managers, and root, answer ask {id}"));
        }
        if let Err(answer) = self.manager_password(files, password, ask, peer, now) {
            return answer;
        }
        let answered = match asks.answer(id, yes, peer.user, wall) {
            Ok(answered) => answered,
            Err(why) => return refused(why),
        };
        if yes {
            match &answered.what {
                What::Install { install } => {
                    let version = install.update.then_some(install.version.as_str());
                    managed.approve(account, &install.id, &install.key, version);
                }
                What::Time { minutes } => {
                    let until = more_until(&rules, *minutes, wall, &zone());
                    managed.set_more_until(account, Some(until));
                }
            }
            if let Err(why) = managed.write() {
                return refused(why);
            }
        }
        if let Err(why) = asks.write() {
            return refused(why);
        }
        self.times.changed = true;
        let by = util::user_name(peer.user);
        let word = if yes { "yes" } else { "no" };
        let words = ask_words(&answered.what);
        audit!(
            "{by} said {word} to ask {id} of account {account}, {words}, for process {}",
            peer.process
        );
        let asker = names(files, &[account]);
        let then = match (&answered.what, yes) {
            (What::Install { .. }, true) => ": install it again",
            _ => "",
        };
        add_notices(&asker, &format!("{by} said {word} to your ask {words}{then}."));
        notify(format!("{by} said {word}"), format!("To the ask {words}{then}."));
        (Answer::Done(format!("said {word} to ask {id}")), now)
    }

    /// Forgets what authd keeps of the managed account `number`, which
    /// was removed, and of it as a manager.
    pub(super) fn forget_managed(&mut self, number: u32) {
        // A file is written only when it changes, so that an account that
        // was never managed leaves none behind.
        let forgotten = Managed::read()
            .and_then(|mut managed| if managed.forget(number) { managed.write() } else { Ok(()) });
        let asks = Asks::read()
            .and_then(|mut asks| if asks.forget(number) { asks.write() } else { Ok(()) });
        for result in [forgotten, asks] {
            if let Err(why) = result {
                eprintln!("authd: {why}");
            }
        }
        self.times.changed = true;
    }

    /// Lapses the waiting asks of `number`, which is no longer managed.
    pub(super) fn lapse_asks(&mut self, number: u32) {
        let lapsed = Asks::read().and_then(|mut asks| {
            if asks.lapse(number, wall_now()) { asks.write() } else { Ok(()) }
        });
        if let Err(why) = lapsed {
            eprintln!("authd: {why}");
        }
        self.times.changed = true;
    }

    /// Freezes, thaws and tells the managed people with a session whose
    /// time came; when to look again, or `None` while no one's time
    /// matters.
    pub(super) fn keep_time(&mut self, now: Instant) -> Option<Instant> {
        let wall = wall_now();
        let seen = self.people.numbers();
        let due = self.times.next.is_some_and(|next| next <= wall);
        if due || self.times.changed || seen != self.times.seen {
            self.times.changed = false;
            self.times.seen = seen;
            self.times.next = self.look_at_time(wall);
        }
        let next = self.times.next?;
        let wait = u64::try_from(next.saturating_sub(wall)).unwrap_or(0);
        Some(now + Duration::from_secs(wait))
    }

    /// [`Authd::keep_time`]'s look, at `wall`: the next moment to look.
    fn look_at_time(&mut self, wall: i64) -> Option<i64> {
        let managed = match Managed::read() {
            Ok(managed) => managed,
            Err(why) => {
                eprintln!("authd: {why}; no one's hours are kept until it can be read");
                return None;
            }
        };
        self.times.people.retain(|number, _| self.times.seen.contains(number));
        let zone = zone();
        let mut next: Option<i64> = None;
        for number in self.times.seen.clone() {
            let allowed = managed.rules(number).map_or(Allowed::Always, |r| r.allowed(wall, &zone));
            if let Some(at) = self.keep_time_of(number, allowed, wall) {
                next = Some(next.map_or(at, |next| next.min(at)));
            }
        }
        next
    }

    /// Does for the person `number` what `allowed` asks at `wall`: when to
    /// look at them again.
    fn keep_time_of(&mut self, number: u32, allowed: Allowed, wall: i64) -> Option<i64> {
        let name = util::user_name(number);
        let mut time = self.times.people.get(&number).copied().unwrap_or_default();
        let may = !matches!(allowed, Allowed::NotUntil(_));
        if time.frozen && may && self.freeze(number, &name, false) {
            (time.frozen, time.until) = (false, None);
            self.tell_thawed(number);
            notify(format!("{name} may go on"), "Programs go on where they were.".into());
        }
        let next = match allowed {
            Allowed::Always => {
                time.told = None;
                None
            }
            Allowed::Until(end) => {
                time.told = time.told.filter(|&(told_end, _)| told_end == end);
                let left = end - wall;
                let due = WARNINGS.iter().copied().filter(|&minutes| left <= minutes * 60).min();
                if let Some(minutes) = due
                    && time.told.is_none_or(|(_, fewest)| minutes < fewest)
                {
                    notify(
                        format!("Time for {name} ends at {}", util::local_time(end, "%H:%M")),
                        "Programs pause then. A manager can give more time: user ask time 30 \
                         asks them."
                            .into(),
                    );
                    time.told = Some((end, minutes));
                }
                let warning =
                    WARNINGS.iter().map(|&minutes| end - minutes * 60).find(|&at| at > wall);
                Some(warning.unwrap_or(end))
            }
            Allowed::NotUntil(start) => {
                if !time.frozen && self.freeze(number, &name, true) {
                    (time.frozen, time.until) = (true, start);
                    self.tell_frozen(number, start);
                    let until = start
                        .map_or_else(String::new, |at| format!(", or at {}", when_words(at, wall)));
                    notify(
                        format!("Time is up for {name}"),
                        format!(
                            "Programs are paused, not closed: they go on when a manager gives \
                             more time{until}."
                        ),
                    );
                }
                // With no next window, look again in an hour, for a change
                // of the clock.
                Some(start.unwrap_or(wall + 60 * 60))
            }
        };
        if time.frozen || time.told.is_some() {
            self.times.people.insert(number, time);
        } else {
            self.times.people.remove(&number);
        }
        next
    }

    /// Freezes or thaws the domain of the person `number`: whether it did.
    fn freeze(&mut self, number: u32, name: &str, frozen: bool) -> bool {
        let wait_ns = u64::try_from(FREEZE_WAIT.as_nanos()).unwrap_or(u64::MAX);
        match self.people.freeze(number, frozen, wait_ns) {
            Ok(()) if frozen => {
                audit!("paused the programs of {name} ({number}): their hours are over");
                true
            }
            Ok(()) => {
                audit!("let the programs of {name} ({number}) go on");
                true
            }
            Err(why) => {
                let what = if frozen { "pause" } else { "let go on" };
                eprintln!("authd: cannot {what} the programs of {name}: {why}");
                false
            }
        }
    }
}

/// Why `peer` is not told of the rules of `name`, account `number`, which
/// has `rules` when it is managed: root, the account and its managers learn
/// whether it is managed, and anyone else has one refusal for an account
/// that is managed and for one that is not.
fn not_told(
    name: &str,
    number: u32,
    rules: Option<&Rules>,
    changes: bool,
    peer: Peer,
) -> Option<String> {
    let manages = rules.is_some_and(|rules| rules.managers.contains(&peer.user));
    if peer.is_root() || peer.user == number || manages {
        return None;
    }
    Some(if changes {
        format!("only {name}'s managers, and root, change its rules")
    } else {
        format!("only {name}, its managers and root read its rules")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use accounts::managed::Window;

    fn rules(hours: &[&str], more_until: Option<i64>) -> Rules {
        Rules {
            managers: vec![1000],
            installs: Installs::Ask,
            places: accounts::managed::Places::DEFAULT,
            hours: hours.iter().map(|text| Window::parse(text).unwrap()).collect(),
            more_until,
            approved: Vec::new(),
            approved_versions: Vec::new(),
        }
    }

    #[test]
    fn more_time_runs_on_from_the_end_of_the_hours() {
        let zone = TimeZone::UTC;
        // Thursday 1970-01-01, 12:00 UTC.
        let noon = 12 * 3600;
        let hours = rules(&["daily 07:00-20:00"], None);
        assert_eq!(more_until(&hours, 30, noon, &zone), 20 * 3600 + 30 * 60);
        let night = 22 * 3600;
        assert_eq!(more_until(&hours, 30, night, &zone), night + 30 * 60);
    }

    #[test]
    fn only_root_the_account_and_its_managers_learn_whether_it_is_managed() {
        let managed = rules(&[], None);
        let peer = |user| Peer { process: 7, user, login: 0 };
        for changes in [false, true] {
            // Account 1001, managed by 1000, and account 1002, not managed.
            for (number, rules) in [(1001, Some(&managed)), (1002, None)] {
                assert_eq!(not_told("sam", number, rules, changes, peer(0)), None);
                assert_eq!(not_told("sam", number, rules, changes, peer(number)), None);
            }
            assert_eq!(not_told("sam", 1001, Some(&managed), changes, peer(1000)), None);
            // Someone else, even 1000 of an account it does not manage, is
            // refused alike whether the account is managed or not.
            let of_managed = not_told("sam", 1001, Some(&managed), changes, peer(1003));
            assert!(of_managed.is_some());
            assert_eq!(not_told("sam", 1002, None, changes, peer(1003)), of_managed);
            assert_eq!(not_told("sam", 1002, None, changes, peer(1000)), of_managed);
        }
    }

    #[test]
    fn asks_say_what_they_ask_for() {
        let install = Install {
            id: "org.example.meander".into(),
            key: "K".into(),
            name: "Meander".into(),
            version: "1.4.0".into(),
            publisher: "Example Games".into(),
            asks_for: Vec::new(),
            update: false,
        };
        assert_eq!(
            ask_words(&What::Install { install: install.clone() }),
            "to install Meander 1.4.0"
        );
        let update = Install { update: true, ..install };
        assert_eq!(
            ask_words(&What::Install { install: update }),
            "to update Meander to 1.4.0, which asks for more"
        );
        assert_eq!(ask_words(&What::Time { minutes: 30 }), "for 30 more minutes");
    }
}
