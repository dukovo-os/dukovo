// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a chain of the app's own holds of what a client left, however it
//! came to it (sections 8.4, 18.4 and 42.3 of the design): from what has
//! ended since, from a holder's part, from a sender, from a copy, and
//! through every closure that makes its next command. Each sends it, and
//! each is held for the marks' card, while what is the person's goes.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_actions_protocol::Client;

use super::Runtime;
use crate::chain::Chain;
use crate::command::uses;
use crate::element::{Element, IntoElement};
use crate::ids::{Address, InstanceId};
use crate::outbound::may_use;
use crate::part::part;
#[cfg(feature = "testing")]
use crate::permission::{PermissionKind, PermissionService, PermissionState, Permissions};
use crate::task::{Sender, current_work};
use crate::{
    App, Attributes, Changed, Commands, Component, Cx, DateTime, Declare, FileRequest, Model,
    ModelCommands, ModelCx, Origin, Part, PermissionRequest, Shared, Subscriptions, Text, Url,
    changed_keys, every, subscriptions, wrap,
};

const MINUTE: Duration = Duration::from_secs(60);

thread_local! {
    /// What was sent, by whose chain, and what was held.
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn trace(line: impl Into<String>) {
    TRACE.with_borrow_mut(|trace| trace.push(line.into()));
}

fn take_trace() -> Vec<String> {
    TRACE.with_borrow_mut(std::mem::take)
}

/// Names the IDs of a group's commands, and what each uses.
macro_rules! commands {
    ($group:ident of $($model:ident)? { $($command:pat => $id:literal $(uses $uses:expr)?,)+ }) => {
        impl Commands for $group {
            fn id(&self) -> &'static str {
                match self {
                    $($command => $id,)+
                }
            }

            fn attributes(&self) -> Attributes {
                match self {
                    $($command => Attributes::new()$(.uses(&[$uses]))?,)+
                }
            }
        }

        $(impl ModelCommands for $group {
            type Model = $model;
        })?
    };
}

/// The drafts, by their keys.
#[derive(Default)]
struct Drafts(BTreeMap<u64, String>);

impl Drafts {
    fn first(&self) -> String {
        self.0.values().next().cloned().unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq)]
enum DraftCommand {
    /// Writes a draft.
    Write(u64, String),
    /// Removes a draft for good.
    Remove(u64),
}

commands!(DraftCommand of Drafts {
    DraftCommand::Write(..) => "draft.write",
    DraftCommand::Remove(_) => "draft.remove",
});

impl Model for Drafts {
    type Command = DraftCommand;

    fn declare(d: &mut Declare<Drafts>) {
        d.reports_touched();
    }

    fn run(&mut self, command: DraftCommand, cx: &mut ModelCx<Drafts>) {
        match command {
            DraftCommand::Write(key, text) => {
                self.0.insert(key, text);
                cx.touched(key);
            }
            DraftCommand::Remove(key) => {
                self.0.remove(&key);
                cx.removed(key);
            }
        }
    }
}

/// One of many models that report no keys.
#[derive(Default)]
struct Note {
    text: String,
    /// Whether its start writes a draft.
    drafts: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum NoteCommand {
    /// Writes the note.
    Write(String),
}

commands!(NoteCommand of Note {
    NoteCommand::Write(_) => "note.write",
});

impl Model for Note {
    type Command = NoteCommand;

    fn start(&self, cx: &mut ModelCx<Note>) {
        if self.drafts {
            let draft = DraftCommand::Write(2, "two".to_owned());
            cx.send(&Shared::<Drafts>::of_app(), draft);
        }
    }

    fn run(&mut self, NoteCommand::Write(text): NoteCommand, _cx: &mut ModelCx<Note>) {
        self.text = text;
    }
}

/// What sends, which no client changes.
#[derive(Default)]
struct Post {
    /// Opens for the tasks that wait to send.
    gate: Arc<tokio::sync::Notify>,
    /// Whether it sends the first draft each minute.
    each_minute: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum PostCommand {
    /// Sends the text.
    Send(String),
    /// Sends the text in a task, once the gate is open.
    Later(String),
    Asked(String, bool),
}

commands!(PostCommand of Post {
    PostCommand::Send(_) => "post.send" uses uses::MAIL_SEND,
    PostCommand::Later(_) => "post.later",
    PostCommand::Asked(..) => "post.asked",
});

impl Model for Post {
    type Command = PostCommand;

    fn subscriptions(&self) -> Subscriptions<PostCommand> {
        let first = self.each_minute.then(|| Shared::<Drafts>::of_app().get().first());
        let send = first.map(|first| every(MINUTE, move |_| PostCommand::Send(first.clone())));
        subscriptions![send]
    }

