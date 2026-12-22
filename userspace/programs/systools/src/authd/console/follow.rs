// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The web console's follows of the log (ADR 0518) and of containers
//! (ADR 1150). admind opens two pipes and keeps their read ends; authd
//! starts `log --output json --follow --lines 0`, or `containers follow
//! --output json`, with their write ends as its output and its errors, so
//! that following is one command for as long as the page follows, not a
//! read every few seconds.
//!
//! authd writes the command itself from the options it is given, which it
//! checks: admind sends no command, and authd starts nothing but log(1) and
//! containers(1) this way.
//!
//! - **A person's own follow** runs as them. One of the log shows the
//!   records of their own programs, as log(1) at their terminal does (ADR
//!   0252). One of their containers has what a command of theirs has
//!   ([`run`](super::run)), as Podman makes a user namespace of its own to
//!   read their store. It ends when the console session ends.
//! - **A follow of the whole log, or of the machine's containers**, runs as
//!   root, as `elevate log` and `elevate containers` do, for an
//!   administrator whose console session is unlocked now, in their own
//!   resource domain, with an audit line for its start. authd ends it, on
//!   its own clock, when the session locks, its unlock's time runs out, or
//!   it ends: SIGHUP, then SIGKILL 5 seconds later, as for an
//!   administrator's shell.
//!
//! admind ends a follow itself when its page goes, at an hour, when the
//! session starts another of its kind, and when admind stops, by closing
//! the pipes: the command ends at its next write, or once it sees that its
//! reader has gone. authd answers with the process and does not hold the
//! request.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use accounts::console::What;
use accounts::request::{Answer, Mode};

use super::signal_command;
use super::{Authd, Files, NO_SESSION, Session, TERMINAL, may_sign_in, no, short, shown};
use crate::{containers, elevate, log, signin};

/// How long an administrator's follow, hung up, has to end before it is
/// killed.
const KILL_AFTER: Duration = Duration::from_secs(5);

/// The most follows authd keeps at once. admind allows sixteen, and one of
/// each kind for a session; this is authd's own bound, with room for
/// follows that are ending while their sessions start others.
const FOLLOWS_MAX: usize = 32;

/// log(1) and containers(1).
const LOG: &str = "/system/commands/log";
const CONTAINERS: &str = "/system/commands/containers";

/// A follow authd started.
pub(in crate::authd) struct Follow {
    /// Whose.
    name: String,
    /// The console session that asked for it.
    session: String,
    /// What it shows, when it runs as root.
    of_root: Option<&'static str>,
    /// When it was hung up.
    hung_up: Option<Instant>,
    /// Whether it was killed.
    killed: bool,
    /// Whether its process ended.
    reaped: bool,
}

impl Follow {
    /// Whether authd looks at it each second: a follow that runs as root,
    /// which ends within a second of its session's lock, or one that was
    /// hung up, until it is killed or gone.
    pub(super) fn watched(&self) -> bool {
        (self.of_root.is_some() || self.hung_up.is_some()) && !self.killed
    }
}

/// What `what` shows as root, for a refusal and for the audit log.
fn of_root(what: &What) -> &'static str {
    match what {
        What::Log { .. } => "the whole log",
        What::Containers(_) => "the machine's containers",
    }
}

/// The command that follows `what`, as words, its options checked.
fn command(what: &What) -> Result<Vec<Vec<u8>>, String> {
    let words = match what {
        What::Log { filter, .. } => log::console_follow(filter),
        What::Containers(asked) => containers::console::follow(asked),
    };
    words.map(|words| words.into_iter().map(String::into_bytes).collect())
}

/// Why `name`'s follow of `what` is refused, if it is: how many there are
/// first, then the rules of one that runs as root.
pub(super) fn refusal(
    name: &str,
    is_admin: bool,
    what: &What,
    unlocked: bool,
    running: usize,
) -> Option<String> {
    if running >= FOLLOWS_MAX {
        return Some(format!(
            "ADM-134: the console follows {running} logs and containers, as many as it may"
        ));
    }
    if what.elevated() && !is_admin {
        let own = match what {
            What::Log { .. } => "reads the records of their own programs",
            What::Containers(_) => "sees their own containers",
        };
        return Some(format!("ADM-122: {} is not an administrator, and {own}", shown(name)));
    }
    if what.elevated() && !unlocked {
        return Some(format!(
            "ADM-106: the session is locked: unlock it to follow {}",
            of_root(what)
        ));
    }
    None
}

/// Whether `fd` is a pipe.
fn is_pipe(fd: &OwnedFd) -> bool {
    sysapi::dir::stat(fd).is_ok_and(|stat| stat.st_mode & libc::S_IFMT == libc::S_IFIFO)
}

/// Opens /dev/null, for a follow's standard input: it reads none, and
/// Rust's runtime aborts a program whose descriptor 0 is closed and that
/// cannot open it.
fn null() -> Result<OwnedFd, String> {
    File::open("/dev/null")
        .map(OwnedFd::from)
        .map_err(|err| format!("cannot start a follow: /dev/null: {err}"))
}

