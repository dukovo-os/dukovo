// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One connection: who asks is told from the kernel, what they may ask is
//! decided here, and the devices do it. While one does, the connection
//! passes on what the person is to do, and if the program hangs up, the
//! device is told to stop.

use std::io::{self, Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use keysd::protocol::{Done, KeyId, LINE_MAX, Line, No, Request, Why};
use sysapi::deadline::Deadline;
use sysapi::poll::{PollFd, poll_until};
use sysapi::wake::{Poke, Wake};
use zeroize::Zeroizing;

use super::bus::Plugged;
use super::people::{Seat, Who};
use super::server::Server;
use super::words;
use super::worker::{Answer, Device, Knows, Pending, Said, Seen, Work};

/// The most requests of one connection.
const REQUESTS_MAX: usize = 65536;
/// The most credentials that a security key is asked about at once.
const CREDENTIALS_MAX: usize = 64;

/// How long the rest of a line may take once it has begun, and an answer's
/// line to be taken.
const LINE: Duration = Duration::from_secs(5);
/// How long the things that a person or a device is waited for may take.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// A person to plug in a security key.
    pub insert: Duration,
    /// A device to begin, when it does something else.
    pub turn: Duration,
    /// The same for what wants a touch, which the other thing may as well.
    pub turn_of_touch: Duration,
    /// The devices to say what they are.
    pub look: Duration,
    /// A reader that was looked at for a list before it is for another. To
    /// look gives the card power, which anybody could have it get without
    /// end.
    pub again: Duration,
}

impl Default for Times {
    fn default() -> Times {
        Times {
            insert: Duration::from_secs(30),
            turn: Duration::from_secs(10),
            turn_of_touch: Duration::from_secs(30),
            look: Duration::from_secs(5),
            again: Duration::from_secs(2),
        }
    }
}

/// Why a request has no answer but a refusal, or none at all.
enum Stop {
    No(No),
    /// The program hung up.
    Gone,
}

impl From<No> for Stop {
    fn from(no: No) -> Stop {
        Stop::No(no)
    }
}

fn refusal(why: Why, words: &str) -> Stop {
    Stop::No(No::new(why, words))
}

/// Tells the program at the other end of `stream`, for which there is no
/// room, so.
pub fn turn_away(stream: &UnixStream) {
    let line = No::new(Why::Busy, words::TOO_MANY).line();
    // It may be gone already, and nothing waits for it to read this.
    let _ = stream.set_nonblocking(true).and_then(|()| (&mut &*stream).write_all(line.as_bytes()));
}

/// What a program sent, in lines. A line may hold a PIN, so that nothing of
/// one is left behind in memory.
#[derive(Default)]
struct Sent(Zeroizing<Vec<u8>>);

impl Sent {
    /// The first whole line, which is taken out.
    fn line(&mut self) -> Option<Zeroizing<Vec<u8>>> {
        let end = self.0.iter().position(|&byte| byte == b'\n')?;
        let line = Zeroizing::new(self.0[..end].to_vec());
        self.0 = Zeroizing::new(self.0[end + 1..].to_vec());
        Some(line)
    }

    /// Adds `bytes`. The old place is wiped, which growing would not do.
    fn add(&mut self, bytes: &[u8]) {
        self.0 = Zeroizing::new([&self.0, bytes].concat());
    }
}

/// Waits for what may be woken with a [`Poke`], for the other end of a
/// stream to hang up, and for a time.
struct Waiter {
    stream: UnixStream,
    wake: Wake,
}

impl Waiter {
    /// Waits until something may have changed, or until `until`.
    fn wait(&self, until: Option<Instant>) -> Result<(), Stop> {
        // Asked for no event, as another request may wait to be read, which
        // is none of the one that is carried out.
        let mut fds =
            [PollFd::new(self.stream.as_fd(), 0), PollFd::new(self.wake.fd(), libc::POLLIN)];
        let polled = poll_until(&mut fds, until);
        self.wake.after(&polled, fds[1].revents());
        match polled {
            Err(err) if err.kind() != io::ErrorKind::Interrupted => Err(Stop::Gone),
            _ if fds[0].revents() != 0 => Err(Stop::Gone),
            _ => Ok(()),
        }
    }
}

