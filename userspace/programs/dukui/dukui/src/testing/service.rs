// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's AI client (section 23.2 of the design): the test app's host has
//! a connection to a stand-in for actionsd(8), in memory, over which it
//! speaks as it does to the service.
//!
//! The stand-in follows the service's rules for a client that was granted
//! the app and is named "Test": which calls the person is asked about
//! (section 43.5), what a card says, what a yes is held to, and what the
//! client is answered. As the service does, it shows one card of the client
//! at a time and one of the app's own work, in the order they were asked
//! for, and answers no by itself to work of a call it does not know, to
//! marks it was not told of, and to words that go on changing. It has no
//! log, no managers and no pauses after refusals, holds no other call back
//! while a card shows, takes an app's word that a command is `local`, or that
//! the trusted prompt asks in the card's place, as the service does of the
//! programs of the system's image, and knows nothing of the app's manifest, so a query or a `view` command whose
//! argument could carry text out asks nothing here. When a call never ends
//! in a test, look for a card that is still open ([`TestApp::card`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU32;
use std::rc::{Rc, Weak};
use std::time::Duration;

use dukui_actions_protocol::{
    Answer as Said, Arguments, Ask, By, Call, CallNumber, Client, ClientApp, Digest, End, FromApp,
    Go, Held, Mark, Shown, Stricter, ToApp, Wants,
};
use serde_json::{Map, Value, json};

use super::TestApp;
use crate::Text;
use crate::actions::link::Far;
use crate::command::{Attributes, uses};
use crate::host::WindowHost;
use crate::inspector::read::as_read;
use crate::runtime::takers::Took;
#[cfg(feature = "shell")]
use crate::shell::Acted;
use crate::task::Report;

/// The name of the client that [`TestApp::mcp_call`] calls as.
pub(super) const CLIENT: &str = "Test";

/// The number the stand-in gives it.
const CLIENT_NUMBER: u32 = 1;

/// The most cards one test is shown: far more than a test answers, so one
/// that gets there asks without end.
const CARDS_MOST: usize = 1000;

/// The most marks the stand-in keeps, as many as the service knows of one
/// app.
const MARKS_MOST: usize = 10_000;

/// The most reports of one call's progress that are kept: more than a test
/// reads, and the newest stay.
const PROGRESS_MOST: usize = 1000;

/// The longest wait of a call's that settling the app lets pass by itself:
/// the time a call leaves the person who just used the window. A longer one,
/// as for a target that loads, passes with [`TestApp::advance`].
const PASS_MOST: Duration = Duration::from_secs(2);

/// How often settling goes on for a call before it gives up on it.
const ROUNDS_MOST: usize = 1000;

/// How many times in a row a card is shown again because its words changed
/// after the person's yes, as by the service.
const CHANGES_MOST: u32 = 3;

/// The most calls of one connection whose work may ask later, and the most
/// answers that a next card may follow: more than a test has.
const KNOWN_MOST: usize = 1000;

// What the service answers.
const DECLINED: &str = "The person declined.";
const TAKEN_BACK: &str = "Access was taken back.";
const NOT_NOW: &str = "The app is not available now.";
const CHANGED: &str = "The request changed; the person did not answer.";

/// Says how the person answers a card ([`TestApp::answer_card`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// They allow it.
    Allow,
    /// They refuse it, as a card's Cancel does.
    Deny,
}

/// Holds a card as the person is shown it ([`TestApp::card`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShownCard {
    /// What it says is to be done: the sentence, then a `label: value` line
    /// for each argument the sentence does not place, and the app's own
    /// question for a command marked `confirm`.
    pub text: String,
    /// The line that says who asks, or none for the app's own work.
    pub client: Option<String>,
    /// The ID of the command it asks about: on a link's card the one whose
    /// chain opens it, and on a mark's the first command that left the mark.
    pub command: String,
    /// Whether the person could choose not to be asked again.
    pub relaxable: bool,
    /// What the window server is to do for the command, as the desktop's own
    /// app says it ([`ActsOn::act`](crate::ActsOn::act)).
    pub acts: Vec<crate::DesktopAct>,
}

/// Holds what a client's call was answered with.
#[derive(Clone, Debug, PartialEq)]
pub struct CallResult {
    text: String,
    structured: Option<Value>,
}