    fn run(&mut self, command: PostCommand, cx: &mut ModelCx<Post>) {
        match command {
            PostCommand::Send(text) => trace(format!("sent {text} from {:?}", cx.origin())),
            PostCommand::Later(text) => {
                let gate = Arc::clone(&self.gate);
                let work = async move {
                    gate.notified().await;
                    let asking = current_work().expect("a task's work");
                    may_use(&asking, uses::MAIL_SEND).await.is_ok()
                };
                cx.spawn(work, |allowed: bool| PostCommand::Asked(text, allowed));
            }
            PostCommand::Asked(text, allowed) => {
                if allowed {
                    trace(format!("sent {text} from {:?}", cx.origin()));
                }
            }
        }
    }
}

/// Sends the drafts one at a time, the first first, as the courier of
/// section 18.8 does.
#[derive(Default)]
struct Courier {
    /// The drafts that may not go.
    aside: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq)]
enum CourierCommand {
    Try,
    Sent(u64, bool),
}

impl Commands for CourierCommand {
    fn id(&self) -> &'static str {
        match self {
            CourierCommand::Try => "courier.try",
            CourierCommand::Sent(..) => "courier.sent",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            CourierCommand::Try => Attributes::new().internal().uses(&[uses::MAIL_SEND]),
            CourierCommand::Sent(..) => Attributes::new().internal(),
        }
    }

    fn has_args(&self) -> bool {
        matches!(self, CourierCommand::Sent(..))
    }
}

impl ModelCommands for CourierCommand {
    type Model = Courier;
}

impl Model for Courier {
    type Command = CourierCommand;

    fn run(&mut self, command: CourierCommand, cx: &mut ModelCx<Courier>) {
        let drafts = Shared::<Drafts>::of_app();
        match command {
            CourierCommand::Try => {
                let waits = |(key, _): &(&u64, &String)| !self.aside.contains(key);
                let next = drafts.get().0.iter().find(waits).map(|(&key, _)| key);
                let Some(key) = next else { return };
                cx.sending_from(&drafts, &key);
                let work = async {
                    let asking = current_work().expect("a task's work");
                    may_use(&asking, uses::MAIL_SEND).await.is_ok()
                };
                cx.spawn(work, move |allowed: bool| CourierCommand::Sent(key, allowed));
            }
            CourierCommand::Sent(key, allowed) => {
                if allowed {
                    trace(format!("sent {} from {:?}", drafts.get().0[&key], cx.origin()));
                    cx.send(&drafts, DraftCommand::Remove(key));
                } else {
                    self.aside.push(key);
                }
                cx.run_apart(CourierCommand::Try);
            }
        }
    }
}

/// A part of the window: its body follows the drafts.
struct Tab {
    number: u32,
    body: String,
    drafts: Shared<Drafts>,
}

#[derive(Clone, Debug, PartialEq)]
enum TabCommand {
    /// Says something, which the window hears.
    Speak,
    /// Says something else, which it hears too.
    Tell,
    /// Sends the tab's text in a task, once the gate is open.
    Later,
    /// Does nothing.
    Rest,
    Changed(Changed<u64>),
}

commands!(TabCommand of {
    TabCommand::Speak => "tab.speak",
    TabCommand::Tell => "tab.tell",
    TabCommand::Later => "tab.later",
    TabCommand::Rest => "tab.rest",
    TabCommand::Changed(_) => "tab.changed",
});

impl Component for Tab {
    type Command = TabCommand;

    fn view(&self) -> Element<TabCommand> {
        Element::empty()
    }

    fn subscriptions(&self) -> Subscriptions<TabCommand> {
        // One tab alone, so the others stay the person's.
        let follows = self.number == 1;
        subscriptions![follows.then(|| changed_keys(&self.drafts, TabCommand::Changed))]
    }

    fn run(&mut self, command: TabCommand, cx: &mut Cx<Tab>) {
        match command {
            TabCommand::Changed(_) => self.body = self.drafts.get().first(),
            TabCommand::Later => {
                cx.send(&Shared::<Post>::of_app(), PostCommand::Later(self.body.clone()));
            }
            TabCommand::Speak | TabCommand::Tell | TabCommand::Rest => {}
        }
    }
}

/// A command that does what a test says, in the window.
#[derive(Clone)]
struct Do {
    id: &'static str,
    work: Arc<Work>,
}

type Work = dyn Fn(&mut Window, &mut Cx<Window>) + Send + Sync;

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

/// The ID of a command that says it has no arguments.
const BARE: &str = "window.bare";

impl Commands for Do {
    fn id(&self) -> &'static str {
        self.id
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn has_args(&self) -> bool {
        self.id != BARE
    }
}

fn act(work: impl Fn(&mut Window, &mut Cx<Window>) + Send + Sync + 'static) -> Do {
    Do { id: "window.act", work: Arc::new(work) }
}

/// The window's command that sends `text`, and nothing for no text.
fn mail(text: String) -> Do {
    act(move |window, cx| {
        if !text.is_empty() {
            cx.send(&window.post, PostCommand::Send(text.clone()));
        }
    })
}

fn rest() -> Do {
    act(|_, _| {})
}

/// A sender and what it is to send, as a library keeps them for the thread
/// it calls back on.
struct Callback {
    sender: Sender<Do>,
    text: String,
}

/// What the window follows.
type Follow = fn(&Window) -> Subscriptions<Do>;

struct Window {
    drafts: Shared<Drafts>,
    post: Shared<Post>,
    body: String,
    queue: Vec<Shared<Note>>,
    tabs: Vec<Part<Tab>>,
    /// The sender its start made.
    sender: Option<Sender<Do>>,
    callback: RefCell<Option<Callback>>,
    follow: Follow,
}

