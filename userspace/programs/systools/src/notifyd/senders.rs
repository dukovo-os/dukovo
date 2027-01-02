// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who sent a notification, what notifyd takes from them, and who hears
//! what a person answers (ADR 1205).
//!
//! A sender is who the kernel says its connection is of, and for an app in
//! a sandbox the app that bundled says the process belongs to. Nothing a
//! request says changes that.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use notifications::{
    Action, Answer, BODY_MAX, BURST, LABEL_MAX, NAME_MAX, Notification, Progress, ROOT,
    SECONDS_DEFAULT, SECONDS_MAX, Send, TERMINAL_MAX, TITLE_MAX, Urgency, WINDOW, clean,
};
use serde::{Deserialize, Serialize};

/// The most accounts that root addresses one notification to: more than
/// manage any one, and few enough that notifyd keeps a copy for each.
const TO_MAX: usize = 64;

/// The most senders of an account whose last notifications are counted at a
/// time, more than a person's programs are in a few seconds. A program that
/// takes another name for each one is a new sender each time, and uses up
/// its own account's.
const SENDERS_MAX: usize = 64;

/// What an app in a sandbox is called that bundled does not know. It is one
/// sender whatever its processes call themselves, as they may leave the app's
/// lineage: the limits and the person's choice hold for it all the same.
const UNKNOWN_APP: &str = "unknown app";

/// How long an answer waits for the app it is for, which the desktop
/// starts at the press.
const ANSWER_WAIT: Duration = Duration::from_secs(30);

/// The most answers of an account's that wait at a time, for a person who
/// presses faster than apps start; of more, the oldest goes.
const ANSWERS_MAX: usize = 16;

/// Whose notification it is: only they replace it or take it back, and
/// hear what a person answers to it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Owner {
    /// The account.
    pub user: Option<u32>,
    /// What of the account's it is.
    pub kind: Kind,
    /// The app's bundle, or the process's name.
    pub name: String,
}

impl Owner {
    /// Whether it is one of the system's own programs.
    pub fn is_the_system(&self) -> bool {
        self.user == Some(ROOT) && self.kind == Kind::Program
    }
}

/// What a sender is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A program outside every sandbox, by its process's name.
    #[default]
    Program,
    /// An app that bundled knows, by its bundle.
    App,
    /// Programs in a sandbox whose app bundled does not know: one sender,
    /// [`UNKNOWN_APP`], which is shown as a program is.
    Unnamed,
}

/// The app that bundled says a process belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Its bundle's ID.
    pub id: String,
    /// Its manifest asks to send critical notifications.
    pub may_be_critical: bool,
}

/// Who is at the other end of a connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sender {
    /// The process's number, 0 if the kernel did not say.
    pub process: u64,
    /// The process's name.
    pub name: String,
    /// The account it acted for when it connected.
    pub user: Option<u32>,
    /// It is the window server of the account's desktop, as authd started
    /// it: what it sends shows as the system's.
    pub desktop: bool,
    /// It came to the socket of the apps in a sandbox.
    pub sandboxed: bool,
    /// The app it is of, if bundled knows one.
    pub app: Option<App>,
}

impl Sender {
    /// Whose what it sends is.
    pub fn owner(&self) -> Owner {
        let (kind, name) = match &self.app {
            Some(app) => (Kind::App, app.id.as_str()),
            None if self.sandboxed => (Kind::Unnamed, UNKNOWN_APP),
            None => (Kind::Program, self.name.as_str()),
        };
        Owner { user: self.user, kind, name: name.into() }
    }

    /// Whether it speaks for the system: root's own programs do, and an app
    /// that root runs does not.
    pub fn is_the_system(&self) -> bool {
        self.owner().is_the_system()
    }

