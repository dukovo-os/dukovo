// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Security keys and smart cards in place of a password (ADR 0990).
//!
//! A person registers a key with their password and its PIN. From then on
//! the key, with its PIN or its own fingerprint reader, proves who they are
//! where the password would: authd makes a challenge, has keysd(8) put it to
//! the key, checks the signature itself with the public half it kept
//! ([`check`]), and answers with a ticket ([`tickets`]) that goes where the
//! password goes, once. Whatever takes no ticket takes the password alone:
//! changing it, the keyring, adding another key.
//!
//! authd waits for no one here. keysd is asked over a connection that its
//! loop polls ([`asking`]), and the client's own stays open until the answer,
//! for [`ASKED_FOR`] at most; whoever hangs up drops the other, and the key
//! stops blinking.
//!
//! A key is asked only where the person is at the computer: one that blinks
//! for somebody far away would be touched by whoever sits beside it.
//!
//! When it misbehaves: the audit log has a line for each key added, removed,
//! proven and refused, with the reason that the person was not told, and
//! `security-key` shows whether keysd sees the key. The boot test is
//! `security-keys`.

use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use accounts::request::Answer;
use accounts::security_keys::{KEYS_MAX, KeyKind, KeyShown, KeyUse, PIN_MAX, label_ok};
use accounts::shown;
use keysd::protocol::{self, Done, Line, No, Person, Why};
use ring::hmac;
use zeroize::Zeroizing;

use self::asking::{Answered, Asking};
use self::check::{Challenge, Purpose};
use self::kept::{HANDLE, Kept, Key};
use self::tickets::Tickets;
use super::proofs::Unproven;

mod asking;
mod check;
mod kept;
mod requests;
#[cfg(test)]
mod tests;
mod tickets;

pub(super) use self::kept::FOLDER;
pub(super) use self::requests::{KeyAdd, Proof};

/// How long a client may wait for a person to find their key, plug it in and
/// touch it. keysd gives up sooner at each step.
const ASKED_FOR: Duration = Duration::from_secs(90);

/// Said where keysd does not answer.
const NOT_READY: &str = "Security keys are not ready. Use your password";

const TOO_LATE: &str = "Nobody touched the security key in time. Try again, or use your password";

/// Said where a proof is wrong in a way that the person can do nothing about.
/// The audit log has the reason.
const NOT_TAKEN: &str = "That did not prove who you are. Try again, or use your password";

const COPIED: &str = "This key may have been copied, so it is not taken. Use your password, then \
                      remove the key with `user key remove`";

const NO_KEY: &str = "You have no security key for this. Use your password";

/// An account, as it was when its request came.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Account {
    name: String,
    number: u32,
}

/// The keys' part of authd's state.
pub(super) struct SecurityKeys {
    /// Where the files are, and keysd's socket.
    folder: PathBuf,
    socket: PathBuf,
    tickets: Tickets,
    /// Makes the credentials that a key is asked for in the name of somebody
    /// who has none.
    nobody: hmac::Key,
}

/// A key being asked for a client.
pub(super) struct Proving {
    asking: Asking,
    until: Instant,
    job: Job,
}

enum Job {
    /// Registering a key.
    Add { account: Account, new: New, challenge: Challenge },
    /// Proving who somebody is: `name`, as it was typed, whose account that is
    /// if there is one.
    Prove {
        name: String,
        account: Option<Account>,
        purpose: KeyUse,
        challenge: Challenge,
        step: Step,
    },
}

/// The key that is registered.
struct New {
    kind: KeyKind,
    label: String,
    uses: Vec<KeyUse>,
    /// A card's key; empty for a security key's, which is made.
    card_key: Vec<u8>,
    handle: [u8; HANDLE],
}

impl New {
    /// What keysd is asked to register it for `account`, which has `keys`.
    fn request(
        &self,
        account: &Account,
        keys: &[Key],
        challenge: &Challenge,
        pin: Zeroizing<String>,
    ) -> Result<protocol::Request, String> {
        match self.kind {
            KeyKind::SecurityKey => Ok(protocol::Request::Make {
                rp: check::RELYING_PARTY.into(),
                user: (self.handle.to_vec(), account.name.clone()),
                hash: challenge.hash(),
                person: person(&pin),
                exclude: keys
                    .iter()
                    .filter(|k| !k.credential.is_empty())
                    .map(|k| k.credential.clone())
                    .collect(),
            }),
            KeyKind::Card => {
                if pin.is_empty() {
                    return Err("A smart card checks you by its PIN. Type it".into());
                }
                if !check::is_card_key(&self.card_key) {
                    return Err("That card's key is of a kind that does not sign in".into());
                }
                if keys.iter().any(|key| key.public == self.card_key) {
                    return Err("This card is registered already".into());
                }
                let (key, message) = (check::sha256(&self.card_key), challenge.message());
                Ok(protocol::Request::Prove { key, message, pin })
            }
        }
    }
}

