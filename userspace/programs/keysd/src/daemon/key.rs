// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The worker of a security key. The key is opened for each thing it is
//! asked and closed after it, so that nothing of one request is left for the
//! next. A program that hangs up has the key stop blinking.

use std::io;
use std::os::fd::AsFd as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use keysd::protocol::{Done, Line, No, Person, PinState, Request, Why};
use security_key::Error;
use security_key::ctap::{Ask, Key, Make};
use security_key::hid::{REPORT, Reports, Waiting};
use sysapi::poll::{PollFd, poll_until};
use sysapi::wake::Wake;
use zeroize::Zeroizing;

use super::bus::{Bus, KeyLink};
use super::words;
use super::worker::{Answer, Call, Device, Knows, Seen, Ticket, Work, Worker};

/// The longest that one request keeps a key, with all that goes before and
/// after the 30 seconds a person has for the touch.
const LONGEST: Duration = Duration::from_secs(60);
/// The name that Linux's encrypted disks have for security keys, which
/// encrypt(8) took over. Linux may have a key hide a credential of this name
/// (`credProtect`).
const HIDES: &str = "io.systemd.cryptsetup";
/// The longest that a question without a person takes.
const PROMPT: Duration = Duration::from_secs(10);

/// A key's reports, which end when nobody wants the answer any more or a
/// key takes too long, however it spends the time.
struct Stoppable<'a> {
    link: Box<dyn KeyLink>,
    wake: &'a Wake,
    ticket: &'a Ticket,
    until: Instant,
    /// Whether the end was told. The key's last word is read after it.
    told: bool,
}

impl Reports for Stoppable<'_> {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        self.link.send(report)
    }

    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        loop {
            if !self.told && (self.ticket.is_left() || Instant::now() >= self.until) {
                self.told = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            if let Some(report) = self.link.receive(Instant::now())? {
                return Ok(Some(report));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            let next = if self.told { until } else { until.min(self.until) };
            let mut fds = [
                PollFd::new(self.link.as_fd(), libc::POLLIN),
                PollFd::new(self.wake.fd(), libc::POLLIN),
            ];
            let polled = poll_until(&mut fds, Some(next));
            self.wake.after(&polled, fds[1].revents());
            match polled {
                Err(err) if err.kind() != io::ErrorKind::Interrupted => return Err(err),
                _ => {}
            }
        }
    }
}

/// The worker.
pub struct KeyWorker {
    bus: Arc<dyn Bus>,
    device: Arc<Device>,
    /// Who was told that one try of the PIN is left, and may spend it.
    told: Option<u32>,
}

impl KeyWorker {
    pub fn new(bus: Arc<dyn Bus>, device: Arc<Device>) -> KeyWorker {
        KeyWorker { bus, device, told: None }
    }

