// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The worker of a card reader. A PIV card gets power and is read when
//! somebody first asks, and stays open until it is taken out.
//!
//! A card that took its PIN takes everybody's work, as it knows nobody. So
//! which user it is unlocked for is kept here, with where that person is at
//! the computer, and whenever that ends the card loses its power, which is
//! what makes it forget the PIN. The PIN itself is never kept.

use std::io;
use std::os::fd::AsFd as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use keysd::protocol::{Done, KeyId, No, Request, Why};
use sha2::{Digest as _, Sha256};
use smart_card::Error;
use smart_card::atr::Atr;
use smart_card::ccid::{Pipe, Reader};
use smart_card::piv::{Algorithm, Hash, Piv, PivKey, prepared};
use sysapi::poll::{PollFd, poll_until};
use sysapi::wake::Wake;

use super::bus::ReaderLink;
use super::people::Seat;
use super::words;
use super::worker::{Answer, Around, Call, CardKey, Device, Seen, Work, Worker};

/// The longest that one request keeps a card. Some keys wait for a touch for
/// 15 seconds.
const LONGEST: Duration = Duration::from_secs(40);
/// How long a card may take to lose its power.
const POWER: Duration = Duration::from_secs(5);

/// The longest certificate that is passed on. A real one is a few KiB, and
/// each has to fit in a line.
const CERTIFICATE_MAX: usize = 16 * 1024;

/// A reader that says more often than this within [`NEWS_FOR`] that
/// something changed in its slot is left alone until somebody asks.
const NEWS_MOST: u32 = 200;
const NEWS_FOR: Duration = Duration::from_secs(10);

/// The way to a reader, which ends with the time that a request has,
/// however the reader spends it.
struct Timed {
    link: Box<dyn ReaderLink>,
    until: Instant,
}

impl Pipe for Timed {
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        if Instant::now() >= self.until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.link.write(message)
    }

    fn read(&mut self, into: &mut [u8], until: Instant) -> io::Result<usize> {
        let until = until.min(self.until);
        if Instant::now() >= until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.link.read(into, until)
    }
}

/// Whom a card is unlocked for.
struct Holder {
    user: u32,
    seat: Seat,
}

/// A PIV card that has power.
struct Card {
    piv: Piv<Reader<Timed>>,
    atr: Atr,
    keys: Arc<Vec<CardKey>>,
    holder: Option<Holder>,
    /// Whether it may have taken a PIN since it got power.
    has_pin: bool,
    /// Who was told that one try of the PIN is left, and may spend it.
    told: Option<u32>,
}

impl Card {
    fn give(&mut self, time: Duration) {
        self.piv.card_mut().pipe_mut().until = Instant::now() + time;
    }

    /// Whether it is the card that was opened, with its power since.
    fn is_still_there(&mut self) -> bool {
        let reader = self.piv.card_mut();
        reader.is_present().is_ok_and(|present| present) && reader.is_powered()
    }

    fn key(&self, id: &KeyId) -> Result<PivKey, No> {
        let key = self.keys.iter().find(|key| key.id == *id);
        key.map(|key| key.key.clone()).ok_or_else(|| No::new(Why::Absent, words::NO_SUCH_KEY))
    }

    fn is_unlocked_for(&self, user: u32) -> bool {
        self.holder.as_ref().is_some_and(|holder| holder.user == user)
    }

    /// Refuses a user who would take the card from another one's hands, or
    /// spend the tries of its PIN.
    fn free_for(&self, user: u32) -> Result<(), No> {
        match &self.holder {
            Some(holder) if holder.user != user => Err(No::new(Why::Busy, words::IN_USE)),
            _ => Ok(()),
        }
    }

    /// Does `with_pin`, which spends a try of the PIN if it is wrong. Its
    /// second argument says that the last one may go too, which is so for a
    /// user who was told that it is the last.
    fn spend(
        &mut self,
        user: u32,
        with_pin: impl FnOnce(&mut Piv<Reader<Timed>>, bool) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let result = with_pin(&mut self.piv, self.told == Some(user));
        match &result {
            Ok(()) => self.told = None,
            Err(Error::PinWrong(1) | Error::LastTry) => self.told = Some(user),
            Err(_) => {}
        }
        // These PINs were not sent. After any other that was not right, the
        // card wants its PIN again, or may.
        if !matches!(result, Err(Error::PinShape | Error::LastTry)) {
            self.has_pin = true;
            self.holder.take_if(|_| result.is_err());
        }
        result
    }
}

/// The worker.
pub struct CardWorker {
    around: Around,
    device: Arc<Device>,
    card: Option<Card>,
    /// Since when news of the slot is counted, and how much came.
    news: (Instant, u32),
}

impl CardWorker {
    pub fn new(around: Around, device: Arc<Device>) -> CardWorker {
        CardWorker { around, device, card: None, news: (Instant::now(), 0) }
    }

    fn log(&self, what: &str) {
        eprintln!("keysd: {}: {what}", self.device.plugged.name);
    }

