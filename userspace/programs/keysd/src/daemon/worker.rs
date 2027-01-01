// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A thread for each device, which alone speaks to it, and what it is given
//! to do: one thing after another, each for a connection that waits for it
//! and may leave. So a key that waits for a touch, or a device that never
//! answers, holds nobody up who wants another one.

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use keysd::protocol::{CardState, Done, KeyId, Line, No, PinState, Request, Why};
use smart_card::piv::PivKey;
use sysapi::wake::{Poke, Wake};

use super::bus::{Bus, Kind, Plugged};
use super::card::CardWorker;
use super::key::KeyWorker;
use super::people::{People, Seat};

/// What a thread of keysd's has for its stack. The deepest go through a
/// device's answers and elliptic curves.
pub const STACK: usize = 512 * 1024;

/// A lock whose holder panicked guards what each change leaves whole.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Something for a device to do.
pub enum Work {
    /// To see what it is, so that [`Device::seen`] says it.
    Look,
    /// To say whether it may hold one of the credentials of this
    /// [`Request::Assert`].
    Knows(Arc<Request>),
    /// To carry out this request, for the person in this seat.
    Do(Arc<Request>, Seat),
}

/// What came of [`Work`] that was done.
pub enum Answer {
    /// The device was looked at.
    Looked,
    /// Whether a key knows a credential.
    Knows(Knows),
    /// The request was carried out.
    Done(Done),
}

/// Whether a security key knows one of the credentials it was asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knows {
    Yes,
    No,
    /// It says so only once it has the PIN.
    WithPin,
}

/// A key on a card, with the name that requests give it.
#[derive(Debug)]
pub struct CardKey {
    pub id: KeyId,
    pub key: PivKey,
}

/// What a device was when it was last looked at.
#[derive(Clone, Default)]
pub enum Seen {
    /// Nothing is known, or not any more.
    #[default]
    Nothing,
    /// A security key: its PIN, and whether it knows a finger.
    Key(PinState, bool),
    /// A reader without a card.
    Empty,
    /// A reader with a card that is none of PIV's.
    Unknown,
    /// A PIV card: its keys, and the user it is unlocked for.
    Card(Arc<Vec<CardKey>>, Option<u32>),
}

/// What a worker tells whoever asked.
pub enum Said {
    /// A line for the person, before the end.
    Line(Line),
    /// The end.
    End(Result<Answer, No>),
}

const WAITS: u8 = 0;
const BEGUN: u8 = 1;
const LEFT: u8 = 2;

/// Whether work has begun, and whether whoever asked still waits for it.
#[derive(Default)]
pub struct Ticket(AtomicU8);

