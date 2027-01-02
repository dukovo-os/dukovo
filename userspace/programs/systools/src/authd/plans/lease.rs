// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lease of a page (ADR 1272): an administrator says yes once, and what
//! the person changes on that page after it is done without another question.
//!
//! A lease is no right of the program's. Each change is still a plan that the
//! program asks for, one job and one line of the audit log, and it still names
//! the press that led to it, which the window server confirms. The lease only
//! stands in for the question, and only if all of this holds:
//!
//! - the press was in the window that the page was unlocked in;
//! - the program is the process that unlocked it, which authd started in a
//!   domain where nothing else of the person's runs;
//! - every setting of the plan is on the page's list in the sealed image.
//!
//! Anything else is asked about as ever, so a lease refuses nothing.
//!
//! It is the connection it was asked for on, and nothing on a disk: it ends as
//! either side closes that. authd does so five minutes after the last change,
//! as the window server says that the window closed or the session locked, as
//! the window server goes, and as another page is unlocked in its place.

use std::path::Path;
use std::time::{Duration, Instant};

use accounts::request::{PLAN_WHAT_MOST, PLAN_WORDS_MAX, PlanWords};
use file_work::administrator::{Plan, Work};
use file_work::allow::Refused;
use serde::Deserialize;
use sysapi::time::since_start;

use super::super::Client;
use super::super::file_service::{FOR_EVERYONE, quoted};
use super::kinds;
use crate::util;

/// Where the lists of the pages are, in the sealed image.
pub(super) const LISTS: &str = "/system/resources/settings/leases";

/// How long a lease lives after the last change, or the yes.
pub(super) const LASTS: Duration = Duration::from_mins(5);

/// A page, and what its lease lets it change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Page {
    /// Its ID, the name of its list.
    pub id: String,
    /// What it is called, on the prompt.
    name: String,
    /// The keys of the settings that it may change.
    settings: Vec<String>,
}

/// A list, as its file has it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    name: String,
    settings: Vec<String>,
}

impl Page {
    /// The page `id`, by its list in `folder`, which is [`LISTS`] but in
    /// tests. [`Ask::read`](file_work::administrator::Ask::read) has seen
    /// that `id` is no path.
    ///
    /// # Errors
    ///
    /// [`Refused::Unclear`] for a page that has no list, or one with a setting
    /// that there is none of.
    pub(super) fn read(folder: &Path, id: &str) -> Result<Page, Refused> {
        let unclear = |why: String| Refused::Unclear(format!("the page {id}: {why}"));
        let path = folder.join(format!("{id}.toml"));
        let text = std::fs::read_to_string(&path)
            .map_err(|why| unclear(format!("it has no list: {}", util::strip_os_error(&why))))?;
        let List { name, settings } =
            toml::from_str(&text).map_err(|why| unclear(why.message().to_owned()))?;
        if settings.is_empty() {
            return Err(unclear("its list has nothing".into()));
        }
        if let Some(none) = settings.iter().find(|key| kinds::called(key).is_none()) {
            return Err(unclear(format!("there is no setting {none}")));
        }
        Ok(Page { id: id.to_owned(), name, settings })
    }

    /// Whether every part of `plan` is on the page's list.
    fn has(&self, plan: &Plan) -> bool {
        match &plan.work {
            Work::Settings(settings) => {
                !settings.is_empty() && settings.iter().all(|s| self.settings.contains(&s.key))
            }
            Work::Service { .. } => false,
        }
    }

    /// What the person is asked: the page, and all that it can change.
    pub(super) fn words(&self, asker: &str) -> PlanWords {
        PlanWords {
            heading: format!("Change the settings of the page {}?", quoted(&self.name)),
            what: self.lines(),
            places: vec![
                format!("{} asks for it", quoted(asker)),
                "Until you leave the page, or five minutes after the last change".to_owned(),
            ],
            warnings: vec![FOR_EVERYONE.to_owned()],
        }
    }

    /// The names of what it can change, as many on a line of the prompt as
    /// fit.
    fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for called in self.settings.iter().filter_map(|key| kinds::called(key)) {
            match lines.last_mut() {
                Some(line) if self.settings.len() > PLAN_WHAT_MOST => {
                    if line.chars().count() + called.chars().count() + 2 > PLAN_WORDS_MAX {
                        lines.push(called.to_owned());
                    } else {
                        line.push_str(", ");
                        line.push_str(called);
                    }
                }
                _ => lines.push(called.to_owned()),
            }
        }
        lines
    }
}

/// The lease of a page, which its connection holds.
#[derive(Debug)]
pub(in super::super) struct Lease {
    pub(super) page: Page,
    /// The ID of the launcher of the program that has it.
    pub(super) asker: String,
    /// The screen session, and the process of its window server.
    pub(super) screen: u64,
    pub(super) server: u64,
    /// The window, by that server's number.
    pub(super) window: u64,
    /// When it ends, by the clock of [`since_start`]: that only goes on,
    /// whatever the person or the network sets the computer's to, and it goes
    /// on while the computer sleeps, as [`Instant`]'s does not.
    pub(super) over: Duration,
}