impl Window {
    /// A window over the app's drafts, with a note and two tabs of its own.
    fn new(follow: Follow) -> Window {
        let drafts = Shared::<Drafts>::of_app();
        let tab = |number| Part::new(Tab { number, body: String::new(), drafts: drafts.clone() });
        Window {
            tabs: vec![tab(1), tab(2)],
            queue: vec![Shared::new(Note::default())],
            drafts,
            post: Shared::of_app(),
            body: String::new(),
            sender: None,
            callback: RefCell::default(),
            follow,
        }
    }

    fn tab(&self, number: u32) -> &Part<Tab> {
        self.tabs.iter().find(|tab| tab.number == number).expect("a tab of the number")
    }
}

impl Component for Window {
    type Command = Do;

    fn start(&self, cx: &mut Cx<Window>) {
        let sender = cx.sender();
        cx.run_next(act(move |window, _| window.sender = Some(sender.clone())));
    }

    fn view(&self) -> Element<Do> {
        let shown = |tab: &Part<Tab>| {
            let (number, drafts) = (tab.number, self.drafts.clone());
            let read = drafts.get().first();
            // Looks into the tabs before it, on the way to its own.
            part(tab, move |window: &mut Window| {
                window.tabs.iter_mut().find(|tab| tab.number == number)
            })
            .on_command(move |command| match command {
                TabCommand::Speak => Some(mail(drafts.get().first())),
                TabCommand::Tell => Some(mail(read.clone())),
                _ => None,
            })
            .key(number)
        };
        wrap(self.tabs.iter().map(shown))
    }

    fn subscriptions(&self) -> Subscriptions<Do> {
        (self.follow)(self)
    }

    fn run(&mut self, command: Do, cx: &mut Cx<Window>) {
        (command.work)(self, cx);
    }
}

/// An app of one window, whose clock a test moves.
struct Test {
    runtime: Runtime,
    root: InstanceId,
    clock: Rc<Cell<DateTime>>,
}

impl Test {
    fn new() -> Test {
        Test::with(Post::default(), |_| subscriptions![])
    }

    fn with(post: Post, follow: Follow) -> Test {
        let clock = Rc::new(Cell::new("2026-12-12T11:32:00Z".parse().unwrap()));
        let app = App::new("org.dukovo.test")
            .model(Drafts::default())
            .model(post)
            .model(Courier::default());
        let now = Rc::clone(&clock);
        let mut runtime = app.start(
            Box::new(move || now.get()),
            crate::rng::Rng::seeded(1),
            crate::app::Folders::nowhere(),
        );
        runtime.set_consent(|asked| {
            trace(format!("held {}", asked.marks[0].command));
            false
        });
        let root = runtime.open_root(Window::new(follow));
        runtime.settle();
        take_trace();
        Test { runtime, root, clock }
    }

    /// What came of `work`, in a chain of `origin` that begins with it.
    fn run(
        &mut self,
        origin: Origin,
        work: impl Fn(&mut Window, &mut Cx<Window>) + Send + Sync + 'static,
    ) -> Vec<String> {
        self.send(Address::Instance(self.root), act(work), origin)
    }

    /// What came of `work` in a chain of the app's own, as a timer's.
    fn tick(
        &mut self,
        work: impl Fn(&mut Window, &mut Cx<Window>) + Send + Sync + 'static,
    ) -> Vec<String> {
        self.run(Origin::App, work)
    }

    fn send(&mut self, to: Address, command: impl Commands, origin: Origin) -> Vec<String> {
        self.runtime.send(to, Box::new(command), origin);
        self.settled()
    }

    fn draft(&mut self, command: DraftCommand, origin: Origin) -> Vec<String> {
        self.send(Address::Model(Shared::<Drafts>::of_app().id()), command, origin)
    }

    /// `origin` writes the draft 1.
    fn write(&mut self, origin: Origin) -> Vec<String> {
        self.draft(DraftCommand::Write(1, "one".to_owned()), origin)
    }

    /// Writes the draft `key` in `chain`.
    fn write_in(&mut self, key: u64, chain: Arc<Chain>) {
        let drafts = Address::Model(Shared::<Drafts>::of_app().id());
        self.runtime.send_in(drafts, Box::new(DraftCommand::Write(key, String::new())), chain);
        assert!(self.settled().is_empty());
    }

    /// What the hidden window does as it shows.
    fn show(&mut self) -> Vec<String> {
        self.runtime.set_hidden(self.root, false);
        self.settled()
    }

    /// Runs what waits, without the tasks that wait at the gate.
    fn settled(&mut self) -> Vec<String> {
        self.runtime.run_until_idle();
        take_trace()
    }

    /// What the tasks at the gate come to, once it is open.
    fn open_gate(&mut self) -> Vec<String> {
        Shared::<Post>::of_app().get().gate.notify_one();
        self.runtime.settle();
        take_trace()
    }

    /// The library calls back, on a thread of its own.
    fn call_back(&mut self) {
        let Callback { sender, text } =
            self.look(|window| window.callback.take()).expect("a callback");
        std::thread::spawn(move || sender.send(mail(text))).join().unwrap();
    }

    fn pass(&mut self, time: Duration) -> Vec<String> {
        self.clock.set(self.clock.get().checked_add(time).unwrap());
        self.settled()
    }

    /// The marks of what ended are let go of once no chain that old lives:
    /// a task's thread may keep its own a moment longer.
    fn forget_ended(&mut self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !self.runtime.ended.is_empty() {
            assert!(std::time::Instant::now() < deadline, "they are kept for no chain");
            std::thread::sleep(Duration::from_millis(1));
            self.settled();
        }
    }

