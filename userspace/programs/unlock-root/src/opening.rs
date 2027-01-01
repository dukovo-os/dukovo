// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the volumes of the root come open: the TPM first, and then whoever
//! is at the computer.

use std::io;
use std::time::Duration;

use luks::{Secret, Store};
use root_encryption::members::{Member, open_all};
use root_encryption::recovery::{RecoveryKey, Wrong};
use root_encryption::seal::{self, Differs, Found};
use root_encryption::tokens;
use tpm2::Tpm;
use zeroize::Zeroizing;

use crate::people::{People, Question, Reply, Tell, What};

/// The slot state on the EFI system partition, for which a start that waits
/// for a person is not one that failed.
pub trait Tries {
    /// Someone is about to be asked.
    fn waiting(&mut self);
    /// The disk is open, and the start goes on.
    fn going_on(&mut self);
}

/// What opened the volumes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    /// The TPM alone.
    Tpm,
    /// What someone typed, in the place named.
    Person(String),
}

/// What opening goes by.
pub struct Opening<'a> {
    /// Whom to ask.
    pub people: &'a mut dyn People,
    /// What the start's count is kept in.
    pub tries: &'a mut dyn Tries,
    /// The most memory a passphrase's derivation may take, in KiB.
    pub memory_kib: u64,
    /// How long the first answer waits that comes after too many wrong
    /// ones, and how long any does at most.
    pub delays: (Duration, Duration),
    /// Whether anyone was asked yet.
    pub asked: bool,
}

/// How many wrong answers are told at once; after those each takes twice as
/// long as the one before.
const PROMPT: u32 = 2;

impl Opening<'_> {
    /// Opens `members`, and says by what. `tpm` is the computer's, or why
    /// there is none to ask.
    ///
    /// # Errors
    ///
    /// If nobody is there to be asked.
    pub fn open<S: Store>(
        &mut self,
        members: &mut [Member<S>],
        tpm: Result<&mut Tpm, &tpm2::Error>,
    ) -> io::Result<By> {
        let by = match self.ask_tpm(members, tpm)? {
            Ok(by) => by,
            Err(why) => self.ask_passphrase(members, why.as_deref())?,
        };
        if self.asked {
            self.tries.going_on();
            let place = match &by {
                By::Tpm => None,
                By::Person(place) => Some(place.clone()),
            };
            self.people.tell(&Tell::Open(place));
        }
        Ok(by)
    }

    /// With the TPM, and a PIN if it wants one; otherwise why it does not
    /// do, if that is worth a word.
    fn ask_tpm<S: Store>(
        &mut self,
        members: &mut [Member<S>],
        tpm: Result<&mut Tpm, &tpm2::Error>,
    ) -> io::Result<Result<By, Option<String>>> {
        if !seal::is_any(members) {
            return Ok(Err(None));
        }
        let tpm = match tpm {
            Ok(tpm) => tpm,
            Err(err) => return Ok(Err(Some(of_tpm(err)))),
        };
        let held = match seal::held(tpm) {
            Ok(held) => held,
            Err(root_encryption::Error::Tpm(err)) => return Ok(Err(Some(of_tpm(&err)))),
            Err(err) => return Ok(Err(Some(err.to_string()))),
        };
        let secrets = match seal::find(members, &held) {
            Found::None => return Ok(Err(None)),
            Found::Differs(what) => return Ok(Err(Some(differs(what).into()))),
            Found::Secrets(secrets) => secrets,
        };
        let mut by = By::Tpm;
        for secret in &secrets {
            let unsealed = match secret.pin_salt {
                None => seal::unseal(tpm, secret, ""),
                Some(_) => match self.ask_pin(tpm, secret)? {
                    None => return Ok(Err(None)),
                    Some(done) => done.map(|(secret, place)| {
                        by = By::Person(place);
                        secret
                    }),
                },
            };
            match unsealed {
                // One that opens nothing is looked at below.
                Ok(secret) => drop(open_all(members, Secret::Random(&secret), self.memory_kib)),
                Err(err) => return Ok(Err(Some(of_tpm(&err)))),
            }
        }
        // A mirror is not started on one of its disks when the other only
        // waits for the passphrase: it would fall behind.
        if members.iter().all(Member::is_open) {
            return Ok(Ok(by));
        }
        Ok(Err(Some("This computer's TPM did not open all of its disks.".into())))
    }

    /// The secret that the TPM gives for a PIN, and where that was typed;
    /// `None` if the passphrase is wanted instead.
    #[expect(clippy::type_complexity, reason = "three ends, each used once")]
    fn ask_pin(
        &mut self,
        tpm: &mut Tpm,
        secret: &tokens::Secret,
    ) -> io::Result<Option<Result<(Zeroizing<Vec<u8>>, String), tpm2::Error>>> {
        let mut wrong = None;
        // No delays here: the TPM itself counts wrong PINs.
        loop {
            let question =
                Question { what: What::Pin, why: None, wrong: wrong.take(), other: true };
            let answer = self.ask(&question)?;
            let Reply::Secret(pin) = answer.reply else { return Ok(None) };
            if pin.is_empty() {
                continue;
            }
            self.people.tell(&Tell::Trying);
            match seal::unseal(tpm, secret, &pin) {
                Ok(secret) => return Ok(Some(Ok((secret, answer.place)))),
                Err(tpm2::Error::Pin) => wrong = Some("That PIN is not right.".to_owned()),
                Err(err) => return Ok(Some(Err(err))),
            }
        }
    }

    /// With the passphrase or the recovery key, for as long as it takes.
    fn ask_passphrase<S: Store>(
        &mut self,
        members: &mut [Member<S>],
        why: Option<&str>,
    ) -> io::Result<By> {
        let (mut wrong, mut times) = (None, 0u32);
        let mut delay = self.delays.0;
        loop {
            let question = Question {
                what: What::Passphrase,
                why: why.map(str::to_owned),
                wrong: wrong.take(),
                other: false,
            };
            let answer = self.ask(&question)?;
            let Reply::Secret(typed) = answer.reply else { continue };
            if typed.is_empty() {
                continue;
            }
            self.people.tell(&Tell::Trying);
            match try_typed(members, &typed, self.memory_kib) {
                Ok(()) => return Ok(By::Person(answer.place)),
                Err(said) => wrong = Some(said),
            }
            times += 1;
            if times > PROMPT {
                std::thread::sleep(delay);
                delay = (delay * 2).min(self.delays.1);
            }
        }
    }

    fn ask(&mut self, question: &Question) -> io::Result<crate::people::Answer> {
        if !self.asked {
            self.tries.waiting();
            self.asked = true;
        }
        self.people.ask(question)
    }
}