impl Lease {
    /// When it ends, for a computer that stays awake: what authd waits for.
    pub(in super::super) fn until(&self) -> Instant {
        Instant::now() + self.over.saturating_sub(since_start())
    }
}

/// A plan that a program asks for, as the lease of a page is held to it.
pub(super) struct Change<'a> {
    pub plan: &'a Plan,
    /// The ID of the program's launcher.
    pub asker: &'a str,
    /// Whether authd started it, and nothing else chose how it runs.
    pub theirs: bool,
    /// The window that the person did it in, as the window server says.
    pub window: Option<u64>,
}

/// Which window server of `clients` answers for the screen session `screen`:
/// its process.
pub(super) fn server_of(clients: &[Client], screen: u64) -> Option<u64> {
    let server = clients.iter().find(|c| c.presses == Some(screen) && !c.done);
    server.map(|server| server.peer.process)
}

/// Whether the lease of client `at` lives at `now` ([`since_start`]): its
/// window server is the one that numbered its window, and its time is not over.
fn lives(clients: &[Client], at: usize, now: Duration) -> Result<(), &'static str> {
    let client = &clients[at];
    let Some(lease) = client.lease.as_ref().filter(|_| !client.done) else {
        return Err("it was given back");
    };
    if server_of(clients, lease.screen) != Some(lease.server) {
        return Err("the window server is gone");
    }
    if lease.over <= now { Err("nothing was changed for five minutes") } else { Ok(()) }
}

/// The lease among `clients` that lets `change`, which client `i` asks for,
/// be done at `now` with no question: which client has it.
pub(super) fn lets(
    clients: &[Client],
    i: usize,
    change: &Change<'_>,
    now: Duration,
) -> Option<usize> {
    let peer = clients[i].peer;
    let window = change.window.filter(|&window| window != 0)?;
    (0..clients.len()).find(|&at| {
        let holder = clients[at].peer;
        let same =
            (holder.process, holder.user, holder.login) == (peer.process, peer.user, peer.login);
        change.theirs
            && same
            && lives(clients, at, now).is_ok()
            && clients[at].lease.as_ref().is_some_and(|lease| {
                lease.window == window && lease.asker == change.asker && lease.page.has(change.plan)
            })
    })
}

/// Does `change`, as [`lets`] says, by a lease, which goes on from `now`: the
/// ID of its page.
pub(super) fn used(
    clients: &mut [Client],
    i: usize,
    change: &Change<'_>,
    now: Duration,
) -> Option<String> {
    let at = lets(clients, i, change, now)?;
    let lease = clients[at].lease.as_mut()?;
    lease.over = now + LASTS;
    Some(lease.page.id.clone())
}

/// Gives client `i` the lease `lease`. One page of a program is unlocked at a
/// time, the one that the person is at, so any other that it has ends.
pub(super) fn begin(clients: &mut [Client], i: usize, lease: Lease) -> &Lease {
    let process = clients[i].peer.process;
    for client in clients.iter_mut().filter(|client| client.peer.process == process) {
        end(client, "another page is unlocked");
    }
    clients[i].lease.insert(lease)
}

/// Ends the lease of `client`, because of `why`: its connection closes.
pub(super) fn end(client: &mut Client, why: &str) {
    let Some(lease) = client.lease.take() else { return };
    client.done = true;
    audit!(
        "the page {} of {}, process {}, is locked again: {why}",
        lease.page.id,
        lease.asker,
        client.peer.process
    );
}

/// Ends the leases of `clients` that live no more at `now`.
pub(super) fn tidy(clients: &mut [Client], now: Duration) {
    for at in 0..clients.len() {
        if clients[at].lease.is_some()
            && let Err(why) = lives(clients, at, now)
        {
            end(&mut clients[at], why);
        }
    }
}

/// The window server `process` says that `window`, or with none each window,
/// is no more to have a lease: whether it is one that is asked what the person
/// does. What is asked on the way to a lease ends too, as its yes would be for
/// a window that is gone, or be found by whoever unlocks the screen.
pub(super) fn left(clients: &mut [Client], window: Option<u64>, process: u64) -> bool {
    let its = |c: &&Client| c.presses.is_some() && !c.done && c.peer.process == process;
    let Some(screen) = clients.iter().find(its).and_then(|server| server.presses) else {
        return false;
    };
    let gone = |of: u64| window.is_none_or(|window| window == of);
    for client in clients.iter_mut() {
        if client.lease.as_ref().is_some_and(|l| l.screen == screen && gone(l.window)) {
            let why = if window.is_some() { "its window closed" } else { "the session locked" };
            end(client, why);
        }
        if let Some(plan) = &mut client.plan
            && plan.screen == Some(screen)
            && plan.is_for_a_page()
            && (window.is_none() || plan.window.is_some_and(gone))
        {
            plan.is_left = true;
        }
    }
    true
}

#[cfg(test)]
mod tests;
