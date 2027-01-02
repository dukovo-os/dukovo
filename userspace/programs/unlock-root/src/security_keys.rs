// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening the disks with a security key (ADR 0990), as one more of the
//! places that answer ([`crate::people`]). Nobody types here: the PIN is
//! typed at the screen or on a serial line, and [`Order`] brings it. keysd(8)
//! is on the locked disk, so this opens the keys' files itself.
//!
//! The place looks at the keys that are plugged in, and again whenever the
//! kernel's devices change, so that one which USB finds late or a person
//! plugs in later is noticed. It asks each, without a touch or a PIN, which
//! of the headers' credentials it made, settles on one key and says what
//! that wants ([`News`]). [`crate::opening`] then has the question asked.
//!
//! A key is a stranger's program, and so is a header: what either says
//! costs no more than a time limit. What a key gives is one more secret that
//! is tried on the keyslots. A PIN goes to a key only on an order, and never
//! on its last try before the person was told that it is the last.
//!
//! When a key does not open the disks, the log says why in a line that
//! begins with `unlock-root: the security key`.

use std::fs::File;
use std::io::{self, Read as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::slice;
use std::sync::mpsc::Sender;
use std::time::Instant;

use luks::Store;
use root_encryption::fido::{self, Check, Fido, RP};
use root_encryption::members::Member;
use security_key::Error;
use security_key::ctap::{Ask, Key};
use security_key::device::{self, Device};
use security_key::hid::{REPORT, Reports, Waiting};
use sysapi::poll::{PollFd, poll, poll_until};
use zeroize::Zeroizing;

use crate::people::{Answer, Ear, Everywhere, Reply};

/// The place, as the others are told of it.
const PLACE: &str = "with the security key";

/// The kernel's count of the changes to its devices (radix-sysfs(5)), which
/// is readable while it is not what was read last.
const CHANGES: &str = "/kernel/device_changes";

/// How often a finger that is not recognized is asked for again before the
/// PIN is.
const FINGERS: u32 = 2;

const LAST_TRY: &str = "Only one try is left for the PIN of this security key: one more wrong \
                        PIN blocks it for good.";
const NOT_RECOGNIZED: &str = "The fingerprint was not recognized. Try again.";
const ONCE_MORE: &str = "Touch it once more, for the next disk.";
const NO_FINGER: &str = "The fingerprint was not recognized. Type the PIN of the security key.";
const NOT_ALL: &str = "The security key did not open every disk.";
const NOT_THIS: &str = "This security key does not open this disk.";

/// What the place is to do.
pub enum Order {
    /// Ask the key for the secret with this PIN.
    Pin(Zeroizing<String>),
    /// Ask it with the fingerprint reader that it has.
    Finger,
    /// Leave the key alone: something else is wanted.
    Stop,
}

/// What became of the security keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// A key that may open the disks is plugged in and wants this, by an
    /// [`Order`]. With it what the person has to know first, such as what was
    /// wrong with the last PIN.
    Wants(Check, Option<String>),
    /// It waits to be touched, and what was wrong with the last touch.
    Touch(Option<String>),
    /// No key is there that can be asked, and why not any more.
    Without(Option<String>),
    /// One was plugged in that none of the disks knows.
    Stranger,
}

/// The credentials that open the disks.
pub struct SecurityKeys(Vec<Fido>);

impl SecurityKeys {
    /// Those in the headers of `members`, if any. One whose key checks
    /// nobody is left out.
    #[must_use]
    pub fn of<S: Store>(members: &[Member<S>]) -> Option<SecurityKeys> {
        let mut all = fido::keys(members.iter().map(|member| &member.volume));
        all.retain(|token| token.check().is_some());
        (!all.is_empty()).then_some(SecurityKeys(all))
    }
}

/// Adds the place that asks for `keys`.
pub fn add(people: &mut Everywhere, keys: SecurityKeys) {
    let added = people.add_ordered("keys", move |ear, orders, answers| {
        Place::new(Usb::open(), keys, Ears { ear, orders, next: None }, answers).serve();
    });
    if let Err(err) = added {
        println!("unlock-root: no security key is asked: {err}");
    }
}