/// What a proof waits for.
enum Step {
    /// Which of the person's cards are in a reader, before one of their keys
    /// gets the PIN: a PIN typed for a card spends no try of a security key's.
    Cards(Zeroizing<String>),
    /// The signature of the card that is their key of this number.
    Card(u32),
    /// The signature of one of their security keys.
    Keys,
}

/// What came of an answer of keysd's.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// It is asked something else.
    Asks,
    /// A key was registered.
    Added { account: Account, key: KeyShown },
    /// The account's key proved it.
    Proved { account: Account, purpose: KeyUse, key: KeyShown },
    /// It is refused.
    Refused(Refused),
}

#[derive(Debug, PartialEq, Eq)]
struct Refused {
    /// What the person reads, without its last period, as authd's other
    /// refusals.
    words: String,
    /// Why, for the audit log, where the words do not say it.
    why: Option<String>,
    /// Whether it counts as a wrong password does.
    counts: bool,
}

impl Refused {
    fn plain(words: impl Into<String>) -> Refused {
        Refused { words: words.into(), why: None, counts: false }
    }

    /// What proves nothing, for `why`.
    fn wrong(why: impl Into<String>) -> Refused {
        Refused { words: NOT_TAKEN.into(), why: Some(why.into()), counts: true }
    }
}

/// keysd's `no` for the person. Its words are a program's: they stay one line
/// of a length to read.
fn refusal(no: &No) -> Refused {
    let theirs: String = no.words.chars().filter(|c| !c.is_control()).take(300).collect();
    let theirs = theirs.trim_end_matches(['.', ' ']);
    let counts = no.why == Why::PinWrong;
    let words = match no.why {
        Why::Absent => {
            "Your security key or card is not plugged in. Plug it in and try \
                        again, or use your password"
        }
        Why::Timeout => TOO_LATE,
        Why::PinUnset => {
            "This security key has no PIN yet. Set one with `security-key pin`, then \
                          try again"
        }
        Why::Registered => "This security key is registered already",
        Why::Busy => "Something else is asking the security key. Try again in a moment",
        _ if theirs.is_empty() => NOT_TAKEN,
        _ => theirs,
    };
    Refused { words: words.into(), why: None, counts }
}

/// `pin` as it goes to keysd.
fn pin_text(pin: &[u8]) -> Result<Zeroizing<String>, String> {
    let text = std::str::from_utf8(pin)
        .ok()
        .filter(|text| text.len() <= PIN_MAX && !text.chars().any(char::is_control));
    text.map(|text| Zeroizing::new(text.to_owned()))
        .ok_or_else(|| format!("A PIN is a text of at most {PIN_MAX} bytes. Type it again"))
}

/// How a security key checks the person: an empty PIN stands for its own
/// fingerprint reader.
fn person(pin: &Zeroizing<String>) -> Person {
    if pin.is_empty() { Person::Finger } else { Person::Pin(pin.clone()) }
}

impl SecurityKeys {
    pub(super) fn new(folder: &Path, socket: &Path) -> Result<SecurityKeys, String> {
        let nobody = hmac::Key::new(hmac::HMAC_SHA256, &check::random::<32>()?);
        Ok(SecurityKeys {
            folder: folder.into(),
            socket: socket.into(),
            tickets: Tickets::default(),
            nobody,
        })
    }

    fn start(&self, request: protocol::Request, job: Job, now: Instant) -> Result<Proving, String> {
        let asking = Asking::start(&self.socket, request).map_err(|err| {
            eprintln!("authd: security keys: {}: {err}", self.socket.display());
            NOT_READY.to_string()
        })?;
        Ok(Proving { asking, until: now + ASKED_FOR, job })
    }

