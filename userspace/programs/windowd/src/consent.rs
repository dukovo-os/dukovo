// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What actionsd(8) has windowd do for the person's AI clients
//! (`dukovo_consent_v1`, ADRs 1048 and 1049): ask the person, mark where
//! a client acts, start an app, and say what only the desktop knows.
//!
//! **Who is offered it.** Only the connection windowd made for the
//! actionsd it started itself. A program that connects to the desktop,
//! whatever it calls itself, is not offered the global and cannot bind it.
//! What a program may do is ask for actionsd to come to it ([`wanted`]).
//!
//! **What it can do.** actionsd hands over a card as data
//! ([`consent::Card`]); the words around the data are windowd's
//! ([`words`]), and so are when the card shows and what answers it
//! ([`crate::cards`]). Its place in the line goes by client. A card that
//! `follows` the last shows next, but only for the client whose card the
//! person said yes to a moment ago.
//!
//! **What the desktop does for a client** (ADR 1271) is on the card as
//! [`Act`]s, whose words are windowd's own. A yes puts them into
//! [`ForClients`], and actionsd gets the serial with the answer. A card whose
//! acts cannot be done goes, and is answered with that.
//!
//! **Stop.** The person stops every client with one key or in the list of
//! what they do ([`Shell::stop_clients`]). Until they let them go on, no card
//! shows and nothing is done for a client ([`stop`]). What becomes of what
//! the clients had done by then is asked on a card ([`after`]).

use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};
use std::os::unix::fs::FileExt;
use std::sync::Arc;

use accounts::request::PressAsked;
use consent::{Act, Asks, Card, read_loosened};
use display::screen_link::{AiRule, Behind, Launches, Opens};
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use sysapi::time::{monotonic_ns, since_start};
use window_protocols::consent::{
    Answer, CARDS_MOST, CONSENT, FILE_MOST, How, Rule, TEXT_MOST, card, object,
};

use crate::cards::{Cards, Id, Owner, Place, Told};
use crate::clients::{Peer, Serves};
use crate::desktop::for_client::{ForClients, Yes};
use crate::session_protocol::{Sessions, app_of_bundle};
use crate::shell::Shell;
use crate::shell_protocol::started::First;

mod acting;
pub mod after;
pub mod picture;
pub mod service;
mod status;
mod stop;
pub mod wanted;
mod words;

use acting::Acting;
use after::After;
use picture::Pictures;
pub use status::{ForAll, HEADING, STOPPED, Status};
use stop::Stopped;
use wanted::Wanted;
pub use words::shown;
use words::{Said, Worded};

/// How long after the person's yes a card that follows it may show before
/// the others that wait, in nanoseconds.
const FOLLOWS_NS: u64 = 10_000_000_000;

/// A card actionsd asked for that nobody has answered.
#[derive(Debug)]
struct Asked {
    /// Its object, which hears the answer.
    object: ObjectId,
    id: Id,
    /// The client's number.
    client: u32,
    /// What each of its buttons answers.
    means: Vec<Answer>,
    /// Whether the person picks an app of a list on it.
    picks: bool,
    /// What it asks, with what the desktop does once the person says yes.
    card: Card,
    /// What those acts are for, in the words that stand on it.
    said: Vec<Said>,
    /// Whether it says that it follows one the person said yes to.
    follows: bool,
    /// How often its words were changed while it showed.
    anew: u8,
}

/// How often the words of a card that shows are changed for what its acts are
/// for. A card whose buttons lie elsewhere for that is held once more, so a
/// program that never leaves its title alone could keep it from its answer.
const ANEW_MOST: u8 = 3;

/// A question actionsd asked that sessiond answers.
#[derive(Debug)]
struct Question {
    /// windowd's number for it.
    ours: u32,
    /// actionsd's number for it.
    theirs: u32,
}

/// A start that actionsd asked for, which sessiond answers.
#[derive(Debug)]
struct Start {
    question: Question,
    /// The system's own launcher that is started, if it is one, and how the
    /// first window of its program opens.
    launcher: Option<(String, First)>,
}

/// The most questions of sessiond's who had an app ask that wait at once.
/// sessiond has no more prompts than this waiting, so more are questions
/// it gave up on.
const WHO_MOST: usize = 32;

/// A question sessiond asked that actionsd answers.
#[derive(Debug)]
struct Who {
    /// windowd's number for it, which actionsd knows it by.
    ours: u32,
    /// sessiond's number for it.
    theirs: u32,
    /// What the app is called.
    app: String,
}