    /// The notification that `send` asks for, without its number, or why it
    /// is refused.
    ///
    /// # Errors
    ///
    /// The reason, for the sender's programmer.
    pub fn notification(&self, send: &Send, time: String) -> Result<Notification, String> {
        send.check()?;
        let title = clean(&send.title, TITLE_MAX, false);
        if title.is_empty() {
            return Err("a notification needs a title".into());
        }
        if !send.to.is_empty() && self.user != Some(ROOT) {
            return Err("only root addresses a notification to accounts".into());
        }
        if send.actions.iter().any(|action| action.does.is_some()) && !self.is_the_system() {
            return Err("only the system says what the desktop does at a press".into());
        }
        let mut to = send.to.clone();
        to.sort_unstable();
        to.dedup();
        if to.len() > TO_MAX {
            return Err(format!("a notification is addressed to {TO_MAX} accounts at most"));
        }
        let mut user = self.user;
        if user == Some(ROOT) && self.sandboxed {
            // Root's alone, and with no name for its app also of no account:
            // a program of root's would be shown as the system.
            to = vec![ROOT];
            user = self.app.as_ref().and(user);
        }
        let named = |name: &Option<String>, most| {
            name.as_deref().map(|name| clean(name, most, false)).filter(|name| !name.is_empty())
        };
        let may_be_critical =
            self.is_the_system() || self.app.as_ref().is_some_and(|app| app.may_be_critical);
        let urgency = match send.urgency.unwrap_or_default() {
            Urgency::Critical if !may_be_critical => Urgency::Normal,
            urgency => urgency,
        };
        let (mut name, mut app) = (clean(&self.name, NAME_MAX, false), named(&send.app, NAME_MAX));
        if self.owner().kind == Kind::Unnamed {
            (name, app) = (UNKNOWN_APP.into(), app.or(Some(name)));
        }
        Ok(Notification {
            time,
            process: self.process,
            name,
            user,
            bundle: self.app.as_ref().map(|app| app.id.clone()),
            desktop: self.desktop,
            app,
            urgency,
            title,
            body: clean(&send.body, BODY_MAX, true),
            seconds: send.seconds.unwrap_or(SECONDS_DEFAULT).min(SECONDS_MAX),
            timed: send.seconds.is_some(),
            terminal: named(&send.terminal, TERMINAL_MAX),
            to,
            key: send.key.clone(),
            thread: send.thread.clone(),
            kind: send.kind.clone(),
            actions: send.actions.iter().map(button).collect::<Result<_, _>>()?,
            open: send.open.clone(),
            reply: send.reply.as_deref().map(|words| clean(words, LABEL_MAX, false)),
            progress: send.progress.map(|progress| match progress {
                Progress::Percent(percent) => Progress::Percent(percent.min(100)),
                Progress::Unknown => Progress::Unknown,
            }),
            picture: send.picture,
            ..Notification::default()
        })
    }

    /// Whether it hears what is answered to a notification that `owner`'s
    /// process `process` sent: an app each of its own, the system each that
    /// a program of its name sent, and another program its process's.
    pub fn hears(&self, owner: &Owner, process: u64) -> bool {
        let by_name = owner.kind == Kind::App || self.is_the_system();
        self.owner() == *owner && (by_name || self.process == process)
    }
}

/// `action` with its words cut.
fn button(action: &Action) -> Result<Action, String> {
    let label = clean(&action.label, LABEL_MAX, false);
    if label.is_empty() {
        return Err(format!("the button {:?} has no words", action.id));
    }
    Ok(Action { label, ..action.clone() })
}

/// The bundles of `account` that have one of `listeners`, in order.
pub fn listening<'a>(listeners: impl Iterator<Item = &'a Sender>, account: u32) -> Vec<String> {
    let theirs = listeners.filter(|sender| sender.user == Some(account));
    let mut bundles: Vec<String> =
        theirs.filter_map(|sender| sender.app.as_ref()).map(|app| app.id.clone()).collect();
    bundles.sort_unstable();
    bundles.dedup();
    bundles
}

/// What a sender's flood comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// It is taken.
    Yes,
    /// It is refused, and is the first of its flood.
    First,
    /// It is refused.
    No,
}

/// How many notifications each sender sent lately, to refuse a flood.
#[derive(Debug, Default)]
pub struct Limiter {
    sent: HashMap<Owner, Sent>,
}

#[derive(Debug, Default)]
struct Sent {
    times: VecDeque<Instant>,
    /// When one was refused last.
    refused: Option<Instant>,
}

impl Limiter {
    /// Whether `owner` may send one more at `now`; counts it if so. Forgets
    /// those who sent none for a [`WINDOW`].
    pub fn take(&mut self, owner: &Owner, now: Instant) -> Taken {
        let recent = |at: &Instant| now.saturating_duration_since(*at) < WINDOW;
        self.sent.retain(|_, sent| {
            sent.times.back().is_some_and(recent) || sent.refused.as_ref().is_some_and(recent)
        });
        let theirs = self.sent.keys().filter(|other| other.user == owner.user);
        if !self.sent.contains_key(owner) && theirs.count() >= SENDERS_MAX {
            return Taken::No;
        }
        let sent = self.sent.entry(owner.clone()).or_default();
        while sent.times.front().is_some_and(|at| !recent(at)) {
            sent.times.pop_front();
        }
        if sent.times.len() < BURST {
            sent.times.push_back(now);
            return Taken::Yes;
        }
        let first = !sent.refused.replace(now).as_ref().is_some_and(recent);
        if first { Taken::First } else { Taken::No }
    }
}