    /// What `look` finds in the window.
    fn look<R>(&mut self, look: impl FnOnce(&Window) -> R) -> R {
        let look = |window: &dyn std::any::Any| look(window.downcast_ref().expect("the window"));
        self.runtime.with_component(self.root, look).expect("an open window")
    }

    /// Where the tab at `index` takes its commands.
    fn tab(&mut self, index: usize) -> Address {
        Address::Instance(self.look(|window| window.tabs[index].id()))
    }

    /// The text of each marked key of the drafts.
    fn marked(&mut self) -> Vec<Option<String>> {
        let drafts = Address::Model(Shared::<Drafts>::of_app().id());
        self.runtime.marks_on(drafts).into_iter().map(|(key, _)| key).collect()
    }
}

fn terminal() -> Origin {
    Origin::client("Terminal")
}

fn sent(text: &str) -> String {
    format!("sent {text} from App")
}

fn held(by: &str) -> String {
    format!("held {by}")
}

#[test]
fn what_an_ended_model_held_is_still_the_client_s() {
    // A send of the text, and one in a task of another owner.
    let sends: [fn(String) -> PostCommand; 2] = [PostCommand::Send, PostCommand::Later];
    for send in sends {
        for (origin, came) in [(terminal(), held("note.write")), (Origin::Person, sent("bye"))] {
            let mut test = Test::new();
            let note = Address::Model(test.look(|window| window.queue[0].id()));
            test.send(note, NoteCommand::Write("bye".to_owned()), origin);
            let mut came_of = test.tick(move |window, cx| {
                // The last handle goes, and the note with it.
                let note = window.queue.pop().expect("a note in the queue");
                let text = note.get().text.clone();
                cx.send(&window.post, send(text));
            });
            came_of.extend(test.open_gate());
            assert_eq!(came_of, [came]);
            test.forget_ended();
        }
    }
}

#[test]
fn a_task_meets_the_marks_of_its_window_and_its_part_once_they_ended() {
    let closes = |test: &mut Test| test.runtime.close_root(test.root);
    let drops = |test: &mut Test| {
        test.run(Origin::Person, |window, _| window.tabs.clear());
    };
    // Whose mark it is that holds the text of the first tab.
    for by_window in [true, false] {
        for end in [closes as fn(&mut Test), drops] {
            let mut test = Test::new();
            if by_window {
                test.write(Origin::Person);
                test.run(terminal(), |_, _| {});
            } else {
                test.write(terminal());
            }
            let tab = test.tab(0);
            assert!(test.send(tab, TabCommand::Later, Origin::App).is_empty(), "it waits");
            end(&mut test);
            test.settled();
            assert!(!test.runtime.ended.is_empty());
            let by = if by_window { "window.act" } else { "tab.changed" };
            assert_eq!(test.open_gate(), [held(by)]);
            test.forget_ended();
        }
    }
}

#[test]
fn a_holder_meets_the_marks_of_the_parts_it_reads_and_of_no_others() {
    let mut test = Test::new();
    test.write(terminal());
    let changed = [held("tab.changed")];
    let read = test.tick(|window, cx| {
        let body = window.tab(1).body.clone();
        cx.send(&window.post, PostCommand::Send(body));
    });
    assert_eq!(read, changed);
    let written = test.tick(|window, cx| {
        window.tabs[0].body.push('!');
        cx.send(&window.post, PostCommand::Send("text".to_owned()));
    });
    assert_eq!(written, changed);
    // A walk that only looks for a part reads those on its way.
    let looked = test.tick(|window, cx| {
        let _ = window.tab(2);
        cx.send(&window.post, PostCommand::Send("text".to_owned()));
    });
    assert_eq!(looked, changed);
    let own = test.tick(|window, cx| {
        let _ = window.tabs[1].body.clone();
        cx.send(&window.post, PostCommand::Send("text".to_owned()));
    });
    assert_eq!(own, [sent("text")], "the window and its other tab are no client's");
}

#[test]
fn the_runtime_s_own_way_to_a_part_reads_none() {
    let mut test = Test::new();
    test.write(terminal());
    // The way to the second tab looks into the first.
    let second = test.tab(1);
    let chain = Arc::new(Chain::new(Origin::App, "tab.rest", &Attributes::new()));
    test.runtime.send_in(second, Box::new(TabCommand::Rest), Arc::clone(&chain));
    let post = Address::Model(Shared::<Post>::of_app().id());
    let send = PostCommand::Send("text".to_owned());
    test.runtime.send_in(post, Box::new(send), chain);
    assert_eq!(test.settled(), [sent("text")]);
}

// What a sender sends.

/// Hands a sender and the first draft to a thread of the app's own, as to
/// a library's callback.
fn hands_on(window: &mut Window, cx: &mut Cx<Window>) {
    let (sender, text) = (cx.sender(), window.drafts.get().first());
    window.callback = RefCell::new(Some(Callback { sender, text }));
}

#[test]
fn a_sender_hands_on_what_its_chain_had_met() {
    for (origin, came) in [(terminal(), held("draft.write")), (Origin::Person, sent("one"))] {
        let mut test = Test::new();
        test.write(origin);
        assert!(test.tick(hands_on).is_empty());
        // Whatever becomes of the draft, what was handed on is the same.
        test.draft(DraftCommand::Remove(1), Origin::Person);
        test.call_back();
        assert_eq!(test.settled(), [came]);
    }
}