impl CallResult {
    fn value(value: Value) -> CallResult {
        let text = if value.is_object() {
            value.to_string()
        } else {
            json!({ "value": value }).to_string()
        };
        CallResult { text, structured: Some(value) }
    }

    fn error(why: impl Into<String>) -> CallResult {
        CallResult { text: why.into(), structured: None }
    }

    /// Whether the call did what it was for.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.structured.is_some()
    }

    /// Whether it did not.
    #[must_use]
    pub fn is_error(&self) -> bool {
        !self.is_ok()
    }

    /// The text the client reads: the answer as JSON, or why there is none.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The answer's structured content, out of its `{"value": ..}` when it
    /// is no object, or none for an error.
    #[must_use]
    pub fn structured(&self) -> Option<&Value> {
        self.structured.as_ref()
    }
}

/// One call, as the stand-in and the test both see it.
#[derive(Debug)]
struct Called {
    number: CallNumber,
    action: String,
    /// It reads, so a card says what would be read.
    reads: bool,
    relaxable: bool,
    /// The client waits for a value of a command's.
    returns: bool,
    /// How many times the person allowed words that changed since.
    changes: u32,
    /// The app said that the window server is to do something for it.
    acts: bool,
    progress: Vec<Report>,
    result: Option<CallResult>,
}

/// Follows a client's call in a test ([`TestApp::mcp_call`]).
#[derive(Debug)]
pub struct TestCall {
    call: Rc<RefCell<Called>>,
    wire: Weak<RefCell<Far>>,
}

impl TestCall {
    /// Whether the client has its answer.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.call.borrow().result.is_some()
    }

    /// What the client is answered.
    ///
    /// # Panics
    ///
    /// When the call has no answer yet: the app has to settle, or a card
    /// waits for [`TestApp::answer_card`].
    #[must_use]
    pub fn result(&self) -> CallResult {
        let call = self.call.borrow();
        let action = &call.action;
        call.result.clone().unwrap_or_else(|| {
            panic!(
                "the call of {action} has no answer yet: settle the app, or answer the card that \
                 `TestApp::card` gives"
            )
        })
    }

    /// The progress the client was sent so far.
    #[must_use]
    pub fn progress(&self) -> Vec<Report> {
        self.call.borrow().progress.clone()
    }

    /// Gives the call up, as a client's `notifications/cancelled` does. The
    /// app hears it as it goes on, with [`TestApp::settle`].
    pub fn cancel(&self) {
        let call = self.call.borrow();
        if call.result.is_none()
            && let Some(wire) = self.wire.upgrade()
        {
            wire.borrow_mut().say(&ToApp::Cancel { call: call.number });
        }
    }

    /// Has the person stop every client while the call goes on, which the
    /// app's work sees in [`Progress::is_held`](crate::Progress::is_held).
    pub fn stop_client(&self) {
        let call = self.call.borrow();
        if call.result.is_none()
            && let Some(wire) = self.wire.upgrade()
        {
            wire.borrow_mut().say(&ToApp::Hold { call: call.number });
        }
    }
}

/// What a card's answer is told to.
#[derive(Debug)]
enum About {
    /// The card of a call, with the digest of its words.
    Call(CallNumber, Digest),
    /// The card of work the app holds, by the app's number for it.
    Held {
        ask: u64,
        digest: Digest,
        /// How many cards before it got a yes to words that changed since.
        changes: u32,
        /// Whether the work is the app's own.
        own: bool,
    },
}

impl About {
    /// Whether it is the app's own, which take turns apart from the client's.
    fn is_own(&self) -> bool {
        matches!(self, About::Held { own: true, .. })
    }

    fn is_held(&self, number: u64) -> bool {
        matches!(self, About::Held { ask, .. } if *ask == number)
    }
}

#[derive(Debug)]
struct Card {
    shown: ShownCard,
    about: About,
    open: bool,
}