/// The answers that wait for an app that is being started.
#[derive(Debug, Default)]
pub struct Waiting(VecDeque<(Instant, Owner, Answer)>);

impl Waiting {
    /// Keeps `answer` for `owner`, an app or the system. A program is asked
    /// for by its process, so nothing that starts later is it.
    pub fn keep(&mut self, owner: &Owner, answer: Answer, now: Instant) {
        if owner.kind != Kind::App && !owner.is_the_system() {
            return;
        }
        // Whoever pressed: the system's answers say so.
        let account = |owner: &Owner, answer: &Answer| answer.account.or(owner.user);
        let whose = account(owner, &answer);
        let theirs = |(_, owner, answer): &(_, Owner, Answer)| account(owner, answer) == whose;
        if self.0.iter().filter(|one| theirs(one)).count() == ANSWERS_MAX
            && let Some(oldest) = self.0.iter().position(theirs)
        {
            self.0.remove(oldest);
        }
        self.0.push_back((now + ANSWER_WAIT, owner.clone(), answer));
    }

    /// The answers that waited for `owner`, who listens at `now`.
    pub fn take(&mut self, owner: &Owner, now: Instant) -> Vec<Answer> {
        let mut theirs = Vec::new();
        self.0.retain(|(until, whose, answer)| {
            if whose == owner && *until > now {
                theirs.push(answer.clone());
            }
            whose != owner && *until > now
        });
        theirs
    }
}

#[cfg(test)]
pub(super) mod tests {
    use notifications::{Does, Group};

    use super::*;

    /// A program of the account `user`'s.
    pub fn program(process: u64, name: &str, user: u32) -> Sender {
        Sender { process, name: name.into(), user: Some(user), ..Sender::default() }
    }

    /// The app `id` of the account `user`'s.
    pub fn app(process: u64, id: &str, user: u32) -> Sender {
        let app = Some(App { id: id.into(), may_be_critical: false });
        Sender { app, sandboxed: true, ..program(process, "main", user) }
    }

    fn send(title: &str) -> Send {
        Send { title: title.into(), ..Send::default() }
    }

    fn made(sender: &Sender, send: &Send) -> Notification {
        sender.notification(send, "t".into()).unwrap()
    }

    #[test]
    fn makes_notifications() {
        let asked =
            Send { body: "3 disks\n".into(), app: Some("backup".into()), ..send("Backup done") };
        let note = made(&program(57, "notify-send", 1000), &asked);
        assert_eq!((note.seconds, note.timed, note.urgency), (8, false, Urgency::Normal));
        assert_eq!((note.body.as_str(), note.user), ("3 disks", Some(1000)));
        assert_eq!(note.from(), "notify-send (backup)");
        let long = made(&program(9, "x", 1000), &Send { seconds: Some(3600), ..send("x") });
        assert_eq!((long.seconds, long.timed), (SECONDS_MAX, true));
        let blank = program(9, "x", 1000).notification(&send(" \n "), "t".into());
        assert!(blank.unwrap_err().contains("needs a title"));
        // The kernel did not say the account of it: no line says one.
        let unknown = made(&Sender { name: "unknown".into(), ..Sender::default() }, &send("x"));
        assert!(!serde_json::to_string(&unknown).unwrap().contains("user"));
    }

    #[test]
    fn a_program_s_claimed_name_is_shown_after_its_own() {
        let asked = Send { app: Some("Bank".into()), ..send("Pay now") };
        assert_eq!(made(&program(9, "x", 1000), &asked).from(), "x (Bank)");
        let note = made(&app(9, "org.example.nosy", 1000), &asked);
        assert_eq!(note.from(), "org.example.nosy (Bank)");
        assert_eq!(note.group(), Group::App("org.example.nosy".into()));
        let same = Send { app: Some("x".into()), ..send("y") };
        assert_eq!(made(&program(9, "x", 1000), &same).from(), "x");
    }

    #[test]
    fn an_app_that_nobody_names_is_one_sender_and_owns_nothing_of_a_program_s() {
        let unnamed = |name| Sender { sandboxed: true, ..program(9, name, 1000) };
        let note = made(&unnamed("backup"), &send("x"));
        assert_eq!(note.from(), "unknown app (backup)");
        // Another name makes it no other sender, to the limits or to the
        // person who turned it off.
        let other = made(&unnamed("other"), &send("x"));
        assert_eq!((other.group(), note.group()), (note.group(), other.group()));
        assert_eq!(unnamed("backup").owner(), unnamed("other").owner());
        assert_ne!(note.group(), Group::Program("backup".into()));
        assert_ne!(unnamed("unknown app").owner(), program(9, "unknown app", 1000).owner());
        assert_ne!(app(9, "backup", 1000).owner(), program(9, "backup", 1000).owner());
    }

