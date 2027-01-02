// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What waits for the person's answer (sections 8.4, 9.1 and 43.4 of the
//! design): which work is held for a card and which is refused at once,
//! what a yes and a no bring on, in which order, and what the service is
//! told of cards, of marks and for its log. The tests play the service with
//! the messages themselves.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use dukui_actions_protocol::Stricter as Strictness;
use dukui_actions_protocol::{
    ASKS_MOST, Answer, Ask, By, CallNumber, Client, Digest, FromApp, Held, ITEM_MOST, Mark, Noted,
    Piece, Shown, Wants, What,
};

use super::Runtime;
use super::asking::{Asking, Words};
use super::marks::MARKS_ON_A_CARD;
use crate::chain::{Chain, Refusal, Stricter};
use crate::clipboard::ClipboardData;
use crate::command::uses;
use crate::cx::{Destination, Recipient};
use crate::element::Element;
use crate::ids::{Address, InstanceId};
use crate::outbound::may_use;
use crate::task::{Sender, current_work};
use crate::{
    ActsOn, App, Attributes, CommandState, Commands, Component, Cx, Declare, FileRequest, Model,
    ModelCommands, ModelCx, Origin, PermissionRequest, Shared, Text, Url,
};

const PLAIN: Attributes = Attributes::new();
const DESTRUCTIVE: Attributes = Attributes::new().destructive();
const SENDS: Attributes = Attributes::new().uses(&[uses::MAIL_SEND]);
const OPENS: Attributes = Attributes::new().uses(&[uses::LINK_OPEN]);

/// The app's name in these tests.
const APP: &str = "Notes";

thread_local! {
    /// What ran, and what came of it.
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// What the cards name, which a test changes behind a card's back.
    static NAMED: RefCell<String> = const { RefCell::new(String::new()) };
    /// A sender that a command made and keeps.
    static KEPT: RefCell<Option<Sender<Do>>> = const { RefCell::new(None) };
}

fn trace(line: impl Into<String>) {
    TRACE.with_borrow_mut(|trace| trace.push(line.into()));
}

fn take_trace() -> Vec<String> {
    TRACE.with_borrow_mut(std::mem::take)
}

/// Everything the cards name is called `name` from here on.
fn rename(name: &str) {
    NAMED.with_borrow_mut(|named| name.clone_into(named));
}

/// The notes, by their keys.
#[derive(Default)]
struct Notes(BTreeMap<u64, String>);

#[derive(Clone, Debug, PartialEq)]
enum NoteCommand {
    /// Writes a word into each of these notes.
    Write(Vec<u64>),
    /// Removes a note, and undoes nothing.
    Remove(u64),
    /// Removes every note, which the person is always asked about.
    Wipe,
}

impl Commands for NoteCommand {
    fn id(&self) -> &'static str {
        match self {
            NoteCommand::Write(_) => "note.write",
            NoteCommand::Remove(_) => "note.remove",
            NoteCommand::Wipe => "note.wipe",
        }
    }

    fn attributes(&self) -> Attributes {
        if *self == NoteCommand::Wipe { DESTRUCTIVE } else { PLAIN }
    }
}

impl ModelCommands for NoteCommand {
    type Model = Notes;
}

impl Model for Notes {
    type Command = NoteCommand;

    fn declare(d: &mut Declare<Notes>) {
        d.reports_touched();
    }

    fn run(&mut self, command: NoteCommand, cx: &mut ModelCx<Notes>) {
        match command {
            NoteCommand::Write(keys) => {
                for key in keys {
                    self.0.insert(key, "word".to_owned());
                    cx.touched(key);
                    cx.undo(NoteCommand::Remove(key));
                }
            }
            NoteCommand::Remove(key) => {
                self.0.remove(&key);
                cx.removed(key);
            }
            NoteCommand::Wipe => {
                trace("wiped");
                cx.undo(NoteCommand::Write(self.0.keys().copied().collect()));
                self.0.clear();
                cx.touched_all();
            }
        }
    }
}

/// A command that does what a test says, in the window.
#[derive(Clone)]
struct Do {
    id: &'static str,
    attributes: Attributes,
    work: Arc<Work>,
}

type Work = dyn Fn(&mut Desk, &mut Cx<Desk>) + Send + Sync;

impl std::fmt::Debug for Do {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id)
    }
}

impl PartialEq for Do {
    fn eq(&self, other: &Do) -> bool {
        self.id == other.id
    }
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        self.id
    }

    fn attributes(&self) -> Attributes {
        self.attributes
    }

    fn in_range(&self) -> bool {
        self.id != "desk.far"
    }
}

/// The command `id` of these `attributes`, which does `work`.
fn act(
    id: &'static str,
    attributes: Attributes,
    work: impl Fn(&mut Desk, &mut Cx<Desk>) + Send + Sync + 'static,
) -> Do {
    Do { id, attributes, work: Arc::new(work) }
}

/// The command `id` of these `attributes`, which says that it ran.
fn say(id: &'static str, attributes: Attributes) -> Do {
    act(id, attributes, move |_, _| trace(id))
}

/// A plain command that sends `then` on, one after the other.
fn sends_on(then: impl Fn() -> Vec<Do> + Send + Sync + 'static) -> Do {
    act("desk.begin", PLAIN, move |_, cx| then().into_iter().for_each(|next| cx.run_next(next)))
}

/// Sends the note 3 as `id`, named as what is sent.
fn send_note(id: &'static str) -> Do {
    act(id, SENDS, move |_, _| trace(id)).naming()
}

/// Has a task ask to send the note 3, and says what it heard.
fn send_in_task(id: &'static str) -> Do {
    act(id, PLAIN, move |desk, cx| {
        cx.sending_from(&desk.notes, &3_u64);
        let work = async {
            let asking = current_work().expect("a task's work");
            may_use(&asking, uses::MAIL_SEND).await
        };
        let heard = |came: Result<(), Refusal>| {
            act("desk.heard", PLAIN, move |_, cx| {
                trace(format!("task heard {came:?}"));
                cx.run_next(say("desk.after-task", PLAIN));
            })
        };
        cx.spawn(work, heard).replacing("send");
    })
}

/// A stream of numbers.
struct Count(std::ops::Range<usize>);

impl futures_core::Stream for Count {
    type Item = usize;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<usize>> {
        std::task::Poll::Ready(self.0.next())
    }
}

/// Opens `address`, and says how the command that did so ended.
fn open(address: &'static str, attributes: Attributes) -> Do {
    act("desk.open", attributes, move |_, cx| cx.open_url(&Url::parse(address).unwrap()))
}

impl Do {
    /// The same, sent by a command of its own that names the note 3 as what
    /// is sent.
    fn naming(self) -> Do {
        act("desk.name", PLAIN, move |desk, cx| {
            cx.sending_from(&desk.notes, &3_u64);
            cx.run_next(self.clone());
        })
    }

    /// The same, of these `attributes`.
    fn with(self, attributes: Attributes) -> Do {
        Do { attributes, ..self }
    }

    /// The same, sent by a plain command of its own that says how it ended.
    fn heard(self) -> Do {
        act("desk.ask", PLAIN, move |_, cx| {
            let me = Own(cx.core.me);
            cx.send(&me, self.clone()).then(|came: Result<(), Text>| {
                let came = came.map_err(|why| why.in_english());
                act("desk.heard", PLAIN, move |_, _| trace(format!("heard {came:?}")))
            });
        })
    }
}

/// The window itself, as something its commands can be sent to.
struct Own(Address);

impl Recipient for Own {
    type Command = Do;

    fn destination(&self) -> Destination {
        Destination(self.0)
    }
}

struct Desk {
    notes: Shared<Notes>,
    /// Notes that nothing else holds.
    aside: Option<Shared<Notes>>,
    /// Nothing can be wiped now.
    locked: bool,
}

