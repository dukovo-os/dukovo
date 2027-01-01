// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's permission, allowed from the web console (ADR 1430).
//!
//! bundled(8) asks a person whether an app may have a permission where no
//! program can answer for them: on a console's trusted prompt or the
//! secure screen. A server without a screen has neither, so its web
//! console asks too, and authd takes the place of the prompt: it holds the
//! session, checks who is there, and starts the one program that says yes.
//!
//! - `permission-words` starts [`WORDS`], which prints what the question
//!   says as bundled knows it: the app's name, who signed it, what it may
//!   then do, and the SHA-256 of the signed list of its version. No page
//!   and no program supplies a word of it.
//! - `permission-give` takes a proof that the person is there, for each
//!   yes and even while the session is unlocked, and starts [`GIVE`] with
//!   what they allowed. bundled refuses it if the app's version is another
//!   than the one they read about.
//!
//! authd writes both commands itself, and runs them as root, as bundled
//! answers root alone. Running one by hand gives nothing: bundled asks
//! authd by `permission-proven` whether the process that asks it is the
//! one started for a yes that was proved, for exactly that account, app,
//! permission and version, and authd says so once. A script of root's thus
//! still has to ask a person (ADR 0493).
//!
//! An API token and an AI client have no session, and so no way here. A
//! person allows for their own account; for the machine, which is root's,
//! an administrator does.

use std::collections::HashMap;
use std::time::Instant;

use accounts::User;
use accounts::console::{Allowing, Proof};
use accounts::request::{Answer, Mode};

use super::run::{room, runner, taken};
use super::{
    Authd, Files, For, Peer, Session, TERMINAL, console_command_refusal, no, short, shown,
    tell_next_sign_in, unix_now,
};
use crate::{elevate, util};

/// What authd starts for the words of a question.
pub(crate) const WORDS: &str = "permission-words";

/// What authd starts for a yes that was proved.
pub(crate) const GIVE: &str = "permission-give";

/// The program that runs both.
const PROGRAM: &str = "/system/commands/bundle";

/// A yes that was proved, for the program started to say it.
struct Yes {
    /// Whose permission is given.
    uid: u32,
    allowing: Allowing,
    /// Who allowed it, and from what address.
    name: String,
    from: String,
    /// Whether bundled asked about it already.
    used: bool,
}

/// The yeses whose programs run, by their processes.
#[derive(Default)]
pub(super) struct Yeses(HashMap<i32, Yes>);

impl Yeses {
    /// Who allowed what bundled asks about, if `process` is the program
    /// started for just that. It is so once.
    fn take(&mut self, process: u64, uid: u32, allowing: &Allowing) -> Option<String> {
        let yes = self.0.get_mut(&i32::try_from(process).ok()?)?;
        if yes.used || yes.uid != uid || yes.allowing != *allowing {
            return None;
        }
        yes.used = true;
        Some(yes.name.clone())
    }

    /// Forgets the yes of `process`, which ended: what its person is told
    /// at their next sign-in, if bundled took it. How the program ended
    /// says nothing of that, as whoever sent the yes can hang up on it.
    fn ended(&mut self, process: i32) -> Option<(String, String)> {
        let yes = self.0.remove(&process)?;
        yes.used.then(|| (yes.name.clone(), yes.notice()))
    }
}

impl Yes {
    /// What the person who allowed it is told, in case it was not them.
    fn notice(&self) -> String {
        let Allowing { machine, id, permission, .. } = &self.allowing;
        let (whose, elevate) =
            if *machine { ("the machine", "elevate ") } else { ("your account", "") };
        format!(
            "{id} was allowed {permission} for {whose} in the web console, from {}, on {}. To take \
             it away: {elevate}bundle revoke {id} {permission}",
            self.from,
            util::local_time(unix_now(), "%a %b %e %H:%M %Y")
        )
    }
}

/// Why `id` and `permission` cannot be an app and a permission it is
/// asked about.
fn unfit(id: &str, permission: &str) -> Option<String> {
    if let Err(why) = manifest::bundle::check_full_id(id) {
        return Some(format!("{}: {why}", shown(id)));
    }
    manifest::bundle::permissions::find(permission)
        .is_none()
        .then(|| format!("{} is no permission", shown(permission)))
}