    #[test]
    fn critical_counts_from_the_system_and_from_an_app_that_may() {
        let asked = Send { urgency: Some(Urgency::Critical), ..send("Battery low") };
        let urgency = |sender: &Sender| made(sender, &asked).urgency;
        assert_eq!(urgency(&program(9, "powerd", ROOT)), Urgency::Critical);
        assert_eq!(urgency(&program(9, "powerd", 1000)), Urgency::Normal);
        let mut alarm = app(9, "org.example.alarm", 1000);
        assert_eq!(urgency(&alarm), Urgency::Normal);
        alarm.app = alarm.app.map(|app| App { may_be_critical: true, ..app });
        assert_eq!(urgency(&alarm), Urgency::Critical);
        // An app that root runs is not the system.
        assert_eq!(urgency(&app(9, "org.example.nosy", ROOT)), Urgency::Normal);
    }

    #[test]
    fn what_the_desktop_itself_sends_shows_as_the_system_s_and_is_the_account_s() {
        let windowd = Sender { desktop: true, ..program(9, "windowd", 1000) };
        let app = Some("Pictures of the screen".into());
        let urgency = Some(Urgency::Critical);
        let note = made(&windowd, &Send { app, urgency, ..send("Picture saved") });
        assert_eq!((note.group(), note.user), (Group::System, Some(1000)));
        assert!(note.is_for(Some(1000)) && !note.is_for(Some(1001)));
        assert_eq!(note.urgency, Urgency::Normal);
        // A program that only has the name is one of the person's own.
        let named = made(&program(9, "windowd", 1000), &send("Picture saved"));
        assert_eq!(named.group(), Group::Program("windowd".into()));
    }

    #[test]
    fn an_app_that_root_runs_does_not_speak_for_the_system() {
        let named = app(9, "org.example.nosy", ROOT);
        let unnamed = Sender { app: None, ..named.clone() };
        for sender in [named, unnamed] {
            for to in [vec![], vec![1000]] {
                let note = made(&sender, &Send { to, ..send("Your password has expired") });
                assert!(note.is_for(Some(ROOT)) && !note.is_for(Some(1000)));
                assert_ne!(note.group(), Group::System);
            }
        }
    }

    #[test]
    fn only_root_addresses_accounts_and_says_what_the_desktop_does() {
        let addressed = Send { to: vec![1001, 1000, 1001], ..send("Time is up for sam") };
        assert_eq!(made(&program(3, "authd", ROOT), &addressed).to, [1000, 1001]);
        assert!(program(57, "claw", 1000).notification(&addressed, "t".into()).is_err());
        let too_many = Send { to: (0..=64).collect(), ..send("x") };
        assert!(program(3, "authd", ROOT).notification(&too_many, "t".into()).is_err());
        let does = Some(Does::UpdateNow);
        let button = Action { id: "now".into(), label: "Restart now".into(), does };
        let asked = Send { actions: vec![button], ..send("3 updates are ready") };
        assert_eq!(made(&program(3, "updated", ROOT), &asked).actions, asked.actions);
        for other in [program(57, "claw", 1000), app(57, "org.example.claw", ROOT)] {
            assert!(other.notification(&asked, "t".into()).is_err());
        }
    }

    #[test]
    fn a_button_s_words_are_cut_and_one_of_unseen_marks_alone_is_refused() {
        let asked = |label: &str| {
            let button = Action { id: "a".into(), label: label.into(), does: None };
            Send { actions: vec![button], reply: Some("r".repeat(90)), ..send("x") }
        };
        let note = made(&program(9, "x", 1000), &asked(&"w".repeat(90)));
        assert_eq!(note.actions[0].label.len(), LABEL_MAX);
        assert_eq!(note.reply.map(|words| words.len()), Some(LABEL_MAX));
        assert!(program(9, "x", 1000).notification(&asked("\u{200b}"), "t".into()).is_err());
        let over = Send { progress: Some(Progress::Percent(250)), ..send("x") };
        let note = made(&program(9, "x", 1000), &over);
        assert_eq!(note.progress, Some(Progress::Percent(100)));
    }

