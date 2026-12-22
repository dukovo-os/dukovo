// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands the web console runs for a person, which admind asks for by
//! a console session or an API token, with the command's three descriptors
//! and the pipe of its signals.
//!
//! - **An administrator's** (`elevate`, ADR 0514) runs as root, as
//!   `elevate COMMAND` does, for an unlocked session, or a token whose
//!   scopes let it change the action's area, of an administrator.
//! - **The person's own** (`run`, ADR 1150) runs as them, with what a shell
//!   of theirs on the console's terminal has, their resource domain among
//!   it, which their worker does not hold and a container of theirs needs.
//!   A locked session runs it too, as it opens a terminal; a token needs
//!   the action's area as for an administrator's.
//!
//! Both run in the person's own resource domain (ADRs 0630 and 0946), both
//! take only commands of the system's and of the bundles installed for
//! everyone, found where `elevate` looks for them and never by the person's
//! `PATH`, and neither takes a shell or an AI client's token or pass
//! (ADR 0690). Each has a line in the audit log when it starts and one when
//! it ends. The request waits for the command's end, and the command is hung
//! up when admind goes.

use std::os::fd::OwnedFd;
use std::time::Instant;

use accounts::console::Elevator;
use accounts::request::{Answer, Mode};

use super::clients;
use super::{
    Authd, Files, Session, TERMINAL, console_command_refusal, find_token, may_change, may_sign_in,
    no, short, shown, unix_now,
};
use crate::{elevate, signin};

/// Whose right a command runs by.
struct Right {
    /// The account.
    name: String,
    /// The audit log's words for it.
    whose: String,
    /// The journal's: the session's tag, or the token's name.
    tag: String,
}

/// The command's input, output and error output, and the pipe of its
/// signals, from the descriptors a client sent.
fn taken(descriptors: Vec<OwnedFd>) -> Option<([OwnedFd; 3], OwnedFd)> {
    let [input, output, errors, relay] = <[OwnedFd; 4]>::try_from(descriptors).ok()?;
    Some(([input, output, errors], relay))
}

impl Authd {
    /// Whose right `by` gives `command`: the session's, which `unlocked`
    /// says must be unlocked, or the token's, when its scopes let it change
    /// the area.
    ///
    /// # Errors
    ///
    /// Why it gives none.
    fn right(
        &self,
        by: &Elevator,
        command: &[Vec<u8>],
        unlocked: bool,
        now: Instant,
    ) -> Result<Right, String> {
        match by {
            Elevator::Session(session) => {
                let live = self.usable(session, now)?;
                if unlocked && live.unlocked.is_none_or(|until| until <= now) {
                    return Err("the session is locked: unlock it to make changes".into());
                }
                Ok(Right {
                    name: live.name.clone(),
                    whose: format!("in the web console session {}", short(session)),
                    tag: session.chars().take(8).collect(),
                })
            }
            // An MCP client's token or pass runs no command, whatever admind
            // asks with it (ADR 0690): its reads go through `client-read`,
            // and what it asks to change runs by an administrator's session.
            Elevator::Token { token, .. } if clients::is_clients(token) => {
                audit!(
                    "refused a command asked with an AI client's token or pass: {}",
                    elevate::shown_command(command)
                );
                Err("ADM-144: an AI client changes nothing by itself: it asks, and an \
                     administrator approves in the console"
                    .into())
            }
            Elevator::Token { token, area } => {
                let given = find_token(token, unix_now())?;
                if !may_change(&given.scopes, area) {
                    let how = if unlocked { " as an administrator" } else { "" };
                    return Err(format!(
                        "the API token \"{}\" may not change {}{how}",
                        given.name,
                        shown(area)
                    ));
                }
                Ok(Right {
                    whose: format!("with the API token \"{}\", for {}", given.name, shown(area)),
                    tag: format!("token {}", given.name),
                    name: given.owner,
                })
            }
        }
    }