/// Work that is left undone once nobody waits for it.
struct Asked(Pending);

impl Drop for Asked {
    fn drop(&mut self) {
        self.0.ticket.leave();
        self.0.device.nudge();
    }
}

/// A connection.
pub struct Connection<'a> {
    server: &'a Server,
    who: Who,
    waiter: Waiter,
    poke: Arc<Poke>,
    sent: Sent,
    /// The device that the request in hand is carried out by, for the log.
    on: Option<String>,
}

impl<'a> Connection<'a> {
    /// A connection of `who` on `stream`.
    ///
    /// # Errors
    ///
    /// When there is no room for its descriptors.
    pub fn new(server: &'a Server, stream: UnixStream, who: Who) -> io::Result<Connection<'a>> {
        stream.set_nonblocking(true)?;
        let wake = Wake::new()?;
        let poke = Arc::new(wake.poke()?);
        server.tell(&poke);
        let waiter = Waiter { stream, wake };
        Ok(Connection { server, who, waiter, poke, sent: Sent::default(), on: None })
    }

    /// Answers one request after another until the program hangs up.
    pub fn serve(&mut self) {
        for _ in 0..REQUESTS_MAX {
            let Some(line) = self.line() else { return };
            let request =
                std::str::from_utf8(&line).ok().and_then(|line| Request::parse(line).ok());
            drop(line);
            let answer = match request {
                None => Err(refusal(Why::Failed, words::MALFORMED)),
                Some(request) => {
                    let what = name(&request);
                    self.on = None;
                    let answer = self.answer(request);
                    self.log(what, &answer);
                    answer
                }
            };
            let sent = match &answer {
                Ok(done) => self.send(&done.line()),
                Err(Stop::No(no)) => self.send(&no.line()),
                Err(Stop::Gone) => return,
            };
            if sent.is_err() {
                return;
            }
        }
    }

    /// The next line that the program sends. None once it hung up, or sent
    /// one too long or too slowly.
    fn line(&mut self) -> Option<Zeroizing<Vec<u8>>> {
        let mut until = None;
        loop {
            if let Some(line) = self.sent.line() {
                return Some(line);
            }
            if self.sent.0.len() >= LINE_MAX {
                return None;
            }
            if !self.sent.0.is_empty() {
                until = until.or_else(|| Some(Instant::now() + LINE));
            }
            let mut fds = [PollFd::new(self.waiter.stream.as_fd(), libc::POLLIN)];
            match poll_until(&mut fds, until) {
                Ok(0) => return None,
                Err(err) if err.kind() != io::ErrorKind::Interrupted => return None,
                _ => {}
            }
            let mut bytes = Zeroizing::new([0; 4096]);
            match (&self.waiter.stream).read(&mut bytes[..]) {
                Ok(0) => return None,
                Ok(count) => self.sent.add(&bytes[..count]),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => return None,
            }
        }
    }

    fn send(&self, line: &str) -> Result<(), Stop> {
        let sent = Deadline::new(&self.waiter.stream, LINE)
            .and_then(|mut stream| stream.write_all(line.as_bytes()));
        sent.map_err(|_| Stop::Gone)
    }

    /// Writes down who asked for `what` and how it ended. Looking is not
    /// written down unless it was refused.
    fn log(&self, what: &str, answer: &Result<Done, Stop>) {
        let end = match answer {
            Ok(_) if matches!(what, "list" | "card-keys") => return,
            Ok(_) => "done".into(),
            Err(Stop::No(no)) => format!("{}: {}", no.why.word(), no.words),
            Err(Stop::Gone) => "the program hung up".into(),
        };
        let on = self.on.as_deref().map_or_default(|on| format!(" on {on}"));
        let Who { user, process, .. } = self.who;
        self.server.log(user, &format!("user {user}, process {process}: {what}{on}: {end}"));
    }

    /// Decides whether `request` may be asked, and has it carried out.
    fn answer(&mut self, request: Request) -> Result<Done, Stop> {
        let of_system = matches!(
            request,
            Request::Make { .. } | Request::Assert { .. } | Request::Prove { .. }
        );
        if of_system && !self.who.is_root() {
            return Err(refusal(Why::Refused, words::SYSTEM_ONLY));
        }
        if let Request::List = request {
            return self.list();
        }
        let seat = self.server.around().people.seat(&self.who);
        let seat = seat.ok_or_else(|| refusal(Why::Refused, words::NOT_HERE))?;
        let request = Arc::new(request);
        match &*request {
            Request::Make { exclude: credentials, .. }
            | Request::Assert { allow: credentials, .. }
                if credentials.len() > CREDENTIALS_MAX =>
            {
                Err(refusal(Why::Failed, words::MALFORMED))
            }
            Request::List => self.list(),
            Request::Make { .. } => self.make(&request, seat),
            Request::Assert { .. } => self.assert(&request, seat),
            Request::CardKeys => self.card_keys(),
            Request::Unlock { .. } => self.unlock(&request, seat),
            Request::Lock => self.lock(&request),
            Request::Prove { key, .. }
            | Request::Sign { key, .. }
            | Request::Decrypt { key, .. } => {
                let card = self.card_with(key)?;
                self.carry_out(&card, &request, seat, self.server.times().turn)
            }
            Request::SetPin { name, .. } | Request::ChangePin { name, .. } => {
                let (devices, _) = self.server.devices();
                let device = devices.iter().find(|device| device.plugged.name == *name);
                let device = device.ok_or_else(|| refusal(Why::Absent, words::NO_SUCH_DEVICE))?;
                self.carry_out(device, &request, seat, self.server.times().turn)
            }
        }
    }

    fn ask(&self, device: &Arc<Device>, work: Work) -> Asked {
        Asked(device.ask(work, self.who.user, &self.poke))
    }

    /// What came of `asked`, whose lines are passed on, or none once `until`
    /// has passed.
    fn hear(
        &self,
        asked: &Asked,
        until: Option<Instant>,
    ) -> Result<Option<Result<Answer, No>>, Stop> {
        loop {
            match asked.0.said.try_recv() {
                Ok(Said::Line(line)) => self.send(&line.line())?,
                Ok(Said::End(result)) => return Ok(Some(result)),
                Err(TryRecvError::Disconnected) => {
                    return Ok(Some(Err(No::new(Why::Failed, words::BUSY))));
                }
                Err(TryRecvError::Empty) => {
                    if until.is_some_and(|until| Instant::now() >= until) {
                        return Ok(None);
                    }
                    self.waiter.wait(until)?;
                }
            }
        }
    }

    /// What came of `asked`, which has until `turn` to begin. Once it has,
    /// the worker sees to its end.
    fn finish(&self, asked: &Asked, turn: Instant) -> Result<Answer, Stop> {
        let result = match self.hear(asked, Some(turn))? {
            Some(result) => result,
            None if asked.0.ticket.give_up() => Err(No::new(Why::Busy, words::BUSY)),
            None => self.hear(asked, None)?.unwrap_or(Ok(Answer::Looked)),
        };
        Ok(result?)
    }

    /// Has `device` carry out `request`, for which it has `turn` to begin.
    fn carry_out(
        &mut self,
        device: &Arc<Device>,
        request: &Arc<Request>,
        seat: Seat,
        turn: Duration,
    ) -> Result<Done, Stop> {
        self.on = Some(device.plugged.name.clone());
        let asked = self.ask(device, Work::Do(Arc::clone(request), seat));
        match self.finish(&asked, Instant::now() + turn)? {
            Answer::Done(done) => Ok(done),
            Answer::Looked | Answer::Knows(_) => Err(refusal(Why::Failed, words::MALFORMED)),
        }
    }

    /// Has each of `devices` say what it is, all at once, as one of them may
    /// never answer.
    fn look<'d>(&self, devices: impl Iterator<Item = &'d Arc<Device>>) -> Result<(), Stop> {
        let until = Instant::now() + self.server.times().look;
        let asked: Vec<Asked> = devices.map(|device| self.ask(device, Work::Look)).collect();
        for asked in &asked {
            // What a device that did not answer is, its line says.
            self.hear(asked, Some(until))?;
        }
        Ok(())
    }