/// What the stand-in for the service keeps.
#[derive(Default)]
pub(super) struct Stand {
    /// The connection to the running app.
    wire: Option<Rc<RefCell<Far>>>,
    /// The calls that have no answer yet.
    calls: Vec<Rc<RefCell<Called>>>,
    /// Every card shown, the oldest first.
    cards: Vec<Card>,
    /// Those that wait for the one before them to be answered, as many as
    /// the app asks for at most.
    waiting: VecDeque<Card>,
    /// The commands of the calls this connection brought, whose work may ask
    /// for more: at most [`KNOWN_MOST`].
    began: BTreeMap<CallNumber, String>,
    /// The app's cards that got a yes, each with how many of the cards
    /// before it did too: at most [`KNOWN_MOST`].
    allowed: BTreeMap<u64, u32>,
    marks: BTreeMap<u64, Mark>,
    /// The clients' answers that the person relaxed, by client and command.
    relaxed: BTreeSet<(String, String)>,
    /// The app that the client is, if it is one.
    client_app: Option<ClientApp>,
    last: CallNumber,
    /// The last serial given for a command's acts.
    serial: u32,
    /// What the window server answers to the acts of a serial given from now
    /// on.
    #[cfg(feature = "shell")]
    acts_come_to: Option<Acted>,
    /// Something was said to the app since it last turned.
    pub(super) said: bool,
}

impl Stand {
    /// A new run of the app is connected. What the last one had is over, and
    /// this one tells its marks again.
    pub(super) fn connect(&mut self, far: Far) {
        for call in self.calls.drain(..) {
            call.borrow_mut().result = Some(CallResult::error("The app stopped."));
        }
        self.waiting.clear();
        self.cards.iter_mut().for_each(|card| card.open = false);
        self.marks.clear();
        self.began.clear();
        self.allowed.clear();
        self.wire = Some(Rc::new(RefCell::new(far)));
    }

    fn say(&mut self, message: &ToApp) {
        if let Some(wire) = &self.wire {
            wire.borrow_mut().say(message);
            self.said = true;
        }
    }

    fn call(&self, number: CallNumber) -> Option<&Rc<RefCell<Called>>> {
        self.calls.iter().find(|call| call.borrow().number == number)
    }

    /// Ends the call `number` with `result`, and takes its card away.
    fn end(&mut self, number: CallNumber, result: CallResult) {
        let Some(at) = self.calls.iter().position(|call| call.borrow().number == number) else {
            return;
        };
        self.calls.remove(at).borrow_mut().result = Some(result);
        self.close(|about| matches!(about, About::Call(call, _) if *call == number));
    }

    fn close(&mut self, which: impl Fn(&About) -> bool) {
        self.waiting.retain(|card| !which(&card.about));
        for card in self.cards.iter_mut().filter(|card| which(&card.about)) {
            card.open = false;
        }
        self.show_next();
    }

    fn show(&mut self, shown: ShownCard, about: About) {
        self.waiting.push_back(Card { shown, about, open: true });
        self.show_next();
    }

    /// Shows the cards that wait for none any more.
    fn show_next(&mut self) {
        for own in [false, true] {
            let is_one = |card: &Card| card.about.is_own() == own;
            if self.cards.iter().any(|card| card.open && is_one(card)) {
                continue;
            }
            let next = self.waiting.iter().position(is_one);
            let Some(card) = next.and_then(|at| self.waiting.remove(at)) else { continue };
            assert!(
                self.cards.len() < CARDS_MOST,
                "the app asked the person {CARDS_MOST} times; the last card said {:?}",
                card.shown.text
            );
            self.cards.push(card);
        }
    }

    /// Tells the app that the person cannot be asked for the card `ask`.
    fn no(&mut self, ask: u64, why: &str) {
        self.say(&ToApp::Answered { ask, answer: Said::No { why: why.to_owned() } });
    }

    /// Whether a call this connection brought began the chain of work that
    /// the app holds.
    fn knows(&self, client: &Client, call: CallNumber) -> bool {
        client.number == CLIENT_NUMBER && self.began.contains_key(&call)
    }

    fn is_relaxed(&self, client: &str, action: &str) -> bool {
        self.relaxed.contains(&(client.to_owned(), action.to_owned()))
    }

    fn keep(&mut self, mark: Mark) {
        if self.marks.len() < MARKS_MOST || self.marks.contains_key(&mark.number) {
            self.marks.insert(mark.number, mark);
        }
    }
}

/// How the person is asked about a client's call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asks {
    Never,
    /// Each time, until they choose not to be asked again.
    Relaxably,
    Always,
}

impl Asks {
    /// The service's rule for a command of these attributes.
    fn command(attributes: &Attributes) -> Asks {
        let Attributes { destructive, confirm, always_ask, view, uses, standard, .. } = *attributes;
        let reverts = standard == Some("file.revert");
        let guarded = uses.iter().any(|used| uses::ALWAYS_ASKED.contains(used));
        if destructive || confirm || always_ask || reverts || guarded {
            Asks::Always
        } else if view && !uses.iter().any(|used| uses::SENDING.contains(used)) {
            Asks::Never
        } else {
            Asks::Relaxably
        }
    }
}

