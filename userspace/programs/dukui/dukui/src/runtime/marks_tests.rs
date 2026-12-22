// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who is asked before the app sends what a client left (section 8.4 of
//! the design): every way a client's change may go before a chain of the
//! app's own sends it, each of which ends in a refusal until the person
//! can be asked.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::Runtime;
use crate::chain::{Chain, Refusal};
use crate::command::uses;
use crate::element::Element;
use crate::ids::Address;
use crate::window::WindowCall;
use crate::{
    App, Attributes, Changed, Commands, Component, Cx, Declare, Model, ModelCommands, ModelCx,
    Origin, Shared, Subscriptions, Text, changed_keys, subscriptions,
};

thread_local! {
    /// What was sent, by whose chain, and how each asking to send ended.
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn trace(line: impl Into<String>) {
    TRACE.with_borrow_mut(|trace| trace.push(line.into()));
}

fn take_trace() -> Vec<String> {
    TRACE.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum DraftCommand {
    /// Changes the draft of the key, and then fails when told to.
    Put(u64, bool),
    /// Sends the draft of the key in a chain of the app's own.
    SendApart(u64),
    Send(u64),
}

impl Commands for DraftCommand {
    fn id(&self) -> &'static str {
        match self {
            DraftCommand::Put(..) => "draft.put",
            DraftCommand::SendApart(_) => "draft.send-apart",
            DraftCommand::Send(_) => "draft.send",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            DraftCommand::Send(_) => Attributes::new().uses(&[uses::MAIL_SEND]),
            _ => Attributes::new(),
        }
    }
}

impl ModelCommands for DraftCommand {
    type Model = Drafts;
}

#[derive(Default)]
struct Drafts {
    drafts: BTreeMap<u64, u32>,
}

impl Model for Drafts {
    type Command = DraftCommand;

    fn declare(d: &mut Declare<Drafts>) {
        d.reports_touched();
    }

    fn run(&mut self, command: DraftCommand, cx: &mut ModelCx<Drafts>) {
        match command {
            DraftCommand::Put(key, fails) => {
                *self.drafts.entry(key).or_default() += 1;
                cx.touched(key);
                if fails {
                    cx.fail(Text::verbatim("no room"));
                }
            }
            DraftCommand::SendApart(key) => cx.run_apart(DraftCommand::Send(key)),
            DraftCommand::Send(key) => trace(format!("sent {key} from {:?}", cx.origin())),
        }
    }
}

/// A model of which there are several: one that holds a key and sends it.
struct Note(u64);

#[derive(Clone, Debug, PartialEq)]
enum NoteCommand {
    Send,
}

impl Commands for NoteCommand {
    fn id(&self) -> &'static str {
        "note.send"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().uses(&[uses::MAIL_SEND])
    }
}

impl ModelCommands for NoteCommand {
    type Model = Note;
}

impl Model for Note {
    type Command = NoteCommand;

    fn run(&mut self, NoteCommand::Send: NoteCommand, _cx: &mut ModelCx<Note>) {
        trace(format!("note {} sent", self.0));
    }
}

