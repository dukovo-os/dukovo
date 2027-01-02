// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The SSH agents of the people, ssh-agent-keyring(1), one for each who is
//! signed in and uses it (ADR 0987).
//!
//! authd makes the socket that `SSH_AUTH_SOCK` names in a person's sessions,
//! in a folder of root's, so that no program of theirs takes the agent's
//! place there. It waits on it while no agent runs, starts one at the first
//! connection, and hands it the socket. The agent ends with the person's
//! last session, with the keys that `ssh-add` gave it.
//!
//! An authd that is started again makes new sockets in place of the old
//! ones. An agent that the one before started sees that its socket is gone,
//! and ends.

use std::collections::BTreeMap;
use std::io;
use std::os::unix::net::UnixListener;
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use accounts::request::Answer;
use accounts::{User, rescue};

use super::on_demand::{self, Rests};
use super::{Authd, Files, guest, help};
use crate::{signin, util};

/// The agents, by their people's numbers.
#[derive(Default)]
pub(super) struct SshAgents {
    of: BTreeMap<u32, Agent>,
}

/// The agent of one person.
struct Agent {
    name: String,
    /// Its socket. None after an agent ended, until another is made.
    listener: Option<UnixListener>,
    /// The process that has it, a child of authd's, and since when.
    process: Option<(i32, Instant)>,
    rests: Rests,
}

impl Agent {
    /// It ended, or could not be started, after it ran for `ran`. Whoever
    /// waits at its socket hears that nobody comes, and the next gets
    /// another one: a program of the person's that got hold of this one
    /// could have authd wait there for good.
    fn ended(&mut self, ran: Duration, now: Instant) {
        self.process = None;
        self.listener = None;
        self.rests.ended(ran, now);
    }
}

impl SshAgents {
    /// The sockets that authd waits on, with the people whose they are.
    pub(super) fn waiting(&self) -> Vec<(u32, &UnixListener)> {
        let idle = self.of.iter().filter(|(_, agent)| agent.process.is_none());
        idle.filter_map(|(&uid, agent)| Some((uid, agent.listener.as_ref()?))).collect()
    }
}

impl Authd {
    /// Makes the socket of `user`'s agent, if there is none.
    pub(super) fn open_ssh_agent(&mut self, user: &User) {
        if !user.is_person() || rescue::is_rescue() || self.ssh_agents.of.contains_key(&user.uid) {
            return;
        }
        let path = signin::ssh_agent_socket(user.uid);
        match bind(&path, user) {
            Ok(listener) => {
                let name = user.name.clone();
                let listener = Some(listener);
                let agent = Agent { name, listener, process: None, rests: Rests::default() };
                self.ssh_agents.of.insert(user.uid, agent);
            }
            // They sign in all the same.
            Err(err) => eprintln!("authd: cannot make {path}: {}", util::strip_os_error(&err)),
        }
    }

    /// Starts the agent of the person `uid`, to whose socket a program of
    /// theirs has connected.
    pub(super) fn start_ssh_agent(&mut self, uid: u32, now: Instant) {
        let started = self.started_ssh_agent(uid);
        let Some(agent) = self.ssh_agents.of.get_mut(&uid) else { return };
        match started {
            Ok(process) => {
                eprintln!("authd: started the SSH agent of {}, process {process}", agent.name);
                agent.process = Some((process, now));
            }
            Err(why) => {
                eprintln!("authd: {why}");
                agent.ended(Duration::ZERO, now);
            }
        }
    }

    fn started_ssh_agent(&mut self, uid: u32) -> Result<i32, String> {
        let agent = self.ssh_agents.of.get(&uid);
        let listener = agent.and_then(|agent| agent.listener.as_ref());
        let listener = listener.ok_or("an SSH agent without its socket is not started")?;
        let names = self.names.ok_or("authd holds no names capability to start an agent with")?;
        let files = Files::read()?;
        let user = files.users.entries().find(|user| user.uid == uid);
        let user = user.ok_or_else(|| format!("user {uid}, for an SSH agent, has no account"))?;
        let groups = guest::other_groups(&files, user);
        let domain = self.people.of(user);
        let process = signin::start_ssh_agent(names, user, &groups, listener, domain)?;
        i32::try_from(process).map_err(|_| format!("process {process} has no number for wait"))
    }