    /// Takes note of what is in the reader for those who ask.
    fn see(&self) {
        if let Some(card) = &self.card {
            let holder = card.holder.as_ref().map(|holder| holder.user);
            self.device.see(Seen::Card(Arc::clone(&card.keys), holder));
        }
    }

    /// The card, which gets power and is read unless it has been.
    fn card(&mut self) -> Result<&mut Card, Error> {
        let there = self.card.take().and_then(|mut card| {
            card.give(LONGEST);
            card.is_still_there().then_some(card)
        });
        let card = match there {
            Some(card) => card,
            None => self.open().inspect_err(|err| {
                self.device.see(match err {
                    Error::NoCard | Error::Removed => Seen::Empty,
                    _ => Seen::Unknown,
                });
            })?,
        };
        Ok(self.card.insert(card))
    }

    fn open(&self) -> Result<Card, Error> {
        let (link, descriptor) = self.around.bus.open_reader(&self.device.plugged.name)?;
        let until = Instant::now() + LONGEST;
        let mut reader = Reader::new(Timed { link, until }, &descriptor)?;
        // What it said of its slot until now is about cards before this one.
        reader.pipe_mut().link.slot_change()?;
        if !reader.is_present()? {
            return Err(Error::NoCard);
        }
        let atr = reader.power_on()?;
        let mut piv = Piv::open(reader)?;
        let mut keys = match piv.keys() {
            Ok(keys) => keys,
            // A card whose only certificates cannot be read has a PIN all
            // the same.
            Err(err @ (Error::Compressed(_) | Error::Certificate(_) | Error::Card(_))) => {
                self.log(&format!("{err}"));
                Vec::new()
            }
            Err(err) => return Err(err),
        };
        for key in &mut keys {
            key.certificate.take_if(|certificate| certificate.len() > CERTIFICATE_MAX);
        }
        let named =
            keys.into_iter().map(|key| CardKey { id: Sha256::digest(&key.public).into(), key });
        let keys = Arc::new(named.collect());
        Ok(Card { piv, atr, keys, holder: None, has_pin: false, told: None })
    }

    /// Takes the card's power and gives it back at once, so that it forgets
    /// that it took a PIN.
    fn lock(&mut self) {
        let Some(card) = self.card.take() else { return };
        let Card { piv, atr, keys, told, .. } = card;
        let mut reader = piv.into_card();
        reader.pipe_mut().until = Instant::now() + LONGEST;
        let mut again = || {
            reader.power_off()?;
            reader.power_on()
        };
        // Another card cannot come into the slot in that moment, but what
        // says that it is another one is believed.
        match again().and_then(|now| Ok((now == atr, Piv::open(reader)?))) {
            Ok((true, piv)) => {
                self.card = Some(Card { piv, atr, keys, holder: None, has_pin: false, told });
            }
            Ok((false, _)) => {}
            Err(err) => self.log(&format!("it is closed after it was locked: {err}")),
        }
        if self.card.is_none() {
            self.device.see(Seen::Nothing);
        }
    }

    /// Takes the card's power and closes it.
    fn off(&mut self) {
        let Some(card) = self.card.take() else { return };
        let mut reader = card.piv.into_card();
        reader.pipe_mut().until = Instant::now() + POWER;
        if let Err(err) = reader.power_off() {
            self.log(&format!("its card may still have power: {err}"));
        }
        self.device.see(Seen::Nothing);
    }

    /// Closes the card if whoever unlocked it is no longer there.
    fn keep_while_there(&mut self) {
        let holder = self.card.as_ref().and_then(|card| card.holder.as_ref());
        let Some(holder) = holder else { return };
        if !holder.seat.holds(holder.user, &*self.around.people) {
            self.log(&format!("locked, as user {} is no longer at this computer", holder.user));
            self.off();
        }
    }

    fn carry_out(
        &mut self,
        request: &Request,
        user: u32,
        seat: Seat,
        call: &Call,
    ) -> Result<Done, No> {
        let people = Arc::clone(&self.around.people);
        let sets_pin = matches!(request, Request::ChangePin { .. });
        let refused = |err: Error| words::card(&err, sets_pin);
        let card = self.card().map_err(refused)?;
        match request {
            Request::Prove { key, message, pin } => {
                let key = card.key(key)?;
                card.spend(user, |piv, last| piv.verify(pin.as_bytes(), last)).map_err(refused)?;
                // One that was unlocked before still is, and for the same
                // person; one that was not is locked again after this.
                signed(card, &key, message).map(Done::Signed).map_err(refused)
            }
            Request::Unlock { pin } => {
                card.free_for(user)?;
                card.spend(user, |piv, last| piv.verify(pin.as_bytes(), last)).map_err(refused)?;
                // Both may have changed while the card was at work.
                card.holder = None;
                if call.ticket.is_left() || !seat.holds(user, &*people) {
                    return Err(No::new(Why::Refused, words::NOT_HERE));
                }
                card.holder = Some(Holder { user, seat });
                Ok(Done::Nothing)
            }
            Request::Lock => {
                card.holder.take_if(|holder| holder.user == user || user == 0);
                Ok(Done::Nothing)
            }
            Request::ChangePin { old, new, .. } => {
                card.free_for(user)?;
                card.spend(user, |piv, last| piv.change_pin(old.as_bytes(), new.as_bytes(), last))
                    .map_err(refused)?;
                // Whether a card counts that as the PIN being given is its
                // own matter, so it is given.
                if card.holder.is_some() {
                    card.spend(user, |piv, _| piv.verify(new.as_bytes(), false))
                        .map_err(refused)?;
                }
                Ok(Done::Nothing)
            }
            Request::Sign { key, input, pin } => {
                let key = card.key(key)?;
                open_for(card, user, pin.as_ref().map(|pin| pin.as_bytes()))?;
                let signature = card.piv.sign(key.slot, key.algorithm, input);
                signature.map(Done::Signed).map_err(each_time)
            }
            Request::Decrypt { key, input, pin } => {
                let key = card.key(key)?;
                open_for(card, user, pin.as_ref().map(|pin| pin.as_bytes()))?;
                let plain = card.piv.decrypt(key.slot, key.algorithm, input);
                plain.map(Done::Decrypted).map_err(each_time)
            }
            Request::SetPin { .. } => Err(No::new(Why::Failed, words::CARD_HAS_PIN)),
            _ => Err(No::new(Why::Failed, words::MALFORMED)),
        }
    }