/// What windowd does for actionsd.
#[derive(Debug)]
pub struct Consents {
    display: DisplayHandle,
    /// actionsd's object, while it is there.
    object: Option<ObjectId>,
    /// The login session the desktop is of, 0 for none.
    login: u64,
    locked: bool,
    asked: Vec<Asked>,
    /// The client whose card the person last said yes to, and when.
    allowed: Option<(u32, u64)>,
    /// The apps that are being started, and the rules asked for.
    starts: Vec<Start>,
    rules: Vec<Question>,
    /// sessiond's questions that actionsd has, the oldest first.
    whos: Vec<Who>,
    /// The last number given to one of them.
    asked_who: u32,
    /// What the clients do now.
    pub acting: Acting,
    /// The apps that ask for actionsd to come to them.
    wanted: Wanted,
    /// What the person said yes to that the desktop is to do.
    pub for_clients: ForClients,
    /// The pictures that they choose for them.
    pub pictures: Pictures,
    /// Whether the person stopped every client.
    stopped: Stopped,
    /// What becomes of their work then.
    pub after: After,
}

/// A number of 64 bits as two arguments, its high half first.
pub fn halves(number: u64) -> [Argument<ObjectId, RawFd>; 2] {
    // Each cast takes the 32 bits it is meant to.
    [Argument::Uint((number >> 32) as u32), Argument::Uint(number as u32)]
}

/// The number whose halves are `high` and `low`.
fn long(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// What actionsd did wrong, which ends its connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    BadText,
    BadCard,
    TooMany,
}

impl Fault {
    fn post(self, handle: &Handle, sender: ObjectId) {
        let (code, said) = match self {
            Fault::BadText => (object::BAD_TEXT, c"a text is empty, too long or not UTF-8"),
            Fault::BadCard => (object::BAD_CARD, c"the file does not read as a card or as acts"),
            Fault::TooMany => (object::TOO_MANY, c"more cards wait, or clients act, than may"),
        };
        handle.post_error(sender, code, said.to_owned());
    }
}

impl Consents {
    /// Nothing is asked yet on the desktop of `display`.
    pub fn new(display: &DisplayHandle) -> Consents {
        Consents {
            display: display.clone(),
            object: None,
            login: 0,
            locked: false,
            asked: Vec::new(),
            allowed: None,
            starts: Vec::new(),
            rules: Vec::new(),
            whos: Vec::new(),
            asked_who: 0,
            acting: Acting::default(),
            wanted: Wanted::default(),
            for_clients: ForClients::default(),
            pictures: Pictures::default(),
            stopped: Stopped::default(),
            after: After::default(),
        }
    }

    fn send(
        &self,
        object: &ObjectId,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>,
    ) {
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        // An object whose program is gone hears nothing.
        let _ = self.display.backend_handle().send_event(event);
    }

    /// Whether actionsd is there.
    pub fn is_there(&self) -> bool {
        self.object.is_some()
    }

    /// Tells actionsd the event `opcode`, if it is there.
    pub fn tell(&self, opcode: u16, args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>) {
        if let Some(object) = &self.object {
            self.send(object, opcode, args);
        }
    }

    /// The desktop is of the login session `login`: a client of another is
    /// a remote one.
    pub fn set_login(&mut self, login: u64) {
        self.login = login;
    }

    /// The session is locked, or no longer is.
    pub fn set_locked(&mut self, locked: bool) {
        if locked {
            self.for_clients.empty();
            self.pictures.empty();
        }
        if std::mem::replace(&mut self.locked, locked) != locked {
            self.tell(object::LOCKED, [Argument::Uint(locked.into())]);
        }
    }

    /// The system started a terminal as the process `process`.
    pub fn terminal(&self, process: u64) {
        self.tell(object::TERMINAL, halves(process));
    }

    /// actionsd made its object `object`: it hears how things are now, with
    /// `terminals` the ones the system started.
    fn bound(&mut self, object: ObjectId, terminals: impl Iterator<Item = u64>) {
        self.object = Some(object);
        self.tell(object::SESSION, halves(self.login));
        self.tell(object::LOCKED, [Argument::Uint(self.locked.into())]);
        self.say_stopped_anew();
        for process in terminals {
            self.terminal(process);
        }
        for process in self.wanted.take(monotonic_ns()) {
            self.tell(object::APP_WANTS, halves(process));
        }
    }