    /// `list`.
    fn list(&self) -> Result<Done, Stop> {
        let (devices, _) = self.server.devices();
        // A security key stays what it was, and a device at work on
        // something else says nothing else before that ends.
        self.look(devices.iter().filter(|device| match device.seen() {
            Seen::Nothing => true,
            Seen::Key(..) => false,
            _ => !device.is_at_work() && !device.was_seen_within(self.server.times().again),
        }))?;
        for device in &devices {
            self.send(&device.line(self.who.user).line())?;
        }
        Ok(Done::Nothing)
    }

    /// The card readers, after each was looked at.
    fn readers(&self) -> Result<Vec<Arc<Device>>, Stop> {
        let (mut devices, _) = self.server.devices();
        devices.retain(|device| !device.is_key());
        self.look(devices.iter())?;
        Ok(devices)
    }

    /// `card-keys`.
    fn card_keys(&self) -> Result<Done, Stop> {
        for reader in self.readers()? {
            let Seen::Card(keys, _) = reader.seen() else { continue };
            for key in keys.iter() {
                let line = Line::Key {
                    reader: reader.plugged.name.clone(),
                    slot: key.key.slot.to_string(),
                    algorithm: key.key.algorithm.word().into(),
                    public: key.key.public.clone(),
                    certificate: key.key.certificate.clone(),
                };
                self.send(&line.line())?;
            }
        }
        Ok(Done::Nothing)
    }