    /// Whether `process` is an agent that authd started.
    pub(super) fn is_ssh_agent(&self, process: u64) -> bool {
        let agents = self.ssh_agents.of.values();
        let mut running = agents.filter_map(|agent| agent.process);
        running.any(|(its, _)| u64::try_from(its).is_ok_and(|its| its == process))
    }

    /// Whether the process that ended was an agent of authd's.
    pub(super) fn ssh_agent_ended(
        &mut self,
        process: i32,
        ended: ExitStatus,
        now: Instant,
    ) -> bool {
        let is_it = |agent: &&mut Agent| agent.process.is_some_and(|(its, _)| its == process);
        let Some(agent) = self.ssh_agents.of.values_mut().find(is_it) else { return false };
        // One that nobody needed for a while ends by itself.
        if !ended.success() {
            eprintln!("authd: the SSH agent of {} ended: {ended}", agent.name);
        }
        let since = agent.process.map_or(now, |(_, since)| since);
        agent.ended(now.saturating_duration_since(since), now);
        true
    }

    /// Whether an agent may serve the program `process`: not one in a help
    /// screen, whose helper would sign in elsewhere as the person. An agent
    /// asks this, as it is itself outside of that screen.
    pub(super) fn ssh_agent_serves(&self, process: u64) -> Answer {
        match self.help_of(process) {
            Ok(None) => Answer::Done(String::new()),
            Ok(Some(_)) => Answer::Refused(help::KEYRING_SHUT.into()),
            Err(why) => Answer::Refused(why),
        }
    }

    /// Ends the agents of those with no session left, and makes the sockets
    /// of those whose agent ended. Returns when to come back.
    pub(super) fn keep_ssh_agents(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut later = |at: Instant| next = Some(next.map_or(at, |next| next.min(at)));
        let people = &self.file_services;
        self.ssh_agents.of.retain(|&uid, agent| {
            let path = signin::ssh_agent_socket(uid);
            if !people.has(uid) {
                if let Some((process, _)) = agent.process {
                    // It has nothing to finish, and may have ended just now.
                    let _ = sysapi::process::kill(process, libc::SIGKILL);
                }
                let _ = on_demand::remove_socket(&path);
                return false;
            }
            if let Some(until) = agent.rests.until(now) {
                later(until);
            } else if agent.listener.is_none() {
                match bind_for(uid, &path) {
                    Ok(listener) => agent.listener = Some(listener),
                    Err(err) => {
                        eprintln!("authd: cannot make {path}: {}", util::strip_os_error(&err));
                        later(agent.rests.no_socket(now));
                    }
                }
            }
            true
        });
        next
    }
}

/// The socket at `path` for the account `uid`.
fn bind_for(uid: u32, path: &str) -> io::Result<UnixListener> {
    let files = Files::read().map_err(io::Error::other)?;
    let user = files.users.entries().find(|user| user.uid == uid);
    let user = user.ok_or_else(|| io::Error::other(format!("user {uid} has no account")))?;
    bind(path, user)
}

/// Makes the socket of `user`'s agent at `path`.
fn bind(path: &str, user: &User) -> io::Result<UnixListener> {
    let listener = on_demand::bind(path, user)?;
    // The agent offers a smart card's keys only to programs at the computer,
    // the one that has it started included.
    if let Err(err) = sysapi::lineage::keep(&listener) {
        eprintln!("authd: {path}: {}", util::strip_os_error(&err));
    }
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authd_waits_for_a_connection_while_no_agent_runs() {
        let now = Instant::now();
        let path = std::env::temp_dir().join(format!("authd-ssh-agent-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let agent = Agent {
            name: "alice".into(),
            listener: Some(listener),
            process: None,
            rests: Rests::default(),
        };
        let mut agents = SshAgents { of: [(1000, agent)].into() };
        let waits = |agents: &SshAgents| -> Vec<u32> {
            agents.waiting().iter().map(|(uid, _)| *uid).collect()
        };
        assert_eq!(waits(&agents), [1000]);
        let agent = |agents: &mut SshAgents| agents.of.remove(&1000).unwrap();
        let mut alices = agent(&mut agents);
        alices.process = Some((7, now));
        agents.of.insert(1000, alices);
        assert!(waits(&agents).is_empty());
        // After its end there is another socket first.
        let mut alices = agent(&mut agents);
        alices.ended(Duration::ZERO, now);
        assert!(alices.rests.until(now).is_some());
        agents.of.insert(1000, alices);
        assert!(waits(&agents).is_empty());
    }
}