    /// The program of the process `process` asks at `now_ns` for actionsd to
    /// come to it: it hears so now, or once it runs.
    fn app_wants(&mut self, process: u64, now_ns: u64) {
        if self.object.is_some() {
            self.tell(object::APP_WANTS, halves(process));
        } else {
            self.wanted.wait(process, now_ns);
        }
    }

    /// Whether an app waits at `now_ns` for an actionsd to run.
    pub fn is_wanted(&self, now_ns: u64) -> bool {
        self.wanted.waits(now_ns)
    }

    /// actionsd is done, or gone: every mark goes, and what sessiond asked
    /// it is answered. Its cards go with their own objects or with this,
    /// whichever is first.
    fn unbound(&mut self, sessions: &mut Sessions) -> Vec<Asked> {
        for who in std::mem::take(&mut self.whos) {
            sessions.who_asked(who.theirs, who.app, None);
        }
        self.object = None;
        self.allowed = None;
        self.starts.clear();
        self.rules.clear();
        self.acting = Acting::default();
        self.after.all_rest(after::now());
        self.for_clients.empty();
        self.pictures.empty();
        std::mem::take(&mut self.asked)
    }

    /// Takes the card of the object `object` back, if nobody answered it.
    fn take_back(&mut self, object: &ObjectId) -> Option<Asked> {
        let at = self.asked.iter().position(|asked| asked.object == *object)?;
        Some(self.asked.remove(at))
    }

    /// Asks the person with `card` for the client `client`, at `now_ns`,
    /// where `said` is what the card's acts are in words. The object `object`
    /// hears the answer.
    fn ask(
        &mut self,
        cards: &mut Cards,
        now_ns: u64,
        object: ObjectId,
        (client, follows): (u32, bool),
        (card, said): (Card, Vec<Said>),
    ) {
        let follows = follows
            && self
                .allowed
                .take_if(|(whose, _)| *whose == client)
                .is_some_and(|(_, at)| now_ns.saturating_sub(at) < FOLLOWS_NS);
        let Worded { sheet, means } = words::worded(&card, &said, follows);
        let picks = sheet.picks();
        let place = if follows { Place::Next } else { Place::InLine };
        let id = cards.ask(now_ns, Owner::Client(client), place, sheet);
        self.asked.push(Asked { object, id, client, means, picks, card, said, follows, anew: 0 });
    }

    /// Answers the card of `object` with `answer`.
    fn say_answered(&self, object: &ObjectId, answer: Answer, choice: usize) {
        // A card lists at most a few apps.
        let choice = u32::try_from(choice).unwrap_or(0);
        let args = [Argument::Uint(answer as u32), Argument::Uint(choice)];
        self.send(object, card::ANSWERED, args);
    }

    /// `told` became of the card `id`, at `now_ns`, whose acts are `allowed`
    /// or not.
    fn told(
        &mut self,
        sessions: &mut Sessions,
        now_ns: u64,
        (id, told): (Id, Told),
        allowed: bool,
    ) {
        let Some(at) = self.asked.iter().position(|asked| asked.id == id) else { return };
        let (answer, choice) = match told {
            Told::Shown => {
                return self.send(&self.asked[at].object, card::SHOWN, []);
            }
            Told::Unanswered => (Answer::Unanswered, 0),
            Told::Waited => (Answer::Waited, 0),
            Told::Away => (Answer::Away, 0),
            Told::Answered(answer) => {
                let asked = &self.asked[at];
                // A button there is has a meaning; none is a no.
                let means = asked.means.get(answer.button).copied().unwrap_or(Answer::Refused);
                let means = match means {
                    Answer::Allowed if answer.ticked => Answer::Relaxed,
                    means => means,
                };
                (means, if asked.picks { answer.picked } else { 0 })
            }
        };
        let asked = self.asked.remove(at);
        let is_yes = matches!(answer, Answer::Allowed | Answer::Relaxed | Answer::Always);
        let acts = acts_of(&asked.card);
        if is_yes && !acts.is_empty() {
            let whose = (asked.client, &*asked.card.name);
            let give = |acts| self.for_clients.give(whose, acts, Yes::OnCard, since_start());
            let Some(serial) = allowed.then(|| acts.to_vec()).and_then(give) else {
                return self.say_answered(&asked.object, Answer::NotAllowed, 0);
            };
            self.send(&asked.object, card::MAY_ACT, [Argument::Uint(serial)]);
        }
        match answer {
            Answer::Allowed | Answer::Relaxed | Answer::Always => {
                self.allowed = Some((asked.client, now_ns));
            }
            Answer::AskManager => sessions.ask_manager(&asked.card.name),
            _ => {}
        }
        self.say_answered(&asked.object, answer, choice);
    }