/// Opens `members` with what a person typed, a passphrase or the recovery
/// key; otherwise says what is wrong with it.
fn try_typed<S: Store>(
    members: &mut [Member<S>],
    typed: &str,
    memory_kib: u64,
) -> Result<(), String> {
    let recovery = RecoveryKey::parse(typed);
    let text = recovery.as_ref().ok().map(RecoveryKey::text);
    // As it is typed first: a passphrase may look like a recovery key.
    let tried = [Some(typed), text.as_ref().map(|text| text.as_str())];
    let mut why = luks::Error::WrongSecret;
    for secret in tried.into_iter().flatten() {
        match open_all(members, Secret::Passphrase(secret.as_bytes()), memory_kib) {
            Ok(_) => return Ok(()),
            Err(luks::Error::WrongSecret) => {}
            Err(err) => why = err,
        }
    }
    Err(match (why, recovery) {
        (luks::Error::WrongSecret, Err(Wrong::Group(group))) => {
            format!("Group {group} of the recovery key is not right. Check its six digits.")
        }
        (luks::Error::WrongSecret, Ok(_)) => "That is not this computer's recovery key.".into(),
        (luks::Error::WrongSecret, Err(Wrong::Form)) => "That passphrase is not right.".into(),
        (err, _) => format!("The disk did not open: {err}."),
    })
}

/// Why this start gets nothing from the TPM.
fn differs(what: Differs) -> &'static str {
    match what {
        Differs::SecureBoot => {
            "This computer's Secure Boot settings changed, so it does not unlock by itself this \
             time."
        }
        Differs::Startup => {
            "The startup files changed, or the computer was started with other options, so it \
             does not unlock by itself this time."
        }
    }
}

/// Why the TPM gave nothing.
fn of_tpm(err: &tpm2::Error) -> String {
    match err {
        tpm2::Error::Absent => {
            "The disk was set up with another computer's TPM, or this computer's is turned off in \
             its firmware."
                .into()
        }
        tpm2::Error::OtherTpm => {
            "This computer's TPM was cleared or replaced, so it does not unlock by itself.".into()
        }
        tpm2::Error::LockedOut => "The TPM takes no PIN for now, after too many wrong ones.".into(),
        err => format!("This computer did not unlock by itself: {err}."),
    }
}

#[cfg(test)]
mod tests;
