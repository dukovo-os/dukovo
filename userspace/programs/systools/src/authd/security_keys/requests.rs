// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who may ask for what of the security keys, and from where; what a right
//! and a wrong proof lead to; and where a ticket is taken for a password.

use std::time::Instant;

use accounts::request::Answer;
use accounts::security_keys::{KeyKind, KeyShown, KeyUse, KeysShown, TICKET};
use accounts::signins::{self, Event};
use accounts::{User, shown};

use super::super::console::{self, tell_next_sign_in, unix_now};
use super::super::{Authd, Checked, Files, Pane, Peer, Session, managing, record, screens};
use super::kept::Kept;
use super::tickets::GoodFor;
use super::{Account, Job, New, Outcome, Proving, Refused, check};
use crate::{proc, util};

/// The most keys being asked at once.
const AT_ONCE: usize = 4;

const NOT_HERE: &str =
    "A security key works only for somebody at the computer itself. Use your password";

/// How somebody showed who they are, where a key may stand in for the
/// password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Proof {
    Password,
    Key,
}

impl Proof {
    /// For the audit log.
    pub(in super::super) fn words(self) -> &'static str {
        match self {
            Proof::Password => "password typed",
            Proof::Key => "security key",
        }
    }

    /// What opens the keyring, when `typed` was right: nothing, where it was
    /// a ticket.
    pub(in super::super) fn opens_keyring(self, typed: &[u8]) -> &[u8] {
        match self {
            Proof::Password => typed,
            Proof::Key => &[],
        }
    }
}

/// Whether `session` is one of somebody who is not at the computer: over SSH,
/// or at the web console, whose terminals have an address too.
fn is_away(session: &Session) -> bool {
    session.remote
        || !session.from.is_empty()
        || [console::TERMINAL, console::API].contains(&session.terminal.as_str())
}

/// Whether the session or elevated command `session` is at the computer. An
/// elevated command is where it was elevated: in the screen session of
/// `on_screen`, or in the terminal of a session that is here.
pub(super) fn is_here<'a>(
    mut sessions: impl Iterator<Item = &'a Session>,
    session: &Session,
    on_screen: bool,
) -> bool {
    if !session.elevated {
        return !is_away(session);
    }
    on_screen || sessions.any(|s| !s.elevated && !is_away(s) && s.terminal == session.terminal)
}

/// Whether `peer` is one of the system's programs that ask in the name of
/// whoever stands before them: a console's sign-in and prompts, which run as
/// root, or sessiond, which draws the screens.
fn asks_for_anyone(files: &Files, peer: Peer) -> bool {
    peer.is_root() || screens::is_sessiond(files, peer)
}

/// How far up a process's ancestors are looked at.
const ANCESTORS_MAX: usize = 256;

impl Authd {
    /// Whether `peer` is at the computer itself: sessiond, which draws its
    /// screens; a program of somebody's screen session, or of their session
    /// on a console; or one of root's that was not started from a session far
    /// away, as login and consoled are not.
    fn at_the_computer(&self, files: &Files, peer: Peer) -> bool {
        // Somebody far away drives a help screen.
        if !matches!(self.help_of(peer.process), Ok(None)) {
            return false;
        }
        if screens::is_sessiond(files, peer) {
            return true;
        }
        let on_screen = self.screens.open_number(peer.login).is_some();
        if !peer.is_root() {
            return self.screens.of_login(peer.login, peer.user).is_some()
                || Pane::of(peer).is_some_and(|pane| self.is_console_pane(&pane));
        }
        let mut at = peer.process;
        for _ in 0..ANCESTORS_MAX {
            let session = i32::try_from(at).ok().and_then(|process| self.sessions.get(&process));
            if let Some(session) = session {
                return is_here(self.sessions.values(), session, on_screen);
            }
            match proc::process(at) {
                Ok(process) if process.parent == 0 || process.parent == at => return true,
                Ok(process) => at = process.parent,
                Err(_) => return false,
            }
        }
        false
    }

