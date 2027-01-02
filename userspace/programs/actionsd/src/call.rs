// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What clients want, carried out: with the person, who may have to say
//! yes first, and with the app, which may have to start (section 43.4 of
//! the DukUI design).
//!
//! Everything a client wants, and every card an app asks for, is one
//! `Open` in one table, from when it comes until its asker heard how it
//! went. Its `Stage` says what it waits for, and each thing that can come
//! has one method of [`Calls`]. `Calls::advance` alone decides
//! what an open one needs next, and is asked again after each wait that may
//! have changed the answer. So a call that waited behind a card meets the
//! grants as they are then, and not as they were.
//!
//! The order of the steps is what protects the person:
//!
//! 1. An app is started, or told anything of a client, only for a client
//!    whose grant covers the app.
//! 2. An app is told to run a call only right after
//!    [`Grants::before`](crate::grants::Grants::before) said that it goes,
//!    or right after the person said yes to the words on a card, and then
//!    with the digest of those words.
//! 3. While a card for a call to an app is out, no other call that could
//!    change what the card says reaches the app.
//! 4. One card of a client's is out at a time, and the system's trusted
//!    prompt, which asks in the place of one (`prompt.rs`), counts as such.
//!
//! An app is no more trusted than a client. What it says counts for its own
//! calls and marks alone, and one that breaks the rules of the protocol is
//! left ([`Does::Leave`]), which ends its calls.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use dukui_actions_protocol::frame::FRAME_MAX;
use dukui_actions_protocol::{
    Arguments, AskNumber, CallNumber, Digest, Document, FromApp, Held, Stricter, ToApp, Touched,
    Window,
};
use manifest::bundle::actions::{Action, ActionId, ActionKind, Risk};
use window_protocols::consent::{Answer, Rule};

use crate::catalog::{App, Catalog};
use crate::grants::{Against, Asked, Needs};
use crate::links::bundled::Unreached;
use crate::log::{self, Canceler, Record};
use crate::marks::{Kept, Marks};
use crate::now::Now;
use crate::state::{
    Asker, Came, CardNumber, ClientNumber, Conn, Does, Happened, Link, Order, Running, State, Wants,
};
use crate::told::Told;
use crate::who::{AppKey, Named};

mod acting;
mod app;
mod card;
mod decide;
mod desktop;
mod held;
mod note;
mod prompt;
mod run;
#[cfg(test)]
mod tests;
mod watch;

pub(crate) use card::{made, name};

use acting::{Acting, Doing};
use app::Peer;
use desktop::Loosened;

/// How long the window server may take to say the account's rule.
const RULED_WITHIN: Duration = Duration::from_secs(10);

/// How often it is looked whether a manager said yes to a client that
/// calls, once the person asked them: as often as the account's rule.
const YES_LOOKED_EVERY: Duration = Duration::from_mins(1);

/// For how many clients at once. The rest are looked for with a later call.
const YESES_MOST: usize = 64;

/// How long an app may take to start, to be reached and to say hello: what
/// the design gives an app that cannot take commands yet.
const REACHED_WITHIN: Duration = Duration::from_secs(10);

/// How long a call waits for other calls: behind the card of one, or for
/// room in the app. The same as a card waits to be shown, since that is
/// what it does.
const WAITS_FOR: Duration = Duration::from_mins(5);

/// How often a client hears that its call waits for the person. Clients
/// give a request up after a minute as a rule, and start that minute again
/// when they hear of it.
const WAITS_TOLD_EVERY: Duration = Duration::from_secs(15);

/// What it hears.
const WAITS: &str = "Waiting for the person's answer.";

/// How long an app may take over a call. It keeps limits of its own, of ten
/// seconds each: for the person's own input to come first, for its
/// restart, for its target to be ready and for a query that answers later.
/// This is all of them and a little, so it ends only a call the app forgot.
const ANSWERS_WITHIN: Duration = Duration::from_secs(45);

/// How long a command that replies, or whose call waits for its tasks, may
/// take before its client is told that it did not answer or still works.
const WORKS_WITHIN: Duration = Duration::from_mins(10);

/// How long an app has to say what a command changed that was running when
/// its client gave it up.
const TELLS_WITHIN: Duration = Duration::from_secs(10);

/// How long the window server may take to answer a card. It gives up on
/// one itself, after five minutes in line, five away and the three that it
/// shows to a person who asked for more time, so this ends only a card it
/// forgot.
const CARD_WITHIN: Duration = Duration::from_mins(14);

/// The same for a card that shows: five minutes away, the three that it
/// shows, and a little.
const SHOWN_WITHIN: Duration = Duration::from_mins(9);

/// How many calls of one connection are open at once: more than a client
/// waits for, and few enough that all connections together stay small.
const OPEN_MOST: usize = 512;

/// How many bytes the arguments of the open calls of one connection have.
/// One line of a client's has less.
const OPEN_BYTES_MOST: usize = 8 << 20;

/// The time for which one record tells how many calls of a client were
/// refused as too many.
const REFUSED_FOR: Duration = Duration::from_mins(1);

/// For how many clients at once such a record is due: as many as connect at
/// once. With one more, the record of the first is written then.
const REFUSED_MOST: usize = 64;

/// How many times in a row a card is shown again because its words changed
/// after the person's yes.
const ROUNDS_MOST: u32 = 3;

/// How long a card has to show before one that whoever asked takes back
/// counts as a card nobody answered: long enough to see that it is there
/// and to reach for it. Without that, a client that takes each of its cards
/// back in time keeps one before the person for good and is never paused.
const ANSWERABLE_AFTER: Duration = Duration::from_secs(3);

/// The longest arguments an app is told, in bytes: a frame's, but for what
/// is around them. Numbers may take more bytes there than in the client's
/// line, so a line that is short enough does not make them so, and a
/// message that no frame holds would end the app's connection for everyone.
const ARGUMENTS_MOST: usize = FRAME_MAX - (64 << 10);

/// The number of an open one. They count up, so the smaller came first.
type Number = u64;