    #[test]
    fn limits_floods() {
        let mut limiter = Limiter::default();
        let start = Instant::now();
        let second = start + Duration::from_secs(1);
        let owner = app(41, "org.example.nosy", 1000).owner();
        for _ in 0..BURST {
            assert_eq!(limiter.take(&owner, start), Taken::Yes);
        }
        assert_eq!(limiter.take(&owner, second), Taken::First);
        assert_eq!(limiter.take(&owner, second), Taken::No);
        // Another process of the app's is the same sender, and the same app
        // of another account's is not.
        let other_process = app(42, "org.example.nosy", 1000).owner();
        assert_eq!(limiter.take(&other_process, second), Taken::No);
        assert_eq!(limiter.take(&app(43, "org.example.nosy", 1001).owner(), second), Taken::Yes);
        // A window later, it may send again.
        assert_eq!(limiter.take(&owner, start + WINDOW), Taken::Yes);
        assert_eq!(limiter.sent[&owner].times.len(), 1);
    }

    #[test]
    fn names_without_end_use_up_the_places_of_their_own_account_alone() {
        let mut limiter = Limiter::default();
        let now = Instant::now();
        for name in 0..2 * SENDERS_MAX {
            limiter.take(&program(1, &name.to_string(), 1000).owner(), now);
        }
        assert_eq!(limiter.sent.len(), SENDERS_MAX);
        assert_eq!(limiter.take(&program(1, "one more", 1000).owner(), now), Taken::No);
        for user in [ROOT, 1001] {
            assert_eq!(limiter.take(&program(2, "backup", user).owner(), now), Taken::Yes);
        }
    }

    #[test]
    fn one_account_s_presses_take_no_other_s_answers() {
        let now = Instant::now();
        let mut waiting = Waiting::default();
        let answer = |id, account| Answer { id, account, ..Answer::default() };
        let updated = program(9, "updated", ROOT).owner();
        let mail = |user| app(9, "org.example.mail", user).owner();
        waiting.keep(&updated, answer(1, Some(1001)), now);
        waiting.keep(&mail(1001), answer(2, None), now);
        for id in 3..60 {
            waiting.keep(&mail(1000), answer(id, None), now);
            waiting.keep(&updated, answer(id, Some(1000)), now);
        }
        assert_eq!(waiting.take(&mail(1001), now), [answer(2, None)]);
        assert_eq!(waiting.take(&updated, now)[0], answer(1, Some(1001)));
        assert!(waiting.0.len() < ANSWERS_MAX);
    }

    #[test]
    fn an_app_hears_its_own_a_program_its_process_s_and_the_system_its_name_s() {
        let hears =
            |listener: &Sender, sender: &Sender| listener.hears(&sender.owner(), sender.process);
        let mail = app(9, "org.example.mail", 1000);
        assert!(hears(&app(10, "org.example.mail", 1000), &mail));
        assert!(!hears(&app(10, "org.example.mail", 1001), &mail));
        assert!(!hears(&app(9, "org.example.nosy", 1000), &mail));
        assert!(!hears(&program(9, "org.example.mail", 1000), &mail));
        let backup = program(9, "backup", 1000);
        assert!(hears(&backup, &backup));
        assert!(!hears(&program(10, "backup", 1000), &backup));
        let updated = program(9, "updated", ROOT);
        assert!(hears(&program(10, "updated", ROOT), &updated));
        assert!(!hears(&program(9, "updated", 1000), &updated));
        assert!(!hears(&Sender { sandboxed: true, ..updated.clone() }, &updated));
    }

    #[test]
    fn an_answer_waits_30_seconds_for_an_app_and_the_system_and_for_no_program() {
        let now = Instant::now();
        let mut waiting = Waiting::default();
        let answer = |id| Answer { id, ..Answer::default() };
        let mail = app(9, "org.example.mail", 1000).owner();
        let updated = program(9, "updated", ROOT).owner();
        let backup = program(9, "backup", 1000).owner();
        for owner in [&mail, &updated, &backup] {
            waiting.keep(owner, answer(1), now);
        }
        waiting.keep(&mail, answer(2), now + Duration::from_secs(20));
        assert!(waiting.take(&backup, now).is_empty());
        assert_eq!(waiting.take(&updated, now + Duration::from_secs(29)), [answer(1)]);
        assert_eq!(waiting.take(&mail, now + ANSWER_WAIT), [answer(2)]);
        assert!(waiting.0.is_empty());
    }

    #[test]
    fn the_apps_that_listen_are_the_account_s_each_once() {
        let listeners = [
            app(9, "org.example.mail", 1000),
            app(10, "org.example.mail", 1000),
            app(11, "org.example.chat", 1000),
            app(12, "org.example.nosy", 1001),
            program(13, "backup", 1000),
        ];
        let bundles = listening(listeners.iter(), 1000);
        assert_eq!(bundles, ["org.example.chat", "org.example.mail"]);
    }
}
