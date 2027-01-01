// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the volumes of the root come open: the TPM first, and then whoever
//! is at the computer, with the passphrase or a security key, or a key
//! server on the network.
//!
//! With a security key plugged in that opens the disks, its PIN is asked for
//! in place of the passphrase. Whoever wants the passphrase instead says so
//! and is not asked for the PIN again until the key was unplugged. Typed
//! answers say what they are for, so that none is tried as another.

use std::io;
use std::time::Duration;

use luks::{Secret, Store};
use root_encryption::fido::Check;
use root_encryption::members::{Member, open_all, open_typed};
use root_encryption::seal::{self, Differs, Found};
use root_encryption::tokens;
use tpm2::Tpm;
use zeroize::Zeroizing;

use crate::people::{self, People, Question, Reply, Tell, What};
use crate::security_keys::{News, Order};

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
    /// What someone typed, in the place named, or the answer of a key server
    /// or a security key.
    Person(String),
}

/// How the security keys of the disks stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// None is plugged in.
    Absent,
    /// Only one that the disks do not know is.
    Stranger,
    /// One is that cannot be asked, as the person was told.
    Useless,
    /// One is that wants this, and what the person has to know of it.
    Wants(Check, Option<String>),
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
    /// Who is asked besides the person, in a sentence for them.
    pub also: Option<String>,
    /// How the security keys stand, if the disks have any.
    pub security_key: Option<Standing>,
    /// Whether anyone was asked yet.
    pub asked: bool,
}

/// What comes of a question.
enum Said {
    /// This was typed for that, in the place named.
    Typed(What, Zeroizing<String>, String),
    /// Something else is wanted than that.
    Other(What),
    /// A key server or a security key opened all of the disks: the place
    /// named.
    Open(String),
    /// Something became of the security keys.
    News(News),
}

/// What the person is asked for, while it is not the TPM's PIN.
struct Talk {
    what: What,
    /// What was wrong with the last answer, until it was said.
    wrong: Option<String>,
    /// Whether to ask. Otherwise the last question stands, or the security
    /// key tries an answer and says what comes next.
    asks: bool,
}