/// Everything clients want that is not over, and the apps it is about.
#[derive(Debug, Default)]
pub struct Calls {
    open: BTreeMap<Number, Open>,
    last: Number,
    /// The open ones by who waits for them.
    askers: BTreeMap<Asker, Number>,
    /// How much of each connection's is open.
    loads: BTreeMap<Conn, Load>,
    /// The open ones by the app they are about.
    of_app: BTreeSet<(AppKey, Number)>,
    /// The cards that are out, each with what it is about.
    cards: BTreeMap<CardNumber, Number>,
    /// The open ones that have a card out, or for which the app is making
    /// the words of one.
    asking: BTreeMap<Number, Asking>,
    /// Those that wait for other calls.
    behind: BTreeSet<Number>,
    /// Whether the next word to those that wait for the person is due.
    tells_waits: bool,
    /// Those to be looked at before anything else comes, the first that
    /// came first.
    wake: BTreeSet<Number>,
    /// When something is late.
    due: BTreeSet<(Duration, Due)>,
    /// What askers are to be told.
    came: VecDeque<(Asker, Came)>,
    apps: BTreeMap<AppKey, Peer>,
    links: BTreeMap<Link, AppKey>,
    /// The question for the account's rule that is out, and until when it
    /// may be answered.
    rule: Option<(u32, Duration)>,
    /// The questions whether a manager said yes to a client, by their
    /// serials, until each may be asked again.
    yeses: BTreeMap<u32, (Against, Duration)>,
    acting: Acting,
    marks: Marks,
    /// The commands of the system's apps that an administrator can set too,
    /// each by the app's ID and its own.
    managed: BTreeSet<(String, String)>,
    /// Whether the last record was not written, which is said once.
    unlogged: bool,
    /// The clients whose calls were refused as too many in the last minute.
    /// One record tells of all of them, so that a client that never stops
    /// does not fill the log.
    refused: BTreeMap<ClientNumber, Refused>,
}

/// The calls of one client that were refused as too many.
#[derive(Debug)]
struct Refused {
    who: Named,
    calls: u64,
    /// When the record of them is due.
    until: Duration,
}

/// What can be late.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Due {
    Open(Number),
    App(AppKey),
    /// The word that calls wait for the person. One word goes to all of
    /// them at once, so the first may come sooner than the rest.
    Waits,
    /// The record of the calls of a client that were refused.
    Refused(ClientNumber),
}

/// How much of a connection's is open.
#[derive(Clone, Copy, Debug, Default)]
struct Load {
    count: usize,
    bytes: usize,
}

/// One that asks the person.
#[derive(Debug)]
struct Asking {
    turn: Turn,
    /// The app whose calls are held meanwhile.
    app: Option<AppKey>,
}

/// Whose cards come one after the other.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Turn {
    Client(ClientNumber),
    /// An app's own, for what its marks are on.
    App(AppKey),
}

/// Something a client wants, or a card an app asks for, that is not over.
#[derive(Debug)]
struct Open {
    /// Who waits for it. Nobody for what an app asks, and once the client
    /// heard the last of it.
    asker: Option<Asker>,
    /// The client; 0, which no client has, for an app's own work.
    client: ClientNumber,
    /// Who that is, also once it is gone.
    who: Box<Named>,
    /// The app it is about.
    app: Option<AppKey>,
    kind: Kind,
    nature: Nature,
    /// Whether its client runs it as a task.
    task: bool,
    stage: Stage,
    /// When its stage has lasted too long.
    until: Option<Duration>,
    /// Until when it waits for others, however often it is looked at.
    patience: Option<Duration>,
    /// Since when the person sees its card, once they do.
    shown: Option<Duration>,
    /// The person's last answer to a card of its.
    answer: Option<Answer>,
    /// Whether that was a yes for which its app has to come first.
    allowed: bool,
    /// The card for a command that someone else set, once the app said so.
    locked: Option<Box<consent::Change>>,
    /// The strictest that its app found this call to be. It never goes back:
    /// a call that was one to ask about each time stays one.
    stricter: Option<Stricter>,
    /// What the window server was asked for in the place of a card.
    loosened: Option<Loosened>,
    /// The serial that the person's yes to its card is worth.
    may_act: Option<NonZeroU32>,
    /// The picture that the person sent for it, a PNG.
    picture: Option<Arc<[u8]>>,
    /// The items its card named, and then those the app said it touched.
    touched: Vec<Touched>,
    /// The app's number for it, if it is a command that the app was given
    /// to run and has not said the end of.
    untold: Option<CallNumber>,
    /// The window it is for: the process it is of, and its surface.
    window: Option<(u64, u32)>,
    /// How many bytes its arguments have.
    bytes: usize,
    /// Whether it is a subscription that its client was told stands.
    stood: bool,
    /// When its app was told to run it, if it is a command, in seconds
    /// since 1970.
    began: Option<u64>,
    /// The app a client that asked for one has.
    chose: Option<AppKey>,
    /// Its arguments as the log has them, once the arguments are let go.
    summed: Option<Vec<log::Argument>>,
}

/// What is wanted.
#[derive(Debug)]
enum Kind {
    Access { words: String },
    Call(Order),
    Watch { order: Order, address: String },
    Complete { action: String, argument: String, typed: String },
    Prompt { prompt: ActionId, arguments: Arguments },
    Work(Work),
}

/// A card an app asks for, for work it holds.
#[derive(Debug)]
struct Work {
    /// The app's number for it.
    ask: AskNumber,
    held: Held,
    /// How many cards for the same work the person said yes to whose words
    /// changed since.
    round: u32,
}

/// What a call can still be waiting for in the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nature {
    /// A query, or a question that changes nothing.
    Reads,
    /// A command that is answered once it ran.
    Runs,
    /// A command that replies later.
    Replies,
    /// A command whose call waits for the tasks it starts.
    Long,
}