#[test]
fn a_command_with_no_arguments_brings_nothing_of_a_sender_s_chain() {
    let mut test = Test::new();
    test.write(terminal());
    test.tick(hands_on);
    let sender = test.look(|window| window.callback.take()).expect("a callback").sender;
    sender.send(Do { id: BARE, ..mail("own".to_owned()) });
    assert_eq!(test.settled(), [sent("own")]);
}

#[test]
fn a_mark_left_after_a_sender_was_made_holds_nothing_it_sends() {
    let mut test = Test::new();
    test.write(Origin::Person);
    test.tick(hands_on);
    test.write(terminal());
    test.call_back();
    assert_eq!(test.settled(), [sent("one")]);
}

#[test]
fn a_sender_used_before_its_command_ends_hands_on_all_that_met() {
    let mut test = Test::new();
    test.write(terminal());
    let came = test.tick(|window, cx| {
        let sender = cx.sender();
        std::thread::spawn(move || sender.send(mail("early".to_owned()))).join().unwrap();
        let _ = window.drafts.get().first();
    });
    assert!(came.is_empty(), "it arrives after the command");
    assert_eq!(test.settled(), [held("draft.write")]);
}

#[test]
fn a_sender_of_the_app_s_start_washes_no_client_s_words_clean() {
    let from_run = |window: &mut Window, _: &mut Cx<Window>| {
        window.sender.as_ref().expect("a sender").send(mail("words".to_owned()));
    };
    let from_task = |window: &mut Window, cx: &mut Cx<Window>| {
        let sender = window.sender.clone().expect("a sender");
        cx.spawn(async move { sender.send(mail("words".to_owned())) }, |_: bool| rest());
    };
    // Another window has the sender: what a client changes there leaves no
    // mark on the window the sender sends to.
    let run = |work: fn(&mut Window, &mut Cx<Window>), before: Origin, origin: Origin| {
        let mut test = Test::new();
        let sender = test.look(|window| window.sender.clone());
        let other = test.runtime.open_root(Window::new(|_| subscriptions![]));
        test.settled();
        let other = Address::Instance(other);
        test.send(other, act(move |window, _| window.sender = sender.clone()), before);
        test.runtime.send(other, Box::new(act(work)), origin);
        test.runtime.settle();
        take_trace()
    };
    for work in [from_run as fn(&mut Window, &mut Cx<Window>), from_task] {
        assert_eq!(run(work, Origin::Person, Origin::App), [sent("words")]);
        assert_eq!(run(work, Origin::Person, Origin::Person), [sent("words")]);
        assert_eq!(run(work, Origin::Person, terminal()), [held("window.act")]);
        // What a timer reads in a window that a client changed.
        assert_eq!(run(work, terminal(), Origin::App), [held("window.act")]);
    }
}

// What a chain set going apart takes along.

#[test]
fn a_command_run_apart_with_what_a_client_left_is_held() {
    for (origin, came) in [(terminal(), held("draft.write")), (Origin::Person, sent("one"))] {
        let mut test = Test::new();
        test.write(origin);
        let apart = test.tick(|window, cx| cx.run_apart(mail(window.drafts.get().first())));
        assert_eq!(apart, [came]);
    }
}

#[test]
fn a_client_s_item_holds_up_none_of_the_person_s_behind_it() {
    let mut test = Test::new();
    test.write(terminal());
    test.draft(DraftCommand::Write(2, "two".to_owned()), Origin::Person);
    test.draft(DraftCommand::Write(3, "three".to_owned()), Origin::Person);
    let courier = Address::Model(Shared::<Courier>::of_app().id());
    let mut came = test.send(courier, CourierCommand::Try, Origin::App);
    came.extend(test.open_gate());
    assert_eq!(came, [held("draft.write"), sent("two"), sent("three")]);
    assert_eq!(test.marked(), [Some("1".to_owned())]);
}

// What waits for a hidden window.

/// An app whose window is hidden, and sends a word on each change of the
/// drafts.
fn hidden() -> Test {
    let mut test = Test::with(Post::default(), |window| {
        let news =
            |changed: Changed<u64>| mail(format!("{} drafts", changed.keys().iter().count()));
        subscriptions![changed_keys(&window.drafts, news)]
    });
    test.runtime.set_hidden(test.root, true);
    test
}

fn app_chain() -> Arc<Chain> {
    Arc::new(Chain::new(Origin::App, "draft.write", &Attributes::new()))
}

#[test]
fn a_held_change_meets_what_every_chain_it_tells_of_met() {
    for (origin, came) in [(terminal(), held("note.write")), (Origin::Person, sent("2 drafts"))] {
        let mut test = hidden();
        let note = Address::Model(test.look(|window| window.queue[0].id()));
        test.send(note, NoteCommand::Write("note".to_owned()), origin);
        test.write_in(1, app_chain());
        // The second chain read the note, and the first did not.
        let reader = app_chain();
        reader.note_target(note);
        test.write_in(2, reader);
        assert_eq!(test.show(), [came]);
    }
}

#[test]
fn a_held_change_joins_no_chain_that_failed() {
    let mut test = hidden();
    let failed = app_chain();
    test.write_in(1, Arc::clone(&failed));
    // As a refusal at a mark has it.
    failed.fail();
    test.write_in(2, app_chain());
    assert_eq!(test.show(), [sent("1 drafts")], "the second chain's");
}

