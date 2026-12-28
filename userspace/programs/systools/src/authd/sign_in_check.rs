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
//! but end. No sign-in is recorded for it. Nothing asks for
//! it either: authd does it by itself, once if it works, and there is no
//! request that has it done.

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use accounts::SIGN_IN_CHECK;

use super::{Authd, people};
use crate::signin::{self, Spares};

/// How long the shell may take before the check counts as failed.
const PATIENCE: Duration = Duration::from_secs(60);

/// How long after a check that failed the next one starts.
const AGAIN: Duration = Duration::from_secs(5);

/// The check, as far as it is.
pub(super) enum Check {
    /// The next one starts then.
    Due(Instant),
    /// The shell runs, with this number, until then at most, in the domain
    /// in these slots.
    Runs(u64, Instant, Spares),
    /// It worked, or this system does not check.
    Done,
}

impl Authd {
    /// Starts the check when it is due and fails one that takes too long;
    /// returns when to look again.
    pub(super) fn keep_sign_in_check(&mut self, now: Instant) -> Option<Instant> {
        match &self.sign_in_check {
            Check::Due(at) if *at <= now => match self.start_check() {
                Ok((process, domain)) => {
                    self.sign_in_check = Check::Runs(process, now + PATIENCE, domain);
                }
                Err(why) => self.check_failed(&why, now),
            },
            Check::Runs(_, until, domain) if *until <= now => {
                // What it left is ended with its domain.
                people::stop(domain);
                let why = format!("its shell did not end within {} seconds", PATIENCE.as_secs());
                self.check_failed(&why, now);
            }
            _ => {}
        }
        match &self.sign_in_check {
            Check::Due(at) | Check::Runs(_, at, _) => Some(*at),
            Check::Done => None,
        }
    }

    /// Starts the session: its shell's number and its domain. Every step
    /// is one that a person's sign-in takes, and none is passed over: a
    /// person's session may do without a domain of its own, but not on a
    /// system that works.
    fn start_check(&self) -> Result<(u64, Spares), String> {
        let names = self.names.ok_or("authd holds no names capability")?;
        let domain = people::check_domain()?;
        let process = signin::start_check(names, domain.slot(0))?;
        Ok((process, domain))
    }

    /// Whether `process`, which `ended`, was the check's.
    pub(super) fn sign_in_check_ended(
        &mut self,
        process: i32,
        ended: ExitStatus,
        now: Instant,
    ) -> bool {
        let Check::Runs(number, ..) = &self.sign_in_check else { return false };
        if u64::from(process.unsigned_abs()) != *number {
            return false;
        }
        let status = ended.into_raw();
        if status == 0 {
            self.sign_in_check = Check::Done;
            say(None);
        } else {
            self.check_failed(&format!("its shell ended with status {status:#x}"), now);
        }
        signin::forget_check();
        true
    }

    /// Takes in that the check failed because of `why`: it is said, and
    /// tried again.
    fn check_failed(&mut self, why: &str, now: Instant) {
        self.sign_in_check = Check::Due(now + AGAIN);
        say(Some(why));
    }
}

/// Writes what came of the check, and says a failure in the log once.
fn say(failure: Option<&str>) {
    let text = failure.map_or_else(
        || accounts::SIGN_IN_WORKS.to_owned(),
        |why| format!("a session cannot be started: {why}\n"),
    );
    if fs::read_to_string(SIGN_IN_CHECK).is_ok_and(|said| said == text) {
        return;
    }
    if failure.is_some() {
        eprint!("authd: nobody can sign in: {text}");
    }
    if let Err(why) = super::replace(SIGN_IN_CHECK, &text, 0o644) {
        eprintln!("authd: {why}");
    }
}
