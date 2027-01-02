// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An administrator's yes to what authd itself does as root for them, on the
//! trusted prompt (ADR 1222): their own password, or a security key's proof in
//! its place, in at most three tries.

use std::time::Instant;

use accounts::User;
use accounts::request::Answer;
use accounts::security_keys::KeyUse;

use super::{Authd, Checked, Files, Peer};

/// The most wrong tries before a prompt closes, as elevate's.
const TRIES_MAX: u32 = 3;

/// The wrong tries on the prompts of one request.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Tries(u32);

impl Tries {
    /// Counts one: whether it may be tried again.
    pub(super) fn again(&mut self) -> bool {
        self.0 += 1;
        self.0 < TRIES_MAX
    }
}

/// Why there is no yes.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NotYet {
    /// It has to be asked for; `again` after a wrong password.
    Ask { again: bool },
    /// The last try was wrong too, which is said at that moment.
    Canceled(Instant),
    /// The password could not be checked, which is said at that moment.
    Failed(String, Instant),
}

impl Authd {
    /// The yes of `person`, an administrator, to what client `i` asks for,
    /// with the `password` they typed, if they did: how it was given.
    ///
    /// # Errors
    ///
    /// Why there is none, or none yet.
    pub(super) fn yes_of(
        &mut self,
        i: usize,
        files: &Files,
        person: &User,
        password: Option<&[u8]>,
        now: Instant,
    ) -> Result<&'static str, NotYet> {
        if accounts::elevates_without_password(person, &files.groups) {
            return Ok("no password needed");
        }
        let Some(password) = password else { return Err(NotYet::Ask { again: false }) };
        let peer: Peer = self.clients[i].peer;
        match self.check_proof_why(files, &person.name, password, KeyUse::Elevate, peer, now) {
            Ok(proof) => Ok(proof.words()),
            Err((_, _, Checked::Wrong)) if self.clients[i].wrong.again() => {
                Err(NotYet::Ask { again: true })
            }
            Err((_, at, Checked::Wrong)) => Err(NotYet::Canceled(at)),
            Err((Answer::Refused(why), at, _)) => Err(NotYet::Failed(why, at)),
            Err((Answer::Done(_), at, _)) => Err(NotYet::Canceled(at)),
        }
    }
}
