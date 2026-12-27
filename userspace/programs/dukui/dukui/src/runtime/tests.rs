// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runtime's tests, with a small notes model and the components that
//! show it, written as `#[derive(Commands)]` will write them.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use super::{EditBy, Runtime, Undone};
use crate::app::Folders;
use crate::command::{Route, uses};
use crate::document::EditKind;
use crate::element::test_kind::boxed;
use crate::element::{Act, IntoElement, RunMark};
use crate::ids::Address;
use crate::rng::Rng;
use crate::{
    App, Attributes, Changed, CommandState, Commands, Component, Cx, DateTime, Declare, Element,
    Model, ModelCommands, ModelCx, Origin, Part, Shared, Subscriptions, Text, changed_keys,
    changes, part, subscriptions,
};

thread_local! {
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn trace(line: impl Into<String>) {
    TRACE.with_borrow_mut(|trace| trace.push(line.into()));
}

fn take_trace() -> Vec<String> {
    TRACE.with_borrow_mut(std::mem::take)
}

const NOW: &str = "2026-12-12T12:00:00Z";

// The model.

#[derive(Default)]
struct Library {
    notes: BTreeMap<u64, String>,
}

#[derive(Clone, Debug, PartialEq)]
enum NoteCommand {
    Add(u64, String),
    Remove(u64),
    Rename(u64, String),
    Count,
    Save,
    Mail(u64),
    Locked,
    Clear,
}

impl Commands for NoteCommand {
    fn id(&self) -> &'static str {
        match self {
            NoteCommand::Add(..) => "note.add",
            NoteCommand::Remove(_) => "note.remove",
            NoteCommand::Rename(..) => "note.rename",
            NoteCommand::Count => "note.count",
            NoteCommand::Save => "note.save",
            NoteCommand::Mail(_) => "note.mail",
            NoteCommand::Locked => "note.locked",
            NoteCommand::Clear => "note.clear",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            NoteCommand::Count => Attributes::new().returns::<u64>(),
            NoteCommand::Mail(_) => Attributes::new().uses(&[uses::MAIL_SEND]),
            NoteCommand::Locked => Attributes::new().not_scriptable(),
            _ => Attributes::new(),
        }
    }
}

impl ModelCommands for NoteCommand {
    type Model = Library;
}

impl Model for Library {
    type Command = NoteCommand;

    fn declare(d: &mut Declare<Library>) {
        d.reports_touched();
    }

    fn run(&mut self, command: NoteCommand, cx: &mut ModelCx<Library>) {
        trace(format!("library {} from {:?}", command.id(), cx.origin()));
        match command {
            NoteCommand::Add(id, title) => {
                self.notes.insert(id, title);
                cx.touched(id);
                cx.undo(NoteCommand::Remove(id));
            }
            NoteCommand::Remove(id) => {
                if let Some(title) = self.notes.remove(&id) {
                    cx.touched(id);
                    cx.undo(NoteCommand::Add(id, title));
                }
            }
            NoteCommand::Rename(id, title) => match self.notes.get_mut(&id) {
                Some(found) => {
                    let before = std::mem::replace(found, title);
                    cx.touched(id);
                    cx.undo(NoteCommand::Rename(id, before));
                }
                None => cx.fail(Text::message("note-missing")),
            },
            NoteCommand::Count => cx.reply(self.notes.len() as u64),
            NoteCommand::Clear => {
                self.notes.clear();
                cx.touched_all();
            }
            NoteCommand::Save | NoteCommand::Mail(_) | NoteCommand::Locked => {}
        }
    }

    fn command_state(&self, command: &NoteCommand) -> CommandState {
        match command {
            NoteCommand::Remove(id) if !self.notes.contains_key(id) => {
                CommandState::gone(Text::message("note-missing"))
            }
            _ => CommandState::available(),
        }
    }
}

// A window that shows the notes.

struct NotesWindow {
    library: Shared<Library>,
    visible: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq)]
enum WindowCommand {
    Changed(Changed<u64>),
    Add(u64),
    Counted(Result<u64, Text>),
    Done(Result<(), Text>),
    Later,
}

impl Commands for WindowCommand {
    fn id(&self) -> &'static str {
        match self {
            WindowCommand::Changed(_) => "window.changed",
            WindowCommand::Add(_) => "window.add",
            WindowCommand::Counted(_) => "window.counted",
            WindowCommand::Done(_) => "window.done",
            WindowCommand::Later => "window.later",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            WindowCommand::Changed(_) | WindowCommand::Counted(_) | WindowCommand::Done(_) => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }
}

impl crate::Uses<NoteCommand> for WindowCommand {
    fn route() -> crate::command::Route {
        crate::command::Route::model::<NoteCommand>()
    }
}

impl NotesWindow {
    fn new(library: Shared<Library>) -> NotesWindow {
        NotesWindow { library, visible: Vec::new() }
    }
}

impl Component for NotesWindow {
    type Command = WindowCommand;

    fn view(&self) -> Element<WindowCommand> {
        let library = self.library.get();
        trace(format!("view of {} notes", library.notes.len()));
        boxed("list", Vec::new()).id("notes").offer(NoteCommand::Save)
    }

    fn run(&mut self, command: WindowCommand, cx: &mut Cx<NotesWindow>) {
        trace(format!("window {} from {:?}", command.id(), cx.origin()));
        match command {
            WindowCommand::Changed(change) => {
                trace(format!(
                    "changed {:?} all {} own {} undo {}",
                    change.keys(),
                    change.is_all(),
                    change.is_own(),
                    change.is_undo()
                ));
                self.visible = self.library.get().notes.keys().copied().collect();
            }
            WindowCommand::Add(id) => {
                cx.send(&self.library, NoteCommand::Add(id, format!("Note {id}")))
                    .then(WindowCommand::Done);
                cx.send(&self.library, NoteCommand::Count).then(WindowCommand::Counted);
                cx.focus("notes");
            }
            WindowCommand::Counted(count) => trace(format!("counted {count:?}")),
            WindowCommand::Done(done) => trace(format!("done {done:?}")),
            WindowCommand::Later => cx.run_apart(WindowCommand::Done(Ok(()))),
        }
    }

    fn subscriptions(&self) -> Subscriptions<WindowCommand> {
        subscriptions![changed_keys(&self.library, WindowCommand::Changed)]
    }
}

fn notes_app() -> (Runtime, Shared<Library>) {
    let runtime = App::new("org.dukovo.test").model(Library::default()).start(
        Box::new(|| NOW.parse().unwrap()),
        crate::rng::Rng::seeded(1),
        crate::app::Folders::nowhere(),
    );
    (runtime, Shared::of_app())
}

fn to_model(library: &Shared<Library>) -> Address {
    Address::Model(library.id())
}