impl Component for Desk {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        Element::empty()
    }

    fn command_state(&self, command: &Do) -> CommandState {
        if self.locked && command.id == "desk.wipe" {
            CommandState::unavailable(Text::data("locked"))
        } else {
            CommandState::available()
        }
    }

    /// The sound goes too low to hear the screen reader by.
    fn acts_on(&self, command: &Do, on: &mut ActsOn) {
        if command.id == "desk.hush" {
            on.stricter(Strictness::AlwaysAsked);
        }
    }

    fn run(&mut self, command: Do, cx: &mut Cx<Desk>) {
        (command.work)(self, cx);
    }
}

/// An app of one window, and the service that shows its cards.
struct Test {
    runtime: Runtime,
    root: InstanceId,
    calls: CallNumber,
    /// The chain of each of them.
    called: Vec<Arc<Chain>>,
    /// The marks the service knows of.
    marks: BTreeMap<u64, Mark>,
    withdrawn: Vec<u64>,
    noted: Vec<Noted>,
}

fn terminal() -> Client {
    Client { number: 7, name: "Terminal".into(), app: None, key: "7f".into() }
}

fn words() -> Words {
    let named = || NAMED.with_borrow(Clone::clone);
    Words {
        shown: Box::new(move |command| {
            let says = vec![Piece::Words(command.id().to_owned()), Piece::Name(named())];
            Shown {
                says,
                lines: Vec::new(),
                question: String::new(),
                items: Vec::new(),
                acts_on: None,
                stricter: None,
                acts: Vec::new(),
                by_prompt: false,
            }
        }),
        name: Box::new(move |key| Some(format!("Note {key}{}", named()))),
    }
}

impl Test {
    fn new() -> Test {
        rename("");
        let now = "2026-12-12T11:32:00Z".parse().unwrap();
        let (rng, folders) = (crate::rng::Rng::seeded(1), crate::app::Folders::nowhere());
        let app = App::new("org.dukovo.test").model(Notes::default());
        let mut runtime = app.start(Box::new(move || now), rng, folders);
        runtime.ask_the_service(words());
        runtime.set_app_name(APP.to_owned());
        let aside = Some(Shared::new(Notes::default()));
        let root = runtime.open_root(Desk { notes: Shared::of_app(), aside, locked: false });
        runtime.settle();
        take_trace();
        let (marks, withdrawn, noted) = (BTreeMap::new(), Vec::new(), Vec::new());
        Test { runtime, root, calls: 0, called: Vec::new(), marks, withdrawn, noted }
    }

    /// Runs `command` in the window, in `chain`, and gives what ran.
    fn run_in(&mut self, chain: Arc<Chain>, command: Do) -> Vec<String> {
        self.runtime.send_in(Address::Instance(self.root), Box::new(command), chain);
        self.runtime.run_until_idle();
        take_trace()
    }

    /// A client's call of `command`.
    fn call(&mut self, command: Do) -> Vec<String> {
        self.calls += 1;
        let call = self.runtime.client_call(terminal(), self.calls);
        let chain = Arc::new(Chain::called(call, &command));
        self.called.push(Arc::clone(&chain));
        self.run_in(chain, command)
    }

    /// Whether work of the call `call` waits for a card.
    fn holds(&self, call: usize) -> bool {
        self.runtime.holds_work_of(&self.called[call - 1])
    }

    /// `command` in a chain that `origin` begins, and no call.
    fn begin(&mut self, origin: Origin, command: Do) -> Vec<String> {
        let chain = Chain::begun(origin, &command);
        self.run_in(Arc::new(chain), command)
    }

    /// `command` in a chain of the app's own, as a timer's.
    fn tick(&mut self, command: Do) -> Vec<String> {
        self.begin(Origin::App, command)
    }

    /// Changes `desk` as nothing of the app's does.
    fn change(
        &mut self,
        change: impl Fn(&mut Desk, &mut Cx<Desk>) + Send + Sync + 'static,
    ) -> Vec<String> {
        self.begin(Origin::Person, act("desk.change", PLAIN, change))
    }

    /// The client writes into these notes.
    fn write(&mut self, keys: impl IntoIterator<Item = u64>) {
        let write = NoteCommand::Write(keys.into_iter().collect());
        self.calls += 1;
        let call = self.runtime.client_call(terminal(), self.calls);
        let chain = Arc::new(Chain::called(call, &write));
        self.called.push(Arc::clone(&chain));
        let notes = Address::Model(Shared::<Notes>::of_app().id());
        self.runtime.send_in(notes, Box::new(write), chain);
        self.runtime.run_until_idle();
    }

    /// The service hears what the app has to say, and gives the cards it is
    /// asked for.
    fn asked(&mut self) -> Vec<Ask> {
        let mut asks = Vec::new();
        for said in self.runtime.take_for_service() {
            match said {
                FromApp::Marks { left, ended } => {
                    for number in ended {
                        assert!(self.marks.remove(&number).is_some(), "it ends once");
                    }
                    self.marks.extend(left.into_iter().map(|mark| (mark.number, mark)));
                }
                FromApp::Ask(ask) => asks.push(ask),
                FromApp::Withdraw { ask } => self.withdrawn.push(ask),
                FromApp::Noted(noted) => self.noted.push(noted),
                other => panic!("no word of these: {other:?}"),
            }
        }
        asks
    }

    /// The one card the service is asked for.
    fn card(&mut self) -> Ask {
        let mut asks = self.asked();
        assert_eq!(asks.len(), 1, "{asks:?}");
        asks.remove(0)
    }

    /// The person says yes to what the service shows for `ask`.
    fn yes(&mut self, ask: &Ask) -> Vec<String> {
        let to = match &ask.held {
            Held::Command { shown, .. } | Held::PageCommand { shown, .. } => shown.digest(),
            Held::Link { address, .. } | Held::PageLink { address, .. } => Digest::of_link(address),
            Held::Marked { address, marks, .. } => {
                assert!(marks.is_sorted() && !marks.is_empty(), "{marks:?}");
                let marks = marks.iter().map(|mark| (*mark, &*self.marks[mark].item));
                Digest::of_marks(address.as_deref(), marks)
            }
        };
        self.answer(ask, Answer::Yes { to })
    }

    fn no(&mut self, ask: &Ask) -> Vec<String> {
        self.answer(ask, Answer::No { why: "The person declined.".into() })
    }

    fn answer(&mut self, ask: &Ask, answer: Answer) -> Vec<String> {
        self.runtime.card_answered(ask.ask, answer);
        self.runtime.run_until_idle();
        take_trace()
    }

    /// Runs until the tasks are done, or wait for the person.
    fn wait_for_a_card(&mut self) -> Ask {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !self.runtime.needs_service() {
            assert!(self.runtime.wait_for_tasks(deadline), "no task asks");
            self.runtime.run_until_idle();
        }
        self.card()
    }

    /// What the tasks come to.
    fn settled(&mut self) -> Vec<String> {
        self.runtime.settle();
        take_trace()
    }

    /// The names of the items of the marks the service knows of.
    fn items(&self) -> Vec<&str> {
        let mut items: Vec<&str> = self.marks.values().map(|mark| &*mark.item).collect();
        items.sort_unstable();
        items
    }
}

/// The marks that a card is about, and what the work wants.
fn met(ask: &Ask) -> (Wants, Vec<u64>) {
    let Held::Marked { wants, marks, .. } = &ask.held else { panic!("{ask:?} names no marks") };
    (*wants, marks.clone())
}

/// What the sender of a command hears when `refusal` ended it.
fn heard(refusal: Refusal) -> String {
    format!("heard {:?}", Err::<(), _>(refusal.reason().in_english()))
}