    /// Opens the key, and takes note of what it is.
    fn open<'a>(
        &self,
        wake: &'a Wake,
        call: &'a Call,
        longest: Duration,
    ) -> Result<Key<Stoppable<'a>>, Error> {
        let link = self.bus.open_key(&self.device.plugged.name).map_err(Error::Device)?;
        let until = Instant::now() + longest;
        let ticket = &call.ticket;
        let mut key = Key::open(Stoppable { link, wake, ticket, until, told: false })?;
        self.see(&mut key)?;
        Ok(key)
    }

    /// Publishes the state of the PIN and the reader.
    fn see(&self, key: &mut Key<Stoppable<'_>>) -> Result<(), Error> {
        let set = key.info().client_pin;
        let pin = match set {
            None => PinState::Never,
            Some(false) => PinState::Unset,
            Some(true) if key.pin_tries()? == 0 => PinState::Blocked,
            Some(true) => PinState::Set,
        };
        self.device.see(Seen::Key(pin, key.info().uv == Some(true)));
        Ok(())
    }

    /// Does `with_pin`, which spends a try of the PIN if it is wrong. The
    /// last one is spent only for a user who was told that it is the last.
    fn spend<T>(
        &mut self,
        key: &mut Key<Stoppable<'_>>,
        user: u32,
        with_pin: impl FnOnce(&mut Key<Stoppable<'_>>) -> Result<T, Error>,
    ) -> Result<T, Spent> {
        if key.info().client_pin == Some(true) && key.pin_tries()? == 1 && self.told != Some(user) {
            self.told = Some(user);
            return Err(Spent::LastTry);
        }
        let result = with_pin(key);
        match &result {
            Ok(_) => self.told = None,
            Err(Error::WrongPin(Some(1))) => self.told = Some(user),
            Err(_) => {}
        }
        if matches!(result, Err(Error::PinBlocked)) {
            self.device.see(Seen::Key(PinState::Blocked, key.info().uv == Some(true)));
        }
        Ok(result?)
    }

    /// Carries out `request` for `user`.
    fn carry_out(
        &mut self,
        request: &Request,
        user: u32,
        wake: &Wake,
        call: &Call,
    ) -> Result<Done, Spent> {
        let mut key = self.open(wake, call, LONGEST)?;
        let mut told = false;
        // Once is enough for a person, and bounds what a key can have said.
        let mut waiting = |waiting| {
            if waiting == Waiting::Touch && !told {
                told = true;
                call.line(Line::Touch);
            }
        };
        match request {
            Request::Make { rp, user: (user_id, user_name), hash, person, exclude } => {
                let (pin, uv) = checked(person);
                let make = Make { rp, client_hash: hash, user_id, user_name, exclude, uv };
                let made = match pin {
                    Some(pin) => {
                        self.spend(&mut key, user, |key| key.make(&make, Some(pin), &mut waiting))?
                    }
                    None => key.make(&make, None, &mut waiting)?,
                };
                Ok(Done::Made {
                    auth_data: made.auth_data,
                    credential: made.credential,
                    secrets: made.hmac_secret,
                })
            }
            Request::Assert { rp, hash, person, salt, allow } => {
                let (pin, uv) = checked(person);
                let ask = Ask { rp, client_hash: hash, allow, salt: salt.as_ref(), uv };
                let asserted = match pin {
                    Some(pin) => {
                        self.spend(&mut key, user, |key| key.assert(&ask, Some(pin), &mut waiting))?
                    }
                    None => key.assert(&ask, None, &mut waiting)?,
                };
                Ok(Done::Asserted {
                    credential: asserted.credential,
                    auth_data: asserted.auth_data,
                    signature: asserted.signature,
                    secret: asserted.secret,
                })
            }
            Request::SetPin { new, .. } => {
                key.set_pin(new)?;
                self.see(&mut key)?;
                Ok(Done::Nothing)
            }
            Request::ChangePin { old, new, .. } => {
                self.spend(&mut key, user, |key| key.change_pin(old, new))?;
                Ok(Done::Nothing)
            }
            _ => Err(Spent::Key(Error::Unsupported)),
        }
    }

    fn knows(&self, request: &Request, wake: &Wake, call: &Call) -> Result<Knows, Error> {
        let Request::Assert { rp, allow, .. } = request else { return Ok(Knows::No) };
        let mut key = self.open(wake, call, PROMPT)?;
        match key.knows(rp, allow) {
            Ok(Some(_)) => Ok(Knows::Yes),
            // A name of its own alone, as the PIN costs another key a try.
            Ok(None) if rp == HIDES && key.info().extensions.iter().any(|e| e == "credProtect") => {
                Ok(Knows::WithPin)
            }
            Ok(None) => Ok(Knows::No),
            Err(Error::PinNeeded) => Ok(Knows::WithPin),
            Err(err) => Err(err),
        }
    }
}

/// Why a key was not done with something that takes its PIN.
enum Spent {
    Key(Error),
    /// One try is left, which the person did not know.
    LastTry,
}

impl From<Error> for Spent {
    fn from(err: Error) -> Spent {
        Spent::Key(err)
    }
}

/// The PIN that checks the person, or that the key's reader is to.
fn checked(person: &Person) -> (Option<&Zeroizing<String>>, bool) {
    match person {
        Person::Pin(pin) => (Some(pin), false),
        Person::Finger => (None, true),
    }
}

impl Worker for KeyWorker {
    fn work(&mut self, work: Work, user: u32, wake: &Wake, call: &Call) -> Result<Answer, No> {
        match work {
            Work::Look => {
                if let Err(err) = self.open(wake, call, PROMPT) {
                    self.device.see(Seen::Nothing);
                    return Err(words::key(&err, None));
                }
                Ok(Answer::Looked)
            }
            Work::Knows(request) => {
                let knows = self.knows(&request, wake, call);
                knows.map(Answer::Knows).map_err(|err| words::key(&err, Some(&request)))
            }
            Work::Do(request, _) => match self.carry_out(&request, user, wake, call) {
                Ok(done) => Ok(Answer::Done(done)),
                Err(Spent::Key(err)) => Err(words::key(&err, Some(&request))),
                Err(Spent::LastTry) => Err(No::new(Why::PinWrong, words::LAST_TRY_OF_KEY)),
            },
        }
    }

    fn rest(&mut self, wake: &Wake) {
        wake.wait(None);
    }

    fn end(&mut self) {}
}