    /// Starts registering `new` as `account`'s, which checks the person by
    /// `pin`. Its `handle` is the account's from then on, if it has none.
    fn add(
        &self,
        account: Account,
        mut new: New,
        pin: &[u8],
        now: Instant,
    ) -> Result<Proving, String> {
        if !label_ok(&new.label) {
            return Err("A key's label is one line of at most 64 characters".into());
        }
        let pin = pin_text(pin)?;
        let kept = Kept::read(&self.folder, account.number)?;
        let keys = kept.as_ref().map_or(&[][..], |kept| &kept.keys[..]);
        if keys.len() >= KEYS_MAX {
            return Err(format!(
                "{} has {KEYS_MAX} keys, as many as an account may have. Remove one first",
                account.name
            ));
        }
        if let Some(handle) = kept.as_ref().and_then(|kept| kept.handle.as_slice().try_into().ok())
        {
            new.handle = handle;
        }
        let challenge = Challenge::new(Purpose::Add, account.number)?;
        let request = new.request(&account, keys, &challenge, pin)?;
        self.start(request, Job::Add { account, new, challenge }, now)
    }

    /// Starts a proof for `purpose` that the person is `name`, whose account
    /// is `account`. `hidden`, for a sign-in that takes any name, has one for
    /// an account with no such key, or for none at all, go as it would with a
    /// key that is not plugged in.
    fn prove(
        &self,
        name: &str,
        account: Option<Account>,
        hidden: bool,
        purpose: KeyUse,
        pin: &[u8],
        now: Instant,
    ) -> Result<Proving, String> {
        let pin = pin_text(pin)?;
        let kept = account.as_ref().map(|account| Kept::read(&self.folder, account.number));
        let kept = match kept.transpose() {
            Ok(kept) => kept.flatten(),
            Err(why) => {
                eprintln!("authd: {why}");
                if !hidden {
                    return Err("Your security keys cannot be read. Use your password".into());
                }
                None
            }
        };
        let number = account.as_ref().map_or(u32::MAX, |account| account.number);
        let challenge = Challenge::new(Purpose::Use(purpose), number)?;
        let cards: Vec<&Key> = kept.iter().flat_map(|k| k.of(KeyKind::Card, purpose)).collect();
        let allow = kept.as_ref().map_or_default(|kept| kept.credentials(purpose));
        let (request, step) = match cards[..] {
            [] if allow.is_empty() && !hidden => return Err(NO_KEY.into()),
            [] if allow.is_empty() => {
                (assert(&challenge, &pin, vec![self.nobodys(name)]), Step::Keys)
            }
            [] => (assert(&challenge, &pin, allow), Step::Keys),
            // keysd waits for a card that is to be put in.
            [card] if allow.is_empty() => {
                (prove_by(card, &challenge, &pin)?, Step::Card(card.number))
            }
            _ => (protocol::Request::CardKeys, Step::Cards(pin)),
        };
        let job = Job::Prove { name: name.to_string(), account, purpose, challenge, step };
        self.start(request, job, now)
    }

    /// The credential that a key is asked for in the name of `name`, who has
    /// none: the same each time, so that a device that somebody plugged in to
    /// watch does not learn who has.
    fn nobodys(&self, name: &str) -> Vec<u8> {
        let half = |which: u8| {
            let mut context = hmac::Context::with_key(&self.nobody);
            context.update(&[which]);
            context.update(name.as_bytes());
            context.sign()
        };
        [half(0).as_ref(), half(1).as_ref()].concat()
    }

    /// What `answered`, which keysd said, makes of `proving`, at `unix`
    /// seconds since 1970.
    fn answered(&self, proving: &mut Proving, answered: Answered, unix: i64) -> Outcome {
        let refused = match &mut proving.job {
            Job::Add { account, new, challenge } => {
                self.added(account, new, challenge, answered, unix)
            }
            Job::Prove { account, purpose, challenge, step, .. } => {
                if let Step::Cards(pin) = step {
                    let pin = std::mem::take(pin);
                    let lines = match answered {
                        Ok((lines, _)) => lines,
                        Err(no) if no.why == Why::Busy => return Outcome::Refused(refusal(&no)),
                        // Then there are no cards: a security key may be there.
                        Err(_) => Vec::new(),
                    };
                    let next =
                        self.after_cards(account.as_ref(), *purpose, challenge, &pin, &lines);
                    next.and_then(|(request, next)| {
                        *step = next;
                        proving.asking.next(request).map_err(|_| Refused::plain(NOT_READY))?;
                        Ok(Outcome::Asks)
                    })
                } else {
                    self.proved(account.as_ref(), *purpose, challenge, step, answered, unix)
                }
            }
        };
        refused.unwrap_or_else(Outcome::Refused)
    }