/// What an open one waits for.
#[derive(Debug)]
enum Stage {
    /// To be looked at.
    New,
    /// The account's rule.
    Rule,
    /// The app, to be there.
    App,
    /// Other calls.
    Behind(Behind),
    /// The app's words for its card.
    Words { call: CallNumber },
    /// The person.
    Card { card: CardNumber, about: Box<About> },
    /// The person's answer to the trusted prompt, which the app has the system
    /// show in a card's place, and then the app's. `round` counts the times
    /// that its words changed.
    Prompt { call: CallNumber, since: Duration, round: u32 },
    /// The app's answer.
    Runs { call: CallNumber, yes: Option<Yes>, progress: Option<(Duration, f64)> },
    /// Nothing for its client, who heard the last of it. The app may still
    /// say what it changed; if it does not, `end` is what the log has.
    Over { call: CallNumber, end: log::End },
    /// The next change of what a subscription is to.
    Stands(watch::Stands),
}

/// Why an open one waits for others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behind {
    /// A card for another call to the app is out.
    App,
    /// Another card of the client's is out.
    Card,
    /// The app has as many calls as it takes.
    Room,
}

/// What a card is about.
#[derive(Clone, Debug)]
enum About {
    /// Whether the client may use apps, or this one.
    First(Needs),
    /// Whether the call may run. `call` is the app's, if it made the words
    /// for this call and waits.
    Call { call: Option<CallNumber>, asked: Asked, digest: Digest, round: u32 },
    /// That someone else set the command.
    Locked,
    /// An address, or what an app's own work met: what
    /// [`Grants`](crate::grants::Grants) keeps nothing about.
    Own(Own),
}

/// What a card about an address, or about marks an app's own work met, was
/// made of.
#[derive(Clone, Debug)]
struct Own {
    digest: Digest,
    /// The marks the card names, as it names them.
    marks: Vec<Kept>,
    /// How often clients had read when it was made, for a yes that is kept.
    reads: u64,
}

/// A yes of the person's, for which the app makes the card's words again.
#[derive(Debug)]
struct Yes {
    asked: Asked,
    round: u32,
}

