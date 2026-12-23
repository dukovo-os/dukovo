// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! actionsd's side of `dukovo_consent_v1` (ADR 1048): the cards it has
//! shown and what the person answered them, what each client is doing,
//! and what only the window server knows of the session. An app's side of
//! `dukovo_app_actions_v1`, which asks for actionsd, is here too.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use sysapi::memory::MemoryFile;
use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind, bind_with, request, string, text};
use crate::consent::{
    APP_ACTIONS, Answer, CONSENT, FILE_MOST, How, Rule, TEXT_MOST, app_actions, card, object::*,
};

/// What the window server told actionsd.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The login session the window server serves: 0 for a desktop
    /// started at a console.
    Session(u64),
    /// This process is a terminal the system started.
    Terminal(u64),
    /// The session was locked, or unlocked.
    Locked(bool),
    /// The answer to [`Consent::start`].
    Started {
        /// The serial of the request.
        serial: u32,
        /// The process of the app's runner, or 0.
        process: u64,
        /// Why there is none, in words for the person.
        why: String,
    },
    /// The answer to [`Consent::typed`].
    WasTyped {
        /// The serial of the request.
        serial: u32,
        /// Whether the person pressed Enter there.
        typed: bool,
    },
    /// The answer to [`Consent::ask_rule`].
    Rule {
        /// The serial of the request.
        serial: u32,
        /// What the person's managers allow.
        rule: Rule,
    },
    /// An app asks for an administrator's rights: [`Consent::who_asked`]
    /// is to answer.
    WhoAsks {
        /// The serial that the answer carries.
        serial: u32,
        /// The app's bundle ID.
        app: String,
    },
    /// The program of this process asks for actionsd to connect to it.
    AppWants(u64),
}

/// What the window server told of one card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardTold {
    /// The card shows now.
    Shown,
    /// The person's answer, or why there is none.
    Answered {
        /// The answer.
        answer: Answer,
        /// The place of the app picked, or 0 for a card with no list.
        choice: u32,
    },
}

/// What an object heard since it was last asked, each with its place among
/// all that a [`Consent`] and its cards heard.
#[derive(Debug)]
struct Hears<T> {
    told: Mutex<Vec<(u64, T)>>,
    /// How many things they all heard.
    count: Arc<AtomicU64>,
}

impl<T> Hears<T> {
    fn new(count: Arc<AtomicU64>) -> Hears<T> {
        Hears { told: Mutex::new(Vec::new()), count }
    }

    fn push(&self, told: Option<T>) {
        let told = told.map(|told| (self.count.fetch_add(1, Ordering::Relaxed), told));
        self.told.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
    }