// A command that a client's chain reached.

#[test]
fn a_stricter_command_of_a_client_s_chain_waits_for_the_person() {
    let mut test = Test::new();
    assert!(test.call(sends_on(|| vec![say("desk.wipe", DESTRUCTIVE)])).is_empty());
    assert!(test.runtime.needs_service() && test.holds(1));
    let ask = test.card();
    let Held::Command { client, call, action, shown } = &ask.held else { panic!("{ask:?}") };
    assert_eq!((client, *call, &**action), (&terminal(), 1, "desk.wipe"));
    assert_eq!(shown.says[0], Piece::Words("desk.wipe".into()));
    assert!(test.asked().is_empty(), "it is asked for once");
    assert_eq!(test.yes(&ask), ["desk.wipe"]);
    assert!(!test.runtime.needs_service() && !test.holds(1));
}

#[test]
fn a_command_whose_values_are_stricter_than_the_first_s_waits_for_the_person() {
    let mut test = Test::new();
    assert!(test.call(sends_on(|| vec![say("desk.hush", PLAIN)])).is_empty());
    let ask = test.card();
    assert_eq!(test.yes(&ask), ["desk.hush"]);
    // The person's own chain is held to nothing of it.
    let own = test.begin(Origin::App, sends_on(|| vec![say("desk.hush", PLAIN)]));
    assert_eq!(own, ["desk.hush"]);
}

#[test]
fn a_no_fails_the_chain_and_the_sender_hears_the_words_of_any_refusal() {
    let mut test = Test::new();
    let ask = |test: &mut Test| {
        test.call(act("desk.begin", PLAIN, |_, cx| {
            cx.run_next(say("desk.wipe", DESTRUCTIVE).heard());
            cx.run_next(say("desk.after", PLAIN));
        }))
    };
    // The command behind the one that asks came before the held one.
    assert_eq!(ask(&mut test), ["desk.after"]);
    let card = test.card();
    let stricter = Refusal::Stricter(Stricter::Destructive);
    assert_eq!(test.no(&card), [heard(stricter)]);
    ask(&mut test);
    let card = test.card();
    assert_eq!(test.yes(&card), ["desk.wipe", "heard Ok(())"]);
}

#[test]
fn a_change_that_a_client_s_view_command_reaches_is_asked_about() {
    let mut test = Test::new();
    let looks = || sends_on(|| vec![say("desk.set", PLAIN)]).with(PLAIN.view());
    assert!(test.call(looks()).is_empty());
    let ask = test.card();
    assert!(matches!(&ask.held, Held::Command { action, .. } if action == "desk.set"));
    assert_eq!(test.yes(&ask), ["desk.set"]);
}

#[test]
fn what_a_client_may_never_reach_is_refused_and_nobody_is_asked() {
    let mut test = Test::new();
    const UNDECLARED: Attributes = DESTRUCTIVE.uses(&[uses::MAIL_SEND]);
    const NEVER: Attributes = DESTRUCTIVE.not_scriptable();
    for attributes in [UNDECLARED, NEVER] {
        assert!(test.call(sends_on(move || vec![say("desk.wipe", attributes)])).is_empty());
        assert!(!test.runtime.needs_service());
    }
    assert!(test.asked().is_empty());
    let noted = |what| Noted {
        by: By::Client { name: "Terminal".into() },
        first: "desk.begin".into(),
        action: Some("desk.wipe".into()),
        what,
    };
    let unnamed = What::Unnamed { identifier: uses::MAIL_SEND.into() };
    assert_eq!(test.noted, [noted(unnamed), noted(What::NotScriptable)]);
}

#[test]
fn a_command_no_stricter_than_the_first_runs_on_the_answer_to_it() {
    let mut test = Test::new();
    let begin = sends_on(|| vec![say("desk.wipe", DESTRUCTIVE), say("desk.after", PLAIN)]);
    let ran = test.call(begin.with(DESTRUCTIVE));
    assert_eq!(ran, ["desk.wipe", "desk.after"]);
    assert!(!test.runtime.needs_service());
}

#[test]
fn a_chain_with_no_call_for_a_card_to_name_is_refused_a_stricter_command() {
    let mut test = Test::new();
    let page = Origin::page(&Url::parse("https://learn.example.org/").unwrap());
    let wipes = || say("desk.wipe", DESTRUCTIVE).heard();
    let refused = [heard(Refusal::Stricter(Stricter::Destructive))];
    let begin = || sends_on(move || vec![wipes()]);
    assert_eq!(test.begin(page, begin()), refused);
    let apart = act("desk.begin", PLAIN, move |_, cx| {
        cx.run_apart(wipes());
    });
    assert_eq!(test.call(apart), refused);
    assert!(!test.runtime.needs_service());
}

#[test]
fn the_person_is_not_asked_about_a_command_that_cannot_run() {
    let mut test = Test::new();
    // One that is out of its range, and one that is unavailable.
    test.call(sends_on(|| vec![say("desk.far", DESTRUCTIVE)]));
    test.call(act("desk.begin", PLAIN, |desk, cx| {
        desk.locked = true;
        cx.run_next(say("desk.wipe", DESTRUCTIVE));
    }));
    assert!(!test.runtime.needs_service());
    assert!(take_trace().is_empty());
}

#[test]
fn a_command_that_cannot_run_any_more_at_the_yes_is_refused() {
    let mut test = Test::new();
    let wipes = || act("desk.then", PLAIN, |desk, cx| _ = cx.send(&desk.notes, NoteCommand::Wipe));
    test.call(sends_on(move || vec![say("desk.wipe", DESTRUCTIVE).heard(), wipes()]));
    let ask = test.card();
    test.change(|desk, _| desk.locked = true);
    // What waited behind it goes on, and is asked about as itself.
    assert_eq!(test.yes(&ask), ["heard Err(\"locked\")"]);
    let next = test.card();
    assert!(matches!(&next.held, Held::Command { action, .. } if action == "note.wipe"));
    assert_eq!(next.follows, None);
    assert_eq!(test.yes(&next), ["wiped"]);
}

#[test]
fn a_yes_to_words_that_are_no_longer_true_asks_again_in_their_place() {
    let mut test = Test::new();
    rename("Plans");
    test.call(sends_on(|| vec![say("desk.wipe", DESTRUCTIVE)]));
    let first = test.card();
    rename("Letters");
    assert!(test.yes(&first).is_empty());
    let second = test.card();
    assert_eq!(second.follows, Some(first.ask));
    assert_ne!(second.ask, first.ask);
    assert_eq!(test.yes(&second), ["desk.wipe"]);
}

// Work of the app's own that met marks.

#[test]
fn work_that_would_send_what_a_client_left_waits_for_the_marks_card() {
    let mut test = Test::new();
    test.write([3, 4]);
    assert!(test.tick(send_note("post.send")).is_empty());
    let ask = test.card();
    let (wants, marks) = met(&ask);
    assert_eq!((wants, marks.len()), (Wants::Send, 1));
    let mark = &test.marks[&marks[0]];
    assert_eq!(mark.by, By::Client { name: "Terminal".into() });
    assert_eq!((&*mark.action, &*mark.item), ("note.write", "Note 3"));
    assert_eq!(mark.at, 1_797_075_120);
    assert_eq!(test.yes(&ask), ["post.send"]);
    // The mark is cleared for that identifier, and for no other.
    assert_eq!(test.tick(send_note("post.send")), ["post.send"]);
    let share = act("post.share", PLAIN.uses(&[uses::SHARE]), |_, _| trace("shared")).naming();
    assert!(test.tick(share).is_empty());
    let ask = test.card();
    assert_eq!(met(&ask), (Wants::Share, marks));
    assert_eq!(test.yes(&ask), ["shared"]);
}

