// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a chain may reach as the app runs (sections 8.4, 9.1 and 43.2 of
//! the design): a client's on the answer its first command was given, and
//! the app's own past the marks of items that are gone.

use std::any::TypeId;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::future::Future;
use std::ops::Range;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use super::marks::MOST_MARKED_KEYS;
use super::{Instance, Runtime};
use crate::chain::{Chain, Mark, Refusal, Stricter, WorkOf};
use crate::command::uses;
use crate::ids::{Address, InstanceId};
use crate::key::KeyName;
use crate::outbound::may_use;
use crate::task::{Event, Inbox, current_work};
use crate::{
    App, Attributes, Commands, DateTime, Declare, Model, ModelCommands, ModelCx, Origin, Shared,
    Text, Url, log,
};

thread_local! {
    /// The commands that ran and what each asking came to.
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn trace(line: impl Into<String>) {
    TRACE.with_borrow_mut(|trace| trace.push(line.into()));
}

fn take_trace() -> Vec<String> {
    TRACE.with_borrow_mut(std::mem::take)
}

/// A command that says of itself what a test needs, and does it.
#[derive(Clone, Debug, PartialEq)]
struct Do {
    id: &'static str,
    attributes: Attributes,
    acts: Vec<Act>,
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// Changes the item of the key, or removes it for good.
    Put(u64),
    Remove(u64),
    /// Removes the folder of the number, a key of another type.
    RemoveFolder(u32),
    /// Says that any item may have changed.
    TouchAll,
    /// Records the command as this one's inverse.
    Undo(Do),
    /// Names the item as the one a later send sends.
    Name(u64),
    Send(Do),
    /// Sends it, and traces how it ended.
    Ask(Do),
    Apart(Do),
    Open,
    /// Uses the identifier in a task, once the gate is open.
    Use(&'static str),
    Said(String),
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        self.id
    }

    fn attributes(&self) -> Attributes {
        self.attributes
    }
}

impl ModelCommands for Do {
    type Model = Outbox;
}

#[derive(Default)]
struct Outbox {
    items: BTreeSet<u64>,
    gate: Arc<tokio::sync::Notify>,
}

const PLAIN: Attributes = Attributes::new();
const SENDING: &str = uses::NETWORK_OUTBOUND;
const SENDS: Attributes = PLAIN.uses(&[SENDING]);

fn act(id: &'static str, attributes: Attributes, acts: impl Into<Vec<Act>>) -> Do {
    Do { id, attributes, acts: acts.into() }
}

/// A command that sends out of the app.
fn send() -> Do {
    act("draft.send", SENDS, [])
}

impl Model for Outbox {
    type Command = Do;

    fn declare(d: &mut Declare<Outbox>) {
        d.reports_touched();
    }

    fn run(&mut self, command: Do, cx: &mut ModelCx<Outbox>) {
        if command.id != "say" {
            trace(command.id);
        }
        let outbox = Shared::<Outbox>::of_app();
        for act in command.acts {
            match act {
                Act::Put(key) => {
                    self.items.insert(key);
                    cx.touched(key);
                }
                Act::Remove(key) => {
                    self.items.remove(&key);
                    cx.removed(key);
                }
                Act::RemoveFolder(key) => cx.removed(key),
                Act::TouchAll => cx.touched_all(),
                Act::Undo(command) => cx.undo(command),
                Act::Name(key) => cx.sending_from(&outbox, &key),
                Act::Send(command) => cx.run_next(command),
                Act::Ask(command) => cx.send(&outbox, command).then(said),
                Act::Apart(command) => cx.run_apart(command),
                Act::Open => cx.open_url(&Url::parse("https://mail.example/a?b=c").unwrap()),
                Act::Use(identifier) => {
                    let gate = Arc::clone(&self.gate);
                    let work = async move {
                        gate.notified().await;
                        let asking = current_work().expect("a task's work");
                        may_use(&asking, identifier).await.map_err(Refusal::reason)
                    };
                    cx.spawn(work, said);
                }
                Act::Said(line) => trace(line),
            }
        }
    }
}

/// Traces the reason of a refusal.
fn said(result: Result<(), Text>) -> Do {
    let line = match result {
        Ok(()) => "allowed".to_owned(),
        Err(reason) => refused(&reason),
    };
    act("say", PLAIN.internal(), [Act::Said(line)])
}

fn refused(reason: &Text) -> String {
    format!("refused: {}", reason.in_english())
}

fn marked(identifier: &'static str) -> String {
    refused(&Refusal::Marked(identifier).reason())
}

fn mail() -> (Runtime, Shared<Outbox>) {
    let runtime = App::new("org.dukovo.test").model(Outbox::default()).start(
        Box::new(|| "2026-12-12T11:32:00Z".parse().unwrap()),
        crate::rng::Rng::seeded(1),
        crate::app::Folders::nowhere(),
    );
    take_trace();
    log::take();
    (runtime, Shared::of_app())
}

fn queue(runtime: &mut Runtime, command: Do, origin: Origin) {
    let to = Address::Model(Shared::<Outbox>::of_app().id());
    runtime.send(to, Box::new(command), origin);
    runtime.run_until_idle();
}

/// What `command` came to, with all it set going.
fn run(runtime: &mut Runtime, command: Do, origin: Origin) -> Vec<String> {
    queue(runtime, command, origin);
    runtime.settle();
    take_trace()
}

fn terminal() -> Origin {
    Origin::client("Terminal")
}

/// The texts of the outbox's marked keys, in the order they are kept.
fn marked_keys(runtime: &mut Runtime) -> Vec<Option<String>> {
    let to = Address::Model(Shared::<Outbox>::of_app().id());
    runtime.marks_on(to).into_iter().map(|(key, _)| key).collect()
}

fn keys(keys: &[u64]) -> Vec<Option<String>> {
    keys.iter().map(|key| Some(key.to_string())).collect()
}

/// A command that does `act` to each of `keys`.
fn each(id: &'static str, act: fn(u64) -> Act, keys: Range<u64>) -> Do {
    Do { id, attributes: PLAIN, acts: keys.map(act).collect() }
}

#[test]
fn a_client_s_command_reaches_no_command_the_person_is_asked_about_apart() {
    let (mut runtime, _) = mail();
    for (stricter, mark) in [
        (PLAIN.always_ask(), Stricter::AlwaysAsk),
        (PLAIN.destructive(), Stricter::Destructive),
        (PLAIN.confirm(), Stricter::Confirm),
    ] {
        let first = |attributes| {
            let then = act("draft.go", stricter, []);
            let after = act("draft.after", PLAIN, []);
            act("draft.first", attributes, [Act::Ask(then), Act::Send(after)])
        };
        // The chain ends there, and the sender hears why.
        let reason = refused(&Refusal::Stricter(mark).reason());
        assert_eq!(run(&mut runtime, first(PLAIN), terminal()), ["draft.first", &reason]);
        let all = ["draft.first", "draft.go", "draft.after", "allowed"];
        assert_eq!(run(&mut runtime, first(PLAIN), Origin::Person), all);
        if mark != Stricter::Confirm {
            assert_eq!(run(&mut runtime, first(stricter), terminal()), all);
        }
    }
    let lines = log::take();
    let line = "draft.go may not run in the chain that Client(\"Terminal\") began with \
                draft.first: the chain's first command was not asked about as `destructive`";
    assert!(lines.iter().any(|written| written == line), "{lines:?}");
}

#[test]
fn a_chain_a_client_set_going_apart_is_held_to_its_first_command_s_answer() {
    let (mut runtime, _) = mail();
    let flush = |attributes, then| act("draft.flush", attributes, [Act::Apart(then)]);
    let stricter =
        [SENDS.always_ask(), PLAIN.destructive(), PLAIN.confirm(), PLAIN.not_scriptable()];
    for stricter in stricter {
        let go = || act("draft.go", stricter, []);
        assert_eq!(
            run(&mut runtime, flush(SENDS, go()), terminal()),
            ["draft.flush"],
            "{stricter:?}"
        );
        // Nor does a chain that one sets going apart in its turn.
        let step = || act("draft.step", SENDS, [Act::Apart(go())]);
        let further = run(&mut runtime, flush(SENDS, step()), terminal());
        assert_eq!(further, ["draft.flush", "draft.step"], "{stricter:?}");
        for origin in [Origin::Person, Origin::App] {
            let all = ["draft.flush", "draft.step", "draft.go"];
            assert_eq!(run(&mut runtime, flush(SENDS, step()), origin), all, "{stricter:?}");
        }
    }
    let lines = log::take();
    let line = "draft.go may not run in the chain that App began with draft.go, set going by a \
                client's: the chain's first command was not asked about as `destructive`";
    assert!(lines.iter().any(|written| written == line), "{lines:?}");
    // The answer the person gave the client holds for the chain apart too.
    let asked = PLAIN.destructive();
    let went = run(&mut runtime, flush(asked, act("draft.go", asked, [])), terminal());
    assert_eq!(went, ["draft.flush", "draft.go"]);
    // What nobody was asked about may still change something of its own.
    let change = act("draft.change", PLAIN, []);
    let went = run(&mut runtime, flush(PLAIN.view(), change), terminal());
    assert_eq!(went, ["draft.flush", "draft.change"]);
}

#[test]
fn a_client_s_view_command_reaches_no_change() {
    let (mut runtime, _) = mail();
    let show = |then| act("draft.show", PLAIN.view(), [Act::Ask(then)]);
    let change = act("draft.change", PLAIN, []);
    let reason = refused(&Refusal::Change.reason());
    assert_eq!(run(&mut runtime, show(change.clone()), terminal()), ["draft.show", &reason]);
    assert_eq!(
        run(&mut runtime, show(change), Origin::Person),
        ["draft.show", "draft.change", "allowed"]
    );
    let shown = act("draft.shown", PLAIN.view(), []);
    assert_eq!(
        run(&mut runtime, show(shown), terminal()),
        ["draft.show", "draft.shown", "allowed"]
    );
}

#[test]
fn a_task_uses_only_what_its_chain_s_first_command_declared() {
    const CONSOLED: Attributes = PLAIN.uses(&[uses::SYSTEM_ELEVATE]);
    let (mut runtime, outbox) = mail();
    let mut ask = |first, origin| {
        let used = first == CONSOLED || first == PLAIN;
        let identifier = if used { uses::SYSTEM_ELEVATE } else { uses::NETWORK_OUTBOUND };
        outbox.get().gate.notify_one();
        run(&mut runtime, act("draft.ask", first, [Act::Use(identifier)]), origin).remove(1)
    };
    let undeclared = Refusal::Undeclared(uses::SYSTEM_ELEVATE);
    assert_eq!(ask(PLAIN, terminal()), refused(&undeclared.reason()));
    assert_eq!(ask(CONSOLED, terminal()), "allowed");
    let local = Refusal::Local(uses::NETWORK_OUTBOUND);
    assert_eq!(ask(SENDS.local(), terminal()), refused(&local.reason()));
    assert_eq!(ask(SENDS.local(), Origin::Person), "allowed");
}

#[test]
fn a_refused_use_is_told_with_its_command_and_its_identifier() {
    let client = Arc::new(Chain::new(terminal(), "draft.first", &PLAIN));
    let work = WorkOf::command("draft.ask", &PLAIN.uses(&[uses::SYSTEM_ELEVATE]));
    let asking = (Arc::clone(&client), work, Arc::new(Inbox::default()));
    let asked = std::pin::pin!(may_use(&asking, uses::SYSTEM_ELEVATE));
    let undeclared = Refusal::Undeclared(uses::SYSTEM_ELEVATE);
    let context = &mut Context::from_waker(Waker::noop());
    assert_eq!(asked.poll(context), Poll::Ready(Err(undeclared)));
    let line = "draft.ask may not use system.elevate in the chain draft.first began: the \
                chain's first command does not declare system.elevate";
    assert_eq!(log::take(), [line]);
    #[cfg(feature = "testing")]
    assert_eq!(client.seen().used, [uses::SYSTEM_ELEVATE], "a test reads of a request too");
}

#[test]
fn an_address_that_does_not_open_ends_the_chain() {
    let (mut runtime, _) = mail();
    let after = act("draft.after", PLAIN, []);
    let mut open = |attributes, origin| {
        let open = act("draft.open", attributes, [Act::Open, Act::Send(after.clone())]);
        run(&mut runtime, act("draft.first", attributes, [Act::Ask(open)]), origin)
    };
    let opens = PLAIN.uses(&[uses::LINK_OPEN]);
    let undeclared = refused(&Refusal::Undeclared(uses::LINK_OPEN).reason());
    assert_eq!(open(PLAIN, terminal()), ["draft.first", "draft.open", &undeclared]);
    // The person is yet to see the address of one that declares it.
    let unseen = marked(uses::LINK_OPEN);
    assert_eq!(open(opens, terminal()), ["draft.first", "draft.open", &unseen]);
    let local = refused(&Refusal::Local(uses::LINK_OPEN).reason());
    assert_eq!(open(opens.local(), terminal()), ["draft.first", "draft.open", &local]);
    assert_eq!(
        open(opens, Origin::Person),
        ["draft.first", "draft.open", "draft.after", "allowed"]
    );
    let lines = log::take();
    let line = "draft.open does not open a link to https://mail.example (link.open) in the \
                chain that Client(\"Terminal\") began with draft.first: the chain's first \
                command does not declare link.open";
    assert!(lines.iter().any(|written| written == line), "{lines:?}");
}

#[test]
fn a_key_s_marks_end_with_it() {
    let (mut runtime, outbox) = mail();
    let to = Address::Model(outbox.id());
    let retry = || act("draft.retry", PLAIN.internal(), [Act::Name(1), Act::Ask(send())]);
    run(&mut runtime, act("draft.put", PLAIN, [Act::Put(1), Act::Put(2)]), terminal());
    assert_eq!(run(&mut runtime, retry(), Origin::App), ["draft.retry", &marked(SENDING)]);
    run(&mut runtime, act("draft.remove", PLAIN, [Act::Remove(1)]), Origin::Person);
    let left = runtime.marks_on(to);
    assert_eq!(left.iter().map(|(key, _)| key.as_deref()).collect::<Vec<_>>(), [Some("2")]);
    assert_eq!(run(&mut runtime, retry(), Origin::App), ["draft.retry", "draft.send", "allowed"]);
    // An undo brings the item back as it was, and so its marks.
    run(&mut runtime, act("draft.put-back", PLAIN, [Act::Put(1)]), Origin::Person);
    assert_eq!(runtime.marks_on(to).len(), 2);
    assert_eq!(run(&mut runtime, retry(), Origin::App), ["draft.retry", &marked(SENDING)]);
}

#[test]
fn an_undo_that_says_all_was_touched_brings_every_mark_back() {
    let (mut runtime, _) = mail();
    run(&mut runtime, each("draft.put", Act::Put, 1..4), terminal());
    // The inverse is a load, which leaves the third item out.
    let load = act("draft.load", PLAIN, [Act::TouchAll, Act::Remove(3)]);
    let mut remove = each("draft.remove", Act::Remove, 1..4);
    remove.acts.push(Act::Undo(load));
    run(&mut runtime, remove, Origin::Person);
    assert_eq!(marked_keys(&mut runtime), []);
    runtime.undo(None);
    runtime.run_until_idle();
    take_trace();
    assert_eq!(marked_keys(&mut runtime), keys(&[1, 2]));
    let mut retry = |key| {
        let retry = act("draft.retry", PLAIN.internal(), [Act::Name(key), Act::Ask(send())]);
        run(&mut runtime, retry, Origin::App).pop().unwrap()
    };
    assert_eq!(retry(1), marked(SENDING));
    assert_eq!(retry(3), "allowed");
}

#[test]
fn a_key_of_another_type_with_the_same_text_ends_no_mark() {
    let (mut runtime, outbox) = mail();
    run(&mut runtime, each("draft.put", Act::Put, 3..4), terminal());
    let folder = || act("folder.remove", PLAIN, [Act::RemoveFolder(3)]);
    run(&mut runtime, folder(), Origin::Person);
    assert_eq!(marked_keys(&mut runtime), keys(&[3]));
    run(&mut runtime, each("draft.remove", Act::Remove, 3..4), Origin::Person);
    assert_eq!(marked_keys(&mut runtime), []);
    // A file keeps no type, so a mark it had is on a key of any.
    for remove in [folder(), each("draft.remove", Act::Remove, 3..4)] {
        let client = Chain::new(terminal(), "draft.put", &PLAIN);
        let mark = client.leaves("draft.put", DateTime::UNIX_EPOCH).remove(0);
        let entry = runtime.models.get_mut(&outbox.id()).unwrap();
        entry.marks.mark_key(KeyName::of_any_type("3".to_owned()), mark);
        run(&mut runtime, remove, Origin::Person);
        assert_eq!(marked_keys(&mut runtime), []);
    }
}

#[test]
fn past_as_many_removed_keys_as_are_kept_the_oldest_is_let_go_of() {
    const MOST: u64 = MOST_MARKED_KEYS as u64;
    let (mut runtime, _) = mail();
    run(&mut runtime, each("draft.put", Act::Put, 0..MOST), terminal());
    for removed in [0..1, 1..MOST] {
        run(&mut runtime, each("draft.remove", Act::Remove, removed), Origin::Person);
    }
    run(&mut runtime, each("draft.put", Act::Put, MOST..MOST + 1), terminal());
    run(&mut runtime, each("draft.remove", Act::Remove, MOST..MOST + 1), Origin::Person);
    assert_eq!(marked_keys(&mut runtime), [], "the marks of a removed item end");
    // Those of the first item removed are gone, and no others.
    let again = act("draft.put", PLAIN, [Act::Put(0), Act::Put(1), Act::Put(MOST)]);
    run(&mut runtime, again, Origin::Person);
    assert_eq!(marked_keys(&mut runtime), keys(&[1, MOST]));
}

#[test]
fn what_a_task_or_an_undo_may_bring_of_removed_keys_is_let_go_of_by_none() {
    const MOST: u64 = MOST_MARKED_KEYS as u64;
    for by_task in [true, false] {
        let (mut runtime, outbox) = mail();
        run(&mut runtime, each("draft.put", Act::Put, 0..MOST), terminal());
        let mut remove = each("draft.remove", Act::Remove, 0..MOST);
        if by_task {
            let wait = act("draft.wait", PLAIN.internal(), [Act::Name(0), Act::Use(SENDING)]);
            queue(&mut runtime, wait, Origin::App);
        } else {
            remove.acts.push(Act::Undo(act("draft.put", PLAIN, [Act::Put(0)])));
        }
        queue(&mut runtime, remove, Origin::Person);
        queue(&mut runtime, each("draft.put", Act::Put, MOST..MOST + 1), terminal());
        queue(&mut runtime, each("draft.remove", Act::Remove, MOST..MOST + 1), Origin::Person);
        take_trace();
        // With no room, the marks of the item removed last stay.
        assert_eq!(marked_keys(&mut runtime), keys(&[MOST]));
        if by_task {
            outbox.get().gate.notify_one();
            runtime.settle();
            assert_eq!(take_trace(), [marked(SENDING)]);
        } else {
            runtime.undo(None);
            runtime.run_until_idle();
            assert_eq!(marked_keys(&mut runtime), keys(&[0, MOST]));
        }
    }
}

#[test]
fn a_client_that_removes_a_key_leaves_no_mark_on_it() {
    let (mut runtime, outbox) = mail();
    let to = Address::Model(outbox.id());
    run(&mut runtime, act("draft.put", PLAIN, [Act::Put(1)]), Origin::Person);
    run(&mut runtime, act("draft.remove", PLAIN, [Act::Remove(1)]), terminal());
    assert!(runtime.marks_on(to).is_empty());
    // One that puts another item in its place changed it.
    let replace = act("draft.replace", PLAIN, [Act::Remove(1), Act::Put(1)]);
    run(&mut runtime, replace, terminal());
    assert_eq!(runtime.marks_on(to).len(), 1);
}

#[test]
fn a_chain_that_takes_an_item_out_and_sends_it_meets_its_marks() {
    let (mut runtime, _) = mail();
    let put = || act("draft.put", PLAIN, [Act::Put(1)]);
    let taken = |then| act("draft.flush", PLAIN.internal(), [Act::Name(1), Act::Remove(1), then]);
    run(&mut runtime, put(), terminal());
    assert_eq!(
        run(&mut runtime, taken(Act::Ask(send())), Origin::App),
        ["draft.flush", &marked(SENDING)]
    );
    // Nor does a chain it sets going apart send it.
    run(&mut runtime, put(), terminal());
    assert_eq!(run(&mut runtime, taken(Act::Apart(send())), Origin::App), ["draft.flush"]);
    // And one that read the model whole.
    run(&mut runtime, put(), terminal());
    let flush = act("draft.flush", PLAIN.internal(), [Act::Remove(1), Act::Ask(send())]);
    assert_eq!(run(&mut runtime, flush, Origin::App), ["draft.flush", &marked(SENDING)]);
}

#[test]
fn a_task_at_work_on_an_item_still_meets_its_marks_once_it_is_gone() {
    let (mut runtime, outbox) = mail();
    run(&mut runtime, act("draft.put", PLAIN, [Act::Put(1)]), terminal());
    let flush = act("draft.flush", PLAIN.internal(), [Act::Name(1), Act::Use(SENDING)]);
    queue(&mut runtime, flush.clone(), Origin::App);
    queue(&mut runtime, act("draft.remove", PLAIN, [Act::Remove(1)]), Origin::Person);
    outbox.get().gate.notify_one();
    runtime.settle();
    assert_eq!(take_trace(), ["draft.flush", "draft.remove", &marked(SENDING)]);
    // A chain that begins now has nothing of it.
    outbox.get().gate.notify_one();
    assert_eq!(run(&mut runtime, flush, Origin::App), ["draft.flush", "allowed"]);
}

#[test]
fn past_as_many_keys_as_are_told_apart_the_model_is_marked_whole() {
    let (mut runtime, outbox) = mail();
    let client = Chain::new(terminal(), "draft.put", &PLAIN);
    let entry = runtime.models.get_mut(&outbox.id()).unwrap();
    for key in 0..=MOST_MARKED_KEYS {
        let mark = client.leaves("draft.put", DateTime::UNIX_EPOCH).remove(0);
        entry.marks.mark_key(KeyName::of_any_type(key.to_string()), mark);
    }
    assert_eq!((entry.marks.keys.len(), entry.marks.whole.len()), (MOST_MARKED_KEYS, 1));
}

#[test]
fn a_window_s_file_has_the_marks_of_one_instant_in_the_order_of_its_parts() {
    let (mut runtime, _) = mail();
    const FIRSTS: [&str; 12] = ["m", "c", "x", "a", "q", "b", "z", "f", "k", "d", "t", "e"];
    let root = InstanceId::new();
    for first in FIRSTS {
        let mut part = Instance::new(Some(root), root, 1, "part", TypeId::of::<()>());
        let client = Chain::new(terminal(), first, &PLAIN);
        part.marks = client.leaves(first, DateTime::UNIX_EPOCH);
        runtime.instances.insert(InstanceId::new(), part);
    }
    let marks = runtime.window_marks(root).into_iter().map(|mark| mark.into_mark().1);
    let firsts: Vec<String> = marks.map(|mark: Mark| mark.first.into_owned()).collect();
    assert_eq!(firsts, FIRSTS);
}

#[test]
fn nothing_is_sent_once_the_app_ended() {
    let (runtime, _) = mail();
    let inbox = Arc::clone(runtime.tasks.inbox());
    assert!(!inbox.has_ended());
    drop(runtime);
    assert!(inbox.has_ended(), "a task that outlives the app hears that it ended");
    let work = WorkOf::command("draft.send", &SENDS);
    let person = Arc::new(Chain::new(Origin::Person, "draft.send", &SENDS));
    let asking = (person, work, inbox);
    let mut asked = std::pin::pin!(may_use(&asking, SENDING));
    let context = &mut Context::from_waker(Waker::noop());
    let unknown = Refusal::Unknown(SENDING);
    assert_eq!(asked.as_mut().poll(context), Poll::Ready(Err(unknown)));
}

#[test]
fn what_waits_for_an_app_that_ends_is_refused() {
    let chain = Arc::new(Chain::of_app("tick"));
    chain.note_instance(InstanceId::new());
    let asking = (chain, WorkOf::command("draft.send", &SENDS), Arc::new(Inbox::default()));
    let inbox = Arc::clone(&asking.2);
    let mut asked = std::pin::pin!(may_use(&asking, SENDING));
    let context = &mut Context::from_waker(Waker::noop());
    assert_eq!(asked.as_mut().poll(context), Poll::Pending, "the app is to say");
    inbox.end();
    assert_eq!(asked.as_mut().poll(context), Poll::Ready(Err(Refusal::Unknown(SENDING))));
    inbox.push(Event::Leftover(Box::new(())));
    assert!(inbox.take().is_empty(), "nothing takes what comes after");
}