/// Whether `list` is the SHA-256 of a signed list, as bundled writes one.
fn is_list(list: &str) -> bool {
    list.len() == 64 && list.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Why `allowing` cannot be what a person allows: as [`unfit`], or it names
/// no version.
fn unfit_yes(allowing: &Allowing) -> Option<String> {
    unfit(&allowing.id, &allowing.permission).or_else(|| {
        (!is_list(&allowing.list)).then(|| "a yes names the version it is about".into())
    })
}

/// The account that `name` allows a permission for: their own, or root for
/// the `machine`'s access.
///
/// # Errors
///
/// When they may not sign in to the console now, must change their password
/// first, or are not an administrator and ask for the machine's.
fn whom(files: &Files, name: &str, machine: bool) -> Result<(User, u32), String> {
    let user = runner(files, name)?;
    if !machine {
        let uid = user.uid;
        return Ok((user, uid));
    }
    if !accounts::is_admin(&user, &files.groups) {
        return Err(format!("{name} is not an administrator, and makes no changes"));
    }
    Ok((user, 0))
}

impl Authd {
    /// The person of `session`, the account they allow for, and the
    /// address they signed in from.
    fn allower(
        &self,
        files: &Files,
        session: &str,
        machine: bool,
        now: Instant,
    ) -> Result<(User, u32, String), String> {
        let live = self.usable(session, now)?;
        let (user, uid) = whom(files, &live.name, machine)?;
        Ok((user, uid, live.from.clone()))
    }

    /// What a passkey's challenge for `allowing` from `session` is given
    /// for, and whose passkeys may answer it.
    ///
    /// # Errors
    ///
    /// When it names no app, permission or version, or the session may not
    /// allow it.
    pub(super) fn permission_challenge(
        &self,
        files: &Files,
        session: &str,
        allowing: &Allowing,
        now: Instant,
    ) -> Result<(For, String), String> {
        if let Some(why) = unfit_yes(allowing) {
            return Err(why);
        }
        let (user, ..) = self.allower(files, session, allowing.machine, now)?;
        Ok((For::Permission(session.into(), allowing.clone()), user.name))
    }

    /// `console-permission-words`: starts the program that prints what a
    /// permission's question says, with the three descriptors and the pipe
    /// client `i` sent. The client then waits for its end.
    pub(super) fn console_permission_words(
        &mut self,
        i: usize,
        files: &Files,
        session: &str,
        (machine, id, permission): (bool, &str, &str),
        now: Instant,
    ) -> (Answer, Instant) {
        if let Some(why) = unfit(id, permission) {
            return no(why, now);
        }
        let (user, uid, _) = match self.allower(files, session, machine, now) {
            Ok(allower) => allower,
            Err(why) => return no(why, now),
        };
        let command = [PROGRAM, WORDS, &uid.to_string(), id, permission];
        match self.permission_started(i, files, &user, &command) {
            Ok(process) => (Answer::Done(process.to_string()), now),
            Err(why) => no(why, now),
        }
    }

    /// `console-permission-give`: checks that the session's person is
    /// there, by `proof`, and starts the program that has bundled keep
    /// their yes, with the three descriptors and the pipe client `i` sent.
    /// The client then waits for its end.
    #[allow(clippy::too_many_arguments, reason = "a request's parts and who asks it")]
    pub(super) fn console_permission_give(
        &mut self,
        i: usize,
        files: &Files,
        session: &str,
        allowing: &Allowing,
        proof: &Proof,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let Allowing { machine, id, permission, list } = allowing;
        if let Some(why) = unfit_yes(allowing) {
            return no(why, now);
        }
        let (user, uid, from) = match self.allower(files, session, *machine, now) {
            Ok(allower) => allower,
            Err(why) => return no(why, now),
        };
        // Before the proof, which a code or a passkey gives only once.
        if let Err(why) = room(self.sessions.values()) {
            return no(why, now);
        }
        let purpose = For::Permission(session.into(), allowing.clone());
        let how = match self.proved(files, (&user.name, &from), &purpose, proof, peer, now) {
            Ok(how) => how,
            Err(refused) => return refused,
        };
        let command = [PROGRAM, GIVE, &uid.to_string(), id, permission, list];
        let process = match self.permission_started(i, files, &user, &command) {
            Ok(process) => process,
            Err(why) => return no(why, now),
        };
        // bundled logs whether it kept the yes.
        audit!(
            "{} proved a yes to {id} {permission} for user {uid} in the web console session {}, \
             from {} ({how}): process {process}",
            user.name,
            short(session),
            shown(&from)
        );
        let yes = Yes { uid, allowing: allowing.clone(), name: user.name, from, used: false };
        self.console.yeses.0.insert(process, yes);
        (Answer::Done(process.to_string()), now)
    }

    /// `console-permission-proven`: whether `process` was started for a
    /// yes to just this, which it then has used: who allowed it.
    pub(super) fn console_permission_proven(
        &mut self,
        process: u64,
        uid: u32,
        allowing: &Allowing,
        now: Instant,
    ) -> (Answer, Instant) {
        if let Some(name) = self.console.yeses.take(process, uid, allowing) {
            return (Answer::Done(name), now);
        }
        audit!(
            "refused process {process} a yes to {} for user {uid}: nobody proved it",
            shown(&allowing.id)
        );
        no("nobody allowed this in the web console", now)
    }

    /// Takes in that `process` ended, if it was started for a yes: its
    /// person is told of one that bundled took at their next sign-in.
    pub(in crate::authd) fn permission_ended(&mut self, process: i32) {
        if let Some((name, notice)) = self.console.yeses.ended(process) {
            tell_next_sign_in(&name, &notice);
        }
    }

    /// Starts `command`, which authd wrote, as root and in `user`'s
    /// resource domain, counted among people's own commands: its process.
    fn permission_started(
        &mut self,
        i: usize,
        files: &Files,
        user: &User,
        command: &[&str],
    ) -> Result<i32, String> {
        let (descriptors, relay) = taken(std::mem::take(&mut self.clients[i].descriptors))
            .ok_or("a permission's question comes with its three descriptors and a pipe")?;
        room(self.sessions.values())?;
        let command: Vec<Vec<u8>> = command.iter().map(|word| word.as_bytes().to_vec()).collect();
        let root = elevate::root_account(files.users.entries().cloned());
        let plan = elevate::plan(Mode::Command, &command, b"/", &root)?;
        if let Some(why) = console_command_refusal(&command, &plan.program) {
            return Err(why);
        }
        let env = elevate::environment(&root, user, "", &[], &plan.shown);
        let domain = self.people.of(user);
        let process = elevate::start(&descriptors, &plan, &env, domain, 0)? as i32;
        let session = Session {
            name: user.name.clone(),
            terminal: TERMINAL.into(),
            from: String::new(),
            number: user.uid,
            group: user.gid,
            elevated: false,
            remote: false,
            recorded: false,
            job: Some(plan.shown),
        };
        self.sessions.insert(process, session);
        self.hold(i, process, Some(relay));
        Ok(process)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authd::console::Challenge;
    use crate::authd::console::run::tests::files;

    fn allowing(machine: bool) -> Allowing {
        Allowing {
            machine,
            id: "io.podman.podman".into(),
            permission: "runs-with-your-access".into(),
            list: "b5".repeat(32),
        }
    }

    fn yeses(machine: bool) -> Yeses {
        let yes = Yes {
            uid: if machine { 0 } else { 1000 },
            allowing: allowing(machine),
            name: "alice".into(),
            from: "192.0.2.7".into(),
            used: false,
        };
        Yeses(HashMap::from([(40, yes)]))
    }

    #[test]
    fn a_yes_is_its_own_programs_for_just_what_was_allowed_and_once() {
        let mut yeses = yeses(false);
        let asked = allowing(false);
        // Another process, account, app, permission, version, and whose.
        assert_eq!(yeses.take(41, 1000, &asked), None);
        assert_eq!(yeses.take(u64::MAX, 1000, &asked), None);
        assert_eq!(yeses.take(40, 0, &asked), None);
        for other in [
            Allowing { id: "io.podman.other".into(), ..asked.clone() },
            Allowing { permission: "network.listen".into(), ..asked.clone() },
            Allowing { list: "b6".repeat(32), ..asked.clone() },
            allowing(true),
        ] {
            assert_eq!(yeses.take(40, 1000, &other), None, "{other:?}");
        }
        assert_eq!(yeses.take(40, 1000, &asked), Some("alice".into()));
        assert_eq!(yeses.take(40, 1000, &asked), None);
    }

    #[test]
    fn a_person_is_told_of_a_yes_that_bundled_took_and_of_no_other() {
        // bundled refused it, or its program ended first.
        let mut refused = yeses(false);
        assert_eq!(refused.ended(40), None);
        assert!(refused.0.is_empty());

        let mut kept = yeses(true);
        kept.take(40, 0, &allowing(true)).unwrap();
        assert_eq!(kept.ended(41), None);
        let (name, notice) = kept.ended(40).unwrap();
        assert_eq!(name, "alice");
        assert!(notice.contains("for the machine in the web console, from 192.0.2.7"), "{notice}");
        let end = ": elevate bundle revoke io.podman.podman runs-with-your-access";
        assert!(notice.ends_with(end), "{notice}");
    }

    #[test]
    fn the_machines_access_is_an_administrators_to_give() {
        let files = files(false);
        assert_eq!(whom(&files, "alice", true).map(|(_, uid)| uid), Ok(0));
        assert_eq!(whom(&files, "alice", false).map(|(_, uid)| uid), Ok(1000));
        assert_eq!(whom(&files, "bob", false).map(|(_, uid)| uid), Ok(1001));
        assert!(whom(&files, "bob", true).unwrap_err().contains("not an administrator"));
        // carol may not use the console, and bob here changes his password
        // first.
        assert!(whom(&files, "carol", false).is_err());
        assert!(whom(&super::super::run::tests::files(true), "bob", false).is_err());
    }

    #[test]
    fn a_passkey_proves_only_the_yes_it_was_asked_for() {
        let yes = |session: &str, allowing| For::Permission(session.into(), allowing);
        let asked = allowing(false);
        let this = yes("s1", asked.clone());
        let given_for = |purpose| Challenge {
            purpose,
            relying_party: "admin.example.org".into(),
            process: 10,
            given: Instant::now(),
        };
        assert!(given_for(this.clone()).answers(&this, "admin.example.org"));
        assert!(!given_for(this.clone()).answers(&this, "other.example.org"));
        for other in [
            For::Unlock("s1".into()),
            For::Adding("alice".into()),
            For::Alone("192.0.2.7".into()),
            yes("s2", asked.clone()),
            yes("s1", allowing(true)),
            yes("s1", Allowing { list: "b6".repeat(32), ..asked.clone() }),
            yes("s1", Allowing { id: "io.podman.other".into(), ..asked.clone() }),
            yes("s1", Allowing { permission: "network.listen".into(), ..asked }),
        ] {
            assert!(!given_for(other.clone()).answers(&this, "admin.example.org"), "{other:?}");
            assert!(!given_for(this.clone()).answers(&other, "admin.example.org"), "{other:?}");
        }
    }

    #[test]
    fn only_an_app_and_a_permission_that_can_be_are_asked_about() {
        assert_eq!(unfit("io.podman.podman", "runs-with-your-access"), None);
        assert_eq!(unfit("org.nodejs.node@24", "runs-with-your-access"), None);
        for id in ["podman", "", "--help", "io.podman.podman extra", "../io.podman"] {
            assert!(unfit(id, "runs-with-your-access").is_some(), "{id}");
        }
        assert!(unfit("io.podman.podman", "everything").is_some());
        assert!(is_list(&"b5".repeat(32)));
        for list in ["", "b5", &"B5".repeat(32), &"g5".repeat(32), &"b5".repeat(33)] {
            assert!(!is_list(list), "{list}");
            assert!(unfit_yes(&Allowing { list: list.into(), ..allowing(false) }).is_some());
        }
    }
}