impl Authd {
    /// `console-follow`: starts the follow of `what` that console session
    /// `session` asks for, on the two pipes client `i` sent. See the
    /// module's comment.
    pub(super) fn console_follow(
        &mut self,
        i: usize,
        files: &Files,
        session: &str,
        what: &What,
        now: Instant,
    ) -> (Answer, Instant) {
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        let [output, errors]: [OwnedFd; 2] = match <[OwnedFd; 2]>::try_from(descriptors) {
            Ok([output, errors]) if is_pipe(&output) && is_pipe(&errors) => [output, errors],
            _ => return no("a follow comes with two pipes, for its output and its errors", now),
        };
        let (name, from, unlocked) = match self.usable(session, now) {
            Ok(live) => {
                (live.name.clone(), live.from.clone(), live.unlocked.is_some_and(|u| u > now))
            }
            Err(why) => return no(why, now),
        };
        let Some(user) = files.user(&name).cloned() else {
            return no(NO_SESSION, now);
        };
        if let Err(why) = may_sign_in(files, &user) {
            return no(why, now);
        }
        let is_admin = accounts::is_admin(&user, &files.groups);
        let running = self.console.follows.values().filter(|follow| !follow.reaped).count();
        let elevated = what.elevated();
        if let Some(why) = refusal(&name, is_admin, what, unlocked, running) {
            if elevated {
                audit!("refused {name} a follow of {} from {}: {why}", of_root(what), shown(&from));
            }
            return no(why, now);
        }
        let command = match command(what) {
            Ok(command) => command,
            Err(why) => return no(format!("ADM-125: {why}"), now),
        };
        let null = match null() {
            Ok(null) => null,
            Err(why) => return no(why, now),
        };
        let domain = self.people.of(&user);
        let started = if elevated {
            let root = elevate::root_account(files.users.entries().cloned());
            elevate::plan(Mode::Command, &command, b"/", &root).and_then(|plan| {
                let mut env = elevate::environment(&root, &user, "", &[], &plan.shown);
                let tag = session.chars().take(8).collect::<String>();
                env.push(format!("DUKOVO_CONSOLE_SESSION={tag}"));
                let process = elevate::start(&[null, output, errors], &plan, &env, domain, 0)?;
                Ok((process, plan.shown))
            })
        } else {
            self.start_own_follow(&user, files, what, &command, [&null, &output, &errors], domain)
                .map(|process| (process, String::new()))
        };
        let process = match started {
            Ok((process, shown_command)) => {
                let process = process as i32;
                if elevated {
                    audit!(
                        "{name} follows {} in the web console session {}: process {process} runs \
                         {shown_command}",
                        of_root(what),
                        short(session)
                    );
                    let elevated = Session {
                        name: name.clone(),
                        terminal: TERMINAL.into(),
                        from: String::new(),
                        number: user.uid,
                        group: user.gid,
                        elevated: true,
                        remote: false,
                        recorded: false,
                        job: None,
                    };
                    self.sessions.insert(process, elevated);
                }
                process
            }
            Err(why) => return no(why, now),
        };
        let follow = Follow {
            name,
            session: session.to_string(),
            of_root: elevated.then(|| of_root(what)),
            hung_up: None,
            killed: false,
            reaped: false,
        };
        self.console.follows.insert(process, follow);
        (Answer::Done(process.to_string()), now)
    }

    /// `console-follow-end`: ends the follow `process` of console session
    /// `session`, which admind no longer reads: SIGHUP at once, and SIGKILL
    /// [`KILL_AFTER`] later if it has not ended. authd, which reaps it,
    /// signals it, so that the number is never another process's.
    pub(super) fn console_follow_end(
        &mut self,
        session: &str,
        process: i32,
        now: Instant,
    ) -> (Answer, Instant) {
        match self.console.follows.get_mut(&process) {
            Some(follow) if follow.session == session && !follow.reaped => {
                if follow.hung_up.is_none() {
                    signal_command(process, libc::SIGHUP);
                    follow.hung_up = Some(now);
                }
                (Answer::Done(String::new()), now)
            }
            _ => no("that follow has ended", now),
        }
    }

    /// Starts `command`, which follows `what`, as `user`, with `fds` as its
    /// 0, 1 and 2, in the domain in slot `domain`.
    fn start_own_follow(
        &self,
        user: &accounts::User,
        files: &Files,
        what: &What,
        command: &[Vec<u8>],
        fds: [&OwnedFd; 3],
        domain: Option<u32>,
    ) -> Result<u64, String> {
        let names = self.names.ok_or(
            "authd holds no names capability to start a follow with: its service file needs \
             `names = true`",
        )?;
        let groups =
            accounts::other_groups(user, &files.groups, radix_abi::names::GROUPS_MAX as usize);
        match what {
            What::Log { .. } => {
                signin::start_console_follow(names, user, &groups, LOG, command, fds, domain)
            }
            What::Containers(_) => {
                let env = signin::web_environment(user, "", &[]);
                signin::start_console_run(
                    names, user, &groups, CONTAINERS, command, env, fds, domain,
                )
            }
        }
    }