/// A window over the drafts.
struct Window {
    drafts: Shared<Drafts>,
    note: Option<Shared<Note>>,
    /// Whether it sends each draft that changes.
    sends_changes: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum WindowCommand {
    /// Makes a note of the key, with a model of its own.
    MakeNote(u64),
    SendNote,
    /// Opens another window.
    Open,
    /// Sends the draft of the key, named or not.
    Mail(u64, bool),
    /// Reads the drafts and asks for an emoji, and sends the note at the
    /// answer.
    Pick,
    Changed(Changed<u64>),
    Done(Result<(), Text>),
}

impl Commands for WindowCommand {
    fn id(&self) -> &'static str {
        match self {
            WindowCommand::MakeNote(_) => "window.make-note",
            WindowCommand::SendNote => "window.send-note",
            WindowCommand::Open => "window.open",
            WindowCommand::Mail(..) => "window.mail",
            WindowCommand::Pick => "window.pick",
            WindowCommand::Changed(_) => "window.changed",
            WindowCommand::Done(_) => "window.done",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Window {
    type Command = WindowCommand;

    fn view(&self) -> Element<WindowCommand> {
        Element::empty()
    }

    fn subscriptions(&self) -> Subscriptions<WindowCommand> {
        subscriptions![changed_keys(&self.drafts, WindowCommand::Changed)]
    }

    fn run(&mut self, command: WindowCommand, cx: &mut Cx<Window>) {
        match command {
            WindowCommand::MakeNote(key) => self.note = Some(Shared::new(Note(key))),
            WindowCommand::SendNote => {
                if let Some(note) = &self.note {
                    cx.send(note, NoteCommand::Send).then(WindowCommand::Done);
                }
            }
            WindowCommand::Open => {
                let window = Window { drafts: self.drafts.clone(), note: None, ..*self };
                cx.open_window(window);
            }
            WindowCommand::Mail(key, named) => {
                if named {
                    cx.sending_from(&self.drafts, &key);
                } else {
                    let _ = self.drafts.get().drafts.len();
                }
                cx.send(&self.drafts, DraftCommand::Send(key)).then(WindowCommand::Done);
            }
            WindowCommand::Pick => {
                let _ = self.drafts.get().drafts.len();
                cx.pick_emoji(|_| WindowCommand::SendNote);
            }
            WindowCommand::Changed(changed) => {
                let keys: Vec<u64> = changed.keys().iter().copied().collect();
                trace(format!("changed {keys:?} by {:?}", cx.origin()));
                if self.sends_changes {
                    for key in keys {
                        cx.send(&self.drafts, DraftCommand::Send(key)).then(WindowCommand::Done);
                    }
                }
            }
            WindowCommand::Done(done) => {
                if let Err(why) = done {
                    trace(format!("refused: {why:?}"));
                }
            }
        }
    }
}

fn mail() -> (Runtime, Shared<Drafts>, Address) {
    let runtime = App::new("org.dukovo.test").model(Drafts::default()).start(
        Box::new(|| "2026-12-12T11:32:00Z".parse().unwrap()),
        crate::rng::Rng::seeded(1),
        crate::app::Folders::nowhere(),
    );
    let drafts = Shared::<Drafts>::of_app();
    let to = Address::Model(drafts.id());
    (runtime, drafts, to)
}

fn window(drafts: &Shared<Drafts>) -> Window {
    Window { drafts: drafts.clone(), note: None, sends_changes: false }
}

fn run(runtime: &mut Runtime, to: Address, command: impl Commands, origin: Origin) -> Vec<String> {
    take_trace();
    runtime.send(to, Box::new(command), origin);
    runtime.run_until_idle();
    take_trace()
}

fn terminal() -> Origin {
    Origin::client("Terminal")
}

fn refused() -> String {
    format!("refused: {:?}", Refusal::Marked(uses::MAIL_SEND).reason())
}

#[test]
fn a_client_s_arguments_are_not_washed_clean_by_a_chain_apart() {
    let (mut runtime, _, to) = mail();
    // The client's command changes no key, so nothing of the model's is
    // marked: the chain itself carries whose words it sends.
    assert!(run(&mut runtime, to, DraftCommand::SendApart(1), terminal()).is_empty());
    assert_eq!(
        run(&mut runtime, to, DraftCommand::SendApart(1), Origin::Person),
        ["sent 1 from App"]
    );
    runtime.set_consent(|asked| {
        asked.marks.iter().all(|mark| mark.origin == terminal() && mark.first == "draft.send-apart")
    });
    assert_eq!(run(&mut runtime, to, DraftCommand::SendApart(2), terminal()), ["sent 2 from App"]);
}

#[test]
fn a_chain_apart_from_the_app_s_own_meets_what_that_one_met() {
    let (mut runtime, _, to) = mail();
    run(&mut runtime, to, DraftCommand::Put(1, false), terminal());
    // The timer's chain changes the marked model and sends nothing itself.
    assert!(run(&mut runtime, to, DraftCommand::SendApart(2), Origin::App).is_empty());
}

#[test]
fn a_client_s_command_that_fails_marks_what_it_changed() {
    let (mut runtime, drafts, to) = mail();
    run(&mut runtime, to, DraftCommand::Put(1, true), terminal());
    assert_eq!(drafts.get().drafts.len(), 1);
    let marks = runtime.marks_on(to);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].0.as_deref(), Some("1"));
}

#[test]
fn what_the_person_s_command_makes_is_no_client_s() {
    let (mut runtime, drafts, _) = mail();
    let to = Address::Instance(runtime.open_root(window(&drafts)));
    run(&mut runtime, to, WindowCommand::MakeNote(1), Origin::Person);
    assert_eq!(run(&mut runtime, to, WindowCommand::SendNote, Origin::App), ["note 1 sent"]);
}

#[test]
fn a_model_and_a_window_a_client_s_command_makes_are_the_client_s() {
    let (mut runtime, drafts, _) = mail();
    let to = Address::Instance(runtime.open_root(window(&drafts)));
    run(&mut runtime, to, WindowCommand::MakeNote(1), terminal());
    assert_eq!(run(&mut runtime, to, WindowCommand::SendNote, Origin::App), [refused()]);
    run(&mut runtime, to, WindowCommand::Open, terminal());
    let made = runtime.take_window_calls().into_iter().find_map(|(_, call)| match call {
        WindowCall::Open { make, .. } => Some(make(&mut runtime)),
        _ => None,
    });
    let made = Address::Instance(made.expect("a window was asked for"));
    assert_eq!(runtime.marks_on(made).len(), 1);
    assert_eq!(run(&mut runtime, made, WindowCommand::Mail(7, false), Origin::App), [refused()]);
}

#[test]
fn the_answer_of_a_picker_that_stays_closed_is_still_its_chain_s() {
    let (mut runtime, drafts, to) = mail();
    let window = Address::Instance(runtime.open_root(window(&drafts)));
    run(&mut runtime, window, WindowCommand::MakeNote(1), Origin::Person);
    run(&mut runtime, to, DraftCommand::Put(1, false), terminal());
    assert_eq!(run(&mut runtime, window, WindowCommand::Pick, Origin::App), [refused()]);
}

#[test]
fn a_window_s_marks_are_those_of_all_it_holds_and_come_back_with_it() {
    let (mut runtime, drafts, _) = mail();
    let root = runtime.open_root(window(&drafts));
    run(&mut runtime, Address::Instance(root), WindowCommand::MakeNote(1), terminal());
    let marks = runtime.window_marks(root);
    assert_eq!(marks.len(), 1);
    let marks = marks.into_iter().map(|mark| mark.into_mark().1).collect();
    let again = runtime.made_with(marks, |runtime| runtime.open_root(window(&drafts)));
    let again = Address::Instance(again);
    assert_eq!(
        run(&mut runtime, again, WindowCommand::Mail(7, true), Origin::App),
        ["sent 7 from App"]
    );
    assert_eq!(run(&mut runtime, again, WindowCommand::Mail(7, false), Origin::App), [refused()]);
}

#[test]
fn changes_held_for_a_hidden_window_are_told_apart_by_what_their_chains_declared() {
    let (mut runtime, drafts, to) = mail();
    let root = runtime.open_root(Window { sends_changes: true, ..window(&drafts) });
    runtime.set_hidden(root, true);
    // Two of one client's calls: the first may send and the second not.
    for (key, first) in [(1, &[uses::MAIL_SEND][..]), (2, &[])] {
        let first = Attributes::new().uses(first);
        let chain = Arc::new(Chain::new(terminal(), "draft.put", &first));
        runtime.send_in(to, Box::new(DraftCommand::Put(key, false)), chain);
        runtime.run_until_idle();
    }
    run(&mut runtime, to, DraftCommand::Put(3, false), Origin::Person);
    run(&mut runtime, to, DraftCommand::Put(4, false), Origin::Person);
    take_trace();
    runtime.set_hidden(root, false);
    runtime.run_until_idle();
    let trace = take_trace();
    let undeclared = format!("refused: {:?}", Refusal::Undeclared(uses::MAIL_SEND).reason());
    assert_eq!(
        trace,
        [
            "changed [1] by Client(\"Terminal\")".to_owned(),
            "sent 1 from Client(\"Terminal\")".to_owned(),
            "changed [2] by Client(\"Terminal\")".to_owned(),
            undeclared,
            "changed [3, 4] by Person".to_owned(),
            "sent 3 from Person".to_owned(),
            "sent 4 from Person".to_owned(),
        ]
    );
}

#[test]
fn changes_held_for_a_hidden_window_are_told_apart_by_what_the_person_was_asked() {
    let (mut runtime, drafts, to) = mail();
    let root = runtime.open_root(window(&drafts));
    runtime.set_hidden(root, true);
    let plain = Attributes::new();
    for (key, first) in [(1, plain), (2, plain.destructive()), (3, plain), (4, plain.view())] {
        let origin = if key == 4 { Origin::App } else { terminal() };
        let chain = Arc::new(Chain::new(origin, "draft.put", &first));
        runtime.send_in(to, Box::new(DraftCommand::Put(key, false)), chain);
        runtime.run_until_idle();
    }
    // What the app's own chains began with asks the person nothing.
    let chain = Arc::new(Chain::new(Origin::App, "draft.put", &plain.destructive()));
    runtime.send_in(to, Box::new(DraftCommand::Put(5, false)), chain);
    runtime.run_until_idle();
    take_trace();
    runtime.set_hidden(root, false);
    runtime.run_until_idle();
    assert_eq!(
        take_trace(),
        [
            "changed [1, 3] by Client(\"Terminal\")",
            "changed [2] by Client(\"Terminal\")",
            "changed [4, 5] by App",
        ]
    );
}

#[test]
fn a_held_change_meets_the_marks_every_chain_it_tells_of_met() {
    let (mut runtime, drafts, to) = mail();
    let root = runtime.open_root(Window { sends_changes: true, ..window(&drafts) });
    runtime.set_hidden(root, true);
    run(&mut runtime, to, DraftCommand::Put(1, false), Origin::App);
    // The second chain carries a client's mark, and the first does not.
    let client = Chain::new(terminal(), "draft.put", &Attributes::new());
    let now = "2026-12-12T11:32:00Z".parse().unwrap();
    let apart = client.apart("draft.put", &Attributes::new(), "draft.put", now);
    let put = Box::new(DraftCommand::Put(2, false));
    runtime.send_in(to, put, Arc::new(apart));
    runtime.run_until_idle();
    take_trace();
    runtime.set_hidden(root, false);
    runtime.run_until_idle();
    // The first refusal ends the chain, and with it the second sending,
    // which gets no answer.
    let unanswered = format!("refused: {:?}", crate::text::no_answer());
    assert_eq!(take_trace(), ["changed [1, 2] by App".to_owned(), refused(), unanswered]);
}