    /// Whether `pane` is the terminal of a session that its person began on
    /// a console.
    fn is_console_pane(&self, pane: &Pane) -> bool {
        let session =
            i32::try_from(pane.session).ok().and_then(|leader| self.sessions.get(&leader));
        session
            .is_some_and(|s| !s.elevated && s.job.is_none() && !is_away(s) && s.number == pane.user)
    }

    /// `security-keys`: see
    /// [`Request::SecurityKeys`](accounts::request::Request::SecurityKeys).
    pub(in super::super) fn security_keys_of(
        &self,
        files: &Files,
        name: &str,
        peer: Peer,
    ) -> Answer {
        let anyones = asks_for_anyone(files, peer);
        if name.is_empty() && anyones {
            let people = files.users.entries().filter(|user| user.is_person());
            let anyone = self.security_keys.anyone_signs_in(people.map(|user| user.uid));
            return Answer::Done(if anyone { "yes" } else { "no" }.into());
        }
        let user = files.user(name).filter(|user| anyones || user.uid == peer.user);
        let Some(user) = user else {
            return Answer::Refused(format!(
                "only {}, or an administrator inside elevate, sees their security keys",
                shown(name)
            ));
        };
        match Kept::read(&self.security_keys.folder, user.uid) {
            Ok(kept) => {
                let keys = kept.map_or_default(|kept| kept.shown());
                let here = self.at_the_computer(files, peer);
                Answer::Done(KeysShown { here, keys }.words())
            }
            Err(why) => Answer::Refused(why),
        }
    }