#[test]
fn a_model_s_subscribers_hear_its_change_before_the_views_and_then_answers() {
    let (mut runtime, library) = notes_app();
    let window = runtime.open_root(NotesWindow::new(library.clone()));
    runtime.run_until_idle();
    take_trace();

    runtime.send(Address::Instance(window), Box::new(WindowCommand::Add(7)), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(
        take_trace(),
        [
            "window window.add from Person",
            "library note.add from Person",
            "library note.count from Person",
            "window window.changed from Person",
            "changed [7] all false own true undo false",
            "window window.done from Person",
            "done Ok(())",
            "window window.counted from Person",
            "counted Ok(1)",
            "view of 1 notes",
        ]
    );
    assert_eq!(runtime.history_len(), 1);
}

#[test]
fn a_command_that_changes_nothing_reaches_no_subscriber_of_a_model_that_reports_its_keys() {
    let (mut runtime, library) = notes_app();
    let _window = runtime.open_root(NotesWindow::new(library.clone()));
    runtime.run_until_idle();
    take_trace();
    runtime.send(to_model(&library), Box::new(NoteCommand::Save), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["library note.save from Person"]);
}

#[test]
fn command_state_refuses_before_run_and_the_sender_hears_why() {
    struct Asker {
        library: Shared<Library>,
    }
    impl Component for Asker {
        type Command = WindowCommand;
        fn view(&self) -> Element<WindowCommand> {
            Element::empty()
        }
        fn run(&mut self, command: WindowCommand, cx: &mut Cx<Asker>) {
            match command {
                WindowCommand::Add(id) => {
                    cx.send(&self.library, NoteCommand::Remove(id)).then(WindowCommand::Done);
                }
                WindowCommand::Done(done) => trace(format!("done {done:?}")),
                _ => {}
            }
        }
    }
    let (mut runtime, library) = notes_app();
    let asker = runtime.open_root(Asker { library });
    runtime.run_until_idle();
    take_trace();
    runtime.send(Address::Instance(asker), Box::new(WindowCommand::Add(3)), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(take_trace(), [format!("done Err({:?})", Text::message("note-missing"))]);
}

#[test]
fn a_value_outside_its_command_s_range_or_nan_is_refused_from_any_sender() {
    #[derive(Clone, Debug, PartialEq)]
    enum ZoomCommand {
        Set(f64),
    }
    impl Commands for ZoomCommand {
        fn id(&self) -> &'static str {
            "zoom.set"
        }
        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
        fn in_range(&self) -> bool {
            match self {
                ZoomCommand::Set(field_0) => crate::__private::in_range(field_0, 0.5..=4.0),
            }
        }
    }
    struct Zoomer;
    impl Component for Zoomer {
        type Command = ZoomCommand;
        fn view(&self) -> Element<ZoomCommand> {
            Element::empty()
        }
        fn run(&mut self, command: ZoomCommand, _: &mut Cx<Zoomer>) {
            let ZoomCommand::Set(scale) = command;
            trace(format!("zoom {scale}"));
        }
    }
    let mut runtime = Runtime::for_test(NOW);
    let zoomer = runtime.open_root(Zoomer);
    runtime.run_until_idle();
    take_trace();
    crate::log::take();
    for (scale, origin) in [
        (2.0, Origin::Person),
        (8.0, Origin::Person),
        (f64::NAN, Origin::App),
        (-f64::INFINITY, Origin::App),
        (0.5, Origin::App),
    ] {
        runtime.send(Address::Instance(zoomer), Box::new(ZoomCommand::Set(scale)), origin);
    }
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["zoom 2", "zoom 0.5"]);
    let lines = crate::log::take();
    let refused = lines.iter().filter(|line| line.contains("zoom.set is refused")).count();
    assert_eq!(refused, 3, "{lines:?}");
}

#[test]
fn a_failed_command_records_no_undo_step_and_its_sender_hears_the_reason() {
    let (mut runtime, library) = notes_app();
    runtime.send(
        to_model(&library),
        Box::new(NoteCommand::Rename(1, "Plans".into())),
        Origin::Person,
    );
    runtime.run_until_idle();
    assert_eq!(runtime.history_len(), 0);
    let lines = crate::log::take();
    assert!(lines.iter().any(|line| line.contains("note.rename failed")), "{lines:?}");
}

#[test]
fn undo_runs_the_inverses_and_its_change_says_so() {
    let (mut runtime, library) = notes_app();
    let window = runtime.open_root(NotesWindow::new(library.clone()));
    runtime.run_until_idle();
    runtime.send_offer(window, 0, Origin::Person);
    runtime.send(to_model(&library), Box::new(NoteCommand::Add(4, "Plans".into())), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(runtime.history_len(), 1);
    take_trace();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.run_until_idle();
    let trace = take_trace();
    assert!(trace.contains(&"library note.remove from Person".to_owned()), "{trace:?}");
    assert!(trace.contains(&"changed [4] all false own false undo true".to_owned()), "{trace:?}");
    assert!(library.get().notes.is_empty());
}

#[test]
fn a_closed_windows_model_steps_join_the_window_used_last() {
    let (mut runtime, library) = notes_app();
    let first = runtime.open_root(NotesWindow::new(library.clone()));
    let second = runtime.open_root(NotesWindow::new(library.clone()));
    let third = runtime.open_root(NotesWindow::new(library.clone()));
    runtime.run_until_idle();
    for used in [second, third, first] {
        runtime.window_used(used);
    }
    for note in [4, 5] {
        runtime.send(Address::Instance(first), Box::new(WindowCommand::Add(note)), Origin::Person);
        runtime.run_until_idle();
    }
    assert!(matches!(runtime.undo(Some(first)), Undone::Ran));
    runtime.run_until_idle();
    assert!(!runtime.undo_state(Some(second), false).is_available());
    runtime.close_root(first);
    // The third window was used after the second, and takes both ways'
    // steps.
    assert!(!runtime.undo_state(Some(second), false).is_available());
    assert!(!runtime.undo_state(Some(second), true).is_available());
    assert!(runtime.undo_state(Some(third), true).is_available());
    assert!(matches!(runtime.undo(Some(third)), Undone::Ran));
    runtime.run_until_idle();
    assert!(library.get().notes.is_empty());
}

#[test]
fn a_step_whose_inverse_is_its_own_command_is_dropped() {
    let (mut runtime, library) = notes_app();
    runtime.send(to_model(&library), Box::new(NoteCommand::Add(1, "Plans".into())), Origin::Person);
    runtime.run_until_idle();
    runtime.send(
        to_model(&library),
        Box::new(NoteCommand::Rename(1, "Plans".into())),
        Origin::Person,
    );
    runtime.run_until_idle();
    assert_eq!(runtime.history_len(), 1, "renaming to the same title is no step");
}

#[test]
#[should_panic(expected = "note.count returns u64, but replied with u32")]
fn a_reply_of_another_type_is_a_bug() {
    struct Wrong;
    #[derive(Clone, Debug, PartialEq)]
    struct WrongCommand;
    impl Commands for WrongCommand {
        fn id(&self) -> &'static str {
            "note.count"
        }
        fn attributes(&self) -> Attributes {
            Attributes::new().returns::<u64>()
        }
    }
    impl ModelCommands for WrongCommand {
        type Model = Wrong;
    }
    impl Model for Wrong {
        type Command = WrongCommand;
        fn run(&mut self, _: WrongCommand, cx: &mut ModelCx<Wrong>) {
            cx.reply(1_u32);
        }
    }
    let mut runtime = Runtime::for_test(NOW);
    runtime.add_app_model(Wrong);
    let wrong = Shared::<Wrong>::of_app();
    runtime.send(Address::Model(wrong.id()), Box::new(WrongCommand), Origin::Person);
    runtime.run_until_idle();
}

#[test]
#[should_panic(expected = "note.count returns u64, but its run neither replied nor failed")]
fn a_missing_reply_is_a_bug() {
    struct Silent;
    #[derive(Clone, Debug, PartialEq)]
    struct SilentCommand;
    impl Commands for SilentCommand {
        fn id(&self) -> &'static str {
            "note.count"
        }
        fn attributes(&self) -> Attributes {
            Attributes::new().returns::<u64>()
        }
    }
    impl ModelCommands for SilentCommand {
        type Model = Silent;
    }
    impl Model for Silent {
        type Command = SilentCommand;
        fn run(&mut self, _: SilentCommand, _: &mut ModelCx<Silent>) {}
    }
    let mut runtime = Runtime::for_test(NOW);
    runtime.add_app_model(Silent);
    let silent = Shared::<Silent>::of_app();
    runtime.send(Address::Model(silent.id()), Box::new(SilentCommand), Origin::Person);
    runtime.run_until_idle();
}

#[test]
fn every_hand_on_keeps_the_origin_and_run_apart_begins_the_app_s_own() {
    let (mut runtime, library) = notes_app();
    let window = runtime.open_root(NotesWindow::new(library));
    runtime.run_until_idle();
    take_trace();
    runtime.send(
        Address::Instance(window),
        Box::new(WindowCommand::Add(2)),
        Origin::client("Terminal"),
    );
    runtime.send(Address::Instance(window), Box::new(WindowCommand::Later), Origin::Person);
    runtime.run_until_idle();
    let trace = take_trace();
    for line in trace.iter().filter(|line| line.contains(" from ") && !line.contains("window.done"))
    {
        let expected =
            if line.contains("window.later") { "Person" } else { "Client(\"Terminal\")" };
        assert!(line.ends_with(expected), "{line}");
    }
    assert!(trace.contains(&"window window.done from App".to_owned()), "{trace:?}");
}