impl Ticket {
    /// Begins the work, unless whoever asked left.
    fn begin(&self) -> bool {
        self.0.compare_exchange(WAITS, BEGUN, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }

    /// Leaves work alone that has not begun. Whether it had not: then it
    /// never does.
    pub fn give_up(&self) -> bool {
        self.0.compare_exchange(WAITS, LEFT, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }

    /// Leaves the work, begun or not.
    pub fn leave(&self) {
        self.0.store(LEFT, Ordering::SeqCst);
    }

    /// Whether whoever asked left.
    pub fn is_left(&self) -> bool {
        self.0.load(Ordering::SeqCst) == LEFT
    }
}

/// The way back to whoever asked. It gives an end in any case, so that
/// nobody waits for a device that went.
pub struct Call {
    pub ticket: Arc<Ticket>,
    to: Sender<Said>,
    poke: Arc<Poke>,
    ended: bool,
}

impl Call {
    fn say(&self, said: Said) {
        // Whoever left hears nothing more.
        let _ = self.to.send(said);
        self.poke.wake();
    }

    pub fn line(&self, line: Line) {
        self.say(Said::Line(line));
    }

    fn end(mut self, result: Result<Answer, No>) {
        self.ended = true;
        self.say(Said::End(result));
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        if !self.ended {
            let words = "It was unplugged. Plug it in again and retry.";
            self.say(Said::End(Err(No::new(Why::Absent, words))));
        }
    }
}

/// Work on its way to a device.
struct Job {
    work: Work,
    user: u32,
    call: Call,
}

/// Work that somebody waits for.
pub struct Pending {
    pub device: Arc<Device>,
    pub ticket: Arc<Ticket>,
    pub said: Receiver<Said>,
}

/// A device that is plugged in, and the way to its worker.
pub struct Device {
    pub plugged: Plugged,
    jobs: Sender<Job>,
    poke: Poke,
    /// Whether it was unplugged, or keysd ends.
    gone: AtomicBool,
    /// Whether the worker does something.
    at_work: AtomicBool,
    /// What it was, and when it was looked at.
    seen: Mutex<(Seen, Option<Instant>)>,
}

/// What every worker needs.
#[derive(Clone)]
pub struct Around {
    pub bus: Arc<dyn Bus>,
    pub people: Arc<dyn People>,
}

/// One of the two kinds of worker.
pub trait Worker {
    /// Does `work` for `user`.
    fn work(&mut self, work: Work, user: u32, wake: &Wake, call: &Call) -> Result<Answer, No>;

    /// Waits until `wake` is woken, and keeps an eye on the device.
    fn rest(&mut self, wake: &Wake);

    /// Leaves the device as somebody else may find it.
    fn end(&mut self);
}

impl Device {
    /// Starts the worker of the device `plugged`. What is sent on `alive`
    /// is nothing: the worker drops it as it ends.
    ///
    /// # Errors
    ///
    /// If there is no room for a thread.
    pub fn start(plugged: Plugged, around: Around, alive: Sender<()>) -> io::Result<Arc<Device>> {
        let wake = Wake::new()?;
        let (jobs, queue) = mpsc::channel();
        let device = Arc::new(Device {
            plugged,
            jobs,
            poke: wake.poke()?,
            gone: AtomicBool::new(false),
            at_work: AtomicBool::new(false),
            seen: Mutex::default(),
        });
        let worked = Arc::clone(&device);
        let builder = thread::Builder::new().name(device.plugged.name.clone()).stack_size(STACK);
        builder.spawn(move || {
            let _alive = alive;
            let mut worker: Box<dyn Worker> = match worked.plugged.kind {
                Kind::Key => Box::new(KeyWorker::new(around.bus, Arc::clone(&worked))),
                Kind::Reader => Box::new(CardWorker::new(around, Arc::clone(&worked))),
            };
            worked.serve(&mut *worker, &queue, &wake);
        })?;
        Ok(device)
    }

    fn serve(&self, worker: &mut dyn Worker, queue: &Receiver<Job>, wake: &Wake) {
        while !self.gone.load(Ordering::SeqCst) {
            match queue.try_recv() {
                Ok(job) if job.call.ticket.begin() => {
                    self.at_work.store(true, Ordering::SeqCst);
                    let result = worker.work(job.work, job.user, wake, &job.call);
                    self.at_work.store(false, Ordering::SeqCst);
                    job.call.end(result);
                }
                Ok(_left) => {}
                Err(TryRecvError::Empty) => worker.rest(wake),
                Err(TryRecvError::Disconnected) => break,
            }
        }
        worker.end();
    }

    /// Gives the device `work` for `user`, whose end wakes through `poke`.
    pub fn ask(self: &Arc<Device>, work: Work, user: u32, poke: &Arc<Poke>) -> Pending {
        let ticket = Arc::<Ticket>::default();
        let (to, said) = mpsc::channel();
        let call = Call { ticket: Arc::clone(&ticket), to, poke: Arc::clone(poke), ended: false };
        // A worker that ended sends the job back, whose drop is its answer.
        drop(self.jobs.send(Job { work, user, call }));
        self.poke.wake();
        Pending { device: Arc::clone(self), ticket, said }
    }

    /// Has the worker look whether what it holds still holds.
    pub fn nudge(&self) {
        self.poke.wake();
    }

    /// Has the worker end.
    pub fn leave(&self) {
        self.gone.store(true, Ordering::SeqCst);
        self.poke.wake();
    }

    pub fn is_key(&self) -> bool {
        self.plugged.kind == Kind::Key
    }

    pub fn is_at_work(&self) -> bool {
        self.at_work.load(Ordering::SeqCst)
    }

    pub fn seen(&self) -> Seen {
        lock(&self.seen).0.clone()
    }

    pub fn see(&self, seen: Seen) {
        *lock(&self.seen) = (seen, Some(Instant::now()));
    }

    /// Whether it was looked at within `time`.
    pub fn was_seen_within(&self, time: Duration) -> bool {
        lock(&self.seen).1.is_some_and(|at| at.elapsed() < time)
    }

    /// The card's key `id` if it has one, and whether the card is unlocked
    /// for `user`.
    pub fn has(&self, id: &KeyId, user: u32) -> Option<bool> {
        match self.seen() {
            Seen::Card(keys, holder) => {
                keys.iter().any(|key| key.id == *id).then_some(holder == Some(user))
            }
            _ => None,
        }
    }

    /// The device as `user` is told of it.
    pub fn line(&self, user: u32) -> Line {
        let name = self.plugged.name.clone();
        let state = match (self.seen(), self.plugged.kind) {
            (Seen::Key(pin, finger), _) => return Line::Fido { name, pin, finger },
            // One that did not answer is as useless as one too old.
            (_, Kind::Key) => return Line::Fido { name, pin: PinState::Never, finger: false },
            (Seen::Empty, _) => CardState::Empty,
            (Seen::Card(_, holder), _) if holder == Some(user) => CardState::Mine,
            (Seen::Card(..), _) => CardState::Locked,
            (Seen::Nothing | Seen::Unknown, _) => CardState::Unknown,
        };
        Line::Card { name, state }
    }
}

/// Some of the devices, by their names.
pub type Devices = BTreeMap<String, Arc<Device>>;