    /// The person `name`, whose keys `peer` may change: their own, or root.
    fn key_owner<'a>(files: &'a Files, name: &str, peer: Peer) -> Result<&'a User, String> {
        let user = files.user(name).filter(|user| peer.is_root() || user.uid == peer.user);
        let Some(user) = user else {
            return Err(format!(
                "only {}, or an administrator inside elevate, changes their security keys",
                shown(name)
            ));
        };
        if !user.is_person() {
            return Err(format!("{} is not a person's account", shown(name)));
        }
        Ok(user)
    }

    /// Whether another key may be asked for `peer` now, or why not.
    fn may_ask_key(&self, peer: Peer) -> Result<(), String> {
        let asking = || self.clients.iter().filter(|client| client.proving.is_some());
        // A person's programs count as one, so that none of them keeps the
        // sign-in of others waiting.
        let same = |other: Peer| {
            other.process == peer.process || (!peer.is_root() && other.user == peer.user)
        };
        if asking().any(|client| same(client.peer)) || asking().count() >= AT_ONCE {
            return Err("A security key is being asked already. Finish that first".into());
        }
        Ok(())
    }

    /// `security-key-add`: checks the password, and has the key asked. The
    /// answer comes once it was.
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn security_key_add(
        &mut self,
        i: usize,
        files: &Files,
        name: &str,
        password: &[u8],
        add: &KeyAdd<'_>,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let refused = |why: String| (Answer::Refused(why), now);
        let account = match Self::key_owner(files, name, peer) {
            Ok(user) => Account { name: user.name.clone(), number: user.uid },
            Err(why) => return refused(why),
        };
        if !self.at_the_computer(files, peer) {
            let why = "A key is added at the computer that it is plugged in to, not from far away";
            return refused(why.into());
        }
        if !peer.is_root()
            && let Err(answer) = self.check_password(files, name, password, peer, now)
        {
            return answer;
        }
        let started = self.may_ask_key(peer).and_then(|()| {
            let handle = check::random()?;
            let (label, uses) = (add.label.to_string(), add.uses.to_vec());
            let new = New { kind: add.kind, label, uses, card_key: add.card_key.to_vec(), handle };
            self.security_keys.add(account, new, add.pin, now)
        });
        self.asked_key(i, started, now)
    }

    /// Has client `i` wait for what keysd says to `started`.
    fn asked_key(
        &mut self,
        i: usize,
        started: Result<Proving, String>,
        now: Instant,
    ) -> (Answer, Instant) {
        match started {
            Ok(proving) => {
                self.clients[i].proving = Some(proving);
                (Answer::Done(String::new()), now)
            }
            Err(why) => (Answer::Refused(why), now),
        }
    }

    /// `security-key-remove`.
    pub(in super::super) fn security_key_remove(
        &mut self,
        files: &Files,
        name: &str,
        number: u32,
        peer: Peer,
    ) -> Answer {
        let user = match Self::key_owner(files, name, peer) {
            Ok(user) => user,
            Err(why) => return Answer::Refused(why),
        };
        let account = Account { name: user.name.clone(), number: user.uid };
        let key = match self.security_keys.remove(&account, number) {
            Ok(key) => key,
            Err(why) => return Answer::Refused(why),
        };
        audit!(
            "removed key {number} ({:?}) of {name}, for process {} (user {})",
            key.label,
            peer.process,
            peer.user
        );
        if peer.user != user.uid {
            let notice = format!(
                "An administrator removed your security key \u{201c}{}\u{201d} on {}: it no longer \
                 signs you in.",
                key.label,
                today()
            );
            tell_next_sign_in(name, &notice);
        }
        Answer::Done(key.label)
    }

    /// Why `peer` may not have a key of `user`'s, `name`'s account if there is
    /// one, prove something for `purpose`.
    fn no_proof(
        &self,
        files: &Files,
        name: &str,
        user: Option<&User>,
        purpose: KeyUse,
        peer: Peer,
    ) -> Option<&'static str> {
        if !asks_for_anyone(files, peer) {
            let Some(user) = user.filter(|user| user.uid == peer.user) else {
                return Some("a program asks only the security keys of the user it runs for");
            };
            if purpose != KeyUse::Elevate {
                return Some("only the system's own screens sign people in");
            }
            // A program that had the key blink at any moment would get touches
            // that were meant for something else.
            if self.password_at(user, Pane::of(peer).as_ref(), peer).is_some() {
                return Some("The system's own prompt asks for your security key here");
            }
        }
        if !self.at_the_computer(files, peer) {
            audit!(
                "refused a security key's proof for {} to process {} (user {}): it is not at the \
                 computer",
                shown(name),
                peer.process,
                peer.user
            );
            return Some(NOT_HERE);
        }
        None
    }

    /// `key-proof`: has one of `name`'s keys asked for `purpose`. The answer,
    /// a ticket, comes once it was.
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn key_proof(
        &mut self,
        i: usize,
        files: &Files,
        name: &str,
        purpose: KeyUse,
        pin: &[u8],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let user = files.user(name).filter(|user| user.is_person());
        if let Some(why) = self.no_proof(files, name, user, purpose, peer) {
            return (Answer::Refused(why.into()), now);
        }
        // Refused rather than put off: a key that blinks a minute after
        // somebody asked is touched for something else.
        let wrong = self.wrong.get(&(name.to_string(), peer.source()));
        if let Some(wrong) = wrong.filter(|wrong| wrong.next > now) {
            let seconds = wrong.next.saturating_duration_since(now).as_secs() + 1;
            let why = format!("Too many tries were wrong. Try again in {seconds} seconds");
            return (Answer::Refused(why), now);
        }
        let account = user.map(|user| Account { name: user.name.clone(), number: user.uid });
        // Whether there is such an account does not show at a sign-in.
        let hidden = asks_for_anyone(files, peer) && purpose == KeyUse::SignIn;
        let hidden = hidden.then_some(name);
        let started = self
            .may_ask_key(peer)
            .and_then(|()| self.security_keys.prove(account, hidden, purpose, pin, now));
        self.asked_key(i, started, now)
    }

    /// Goes on with what keysd said for client `i`.
    pub(in super::super) fn key_said(&mut self, i: usize, now: Instant) {
        let client = &mut self.clients[i];
        let (peer, Some(proving)) = (client.peer, &mut client.proving) else { return };
        let Some(answered) = proving.asking.go_on() else { return };
        // The account may have gone, or be another's, since it was asked.
        let account = match &proving.job {
            Job::Add { account, .. } => Some(account),
            Job::Prove { account, .. } => account.as_ref(),
        };
        let files = Files::read();
        let stays = account.is_none_or(|account| {
            let user = files.as_ref().ok().and_then(|files| files.user(&account.name));
            user.is_some_and(|user| user.uid == account.number)
        });
        let name = match (&proving.job, account) {
            (_, Some(account)) => account.name.clone(),
            _ => String::new(),
        };
        let outcome = if stays {
            self.security_keys.answered(proving, answered, unix_now())
        } else {
            Outcome::Refused(Refused::plain("That account changed meanwhile. Try again"))
        };
        let (answer, at) = match outcome {
            Outcome::Asks => return,
            Outcome::Added { account, key } => (key_added(&account, &key, peer), now),
            Outcome::Proved { account, purpose, key } => {
                (self.key_proved(&account, purpose, &key, peer, now), now)
            }
            Outcome::Refused(refused) => self.key_refused(i, &name, refused, peer, now),
        };
        self.clients[i].answer(&answer, at, now);
    }

    /// The ticket for a right proof by `account`'s `key`.
    fn key_proved(
        &mut self,
        account: &Account,
        purpose: KeyUse,
        key: &KeyShown,
        peer: Peer,
        now: Instant,
    ) -> Answer {
        audit!(
            "{} proved who they are with their key {} ({:?}), to {}, for process {} (user {})",
            account.name,
            key.number,
            key.label,
            purpose.word(),
            peer.process,
            peer.user
        );
        let good_for = GoodFor { account: account.number, purpose, asker: peer.user };
        match self.security_keys.tickets.give(good_for, now) {
            Ok(ticket) => Answer::Done(ticket.to_string()),
            Err(why) => Answer::Refused(why),
        }
    }

    /// What client `i` is told of a proof of `name`'s, or a registration,
    /// that is `refused`, and when.
    fn key_refused(
        &mut self,
        i: usize,
        name: &str,
        refused: Refused,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let proof = match &self.clients[i].proving {
            Some(Proving { job: Job::Prove { purpose, .. }, .. }) => Some(*purpose),
            _ => None,
        };
        audit!(
            "a security key of {} did not {}: {}, for process {} (user {})",
            shown(name),
            proof.map_or("register", |_| "prove who they are"),
            refused.why.as_deref().unwrap_or(&refused.words),
            peer.process,
            peer.user
        );
        let mut at = now;
        if refused.counts && proof.is_some() {
            at = self.count_wrong((name.to_string(), peer.source()), now).1;
            if proof == Some(KeyUse::SignIn) {
                let files = Files::read();
                let user = files.as_ref().ok().and_then(|files| files.user(name));
                let terminal = match Pane::of(peer) {
                    Some(pane) => pane.terminal,
                    None => screens::TERMINAL.into(),
                };
                let failed = Event::Failed { name: shown(name), terminal, from: String::new() };
                if let Some(user) = user {
                    record(&signins::of(user.uid), user.gid, 0o640, failed);
                }
            }
        }
        (Answer::Refused(refused.words), at)
    }

    /// Checks `proof`, a password or a ticket, as `name`'s for `purpose`:
    /// where a key may stand in for the password. It answers as
    /// [`Authd::check_password_why`] does.
    pub(in super::super) fn check_proof_why(
        &mut self,
        files: &Files,
        name: &str,
        proof: &[u8],
        purpose: KeyUse,
        peer: Peer,
        now: Instant,
    ) -> Result<Proof, (Answer, Instant, Checked)> {
        let by_key = proof.starts_with(TICKET.as_bytes())
            && files.user(name).is_some_and(|user| {
                let wanted = GoodFor { account: user.uid, purpose, asker: peer.user };
                self.security_keys.tickets.take(proof, wanted, now)
            });
        // What is no ticket may still be a password that looks like one.
        if !by_key {
            self.check_password_why(files, name, proof, peer.source(), peer, now)?;
            return Ok(Proof::Password);
        }
        self.judge(files, name, Ok(true), peer.source(), peer, now).map(|()| Proof::Key)
    }

    /// [`Authd::check_proof_why`], without what a refusal refused.
    pub(in super::super) fn check_proof(
        &mut self,
        files: &Files,
        name: &str,
        proof: &[u8],
        purpose: KeyUse,
        peer: Peer,
        now: Instant,
    ) -> Result<Proof, (Answer, Instant)> {
        self.check_proof_why(files, name, proof, purpose, peer, now)
            .map_err(|(answer, at, _)| (answer, at))
    }

    /// Whether the person numbered `user` signs in with a security key or card
    /// too.
    pub(in super::super) fn signs_in_by_key(&self, user: u32) -> bool {
        self.security_keys.has_one_for(user, KeyUse::SignIn)
    }

    /// Whether the person `name` may elevate with a security key or card.
    pub(in super::super) fn elevates_by_key(&self, name: &str) -> bool {
        let files = Files::read();
        let user = files.as_ref().ok().and_then(|files| files.user(name));
        user.is_some_and(|user| self.security_keys.has_one_for(user.uid, KeyUse::Elevate))
    }

    /// Has a ticket in `typed`, which the trusted prompt `prompter` brought
    /// for a request of `asker`'s, be good for that request.
    pub(in super::super) fn hand_over_ticket(&mut self, typed: &[u8], prompter: Peer, asker: Peer) {
        self.security_keys.tickets.hand_over(typed, prompter.user, asker.user);
    }

    /// What `user`, who signed in by `proof`, is told of their keyring, the
    /// first time that a key left it locked.
    pub(in super::super) fn locked_keyring_line(
        &self,
        user: &User,
        proof: Proof,
    ) -> Option<String> {
        (proof == Proof::Key
            && self.keyring_is_locked(user.uid)
            && self.security_keys.tells_of_keyring(user.uid))
        .then(|| {
            "You signed in with a security key, which does not open your keyring. \
             `keyring unlock` opens it with your password."
                .into()
        })
    }

    /// The same, for somebody at the screen.
    pub(in super::super) fn notify_of_locked_keyring(&self, user: &User, proof: Proof) {
        if let Some(line) = self.locked_keyring_line(user, proof) {
            managing::notify(vec![user.uid], "Your keyring is locked".into(), line);
        }
    }
}

/// The fields of a `security-key-add` that say what is added.
pub(in super::super) struct KeyAdd<'a> {
    pub(in super::super) kind: KeyKind,
    pub(in super::super) label: &'a str,
    pub(in super::super) uses: &'a [KeyUse],
    pub(in super::super) pin: &'a [u8],
    pub(in super::super) card_key: &'a [u8],
}

fn today() -> String {
    util::local_time(unix_now(), "%a %b %e %H:%M %Y")
}

/// The answer to a registration that is done. The person is told of it apart,
/// since a key outlasts the password that added it.
fn key_added(account: &Account, key: &KeyShown, peer: Peer) -> Answer {
    audit!(
        "added key {} ({:?}, a {}) of {} to {}, for process {} (user {})",
        key.number,
        key.label,
        key.kind.word(),
        account.name,
        KeyUse::words(&key.uses),
        peer.process,
        peer.user
    );
    let notice = format!(
        "The security key \u{201c}{}\u{201d} was added to your account on {}. If you did not add \
         it, run `user key remove {}` and change your password.",
        key.label,
        today(),
        key.number
    );
    tell_next_sign_in(&account.name, &notice);
    Answer::Done(key.number.to_string())
}