#[test]
fn a_client_reaches_neither_an_undeclared_use_nor_a_person_s_own_command() {
    let (mut runtime, library) = notes_app();
    runtime.send(to_model(&library), Box::new(NoteCommand::Locked), Origin::client("Terminal"));
    runtime.run_until_idle();
    assert_eq!(take_trace(), Vec::<String>::new());

    // A client's chain that adds a note reaches a mail command it did not
    // declare: refused, and the chain fails there.
    struct Forwarder {
        library: Shared<Library>,
    }
    impl Component for Forwarder {
        type Command = WindowCommand;
        fn view(&self) -> Element<WindowCommand> {
            Element::empty()
        }
        fn run(&mut self, command: WindowCommand, cx: &mut Cx<Forwarder>) {
            if let WindowCommand::Add(id) = command {
                let _ = cx.send(&self.library, NoteCommand::Mail(id));
                let _ = cx.send(&self.library, NoteCommand::Add(id, "after".into()));
            }
        }
    }
    let forwarder = runtime.open_root(Forwarder { library: library.clone() });
    runtime.run_until_idle();
    runtime.send(
        Address::Instance(forwarder),
        Box::new(WindowCommand::Add(5)),
        Origin::client("Terminal"),
    );
    runtime.run_until_idle();
    assert_eq!(take_trace(), Vec::<String>::new());
    assert!(library.get().notes.is_empty(), "the chain failed at the mail command");
}

/// A courier: a client adds an item, and a later chain of the app's own
/// mails it.
struct Courier {
    library: Shared<Library>,
}

impl Component for Courier {
    type Command = WindowCommand;

    fn view(&self) -> Element<WindowCommand> {
        Element::empty()
    }

    fn run(&mut self, command: WindowCommand, cx: &mut Cx<Courier>) {
        if let WindowCommand::Add(id) = command {
            cx.sending_from(&self.library, &id);
            cx.send(&self.library, NoteCommand::Mail(id)).then(WindowCommand::Done);
        } else if let WindowCommand::Done(done) = command {
            trace(format!("mailed {done:?}"));
        }
    }
}

#[test]
fn a_later_chain_that_meets_a_client_s_mark_is_held_for_the_card() {
    let (mut runtime, library) = notes_app();
    runtime.send(
        to_model(&library),
        Box::new(NoteCommand::Add(9, "From Terminal".into())),
        Origin::client("Terminal"),
    );
    runtime.run_until_idle();
    let marks = runtime.marks_on(to_model(&library));
    assert_eq!(marks.len(), 1);
    let (key, mark) = &marks[0];
    assert_eq!(key.as_deref(), Some("9"));
    assert_eq!((&*mark.first, &*mark.command), ("note.add", "note.add"));

    let courier = runtime.open_root(Courier { library: library.clone() });
    runtime.run_until_idle();
    take_trace();
    // Nobody allows it on the marks' card: the send is refused.
    runtime.send(Address::Instance(courier), Box::new(WindowCommand::Add(9)), Origin::App);
    runtime.run_until_idle();
    assert_eq!(
        take_trace(),
        [format!("mailed Err({:?})", crate::chain::Refusal::Marked(uses::MAIL_SEND).reason())]
    );

    // A key the courier names without a mark goes on.
    runtime.send(to_model(&library), Box::new(NoteCommand::Add(10, "Mine".into())), Origin::Person);
    runtime.send(Address::Instance(courier), Box::new(WindowCommand::Add(10)), Origin::App);
    runtime.run_until_idle();
    assert!(take_trace().contains(&"mailed Ok(())".to_owned()));

    // Allowed on the card, the mark lets this identifier through.
    runtime
        .set_consent(|request| request.identifier == uses::MAIL_SEND && request.marks.len() == 1);
    runtime.send(Address::Instance(courier), Box::new(WindowCommand::Add(9)), Origin::App);
    runtime.run_until_idle();
    assert!(take_trace().contains(&"mailed Ok(())".to_owned()));
}

#[test]
fn a_chain_that_names_nothing_meets_every_mark_on_what_it_read() {
    struct Reader {
        library: Shared<Library>,
    }
    impl Component for Reader {
        type Command = WindowCommand;
        fn view(&self) -> Element<WindowCommand> {
            Element::empty()
        }
        fn run(&mut self, command: WindowCommand, cx: &mut Cx<Reader>) {
            if let WindowCommand::Later = command {
                let first = self.library.get().notes.keys().next().copied().unwrap_or_default();
                cx.send(&self.library, NoteCommand::Mail(first)).then(WindowCommand::Done);
            } else if let WindowCommand::Done(done) = command {
                trace(format!("mailed {done:?}"));
            }
        }
    }
    let (mut runtime, library) = notes_app();
    runtime.send(
        to_model(&library),
        Box::new(NoteCommand::Add(1, "From Terminal".into())),
        Origin::client("Terminal"),
    );
    let reader = runtime.open_root(Reader { library });
    runtime.run_until_idle();
    take_trace();
    runtime.send(Address::Instance(reader), Box::new(WindowCommand::Later), Origin::App);
    runtime.run_until_idle();
    let trace = take_trace();
    assert!(trace.last().is_some_and(|line| line.starts_with("mailed Err")), "{trace:?}");
}

// Parts and the rebuild rule.