    /// sessiond asks, as its question `theirs`, which client had the app
    /// of the bundle `bundle` ask for an administrator's rights. With no
    /// actionsd to know it, the answer is at once that none did.
    pub fn who_asks(&mut self, sessions: &mut Sessions, theirs: u32, bundle: &str) {
        let app = app_of_bundle(bundle);
        if self.object.is_none() {
            return sessions.who_asked(theirs, app, None);
        }
        if self.whos.len() >= WHO_MOST {
            self.whos.remove(0);
        }
        self.asked_who = self.asked_who.wrapping_add(1);
        let ours = self.asked_who;
        self.whos.push(Who { ours, theirs, app });
        // sessiond's line was checked: the ID has no NUL.
        let bundle = CString::new(bundle).unwrap_or_default();
        self.tell(object::WHO_ASKS, [Argument::Uint(ours), Argument::Str(Some(Box::new(bundle)))]);
    }

    /// actionsd answered the question windowd numbered `ours`.
    fn who_asked(&mut self, sessions: &mut Sessions, ours: u32, client: Option<Behind>) {
        let Some(at) = self.whos.iter().position(|who| who.ours == ours) else { return };
        let who = self.whos.remove(at);
        sessions.who_asked(who.theirs, who.app, client);
    }

    fn tell_started(&self, serial: u32, process: Result<u64, &str>) {
        let [high, low] = halves(process.unwrap_or(0));
        let why = CString::new(process.err().unwrap_or_default()).unwrap_or_default();
        let args = [Argument::Uint(serial), high, low, Argument::Str(Some(Box::new(why)))];
        self.tell(object::STARTED, args);
    }

    /// sessiond answered the question windowd numbered `ours`: what the
    /// account's managers allow.
    pub fn rule(&mut self, ours: u32, rule: AiRule) {
        let Some(theirs) = answered(&mut self.rules, ours) else { return };
        self.tell_rule(
            theirs,
            match rule {
                AiRule::Allowed => Rule::Allowed,
                AiRule::Ask => Rule::Ask,
                AiRule::Never => Rule::Never,
                AiRule::Unknown => Rule::Unknown,
            },
        );
    }

    fn tell_rule(&self, serial: u32, rule: Rule) {
        self.tell(object::RULE, [Argument::Uint(serial), Argument::Uint(rule as u32)]);
    }

    /// There is no sessiond to answer any more: what waits for it is
    /// answered now.
    pub fn unlinked(&mut self) {
        // Nobody hears their answers.
        self.whos.clear();
        for Start { question, .. } in std::mem::take(&mut self.starts) {
            self.tell_started(question.theirs, Err("The session lost its sign-in screen."));
        }
        for Question { theirs, .. } in std::mem::take(&mut self.rules) {
            self.tell_rule(theirs, Rule::Unknown);
        }
    }
}

/// What the desktop does once the person says yes to `card`.
fn acts_of(card: &Card) -> &[Act] {
    match &card.asks {
        Asks::Change(change) => &change.acts,
        _ => &[],
    }
}

/// actionsd's number for the question windowd numbered `ours`, which is
/// answered now.
fn answered(questions: &mut Vec<Question>, ours: u32) -> Option<u32> {
    let at = questions.iter().position(|question| question.ours == ours)?;
    Some(questions.remove(at).theirs)
}

/// The `size` bytes `file` begins with, or nothing if it has fewer or a
/// card has no room for so many.
fn held_in(file: OwnedFd, size: u32) -> Option<Vec<u8>> {
    let file = std::fs::File::from(file);
    let size = usize::try_from(size).ok().filter(|size| *size <= FILE_MOST)?;
    if file.metadata().ok()?.len() < u64::try_from(size).ok()? {
        return None;
    }
    let mut bytes = vec![0; size];
    file.read_exact_at(&mut bytes, 0).ok().map(|()| bytes)
}

/// A client's name, or what it does: a text there is, of [`TEXT_MOST`]
/// bytes at the most.
fn text_of(text: &CString) -> Result<&str, Fault> {
    let text = text.to_str().map_err(|_| Fault::BadText)?;
    if text.is_empty() || text.len() > TEXT_MOST { Err(Fault::BadText) } else { Ok(text) }
}