#[test]
fn nor_is_one_lost_to_a_chain_that_fails_later() {
    let mut test = hidden();
    let going = app_chain();
    test.write_in(1, Arc::clone(&going));
    test.write_in(2, app_chain());
    going.fail();
    assert_eq!(test.show(), [sent("2 drafts")]);
}

#[test]
fn a_held_change_joins_no_other_client_s_call() {
    let writes = |calls: [(u32, u64); 2]| {
        let mut test = Test::with(Post::default(), |window| {
            let news = |changed: Changed<u64>| {
                let count = changed.keys().iter().count();
                act(move |_, _| trace(format!("{count} drafts")))
            };
            subscriptions![changed_keys(&window.drafts, news)]
        });
        test.runtime.set_hidden(test.root, true);
        for (key, (number, call)) in calls.into_iter().enumerate() {
            let client = Client { number, name: "Terminal".to_owned(), app: None };
            let call = test.runtime.client_call(client, call);
            let write = DraftCommand::Write(1, String::new());
            test.write_in(key as u64, Arc::new(Chain::called(call, &write)));
        }
        test.show()
    };
    assert_eq!(writes([(1, 1), (1, 1)]), ["2 drafts"]);
    assert_eq!(writes([(1, 1), (2, 2)]), ["1 drafts", "1 drafts"], "two of one name");
    assert_eq!(writes([(1, 1), (1, 2)]), ["1 drafts", "1 drafts"], "each may end by itself");
}

// What the app copies.

/// Saves the window's text as the draft 7.
fn autosave(window: &mut Window, cx: &mut Cx<Window>) {
    cx.send(&window.drafts, DraftCommand::Write(7, window.body.clone()));
}

/// Sends the draft 7, and names it.
fn send_later(window: &mut Window, cx: &mut Cx<Window>) {
    cx.sending_from(&window.drafts, &7_u64);
    let text = window.drafts.get().0[&7].clone();
    cx.send(&window.post, PostCommand::Send(text));
}

#[test]
fn a_draft_saved_from_a_window_a_client_changed_is_the_client_s() {
    for origin in [terminal(), Origin::Person] {
        let mut test = Test::new();
        test.run(origin.clone(), |window, _| window.body = "text".to_owned());
        assert!(test.tick(autosave).is_empty());
        let came = test.tick(send_later);
        if origin.is_person() {
            assert_eq!((test.marked(), came), (vec![], vec![sent("text")]));
        } else {
            assert_eq!(test.marked(), [Some("7".to_owned())]);
            assert_eq!(came, [held("window.act")]);
            // The rest of the drafts are the app's still.
            test.tick(|window, cx| {
                window.body.clear();
                cx.sending_from(&window.drafts, &8_u64);
                cx.send(&window.drafts, DraftCommand::Write(8, "own".to_owned()));
            });
            assert_eq!(test.marked().len(), 1);
        }
    }
}

#[test]
fn a_copy_of_what_was_allowed_is_allowed() {
    let mut test = Test::new();
    test.run(terminal(), |window, _| window.body = "text".to_owned());
    test.runtime.set_consent(|asked| {
        trace(format!("allowed {}", asked.marks[0].command));
        true
    });
    let now = test.tick(|window, cx| {
        cx.send(&window.post, PostCommand::Send(window.body.clone()));
    });
    assert_eq!(now, ["allowed window.act".to_owned(), sent("text")]);
    test.tick(autosave);
    assert_eq!(test.marked().len(), 1);
    assert_eq!(test.tick(send_later), [sent("text")]);
}

#[test]
fn a_copy_keeps_the_marks_of_the_items_named_and_of_no_model_read() {
    let mut test = Test::new();
    test.write(terminal());
    // The model is read whole, and no key of it named.
    test.tick(|window, cx| {
        let text = window.drafts.get().first();
        cx.send(&window.drafts, DraftCommand::Write(2, text));
    });
    assert_eq!(test.marked(), [Some("1".to_owned())]);
    test.tick(|window, cx| {
        cx.sending_from(&window.drafts, &1_u64);
        let text = window.drafts.get().first();
        cx.send(&window.drafts, DraftCommand::Write(3, text));
        let note = window.queue[0].clone();
        cx.send(&note, NoteCommand::Write("a copy".to_owned()));
    });
    assert_eq!(test.marked(), [Some("1".to_owned()), Some("3".to_owned())]);
    let note = Address::Model(test.look(|window| window.queue[0].id()));
    assert!(test.runtime.marks_on(note).is_empty(), "a model without keys is not marked");
}

#[test]
fn a_copy_of_more_items_than_are_told_apart_keeps_every_mark() {
    let mut test = Test::new();
    test.draft(DraftCommand::Write(400, "last".to_owned()), terminal());
    test.tick(|window, cx| {
        for key in 100..=400_u64 {
            cx.sending_from(&window.drafts, &key);
        }
        cx.send(&window.drafts, DraftCommand::Write(1, "all".to_owned()));
    });
    assert_eq!(test.marked(), [Some("1".to_owned()), Some("400".to_owned())]);
}

// What a subscription was made of.

