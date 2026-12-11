// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The password policy (ADR 1116), which authd applies to every new
//! password it is given: an account's first, a change of one's own or of
//! another's, and a reset from the startup-trouble menu.
//!
//! The policy is off while [`POLICY`] is not there, and authd then takes
//! any password. A policy that cannot be read refuses every new password,
//! with why, until an administrator mends or removes it: a setting meant
//! to keep weak passwords out does not let them in when it breaks. The
//! startup-trouble menu's reset is the one exception, as recovery waits on
//! nothing: it passes over a policy it cannot read, and the log says so. A
//! list of common passwords that is not there is said once in the log, and
//! the policy's other rules still hold.

use std::fs;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use accounts::policy::{COMMON, Common, POLICY, Policy};
use accounts::request::Answer;

use super::{Peer, replace};
use crate::util;

/// Whether a missing or unreadable list of common passwords was said in
/// the log.
static SAID: AtomicBool = AtomicBool::new(false);

/// The policy, `None` when it is off.
///
/// # Errors
///
/// If it is there and cannot be read.
pub(super) fn read() -> Result<Option<Policy>, String> {
    let text = match fs::read_to_string(POLICY) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(format!(
                "cannot read the password policy, {POLICY}: {}",
                util::strip_os_error(&err)
            ));
        }
    };
    let (policy, unread) = Policy::parse(&text);
    for line in unread {
        eprintln!("authd: {POLICY}: {line:?} cannot be read, and its rule is the default");
    }
    Ok(Some(policy))
}

/// Why the policy refuses `password` as the new one of the account
/// `name`, if it does.
pub(super) fn refusal(name: &str, password: &[u8]) -> Option<String> {
    let policy = match read() {
        Ok(policy) => policy?,
        Err(why) => return Some(format!("{why}; no password is set until it can be")),
    };
    refusal_by(&policy, name, password)
}

/// Why the policy refuses `password` as the new one of the account
/// `name` in a reset from the startup-trouble menu, if it does: as
/// [`refusal`], but a policy that cannot be read refuses nothing.
pub(super) fn recovery_refusal(name: &str, password: &[u8]) -> Option<String> {
    let policy = match read() {
        Ok(policy) => policy?,
        Err(why) => {
            eprintln!("authd: {why}; the reset of {name}'s password passes over it");
            return None;
        }
    };
    refusal_by(&policy, name, password)
}

/// Why `policy` refuses `password` as `name`'s new one, if it does.
fn refusal_by(policy: &Policy, name: &str, password: &[u8]) -> Option<String> {
    let list = if policy.common { common() } else { String::new() };
    policy.refusal(name, password, &Common(&list))
}

/// The text of the list of common passwords; empty, which holds none,
/// when it cannot be read, which the log says once.
fn common() -> String {
    fs::read_to_string(COMMON).unwrap_or_else(|err| {
        if !SAID.swap(true, Ordering::Relaxed) {
            eprintln!(
                "authd: cannot read the common passwords, {COMMON}: {}; the policy refuses none \
                 of them",
                util::strip_os_error(&err)
            );
        }
        String::new()
    })
}

/// Turns the policy on as `policy` says, or with `None` off: root's to
/// ask.
pub(super) fn set(policy: Option<Policy>, peer: Peer) -> Answer {
    if !peer.is_root() {
        let why = "only an administrator, inside elevate, changes the password policy";
        return Answer::Refused(why.into());
    }
    let (done, said) = match policy {
        Some(policy) => (replace(POLICY, &policy.text(), 0o644), format!("on: {}", policy.words())),
        None => match fs::remove_file(POLICY) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => (
                Err(format!("cannot remove {POLICY}: {}", util::strip_os_error(&err))),
                String::new(),
            ),
            _ => (
                Ok(()),
                "off: a new password gets a warning if it is empty, short or common, and its \
                 person decides"
                    .into(),
            ),
        },
    };
    // The log keeps a line's first 200 bytes: the audit line names the
    // rules as the file does.
    let state = policy.map_or_else(
        || "off".to_string(),
        |policy| {
            let word = |yes: bool| if yes { "refused" } else { "allowed" };
            format!(
                "on: least {}, common passwords {}, the account's name {}",
                policy.least,
                word(policy.common),
                word(policy.name)
            )
        },
    );
    match done {
        Ok(()) => {
            audit!(
                "turned the password policy {state}, for process {} (user {})",
                peer.process,
                peer.user
            );
            Answer::Done(said)
        }
        Err(why) => Answer::Refused(why),
    }
}