/// The global, and actionsd's bound object: both keep nothing.
#[derive(Debug)]
struct Offer;

/// The object of a card, which keeps nothing either.
#[derive(Debug)]
struct OfCard;

/// Offers the protocol on `display`, to actionsd's connection alone. The
/// global stays for as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&CONSENT, CONSENT.version, Arc::new(Offer))
}

impl GlobalHandler<Shell> for Offer {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        data.downcast_ref::<Peer>().is_some_and(|peer| peer.serves() == Some(Serves::Actions))
    }

    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        // actionsd binds once. Were it to bind again, the newer object is
        // the one that is heard.
        shell.consents.bound(object, shell.typed.terminals());
        shell.join_the_desktop();
        self
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let Message { sender_id: sender, opcode, args } = request;
        if shell.consents.object.as_ref() != Some(&sender) {
            // An object of before keeps nothing, but a card it asks for
            // is an object all the same.
            return (opcode == object::CARD).then(|| Arc::new(OfCard) as _);
        }
        if opcode == object::CARD {
            let mut args = args.into_iter();
            if let (
                Some(Argument::NewId(card)),
                Some(Argument::Uint(client)),
                Some(Argument::Uint(follows)),
                Some(Argument::Fd(file)),
                Some(Argument::Uint(size)),
            ) = (args.next(), args.next(), args.next(), args.next(), args.next())
            {
                let asked = shell.ask_for_client(card, (client, follows != 0), (file, size));
                if let Err(fault) = asked {
                    fault.post(handle, sender);
                }
                shell.changed.windows = true;
            }
            return Some(Arc::new(OfCard));
        }
        if opcode == object::LOOSENED {
            let mut args = args.into_iter();
            if let (
                Some(Argument::Uint(request)),
                Some(Argument::Uint(client)),
                Some(Argument::Fd(file)),
                Some(Argument::Uint(size)),
            ) = (args.next(), args.next(), args.next(), args.next())
            {
                let acts = held_in(file, size).and_then(|bytes| read_loosened(&bytes).ok());
                let Some(acts) = acts else {
                    Fault::BadCard.post(handle, sender);
                    return None;
                };
                let serial = shell.loosened(client, acts).unwrap_or(0);
                let args = [Argument::Uint(request), Argument::Uint(serial)];
                shell.consents.tell(object::MAY_ACT_LOOSENED, args);
            }
            return None;
        }
        if let Err(fault) = shell.hear_actionsd(opcode, &args) {
            fault.post(handle, sender);
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        if shell.consents.object == Some(object) {
            let asked = shell.consents.unbound(&mut shell.sessions);
            shell.withdraw(asked);
        }
    }
}

impl ObjectData<Shell> for OfCard {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        if request.opcode == card::WITHDRAW {
            let asked = shell.consents.take_back(&request.sender_id);
            shell.withdraw(asked);
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        let asked = shell.consents.take_back(&object);
        shell.withdraw(asked);
    }
}

impl Shell {
    /// Asks the person with the card in `file`, of `size` bytes, for a client.
    /// While the clients are stopped, and where the card has an act that the
    /// system does not allow, it is answered at once.
    fn ask_for_client(
        &mut self,
        object: ObjectId,
        whose: (u32, bool),
        (file, size): (OwnedFd, u32),
    ) -> Result<(), Fault> {
        if self.consents.asked.len() >= CARDS_MOST {
            return Err(Fault::TooMany);
        }
        let card = held_in(file, size).and_then(|bytes| Card::read(&bytes).ok());
        let card = card.ok_or(Fault::BadCard)?;
        if self.consents.is_stopped() {
            self.consents.say_answered(&object, Answer::Refused, 0);
        } else if !self.allows(acts_of(&card)) {
            self.consents.say_answered(&object, Answer::NotAllowed, 0);
        } else {
            let said: Vec<Said> = acts_of(&card).iter().map(|act| self.said(act)).collect();
            let Shell { consents, cards, .. } = self;
            consents.ask(cards, monotonic_ns(), object, whose, (card, said));
        }
        Ok(())
    }