    /// The reader with the card that has the key `id`, one that is unlocked
    /// for whoever asks first.
    fn card_with(&self, id: &KeyId) -> Result<Arc<Device>, Stop> {
        let user = self.who.user;
        let (devices, _) = self.server.devices();
        let unlocked = devices.into_iter().find(|device| device.has(id, user) == Some(true));
        if let Some(device) = unlocked {
            return Ok(device);
        }
        let readers = self.readers()?;
        readers
            .into_iter()
            .filter_map(|reader| Some((reader.has(id, user)?, reader)))
            .max_by_key(|(unlocked, _)| *unlocked)
            .map(|(_, reader)| reader)
            .ok_or_else(|| refusal(Why::Absent, words::NO_SUCH_KEY))
    }

    /// `unlock`: the one card that is not unlocked for whoever asks, or else
    /// the one that is, whose PIN is then asked again. With several cards,
    /// the PIN might go to the wrong one and cost it a try.
    fn unlock(&mut self, request: &Arc<Request>, seat: Seat) -> Result<Done, Stop> {
        let user = self.who.user;
        let cards = self.readers()?.into_iter().filter_map(|reader| match reader.seen() {
            Seen::Card(_, holder) => Some((holder == Some(user), reader)),
            _ => None,
        });
        let (own, locked): (Vec<_>, Vec<_>) = cards.partition(|(own, _)| *own);
        match (&locked[..], &own[..]) {
            ([(_, card)], _) | ([], [(_, card)]) => {
                self.carry_out(card, request, seat, self.server.times().turn)
            }
            ([], []) => Err(refusal(Why::Absent, words::NO_CARD)),
            _ => Err(refusal(Why::Refused, words::SEVERAL_CARDS)),
        }
    }

    /// `lock`: every card that is unlocked for whoever asks, or for root any.
    fn lock(&mut self, request: &Arc<Request>) -> Result<Done, Stop> {
        let Who { user, .. } = self.who;
        for device in self.server.devices().0 {
            if matches!(device.seen(), Seen::Card(_, Some(holder)) if holder == user || user == 0) {
                self.carry_out(&device, request, Seat::Root, self.server.times().turn)?;
            }
        }
        Ok(Done::Nothing)
    }

    /// Waits until the devices are not those of change number `changes` any
    /// more. Whether they were not before `until`.
    fn wait_for_device(&self, changes: u64, until: Instant) -> Result<bool, Stop> {
        loop {
            if self.server.devices().1 != changes {
                return Ok(true);
            }
            if Instant::now() >= until {
                return Ok(false);
            }
            self.waiter.wait(Some(until))?;
        }
    }