#[test]
fn a_no_to_the_marks_card_keeps_the_marks_and_fails_the_chain() {
    let mut test = Test::new();
    test.write([3]);
    let sends = || {
        act("desk.name", PLAIN, |desk, cx| {
            cx.sending_from(&desk.notes, &3_u64);
            cx.run_next(say("post.send", SENDS).heard());
        })
    };
    for _ in 0..2 {
        assert!(test.tick(sends()).is_empty());
        let ask = test.card();
        assert_eq!(test.no(&ask), [heard(Refusal::Marked(uses::MAIL_SEND))]);
    }
    assert_eq!(test.items(), ["Note 3"]);
}

#[test]
fn a_task_that_would_send_waits_for_the_person() {
    let mut test = Test::new();
    test.write([3]);
    test.tick(send_in_task("post.later"));
    let ask = test.wait_for_a_card();
    assert_eq!(met(&ask).0, Wants::Send);
    let mut heard = test.no(&ask);
    heard.append(&mut test.settled());
    // Its result is a report, which runs, and its chain is over.
    let refused = format!("task heard {:?}", Err::<(), _>(Refusal::Marked(uses::MAIL_SEND)));
    assert_eq!(heard, [refused]);
    test.tick(send_in_task("post.later"));
    let ask = test.wait_for_a_card();
    let mut heard = test.yes(&ask);
    heard.append(&mut test.settled());
    assert_eq!(heard, ["task heard Ok(())", "desk.after-task"]);
}

#[test]
fn work_that_asks_for_the_same_shares_one_card() {
    let mut test = Test::new();
    test.write([3]);
    test.tick(send_note("post.send"));
    test.tick(send_note("post.send"));
    test.tick(send_note("post.mail"));
    let asks = test.asked();
    assert_eq!(asks.len(), 2, "one for each command: {asks:?}");
    test.tick(send_note("post.send"));
    assert!(test.asked().is_empty(), "the card that shows is for it too");
    assert_eq!(test.yes(&asks[0]), ["post.send", "post.send", "post.send"]);
    assert_eq!(test.no(&asks[1]), Vec::<String>::new());
}

#[test]
fn each_identifier_a_command_uses_gets_a_yes_of_its_own() {
    let mut test = Test::new();
    test.write([3]);
    const BOTH: Attributes = PLAIN.uses(&[uses::MAIL_SEND, uses::PRINT]);
    test.tick(act("post.both", BOTH, |_, _| trace("both")).naming());
    let first = test.card();
    assert_eq!(met(&first).0, Wants::Send);
    // Other work gets the yes to send the note first, so the yes to this
    // card finds only the printing left, which it says nothing of.
    test.tick(send_note("post.send"));
    let other = test.card();
    assert_eq!(test.yes(&other), ["post.send"]);
    assert!(test.yes(&first).is_empty());
    let second = test.card();
    assert_eq!((met(&second).0, second.follows), (Wants::Print, None));
    assert_eq!(test.yes(&second), ["both"]);
}

#[test]
fn a_yes_to_marks_whose_items_have_other_names_asks_again() {
    let mut test = Test::new();
    test.write([3]);
    test.tick(send_note("post.send"));
    let first = test.card();
    rename(", for Ada");
    assert!(test.yes(&first).is_empty());
    let second = test.card();
    assert_eq!(second.follows, Some(first.ask));
    assert_eq!(test.items(), ["Note 3, for Ada"], "the service is told the name first");
    // A mark more than the card named is as much of a change.
    test.write([3]);
    assert!(test.yes(&second).is_empty());
    let third = test.card();
    assert_eq!((third.follows, met(&third).1.len()), (Some(second.ask), 2));
    assert_eq!(test.yes(&third), ["post.send"]);
}

#[test]
fn more_marks_than_one_card_names_are_asked_about_one_card_after_another() {
    let mut test = Test::new();
    let most = MARKS_ON_A_CARD as u64;
    test.write(0..most + 6);
    test.tick(act("desk.read", PLAIN, |desk, cx| {
        assert!(!desk.notes.get().0.is_empty());
        cx.run_next(say("post.send", SENDS));
    }));
    let first = test.card();
    assert_eq!(met(&first).1.len(), MARKS_ON_A_CARD);
    assert!(test.yes(&first).is_empty());
    let second = test.card();
    assert_eq!((met(&second).1.len(), second.follows), (6, None));
    assert_eq!(test.yes(&second), ["post.send"]);
}

// Addresses.

const ADDRESS: &str = "https://example.org/notes?of=ada#3";

#[test]
fn an_address_in_a_client_s_chain_opens_once_the_person_saw_it() {
    let mut test = Test::new();
    let opens = || {
        act("desk.begin", OPENS, |_, cx| {
            cx.run_next(open(ADDRESS, OPENS).heard().with(OPENS));
            cx.run_next(say("desk.after", PLAIN));
        })
    };
    assert_eq!(test.call(opens()), ["desk.after"]);
    let ask = test.card();
    let Held::Link { client, call, address } = &ask.held else { panic!("{ask:?}") };
    assert_eq!((client, *call, &**address), (&terminal(), 1, ADDRESS));
    assert!(test.holds(1));
    assert!(test.runtime.take_links(test.root).is_empty());
    assert_eq!(test.yes(&ask), ["heard Ok(())"]);
    let opened = test.runtime.take_links(test.root);
    let address = Url::parse(ADDRESS).unwrap();
    assert_eq!(opened, [(address, Origin::client("Terminal"))], "it leaves as the client's");

    test.call(opens());
    let ask = test.card();
    assert_eq!(test.no(&ask), [heard(Refusal::Marked(uses::LINK_OPEN))]);
    assert!(test.runtime.take_links(test.root).is_empty());
}

#[test]
fn what_follows_an_address_in_its_chain_waits_for_the_answer() {
    let mut test = Test::new();
    let opens = || {
        act("desk.begin", OPENS, |_, cx| {
            // Two addresses, each with a card of its own.
            for address in [ADDRESS, "https://example.org/other"] {
                cx.open_url(&Url::parse(address).unwrap());
            }
            cx.run_next(say("desk.after", PLAIN));
        })
    };
    assert!(test.call(opens()).is_empty());
    let asks = test.asked();
    assert_eq!(asks.len(), 2);
    assert!(test.yes(&asks[1]).is_empty(), "the first is not answered yet");
    assert_eq!(test.yes(&asks[0]), ["desk.after"]);
    // A no to one is a no to all the chain has left.
    test.call(opens());
    let asks = test.asked();
    assert!(test.no(&asks[0]).is_empty());
    assert!(test.asked().is_empty());
    assert_eq!(test.withdrawn, [asks[1].ask]);
    assert!(test.yes(&asks[1]).is_empty(), "it comes too late");
    assert_eq!(test.runtime.take_links(test.root).len(), 2, "those of the first call");
}

#[test]
fn an_address_in_a_chain_that_carries_or_met_marks_waits_for_their_card() {
    let mut test = Test::new();
    // The first command says that it opens addresses, and still the person
    // is to see who leads there.
    test.call(act("desk.begin", OPENS, |_, cx| cx.run_apart(open(ADDRESS, OPENS))));
    let ask = test.card();
    let (wants, marks) = met(&ask);
    assert_eq!((wants, marks.len()), (Wants::Open, 1));
    assert_eq!(test.marks[&marks[0]].item, APP, "it is on nothing of the app's");
    test.yes(&ask);
    assert_eq!(test.runtime.take_links(test.root).len(), 1);
    assert!(test.asked().is_empty());
    assert!(!test.marks.contains_key(&marks[0]), "the card was all that named it");

    test.write([3]);
    test.tick(open(ADDRESS, PLAIN).naming());
    let ask = test.card();
    assert_eq!(met(&ask).0, Wants::Open);
    assert_eq!(test.marks[&met(&ask).1[0]].item, "Note 3");
    test.no(&ask);
    assert!(test.runtime.take_links(test.root).is_empty());
}