/// `text`, cut to `most` bytes, with a sign that it was cut.
pub(crate) fn fit(text: &str, most: usize) -> String {
    const CUT: &str = "…";
    if text.len() <= most {
        return text.to_owned();
    }
    let mut end = most.saturating_sub(CUT.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{CUT}", &text[..end])
}

impl Calls {
    /// The commands of the system's apps that an administrator can set on
    /// any account, each by its app's ID and its own. A call of one that
    /// needs no card is told at once that someone else set it. Any other
    /// command that is set shows the person a card: a client that heard of
    /// it at once would learn that the account has managers.
    pub fn knows_managed(&mut self, commands: impl IntoIterator<Item = (String, String)>) {
        self.managed = commands.into_iter().collect();
    }

    /// The client `client` wants something, and `asker` waits for it.
    pub fn wants(
        &mut self,
        state: &mut State,
        asker: Asker,
        client: ClientNumber,
        wants: Wants,
        now: Now,
    ) {
        let kind = match wants {
            Wants::Cancel => {
                if let Some(number) = self.askers.get(&asker).copied() {
                    self.give_up(state, number, Canceler::Client, now);
                }
                return self.settle(state, now);
            }
            Wants::Task => {
                self.tasked(asker);
                return self.settle(state, now);
            }
            Wants::Access { words } => (None, Kind::Access { words }),
            Wants::Call(order) => (Some(order.app.clone()), Kind::Call(order)),
            Wants::Watch { order, address } => {
                (Some(order.app.clone()), Kind::Watch { order, address })
            }
            Wants::Complete { app, action, argument, typed } => {
                (Some(app), Kind::Complete { action, argument, typed })
            }
            Wants::Prompt { app, prompt, arguments } => {
                (Some(app), Kind::Prompt { prompt, arguments })
            }
        };
        if let Err(told) = self.open(state, asker, client, kind, now) {
            self.came.push_back((asker, Came::Told(told)));
        }
        self.settle(state, now);
    }

    /// The client took a task for what `asker` waits for.
    fn tasked(&mut self, asker: Asker) {
        let Some(number) = self.askers.get(&asker).copied() else { return };
        let Some(open) = self.open.get_mut(&number) else { return };
        open.task = true;
        if open.limit().is_none() && matches!(open.stage, Stage::Runs { .. }) {
            self.wait_until(number, None);
        }
    }

    /// Whether what `asker` wants waits for the person or for its app.
    pub fn waits(&self, asker: Asker) -> bool {
        let open = self.askers.get(&asker).and_then(|number| self.open.get(number));
        open.is_some_and(|open| {
            matches!(
                open.stage,
                Stage::Rule
                    | Stage::App
                    | Stage::Behind(_)
                    | Stage::Words { .. }
                    | Stage::Card { .. }
                    | Stage::Prompt { .. }
            )
        })
    }

    fn open(
        &mut self,
        state: &mut State,
        asker: Asker,
        client: ClientNumber,
        (app, kind): (Option<AppKey>, Kind),
        now: Now,
    ) -> Result<(), Told> {
        if state.stopped {
            return Err(Told::StoppedByThePerson);
        }
        let who = state.clients.get(client).map(|client| client.named.clone());
        let who = who.ok_or(Told::NotNow)?;
        // A call that names an app the client may not use counts as one of
        // the service's own tools.
        let granted = state.grants.granted(&who);
        let paced = app.as_ref().filter(|app| granted.contains(app));
        let paced = state.pace.get_mut().call(&who.identity, paced, now.tick);
        if let Err(told) = paced {
            self.refuse_one(state, client, &who, now);
            return Err(told);
        }
        let bytes = kind.bytes();
        if bytes > ARGUMENTS_MOST {
            return Err(Told::Arguments("The arguments are too long for an app.".to_owned()));
        }
        let load = self.loads.get(&asker.conn).copied().unwrap_or_default();
        let load = Load { count: load.count + 1, bytes: load.bytes + bytes };
        if load.count > OPEN_MOST || load.bytes > OPEN_BYTES_MOST {
            self.refuse_one(state, client, &who, now);
            return Err(Told::TooManyCalls);
        }
        self.loads.insert(asker.conn, load);
        let mut open = Open::new(client, who, app, kind);
        open.asker = Some(asker);
        open.bytes = bytes;
        open.nature = open.action(&state.catalog).map_or(Nature::Reads, |(_, action)| {
            // A subscription and a completion are about a query, and a
            // prompt runs nothing.
            Nature::of(action)
        });
        let number = self.add(open);
        self.askers.insert(asker, number);
        Ok(())
    }

    /// A call of `client`'s was refused as one too many, which the log has
    /// with the others of the minute that begins with the first.
    fn refuse_one(&mut self, state: &mut State, client: ClientNumber, who: &Named, now: Now) {
        if !self.refused.contains_key(&client)
            && self.refused.len() >= REFUSED_MOST
            && let Some(first) = self.refused.keys().next().copied()
        {
            self.note_refused(state, first, now);
        }
        let refused = self.refused.entry(client).or_insert_with(|| {
            let until = now.tick + REFUSED_FOR;
            self.due.insert((until, Due::Refused(client)));
            Refused { who: who.clone(), calls: 0, until }
        });
        refused.calls += 1;
    }

    /// Puts `open` into the table, to be looked at.
    fn add(&mut self, open: Open) -> Number {
        self.last += 1;
        if let Some(app) = &open.app {
            self.of_app.insert((app.clone(), self.last));
        }
        self.open.insert(self.last, open);
        self.wake.insert(self.last);
        self.last
    }

    /// The window server started an app, or says why not.
    pub fn started(
        &mut self,
        state: &mut State,
        serial: u32,
        started: Result<u64, String>,
        now: Now,
    ) {
        self.app_started(state, serial, started, now);
        self.settle(state, now);
    }

    /// bundled(8) gave a connection to `app`, or says why not.
    pub fn reached(
        &mut self,
        state: &mut State,
        app: &AppKey,
        link: Result<Link, Unreached>,
        now: Now,
    ) {
        self.app_reached(state, app, link, now);
        self.settle(state, now);
    }

    /// The app `app` runs, holds work that came from a client, and asks for
    /// the service to come to it.
    pub fn app_wants(&mut self, state: &mut State, app: &AppKey, now: Now) {
        self.reach_wanting(state, app, now);
        self.settle(state, now);
    }

    /// The process at the other end of `link`, as the kernel says: the one
    /// whose windows get the marks of clients that act in them. Without it
    /// none does.
    pub fn app_is(&mut self, link: Link, process: u64) {
        if let Some(peer) = self.links.get(&link).and_then(|app| self.apps.get_mut(app)) {
            peer.process = Some(process);
        }
    }

    /// The app at `link` says `message`.
    pub fn app(&mut self, state: &mut State, link: Link, message: FromApp, now: Now) {
        // One that was left may have said more before it saw that.
        let Some(app) = self.links.get(&link).cloned() else { return };
        if let Err(app::Breach(what)) = self.hear(state, &app, message, now) {
            let why = format!("{} is left: it {what}", app.id.escape_debug());
            state.does.extend([Does::Report { why }, Does::Leave { link }]);
            self.app_ended(state, &app, true, now);
        }
        self.settle(state, now);
    }

    /// The connection `link` to an app ended.
    pub fn app_gone(&mut self, state: &mut State, link: Link, now: Now) {
        if let Some(app) = self.links.get(&link).cloned() {
            self.app_ended(state, &app, false, now);
        }
        self.settle(state, now);
    }

    /// The person sees `card`. One that was put away meanwhile, as when
    /// they looked at another session, shows anew.
    pub fn shown(&mut self, _state: &mut State, card: CardNumber, now: Now) {
        if let Some(number) = self.cards.get(&card).copied() {
            self.wait_until(number, Some(now.tick + SHOWN_WITHIN));
            if let Some(open) = self.open.get_mut(&number) {
                open.shown = Some(now.tick);
            }
        }
    }

    /// Whoever asked takes the open one `number` back. If the person had the
    /// time to answer its card, this counts as nobody having answered it.
    fn count_taken_back(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get_mut(&number) else { return };
        let Stage::Card { about, .. } = &open.stage else { return };
        if open.shown.is_none_or(|shown| now.tick < shown + ANSWERABLE_AFTER) {
            return;
        }
        let (answer, whose) = (Answer::Unanswered, open.whose(about));
        open.answer = Some(answer);
        for who in whose {
            state.grants.counted(&who, answer, now);
        }
        self.note_work(state, number, answer, now);
    }

    /// The person answered `card`, with `choice` for the app they chose of
    /// those it lists.
    pub fn answered(
        &mut self,
        state: &mut State,
        card: CardNumber,
        answer: Answer,
        choice: u32,
        now: Now,
    ) {
        // One that was taken back, or answered, has no answer to give.
        if let Some(number) = self.cards.remove(&card) {
            self.card_answered(state, number, answer, choice, now);
        }
        self.settle(state, now);
    }

    /// The window server says what the account's managers allow.
    pub fn rule(&mut self, state: &mut State, serial: u32, rule: Rule, now: Now) {
        if let Some((against, _)) = self.yeses.get(&serial) {
            if rule == Rule::Allowed {
                state.grants.manager_allowed(against);
            }
        } else if self.rule.is_some_and(|(asked, _)| asked == serial) {
            self.rule = None;
            state.grants.ruled(rule, now);
            let waits = |open: &Open| matches!(open.stage, Stage::Rule);
            let waiting = self.open.iter().filter(|(_, open)| waits(open));
            self.wake.extend(waiting.map(|(number, _)| *number));
            if matches!(rule, Rule::Ask | Rule::Never) {
                self.lapse_ruled_out(state, now);
            }
        }
        self.settle(state, now);
    }

    /// The session was locked, which puts the card that shows away.
    pub fn locked(&mut self, state: &mut State, now: Now) {
        self.lapse_all();
        for open in self.open.values_mut() {
            open.shown = None;
        }
        self.settle(state, now);
    }

    /// The catalog is another: an app may be gone, or have other actions.
    pub fn apps_changed(&mut self, state: &mut State, now: Now) {
        let links: Vec<(Link, AppKey)> =
            self.links.iter().map(|(link, app)| (*link, app.clone())).collect();
        for (link, app) in links {
            // The desktop's connection comes once, also before the first list.
            if state.catalog.app(&app).is_none() && !desktop::is_desktop(&app) {
                state.does.push(Does::Leave { link });
                self.app_ended(state, &app, false, now);
            }
        }
        self.marks.keep(|app| state.catalog.is_installed(app));
        for number in self.open.keys().copied().collect::<Vec<_>>() {
            self.check_offered(state, number, now);
        }
        self.settle(state, now);
    }

    /// Ends the open one `number` if what it is about went, and asks again
    /// if its card offers an app that did.
    fn check_offered(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        if open.app.as_ref().is_some_and(|app| state.catalog.app(app).is_none()) {
            return self.tell(state, number, Told::TakenBack, now);
        }
        // What the app runs still, it says the end of itself.
        let in_app =
            matches!(open.stage, Stage::Runs { .. } | Stage::Prompt { .. } | Stage::Over { .. });
        if !in_app && open.called().is_some() && open.action(&state.catalog).is_none() {
            return self.tell(state, number, Told::NoSuchAction, now);
        }
        if let Stage::Card { about, .. } = &open.stage
            && let About::First(Needs::Grant { apps }) = &**about
            && apps.iter().any(|offered| state.catalog.app(&offered.app).is_none())
        {
            self.look_again(state, number);
        }
    }

    /// The person took `app`, or everything, back from the client `client`,
    /// or the client is no more, as `by` says.
    pub fn taken_back(
        &mut self,
        state: &mut State,
        client: ClientNumber,
        app: Option<&AppKey>,
        by: Canceler,
        now: Now,
    ) {
        let of = |open: &Open| open.client == client && (app.is_none() || open.app.as_ref() == app);
        let gone: Vec<Number> =
            self.open.iter().filter(|(_, open)| of(open)).map(|(number, _)| *number).collect();
        for number in gone {
            self.give_up(state, number, by, now);
        }
        for (key, peer) in &mut self.apps {
            if app.is_none_or(|app| app == key) {
                peer.began.retain(|_, began| began.client != client);
            }
        }
        if let Some(client) = state.clients.get(client) {
            let every = state.catalog.apps().map(|app| &app.key);
            for app in every.filter(|key| app.is_none_or(|app| app == *key)) {
                state.carried.taken_back(&client.named.identity, app);
            }
        }
        state.happened.push(Happened::Apps(client));
        self.settle(state, now);
    }

    /// The app that `client` works in now, if it does.
    pub fn works_in(&self, client: ClientNumber) -> Option<&AppKey> {
        self.acting.works_in(client)
    }

    /// The person stopped every client: each call ends, and each card that
    /// waits closes as a no. What runs in an app holds still if it can, and
    /// the app may say for a while what it changed.
    pub fn stop(&mut self, state: &mut State, now: Now) {
        for number in self.open.keys().copied().collect::<Vec<_>>() {
            self.give_up(state, number, Canceler::Stop, now);
        }
        self.settle(state, now);
    }

    /// The prompt for an administrator's rights names `who` as what had
    /// `app` ask. What the person relaxed for it there ends.
    pub fn elevated(&mut self, state: &mut State, who: &Named, app: &AppKey, now: Now) {
        if state.grants.elevated(&who.identity, app) {
            self.note_elevated(state, who, app, now);
        }
        self.settle(state, now);
    }

    /// The connection `conn` of a client ended, and with it what it waits
    /// for.
    pub fn left(&mut self, state: &mut State, conn: Conn, now: Now) {
        let all = Asker { conn, number: 0 }..=Asker { conn, number: u64::MAX };
        let waited: Vec<Number> = self.askers.range(all).map(|(_, number)| *number).collect();
        for number in waited {
            self.give_up(state, number, Canceler::Client, now);
        }
        state.grants.conversation_ended(conn);
        self.settle(state, now);
    }

    /// The time [`Calls::next_tick`] gave came.
    pub fn tick(&mut self, state: &mut State, now: Now) {
        while self.due.first().is_some_and(|(at, _)| *at <= now.tick) {
            match self.due.pop_first() {
                Some((_, Due::Open(number))) => {
                    if let Some(open) = self.open.get_mut(&number) {
                        open.until = None;
                    }
                    self.late(state, number, now);
                }
                Some((_, Due::App(app))) => {
                    if let Some(peer) = self.apps.get_mut(&app) {
                        peer.due = None;
                    }
                    self.app_late(state, &app, now);
                }
                Some((_, Due::Refused(client))) => self.note_refused(state, client, now),
                Some((_, Due::Waits)) => {
                    self.tells_waits = false;
                    let waits = Came::Progress { part: None, text: WAITS.to_owned() };
                    let told: Vec<(Asker, Came)> = self
                        .waiting()
                        .filter_map(|number| Some((self.open.get(&number)?.asker?, waits.clone())))
                        .collect();
                    self.came.extend(told);
                }
                None => {}
            }
        }
        self.settle(state, now);
    }

    /// When the next one of them is late, by the clock of [`Now::tick`].
    pub fn next_tick(&self) -> Option<Duration> {
        self.due.first().map(|(at, _)| *at)
    }

    /// What an asker is to be told next.
    #[allow(clippy::should_implement_trait, reason = "a queue is emptied, not looped over")]
    pub fn next(&mut self) -> Option<(Asker, Came)> {
        self.came.pop_front()
    }

    /// Takes the marks that were kept.
    pub fn knows_marks(&mut self, marks: Marks) {
        self.marks = marks;
    }

    /// The marks on the apps' state, for whoever keeps them.
    pub fn marks(&mut self) -> &mut Marks {
        &mut self.marks
    }

    /// Whether a mark that stands on an app's state points to `record`,
    /// which the log then keeps.
    pub fn is_marked(&self, record: &Record) -> bool {
        self.marks.point_to(record)
    }

    /// How many clients the window server names now.
    #[cfg(test)]
    fn acting_named(&self) -> usize {
        self.acting.named()
    }

    /// Does what came to be done with the last thing that came, until
    /// everything waits for something from outside.
    fn settle(&mut self, state: &mut State, now: Now) {
        while let Some(number) = self.wake.pop_first() {
            self.advance(state, number, now);
        }
        if !self.tells_waits && self.waiting().next().is_some() {
            self.tells_waits = true;
            self.due.insert((now.tick + WAITS_TOLD_EVERY, Due::Waits));
        }
        self.tell_watched(state);
        self.rest_apps(now);
        self.acting.say(state);
    }

    /// The open ones that wait for the person: for the answer to a card of
    /// theirs, or of one before them.
    fn waiting(&self) -> impl Iterator<Item = Number> {
        let behind = self.behind.iter().filter(|number| {
            let stage = self.open.get(number).map(|open| &open.stage);
            matches!(stage, Some(Stage::Behind(Behind::App | Behind::Card)))
        });
        self.asking.keys().chain(behind).copied()
    }

    /// Has the open one `number` wait for what `stage` says, until `until`
    /// at the longest. Every change of a stage goes through here, which
    /// keeps what is looked up by it.
    fn enter(&mut self, number: Number, stage: Stage, until: Option<Duration>) {
        let Some(open) = self.open.get_mut(&number) else { return };
        let did = open.does();
        if let Stage::Card { card, .. } = &open.stage {
            self.cards.remove(card);
        }
        open.shown = None;
        open.stage = stage;
        if let Stage::Card { card, .. } = &open.stage {
            self.cards.insert(*card, number);
        }
        if let Stage::Behind(_) = open.stage {
            self.behind.insert(number);
        } else {
            self.behind.remove(&number);
        }
        self.acting.turn(open.client, &open.who.name, did, open.does());
        if matches!(open.stage, Stage::Words { .. } | Stage::Card { .. } | Stage::Prompt { .. }) {
            open.patience = None;
            let asking = Asking { turn: open.turn(), app: open.holds_app() };
            self.asking.insert(number, asking);
        } else if self.asking.remove(&number).is_some() {
            self.wake.extend(&self.behind);
        }
        self.wait_until(number, until);
    }

    /// Has the open one `number` be late at `until`.
    fn wait_until(&mut self, number: Number, until: Option<Duration>) {
        let Some(open) = self.open.get_mut(&number) else { return };
        if let Some(before) = std::mem::replace(&mut open.until, until) {
            self.due.remove(&(before, Due::Open(number)));
        }
        if let Some(until) = until {
            self.due.insert((until, Due::Open(number)));
        }
    }

    /// Takes back what the open one `number` has out: its card, and its
    /// call in the app.
    fn drop_out(&mut self, state: &mut State, number: Number) {
        let Some(open) = self.open.get(&number) else { return };
        let call = match &open.stage {
            Stage::Card { card, about } => {
                if self.cards.contains_key(card) {
                    state.does.push(Does::Withdraw { card: *card });
                }
                match **about {
                    About::Call { call, .. } => call,
                    _ => None,
                }
            }
            Stage::Words { call } | Stage::Runs { call, .. } | Stage::Prompt { call, .. } => {
                Some(*call)
            }
            Stage::Over { call, .. } => {
                // The app was told of its end, or goes on with it.
                let call = *call;
                if let Some(app) = open.app.clone() {
                    self.forget_call(&app, call);
                }
                return;
            }
            Stage::Stands(_) => {
                if let Some(app) = open.app.clone() {
                    self.stop_watching(&app, number);
                }
                return;
            }
            _ => None,
        };
        // A question has no word that takes it back: its answer is passed
        // over.
        let is_call = !matches!(open.kind, Kind::Complete { .. } | Kind::Prompt { .. });
        if let (Some(app), Some(call)) = (open.app.clone(), call)
            && self.forget_call(&app, call)
            && is_call
        {
            self.say(state, &app, ToApp::Cancel { call });
        }
    }

    /// Looks at the open one `number` anew, with nothing of it out.
    fn look_again(&mut self, state: &mut State, number: Number) {
        self.drop_out(state, number);
        // Its app looks for the target anew too, which may be in another
        // window then, unless the client named one.
        if let Some(open) = self.open.get_mut(&number)
            && !matches!(open.kind, Kind::Call(Order { window: Some(_), .. }))
            && let Some(window) = open.window.take()
        {
            self.acting.done(open.client, window);
        }
        self.enter(number, Stage::New, None);
        self.wake.insert(number);
    }

    /// Takes the open one `number` out of the table, with all it has out.
    fn remove(&mut self, state: &mut State, number: Number) -> Option<Open> {
        self.drop_out(state, number);
        self.let_go(number);
        self.enter(number, Stage::New, None);
        let open = self.open.remove(&number)?;
        self.wake.remove(&number);
        if let Some(window) = open.window {
            self.acting.done(open.client, window);
        }
        if let Some(app) = &open.app {
            self.of_app.remove(&(app.clone(), number));
            if open.client != 0
                && let Some(peer) = self.apps.get_mut(app)
            {
                peer.last_client = (open.client, open.who.name.clone());
            }
        }
        Some(open)
    }

    /// The client of the open one `number` waits for it no more. Returns
    /// who did.
    fn let_go(&mut self, number: Number) -> Option<Asker> {
        let open = self.open.get_mut(&number)?;
        let asker = open.asker.take()?;
        self.askers.remove(&asker);
        if let Some(load) = self.loads.get_mut(&asker.conn) {
            load.count -= 1;
            load.bytes -= open.bytes;
            if load.count == 0 {
                self.loads.remove(&asker.conn);
            }
        }
        Some(asker)
    }

    /// The open one `number` is over: its asker hears `came`, and the log
    /// has `end`.
    fn end(
        &mut self,
        state: &mut State,
        number: Number,
        came: Option<Came>,
        end: log::End,
        now: Now,
    ) {
        let asker = self.open.get(&number).and_then(|open| open.asker);
        let Some(open) = self.remove(state, number) else { return };
        if let (Some(asker), Some(came)) = (asker, came) {
            self.came.push_back((asker, came));
        }
        self.note_end(state, &open, end, now);
    }

    /// The open one `number` is over, and did not do what it was to: its
    /// client, or the app that asked, hears `told`.
    fn tell(&mut self, state: &mut State, number: Number, told: Told, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        if let Kind::Work(_) = open.kind {
            return self.answer_app(state, number, Err(told));
        }
        // Whoever asks for an app hears the same whatever became of the
        // card, as `grants` has it too.
        let told = match (&open.kind, told) {
            (Kind::Access { .. }, Told::NotAnswered | Told::Away | Told::TakenBack) => {
                Told::Declined
            }
            (_, told) => told,
        };
        let end = match &told {
            Told::Stopped(why) => log::End::Canceled { by: Canceler::App, why: why.clone() },
            told => log::End::Not { why: told.to_string() },
        };
        self.end(state, number, Some(Came::Told(told)), end, now);
    }

    /// The open one `number` is given up. A command that runs may have
    /// changed something, which the app has a while to say.
    fn give_up(&mut self, state: &mut State, number: Number, by: Canceler, now: Now) {
        if by == Canceler::Client {
            self.count_taken_back(state, number, now);
            self.count_prompt_taken_back(state, number, now);
        }
        let Some(open) = self.open.get(&number) else { return };
        let told = match by {
            Canceler::Person | Canceler::Program => Some(Told::TakenBack),
            Canceler::Stop => Some(Told::StoppedByThePerson),
            Canceler::Client | Canceler::App => None,
        };
        if let Kind::Work(_) = open.kind {
            return self.answer_app(state, number, Err(told.unwrap_or(Told::TakenBack)));
        }
        let end = log::End::Canceled { by, why: None };
        match open.stage {
            // It was given up already, and has a while left. Or its client
            // was told that the work goes on, as it does without that
            // client, and ends if the person takes the app back.
            Stage::Over { .. } if open.until.is_some() || by == Canceler::Client => {}
            Stage::Runs { call, .. } | Stage::Prompt { call, .. } | Stage::Over { call, .. }
                if open.nature != Nature::Reads =>
            {
                if let Some(app) = open.app.clone() {
                    let ends = match by {
                        Canceler::Stop => ToApp::Hold { call },
                        _ => ToApp::Cancel { call },
                    };
                    self.say(state, &app, ends);
                }
                self.linger(state, number, end, told, Some(now.tick + TELLS_WITHIN), now);
            }
            _ if told == Some(Told::TakenBack) && matches!(open.kind, Kind::Access { .. }) => {
                self.end(state, number, Some(Came::Told(Told::Declined)), end, now);
            }
            _ => self.end(state, number, told.map(Came::Told), end, now),
        }
    }

    /// The client of the command `number` hears the last of it while the
    /// app may still say what it changed.
    fn linger(
        &mut self,
        state: &State,
        number: Number,
        end: log::End,
        told: Option<Told>,
        until: Option<Duration>,
        now: Now,
    ) {
        let asker = self.let_go(number);
        if let (Some(asker), Some(told)) = (asker, told) {
            self.came.push_back((asker, Came::Told(told)));
        }
        let Some(open) = self.open.get_mut(&number) else { return };
        let (Stage::Runs { call, .. } | Stage::Prompt { call, .. } | Stage::Over { call, .. }) =
            open.stage
        else {
            return;
        };
        // What the log needs of the arguments is small, and an app may hold
        // many of these.
        if open.summed.is_none() {
            open.summed = Some(open.summary(state, now));
            open.kind.forget_arguments();
        }
        self.enter(number, Stage::Over { call, end }, until);
    }

    /// The stage of the open one `number` lasted too long.
    fn late(&mut self, state: &mut State, number: Number, now: Now) {
        let Some(open) = self.open.get(&number) else { return };
        match &open.stage {
            Stage::New => {}
            Stage::Rule => self.tell(state, number, Told::NotNow, now),
            Stage::App => {
                let app = open.app.clone();
                self.tell(state, number, Told::NotNow, now);
                if let Some(app) = app {
                    self.stop_waiting_for(state, &app, now);
                }
            }
            Stage::Behind(why) => {
                let why = *why;
                self.waited_out(state, number, why, now);
            }
            Stage::Words { .. } => {
                let told =
                    if open.nature == Nature::Reads { Told::TookTooLong } else { Told::NotNow };
                self.tell(state, number, told, now);
            }
            Stage::Card { card, .. } => {
                state.does.push(Does::Withdraw { card: *card });
                self.cards.remove(card);
                self.card_answered(state, number, Answer::Unanswered, 0, now);
            }
            Stage::Runs { call, .. } | Stage::Prompt { call, .. } => {
                let call = *call;
                self.run_late(state, number, call, now);
            }
            Stage::Over { end, .. } => {
                let end = end.clone();
                self.end(state, number, None, end, now);
            }
            Stage::Stands(_) => self.watch_late(state, number, now),
        }
    }

    /// The open ones that are about `app`, the first that came first.
    fn all_of(&self, app: &AppKey) -> Vec<Number> {
        let all = (app.clone(), 0)..=(app.clone(), Number::MAX);
        self.of_app.range(all).map(|(_, number)| *number).collect()
    }
}

impl Running for Calls {
    fn windows(&self, app: &AppKey) -> &[Window] {
        self.apps.get(app).map_or(&[], |peer| &peer.windows)
    }

    fn documents(&self, app: &AppKey) -> &[Document] {
        self.apps.get(app).map_or(&[], |peer| &peer.documents)
    }
}

impl Open {
    fn new(client: ClientNumber, who: Named, app: Option<AppKey>, kind: Kind) -> Open {
        let stricter = match &kind {
            Kind::Work(Work { held: Held::Command { shown, .. }, .. }) => shown.stricter,
            _ => None,
        };
        Open {
            asker: None,
            client,
            who: Box::new(who),
            app,
            kind,
            nature: Nature::Reads,
            task: false,
            stage: Stage::New,
            until: None,
            patience: None,
            shown: None,
            answer: None,
            allowed: false,
            locked: None,
            stricter,
            loosened: None,
            may_act: None,
            picture: None,
            touched: Vec::new(),
            untold: None,
            window: None,
            bytes: 0,
            stood: false,
            began: None,
            chose: None,
            summed: None,
        }
    }

    /// How long its app may take over it once it runs. A task of a long
    /// command stays `working` for as long as the work does (design 43.2).
    fn limit(&self) -> Option<Duration> {
        (!(self.task && self.nature == Nature::Long)).then(|| self.nature.limit())
    }

    /// The ID of the action it is about, and what kind that has to be.
    fn called(&self) -> Option<(&str, &[ActionKind])> {
        Some(match &self.kind {
            Kind::Access { .. } => return None,
            Kind::Call(order) => (&order.action.0, &[ActionKind::Command, ActionKind::Query]),
            Kind::Watch { order, .. } => (&order.action.0, &[ActionKind::Query]),
            Kind::Complete { action, .. } => (action, &[ActionKind::Query, ActionKind::Prompt]),
            Kind::Prompt { prompt, .. } => (&prompt.0, &[ActionKind::Prompt]),
            Kind::Work(work) => match &work.held {
                Held::Command { action, .. } | Held::PageCommand { action, .. } => {
                    (action, &[ActionKind::Command])
                }
                Held::Link { .. } | Held::PageLink { .. } | Held::Marked { .. } => return None,
            },
        })
    }

    /// The app and the action it is about, if the app offers that to
    /// clients now.
    fn action<'a>(&self, catalog: &'a Catalog) -> Option<(&'a App, &'a Action)> {
        let (id, kinds) = self.called()?;
        let app = catalog.app(self.app.as_ref()?)?;
        let action = app.action(id)?;
        (action.scriptable && kinds.contains(&action.kind)).then_some((app, action))
    }

    /// `action`, which it is about, as strict as its app found this call:
    /// what the grants are to judge. Never less strict than `action` is.
    fn as_strict(&self, action: &Action) -> Option<Action> {
        let risk = match self.stricter? {
            Stricter::Reads => Risk::Sensitive,
            Stricter::Changes | Stricter::AlwaysAsked => Risk::Change,
        };
        let always_ask = action.always_ask || self.stricter == Some(Stricter::AlwaysAsked);
        Some(Action { risk: action.risk.at_least(risk), always_ask, ..action.clone() })
    }

    /// Its arguments.
    fn arguments(&self) -> Option<&Arguments> {
        match &self.kind {
            Kind::Call(order) | Kind::Watch { order, .. } => Some(&order.arguments),
            Kind::Prompt { arguments, .. } => Some(arguments),
            Kind::Access { .. } | Kind::Complete { .. } | Kind::Work(_) => None,
        }
    }

    /// With whose cards its own take turns.
    fn turn(&self) -> Turn {
        match (&self.kind, &self.app) {
            (Kind::Work(Work { held: Held::Command { .. } | Held::Link { .. }, .. }), _) => {
                Turn::Client(self.client)
            }
            (Kind::Work(_), Some(app)) => Turn::App(app.clone()),
            _ => Turn::Client(self.client),
        }
    }

    /// The app whose calls its card holds. A first card is about no call:
    /// what it says stays true whatever an app does.
    fn holds_app(&self) -> Option<AppKey> {
        match &self.stage {
            Stage::Card { about, .. } if matches!(**about, About::First(_)) => None,
            _ => self.app.clone(),
        }
    }

    /// What the status area says of it.
    fn does(&self) -> Option<(Doing, AppKey)> {
        let doing = match self.stage {
            _ if matches!(self.kind, Kind::Work(_)) => return None,
            Stage::App
            | Stage::Words { .. }
            | Stage::Runs { .. }
            | Stage::Prompt { .. }
            | Stage::Over { .. } => Doing::Uses,
            Stage::Stands(_) => Doing::Follows,
            Stage::New | Stage::Rule | Stage::Behind(_) | Stage::Card { .. } => return None,
        };
        Some((doing, self.app.clone()?))
    }
}