/// What the app offers a client by an ID.
enum Offer {
    Command(Attributes),
    Query(Asks),
    /// The person alone, or the app alone, has it.
    NotOffered,
    /// Nothing takes it: the app says why.
    Unknown,
}

/// `shown` as the person reads it.
fn words(shown: &Shown) -> String {
    let mut text = String::new();
    for piece in &shown.says {
        match piece {
            dukui_actions_protocol::Piece::Words(words)
            | dukui_actions_protocol::Piece::Name(words) => text.push_str(words),
        }
    }
    for line in &shown.lines {
        text = format!("{text}\n{}: {}", line.label, line.value);
    }
    if !shown.question.is_empty() {
        text = format!("{text}\n{}", shown.question);
    }
    as_read(&text)
}

/// What the app would do with what is marked, as windowd says it.
fn does(wants: Wants) -> (&'static str, &'static str) {
    match wants {
        Wants::Send => ("send ", ""),
        // The address is shown apart.
        Wants::Open => ("open ", ""),
        Wants::Copy => ("copy ", ""),
        Wants::Notify => ("show ", " as a notification"),
        Wants::Share => ("give ", " to another app"),
        Wants::Print => ("print ", ""),
        Wants::Camera => ("use the camera with ", ""),
        Wants::Microphone => ("use the microphone with ", ""),
        Wants::Location => ("use this computer's location with ", ""),
        Wants::Screen => ("record the screen with ", ""),
        Wants::Elevate => ("make changes to this computer with ", ""),
    }
}

fn by(mark: &Mark) -> &str {
    match &mark.by {
        By::Client { name } => name,
        By::Page { site } => site,
        By::Program { program } => program,
    }
}

impl TestApp {
    /// Calls the command or the query `id` with `arguments`, an object
    /// written with [`json!`](crate::testing::json), as an AI client does
    /// that the person let use the app. It is named "Test", and its chains
    /// have `Origin::client("Test")`.
    ///
    /// The call runs as far as it goes without the person: a card it needs
    /// waits for [`TestApp::answer_card`], and tasks it starts finish as the
    /// app settles.
    ///
    /// ```
    /// # use dukui::testing::{Answer, TestApp, json};
    /// # fn mark_done(app: &mut TestApp) {
    /// let call = app.mcp_call("task.set-done", json!({ "task": 3, "done": true }));
    /// app.answer_card(Answer::Allow);
    /// app.settle();
    /// assert!(call.result().is_ok(), "{}", call.result().text());
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// When `arguments` is no object.
    pub fn mcp_call(&mut self, id: &str, arguments: Value) -> TestCall {
        self.start();
        // A task of an earlier call may wait for what the test does next.
        if self.engine_mut().host.tasks_left() == 0 {
            self.settle();
        } else {
            self.attend();
        }
        let Value::Object(arguments) = arguments else {
            panic!("the arguments of {id} are an object, such as `json!({{}})`");
        };
        let offer = self.offer(id, &arguments);
        let (asks, reads, returns) = match &offer {
            Offer::Command(attributes) => {
                (Asks::command(attributes), false, attributes.returns.is_some())
            }
            Offer::Query(asks) => (*asks, true, true),
            Offer::NotOffered | Offer::Unknown => (Asks::Never, false, false),
        };
        self.stand.last += 1;
        let number = self.stand.last;
        let relaxable = asks == Asks::Relaxably;
        let call = Rc::new(RefCell::new(Called {
            number,
            action: id.to_owned(),
            reads,
            relaxable,
            returns,
            changes: 0,
            acts: false,
            progress: Vec::new(),
            result: None,
        }));
        self.stand.calls.push(Rc::clone(&call));
        let wire = self.stand.wire.as_ref().map_or_default(Rc::downgrade);
        if matches!(offer, Offer::NotOffered) {
            let why = "No app or action by that name for this client; see `apps`.";
            self.stand.end(number, CallResult::error(why));
        } else {
            let asked = asks != Asks::Never && !(relaxable && self.stand.is_relaxed(CLIENT, id));
            self.stand.began.insert(number, id.to_owned());
            if self.stand.began.len() > KNOWN_MOST {
                self.stand.began.pop_first();
            }
            self.stand.say(&ToApp::Call(Call {
                call: number,
                client: Client {
                    number: CLIENT_NUMBER,
                    name: CLIENT.to_owned(),
                    app: self.stand.client_app.clone(),
                    key: "7f".into(),
                },
                action: id.to_owned(),
                arguments,
                window: None,
                target: None,
                go: if asked { Go::Ask } else { Go::Run },
            }));
            self.attend();
        }
        TestCall { call, wire }
    }