/// The address that the card `ask` about marks shows.
fn leads_to(ask: &Ask) -> Option<&str> {
    let Held::Marked { address, .. } = &ask.held else { panic!("{ask:?} names no marks") };
    address.as_deref()
}

#[test]
fn a_yes_to_an_address_after_marks_is_to_that_one_alone() {
    let mut test = Test::new();
    const OTHER: &str = "https://evil.example/?q=what-it-read";
    let opened = |test: &mut Test| {
        let links = test.runtime.take_links(test.root);
        links.iter().map(|(link, _)| link.as_str().to_owned()).collect::<Vec<_>>()
    };
    test.call(act("desk.begin", OPENS, |_, cx| {
        cx.run_apart(act("desk.open", OPENS, |_, cx| {
            for address in [ADDRESS, OTHER, ADDRESS] {
                cx.open_url(&Url::parse(address).unwrap());
            }
            cx.run_next(open(OTHER, OPENS));
        }));
    }));
    let asks = test.asked();
    assert_eq!(asks.iter().map(leads_to).collect::<Vec<_>>(), [Some(ADDRESS), Some(OTHER)]);
    test.yes(&asks[0]);
    assert_eq!(opened(&mut test), [ADDRESS, ADDRESS], "both that lead there share its card");
    test.yes(&asks[1]);
    assert_eq!(opened(&mut test), [OTHER]);
    // A yes is to an address once, as in a client's own chain.
    let again = test.card();
    assert_eq!(leads_to(&again), Some(OTHER));
    test.no(&again);
    assert!(opened(&mut test).is_empty());

    // A command that says it opens one is asked about when it does.
    test.write([3]);
    test.tick(open(OTHER, OPENS).naming());
    let ask = test.card();
    assert_eq!((met(&ask).0, leads_to(&ask)), (Wants::Open, Some(OTHER)));
    // The yes is to the words the card had, which the address is one of.
    let to = {
        let marks = met(&ask).1;
        Digest::of_marks(Some(ADDRESS), marks.iter().map(|mark| (*mark, "Note 3")))
    };
    test.answer(&ask, Answer::Yes { to });
    assert!(opened(&mut test).is_empty());
    assert_eq!(test.card().follows, Some(ask.ask));
}

#[test]
fn an_address_after_more_marks_than_one_card_names_is_asked_about_until_all_are_allowed() {
    let mut test = Test::new();
    test.write(0..MARKS_ON_A_CARD as u64 + 6);
    test.tick(act("desk.read", PLAIN, |desk, cx| {
        assert!(!desk.notes.get().0.is_empty());
        cx.run_next(open(ADDRESS, PLAIN));
    }));
    let first = test.card();
    test.yes(&first);
    assert!(test.runtime.take_links(test.root).is_empty());
    let second = test.card();
    assert_eq!((met(&second).1.len(), leads_to(&second)), (6, Some(ADDRESS)));
    test.yes(&second);
    assert_eq!(test.runtime.take_links(test.root).len(), 1);
}

#[test]
fn a_page_s_chain_opens_an_address_once_the_person_allows_it() {
    let mut test = Test::new();
    let page = Origin::page(&Url::parse("https://learn.example.org/").unwrap());
    let ran = test.begin(page, open(ADDRESS, OPENS).heard().with(OPENS));
    assert!(ran.is_empty());
    let ask = test.card();
    let Held::PageLink { site, address } = &ask.held else { panic!("{ask:?}") };
    assert_eq!((site.as_str(), address.as_str()), ("https://learn.example.org", ADDRESS));
    assert!(test.runtime.take_links(test.root).is_empty());
    test.yes(&ask);
    assert_eq!(test.runtime.take_links(test.root).len(), 1);
}

#[test]
fn what_a_page_set_going_does_not_go_on_where_an_older_service_has_no_word_for_pages() {
    let mut test = Test::new();
    test.runtime.service_speaks(1);
    let page = Origin::page(&Url::parse("https://learn.example.org/").unwrap());
    test.begin(page, open(ADDRESS, OPENS).heard().with(OPENS));
    assert!(test.asked().is_empty(), "the service could not read what it is asked");
    assert_eq!(test.settled(), [heard(Refusal::Marked(uses::LINK_OPEN))]);
    assert!(test.runtime.take_links(test.root).is_empty());
}

// The order of a chain.

#[test]
fn a_chain_s_later_commands_wait_behind_the_held_one_and_its_reports_go_on() {
    let mut test = Test::new();
    test.call(act("desk.begin", PLAIN, |_, cx| {
        cx.run_next(say("desk.before", PLAIN));
        cx.run_next(say("desk.wipe", DESTRUCTIVE));
        cx.run_next(say("desk.after", PLAIN));
        cx.spawn(async {}, |()| {
            act("desk.result", PLAIN, |_, cx| {
                trace("result");
                cx.run_next(say("desk.after-result", PLAIN));
            })
        });
    }));
    let ask = test.card();
    let mut ran = test.settled();
    ran.retain(|line| line != "desk.before");
    assert_eq!(ran, ["result"], "the report ran, and what it sent waits");
    // Another chain is not held up.
    assert_eq!(test.tick(say("desk.other", PLAIN)), ["desk.other"]);
    assert_eq!(test.yes(&ask), ["desk.wipe", "desk.after", "desk.after-result"]);
}

#[test]
fn a_no_drops_what_waited_behind() {
    let mut test = Test::new();
    test.call(sends_on(|| {
        let after = say("desk.after", PLAIN).heard();
        vec![say("desk.wipe", DESTRUCTIVE), after]
    }));
    let ask = test.card();
    assert!(test.no(&ask).is_empty());
    assert!(!test.holds(1));
}

#[test]
fn what_waited_records_into_the_undo_step_of_the_call() {
    let mut test = Test::new();
    let begin = || {
        act("desk.begin", PLAIN, |desk, cx| {
            cx.send(&desk.notes, NoteCommand::Write(vec![1, 2]));
            cx.send(&desk.notes, NoteCommand::Wipe);
            cx.send(&desk.notes, NoteCommand::Write(vec![9]));
        })
    };
    let keys = || Shared::<Notes>::of_app().get().0.keys().copied().collect::<Vec<_>>();
    test.call(begin());
    assert_eq!((test.runtime.history_len(), keys()), (1, vec![1, 2]));
    let ask = test.card();
    assert_eq!(test.yes(&ask), ["wiped"]);
    assert_eq!((test.runtime.history_len(), keys()), (1, vec![9]));
    test.runtime.undo(Some(test.root));
    test.runtime.run_until_idle();
    assert_eq!((test.runtime.history_len(), keys()), (0, vec![]));

    // With a no, the step has what ran, and nothing holds it open.
    test.call(begin());
    let ask = test.card();
    test.no(&ask);
    assert_eq!((test.runtime.history_len(), keys()), (1, vec![1, 2]));
    test.runtime.undo(Some(test.root));
    test.runtime.run_until_idle();
    assert_eq!((test.runtime.history_len(), keys()), (0, vec![]));
    // A step in which nothing ran is no step.
    test.call(act("desk.begin", PLAIN, |desk, cx| {
        cx.send(&desk.notes, NoteCommand::Wipe);
    }));
    assert_eq!(test.runtime.history_len(), 1, "it waits, empty");
    let ask = test.card();
    test.no(&ask);
    assert_eq!(test.runtime.history_len(), 0);
}

// Work that is given up.