    /// `console-elevate`: runs a command as an administrator, as elevate
    /// does (ADR 0219), with the three descriptors and the pipe client `i`
    /// sent. The client then waits for the command's end.
    pub(super) fn console_elevate(
        &mut self,
        i: usize,
        files: &Files,
        by: &Elevator,
        language: &[String],
        command: &[Vec<u8>],
        now: Instant,
    ) -> (Answer, Instant) {
        let Some((descriptors, relay)) = taken(std::mem::take(&mut self.clients[i].descriptors))
        else {
            return no("an elevated command comes with its three descriptors and a pipe", now);
        };
        let Right { name, whose, tag } = match self.right(by, command, true, now) {
            Ok(right) => right,
            Err(why) => return no(why, now),
        };
        let user = match files.user(&name).filter(|u| may_sign_in(files, u).is_ok()) {
            Some(user) if accounts::is_admin(user, &files.groups) => user.clone(),
            _ => {
                audit!(
                    "{name}, not an administrator, asked to elevate {whose}: {}",
                    elevate::shown_command(command)
                );
                return no(format!("{name} is not an administrator, and makes no changes"), now);
            }
        };
        let root = elevate::root_account(files.users.entries().cloned());
        let plan = match elevate::plan(Mode::Command, command, b"/", &root) {
            Ok(plan) => plan,
            Err(why) => return no(why, now),
        };
        if let Some(why) = console_command_refusal(command, &plan.program) {
            audit!("refused {name} a command {whose}: {why}");
            return no(why, now);
        }
        let mut env = elevate::environment(&root, &user, "", language, &plan.shown);
        // For the journal: which session, or which token, ran it.
        env.push(format!("DUKOVO_CONSOLE_SESSION={tag}"));
        let domain = self.people.of(&user);
        let process = match elevate::start(&descriptors, &plan, &env, domain, 0) {
            Ok(process) => process as i32,
            Err(why) => return no(why, now),
        };
        audit!("{name} elevated {whose}: process {process} runs {}", plan.shown);
        let session = Session {
            name,
            terminal: TERMINAL.into(),
            from: String::new(),
            number: user.uid,
            group: user.gid,
            elevated: true,
            remote: false,
            recorded: false,
            job: None,
        };
        self.sessions.insert(process, session);
        self.hold(i, process, Some(relay));
        (Answer::Done(process.to_string()), now)
    }

    /// `console-run`: runs a command as the person themselves, with the
    /// three descriptors and the pipe client `i` sent. The client then waits
    /// for the command's end.
    pub(super) fn console_run(
        &mut self,
        i: usize,
        files: &Files,
        by: &Elevator,
        language: &[String],
        command: &[Vec<u8>],
        now: Instant,
    ) -> (Answer, Instant) {
        let Some((descriptors, relay)) = taken(std::mem::take(&mut self.clients[i].descriptors))
        else {
            return no("a command comes with its three descriptors and a pipe", now);
        };
        let Right { name, whose, tag } = match self.right(by, command, false, now) {
            Ok(right) => right,
            Err(why) => return no(why, now),
        };
        let Some(user) = files.user(&name).cloned() else {
            return no(format!("there is no account {}", shown(&name)), now);
        };
        if let Err(why) = may_sign_in(files, &user) {
            return no(why, now);
        }
        let Some(names) = self.names else {
            return no(
                "authd holds no names capability to run people's commands with: its service file \
                 needs `names = true`",
                now,
            );
        };
        // Found where elevate finds one: a command in the person's own
        // folders is not one the console means.
        let plan = match elevate::plan(Mode::Command, command, b"/", &user) {
            Ok(plan) => plan,
            Err(why) => return no(why, now),
        };
        if let Some(why) = console_command_refusal(command, &plan.program) {
            audit!("refused {name} a command {whose}: {why}");
            return no(why, now);
        }
        let Ok(path) = std::str::from_utf8(&plan.program) else {
            return no("the command's path is not text", now);
        };
        let mut env = signin::web_environment(&user, "", language);
        env.push(format!("DUKOVO_CONSOLE_SESSION={tag}"));
        let groups =
            accounts::other_groups(&user, &files.groups, radix_abi::names::GROUPS_MAX as usize);
        let domain = self.people.of(&user);
        let [input, output, errors] = &descriptors;
        let fds = [input, output, errors];
        let started =
            signin::start_console_run(names, &user, &groups, path, &plan.argv, env, fds, domain);
        let process = match started {
            Ok(process) => process as i32,
            Err(why) => return no(why, now),
        };
        audit!("{name} ran a command of their own {whose}: process {process} runs {}", plan.shown);
        let session = Session {
            name,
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
        (Answer::Done(process.to_string()), now)
    }
}
