// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a person could sign in (ADR 1363): as authd starts, it starts a
//! session as it would a person's, with a domain, a login session, a view
//! and a shell, and says in [`accounts::SIGN_IN_CHECK`] whether that
//! worked. The health check waits for it (`sysupdate health`), so that an
//! update after which authd runs but nobody can sign in falls back.
//!
//! The session is nobody's: it acts for the user no one is, uses no
//! account and no password, has no terminal, and its shell does nothing
//! but end. No sign-in is recorded for it. Nothing asks for it either:
//! authd does it by itself, once if it works and a few times if not, and
//! there is no request that has it done.

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use accounts::SIGN_IN_CHECK;

use super::{Authd, people};
use crate::signin::{self, Spares};

/// How long the shell may take before a try counts as failed: long, as the
/// first shell of a slow machine's start reads all its files from the disk.
const PATIENCE: Duration = Duration::from_secs(120);

/// How long after a try that failed the next one starts.
const AGAIN: Duration = Duration::from_secs(5);

/// How many tries fail, and how long after the first of them, before the
/// check has failed: what a session needs may only be late.
const TRIES: u32 = 3;
const TRYING: Duration = Duration::from_secs(60);

/// The check, as far as it is.
pub(super) struct Check {
    now: State,
    /// How many tries failed, and when the first did.
    failed: Option<(u32, Instant)>,
}

/// What the check does now.
enum State {
    /// The next try starts then.
    Due(Instant),
    /// The shell runs, with this number, until then at most, in the domain
    /// in these slots, or in authd's.
    Runs(u64, Instant, Option<Spares>),
    /// It is known, or this system does not check.
    Done,
}

impl Check {
    /// A check that starts now; what an authd before this one found is
    /// forgotten.
    pub(super) fn new() -> Check {
        let _ = fs::remove_file(SIGN_IN_CHECK);
        Check { now: State::Due(Instant::now()), failed: None }
    }

    /// None, in Rescue, which answers SSH's sign-ins alone and runs no
    /// health check.
    pub(super) fn none() -> Check {
        Check { now: State::Done, failed: None }
    }
}

/// Whether the check has failed, with `tries` tries that did over the time
/// `over`.
fn given_up(tries: u32, over: Duration) -> bool {
    tries >= TRIES && over >= TRYING
}

impl Authd {
    /// Starts a try when it is due and fails one that takes too long;
    /// returns when to look again.
    pub(super) fn keep_sign_in_check(&mut self, now: Instant) -> Option<Instant> {
        match &self.sign_in_check.now {
            State::Due(at) if *at <= now => match self.start_check() {
                Ok((process, domain)) => {
                    self.sign_in_check.now = State::Runs(process, now + PATIENCE, domain);
                }
                Err(why) => self.check_failed(&why, now),
            },
            State::Runs(process, until, domain) if *until <= now => {
                // What it started ends with its domain.
                if let Some(domain) = domain {
                    people::stop(domain);
                } else if let Ok(process) = i32::try_from(*process) {
                    let _ = sysapi::process::kill(process, libc::SIGKILL);
                }
                let why = format!("its shell did not end within {} seconds", PATIENCE.as_secs());
                self.check_failed(&why, now);
            }
            _ => {}
        }
        match &self.sign_in_check.now {
            State::Due(at) | State::Runs(_, at, _) => Some(*at),
            State::Done => None,
        }
    }

    /// Starts the session: its shell's number and its domain, or none
    /// where a person's would run in authd's too. Every step is one that a
    /// person's sign-in takes.
    fn start_check(&self) -> Result<(u64, Option<Spares>), String> {
        let names = self.names.ok_or("authd holds no names capability")?;
        let domain = people::check_domain();
        let process = signin::start_check(names, domain.as_ref().map(|domain| domain.slot(0)))?;
        Ok((process, domain))
    }

    /// Whether `process`, which `ended`, was the check's.
    pub(super) fn sign_in_check_ended(
        &mut self,
        process: i32,
        ended: ExitStatus,
        now: Instant,
    ) -> bool {
        let State::Runs(number, ..) = &self.sign_in_check.now else { return false };
        if u64::from(process.unsigned_abs()) != *number {
            return false;
        }
        let status = ended.into_raw();
        if status == 0 {
            self.sign_in_check.now = State::Done;
            say(None);
        } else {
            self.check_failed(&format!("its shell ended with status {status:#x}"), now);
        }
        signin::forget_check();
        true
    }

    /// Takes in that a try failed because of `why`: there is another, or
    /// the check has failed.
    fn check_failed(&mut self, why: &str, now: Instant) {
        let (before, first) = self.sign_in_check.failed.unwrap_or((0, now));
        let tries = before + 1;
        self.sign_in_check.failed = Some((tries, first));
        if given_up(tries, now.saturating_duration_since(first)) {
            self.sign_in_check.now = State::Done;
            say(Some(why));
            return;
        }
        if tries == 1 {
            eprintln!("authd: a session cannot be started yet: {why}");
        }
        self.sign_in_check.now = State::Due(now + AGAIN);
    }
}

/// Writes what came of the check, and says a failure in the log.
fn say(failure: Option<&str>) {
    let text = failure.map_or_else(
        || accounts::SIGN_IN_WORKS.to_owned(),
        |why| format!("a session cannot be started: {why}\n"),
    );
    if failure.is_some() {
        eprint!("authd: nobody can sign in: {text}");
    }
    if let Err(why) = super::replace(SIGN_IN_CHECK, &text, 0o644) {
        eprintln!("authd: {why}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_fails_only_after_a_few_tries_and_a_minute() {
        let secs = Duration::from_secs;
        assert!(!given_up(1, secs(0)));
        // One slow try does not use up the time of the next.
        assert!(!given_up(2, secs(125)));
        assert!(!given_up(12, secs(59)));
        assert!(given_up(13, secs(65)));
        assert!(given_up(3, secs(250)));
        // The health check waits longer than the longest check takes.
        assert!((PATIENCE + AGAIN) * TRIES < secs(600));
    }
}