    /// `told` became of the card `id`, at `now_ns`, if it is a client's.
    pub fn client_told(&mut self, now_ns: u64, id: Id, told: Told) {
        let asked = self.consents.asked.iter().find(|asked| asked.id == id);
        let allowed = asked.is_some_and(|asked| self.allows(acts_of(&asked.card)));
        self.consents.told(&mut self.sessions, now_ns, (id, told), allowed);
    }

    /// Takes back every card that waits or shows whose acts cannot be done
    /// any more, such as one for a window that has closed.
    pub fn settle_client_cards(&mut self) {
        let allows = |asked: &Asked| {
            let acts = acts_of(&asked.card);
            acts.is_empty() || self.allows(acts)
        };
        let gone: Vec<ObjectId> = self
            .consents
            .asked
            .iter()
            .filter(|asked| !allows(asked))
            .map(|asked| asked.object.clone())
            .collect();
        for object in gone {
            let asked = self.consents.take_back(&object);
            self.consents.say_answered(&object, Answer::NotAllowed, 0);
            self.withdraw(asked);
        }
        self.word_client_cards_anew();
    }

    /// Has each client's card say what its acts are for as that is called
    /// now: a program can give its window another title, and a desktop another
    /// name, while the card waits for its turn or for its answer. The act is
    /// for the same window all the while, so the person goes on with the card,
    /// which keeps its words after [`ANEW_MOST`] changes in their sight.
    fn word_client_cards_anew(&mut self) {
        let shown = self.cards.on_screen().map(|(id, _)| id);
        for at in 0..self.consents.asked.len() {
            let asked = &self.consents.asked[at];
            let shows = shown == Some(asked.id);
            if shows && asked.anew >= ANEW_MOST {
                continue;
            }
            let said: Vec<Said> = acts_of(&asked.card).iter().map(|act| self.said(act)).collect();
            if said == asked.said {
                continue;
            }
            let Worded { sheet, .. } = words::worded(&asked.card, &said, asked.follows);
            let id = asked.id;
            self.consents.asked[at].said = said;
            self.consents.asked[at].anew += u8::from(shows);
            self.cards.count(self.windows.dress(), id, sheet, false);
            self.changed.windows = true;
        }
    }

    /// Takes the cards `asked` off the screen and out of the line.
    fn withdraw(&mut self, asked: impl IntoIterator<Item = Asked>) {
        let dress = self.windows.dress();
        for asked in asked {
            self.cards.withdraw(dress, monotonic_ns(), asked.id);
        }
        self.changed.windows = true;
    }

    /// The window's own surface that the program of the process `process`
    /// made as its object `number`, if it is of a window that shows.
    fn surface_of(&self, process: u64, number: u32) -> Option<WlSurface> {
        self.toplevels().into_iter().map(|toplevel| toplevel.wl_surface().clone()).find(|surface| {
            surface.id().protocol_id() == number
                && surface.client().is_some_and(|client| Peer::of(&client).who.process == process)
        })
    }

    /// Has the app `app` started for a client's call, which actionsd
    /// numbered `theirs`, at `now_ns`. Its windows open behind the one the
    /// person works in.
    fn start_for_client(&mut self, theirs: u32, app: &str, how: Option<How>, now_ns: u64) {
        let system = self.desktopd.owners.launchers.of_app(app);
        let launcher = system.map(|system| system.launcher.id.clone());
        // A way that this version does not know opens a window too, so that
        // the person sees what runs.
        let quietly = how == Some(How::Quiet);
        let ours = match &launcher {
            Some(launcher) => {
                let how = if quietly { Launches::Windowless } else { Launches::Behind };
                Some(self.sessions.launch_for_client(launcher, how))
            }
            None => {
                let opens = if quietly { Opens::Nothing } else { Opens::Behind };
                self.sessions.start_app(app, opens)
            }
        };
        let Some(ours) = ours else {
            return self.consents.tell_started(theirs, Err("There is no such app."));
        };
        let first = First { by_person: false, at_ns: now_ns, token: None };
        let launcher = launcher.map(|launcher| (launcher, first));
        self.consents.starts.push(Start { question: Question { ours, theirs }, launcher });
    }

    /// sessiond answered the start windowd numbered `ours`: the process of
    /// the program, or of the app's runner, or why there is none. Returns
    /// whether actionsd asked for it.
    pub fn started_for_client(&mut self, ours: u32, process: Result<u64, &str>) -> bool {
        let starts = &mut self.consents.starts;
        let Some(at) = starts.iter().position(|start| start.question.ours == ours) else {
            return false;
        };
        let Start { question, launcher } = starts.remove(at);
        if let (Ok(process), Some((launcher, first))) = (process, launcher) {
            self.desktopd.owners.started.add(process, &launcher, Some(first));
            self.desktopd.owners_changed();
        }
        self.consents.tell_started(question.theirs, process);
        true
    }