    /// Has a card that took a PIN for one request alone forget it.
    fn settle(&mut self) {
        if self.card.as_ref().is_some_and(|card| card.has_pin && card.holder.is_none()) {
            self.lock();
        }
        self.see();
    }

    /// What the reader says of its slot, after which the card may be closed.
    fn hear(&mut self, failed: bool) {
        let Some(card) = &mut self.card else { return };
        card.give(POWER);
        let news = card.piv.card_mut().pipe_mut().link.slot_change();
        let out = match news {
            Ok(Some(change)) => !change.present || (change.changed && !card.is_still_there()),
            Ok(None) => failed,
            Err(_) => true,
        };
        if self.news.0.elapsed() > NEWS_FOR {
            self.news = (Instant::now(), 0);
        }
        self.news.1 += 1;
        if out {
            self.card = None;
            self.device.see(Seen::Nothing);
        } else if self.news.1 > NEWS_MOST {
            self.log("it does not stop telling of its slot; its card is closed");
            self.news.1 = 0;
            self.off();
        }
    }
}

/// Signs `message` with `key` as somebody checks it who keeps the key: an
/// RSA or ECDSA key its SHA-256.
fn signed(card: &mut Card, key: &PivKey, message: &[u8]) -> Result<Vec<u8>, Error> {
    let input = match key.algorithm {
        Algorithm::Ed25519 => message.to_vec(),
        algorithm => prepared(algorithm, Hash::Sha256, &Sha256::digest(message))?,
    };
    card.piv.sign(key.slot, key.algorithm, &input)
}

/// Lets `user` use the card's keys: it must be unlocked for them, and is given
/// the `pin` of a key that wants it before each use.
fn open_for(card: &mut Card, user: u32, pin: Option<&[u8]>) -> Result<(), No> {
    if !card.is_unlocked_for(user) {
        return Err(No::new(Why::PinNeeded, words::LOCKED));
    }
    match pin {
        Some(pin) => {
            let given = card.spend(user, |piv, last| piv.verify(pin, last));
            given.map_err(|err| words::card(&err, false))
        }
        // The card itself knows whether the PIN that unlocked it is still good
        // for a key that wants one before each use.
        None => Ok(()),
    }
}

/// The refusal of a key that was used while its card was unlocked.
fn each_time(err: Error) -> No {
    match err {
        Error::PinNeeded => No::new(Why::PinNeeded, words::EACH_TIME),
        err => words::card(&err, false),
    }
}

impl Worker for CardWorker {
    fn work(&mut self, work: Work, user: u32, _wake: &Wake, call: &Call) -> Result<Answer, No> {
        // Somebody who left must not find the card as they left it.
        self.keep_while_there();
        let result = match work {
            // An empty reader is as good an answer as a full one.
            Work::Look | Work::Knows(_) => match self.card() {
                Ok(_) | Err(Error::NoCard | Error::Removed) => Ok(Answer::Looked),
                Err(err) => Err(words::card(&err, false)),
            },
            Work::Do(request, seat) => self.carry_out(&request, user, seat, call).map(Answer::Done),
        };
        self.settle();
        result
    }

    fn rest(&mut self, wake: &Wake) {
        let Some(card) = &mut self.card else {
            wake.wait(None);
            return;
        };
        let Card { piv, holder, .. } = card;
        let mut fds = [
            PollFd::new(wake.fd(), libc::POLLIN),
            PollFd::new(piv.card_mut().pipe_mut().link.as_fd(), libc::POLLIN),
            PollFd::optional(holder.as_ref().and_then(|holder| holder.seat.ends()), libc::POLLIN),
        ];
        let polled = poll_until(&mut fds, None);
        let [woken, told, _] = fds.map(|fd| fd.revents());
        wake.after(&polled, woken);
        if told != 0 {
            self.hear(told & libc::POLLIN == 0);
        }
        self.keep_while_there();
    }

    fn end(&mut self) {
        self.off();
    }
}