    /// What is asked next, now that `lines` say which cards are there.
    fn after_cards(
        &self,
        account: Option<&Account>,
        purpose: KeyUse,
        challenge: &Challenge,
        pin: &Zeroizing<String>,
        lines: &[Line],
    ) -> Result<(protocol::Request, Step), Refused> {
        let kept = self.kept_of(account)?;
        let there = |key: &&Key| {
            lines
                .iter()
                .any(|line| matches!(line, Line::Key { public, .. } if *public == key.public))
        };
        let allow = kept.credentials(purpose);
        // With none of them in, keysd waits for the first card, as it waits for
        // the only one of somebody who has one.
        let card = kept.of(KeyKind::Card, purpose).find(there);
        let card =
            card.or_else(|| kept.of(KeyKind::Card, purpose).next().filter(|_| allow.is_empty()));
        match card {
            Some(card) => {
                let request = prove_by(card, challenge, pin).map_err(Refused::plain)?;
                Ok((request, Step::Card(card.number)))
            }
            None if allow.is_empty() => Err(Refused::wrong("it has no key for this")),
            None => Ok((assert(challenge, pin, allow), Step::Keys)),
        }
    }

    /// The keys of `account`, read again: much can have changed while the
    /// person looked for their key.
    fn kept_of(&self, account: Option<&Account>) -> Result<Kept, Refused> {
        let none = || Refused::wrong("it has no key for this");
        let account = account.ok_or_else(none)?;
        Kept::read(&self.folder, account.number).map_err(Refused::plain)?.ok_or_else(none)
    }

    fn added(
        &self,
        account: &Account,
        new: &New,
        challenge: &Challenge,
        answered: Answered,
        unix: i64,
    ) -> Result<Outcome, Refused> {
        let (_, done) = answered.map_err(|no| refusal(&no))?;
        let (public, credential, count) = match (new.kind, done) {
            (KeyKind::SecurityKey, Done::Made { auth_data, credential, .. }) => {
                let (public, count) = check::made(&auth_data, &credential).map_err(unusable)?;
                (public, credential, count)
            }
            (KeyKind::Card, Done::Signed(signature)) => {
                check::card(&new.card_key, challenge, &signature).map_err(unusable)?;
                (new.card_key.clone(), Vec::new(), 0)
            }
            _ => return Err(unusable("it answered something else".into())),
        };
        let mut kept = Kept::read(&self.folder, account.number)
            .map_err(Refused::plain)?
            .unwrap_or_else(|| Kept::new(new.handle));
        if kept.keys.len() >= KEYS_MAX || kept.keys.iter().any(|key| key.public == public) {
            return Err(Refused::plain(
                "Your keys changed meanwhile. Look at them, then try again",
            ));
        }
        let number = kept.add(Key {
            number: 0,
            kind: new.kind,
            label: new.label.clone(),
            uses: new.uses.clone(),
            public,
            credential,
            count,
            added: unix,
            used: None,
        });
        kept.write(&self.folder, account.number).map_err(Refused::plain)?;
        let key = kept.keys.iter().find(|key| key.number == number).map(Key::shown);
        let key = key.ok_or_else(|| Refused::plain(NOT_TAKEN))?;
        Ok(Outcome::Added { account: account.clone(), key })
    }

    fn proved(
        &self,
        account: Option<&Account>,
        purpose: KeyUse,
        challenge: &Challenge,
        step: &Step,
        answered: Answered,
        unix: i64,
    ) -> Result<Outcome, Refused> {
        let (_, done) = answered.map_err(|no| refusal(&no))?;
        let mut kept = self.kept_of(account)?;
        let account = account.ok_or_else(|| Refused::wrong("there is no such account"))?;
        let key =
            kept.keys.iter_mut().filter(|key| key.uses.contains(&purpose)).find(|key| {
                match (step, &done) {
                    (Step::Card(number), Done::Signed(_)) => {
                        key.kind == KeyKind::Card && key.number == *number
                    }
                    (Step::Keys, Done::Asserted { credential, .. }) => {
                        key.kind == KeyKind::SecurityKey && key.credential == *credential
                    }
                    _ => false,
                }
            });
        let key = key.ok_or_else(|| Refused::wrong("what signed is no key of its for this"))?;
        match &done {
            Done::Signed(signature) => {
                check::card(&key.public, challenge, signature).map_err(Refused::wrong)?;
            }
            Done::Asserted { auth_data, signature, .. } => {
                key.count =
                    check::security_key(&key.public, key.count, challenge, auth_data, signature)
                        .map_err(|unproven| match unproven {
                            Unproven::Wrong(why) => Refused::wrong(why),
                            Unproven::Copied(count) => Refused {
                                words: COPIED.into(),
                                why: Some(format!(
                                    "the count of key {} went from {} to {count}",
                                    key.number, key.count
                                )),
                                counts: true,
                            },
                        })?;
            }
            _ => return Err(Refused::wrong("it answered something else")),
        }
        key.used = Some(unix);
        let (shown, counts) = (key.shown(), key.count != 0);
        if let Err(why) = kept.write(&self.folder, account.number) {
            // The next use of a copy would pass for the key's own.
            if counts {
                return Err(Refused::plain(why));
            }
            eprintln!("authd: {why}");
        }
        Ok(Outcome::Proved { account: account.clone(), purpose, key: shown })
    }