/// Sends the first draft each minute, as it was when last asked for.
fn first_each_minute(window: &Window) -> Subscriptions<Do> {
    let first = window.drafts.get().first();
    subscriptions![every(MINUTE, move |_| mail(first.clone()))]
}

#[test]
fn a_timer_s_command_holds_no_item_that_was_removed() {
    for hidden in [false, true] {
        let mut test = Test::with(Post::default(), first_each_minute);
        test.write(terminal());
        assert_eq!(test.pass(MINUTE), [held("draft.write")]);
        test.runtime.set_hidden(test.root, hidden);
        test.draft(DraftCommand::Remove(1), Origin::Person);
        test.runtime.set_hidden(test.root, false);
        assert!(test.pass(MINUTE).is_empty(), "the window heard of the removal");
        test.draft(DraftCommand::Write(2, "two".to_owned()), Origin::Person);
        assert_eq!(test.pass(MINUTE), [sent("two")]);
    }
}

#[test]
fn nor_does_that_of_a_model() {
    let post = Post { each_minute: true, ..Post::default() };
    let mut test = Test::with(post, |_| subscriptions![]);
    for text in ["one", "two"] {
        test.draft(DraftCommand::Write(1, text.to_owned()), Origin::Person);
        assert_eq!(test.pass(MINUTE), [sent(text)]);
    }
    test.draft(DraftCommand::Remove(1), Origin::Person);
    assert_eq!(test.pass(MINUTE), [sent("")]);
}

#[test]
fn a_hidden_window_s_subscription_follows_the_part_it_was_made_of() {
    let mut test = Test::with(Post::default(), |window| {
        let body = window.tabs[0].body.clone();
        subscriptions![every(MINUTE, move |_| mail(body.clone()))]
    });
    test.write(Origin::Person);
    assert_eq!(test.pass(MINUTE), [sent("one")]);
    test.runtime.set_hidden(test.root, true);
    test.draft(DraftCommand::Write(1, "two".to_owned()), Origin::Person);
    // The report waits for the window, so the tab is told by itself.
    let tab = test.tab(0);
    test.send(tab, TabCommand::Changed(Changed::everything(false, false)), Origin::Person);
    test.runtime.set_hidden(test.root, false);
    assert_eq!(test.pass(MINUTE), [sent("two")]);
}

#[test]
fn a_report_made_before_the_subscription_is_read_again_meets_what_was_there() {
    let mut test = Test::with(Post::default(), |window| {
        // It follows them once it has a body.
        let first = (!window.body.is_empty()).then(|| window.drafts.get().first());
        subscriptions![first.map(|first| {
            changed_keys(&window.drafts, move |_: Changed<u64>| mail(first.clone()))
        })]
    });
    test.write(terminal());
    test.run(Origin::Person, |window, _| window.body = "on".to_owned());
    let came = test.run(Origin::Person, |window, cx| {
        cx.send(&window.drafts, DraftCommand::Remove(1));
        // The note's start writes a draft, in a chain that begins after the
        // removal and in the same batch.
        cx.run_next(act(|window, _| {
            window.queue = vec![Shared::new(Note { drafts: true, ..Note::default() })];
        }));
    });
    assert_eq!(came, ["sent one from Person".to_owned(), held("draft.write")]);
}

// What makes a chain's next command.

/// A way the app has DukUI call a closure that makes a command.
struct Way {
    name: &'static str,
    /// Asks for it, with a closure that sends the first draft as it is then.
    ask: fn(&mut Window, &mut Cx<Window>),
    /// What the person does for the closure to be called.
    answer: fn(&mut Test),
}

/// Sends the first draft as it is when this is called.
fn first(window: &Window) -> impl FnMut() -> Do + 'static {
    let drafts = window.drafts.clone();
    move || mail(drafts.get().first())
}

fn camera() -> crate::permission::ReasonedRequest {
    PermissionRequest::camera().reason(Text::verbatim("The post reads the code."))
}

fn sign_in() -> Url {
    Url::parse("https://id.example.org/authorize").expect("an address")
}

/// A stream of one item.
struct One(Option<()>);

impl futures_core::Stream for One {
    type Item = ();

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<()>> {
        std::task::Poll::Ready(self.0.take())
    }
}

const NOTHING: fn(&mut Test) = |_| {};

const TASKS: [Way; 5] = [
    Way {
        name: "a task's result",
        ask: |window, cx| {
            let mut first = first(window);
            cx.spawn(async {}, move |()| first());
        },
        answer: NOTHING,
    },
    Way {
        name: "a stream's item",
        ask: |window, cx| {
            let mut first = first(window);
            cx.stream(One(Some(())), move |()| first());
        },
        answer: NOTHING,
    },
    Way {
        name: "a report",
        ask: |window, cx| {
            let mut first = first(window);
            let work = |progress: crate::Progress| async move {
                progress.report(0.5, Text::verbatim("Halfway"));
            };
            cx.spawn_with_progress(work, |()| rest()).on_progress(move |_| first());
        },
        answer: NOTHING,
    },
    Way {
        name: "`.on_end`",
        ask: |window, cx| {
            let mut first = first(window);
            cx.spawn(std::future::pending::<()>(), |()| rest())
                .replacing("wait")
                .on_end(move |_| first());
            cx.cancel("wait");
        },
        answer: NOTHING,
    },
    Way {
        name: "`.on_end` of a task at work",
        ask: |window, cx| {
            let mut first = first(window);
            cx.spawn(std::future::pending::<()>(), |()| rest())
                .replacing("wait")
                .on_end(move |_| first());
        },
        answer: |test| {
            let cancel = act(|_, cx| cx.cancel("wait"));
            let to = Address::Instance(test.root);
            test.runtime.send(to, Box::new(cancel), Origin::Person);
        },
    },
];