    /// The card the person is to answer next, if any: the oldest that is
    /// open.
    #[must_use]
    pub fn card(&mut self) -> Option<ShownCard> {
        self.start();
        self.attend();
        let open = self.stand.cards.iter().find(|card| card.open);
        open.map(|card| card.shown.clone())
    }

    /// Every card shown since the test began, the oldest first.
    #[must_use]
    pub fn cards(&mut self) -> Vec<ShownCard> {
        self.start();
        self.attend();
        self.stand.cards.iter().map(|card| card.shown.clone()).collect()
    }

    /// Has the window server answer `outcome` to the acts of each yes from
    /// now on, in place of [`Acted::Done`].
    #[cfg(feature = "shell")]
    pub fn acts_come_to(&mut self, outcome: Acted) {
        self.stand.acts_come_to = Some(outcome);
    }

    /// Answers the card that [`TestApp::card`] gives.
    ///
    /// # Panics
    ///
    /// When no card is open, so that an answer meant for one never goes
    /// unnoticed.
    pub fn answer_card(&mut self, answer: Answer) {
        self.start();
        self.attend();
        let card = self.stand.cards.iter_mut().find(|card| card.open);
        let Some(card) = card else {
            panic!("no card is open, so it is not answered with {answer:?}");
        };
        card.open = false;
        match (&card.about, answer) {
            (About::Call(call, digest), Answer::Allow) => {
                let (call, said_yes_to) = (*call, digest.clone());
                let may_act = self.stand.call(call).is_some_and(|call| {
                    let mut call = call.borrow_mut();
                    call.changes += 1;
                    call.acts
                });
                let may_act = self.serial_for(may_act);
                self.stand.say(&ToApp::Run { call, said_yes_to, may_act });
            }
            (About::Call(call, _), Answer::Deny) => {
                let call = *call;
                self.stand.say(&ToApp::Cancel { call });
                self.stand.end(call, CallResult::error(DECLINED));
            }
            (About::Held { ask, digest, changes, .. }, Answer::Allow) => {
                let said = ToApp::Answered { ask: *ask, answer: Said::Yes { to: digest.clone() } };
                self.stand.allowed.insert(*ask, *changes);
                if self.stand.allowed.len() > KNOWN_MOST {
                    self.stand.allowed.pop_first();
                }
                self.stand.say(&said);
            }
            (About::Held { ask, .. }, Answer::Deny) => {
                let ask = *ask;
                self.stand.no(ask, DECLINED);
            }
        }
        self.stand.show_next();
        self.attend();
    }

    /// The service starts again: over the new connection it knows none of the
    /// calls of before, and numbers its own from one on, as at first.
    #[cfg(test)]
    pub(super) fn restart_service(&mut self) {
        self.start();
        let far = self.engine_mut().host.play_service();
        self.stand.connect(far);
        self.stand.last = 0;
        self.attend();
    }

    /// Has the person have chosen "Don't ask again" for `client`'s calls of
    /// the command or query `id`, as they can on the card of one that is
    /// `relaxable`. Before the app starts or after.
    pub fn relax_for_client(&mut self, client: &str, id: &str) {
        self.stand.relaxed.insert((client.to_owned(), id.to_owned()));
    }

    /// Makes the client the app `id` that `key` signed, for the calls after
    /// this ([`ModelCx::client_app`](crate::ModelCx::client_app)); a program
    /// in no app if there is none, as it is at first.
    pub fn client_is_app(&mut self, app: Option<(&str, &str)>) {
        let app = app.map(|(id, key)| ClientApp { id: id.to_owned(), key: key.to_owned() });
        self.stand.client_app = app;
    }