struct Leaf {
    name: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
enum LeafCommand {
    Poke,
    Unpoke,
}

impl Commands for LeafCommand {
    fn id(&self) -> &'static str {
        match self {
            LeafCommand::Poke => "leaf.poke",
            LeafCommand::Unpoke => "leaf.unpoke",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Leaf {
    type Command = LeafCommand;

    fn view(&self) -> Element<LeafCommand> {
        trace(format!("view {}", self.name));
        Element::empty()
    }

    fn run(&mut self, command: LeafCommand, cx: &mut Cx<Leaf>) {
        trace(format!("{} {}", command.id(), self.name));
        if command == LeafCommand::Poke {
            cx.undo(LeafCommand::Unpoke);
        }
    }

    fn start(&self, _: &mut Cx<Leaf>) {
        trace(format!("start {}", self.name));
    }
}

struct Holder {
    left: Part<Leaf>,
    right: Option<Part<Leaf>>,
    twice: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum HolderCommand {
    Heard,
    DropRight,
    AddRight,
}

impl Commands for HolderCommand {
    fn id(&self) -> &'static str {
        match self {
            HolderCommand::Heard => "holder.heard",
            HolderCommand::DropRight => "holder.drop-right",
            HolderCommand::AddRight => "holder.add-right",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Holder {
    type Command = HolderCommand;

    fn view(&self) -> Element<HolderCommand> {
        trace("view holder");
        let mut children = vec![
            part!(self.left)
                .on_command(|command| {
                    (*command == LeafCommand::Unpoke).then_some(HolderCommand::Heard)
                })
                .into_element(),
        ];
        children.extend(part!(self.right).map(IntoElement::into_element));
        if self.twice {
            children.push(part!(self.left).into_element());
        }
        boxed("split", children)
    }

    fn run(&mut self, command: HolderCommand, cx: &mut Cx<Holder>) {
        trace(format!("holder {}", command.id()));
        match command {
            HolderCommand::DropRight => self.right = None,
            HolderCommand::AddRight => {
                let late = Part::new(Leaf { name: "late" });
                cx.send(&late, LeafCommand::Poke);
                self.right = Some(late);
            }
            HolderCommand::Heard => {}
        }
    }
}

fn holder() -> Holder {
    Holder {
        left: Part::new(Leaf { name: "left" }),
        right: Some(Part::new(Leaf { name: "right" })),
        twice: false,
    }
}

#[test]
fn a_part_starts_before_its_first_view_and_its_holder_hears_its_commands() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(holder());
    runtime.run_until_idle();
    assert_eq!(
        take_trace(),
        ["view holder", "start left", "start right", "view left", "view right"]
    );
    let [left, right] = runtime.parts(window) else { panic!("two parts") };
    let (left, right) = (*left, *right);

    // A command in the left part rebuilds it and its holder, not the right.
    runtime.send(Address::Instance(left), Box::new(LeafCommand::Poke), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["leaf.poke left", "view holder", "view left"]);
    assert!(!runtime.needs_view(right));

    // The holder hears the part's command it listens for, after the part.
    runtime.send(Address::Instance(left), Box::new(LeafCommand::Unpoke), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(
        take_trace(),
        ["leaf.unpoke left", "holder holder.heard", "view holder", "view left", "view right"]
    );
}

#[test]
fn a_window_s_file_keeps_no_more_marks_for_its_parts_than_one_component_would() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(holder());
    runtime.run_until_idle();
    for part in runtime.parts(window).to_vec() {
        for _ in 0..10 {
            let client = Origin::client("Terminal");
            runtime.send(Address::Instance(part), Box::new(LeafCommand::Poke), client);
            runtime.run_until_idle();
        }
    }
    let part = runtime.parts(window)[0];
    let of_part = runtime.marks_on(Address::Instance(part)).len();
    assert_eq!(runtime.window_marks(window).len(), of_part);
}

#[test]
fn a_dropped_part_ends_and_its_steps_and_commands_go_with_it() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(holder());
    runtime.run_until_idle();
    let right = runtime.parts(window)[1];
    runtime.send(Address::Instance(right), Box::new(LeafCommand::Poke), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(runtime.history_len(), 1);
    take_trace();

    runtime.send(Address::Instance(window), Box::new(HolderCommand::DropRight), Origin::Person);
    runtime.send(Address::Instance(right), Box::new(LeafCommand::Poke), Origin::Person);
    runtime.run_until_idle();
    assert!(!runtime.is_alive(right));
    assert_eq!(runtime.history_len(), 0, "the ended part's step left the history");
    assert_eq!(take_trace(), ["holder holder.drop-right", "view holder", "view left"]);
    let lines = crate::log::take();
    assert!(lines.iter().any(|line| line.contains("has ended")), "{lines:?}");
}

#[test]
#[should_panic(expected = "shows twice in the view of")]
fn a_part_shown_twice_is_a_bug() {
    let mut runtime = Runtime::for_test(NOW);
    let _window = runtime.open_root(Holder { twice: true, ..holder() });
    runtime.run_until_idle();
}

#[test]
fn closing_a_window_ends_its_parts() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(holder());
    runtime.run_until_idle();
    let parts = runtime.parts(window).to_vec();
    runtime.close_root(window);
    assert!(parts.iter().all(|part| !runtime.is_alive(*part)));
}

// Hidden windows.

#[test]
fn a_hidden_window_hears_its_changes_merged_when_it_shows() {
    let (mut runtime, library) = notes_app();
    let window = runtime.open_root(NotesWindow::new(library.clone()));
    runtime.run_until_idle();
    runtime.set_hidden(window, true);
    take_trace();
    for id in [1, 2, 1] {
        runtime.send(
            to_model(&library),
            Box::new(NoteCommand::Add(id, "x".into())),
            Origin::Person,
        );
    }
    runtime.run_until_idle();
    assert_eq!(
        take_trace(),
        ["library note.add from Person"; 3],
        "no view and no change while hidden"
    );

    runtime.set_hidden(window, false);
    runtime.run_until_idle();
    assert_eq!(
        take_trace(),
        [
            "window window.changed from Person",
            "changed [1, 2] all false own false undo false",
            "view of 2 notes"
        ]
    );
}

#[test]
fn a_hidden_window_hears_its_changes_before_a_command_reaches_it() {
    let (mut runtime, library) = notes_app();
    let window = runtime.open_root(NotesWindow::new(library.clone()));
    runtime.run_until_idle();
    runtime.set_hidden(window, true);
    runtime.send(to_model(&library), Box::new(NoteCommand::Add(3, "x".into())), Origin::Person);
    runtime.run_until_idle();
    take_trace();
    runtime.send(Address::Instance(window), Box::new(WindowCommand::Done(Ok(()))), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(
        take_trace(),
        [
            "window window.changed from Person",
            "changed [3] all false own false undo false",
            "window window.done from Person",
            "done Ok(())",
        ]
    );
}

// Views that would be described again for nothing.

/// Shows how many notes there are, and their names too if it `names` them.
struct Counter {
    library: Shared<Library>,
    names: bool,
}

impl Component for Counter {
    type Command = WindowCommand;

    fn view(&self) -> Element<WindowCommand> {
        let library = self.library.get_by(|library| library.notes.len());
        let names = self.names.then(|| self.library.get().notes.len());
        trace(format!("view of {} notes, {names:?} by name", library.notes.len()));
        boxed("list", Vec::new()).id("notes")
    }

    fn run(&mut self, command: WindowCommand, cx: &mut Cx<Counter>) {
        match command {
            WindowCommand::Later => cx.keep_view(),
            WindowCommand::Add(_) => {
                cx.keep_view();
                cx.focus("notes");
            }
            _ => {}
        }
    }

    fn subscriptions(&self) -> Subscriptions<WindowCommand> {
        trace("subscriptions");
        Subscriptions::none()
    }
}

/// What the views do after `command` of the library.
fn after(runtime: &mut Runtime, library: &Shared<Library>, command: NoteCommand) -> Vec<String> {
    take_trace();
    runtime.send(to_model(library), Box::new(command), Origin::Person);
    runtime.run_until_idle();
    let mut trace = take_trace();
    trace.retain(|line| line.starts_with("view"));
    trace
}

#[test]
fn a_view_that_reads_one_thing_of_a_model_is_described_again_when_that_changes() {
    let (mut runtime, library) = notes_app();
    runtime.open_root(Counter { library: library.clone(), names: false });
    runtime.run_until_idle();
    let add = |id| NoteCommand::Add(id, "a".into());
    assert_eq!(after(&mut runtime, &library, add(1)), ["view of 1 notes, None by name"]);
    let rename = || NoteCommand::Rename(1, "b".into());
    assert_eq!(after(&mut runtime, &library, rename()), [""; 0]);
    // The view that stayed goes by what it showed.
    assert_eq!(after(&mut runtime, &library, add(2)), ["view of 2 notes, None by name"]);

    // One that reads all of it as well follows each change.
    runtime.open_root(Counter { library: library.clone(), names: true });
    runtime.run_until_idle();
    assert_eq!(after(&mut runtime, &library, rename()), ["view of 2 notes, Some(2) by name"]);
}

#[test]
fn a_command_that_changed_nothing_to_be_seen_keeps_the_view() {
    let (mut runtime, library) = notes_app();
    let window = runtime.open_root(Counter { library, names: false });
    runtime.run_until_idle();
    let mut after = |command| {
        take_trace();
        runtime.send(Address::Instance(window), Box::new(command), Origin::Person);
        runtime.run_until_idle();
        take_trace()
    };
    let view = "view of 0 notes, None by name";
    assert_eq!(after(WindowCommand::Done(Ok(()))), [view, "subscriptions"]);
    assert_eq!(after(WindowCommand::Later), ["subscriptions"], "they may be others all the same");
    // The focus goes to an element of the view that comes.
    assert_eq!(after(WindowCommand::Add(1)), [view, "subscriptions"]);
}

// Models made more than once, and offers.

struct Editor {
    draft: Shared<Library>,
}

impl Component for Editor {
    type Command = WindowCommand;

    fn view(&self) -> Element<WindowCommand> {
        boxed("editor", vec![Element::empty().offer(NoteCommand::Save)]).model(&self.draft)
    }

    fn run(&mut self, command: WindowCommand, _: &mut Cx<Editor>) {
        if let WindowCommand::Add(id) = command {
            let mut notes = BTreeMap::new();
            notes.insert(id, String::new());
            self.draft = Shared::new(Library { notes });
        }
    }

    fn subscriptions(&self) -> Subscriptions<WindowCommand> {
        Subscriptions::none().add(changes(&self.draft, WindowCommand::Later))
    }
}

#[test]
fn a_model_made_in_run_starts_and_ends_with_its_handles() {
    let mut runtime = Runtime::for_test(NOW);
    let editor = runtime.open_root(Editor { draft: Shared::new(Library::default()) });
    runtime.run_until_idle();
    let first = match runtime.offers(editor) {
        [offer] => offer.to,
        offers => panic!("one offer, not {}", offers.len()),
    };
    runtime.send(Address::Instance(editor), Box::new(WindowCommand::Add(1)), Origin::Person);
    runtime.run_until_idle();
    let second = runtime.offers(editor)[0].to;
    assert_ne!(first, second, "the offer follows the editor's new draft");
    let Address::Model(first) = first else { panic!("a model") };
    assert!(runtime.model(first).is_none(), "the first draft ended with its last handle");
    runtime.send(second, Box::new(NoteCommand::Save), Origin::Person);
    runtime.send(Address::Model(first), Box::new(NoteCommand::Save), Origin::Person);
    runtime.run_until_idle();
    let lines = crate::log::take();
    assert!(
        lines.iter().any(|line| line.contains("the model it was sent to has ended")),
        "{lines:?}"
    );
}

#[test]
fn a_model_command_in_a_view_goes_to_the_app_s_one_model() {
    let (mut runtime, library) = notes_app();
    let window = runtime.open_root(NotesWindow::new(library.clone()));
    runtime.run_until_idle();
    assert_eq!(runtime.offers(window)[0].to, to_model(&library));
    assert_eq!(runtime.offers(window)[0].name, Some(crate::key::ElementKey::new("notes")));
}

#[test]
#[should_panic(expected = "but the app has none and no `.model(&handle)` around it names one")]
fn a_model_command_with_nowhere_to_go_is_a_bug() {
    struct Lost;
    impl Component for Lost {
        type Command = WindowCommand;
        fn view(&self) -> Element<WindowCommand> {
            Element::empty().offer(NoteCommand::Save)
        }
        fn run(&mut self, _: WindowCommand, _: &mut Cx<Lost>) {}
    }
    let mut runtime = Runtime::for_test(NOW);
    let _lost = runtime.open_root(Lost);
    runtime.run_until_idle();
}

#[test]
#[should_panic(expected = "add `.model(..)` or `.model_with(..)` for it")]
fn an_app_without_the_model_says_what_to_add() {
    let _runtime = Runtime::for_test(NOW);
    let _ = Shared::<Library>::of_app();
}

#[test]
#[should_panic(expected = "give it with `.model_with(|| ..)`")]
fn a_model_asked_for_before_the_app_runs_says_how_to_hold_one() {
    let _ = Shared::<Library>::of_app();
}

#[test]
fn focus_naming_nothing_is_logged() {
    struct Focuser;
    impl Component for Focuser {
        type Command = LeafCommand;
        fn view(&self) -> Element<LeafCommand> {
            Element::empty().id("title")
        }
        fn run(&mut self, _: LeafCommand, cx: &mut Cx<Focuser>) {
            cx.focus("title");
            cx.focus("body");
        }
    }
    let mut runtime = Runtime::for_test(NOW);
    let focuser = runtime.open_root(Focuser);
    runtime.run_until_idle();
    let _ = crate::log::take();
    runtime.send(Address::Instance(focuser), Box::new(LeafCommand::Poke), Origin::Person);
    runtime.run_until_idle();
    let lines = crate::log::take();
    assert_eq!(lines.iter().filter(|line| line.contains("names nothing")).count(), 1, "{lines:?}");
    assert!(lines.iter().any(|line| line.contains("focus(\"body\")")), "{lines:?}");
}

#[test]
fn ids_and_numbers_come_from_the_seeded_generator() {
    struct Drawer;
    impl Component for Drawer {
        type Command = LeafCommand;
        fn view(&self) -> Element<LeafCommand> {
            Element::empty()
        }
        fn run(&mut self, _: LeafCommand, cx: &mut Cx<Drawer>) {
            let id: u64 = cx.new_id();
            trace(format!("{id} {} {}", cx.random(), cx.now()));
        }
    }
    let draw = || {
        let mut runtime = Runtime::for_test(NOW);
        let drawer = runtime.open_root(Drawer);
        runtime.send(Address::Instance(drawer), Box::new(LeafCommand::Poke), Origin::Person);
        runtime.send(Address::Instance(drawer), Box::new(LeafCommand::Poke), Origin::Person);
        runtime.run_until_idle();
        take_trace()
    };
    let first = draw();
    assert_eq!(first, draw());
    assert_ne!(first[0], first[1]);
    assert!(first[0].ends_with(NOW));
}

// The review's cases: each failed before its fix.

#[test]
fn a_model_made_with_its_window_hears_commands_before_any_other_runs() {
    let mut runtime = Runtime::for_test(NOW);
    let editor = runtime.open_root(Editor { draft: Shared::new(Library::default()) });
    runtime.run_until_idle();
    take_trace();
    let draft = runtime.offers(editor)[0].to;
    runtime.send(draft, Box::new(NoteCommand::Add(1, "Draft".into())), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["library note.add from Person"]);
    let lines = crate::log::take();
    assert!(!lines.iter().any(|line| line.contains("has ended")), "{lines:?}");
}

#[test]
fn a_chain_that_failed_still_delivers_the_change_it_made() {
    struct Mixer {
        library: Shared<Library>,
    }
    impl Component for Mixer {
        type Command = WindowCommand;
        fn view(&self) -> Element<WindowCommand> {
            Element::empty()
        }
        fn run(&mut self, command: WindowCommand, cx: &mut Cx<Mixer>) {
            if let WindowCommand::Add(id) = command {
                let _ = cx.send(&self.library, NoteCommand::Add(id, "x".into()));
                let _ = cx.send(&self.library, NoteCommand::Mail(id));
            }
        }
    }
    let (mut runtime, library) = notes_app();
    runtime.open_root(NotesWindow::new(library.clone()));
    let mixer = runtime.open_root(Mixer { library });
    runtime.run_until_idle();
    take_trace();
    // The client declared no mail: the chain fails at the mail command,
    // after the add has changed the library.
    runtime.send(
        Address::Instance(mixer),
        Box::new(WindowCommand::Add(5)),
        Origin::client("Terminal"),
    );
    runtime.run_until_idle();
    let trace = take_trace();
    assert!(trace.contains(&"changed [5] all false own false undo false".to_owned()), "{trace:?}");
    assert!(!trace.iter().any(|line| line.starts_with("library note.mail")), "{trace:?}");
}

#[test]
fn a_named_key_meets_its_model_s_whole_marks() {
    let (mut runtime, library) = notes_app();
    runtime.send(to_model(&library), Box::new(NoteCommand::Add(9, "Mine".into())), Origin::Person);
    runtime.send(to_model(&library), Box::new(NoteCommand::Clear), Origin::client("Terminal"));
    runtime.send(to_model(&library), Box::new(NoteCommand::Add(9, "Again".into())), Origin::Person);
    let courier = runtime.open_root(Courier { library: library.clone() });
    runtime.run_until_idle();
    take_trace();
    runtime.send(Address::Instance(courier), Box::new(WindowCommand::Add(9)), Origin::App);
    runtime.run_until_idle();
    let trace = take_trace();
    assert!(trace.last().is_some_and(|line| line.starts_with("mailed Err")), "{trace:?}");
}

#[test]
fn an_app_chain_s_first_command_meets_its_target_s_marks() {
    let (mut runtime, library) = notes_app();
    runtime.send(
        to_model(&library),
        Box::new(NoteCommand::Add(9, "From Terminal".into())),
        Origin::client("Terminal"),
    );
    runtime.run_until_idle();
    take_trace();
    runtime.send(to_model(&library), Box::new(NoteCommand::Mail(9)), Origin::App);
    runtime.run_until_idle();
    assert_eq!(take_trace(), Vec::<String>::new(), "held for the card, which says no");
}

#[test]
fn a_client_s_chain_is_held_to_its_uses_and_meets_no_marks() {
    let (mut runtime, library) = notes_app();
    runtime.send(
        to_model(&library),
        Box::new(NoteCommand::Add(9, "From Terminal".into())),
        Origin::client("Terminal"),
    );
    runtime.run_until_idle();
    take_trace();
    // Another client's call that declares the mail it sends.
    runtime.send(to_model(&library), Box::new(NoteCommand::Mail(9)), Origin::client("Mail"));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["library note.mail from Client(\"Mail\")"]);
}

#[test]
fn a_command_sent_to_a_part_before_its_first_view_runs_once_it_shows() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(Holder {
        left: Part::new(Leaf { name: "left" }),
        right: None,
        twice: false,
    });
    runtime.run_until_idle();
    take_trace();
    runtime.send(Address::Instance(window), Box::new(HolderCommand::AddRight), Origin::Person);
    runtime.run_until_idle();
    let trace = take_trace();
    let start = trace.iter().position(|line| line == "start late");
    let poke = trace.iter().position(|line| line == "leaf.poke late");
    assert!(start.is_some() && poke > start, "{trace:?}");
}

#[test]
fn an_undo_s_forwarded_commands_say_they_are_an_undo() {
    // A component whose inverse forwards a change to the model.
    struct Clearer {
        library: Shared<Library>,
    }
    impl Component for Clearer {
        type Command = WindowCommand;
        fn view(&self) -> Element<WindowCommand> {
            Element::empty()
        }
        fn run(&mut self, command: WindowCommand, cx: &mut Cx<Clearer>) {
            match command {
                WindowCommand::Add(_) => cx.undo(WindowCommand::Later),
                WindowCommand::Later => {
                    let _ = cx.send(&self.library, NoteCommand::Clear);
                }
                _ => {}
            }
        }
    }
    let (mut runtime, library) = notes_app();
    runtime.open_root(NotesWindow::new(library.clone()));
    let clearer = runtime.open_root(Clearer { library });
    runtime.run_until_idle();
    runtime.send(Address::Instance(clearer), Box::new(WindowCommand::Add(4)), Origin::Person);
    runtime.run_until_idle();
    take_trace();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.run_until_idle();
    let trace = take_trace();
    assert!(
        trace
            .iter()
            .any(|line| line.starts_with("changed [] all true") && line.ends_with("undo true")),
        "{trace:?}"
    );
}

/// What a text control's edits send in [`text_runs`]: a letter typed and
/// its inverse, as an editor's splices; or the whole text, as a field
/// sends it.
#[derive(Clone, Debug, PartialEq)]
enum TypeCommand {
    Type(char),
    Untype(char),
    Set(String),
    /// Looks something up in a task, whose result, `Looked`, records
    /// nothing.
    Look,
    Looked,
}

impl Commands for TypeCommand {
    fn id(&self) -> &'static str {
        match self {
            TypeCommand::Type(_) => "type.type",
            TypeCommand::Untype(_) => "type.untype",
            TypeCommand::Set(_) => "type.set",
            TypeCommand::Look => "type.look",
            TypeCommand::Looked => "type.looked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

/// A window whose text a stand-in text control types into.
#[derive(Default)]
struct Typist {
    /// The text a field's whole values set.
    text: String,
}

impl Component for Typist {
    type Command = TypeCommand;

    fn view(&self) -> Element<TypeCommand> {
        boxed("field", Vec::new())
    }

    fn run(&mut self, command: TypeCommand, cx: &mut Cx<Typist>) {
        trace(format!("{command:?}"));
        match command {
            TypeCommand::Type(letter) => cx.undo(TypeCommand::Untype(letter)),
            TypeCommand::Untype(letter) => cx.undo(TypeCommand::Type(letter)),
            TypeCommand::Set(text) => {
                let before = std::mem::replace(&mut self.text, text);
                cx.undo(TypeCommand::Set(before));
            }
            TypeCommand::Look => {
                cx.spawn(async {}, |()| TypeCommand::Looked);
            }
            TypeCommand::Looked => {}
        }
    }
}

/// A runtime showing a `Typist`, and a way to send it `command`, which a
/// text control sent from the control numbered `control`, and which the
/// editing core says begins a step or not. A `Set` carries the whole
/// text; the others are splices.
fn text_runs() -> (Runtime, impl Fn(&mut Runtime, TypeCommand, u64, bool)) {
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Typist::default());
    runtime.run_until_idle();
    let view = runtime.take_window_view(root).expect("the window was viewed");
    let send =
        move |runtime: &mut Runtime, command: TypeCommand, control: u64, starts_new_step: bool| {
            let whole = matches!(command, TypeCommand::Set(_));
            let act = Act::new(Rc::new(command), Route::Own);
            let mark = RunMark { kind: EditKind::Typing, starts_new_step, whole };
            let edit_by = Some(EditBy::Text { control, mark });
            runtime.send_act_by(root, &view, &[], &act, Origin::Person, edit_by);
            runtime.run_until_idle();
        };
    (runtime, send)
}

#[test]
fn a_text_controls_edits_merge_into_one_step_that_undo_takes_back_last_first() {
    let (mut runtime, send) = text_runs();
    send(&mut runtime, TypeCommand::Type('a'), 1, true);
    send(&mut runtime, TypeCommand::Type('b'), 1, false);
    send(&mut runtime, TypeCommand::Type('c'), 1, false);
    assert_eq!(runtime.history_len(), 1);
    let steps = runtime.steps(None, false);
    assert_eq!(steps.iter().map(|step| step.edit).collect::<Vec<_>>(), [Some(EditKind::Typing)]);
    take_trace();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Untype('c')", "Untype('b')", "Untype('a')"]);
    assert!(matches!(runtime.redo(None), Undone::Ran));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Type('a')", "Type('b')", "Type('c')"]);
}

#[test]
fn a_fields_run_keeps_only_its_first_inverse_which_undoes_all_of_it() {
    let (mut runtime, send) = text_runs();
    for (text, starts) in [("a", true), ("ab", false), ("abc", false)] {
        send(&mut runtime, TypeCommand::Set(text.to_owned()), 1, starts);
    }
    assert_eq!(runtime.history_len(), 1);
    assert_eq!(runtime.history.back().map(|step| step.inverses.len()), Some(1));
    take_trace();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Set(\"\")"]);
    assert!(matches!(runtime.redo(None), Undone::Ran));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Set(\"abc\")"]);
}

#[test]
fn a_fields_run_that_ends_where_it_began_leaves_no_step() {
    let (mut runtime, send) = text_runs();
    send(&mut runtime, TypeCommand::Set("a".to_owned()), 1, true);
    send(&mut runtime, TypeCommand::Set(String::new()), 1, false);
    assert_eq!(runtime.history_len(), 0);
}

#[test]
fn a_text_edit_the_core_says_begins_a_step_ends_the_run() {
    let (mut runtime, send) = text_runs();
    send(&mut runtime, TypeCommand::Type('a'), 1, true);
    send(&mut runtime, TypeCommand::Type('b'), 1, true);
    assert_eq!(runtime.history_len(), 2);
}

#[test]
fn another_controls_text_edit_is_a_step_of_its_own_though_the_core_runs_it_on() {
    let (mut runtime, send) = text_runs();
    send(&mut runtime, TypeCommand::Type('a'), 1, true);
    send(&mut runtime, TypeCommand::Type('b'), 2, false);
    assert_eq!(runtime.history_len(), 2);
    send(&mut runtime, TypeCommand::Type('c'), 2, false);
    assert_eq!(runtime.history_len(), 2);
}

#[test]
fn work_that_records_nothing_ends_no_run_of_typing() {
    let (mut runtime, send) = text_runs();
    send(&mut runtime, TypeCommand::Type('a'), 1, true);
    send(&mut runtime, TypeCommand::Look, 2, true);
    send(&mut runtime, TypeCommand::Type('b'), 1, false);
    runtime.settle();
    assert_eq!(runtime.history_len(), 1);
    take_trace();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Untype('b')", "Untype('a')"]);
}

/// A holder that shows its leaf or not, and names it while it is hidden.
struct Folding {
    leaf: Part<Leaf>,
    shown: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum FoldCommand {
    Show(bool),
    Name(&'static str),
}

impl Commands for FoldCommand {
    fn id(&self) -> &'static str {
        "fold.any"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Folding {
    type Command = FoldCommand;

    fn view(&self) -> Element<FoldCommand> {
        boxed("fold", self.shown.then(|| part!(self.leaf).into_element()).into_iter().collect())
    }

    fn run(&mut self, command: FoldCommand, _cx: &mut Cx<Folding>) {
        match command {
            FoldCommand::Show(shown) => self.shown = shown,
            FoldCommand::Name(name) => self.leaf.name = name,
        }
    }
}

#[test]
fn a_part_shown_again_shows_what_its_holder_set_while_it_was_hidden() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(Folding { leaf: Part::new(Leaf { name: "old" }), shown: true });
    runtime.run_until_idle();
    take_trace();
    for command in [FoldCommand::Show(false), FoldCommand::Name("new"), FoldCommand::Show(true)] {
        runtime.send(Address::Instance(window), Box::new(command), Origin::Person);
        runtime.run_until_idle();
    }
    let trace = take_trace();
    assert!(trace.iter().any(|line| line == "view new"), "{trace:?}");
}

/// A model that makes a model and follows it.
#[derive(Default)]
struct Shelf {
    draft: Option<Shared<Library>>,
}

#[derive(Clone, Debug, PartialEq)]
enum ShelfCommand {
    Make,
    Heard,
}

impl Commands for ShelfCommand {
    fn id(&self) -> &'static str {
        "shelf.any"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for ShelfCommand {
    type Model = Shelf;
}

impl Model for Shelf {
    type Command = ShelfCommand;

    fn run(&mut self, command: ShelfCommand, _: &mut ModelCx<Shelf>) {
        trace(format!("shelf {command:?}"));
        if command == ShelfCommand::Make {
            self.draft = Some(Shared::new(Library::default()));
        }
    }

    fn subscriptions(&self) -> Subscriptions<ShelfCommand> {
        match &self.draft {
            Some(draft) => Subscriptions::none().add(changes(draft, ShelfCommand::Heard)),
            None => Subscriptions::none(),
        }
    }
}

#[test]
fn a_model_hears_the_model_it_made_and_follows() {
    let mut runtime = App::new("org.dukovo.test").model(Shelf::default()).start(
        Box::new(|| NOW.parse().unwrap()),
        crate::rng::Rng::seeded(1),
        crate::app::Folders::nowhere(),
    );
    let shelf: Shared<Shelf> = Shared::of_app();
    runtime.send(Address::Model(shelf.id()), Box::new(ShelfCommand::Make), Origin::Person);
    runtime.run_until_idle();
    let draft = shelf.get().draft.as_ref().expect("made").id();
    runtime.send(
        Address::Model(draft),
        Box::new(NoteCommand::Add(1, "Draft".into())),
        Origin::Person,
    );
    runtime.run_until_idle();
    let trace = take_trace();
    assert!(trace.iter().any(|line| line == "shelf Heard"), "{trace:?}");
}

/// Notes whose title command is gone once the note is.
struct Titles {
    notes: BTreeMap<u64, String>,
}

#[derive(Clone, Debug, PartialEq)]
enum TitleCommand {
    Create(u64),
    Remove(u64),
    Restore(u64, String),
    Title(u64, String),
}

impl Commands for TitleCommand {
    fn id(&self) -> &'static str {
        match self {
            TitleCommand::Create(_) => "title.create",
            TitleCommand::Remove(_) => "title.remove",
            TitleCommand::Restore(..) => "title.restore",
            TitleCommand::Title(..) => "title.title",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Titles {
    type Command = TitleCommand;

    fn view(&self) -> Element<TitleCommand> {
        Element::empty()
    }

    fn run(&mut self, command: TitleCommand, cx: &mut Cx<Titles>) {
        match command {
            TitleCommand::Create(id) => {
                self.notes.insert(id, String::new());
                cx.undo(TitleCommand::Remove(id));
                cx.run_next(TitleCommand::Title(id, "Untitled".into()));
            }
            TitleCommand::Remove(id) => {
                if let Some(title) = self.notes.remove(&id) {
                    cx.undo(TitleCommand::Restore(id, title));
                }
            }
            TitleCommand::Restore(id, title) => {
                self.notes.insert(id, title);
                cx.undo(TitleCommand::Remove(id));
            }
            TitleCommand::Title(id, title) => {
                if let Some(kept) = self.notes.get_mut(&id) {
                    let before = std::mem::replace(kept, title);
                    cx.undo(TitleCommand::Title(id, before));
                }
            }
        }
    }

    fn command_state(&self, command: &TitleCommand) -> CommandState {
        match command {
            TitleCommand::Title(id, _) if !self.notes.contains_key(id) => {
                CommandState::gone(Text::verbatim("That note no longer exists"))
            }
            _ => CommandState::available(),
        }
    }
}

#[test]
fn redo_brings_back_a_step_whose_second_command_needs_its_first() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(Titles { notes: BTreeMap::new() });
    runtime.send(Address::Instance(window), Box::new(TitleCommand::Create(1)), Origin::Person);
    runtime.run_until_idle();
    assert!(matches!(runtime.undo(Some(window)), Undone::Ran));
    runtime.run_until_idle();
    assert!(matches!(runtime.redo(Some(window)), Undone::Ran), "the redo is dropped as gone");
}

/// Records inverses that do as they are told.
#[derive(Default)]
struct Steps {
    library: Option<Shared<Library>>,
    gone: Vec<u32>,
    busy: Vec<u32>,
    failing: Vec<u32>,
    /// Those that run `Break` after them.
    breaking: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
enum StepCommand {
    /// Records `Back` for 1, 2 and 3.
    Forth,
    Back(u32),
    /// Fails.
    Break,
    /// Lets every `Back` run from now on.
    Mend,
    Say(&'static str),
    /// Hears the library's change, and records its undo.
    Heard,
}

impl Commands for StepCommand {
    fn id(&self) -> &'static str {
        match self {
            StepCommand::Forth => "step.forth",
            StepCommand::Back(_) => "step.back",
            StepCommand::Break => "step.break",
            StepCommand::Mend => "step.mend",
            StepCommand::Say(_) => "step.say",
            StepCommand::Heard => "step.heard",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Steps {
    type Command = StepCommand;

    fn view(&self) -> Element<StepCommand> {
        Element::empty()
    }

    fn run(&mut self, command: StepCommand, cx: &mut Cx<Steps>) {
        trace(format!("{command:?}"));
        match command {
            StepCommand::Forth => (1..=3).for_each(|step| cx.undo(StepCommand::Back(step))),
            StepCommand::Back(step) if self.failing.contains(&step) => {
                cx.fail(Text::verbatim("It broke"));
            }
            StepCommand::Back(step) => {
                cx.undo(StepCommand::Forth);
                if self.breaking.contains(&step) {
                    cx.run_next(StepCommand::Break);
                }
            }
            StepCommand::Break => cx.fail(Text::verbatim("It broke")),
            StepCommand::Mend => *self = Steps::default(),
            StepCommand::Say(words) => cx.announce(Text::verbatim(words)),
            StepCommand::Heard => cx.undo(StepCommand::Back(9)),
        }
    }

    fn command_state(&self, command: &StepCommand) -> CommandState {
        match command {
            StepCommand::Back(step) if self.gone.contains(step) => {
                CommandState::gone(Text::verbatim("It left"))
            }
            StepCommand::Back(step) if self.busy.contains(step) => {
                CommandState::unavailable(Text::verbatim("It is busy"))
            }
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<StepCommand> {
        match &self.library {
            Some(library) => Subscriptions::none().add(changes(library, StepCommand::Heard)),
            None => Subscriptions::none(),
        }
    }
}

/// Runs `Forth` in a window of `steps` and undoes it. Gives what ran, and
/// how the undo fell short.
fn undone(steps: Steps) -> (Runtime, crate::ids::InstanceId, Vec<String>, Option<Undone>) {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(steps);
    runtime.send(Address::Instance(window), Box::new(StepCommand::Forth), Origin::Person);
    runtime.run_until_idle();
    take_trace();
    assert!(matches!(runtime.undo(Some(window)), Undone::Ran));
    runtime.run_until_idle();
    let short = runtime.take_fell_short();
    (runtime, window, take_trace(), short)
}

#[test]
fn an_undo_passes_over_an_inverse_that_is_gone_and_says_why() {
    let (runtime, window, ran, short) = undone(Steps { gone: vec![2], ..Steps::default() });
    assert_eq!(ran, ["Back(3)", "Back(1)"]);
    let Some(Undone::Gone { reason, .. }) = short else { panic!("nobody is told") };
    assert_eq!(reason, Text::verbatim("It left"));
    assert_eq!(runtime.history_len(), 0);
    assert_eq!(runtime.steps(Some(window), true).len(), 1, "what ran can be redone");
}

#[test]
fn an_undo_that_meets_an_inverse_it_cannot_run_yet_keeps_the_rest_for_the_next() {
    let (mut runtime, window, ran, short) = undone(Steps { busy: vec![2], ..Steps::default() });
    assert_eq!(ran, ["Back(3)"]);
    let Some(Undone::Refused(state)) = short else { panic!("nobody is told") };
    assert_eq!(state.reason(), Some(&Text::verbatim("It is busy")));
    assert!(!runtime.undo_state(Some(window), false).is_available(), "it is still busy");
    runtime.send(Address::Instance(window), Box::new(StepCommand::Mend), Origin::Person);
    runtime.run_until_idle();
    take_trace();
    assert!(matches!(runtime.undo(Some(window)), Undone::Ran));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Back(2)", "Back(1)"]);
    assert!(runtime.take_fell_short().is_none());
}

#[test]
fn an_undo_whose_inverse_fails_drops_that_one_and_keeps_the_rest() {
    let (mut runtime, window, ran, short) = undone(Steps { failing: vec![2], ..Steps::default() });
    assert_eq!(ran, ["Back(3)", "Back(2)"]);
    let Some(Undone::Refused(state)) = short else { panic!("nobody is told") };
    assert_eq!(state.reason(), Some(&Text::verbatim("It broke")));
    assert!(matches!(runtime.undo(Some(window)), Undone::Ran));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Back(1)"]);
    assert_eq!(runtime.history_len(), 0);
}

#[test]
fn what_an_inverse_runs_next_may_fail_and_the_inverses_kept_stay() {
    let steps = Steps { breaking: vec![3], busy: vec![2], ..Steps::default() };
    let (mut runtime, window, ran, short) = undone(steps);
    assert_eq!(ran, ["Back(3)", "Break"]);
    let Some(Undone::Refused(state)) = short else { panic!("nobody is told") };
    assert_eq!(state.reason(), Some(&Text::verbatim("It is busy")));
    runtime.send(Address::Instance(window), Box::new(StepCommand::Mend), Origin::Person);
    runtime.run_until_idle();
    take_trace();
    assert!(matches!(runtime.undo(Some(window)), Undone::Ran));
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Back(2)", "Back(1)"]);
}

#[test]
fn an_undo_whose_inverses_all_ran_is_whole_though_what_one_runs_next_fails() {
    let (runtime, window, ran, short) = undone(Steps { breaking: vec![2], ..Steps::default() });
    assert_eq!(ran, ["Back(3)", "Back(2)", "Back(1)", "Break"]);
    assert!(short.is_none(), "{:?}", short.map(|_| "the person is told it fell short"));
    assert_eq!(runtime.steps(Some(window), true).len(), 1, "it can be redone");
}

#[test]
fn a_window_s_history_gives_up_its_oldest_steps() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(Steps::default());
    let other = runtime.open_root(Steps::default());
    runtime.send(Address::Instance(other), Box::new(StepCommand::Forth), Origin::Person);
    for _ in 0..super::MOST_STEPS + 5 {
        runtime.send(Address::Instance(window), Box::new(StepCommand::Forth), Origin::Person);
    }
    runtime.run_until_idle();
    assert_eq!(runtime.steps(Some(window), false).len(), super::MOST_STEPS);
    assert_eq!(runtime.steps(Some(other), false).len(), 1, "another window's stay");
}

#[test]
fn a_hidden_window_says_only_the_last_of_what_it_announced() {
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(Steps::default());
    runtime.set_hidden(window, true);
    for words in ["one", "two", "three"] {
        let say = Box::new(StepCommand::Say(words));
        runtime.send(Address::Instance(window), say, Origin::Person);
        runtime.run_until_idle();
    }
    assert!(runtime.take_announcements(window).is_empty());
    runtime.set_hidden(window, false);
    runtime.run_until_idle();
    assert_eq!(runtime.take_announcements(window), [Text::verbatim("three")]);
}

#[test]
fn what_a_held_change_records_joins_the_step_that_changed_the_model() {
    let (mut runtime, library) = notes_app();
    let steps = Steps { library: Some(library.clone()), ..Steps::default() };
    let window = runtime.open_root(steps);
    runtime.run_until_idle();
    runtime.set_hidden(window, true);
    let add = |id| Box::new(NoteCommand::Add(id, "x".into()));
    runtime.send(to_model(&library), add(1), Origin::Person);
    runtime.run_until_idle();
    // The held change runs before the command that reaches the window, and
    // that command's own step is apart from it.
    runtime.send(Address::Instance(window), Box::new(StepCommand::Forth), Origin::Person);
    runtime.run_until_idle();
    assert_eq!(runtime.history_len(), 2);
    take_trace();
    for ran in
        [&["Back(3)", "Back(2)", "Back(1)"][..], &["Back(9)", "library note.remove from Person"]]
    {
        assert!(matches!(runtime.undo(None), Undone::Ran));
        runtime.run_until_idle();
        assert_eq!(take_trace(), ran);
    }
}

#[test]
fn a_command_whose_part_ended_before_it_ran_answers_its_sender() {
    struct Asker {
        leaf: Option<Part<Leaf>>,
    }
    impl Component for Asker {
        type Command = WindowCommand;
        fn view(&self) -> Element<WindowCommand> {
            boxed("asker", part!(self.leaf).map(IntoElement::into_element).into_iter().collect())
        }
        fn run(&mut self, command: WindowCommand, cx: &mut Cx<Asker>) {
            match command {
                WindowCommand::Done(done) => trace(format!("done {done:?}")),
                _ => {
                    // The part that shows, then one no view ever showed.
                    let leaves = [self.leaf.take(), Some(Part::new(Leaf { name: "new" }))];
                    for leaf in leaves.into_iter().flatten() {
                        cx.send(&leaf, LeafCommand::Poke).then(WindowCommand::Done);
                    }
                }
            }
        }
    }
    let mut runtime = Runtime::for_test(NOW);
    let window = runtime.open_root(Asker { leaf: Some(Part::new(Leaf { name: "leaf" })) });
    runtime.run_until_idle();
    take_trace();
    runtime.send(Address::Instance(window), Box::new(WindowCommand::Later), Origin::Person);
    runtime.run_until_idle();
    let unanswered = format!("done Err({:?})", crate::text::no_answer());
    assert_eq!(take_trace(), [unanswered.clone(), unanswered]);
}

#[test]
fn a_day_ends_at_one_moment_however_often_it_is_asked_for() {
    let mut now: DateTime = NOW.parse().unwrap();
    let clock = move || {
        now = now.checked_add(Duration::from_micros(7)).unwrap();
        now
    };
    let mut runtime = Runtime::new(Box::new(clock), Rng::seeded(1), Folders::nowhere());
    // The host sets its alarm anew for every other moment.
    assert_eq!(runtime.wakes_at(), runtime.wakes_at());
}