impl Kind {
    /// How many bytes a client's part of it has.
    fn bytes(&self) -> usize {
        // Values that came as JSON are written as JSON again.
        let size = |arguments: &Arguments| {
            serde_json::to_vec(arguments).map_or(OPEN_BYTES_MOST, |json| json.len())
        };
        match self {
            Kind::Access { words } => words.len(),
            Kind::Call(order) => size(&order.arguments),
            Kind::Watch { order, address } => size(&order.arguments) + address.len(),
            Kind::Complete { argument, typed, .. } => argument.len() + typed.len(),
            Kind::Prompt { arguments, .. } => size(arguments),
            Kind::Work(_) => 0,
        }
    }

    fn forget_arguments(&mut self) {
        if let Kind::Call(order) = self {
            order.arguments = Arguments::new();
        }
    }
}

impl Nature {
    fn of(action: &Action) -> Nature {
        match action.kind {
            ActionKind::Query | ActionKind::Prompt => Nature::Reads,
            ActionKind::Command if replies(action) => Nature::Replies,
            ActionKind::Command if action.long => Nature::Long,
            ActionKind::Command => Nature::Runs,
        }
    }

    /// How long the app may take.
    fn limit(self) -> Duration {
        match self {
            Nature::Reads | Nature::Runs => ANSWERS_WITHIN,
            Nature::Replies | Nature::Long => WORKS_WITHIN,
        }
    }
}

/// Whether the command `action` answers with a value of its own. The
/// schema of any other has the one property `done`, which is true.
fn replies(action: &Action) -> bool {
    let done = |schema: &serde_json::Value| {
        schema.pointer("/properties/done/const") == Some(&serde_json::Value::Bool(true))
    };
    action.output_schema.as_ref().is_some_and(|schema| !done(schema.json()))
}