    /// Ends the follows whose console session ended, and those that run as
    /// root whose session is no longer unlocked: SIGHUP at once, and
    /// SIGKILL [`KILL_AFTER`] later if it has not ended.
    pub(in crate::authd) fn end_follows(&mut self, now: Instant) {
        let state = &mut self.console;
        let live = &state.live;
        let mut gone = Vec::new();
        for (&process, follow) in &mut state.follows {
            match follow.hung_up {
                None => {
                    let why = match live.get(&follow.session) {
                        None => "the console session ended",
                        Some(_) if follow.of_root.is_none() => continue,
                        Some(session) => match session.unlocked {
                            Some(until) if until > now => continue,
                            Some(_) => "the console's unlock ran out",
                            None => "the console locked",
                        },
                    };
                    signal_command(process, libc::SIGHUP);
                    if let Some(what) = follow.of_root {
                        audit!(
                            "{}'s follow of {what}, process {process}, ended: {why}",
                            follow.name
                        );
                    }
                    follow.hung_up = Some(now);
                }
                Some(at) if now.saturating_duration_since(at) >= KILL_AFTER => {
                    if !follow.killed && !follow.reaped {
                        signal_command(process, libc::SIGKILL);
                        follow.killed = true;
                    }
                    if follow.reaped {
                        gone.push(process);
                    }
                }
                Some(_) => {}
            }
        }
        for process in gone {
            state.follows.remove(&process);
        }
    }
}

impl super::State {
    /// Takes in that the follow `process` ended, if it was one. A follow
    /// that was hung up stays until it is killed or [`KILL_AFTER`] has
    /// passed, so that its number is not signalled once it is another
    /// process's.
    pub(in crate::authd) fn follow_ended(&mut self, process: i32) {
        match self.follows.get_mut(&process) {
            Some(follow) if follow.hung_up.is_some() && !follow.killed => follow.reaped = true,
            Some(_) => {
                self.follows.remove(&process);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use accounts::console::{Containers, Filter, Owner};

    use super::*;

    fn log_of(all: bool) -> What {
        What::Log { all, filter: Filter::default() }
    }

    fn containers_of(owner: Owner) -> What {
        What::Containers(Containers { owner, name: None, stats: true, logs: false, lines: 0 })
    }

    #[test]
    fn what_runs_as_root_is_an_unlocked_administrator_s_and_follows_are_bounded() {
        for own in [log_of(false), containers_of(Owner::Mine)] {
            assert_eq!(refusal("dave", false, &own, false, 0), None);
            assert_eq!(refusal("dave", false, &own, false, FOLLOWS_MAX - 1), None);
            let many = refusal("dave", false, &own, false, FOLLOWS_MAX).unwrap();
            assert!(many.starts_with("ADM-134: "), "{many}");
        }
        for (what, own) in [
            (log_of(true), "reads the records of their own programs"),
            (containers_of(Owner::Machine), "sees their own containers"),
        ] {
            assert_eq!(refusal("chase", true, &what, true, 0), None);
            let person = refusal("dave", false, &what, true, 0).unwrap();
            assert_eq!(person, format!("ADM-122: dave is not an administrator, and {own}"));
            let locked = refusal("chase", true, &what, false, 0).unwrap();
            assert!(locked.starts_with("ADM-106: the session is locked"), "{locked}");
            assert!(locked.ends_with(of_root(&what)), "{locked}");
        }
    }

    #[test]
    fn a_follow_runs_the_command_authd_writes_or_none() {
        let words =
            |what: &What| command(what).map(|words| String::from_utf8(words.join(&b' ')).unwrap());
        assert!(words(&log_of(true)).unwrap().starts_with("log --output json --follow"));
        assert_eq!(
            words(&containers_of(Owner::Machine)).unwrap(),
            "containers follow --stats --output json"
        );
        let odd = Containers {
            owner: Owner::Mine,
            name: Some("--privileged".into()),
            stats: true,
            logs: false,
            lines: 0,
        };
        assert!(command(&What::Containers(odd)).is_err());
    }

    #[test]
    fn a_follow_that_ended_is_forgotten_and_a_hung_up_one_kept_until_it_is_killed() {
        let mut state = super::super::State::default();
        let follow = |elevated: bool, hung_up: Option<Instant>| Follow {
            name: "chase".into(),
            session: "s".into(),
            of_root: elevated.then_some("the whole log"),
            hung_up,
            killed: false,
            reaped: false,
        };
        state.follows.insert(10, follow(false, None));
        state.follows.insert(11, follow(true, Some(Instant::now())));
        assert!(!state.follows[&10].watched());
        assert!(state.follows[&11].watched());
        state.follow_ended(10);
        state.follow_ended(11);
        assert!(!state.follows.contains_key(&10));
        assert!(state.follows[&11].reaped);
        state.follow_ended(12);
    }

    #[test]
    fn a_follow_is_given_pipes() {
        let (read, write) = sysapi::fd::pipe().unwrap();
        assert!(is_pipe(&read) && is_pipe(&write));
        let file = OwnedFd::from(File::open("/dev/null").unwrap());
        assert!(!is_pipe(&file));
    }
}