    /// Does what the request `opcode` of actionsd's object asks with
    /// `args`: any but `card`, and `destroy`, which is told of as the
    /// object goes.
    fn hear_actionsd(
        &mut self,
        opcode: u16,
        args: &[Argument<ObjectId, OwnedFd>],
    ) -> Result<(), Fault> {
        let now_ns = monotonic_ns();
        match (opcode, args) {
            (
                object::CLIENT,
                [Argument::Uint(client), Argument::Str(Some(name)), Argument::Str(Some(doing))],
            ) => {
                let (name, doing) = (text_of(name)?, text_of(doing)?);
                self.consents.acting.does(*client, name, doing).map_err(|_| Fault::TooMany)?;
            }
            (object::CLIENT_GONE, [Argument::Uint(client)]) => {
                self.consents.acting.gone(*client, now_ns);
                self.consents.for_clients.forget(*client);
                self.consents.pictures.forget(*client);
                self.consents.after.rests(*client, after::now());
            }
            (object::CLIENT_KEY, [Argument::Uint(client), Argument::Str(Some(key))]) => {
                let Consents { acting, after, .. } = &mut self.consents;
                if let (key, Some(name)) = (text_of(key)?, acting.name_of(*client)) {
                    after.works(*client, (key, name), after::now());
                }
            }
            (
                object::ACTS | object::DONE,
                [
                    Argument::Uint(client),
                    Argument::Uint(high),
                    Argument::Uint(low),
                    Argument::Uint(surface),
                ],
            ) => {
                let Some(surface) = self.surface_of(long(*high, *low), *surface) else {
                    return Ok(());
                };
                if opcode == object::ACTS {
                    self.consents.acting.acts(*client, &surface);
                } else {
                    self.consents.acting.done(*client, &surface, now_ns);
                }
            }
            (
                object::START,
                [Argument::Uint(serial), Argument::Str(Some(app)), Argument::Uint(how)],
            ) => {
                self.start_for_client(*serial, text_of(app)?, How::of(*how), now_ns);
            }
            (
                object::TYPED,
                [
                    Argument::Uint(serial),
                    Argument::Uint(high),
                    Argument::Uint(low),
                    Argument::Uint(terminal_high),
                    Argument::Uint(terminal_low),
                ],
            ) => {
                let (process, terminal) = (long(*high, *low), long(*terminal_high, *terminal_low));
                let typed = self.typed.take(process, terminal, now_ns);
                let args = [Argument::Uint(*serial), Argument::Uint(typed.into())];
                self.consents.tell(object::WAS_TYPED, args);
            }
            (
                object::PERSON_DID,
                &[
                    Argument::Uint(serial),
                    Argument::Uint(high),
                    Argument::Uint(low),
                    Argument::Uint(press),
                ],
            ) => {
                let asked =
                    PressAsked { id: serial.into(), process: long(high, low), serial: press };
                let did = self.person_themselves_did(asked, now_ns);
                self.consents
                    .tell(object::DID, [Argument::Uint(serial), Argument::Uint(did.into())]);
            }
            (object::IS_STOPPED, &[Argument::Uint(heard), Argument::Uint(stopped)]) => {
                self.heard_stopped(heard, stopped != 0);
            }
            (object::ASK_RULE, [Argument::Uint(serial), Argument::Str(Some(client))]) => {
                let client = if client.is_empty() { "" } else { text_of(client)? };
                let ours = self.sessions.ask_rule(client);
                self.consents.rules.push(Question { ours, theirs: *serial });
            }
            (
                object::WHO_ASKED,
                [
                    Argument::Uint(serial),
                    Argument::Str(Some(name)),
                    Argument::Str(Some(command)),
                    Argument::Uint(ago),
                ],
            ) => {
                let client = if name.is_empty() {
                    None
                } else {
                    let (name, command) = (text_of(name)?, text_of(command)?);
                    let (name, command) = (name.to_owned(), command.to_owned());
                    Some(Behind { name, command, ago: *ago })
                };
                self.consents.who_asked(&mut self.sessions, *serial, client);
            }
            _ => {}
        }
        self.changed.windows = true;
        Ok(())
    }
}