    /// `make`: with the one security key that is plugged in, or is soon.
    fn make(&mut self, request: &Arc<Request>, seat: Seat) -> Result<Done, Stop> {
        let times = self.server.times();
        let until = Instant::now() + times.insert;
        let mut told = false;
        loop {
            let (mut keys, changes) = self.server.devices();
            keys.retain(|device| device.is_key());
            match &keys[..] {
                [key] => return self.carry_out(key, request, seat, times.turn_of_touch),
                [] => {}
                _ => return Err(refusal(Why::Refused, words::SEVERAL_KEYS)),
            }
            if !told {
                told = true;
                self.send(&Line::Insert.line())?;
            }
            if !self.wait_for_device(changes, until)? {
                return Err(refusal(Why::Timeout, words::NOT_PLUGGED_IN));
            }
        }
    }

    /// `assert`: with the one security key that knows one of the
    /// credentials. The PIN goes to no other, where it might cost a try, so
    /// of two that do, one must go.
    fn assert(&mut self, request: &Arc<Request>, seat: Seat) -> Result<Done, Stop> {
        let times = self.server.times();
        let until = Instant::now() + times.insert;
        let mut turn = Instant::now() + times.look;
        let mut others: Vec<Plugged> = Vec::new();
        let mut why_not = refusal(Why::Timeout, words::NOT_PLUGGED_IN);
        let mut told = false;
        loop {
            let (mut keys, changes) = self.server.devices();
            keys.retain(|device| device.is_key() && !others.contains(&device.plugged));
            let found = self.who_knows(request, &keys, turn)?;
            for (other, why) in found.others {
                others.push(other);
                why_not = Stop::No(why);
            }
            match (&found.known[..], found.busy) {
                ([key], _) => return self.carry_out(key, request, seat, times.turn_of_touch),
                ([], Some(busy)) if Instant::now() >= until => return Err(Stop::No(busy)),
                ([], Some(_)) => {
                    turn = until;
                    continue;
                }
                ([], None) => {}
                _ => return Err(refusal(Why::Refused, words::SEVERAL_KEYS)),
            }
            if !told {
                told = true;
                self.send(&Line::Insert.line())?;
            }
            if !self.wait_for_device(changes, until)? {
                return Err(why_not);
            }
        }
    }

    /// Asks each of `keys` whether it knows a credential of `request`.
    fn who_knows(
        &self,
        request: &Arc<Request>,
        keys: &[Arc<Device>],
        turn: Instant,
    ) -> Result<Found, Stop> {
        let asked: Vec<Asked> =
            keys.iter().map(|key| self.ask(key, Work::Knows(Arc::clone(request)))).collect();
        let mut found = Found::default();
        let mut with_pin = Vec::new();
        for asked in &asked {
            let device = &asked.0.device;
            match self.finish(asked, turn) {
                Ok(Answer::Knows(Knows::Yes)) => found.known.push(Arc::clone(device)),
                Ok(Answer::Knows(Knows::WithPin)) => with_pin.push(Arc::clone(device)),
                Err(Stop::Gone) => return Err(Stop::Gone),
                Err(Stop::No(no)) if no.why == Why::Busy => found.busy = Some(no),
                Err(Stop::No(no)) => found.others.push((device.plugged.clone(), no)),
                Ok(_) => {
                    let no = No::new(Why::Absent, words::NOT_REGISTERED);
                    found.others.push((device.plugged.clone(), no));
                }
            }
        }
        if found.known.is_empty() {
            found.known = with_pin;
        }
        Ok(found)
    }
}

/// Which security keys know a credential.
#[derive(Default)]
struct Found {
    /// Those that do, or if none says so, those that may.
    known: Vec<Arc<Device>>,
    /// Those that do not, and why not.
    others: Vec<(Plugged, No)>,
    /// The refusal of one that had no time to say.
    busy: Option<No>,
}

/// The name of `request`, for the log.
fn name(request: &Request) -> &'static str {
    match request {
        Request::List => "list",
        Request::Make { .. } => "make",
        Request::Assert { .. } => "assert",
        Request::Prove { .. } => "prove",
        Request::CardKeys => "card-keys",
        Request::Unlock { .. } => "unlock",
        Request::Lock => "lock",
        Request::Sign { .. } => "sign",
        Request::Decrypt { .. } => "decrypt",
        Request::SetPin { .. } => "set-pin",
        Request::ChangePin { .. } => "change-pin",
    }
}