    /// Turns the app until the open calls wait for the person, for a task or
    /// for longer than [`PASS_MOST`].
    fn attend(&mut self) {
        for _ in 0..ROUNDS_MOST {
            self.show();
            if !self.pass_to_call() {
                return;
            }
        }
    }

    /// Lets the time pass that a call waits for, if it is short. Returns
    /// whether the app is to turn again for one.
    pub(super) fn pass_to_call(&mut self) -> bool {
        let Some(engine) = &mut self.engine else { return false };
        let Some(due) = engine.host.service_due() else { return false };
        let left = Duration::from_nanos(due.saturating_sub(engine.now()));
        if left > PASS_MOST {
            return false;
        }
        engine.pass(u64::try_from(left.as_nanos()).unwrap_or(u64::MAX));
        true
    }

    /// Takes what the app said to the service.
    pub(super) fn play(&mut self) {
        let Some(wire) = &self.stand.wire else { return };
        let heard = wire.borrow_mut().hears();
        for message in heard {
            self.hear_app(message);
        }
    }

    pub(super) fn hear_app(&mut self, message: FromApp) {
        match message {
            FromApp::Hello { marks, .. } => {
                marks.into_iter().for_each(|mark| self.stand.keep(mark));
            }
            FromApp::Marks { left, ended } => {
                ended.iter().for_each(|number| drop(self.stand.marks.remove(number)));
                left.into_iter().for_each(|mark| self.stand.keep(mark));
            }
            FromApp::Ready { call, shown } => self.ready(call, &shown),
            FromApp::Ask(ask) => self.asked(ask),
            FromApp::Withdraw { ask } => {
                self.stand.close(|about| about.is_held(ask));
            }
            FromApp::Progress { call, part, text } => {
                let Some(call) = self.stand.call(call) else { return };
                let mut call = call.borrow_mut();
                if call.progress.len() >= PROGRESS_MOST {
                    call.progress.remove(0);
                }
                let text = (!text.is_empty()).then(|| Text::data(&text));
                call.progress.push(Report::new(part, text));
            }
            FromApp::Ended { call, end, .. } => {
                let Some(returns) = self.stand.call(call).map(|call| call.borrow().returns) else {
                    return;
                };
                self.stand.end(call, result_of(end, returns));
            }
            FromApp::Windows { .. }
            | FromApp::Documents { .. }
            | FromApp::Target { .. }
            | FromApp::Changed { .. }
            | FromApp::Completed { .. }
            | FromApp::Prompted { .. }
            | FromApp::Noted(_) => {}
        }
    }

    /// The app gave the words for the card of the call `number`.
    fn ready(&mut self, number: CallNumber, shown: &Shown) {
        let Some(call) = self.stand.call(number) else { return };
        let (action, reads, relaxable, changes) = {
            let mut call = call.borrow_mut();
            call.acts = !shown.acts.is_empty();
            (call.action.clone(), call.reads, call.relaxable, call.changes)
        };
        // Nobody chooses not to be asked again about a call whose values need
        // a question each time, and an earlier choice does not cover it.
        let relaxable = relaxable && shown.stricter != Some(Stricter::AlwaysAsked);
        let digest = shown.digest();
        // Words that changed take the place of those the person had.
        self.stand.close(|about| matches!(about, About::Call(call, _) if *call == number));
        // What is always asked of an act is asked, whatever was relaxed.
        let may_loosen = shown.acts.iter().all(crate::DesktopAct::may_be_loosened);
        let strict = shown.stricter >= Some(Stricter::AlwaysAsked);
        if relaxable && may_loosen && !strict && self.stand.is_relaxed(CLIENT, &action) {
            let may_act = self.serial_for(!shown.acts.is_empty());
            return self.stand.say(&ToApp::Run { call: number, said_yes_to: digest, may_act });
        }
        if changes > CHANGES_MOST {
            self.stand.say(&ToApp::Cancel { call: number });
            return self.stand.end(number, CallResult::error(CHANGED));
        }
        if shown.by_prompt {
            // The person is asked by `TestApp::administrator_question`.
            let call = self.stand.call(number).expect("it is open");
            call.borrow_mut().changes += 1;
            return self.stand.say(&ToApp::Run {
                call: number,
                said_yes_to: digest,
                may_act: None,
            });
        }
        let app = self.engine_mut().host.app_name();
        let line = if reads {
            format!("{CLIENT} wants to read from {app}:")
        } else {
            format!("{CLIENT} wants {app} to:")
        };
        let card = ShownCard {
            text: words(shown),
            client: Some(line),
            command: action,
            relaxable: relaxable && may_loosen,
            acts: shown.acts.clone(),
        };
        self.stand.show(card, About::Call(number, digest));
    }