/// Where security keys are plugged in: this computer, or a test's.
trait Sockets {
    /// A key that is open.
    type Device: Reports + AsFd;

    /// The names of the keys that are plugged in.
    fn plugged(&self) -> Vec<String>;

    /// Opens the key `name`.
    fn open(&self, name: &str) -> io::Result<Self::Device>;

    /// What is readable once the keys may have changed since the last
    /// [`Sockets::note`].
    fn changes(&self) -> Option<BorrowedFd<'_>>;

    /// Takes note of the changes until now, before a look at the keys.
    fn note(&mut self);
}

/// The computer's USB ports.
struct Usb {
    /// `None` if the kernel's count cannot be read: then only the keys that
    /// are there at first are found.
    changes: Option<File>,
}

impl Usb {
    fn open() -> Usb {
        let changes = File::open(CHANGES);
        if let Err(err) = &changes {
            println!("unlock-root: no security key is noticed later: {CHANGES}: {err}");
        }
        Usb { changes: changes.ok() }
    }
}

impl Sockets for Usb {
    type Device = Device;

    fn plugged(&self) -> Vec<String> {
        device::list().unwrap_or_else(|err| {
            println!("unlock-root: the security keys cannot be listed: {err}");
            Vec::new()
        })
    }

    fn open(&self, name: &str) -> io::Result<Device> {
        Device::open(name)
    }

    fn changes(&self) -> Option<BorrowedFd<'_>> {
        self.changes.as_ref().map(AsFd::as_fd)
    }

    fn note(&mut self) {
        let Some(mut file) = self.changes.as_ref() else { return };
        match file.read(&mut [0; 32]) {
            Ok(_) => {}
            Err(err) if matches!(err.kind(), io::ErrorKind::Interrupted) => {}
            // It would stay readable, and no wait would last.
            Err(err) => {
                println!("unlock-root: no security key is noticed later: {CHANGES}: {err}");
                self.changes = None;
            }
        }
    }
}

/// What the place hears, also while a key is at work.
struct Ears {
    ear: Ear,
    orders: Ear<Order>,
    /// An order that ended the work on the one before it.
    next: Option<Order>,
}

impl Ears {
    /// Whether nobody wants what a key is at work on any more: the disk is
    /// open, or if it works `by_order`, there is a later order.
    fn end_it(&mut self, by_order: bool) -> bool {
        if self.ear.is_over() {
            return true;
        }
        if !by_order {
            return false;
        }
        match self.orders.next() {
            Ok(None) => false,
            Ok(Some(Order::Stop)) | Err(_) => true,
            Ok(Some(order)) => {
                self.next = Some(order);
                true
            }
        }
    }

    /// The next order; `None` if there is none for now.
    fn order(&mut self) -> io::Result<Option<Order>> {
        match self.next.take() {
            Some(order) => Ok(Some(order)),
            None => self.orders.next(),
        }
    }
}

/// A key's reports, which are waited for as long as somebody wants them.
struct Wanted<'a, D> {
    device: D,
    ears: &'a mut Ears,
    by_order: bool,
    /// Whether it was said that nobody does, which is said once.
    ended: bool,
}