    /// Whether one of the accounts numbered `accounts` signs in with a key.
    fn anyone_signs_in(&self, mut accounts: impl Iterator<Item = u32>) -> bool {
        accounts.any(|account| self.has_one_for(account, KeyUse::SignIn))
    }

    /// Removes key `number` of `account`, which it returns.
    fn remove(&mut self, account: &Account, number: u32) -> Result<KeyShown, String> {
        let none = || {
            format!(
                "{} has no key {number}. `user key list` shows the numbers",
                shown(&account.name)
            )
        };
        let mut kept = Kept::read(&self.folder, account.number)?.ok_or_else(none)?;
        let at = kept.keys.iter().position(|key| key.number == number).ok_or_else(none)?;
        let key = kept.keys.remove(at);
        kept.write(&self.folder, account.number)?;
        self.tickets.forget(account.number);
        Ok(key.shown())
    }

    /// Whether the account numbered `account` has a key for `purpose`. One
    /// whose keys do not read has its password, and the log says why.
    fn has_one_for(&self, account: u32, purpose: KeyUse) -> bool {
        match Kept::read(&self.folder, account) {
            Ok(kept) => kept.is_some_and(|k| k.keys.iter().any(|key| key.uses.contains(&purpose))),
            Err(why) => {
                audit!("the security keys of user {account} are not used: {why}");
                false
            }
        }
    }

    /// Forgets the account numbered `account`, which is removed.
    pub(super) fn forget(&mut self, account: u32) -> Result<(), String> {
        self.tickets.forget(account);
        Kept::remove(&self.folder, account)
    }

    /// Whether the person of the account numbered `account`, who just signed
    /// in with a key, is to be told that it opens no keyring: once.
    fn tells_of_keyring(&self, account: u32) -> bool {
        let Ok(Some(mut kept)) = Kept::read(&self.folder, account) else { return false };
        if std::mem::replace(&mut kept.told_of_keyring, true) {
            return false;
        }
        kept.write(&self.folder, account).is_ok()
    }
}

/// A new key that cannot be registered, for `why`.
fn unusable(why: String) -> Refused {
    let words = "That key did not answer as it has to, and is not registered. Try again";
    Refused { words: words.into(), why: Some(why), counts: false }
}

fn assert(
    challenge: &Challenge,
    pin: &Zeroizing<String>,
    allow: Vec<Vec<u8>>,
) -> protocol::Request {
    protocol::Request::Assert {
        rp: check::RELYING_PARTY.into(),
        hash: challenge.hash(),
        person: person(pin),
        salt: None,
        allow,
    }
}

fn prove_by(
    card: &Key,
    challenge: &Challenge,
    pin: &Zeroizing<String>,
) -> Result<protocol::Request, String> {
    if pin.is_empty() {
        return Err("A smart card checks you by its PIN. Type it".into());
    }
    let (key, message) = (check::sha256(&card.public), challenge.message());
    Ok(protocol::Request::Prove { key, message, pin: pin.clone() })
}

impl Proving {
    /// The connection to keysd, what to poll it for, and until when.
    pub(super) fn waits(&self) -> (BorrowedFd<'_>, i16, Instant) {
        let (fd, events) = self.asking.waits();
        (fd, events, self.until)
    }

    pub(super) fn until(&self) -> Instant {
        self.until
    }

    /// The answer when nobody touched the key by then.
    pub(super) fn too_late(&self) -> Answer {
        let words = match self.job {
            Job::Add { .. } => "Nobody touched the security key in time. Try again",
            Job::Prove { .. } => TOO_LATE,
        };
        Answer::Refused(words.into())
    }
}