/// What comes of asking for the TPM's PIN.
enum WithPin {
    /// The secret the TPM gave for it, and where it was typed.
    Secret(Zeroizing<Vec<u8>>, String),
    /// The TPM takes none.
    Failed(tpm2::Error),
    /// The passphrase is wanted instead.
    Passphrase,
    /// As [`Said::Open`].
    Open(String),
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
            Err(why) => self.ask_person(members, why.as_deref())?,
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
                Some(_) => match self.ask_pin(members, tpm, secret)? {
                    WithPin::Secret(secret, place) => {
                        by = By::Person(place);
                        Ok(secret)
                    }
                    WithPin::Failed(err) => Err(err),
                    WithPin::Passphrase => return Ok(Err(None)),
                    WithPin::Open(place) => return Ok(Ok(By::Person(place))),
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

    /// The secret that the TPM gives for a PIN.
    fn ask_pin<S: Store>(
        &mut self,
        members: &mut [Member<S>],
        tpm: &mut Tpm,
        secret: &tokens::Secret,
    ) -> io::Result<WithPin> {
        let question = |wrong| Question { what: What::Pin, why: None, wrong, other: true };
        let mut asked = Some(question(None));
        // No delays here: the TPM itself counts wrong PINs.
        loop {
            let (pin, place) = match self.ask(members, asked.take())? {
                Said::Typed(What::Pin, pin, place) if !pin.is_empty() => (pin, place),
                Said::Other(What::Pin) => return Ok(WithPin::Passphrase),
                Said::Open(place) => return Ok(WithPin::Open(place)),
                // The TPM comes first: what the key wants is asked for once
                // the person does without the TPM's PIN.
                Said::News(news) => {
                    self.stand(news);
                    continue;
                }
                Said::Typed(..) | Said::Other(_) => {
                    asked = Some(question(None));
                    continue;
                }
            };
            self.people.tell(&Tell::Trying);
            match seal::unseal(tpm, secret, &pin) {
                Ok(secret) => return Ok(WithPin::Secret(secret, place)),
                Err(tpm2::Error::Pin) => {
                    asked = Some(question(Some("That PIN is not right.".to_owned())));
                }
                Err(err) => return Ok(WithPin::Failed(err)),
            }
        }
    }

    /// With the passphrase, the recovery key or a security key, for as long
    /// as it takes.
    fn ask_person<S: Store>(
        &mut self,
        members: &mut [Member<S>],
        why: Option<&str>,
    ) -> io::Result<By> {
        let mut talk = Talk { what: What::Passphrase, wrong: None, asks: true };
        self.turn_to_key(&mut talk);
        let (mut times, mut delay) = (0u32, self.delays.0);
        loop {
            let question = talk.asks.then(|| self.question(&mut talk, why));
            talk.asks = true;
            match self.ask(members, question)? {
                Said::Open(place) => return Ok(By::Person(place)),
                Said::News(news) => self.follow(&mut talk, news),
                Said::Typed(What::Passphrase, typed, place) if !typed.is_empty() => {
                    self.leave_key(&mut talk);
                    self.people.tell(&Tell::Trying);
                    match open_typed(members, &typed, self.memory_kib) {
                        Ok(()) => return Ok(By::Person(place)),
                        Err(said) => talk.wrong = Some(said),
                    }
                    times += 1;
                    if times > PROMPT {
                        std::thread::sleep(delay);
                        delay = (delay * 2).min(self.delays.1);
                    }
                }
                // No delay: the key itself counts wrong PINs, too.
                Said::Typed(What::KeyPin, pin, _)
                    if talk.what == What::KeyPin && !pin.is_empty() =>
                {
                    self.people.tell(&Tell::Trying);
                    self.people.order(Order::Pin(pin));
                    talk.asks = false;
                }
                // For what is not asked any more.
                Said::Typed(..) => {}
                Said::Other(What::Passphrase) if talk.what == What::Passphrase => {
                    self.turn_to_key(&mut talk);
                }
                Said::Other(What::Passphrase) => {}
                Said::Other(_) => self.leave_key(&mut talk),
            }
        }
    }

    /// The question of `talk`, with `why` it is asked at all.
    fn question(&self, talk: &mut Talk, why: Option<&str>) -> Question {
        let typed = talk.what == What::Passphrase;
        let hint = self.security_key.as_ref().filter(|_| typed).and_then(Standing::hint);
        let why = why.filter(|_| talk.what != What::Touch);
        let why = [why, hint].into_iter().flatten().map(str::to_owned).collect::<Vec<_>>();
        Question {
            what: talk.what,
            why: (!why.is_empty()).then(|| why.join(" ")),
            wrong: talk.wrong.take(),
            other: !typed || self.wants().is_some(),
        }
    }

    /// What the security key wants that is plugged in, and what the person
    /// has to know of it.
    fn wants(&self) -> Option<(Check, Option<String>)> {
        match &self.security_key {
            Some(Standing::Wants(check, words)) => Some((*check, words.clone())),
            _ => None,
        }
    }

    /// Goes on with the security key, if one can be asked.
    fn turn_to_key(&mut self, talk: &mut Talk) {
        let Some((check, words)) = self.wants() else { return };
        (talk.what, talk.wrong) = match check {
            Check::Pin => (What::KeyPin, words),
            Check::Finger => {
                self.people.order(Order::Finger);
                (What::Touch, None)
            }
        };
    }

    /// Goes on with the passphrase, and has the security key left alone.
    fn leave_key(&mut self, talk: &mut Talk) {
        if talk.what != What::Passphrase {
            self.people.order(Order::Stop);
            talk.what = What::Passphrase;
        }
    }

    /// Keeps how the security keys stand after `news`.
    fn stand(&mut self, news: News) {
        self.security_key = Some(match news {
            News::Wants(check, words) => Standing::Wants(check, words),
            News::Stranger => Standing::Stranger,
            News::Without(None) => Standing::Absent,
            News::Without(Some(_)) => Standing::Useless,
            News::Touch(_) => return,
        });
    }

    /// Asks what follows from `news` of the security keys.
    fn follow(&mut self, talk: &mut Talk, news: News) {
        let had_one = self.wants().is_some();
        self.stand(news.clone());
        // Where a key is plugged in and the passphrase is asked for, the
        // person wanted it so.
        let by_choice = had_one && talk.what == What::Passphrase;
        match news {
            News::Wants(..) | News::Touch(_) if by_choice => talk.asks = false,
            // The key gave up waiting for a finger. It waits again once the
            // person says so, or it would blink for good.
            News::Wants(Check::Finger, Some(words)) => {
                (talk.what, talk.wrong) = (What::Passphrase, Some(words));
            }
            News::Wants(..) => self.turn_to_key(talk),
            News::Touch(words) => (talk.what, talk.wrong) = (What::Touch, words),
            News::Without(words) => (talk.what, talk.wrong) = (What::Passphrase, words),
            News::Stranger => talk.what = What::Passphrase,
        }
    }

    /// Asks `question`, or with none waits on for what comes of the last,
    /// and tries on `members` what a key server or a security key gives
    /// meanwhile. That may open one disk of a mirror whose other has another
    /// key.
    fn ask<S: Store>(
        &mut self,
        members: &mut [Member<S>],
        mut question: Option<Question>,
    ) -> io::Result<Said> {
        if !self.asked {
            self.tries.waiting();
            self.asked = true;
        }
        if let Some(question) = &mut question {
            let why = [question.why.take(), self.also.clone()];
            question.why = why.into_iter().flatten().reduce(|one, other| format!("{one} {other}"));
        }
        loop {
            let answer = match &question {
                Some(question) => self.people.ask(question)?,
                None => self.people.hear()?,
            };
            match answer.reply {
                Reply::Secret(what, typed) => return Ok(Said::Typed(what, typed, answer.place)),
                Reply::Other(what) => return Ok(Said::Other(what)),
                Reply::SecurityKey(news) => return Ok(Said::News(news)),
                Reply::PowerOff => return Err(people::power_off()),
                Reply::Key(key) => {
                    let opened = open_all(members, Secret::Random(&key), self.memory_kib);
                    if members.iter().all(Member::is_open) {
                        return Ok(Said::Open(answer.place));
                    }
                    if let Err(err) = opened {
                        println!("unlock-root: no disk opens {}: {err}", answer.place);
                    }
                    // What was wrong with an answer was said once.
                    if let Some(question) = &mut question {
                        question.wrong = None;
                    }
                }
            }
        }
    }
}

impl Standing {
    /// What the question for the passphrase says of the security key.
    fn hint(&self) -> Option<&'static str> {
        match self {
            Standing::Absent => {
                Some("Plug in your security key, or type the passphrase or the recovery key.")
            }
            Standing::Stranger => Some(
                "The security key that is plugged in does not open this disk. Plug in another, or \
                 type the passphrase or the recovery key.",
            ),
            Standing::Useless | Standing::Wants(..) => None,
        }
    }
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