impl<D: Reports + AsFd> Reports for Wanted<'_, D> {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        self.device.send(report)
    }

    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        loop {
            if !self.ended && self.ears.end_it(self.by_order) {
                self.ended = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            // One that came already, without a wait.
            if let Some(report) = self.device.receive(Instant::now())? {
                return Ok(Some(report));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            let told = (!self.ended).then(|| self.ears.ear.as_fd());
            let ordered = (!self.ended && self.by_order).then(|| self.ears.orders.as_fd());
            let mut waited = [
                PollFd::new(self.device.as_fd(), libc::POLLIN),
                PollFd::optional(told, libc::POLLIN),
                PollFd::optional(ordered, libc::POLLIN),
            ];
            match poll_until(&mut waited, Some(until)) {
                Ok(_) => {}
                // The caller takes this kind of error for its own word.
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
    }
}

/// A key that is plugged in, as far as it was asked.
struct Plugged {
    name: String,
    /// Which of the tokens it opens, by their places, those that it is sure
    /// of first. None once it is not to be asked until it is plugged in
    /// again.
    opens: Vec<usize>,
    /// Whether it said itself that it made one of their credentials.
    sure: bool,
    check: Check,
    /// Whether its PIN had one try left when it was plugged in, and whether
    /// the person was told so.
    last_try: bool,
    warned: bool,
}

impl Plugged {
    /// One that is not to be asked.
    fn useless(name: String) -> Plugged {
        let (sure, last_try, warned) = (false, false, false);
        Plugged { name, opens: Vec::new(), sure, check: Check::Pin, last_try, warned }
    }
}

/// What came of asking a key for the secrets.
enum Gave {
    /// Each that it has. The disks would be open if that were all of them.
    Secrets,
    /// None: it made none of the credentials.
    Nothing,
    /// It was not asked, as the person does not know that this is the last
    /// try.
    LastTry,
}

struct Place<S> {
    sockets: S,
    tokens: Vec<Fido>,
    ears: Ears,
    answers: Sender<Answer>,
    plugged: Vec<Plugged>,
    /// The name of the key that was settled on.
    chosen: Option<String>,
}

/// Tells [`crate::opening`]. The others are gone when nobody listens.
fn tell(answers: &Sender<Answer>, news: News) {
    let _ = answers.send(Answer { place: PLACE.to_owned(), reply: Reply::SecurityKey(news) });
}

/// Whatever ends the place, nobody waits for a key from then on.
impl<S> Drop for Place<S> {
    fn drop(&mut self) {
        tell(&self.answers, News::Without(None));
    }
}

impl<S: Sockets> Place<S> {
    fn new(sockets: S, keys: SecurityKeys, ears: Ears, answers: Sender<Answer>) -> Place<S> {
        let (plugged, chosen) = (Vec::new(), None);
        Place { sockets, tokens: keys.0, ears, answers, plugged, chosen }
    }

    /// Looks and does as it is told until the disk is open.
    fn serve(mut self) {
        loop {
            self.sockets.note();
            self.look();
            loop {
                // What was heard while a key was at work is not rung for
                // again, so this comes before each wait.
                while let Ok(Some(order)) = self.ears.order() {
                    self.take(&order);
                }
                if self.ears.ear.is_over() {
                    return;
                }
                let mut waited = [
                    PollFd::new(self.ears.ear.as_fd(), libc::POLLIN),
                    PollFd::new(self.ears.orders.as_fd(), libc::POLLIN),
                    PollFd::optional(self.sockets.changes(), libc::POLLIN),
                ];
                match poll(&mut waited, None) {
                    Ok(_) if waited[2].revents() != 0 => break,
                    Ok(_) => {}
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        println!("unlock-root: no security key is waited for any more: {err}");
                        return;
                    }
                }
            }
        }
    }

    /// Looks at the keys, and says what is new of them.
    fn look(&mut self) {
        let none = self.look_around();
        if !self.settle(None, false)
            && self.chosen.is_none()
            && let Some(news) = none
        {
            tell(&self.answers, news);
        }
    }

    /// Asks the keys that were plugged in since the last look, and drops
    /// those that are gone. What there is to say if none can be asked now;
    /// `None` if nothing was plugged in or unplugged.
    fn look_around(&mut self) -> Option<News> {
        let names = self.sockets.plugged();
        let before = self.plugged.len();
        self.plugged.retain(|key| names.contains(&key.name));
        let (mut changed, mut words) = (self.plugged.len() != before, None);
        for name in names {
            if self.plugged.iter().any(|key| key.name == name) {
                continue;
            }
            changed = true;
            let key = match self.examine(&name) {
                Ok(key) => key,
                // The disk is open.
                Err(Error::Cancelled) => return None,
                Err(err) => {
                    println!("unlock-root: the security key {name}: {err}");
                    if matches!(err, Error::PinBlocked) {
                        words = Some(err.to_string());
                    }
                    Plugged::useless(name)
                }
            };
            self.plugged.push(key);
        }
        changed.then_some(match words {
            None if !self.plugged.is_empty() => News::Stranger,
            words => News::Without(words),
        })
    }

    /// Asks the key `name` which of the credentials it made, for which it
    /// wants neither its PIN nor a touch.
    fn examine(&mut self, name: &str) -> Result<Plugged, Error> {
        let device = self.sockets.open(name).map_err(Error::Device)?;
        let ears = &mut self.ears;
        let mut key = Key::open(Wanted { device, ears, by_order: false, ended: false })?;
        let (mut opens, mut may) = (Vec::new(), Vec::new());
        if key.info().extensions.iter().any(|extension| extension == "hmac-secret") {
            for (at, token) in self.tokens.iter().enumerate() {
                match key.knows(RP, slice::from_ref(&token.credential)) {
                    Ok(Some(_)) => opens.push(at),
                    // Linux has a key keep such a credential to itself until
                    // it has checked the person (`credProtect`).
                    Ok(None) if token.finger && key.info().uv.is_some() => may.push(at),
                    Ok(None) => {}
                    // One that says nothing before it has checked the person.
                    Err(Error::PinNeeded | Error::Unsupported | Error::Status(_)) => may.push(at),
                    Err(err) => return Err(err),
                }
            }
        }
        let sure = !opens.is_empty();
        opens.append(&mut may);
        let finger = opens.first().and_then(|&at| self.tokens[at].check()) == Some(Check::Finger)
            && key.info().uv == Some(true);
        let mut last_try = false;
        if !finger && !opens.is_empty() {
            if key.info().client_pin != Some(true) {
                return Err(Error::PinNotSet);
            }
            match key.pin_tries()? {
                0 => return Err(Error::PinBlocked),
                tries => last_try = tries == 1,
            }
        }
        let check = if finger { Check::Finger } else { Check::Pin };
        Ok(Plugged { name: name.to_owned(), opens, sure, check, last_try, warned: false })
    }

    /// Settles on the key to ask, and says what it wants, with `words`, if
    /// that is another one than before, or if somebody `waits` for it.
    /// Whether something was said.
    fn settle(&mut self, words: Option<String>, waits: bool) -> bool {
        let before = self.chosen.take();
        let sure = self.plugged.iter().position(|key| key.sure && !key.opens.is_empty());
        let asked = sure.or_else(|| self.plugged.iter().position(|key| !key.opens.is_empty()));
        let Some(key) = asked.and_then(|at| self.plugged.get_mut(at)) else {
            let says = waits || before.is_some();
            if says {
                tell(&self.answers, News::Without(words));
            }
            return says;
        };
        let other = before.as_ref() != Some(&key.name);
        self.chosen = Some(key.name.clone());
        if other {
            println!("unlock-root: the security key {} is asked", key.name);
        } else if !waits {
            return false;
        }
        let warns = key.last_try && !key.warned;
        key.warned |= warns;
        let words = if warns { Some(LAST_TRY.to_owned()) } else { words };
        tell(&self.answers, News::Wants(key.check, words));
        true
    }

    fn take(&mut self, order: &Order) {
        let pin = match order {
            Order::Pin(pin) => Some(pin.as_str()),
            Order::Finger => None,
            // Nothing is at work.
            Order::Stop => return,
        };
        let Some(at) = self.plugged.iter().position(|key| Some(&key.name) == self.chosen.as_ref())
        else {
            self.settle(None, true);
            return;
        };
        match self.secrets(at, pin) {
            Ok(Gave::Secrets) => self.give_up(at, NOT_ALL),
            Ok(Gave::Nothing) => self.give_up(at, NOT_THIS),
            Ok(Gave::LastTry) => {
                self.plugged[at].warned = true;
                self.settle(Some(LAST_TRY.to_owned()), true);
            }
            Err(err) => self.failed(at, &err),
        }
    }

    /// Asks the key at `at` of those plugged in for each secret it has, and
    /// sends them to be tried.
    fn secrets(&mut self, at: usize, pin: Option<&str>) -> Result<Gave, Error> {
        let chosen = &self.plugged[at];
        let device = self.sockets.open(&chosen.name).map_err(Error::Device)?;
        let ears = &mut self.ears;
        let mut key = Key::open(Wanted { device, ears, by_order: true, ended: false })?;
        if pin.is_some() {
            // Asked of the key itself each time: another computer may have
            // used some since.
            match key.pin_tries()? {
                0 => return Err(Error::PinBlocked),
                1 if !chosen.warned => return Ok(Gave::LastTry),
                _ => {}
            }
        }
        let mut gave = Gave::Nothing;
        for &token in &chosen.opens {
            let words = matches!(gave, Gave::Secrets).then_some(ONCE_MORE);
            match secret(&mut key, &self.tokens[token], pin, words, &self.answers) {
                Ok(secret) => {
                    let typed = fido::passphrase(&secret);
                    let reply = Reply::Key(Zeroizing::new(typed.as_bytes().to_vec()));
                    let _ = self.answers.send(Answer { place: PLACE.to_owned(), reply });
                    gave = Gave::Secrets;
                }
                Err(Error::NoCredential) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(gave)
    }

    /// Asks the key at `at` nothing more until it is plugged in again.
    fn give_up(&mut self, at: usize, why: &str) {
        println!("unlock-root: the security key {}: {why}", self.plugged[at].name);
        self.plugged[at].opens.clear();
        self.settle(Some(why.to_owned()), true);
    }

    /// Says what came of the key at `at`, which gave nothing.
    fn failed(&mut self, at: usize, err: &Error) {
        let key = &mut self.plugged[at];
        let mut words = err.to_string();
        match err {
            // By a later order, or as the disk is open.
            Error::Cancelled => return,
            Error::WrongPin(tries) => key.warned |= *tries == Some(1),
            Error::PinLength | Error::NoTouch | Error::Refused | Error::Busy => {}
            Error::Fingerprint => (key.check, words) = (Check::Pin, NO_FINGER.to_owned()),
            Error::FingerprintBlocked | Error::PinNeeded => key.check = Check::Pin,
            // It was unplugged, and the look finds what is there instead.
            Error::Device(_) => {
                println!("unlock-root: the security key {}: {err}", key.name);
                self.plugged.remove(at);
                self.look_around();
                self.settle(None, true);
                return;
            }
            _ => return self.give_up(at, &words),
        }
        println!("unlock-root: the security key {}: {err}", key.name);
        self.settle(Some(words), true);
    }
}

/// The secret that `key` derives for `token`, once the person was checked and
/// touched it. `words` go with the first word that it waits for that.
fn secret<R: Reports>(
    key: &mut Key<R>,
    token: &Fido,
    pin: Option<&str>,
    words: Option<&str>,
    answers: &Sender<Answer>,
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let ask = Ask {
        rp: RP,
        // As systemd has it: the signature proves nothing to anybody here,
        // where the secret is all that counts.
        client_hash: &[0; 32],
        allow: slice::from_ref(&token.credential),
        salt: Some(&token.salt),
        uv: pin.is_none(),
    };
    let mut words = words.map(str::to_owned);
    let mut fingers = 0;
    loop {
        let mut blinks = false;
        let asserted = key.assert(&ask, pin, &mut |waiting| {
            blinks = waiting == Waiting::Touch;
            if blinks {
                tell(answers, News::Touch(words.clone()));
            }
        });
        match asserted {
            Ok(asserted) => return asserted.secret.ok_or(Error::NoSecrets),
            // The time was the person's, not the key's.
            Err(Error::Timeout) if blinks => return Err(Error::NoTouch),
            Err(Error::Fingerprint) if fingers < FINGERS => {
                fingers += 1;
                words = Some(NOT_RECOGNIZED.to_owned());
            }
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests;