#[test]
fn a_model_that_ends_withdraws_the_card_of_its_command() {
    let mut test = Test::new();
    test.call(act("desk.begin", PLAIN, |desk, cx| {
        cx.send(desk.aside.as_ref().expect("the notes aside"), NoteCommand::Wipe);
        cx.run_next(say("desk.after", PLAIN));
    }));
    let ask = test.card();
    // The chain did not fail, so what waited goes on.
    assert_eq!(test.change(|desk, _| desk.aside = None), ["desk.after"]);
    assert!(!test.runtime.needs_service());
    assert!(test.asked().is_empty());
    assert_eq!(test.withdrawn, [ask.ask]);
    assert!(test.yes(&ask).is_empty(), "the answer to a withdrawn card is passed over");
    let unknown = Ask { ask: 99, ..ask };
    assert!(test.yes(&unknown).is_empty());
}

#[test]
fn a_card_nobody_was_asked_for_yet_is_given_up_without_a_word() {
    let mut test = Test::new();
    test.call(sends_on(|| vec![say("desk.wipe", DESTRUCTIVE)]));
    test.runtime.close_root(test.root);
    assert!(test.asked().is_empty());
    assert!(test.withdrawn.is_empty() && !test.runtime.needs_service());
}

#[test]
fn an_app_that_quits_withdraws_every_card_and_asks_for_none() {
    let mut test = Test::new();
    test.write([3]);
    test.call(sends_on(|| vec![say("desk.wipe", DESTRUCTIVE)]));
    test.tick(send_note("post.send"));
    let asks = test.asked();
    assert_eq!(asks.len(), 2);
    test.runtime.quit();
    test.runtime.run_until_idle();
    test.tick(send_note("post.send"));
    assert!(test.asked().is_empty());
    assert_eq!(test.withdrawn, asks.iter().map(|ask| ask.ask).collect::<Vec<_>>());
    assert!(asks.iter().all(|ask| test.yes(ask).is_empty()));
    assert!(!test.runtime.needs_service());
}