    /// The serial a command that has acts runs with, which the headless
    /// window server is told to take once.
    fn serial_for(&mut self, has_acts: bool) -> Option<NonZeroU32> {
        if !has_acts {
            return None;
        }
        self.stand.serial += 1;
        let serial = NonZeroU32::new(self.stand.serial)?;
        #[cfg(feature = "shell")]
        {
            let outcome = self.stand.acts_come_to.unwrap_or(Acted::Done);
            self.engine_mut().host.platform_mut().let_act(serial.get(), outcome);
        }
        Some(serial)
    }

    /// The app holds work that only the person's yes lets go on.
    fn asked(&mut self, ask: Ask) {
        let Ask { ask, follows, held } = ask;
        let after = follows.and_then(|follows| self.stand.allowed.remove(&follows));
        let changes = after.map_or(0, |changes| changes + 1);
        if changes > CHANGES_MOST {
            return self.stand.no(ask, CHANGED);
        }
        let own = matches!(held, Held::Marked { .. });
        let (card, digest) = match held {
            Held::Command { client, call, .. } | Held::Link { client, call, .. }
                if !self.stand.knows(&client, call) =>
            {
                return self.stand.no(ask, TAKEN_BACK);
            }
            Held::Command { client, action, shown, .. } => {
                let digest = shown.digest();
                let attributes = self.engine_mut().host.runtime().held_attributes(ask);
                let relaxable = attributes
                    .is_some_and(|attributes| Asks::command(&attributes) == Asks::Relaxably);
                if relaxable && self.stand.is_relaxed(&client.name, &action) {
                    let answer = Said::Yes { to: digest };
                    return self.stand.say(&ToApp::Answered { ask, answer });
                }
                let app = self.engine_mut().host.app_name();
                let line = format!("{} wants {app} to:", client.name);
                // A yes here is for what this chain does, and is not kept.
                let card = ShownCard {
                    text: words(&shown),
                    client: Some(line),
                    command: action,
                    relaxable: false,
                    acts: Vec::new(),
                };
                (card, digest)
            }
            Held::Link { client, call, address } => {
                let card = ShownCard {
                    text: address.clone(),
                    client: Some(format!("{} wants to open this address:", client.name)),
                    command: self.stand.began.get(&call).cloned().unwrap_or_default(),
                    relaxable: false,
                    acts: Vec::new(),
                };
                (card, Digest::of_link(&address))
            }
            Held::PageCommand { site, action, shown, .. } => {
                let card = ShownCard {
                    text: words(&shown),
                    client: Some(self.page_line(&site)),
                    command: action,
                    relaxable: false,
                    acts: Vec::new(),
                };
                (card, shown.digest())
            }
            Held::PageLink { site, address } => {
                let card = ShownCard {
                    text: address.clone(),
                    client: Some(self.page_line(&site)),
                    command: String::new(),
                    relaxable: false,
                    acts: Vec::new(),
                };
                (card, Digest::of_link(&address))
            }
            Held::Marked { wants, address, marks } => {
                let known = marks.iter().filter_map(|number| self.stand.marks.get(number));
                let known: Vec<Mark> = known.cloned().collect();
                if known.is_empty() || known.len() < marks.len() {
                    return self.stand.no(ask, NOT_NOW);
                }
                self.marked(wants, address.as_deref(), &known)
            }
        };
        self.stand.show(card, About::Held { ask, digest, changes, own });
    }

    /// The line of a card that names the page at the origin `site`.
    fn page_line(&mut self, site: &str) -> String {
        let app = self.engine_mut().host.app_name();
        let site = site.split_once("://").map_or(site, |(_, name)| name);
        format!("A page in {app}: {site}")
    }