    fn take(&self) -> Vec<(u64, T)> {
        core::mem::take(&mut *self.told.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The number whose halves are `high` and `low`.
fn long(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// The two arguments of a number of 64 bits, its high half first.
fn halves<Id, Fd>(number: u64) -> [Argument<Id, Fd>; 2] {
    // Each cast takes the 32 bits it is meant to.
    [Argument::Uint((number >> 32) as u32), Argument::Uint(number as u32)]
}

impl ObjectData for Hears<Told> {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let told = match (event.opcode, &event.args[..]) {
            (SESSION, &[Argument::Uint(high), Argument::Uint(low)]) => {
                Some(Told::Session(long(high, low)))
            }
            (TERMINAL, &[Argument::Uint(high), Argument::Uint(low)]) => {
                Some(Told::Terminal(long(high, low)))
            }
            (LOCKED, &[Argument::Uint(locked)]) => Some(Told::Locked(locked != 0)),
            (
                STARTED,
                [
                    Argument::Uint(serial),
                    Argument::Uint(high),
                    Argument::Uint(low),
                    Argument::Str(Some(why)),
                ],
            ) => Some(Told::Started {
                serial: *serial,
                process: long(*high, *low),
                why: string(why),
            }),
            (WAS_TYPED, &[Argument::Uint(serial), Argument::Uint(typed)]) => {
                Some(Told::WasTyped { serial, typed: typed != 0 })
            }
            (RULE, &[Argument::Uint(serial), Argument::Uint(rule)]) => {
                Some(Told::Rule { serial, rule: Rule::of(rule) })
            }
            (WHO_ASKS, [Argument::Uint(serial), Argument::Str(Some(app))]) => {
                Some(Told::WhoAsks { serial: *serial, app: string(app) })
            }
            (APP_WANTS, &[Argument::Uint(high), Argument::Uint(low)]) => {
                Some(Told::AppWants(long(high, low)))
            }
            _ => None,
        };
        self.push(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

impl ObjectData for Hears<CardTold> {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let told = match (event.opcode, &event.args[..]) {
            (card::SHOWN, []) => Some(CardTold::Shown),
            (card::ANSWERED, &[Argument::Uint(answer), Argument::Uint(choice)]) => {
                Some(CardTold::Answered { answer: Answer::of(answer), choice })
            }
            _ => None,
        };
        self.push(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// actionsd's object for asking the person. Dropping it ends it: every
/// card goes unanswered and every mark goes.
#[derive(Debug)]
pub struct Consent {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears<Told>>,
}

/// A card that asks the person. Dropping it withdraws a card that is
/// not answered.
#[derive(Debug)]
pub struct Card {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears<CardTold>>,
}

/// Checks a text of a request: not over [`TEXT_MOST`] bytes, with no
/// zero byte.
fn checked(said: &str) -> Result<(), NotSent> {
    if said.len() > TEXT_MOST {
        return Err(NotSent::TooLong);
    }
    if said.contains('\0') {
        return Err(NotSent::ZeroByte);
    }
    Ok(())
}

/// Sealed memory that holds `bytes`, which nobody can write once it is
/// given.
fn sealed(bytes: &[u8]) -> io::Result<OwnedFd> {
    // A mapping has at least one byte.
    let len = bytes.len().max(1);
    let mut file = MemoryFile::new()?;
    file.set_len(len as u64)?;
    let (mut mapping, descriptor) = file.seal_and_give(len)?;
    mapping.bytes_mut()[..bytes.len()].copy_from_slice(bytes);
    Ok(descriptor)
}

impl Consent {
    /// Binds the object from the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<Consent, NotSent> {
        let hears = Arc::new(Hears::new(Arc::default()));
        let object = bind_with(backend, registry, global, &CONSENT, hears.clone())?;
        Ok(Consent { backend: backend.clone(), object, hears })
    }

    fn send(
        &self,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, std::os::fd::RawFd>>,
    ) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// Has a card shown for the client `client`, whose file is `bytes`.
    /// With `follows`, it takes the place of the client's last card,
    /// which the person has just said yes to.
    ///
    /// # Errors
    ///
    /// What making the memory of the file fails with, and a [`NotSent`]
    /// inside an error: [`NotSent::TooLong`] for a file over
    /// [`FILE_MOST`] bytes, and [`NotSent::Gone`] when the connection
    /// is.
    pub fn card(&self, client: u32, follows: bool, bytes: &[u8]) -> io::Result<Card> {
        if bytes.len() > FILE_MOST {
            return Err(io::Error::other(NotSent::TooLong));
        }
        let file = sealed(bytes)?;
        // No file is over FILE_MOST bytes, which fits in 32 bits.
        let size = bytes.len() as u32;
        let args = [
            Argument::NewId(ObjectId::null()),
            Argument::Uint(client),
            Argument::Uint(u32::from(follows)),
            Argument::Fd(file.as_raw_fd()),
            Argument::Uint(size),
        ];
        let hears = Arc::new(Hears::new(self.hears.count.clone()));
        let makes = Some(hears.clone() as Arc<dyn ObjectData>);
        let object = request(&self.backend, &self.object, CARD, args, makes, None)
            .map_err(io::Error::other)?;
        Ok(Card { backend: self.backend.clone(), object, hears })
    }

    /// Says what the client `client` is doing now, under its name.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when a text is over [`TEXT_MOST`] bytes,
    /// [`NotSent::ZeroByte`] when one has a zero byte in it, and
    /// [`NotSent::Gone`] when the connection is.
    pub fn client(&self, client: u32, name: &str, doing: &str) -> Result<(), NotSent> {
        checked(name)?;
        checked(doing)?;
        self.send(CLIENT, [Argument::Uint(client), text(name), text(doing)])
    }

    /// Says that the client `client` does nothing more.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn client_gone(&self, client: u32) -> Result<(), NotSent> {
        self.send(CLIENT_GONE, [Argument::Uint(client)])
    }

    /// Says that a call of `client` is for the window whose surface is
    /// the object `surface` of the process `process`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn acts(&self, client: u32, process: u64, surface: u32) -> Result<(), NotSent> {
        let [high, low] = halves(process);
        self.send(ACTS, [Argument::Uint(client), high, low, Argument::Uint(surface)])
    }

    /// Says that the call [`Consent::acts`] told of is over.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn done(&self, client: u32, process: u64, surface: u32) -> Result<(), NotSent> {
        let [high, low] = halves(process);
        self.send(DONE, [Argument::Uint(client), high, low, Argument::Uint(surface)])
    }

    /// Has the app of the bundle ID `app` started, as `how` says.
    ///
    /// # Errors
    ///
    /// As [`Consent::client`].
    pub fn start(&self, serial: u32, app: &str, how: How) -> Result<(), NotSent> {
        checked(app)?;
        self.send(START, [Argument::Uint(serial), text(app), Argument::Uint(how as u32)])
    }

    /// Asks whether the terminal `process` passed on an Enter the person
    /// pressed to the pseudo-terminal `terminal`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn typed(&self, serial: u32, process: u64, terminal: u64) -> Result<(), NotSent> {
        let [high, low] = halves(process);
        let [terminal_high, terminal_low] = halves(terminal);
        self.send(TYPED, [Argument::Uint(serial), high, low, terminal_high, terminal_low])
    }

    /// Asks what the person's managers allow every client, or, with the
    /// name of a `client` that the person asked them about, whether they
    /// said yes to it.
    ///
    /// # Errors
    ///
    /// As [`Consent::client`].
    pub fn ask_rule(&self, serial: u32, client: &str) -> Result<(), NotSent> {
        checked(client)?;
        self.send(ASK_RULE, [Argument::Uint(serial), text(client)])
    }

    /// Answers [`Told::WhoAsks`]: the client's name, the title of the
    /// command it called in the app, and how many seconds ago; an empty
    /// name when no client had the app ask.
    ///
    /// # Errors
    ///
    /// As [`Consent::client`].
    pub fn who_asked(
        &self,
        serial: u32,
        name: &str,
        command: &str,
        ago: u32,
    ) -> Result<(), NotSent> {
        checked(name)?;
        checked(command)?;
        let args = [Argument::Uint(serial), text(name), text(command), Argument::Uint(ago)];
        self.send(WHO_ASKED, args)
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<Told> {
        self.told_in_places().into_iter().map(|(_, told)| told).collect()
    }

    /// The same, each with its place among all that this and its cards were
    /// told: the lower came first.
    pub fn told_in_places(&self) -> Vec<(u64, Told)> {
        self.hears.take()
    }
}

impl Drop for Consent {
    fn drop(&mut self) {
        // A connection that is gone took the object with it.
        let _ = self.send(DESTROY, []);
    }
}

impl Card {
    /// The client gave up what it asked for.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn withdraw(&self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, card::WITHDRAW, [], None, None).map(|_| ())
    }

    /// What the window server told of the card since this was last
    /// asked, in the order it was told.
    pub fn told(&self) -> Vec<CardTold> {
        self.told_in_places().into_iter().map(|(_, told)| told).collect()
    }

    /// The same, each with its place as [`Consent::told_in_places`] has it.
    pub fn told_in_places(&self) -> Vec<(u64, CardTold)> {
        self.hears.take()
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        // A connection that is gone took the object with it.
        let _ = request(&self.backend, &self.object, card::DESTROY, [], None, None);
    }
}

/// An app's object for asking for actionsd.
#[derive(Debug)]
pub struct AppActions {
    backend: Backend,
    object: ObjectId,
}

impl AppActions {
    /// Binds the object from the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<AppActions, NotSent> {
        let object = bind(backend, registry, global, &APP_ACTIONS)?;
        Ok(AppActions { backend: backend.clone(), object })
    }

    /// Asks for actionsd to connect to this app. The window server lets one
    /// such request in ten seconds count.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn wants_service(&self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, app_actions::WANTS_SERVICE, [], None, None).map(|_| ())
    }
}

impl Drop for AppActions {
    fn drop(&mut self) {
        // A connection that is gone took the object with it.
        let _ = request(&self.backend, &self.object, app_actions::DESTROY, [], None, None);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::fs::File;
    use std::io::Write;
    use std::os::unix::fs::FileExt;
    use std::os::unix::net::UnixStream;

    use super::*;

    fn event(opcode: u16, args: Vec<Argument<ObjectId, OwnedFd>>) -> Message<ObjectId, OwnedFd> {
        Message { sender_id: ObjectId::null(), opcode, args: args.into_iter().collect() }
    }

    fn uints(values: &[u32]) -> Vec<Argument<ObjectId, OwnedFd>> {
        values.iter().map(|&value| Argument::Uint(value)).collect()
    }

    /// Why a card was not sent, when it was not for want of memory.
    fn why(refused: io::Result<Card>) -> Option<NotSent> {
        refused.err()?.get_ref()?.downcast_ref().copied()
    }

    fn connected() -> (Backend, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (Backend::connect(ours).unwrap(), theirs)
    }

    /// An object of a connection that is there, bound to nothing.
    fn gone() -> (Consent, UnixStream) {
        let (backend, theirs) = connected();
        let hears = Arc::new(Hears::new(Arc::default()));
        (Consent { backend, object: ObjectId::null(), hears }, theirs)
    }

    #[test]
    fn what_the_window_server_sends_is_told_in_the_order_it_came() {
        let (backend, _theirs) = connected();
        let hears = Arc::new(Hears::<Told>::new(Arc::default()));
        let mut started = uints(&[7, 1, 2]);
        started.push(Argument::Str(Some(Box::new(CString::new("no such app").unwrap()))));
        let mut asks = uints(&[10]);
        asks.push(Argument::Str(Some(Box::new(CString::new("org.example.notes").unwrap()))));
        let events = [
            event(SESSION, uints(&[0, 5])),
            event(TERMINAL, uints(&[1, 9])),
            event(LOCKED, uints(&[1])),
            event(STARTED, started),
            event(WAS_TYPED, uints(&[8, 0])),
            event(RULE, uints(&[9, 42])),
            event(WHO_ASKS, asks),
            event(APP_WANTS, uints(&[1, 3])),
            // A message of another shape is no event of this object.
            event(RULE, uints(&[9])),
        ];
        for event in events {
            assert!(hears.clone().event(&backend, event).is_none());
        }
        let (places, told): (Vec<u64>, Vec<Told>) = hears.take().into_iter().unzip();
        assert_eq!(places, [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(
            told,
            [
                Told::Session(5),
                Told::Terminal((1 << 32) + 9),
                Told::Locked(true),
                Told::Started { serial: 7, process: (1 << 32) + 2, why: "no such app".into() },
                Told::WasTyped { serial: 8, typed: false },
                Told::Rule { serial: 9, rule: Rule::Never },
                Told::WhoAsks { serial: 10, app: "org.example.notes".into() },
                Told::AppWants((1 << 32) + 3),
            ]
        );
    }

    #[test]
    fn a_card_hears_that_it_shows_and_what_was_answered() {
        let (backend, _theirs) = connected();
        let hears = Arc::new(Hears::<CardTold>::new(Arc::default()));
        for event in [event(card::SHOWN, Vec::new()), event(card::ANSWERED, uints(&[2, 3]))] {
            assert!(hears.clone().event(&backend, event).is_none());
        }
        let answered = CardTold::Answered { answer: Answer::Relaxed, choice: 3 };
        assert_eq!(hears.take(), [(0, CardTold::Shown), (1, answered)]);
        assert_eq!(hears.take(), []);
    }

    #[test]
    fn a_lock_between_what_two_cards_hear_has_its_place_between_them() {
        let (backend, _theirs) = connected();
        let session = Arc::new(Hears::<Told>::new(Arc::default()));
        let cards = [(); 2].map(|()| Arc::new(Hears::<CardTold>::new(session.count.clone())));
        cards[1].clone().event(&backend, event(card::SHOWN, Vec::new()));
        session.clone().event(&backend, event(LOCKED, uints(&[1])));
        cards[0].clone().event(&backend, event(card::SHOWN, Vec::new()));
        assert_eq!(cards[1].take(), [(0, CardTold::Shown)]);
        assert_eq!(session.take(), [(1, Told::Locked(true))]);
        assert_eq!(cards[0].take(), [(2, CardTold::Shown)]);
    }

    #[test]
    fn a_number_of_64_bits_goes_high_half_first() {
        let [high, low] = halves::<ObjectId, OwnedFd>(0x1234_5678_9abc_def0);
        assert!(matches!(high, Argument::Uint(0x1234_5678)));
        assert!(matches!(low, Argument::Uint(0x9abc_def0)));
        assert_eq!(long(0x1234_5678, 0x9abc_def0), 0x1234_5678_9abc_def0);
    }

    #[test]
    fn a_cards_file_holds_its_bytes_and_cannot_be_written() {
        let file = File::from(sealed(b"a card").unwrap());
        let mut held = [0; 6];
        file.read_exact_at(&mut held, 0).unwrap();
        assert_eq!(&held, b"a card");
        assert_eq!(file.metadata().unwrap().len(), 6);
        assert!((&file).write(b"another").is_err());
        assert!(file.set_len(100).is_err());
        assert!(sealed(b"").is_ok());
    }

    #[test]
    fn what_is_over_a_limit_or_has_a_zero_byte_is_not_sent() {
        let (consent, _theirs) = gone();
        let long = "x".repeat(TEXT_MOST + 1);
        assert_eq!(consent.client(1, &long, "reading"), Err(NotSent::TooLong));
        assert_eq!(consent.client(1, "Assistant", &long), Err(NotSent::TooLong));
        assert_eq!(consent.client(1, "As\0sistant", "reading"), Err(NotSent::ZeroByte));
        assert_eq!(consent.start(1, &long, How::Quiet), Err(NotSent::TooLong));
        let file = vec![0; FILE_MOST + 1];
        assert_eq!(why(consent.card(1, false, &file)), Some(NotSent::TooLong));
    }

    #[test]
    fn every_request_goes_as_far_as_the_object_which_is_gone() {
        let (consent, _theirs) = gone();
        assert_eq!(why(consent.card(1, true, b"a card")), Some(NotSent::Gone));
        let sent = [
            consent.client(1, "Assistant", "reading"),
            consent.client_gone(1),
            consent.acts(1, 2, 3),
            consent.done(1, 2, 3),
            consent.start(4, "org.example.notes", How::Shown),
            consent.typed(5, 6, 7),
            consent.ask_rule(8, "Assistant"),
            consent.who_asked(9, "Assistant", "New note", 60),
        ];
        assert!(sent.iter().all(|sent| *sent == Err(NotSent::Gone)), "{sent:?}");
    }

    #[test]
    fn an_app_whose_window_server_is_gone_is_told_that_it_asked_nobody() {
        let (backend, _theirs) = connected();
        let app = AppActions { backend, object: ObjectId::null() };
        assert_eq!(app.wants_service(), Err(NotSent::Gone));
    }
}