const COMMANDS: [Way; 5] = [
    Way {
        name: "`.then`",
        ask: |window, cx| {
            let mut first = first(window);
            let note = NoteCommand::Write(String::new());
            cx.send(&window.queue[0], note).then(move |_: Result<(), Text>| first());
        },
        answer: NOTHING,
    },
    Way {
        name: "`.then` of what ended",
        ask: |window, cx| {
            let mut first = first(window);
            let note = Shared::new(Note::default());
            let write = NoteCommand::Write(String::new());
            cx.send(&note, write).then(move |_: Result<(), Text>| first());
        },
        answer: NOTHING,
    },
    Way {
        name: "`.on_command`",
        ask: |window, cx| {
            cx.send(&window.tabs[1], TabCommand::Speak);
        },
        answer: NOTHING,
    },
    Way {
        name: "`.on_command` of what the view read",
        ask: |window, cx| {
            cx.send(&window.tabs[1], TabCommand::Tell);
        },
        answer: NOTHING,
    },
    Way {
        name: "the emoji picker",
        ask: |window, cx| {
            let mut first = first(window);
            cx.pick_emoji(move |_| first());
        },
        answer: |test| {
            let pick = test.runtime.take_emoji_asks(test.root).pop().expect("a pick");
            let (to, command, chain) = pick.answer(None);
            test.runtime.send_answer(to, command, chain);
        },
    },
];

/// A permission, which nothing of a test's system asks the person for.
const PERMISSION: Way = Way {
    name: "a permission",
    ask: |window, cx| {
        let mut first = first(window);
        cx.request_permission(camera(), move |_| first());
    },
    answer: NOTHING,
};

const DIALOGS: [Way; 5] = [
    PERMISSION,
    Way {
        name: "a sign-in",
        ask: |window, cx| {
            let mut first = first(window);
            cx.authenticate(sign_in(), "org.dukovo.test:/signed-in", move |_| first());
        },
        answer: |test| {
            assert!(test.runtime.answer_sign_in(Ok(String::new())), "a sign-in waits");
        },
    },
    Way {
        name: "a sign-in while another waits",
        ask: |window, cx| {
            let mut first = first(window);
            cx.authenticate(sign_in(), "org.dukovo.test:/signed-in", |_| rest());
            cx.authenticate(sign_in(), "org.dukovo.test:/signed-in", move |_| first());
        },
        answer: NOTHING,
    },
    Way {
        name: "a chooser",
        ask: |window, cx| {
            let mut first = first(window);
            cx.choose_file(FileRequest::open(), move |_| first());
        },
        answer: |test| {
            assert!(test.runtime.answer_chooser(test.root, Vec::new()), "a chooser is open");
        },
    },
    Way {
        name: "a chooser while another is open",
        ask: |window, cx| {
            let mut first = first(window);
            cx.choose_file(FileRequest::open(), |_| rest());
            cx.choose_file(FileRequest::open(), move |_| first());
        },
        answer: NOTHING,
    },
];

/// Has each of `ways` send a client's draft and the person's, each in an
/// app that `new` makes.
fn sends_no_client_s_draft(ways: &'static [Way], new: fn() -> Test) {
    for Way { name, ask, answer } in ways {
        for (origin, came) in [(terminal(), held("draft.write")), (Origin::Person, sent("one"))] {
            let mut test = new();
            test.write(origin);
            let mut all = test.tick(ask);
            answer(&mut test);
            test.runtime.settle();
            all.extend(take_trace());
            assert_eq!(all, [came], "{name}");
        }
    }
}

#[test]
fn a_command_made_of_what_a_task_came_to_meets_what_its_closure_read() {
    sends_no_client_s_draft(&TASKS, Test::new);
}

#[test]
fn a_command_made_at_another_command_s_end_meets_what_its_closure_read() {
    sends_no_client_s_draft(&COMMANDS, Test::new);
}

#[test]
fn a_command_made_of_the_person_s_answer_meets_what_its_closure_read() {
    sends_no_client_s_draft(&DIALOGS, Test::new);
}

/// A service that puts each question to the person.
#[cfg(feature = "testing")]
struct Asks;

#[cfg(feature = "testing")]
impl PermissionService for Asks {
    fn state(&self, _kind: PermissionKind) -> PermissionState {
        PermissionState::NotAsked
    }

    fn ask(&mut self, _kind: PermissionKind, _reason: &Text) -> bool {
        true
    }
}

#[cfg(feature = "testing")]
#[test]
fn so_does_one_made_of_a_permission_the_person_was_asked_for() {
    const ANSWERED: Way = Way {
        name: "a permission the person answers",
        answer: |test| {
            assert!(test.runtime.permission_answered(PermissionState::Granted), "one is open");
        },
        ..PERMISSION
    };
    sends_no_client_s_draft(&[ANSWERED], || {
        let mut test = Test::new();
        test.runtime.permissions = Permissions::new(Box::new(Asks));
        test
    });
}