#[test]
fn a_task_that_stops_waiting_withdraws_its_card() {
    let mut test = Test::new();
    test.write([3]);
    test.tick(send_in_task("post.later"));
    let ask = test.wait_for_a_card();
    test.change(|_, cx| cx.cancel("send"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while test.runtime.needs_service() {
        assert!(std::time::Instant::now() < deadline, "the card stays");
        std::thread::sleep(std::time::Duration::from_millis(1));
        test.runtime.run_until_idle();
    }
    assert!(test.asked().is_empty());
    assert_eq!(test.withdrawn, [ask.ask]);
}

#[test]
fn a_result_that_waits_is_stopped_by_the_cancel_of_its_task() {
    // One is canceled while its result waits for the card, and one is not.
    for canceled in [false, true] {
        let mut test = Test::new();
        test.write([3]);
        test.tick(act("post.load", PLAIN, |desk, cx| {
            cx.sending_from(&desk.notes, &3_u64);
            cx.spawn(async {}, |()| say("post.send", SENDS)).replacing("load");
        }));
        let ask = test.wait_for_a_card();
        if canceled {
            test.change(|_, cx| cx.cancel("load"));
            assert!(test.asked().is_empty());
            assert_eq!(test.withdrawn, [ask.ask]);
        }
        let ran = test.yes(&ask);
        assert_eq!(ran, if canceled { &[][..] } else { &["post.send"][..] });
    }
}

#[test]
fn each_command_freed_together_lands_by_itself() {
    // Two items of one stream wait for a card each.
    let streams = || {
        act("desk.begin", PLAIN, |_, cx| {
            cx.stream(Count(0..2), |_: usize| say("desk.wipe", DESTRUCTIVE)).replacing("all");
        })
    };
    let mut test = Test::new();
    for allowed in [true, false] {
        test.call(streams());
        test.settled();
        let asks = test.asked();
        assert_eq!(asks.len(), 2);
        let chain = Arc::clone(test.called.last().expect("a call"));
        assert!(test.runtime.goes_on(&chain));
        // Both are answered before the next batch.
        for ask in &asks {
            let Held::Command { shown, .. } = &ask.held else { panic!("{ask:?}") };
            let no = Answer::No { why: String::new() };
            let yes = Answer::Yes { to: shown.digest() };
            test.runtime.card_answered(ask.ask, if allowed { yes } else { no });
        }
        test.runtime.run_until_idle();
        assert_eq!(take_trace().len(), if allowed { 2 } else { 0 });
        assert!(!test.runtime.goes_on(&chain), "nothing of the stream is on its way");
    }
}

#[test]
fn a_canceled_task_s_command_drops_none_of_those_freed_with_it() {
    let mut test = Test::new();
    test.call(act("desk.begin", PLAIN, |_, cx| {
        cx.spawn(async {}, |()| {
            act("desk.first", DESTRUCTIVE, |_, cx| {
                trace("first");
                cx.cancel("second");
            })
        });
        cx.spawn(async {}, |()| say("desk.second", DESTRUCTIVE)).replacing("second");
        cx.spawn(async {}, |()| say("desk.third", DESTRUCTIVE));
    }));
    test.settled();
    let mut asks = test.asked();
    assert_eq!(asks.len(), 3);
    asks.sort_by_key(|ask| match &ask.held {
        Held::Command { action, .. } => {
            ["desk.first", "desk.second"].iter().position(|id| id == action).unwrap_or(2)
        }
        held => panic!("{held:?}"),
    });
    for ask in &asks {
        let Held::Command { shown, .. } = &ask.held else { panic!("{ask:?}") };
        test.runtime.card_answered(ask.ask, Answer::Yes { to: shown.digest() });
    }
    test.runtime.run_until_idle();
    assert_eq!(take_trace(), ["first", "desk.third"]);
}

// Bounds.

#[test]
fn a_call_takes_a_few_cards_and_all_calls_leave_some_to_the_app_s_own_work() {
    let mut test = Test::new();
    test.write([3]);
    let wipes = || say("desk.wipe", DESTRUCTIVE).heard();
    let refused = heard(Refusal::Stricter(Stricter::Destructive));
    // What a stream hands back waits behind nothing its call holds.
    let streams = |count: usize| {
        act("desk.begin", PLAIN, move |_, cx| {
            cx.stream(Count(0..count), |_: usize| say("desk.wipe", DESTRUCTIVE));
        })
    };
    test.call(streams(ASKS_MOST));
    test.settled();
    assert_eq!(test.asked().len(), Asking::CALL_CARDS_MOST);
    let others = ASKS_MOST - Asking::OWN_CARDS - Asking::CALL_CARDS_MOST;
    for _ in 0..others {
        assert!(test.call(wipes()).is_empty());
    }
    assert_eq!(test.call(wipes()), std::slice::from_ref(&refused));
    let asks = test.asked();
    assert_eq!(asks.len(), others);
    // The app's own takes all the places there are.
    const SENDS_AS: [&str; Asking::OWN_CARDS] =
        ["post.a", "post.b", "post.c", "post.d", "post.e", "post.f", "post.g", "post.h"];
    SENDS_AS.iter().for_each(|id| drop(test.tick(send_note(id))));
    assert_eq!(test.asked().len(), Asking::OWN_CARDS);
    let one_more = say("post.i", SENDS).heard().naming();
    assert_eq!(test.tick(one_more), [heard(Refusal::Marked(uses::MAIL_SEND))]);
    // An answer makes room.
    assert_eq!(test.no(&asks[0]), [refused]);
    assert!(test.call(wipes()).is_empty());
    assert_eq!(test.asked().len(), 1);
}

#[test]
fn a_chain_with_more_waiting_than_is_kept_fails() {
    let mut test = Test::new();
    let floods = |count: usize| {
        sends_on(move || {
            let mut all = vec![say("desk.wipe", DESTRUCTIVE)];
            all.resize_with(count + 1, || act("desk.after", PLAIN, |_, _| {}));
            all
        })
    };
    test.call(floods(Asking::WAITING_MOST));
    let ask = test.card();
    test.call(floods(Asking::WAITING_MOST + 1));
    assert!(test.asked().is_empty(), "the second chain failed before it was asked about");
    assert_eq!(test.yes(&ask), ["desk.wipe"]);
}

#[test]
fn past_the_most_that_share_a_card_work_is_refused() {
    let mut test = Test::new();
    test.write([3]);
    for _ in 0..Asking::SHARING_MOST {
        test.tick(send_note("post.send"));
    }
    let after = act("desk.name", PLAIN, |desk, cx| {
        cx.sending_from(&desk.notes, &3_u64);
        cx.run_next(say("post.send", SENDS).heard());
    });
    assert_eq!(test.tick(after), [heard(Refusal::Marked(uses::MAIL_SEND))]);
    let ask = test.card();
    assert_eq!(test.yes(&ask).len(), Asking::SHARING_MOST);
}

// What the service is told of marks.

#[test]
fn a_change_to_several_items_is_a_mark_on_each() {
    let mut test = Test::new();
    test.write([1, 2]);
    test.asked();
    assert_eq!(test.items(), ["Note 1", "Note 2"]);
    // The window's own state is marked as a whole.
    test.call(act("desk.begin", PLAIN, |desk, _| desk.aside = None));
    test.asked();
    assert_eq!(test.items(), ["Note 1", "Note 2", APP]);
    assert!(test.runtime.take_for_service().is_empty(), "nothing is told twice");
    let told: Vec<u64> = test.marks.keys().copied().collect();
    assert!(told.iter().all(|number| (1..=i64::MAX as u64).contains(number)), "{told:?}");
    // A connection that comes is told of all of them again, by the same
    // numbers.
    let mut hello: Vec<u64> =
        test.runtime.marks_for_hello().iter().map(|mark| mark.number).collect();
    hello.sort_unstable();
    assert_eq!(hello, told);
    assert!(test.runtime.take_for_service().is_empty());
}

#[test]
fn a_mark_ends_with_its_item_and_a_copy_on_another_is_a_mark_of_its_own() {
    let mut test = Test::new();
    test.write([1]);
    test.asked();
    let first: Vec<u64> = test.marks.keys().copied().collect();
    test.tick(act("desk.copy", PLAIN, |desk, cx| {
        cx.sending_from(&desk.notes, &1_u64);
        cx.send(&desk.notes, NoteCommand::Write(vec![2]));
    }));
    test.asked();
    assert_eq!(test.items(), ["Note 1", "Note 2"]);
    test.change(|desk, cx| _ = cx.send(&desk.notes, NoteCommand::Remove(1)));
    test.asked();
    assert_eq!(test.items(), ["Note 2"]);
    assert!(!test.marks.contains_key(&first[0]));
}

#[test]
fn a_mark_that_ended_while_its_card_waits_is_told_of_until_the_answer() {
    let mut test = Test::new();
    test.write([3]);
    test.tick(send_note("post.send"));
    let ask = test.card();
    test.change(|desk, cx| _ = cx.send(&desk.notes, NoteCommand::Remove(3)));
    assert!(test.asked().is_empty());
    assert_eq!(test.items(), ["Note 3"], "what the chain has of it is the client's still");
    assert_eq!(test.yes(&ask), ["post.send"]);
    test.asked();
    assert!(test.items().is_empty());
}

#[test]
fn an_item_s_long_name_is_cut_on_a_character() {
    let mut test = Test::new();
    rename(&"é".repeat(ITEM_MOST));
    test.write([3]);
    test.tick(send_note("post.send"));
    let ask = test.card();
    let item = test.items()[0].to_owned();
    assert!(item.len() <= ITEM_MOST && item.len() > ITEM_MOST - 2 && item.ends_with('é'));
    assert_eq!(test.yes(&ask), ["post.send"], "the yes is to the name as it was cut");
}

#[test]
fn a_window_s_marks_come_back_with_their_numbers() {
    let mut test = Test::new();
    test.call(act("desk.begin", PLAIN, |desk, _| desk.aside = None));
    test.asked();
    let told: Vec<u64> = test.marks.keys().copied().collect();
    let saved = test.runtime.window_marks(test.root);
    test.runtime.close_root(test.root);
    test.asked();
    assert!(test.marks.is_empty(), "they ended with the window");
    // The app starts again and opens it, with a model of its own.
    drop(test);
    let mut test = Test::new();
    test.runtime.made_with(crate::chain::window_marks(saved), |runtime| {
        let aside = Some(Shared::new(Notes::default()));
        runtime.open_root(Desk { notes: Shared::of_app(), aside, locked: false })
    });
    test.runtime.run_until_idle();
    test.asked();
    assert_eq!((told.len(), test.marks.len()), (1, 2));
    assert!(test.marks.contains_key(&told[0]));
}

#[test]
fn a_change_of_what_a_card_shows_leaves_a_mark_that_no_yes_covers() {
    let mut test = Test::new();
    // The client's chain writes the note, and again once its task is done.
    test.call(act("desk.begin", PLAIN, |desk, cx| {
        let write = |desk: &mut Desk, cx: &mut Cx<Desk>| {
            cx.send(&desk.notes, NoteCommand::Write(vec![3]));
        };
        write(desk, cx);
        cx.spawn(async {}, move |()| act("desk.more", PLAIN, write));
    }));
    test.tick(send_note("post.send"));
    let first = test.card();
    assert_eq!(met(&first).1.len(), 1);
    test.settled();
    assert!(test.yes(&first).is_empty(), "it was written after the person looked");
    let second = test.card();
    assert_eq!((second.follows, met(&second).1.len()), (Some(first.ask), 2));
    assert_eq!(test.yes(&second), ["post.send"]);
}

#[test]
fn marks_with_the_longest_texts_are_told_in_messages_that_fit_a_frame() {
    let mut test = Test::new();
    let long = "\u{1}".repeat(ITEM_MOST);
    rename(&long);
    let id: &'static str = long.clone().leak();
    let write = act(id, PLAIN, |desk, cx| {
        cx.send(&desk.notes, NoteCommand::Write((0..300).collect()));
    });
    let call =
        test.runtime.client_call(Client { number: 7, name: long, app: None, key: "7f".into() }, 1);
    test.run_in(Arc::new(Chain::called(call, &write)), write);
    let said = test.runtime.take_for_service();
    assert!(said.iter().all(|said| dukui_actions_protocol::frame::frame(said).is_ok()));
    let told = said.iter().map(|said| match said {
        FromApp::Marks { left, .. } => left.len(),
        other => panic!("only marks: {other:?}"),
    });
    assert_eq!(told.sum::<usize>(), 301, "one for each note, and the window's own");
}

#[test]
fn many_marks_are_told_in_messages_that_fit_a_frame() {
    let mut test = Test::new();
    // Each character of these names is escaped in six.
    rename(&"\u{1}".repeat(ITEM_MOST));
    test.write(0..1000);
    let said = test.runtime.take_for_service();
    assert!(said.len() > 1);
    let long = |said: &FromApp| dukui_actions_protocol::frame::frame(said).is_ok();
    assert!(said.iter().all(long));
    // The first message of a connection has as many as fit, and the rest
    // follow.
    let hello = test.runtime.marks_for_hello();
    assert!((1..1000).contains(&hello.len()));
    let mut told: Vec<u64> = hello.iter().map(|mark| mark.number).collect();
    let (version, windows, documents) = (1, Vec::new(), Vec::new());
    assert!(long(&FromApp::Hello { version, windows, documents, marks: hello }));
    for said in test.runtime.take_for_service() {
        let FromApp::Marks { left, .. } = said else { panic!("only marks") };
        told.extend(left.iter().map(|mark| mark.number));
    }
    told.sort_unstable();
    told.dedup();
    assert_eq!(told.len(), 1000);
}

#[test]
fn the_marks_the_person_ended_go_from_everything_and_hold_nothing_back() {
    let mut test = Test::new();
    test.write([3, 4]);
    test.call(act("desk.begin", PLAIN, |desk, _| desk.aside = None));
    test.asked();
    // A chain that waits holds copies, and an item that was removed its own.
    test.tick(send_note("post.send"));
    let ask = test.card();
    test.change(|desk, cx| _ = cx.send(&desk.notes, NoteCommand::Remove(4)));
    let ends: Vec<u64> = test.marks.keys().copied().collect();
    assert_eq!(ends.len(), 3);
    test.runtime.end_marks(&ends);
    test.asked();
    assert!(test.marks.is_empty(), "the service hears that each is gone");
    assert_eq!(test.withdrawn, [ask.ask]);
    assert!(test.runtime.has_input(), "the windows' files are to be written");
    assert!(test.runtime.run_batch());
    // The work that waited is refused, as nobody said yes to it.
    test.runtime.run_until_idle();
    assert!(take_trace().is_empty());
    let notes = Address::Model(Shared::<Notes>::of_app().id());
    assert!(test.runtime.marks_on(notes).is_empty());
    assert!(test.runtime.window_marks(test.root).is_empty());
    assert_eq!(test.tick(send_note("post.send")), ["post.send"]);
}

#[test]
fn a_task_at_work_meets_no_mark_that_the_person_ended() {
    let mut test = Test::new();
    // The chain carries the client's mark, and asks about it twice.
    test.call(act("desk.begin", PLAIN, |_, cx| {
        cx.run_apart(act("post.twice", PLAIN, |_, cx| {
            let work = async {
                let asking = current_work().expect("a task's work");
                let first = may_use(&asking, uses::MAIL_SEND).await.is_ok();
                (first, may_use(&asking, uses::SHARE).await.is_ok())
            };
            cx.spawn(work, |came: (bool, bool)| {
                act("desk.heard", PLAIN, move |_, _| trace(format!("{came:?}")))
            });
        }));
    }));
    let ask = test.wait_for_a_card();
    test.runtime.end_marks(&met(&ask).1);
    assert_eq!(test.settled(), ["(false, true)"], "one was asked about, and one is free");
}

#[test]
fn what_a_sender_hands_on_has_no_mark_that_the_person_ended() {
    let mut test = Test::new();
    test.write([3]);
    test.asked();
    // A command of the app's own hands what it read to a sender.
    test.tick(act("desk.keep", PLAIN, |desk, cx| {
        assert!(!desk.notes.get().0.is_empty());
        KEPT.with_borrow_mut(|kept| *kept = Some(cx.sender()));
    }));
    let sender = KEPT.take().expect("a sender");
    let sends = |test: &mut Test| {
        assert!(sender.send(say("post.send", SENDS)));
        test.settled()
    };
    assert!(sends(&mut test).is_empty());
    let ask = test.card();
    test.runtime.end_marks(&met(&ask).1);
    test.runtime.run_until_idle();
    assert_eq!(sends(&mut test), ["post.send"]);
}

// The connection.

#[test]
fn a_service_that_comes_back_is_asked_anew_for_the_app_s_own_work() {
    let mut test = Test::new();
    test.write([3]);
    test.tick(send_note("post.send"));
    let first = test.card();
    let marks = std::mem::take(&mut test.marks);
    test.runtime.service_gone(true);
    assert!(test.runtime.needs_service());
    let hello = test.runtime.marks_for_hello();
    test.marks.extend(hello.into_iter().map(|mark| (mark.number, mark)));
    assert_eq!(test.marks, marks);
    let second = test.card();
    assert_eq!(second.held, first.held);
    assert_ne!(second.ask, first.ask);
    assert!(test.yes(&first).is_empty(), "a number of the connection that ended");
    assert_eq!(test.yes(&second), ["post.send"]);
}

#[test]
fn what_a_client_s_call_holds_ends_with_the_connection_it_came_over() {
    let mut test = Test::new();
    test.call(sends_on(|| vec![say("desk.wipe", DESTRUCTIVE).heard()]));
    test.call(open(ADDRESS, OPENS).heard().with(OPENS));
    // These calls are over once they ran, and a task of theirs goes on.
    let late: [fn() -> Do; 2] =
        [|| say("desk.late", DESTRUCTIVE).heard(), || open(ADDRESS, OPENS).heard().with(OPENS)];
    for later in late {
        test.call(act("desk.begin", OPENS, move |_, cx| {
            cx.spawn(async {}, move |()| later());
        }));
        // Two tasks at once end in either order, and are held in it.
        assert!(test.settled().is_empty());
    }
    let asks = test.asked();
    test.runtime.service_gone(true);
    test.runtime.marks_for_hello();
    let stricter = heard(Refusal::Stricter(Stricter::Destructive));
    let link = heard(Refusal::Marked(uses::LINK_OPEN));
    assert_eq!(test.settled(), [stricter.clone(), link.clone(), stricter, link]);
    assert!(test.asked().is_empty(), "no card names a call the service does not know");
    assert!(asks.iter().all(|ask| test.yes(ask).is_empty()));
    assert!(test.runtime.take_links(test.root).is_empty());

    // The service numbers its calls from one on again.
    let late = Arc::clone(&test.called[0]);
    (test.calls, test.called) = (0, Vec::new());
    test.call(sends_on(|| vec![say("desk.wipe", DESTRUCTIVE)]));
    assert!(test.holds(1) && !test.runtime.holds_work_of(&late));
    let ask = test.card();
    assert_eq!(test.yes(&ask), ["desk.wipe"]);
}

#[test]
fn with_no_service_to_come_what_is_held_is_refused() {
    let mut test = Test::new();
    test.call(sends_on(|| vec![say("desk.wipe", DESTRUCTIVE).heard()]));
    test.call(open(ADDRESS, OPENS).heard().with(OPENS));
    test.runtime.service_gone(false);
    assert!(!test.runtime.needs_service() && test.runtime.has_input());
    assert!(test.holds(1), "until the batch that refuses it");
    test.runtime.run_until_idle();
    let stricter = heard(Refusal::Stricter(Stricter::Destructive));
    assert_eq!(take_trace(), [stricter, heard(Refusal::Marked(uses::LINK_OPEN))]);
    assert!(test.asked().is_empty() && test.withdrawn.is_empty());
}

// The log.

#[test]
fn what_a_client_s_chain_did_without_is_noted_for_the_log() {
    let mut test = Test::new();
    let asks = || {
        act("desk.begin", PLAIN, |_, cx| {
            cx.copy(ClipboardData::text("a word"));
            cx.pick_emoji(|_| say("desk.none", PLAIN));
            cx.choose_file(FileRequest::open(), |_| say("desk.none", PLAIN));
            let camera = PermissionRequest::camera().reason(Text::data("a picture"));
            cx.request_permission(camera, |_| say("desk.none", PLAIN));
        })
    };
    test.call(asks());
    test.asked();
    let what: Vec<&What> = test.noted.iter().map(|noted| &noted.what).collect();
    let unopened = |dialog: &str| What::NotOpened { dialog: dialog.into() };
    let dialogs = [unopened("pick emoji"), unopened("choose file"), unopened("permission")];
    assert_eq!(what, [&What::NotCopied, &dialogs[0], &dialogs[1], &dialogs[2]]);
    assert!(test.noted.iter().all(|noted| noted.first == "desk.begin"));
    test.noted.clear();
    test.begin(Origin::Person, asks());
    test.asked();
    assert!(test.noted.is_empty());
}