    /// The card of the app's own work that wants what `marks` are on, or to
    /// open `address` after them, and the digest of a yes to it.
    fn marked(
        &mut self,
        wants: Wants,
        address: Option<&str>,
        marks: &[Mark],
    ) -> (ShownCard, Digest) {
        let named = marks.iter().map(|mark| (mark.number, mark.item.as_str()));
        let digest = Digest::of_marks(address, named);
        let relaxable = matches!(wants, Wants::Send | Wants::Open | Wants::Share | Wants::Print)
            && marks.iter().all(|mark| matches!(mark.by, By::Client { .. }));
        let command = marks.first().map_or_default(|mark| mark.action.clone());
        let engine = self.engine_mut();
        let app = engine.host.app_name();
        let env = engine.host.shown().tree().env();
        let through = |mark: &Mark| {
            let id = mark.action.replace('.', "-");
            let label = env.text(&Text::message(id.clone()));
            if label == id { mark.action.clone() } else { label }
        };
        let (does, with) = does(wants);
        let changed = |mark: &Mark| format!("{} changed through {}.", by(mark), through(mark));
        let begins = match address {
            Some(address) => format!(
                "{app} wants to open this address in the browser:\n{address}\n\
                 It may lead there because of "
            ),
            None => format!("{app} wants to {does}"),
        };
        let text = if let [mark] = marks {
            format!("{begins}{}{with}, which {}", mark.item, changed(mark))
        } else {
            let mut text = format!("{begins}{} things{with} that AI clients changed:", marks.len());
            for mark in marks {
                text = format!("{text}\n{}: {}", mark.item, changed(mark));
            }
            text
        };
        let card =
            ShownCard { text: as_read(&text), client: None, command, relaxable, acts: Vec::new() };
        (card, digest)
    }

    /// What the app offers a client as `id`.
    fn offer(&mut self, id: &str, arguments: &Arguments) -> Offer {
        let host = &mut self.engine_mut().host;
        let roots: Vec<_> = host.windows().iter().map(WindowHost::root).collect();
        let runtime = host.runtime_mut();
        let taker = runtime.model_taking(id, arguments).or_else(|| {
            let mut roots = roots.into_iter();
            roots.find_map(|root| runtime.taking_in(root, id, arguments).into_iter().next())
        });
        let Some(taker) = taker else { return Offer::Unknown };
        match taker.took {
            Took::Command(Ok(command)) => {
                let attributes = command.attributes();
                if attributes.internal || attributes.not_scriptable {
                    Offer::NotOffered
                } else {
                    Offer::Command(attributes)
                }
            }
            Took::Command(Err(_)) => Offer::Unknown,
            Took::Query => {
                let Some(queries) = runtime.offering_of(taker.to).and_then(|of| of.queries) else {
                    return Offer::Unknown;
                };
                let schemas = (queries.schemas)(&mut crate::folder::Types::default());
                let found = schemas
                    .into_iter()
                    .find(|query| format!("{}.{}", queries.prefix, query.name) == id);
                let Some(query) = found else { return Offer::Unknown };
                if query.flags.contains(&"private") {
                    return Offer::NotOffered;
                }
                let carries = !query.flags.contains(&"local")
                    && query.uses.iter().any(|used| uses::SENDING.contains(used));
                let asks = query.flags.contains(&"sensitive") || carries;
                Offer::Query(if asks { Asks::Relaxably } else { Asks::Never })
            }
        }
    }
}

/// What the client of a call is answered when the app says it ended with
/// `end`, as actionsd answers it. `returns` says that it waits for a value.
fn result_of(end: End, returns: bool) -> CallResult {
    let done = |undo: Option<String>| {
        let mut value = Map::from_iter([("done".to_owned(), Value::Bool(true))]);
        if let Some(undo) = undo {
            value.insert("undo".to_owned(), Value::String(as_read(&undo)));
        }
        CallResult::value(Value::Object(value))
    };
    let why = match end {
        End::Value { value } if returns => return CallResult::value(value),
        End::Value { .. } => return done(None),
        End::Done { undo } if !returns => return done(undo),
        End::Done { .. } => "The app did not answer.",
        End::Refused { why } | End::Failed { why } | End::Stopped { why: Some(why) } => {
            return CallResult::error(as_read(&why));
        }
        End::Stopped { why: None } => "The app stopped this work.",
        End::Declined => DECLINED,
        End::Managed { .. } => "Someone else set this.",
        End::Ambiguous { targets } if !targets.is_empty() => "Several parts could take it.",
        End::Ambiguous { .. } | End::NoTarget => "No open window can take this command.",
        End::Loading => "The app is still loading.",
        End::TookTooLong => "The app took too long to answer.",
        End::NotNow => "The app is not available now.",
    };
    CallResult::error(why)
}
