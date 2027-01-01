// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Recordings: an app that takes in all there is to take in is brought to
//! the same state again by what was written down, and says so where it
//! cannot be.

mod hostile;
mod next;
mod past;

use std::cell::Cell;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_core::Stream;
use serde::{Deserialize, Serialize, Serializer};

use super::{Ending, TestApp};
use crate::access::Role;
use crate::element::IntoElement;
use crate::layout::{Length, Vector, scroll};
use crate::{
    App, Commands, Component, Cx, DateTime, Element, FileRef, FileRequest, Model, ModelCx, Opened,
    PermissionRequest, PermissionState, Recording, Restore, Secret, Shared, Stored, Subscriptions,
    Text, col, every, password_field, subscription, subscriptions, text, text_field,
};

thread_local! {
    /// Whether the app reads something by itself, and not through `cx`.
    static SLIPS: Cell<bool> = const { Cell::new(false) };
    /// For how long another program has the processor each time an entry is
    /// written down.
    static WAITS: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// The app's own type, which goes into a recording as serde writes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    id: u64,
    #[serde(serialize_with = "after_a_wait")]
    what: String,
    at: DateTime,
}

fn after_a_wait<S: Serializer>(what: &str, to: S) -> Result<S::Ok, S::Error> {
    std::thread::sleep(WAITS.get());
    to.serialize_str(what)
}

/// What reading the entries may fail with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Unread {
    Empty { looked: u32 },
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "ledger")]
struct Ledger {
    entries: Vec<Entry>,
}

#[derive(Commands)]
#[commands(model = Ledger, prefix = "recorded-ledger")]
enum LedgerCommand {
    #[command(internal)]
    Add { what: String },
    #[command(internal)]
    Remove(u64),
    #[command(internal)]
    Put(Entry),
}

impl Model for Ledger {
    type Command = LedgerCommand;

    fn run(&mut self, command: LedgerCommand, cx: &mut ModelCx<Ledger>) {
        match command {
            LedgerCommand::Add { what } => {
                let entry = Entry { id: cx.new_id(), what, at: cx.now() };
                cx.undo(LedgerCommand::Remove(entry.id));
                self.entries.push(entry);
            }
            LedgerCommand::Remove(id) => {
                if let Some(at) = self.entries.iter().position(|entry| entry.id == id) {
                    cx.undo(LedgerCommand::Put(self.entries.remove(at)));
                }
            }
            LedgerCommand::Put(entry) => {
                cx.undo(LedgerCommand::Remove(entry.id));
                self.entries.push(entry);
            }
        }
    }
}

/// A window that takes in all there is to take in.
#[derive(Debug, Default, Clone, PartialEq, Stored)]
struct Seen {
    name: String,
    typed: String,
    ticks: u32,
    heard: Vec<String>,
    told: Vec<String>,
}

struct Desk {
    seen: Seen,
    ledger: Shared<Ledger>,
    looking: bool,
}

#[derive(Commands)]
#[commands(prefix = "recorded-desk")]
enum DeskCommand {
    #[command(internal)]
    Type(String),
    #[command(internal)]
    Add,
    #[command(internal)]
    Load { fails: bool },
    #[command(internal)]
    Loaded(Result<Vec<Entry>, Unread>),
    #[command(internal)]
    Look(bool),
    #[command(internal)]
    Tick(DateTime),
    #[command(internal)]
    Heard(String),
    #[command(internal)]
    Choose,
    #[command(internal)]
    Chosen(Option<FileRef>),
    #[command(internal)]
    Locate,
    #[command(internal)]
    Located(PermissionState),
    #[command(internal)]
    Pick,
    #[command(internal)]
    Picked(Option<String>),
    #[command(internal)]
    Tell(Secret),
    #[command(internal)]
    Another(String),
    #[command(internal)]
    Leave,
    #[command(internal)]
    Draw,
}

/// A stream that gives nothing by itself.
struct Silent;

impl Stream for Silent {
    type Item = String;

    fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<String>> {
        Poll::Pending
    }
}

impl Desk {
    fn new(name: &str) -> Desk {
        let seen = Seen { name: name.to_owned(), ..Seen::default() };
        Desk { seen, ledger: Shared::of_app(), looking: false }
    }

    #[expect(clippy::needless_pass_by_value, reason = "an app is handed each file")]
    fn file(file: FileRef) -> Desk {
        Desk::new(&format!("of {}", file.name()))
    }

    /// The one desk of two files that come at once.
    fn together(opened: &Opened) -> Option<Desk> {
        let [one, other] = opened.files() else { return None };
        Some(Desk::new(&format!("of {} and {}", one.name(), other.name())))
    }
}

impl Component for Desk {
    type Command = DeskCommand;

    fn view(&self) -> Element<DeskCommand> {
        let ledger = self.ledger.get().clone();
        col![
            text(Text::data(&format!("{:?} {ledger:?}", self.seen))),
            text_field(&self.seen.typed, DeskCommand::Type)
                .accessible_name(Text::verbatim("Note"))
                .id("note"),
        ]
        .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<DeskCommand> {
        subscriptions![
            self.looking.then(|| every(Duration::from_secs(1), DeskCommand::Tick)),
            self.looking
                .then(|| { subscription::stream("prices", || Silent).map(DeskCommand::Heard) }),
        ]
    }

    fn run(&mut self, command: DeskCommand, cx: &mut Cx<Desk>) {
        let told = &mut self.seen.told;
        match command {
            DeskCommand::Type(typed) => {
                cx.undo(DeskCommand::Type(std::mem::replace(&mut self.seen.typed, typed)));
            }
            DeskCommand::Add => {
                let mut what = std::mem::take(&mut self.seen.typed);
                if SLIPS.get() {
                    what.push_str("by itself");
                }
                cx.send(&self.ledger, LedgerCommand::Add { what });
            }
            DeskCommand::Load { fails } => {
                let entry = Entry { id: 7, what: "read".to_owned(), at: cx.now() };
                let read =
                    move || if fails { Err(Unread::Empty { looked: 3 }) } else { Ok(vec![entry]) };
                cx.spawn_blocking(read, DeskCommand::Loaded).latest("entries");
            }
            DeskCommand::Loaded(entries) => told.push(format!("{entries:?}")),
            DeskCommand::Look(looking) => self.looking = looking,
            DeskCommand::Tick(at) => {
                self.seen.ticks += 1;
                told.push(format!("{at}"));
            }
            DeskCommand::Heard(what) => self.seen.heard.push(what),
            DeskCommand::Choose => cx.choose_file(FileRequest::open(), DeskCommand::Chosen),
            DeskCommand::Chosen(file) => {
                told.push(format!("{:?}", file.map(|file| file.name())));
            }
            DeskCommand::Locate => cx.request_permission(
                PermissionRequest::location().reason(Text::verbatim("To know where.")),
                DeskCommand::Located,
            ),
            DeskCommand::Located(state) => told.push(format!("{state:?}")),
            DeskCommand::Pick => cx.pick_emoji(DeskCommand::Picked),
            DeskCommand::Picked(emoji) => told.push(format!("{emoji:?}")),
            DeskCommand::Tell(secret) => told.push(format!("{}", secret.expose_secret().len())),
            DeskCommand::Another(name) => {
                cx.open_window(Desk::new(&name));
            }
            DeskCommand::Leave => cx.close_window(),
            DeskCommand::Draw => told.push(format!("{}", cx.random())),
        }
    }
}

impl Restore for Desk {
    type Saved = Seen;

    fn name(&self) -> String {
        self.seen.name.clone()
    }

    fn save(&self) -> Seen {
        self.seen.clone()
    }

    fn restore(saved: Seen) -> Desk {
        Desk { seen: saved, ledger: Shared::of_app(), looking: false }
    }
}

fn ledger() -> App {
    App::new("org.example.ledger")
        .stored::<Ledger>()
        .window(|| Desk::new("first"))
        .opens_files(Desk::file)
        .opens_together(Desk::together)
        .restores::<Desk>()
}

/// What each window shows of the app's state.
fn state(app: &mut TestApp) -> Vec<String> {
    (0..app.windows())
        .map(|n| {
            let _ = app.window(n);
            app.find_containing(Role::Label, "Seen {").text()
        })
        .collect()
}

/// `recording`, written to a file and read again.
fn saved(recording: &Recording) -> Recording {
    edited(recording, |text| text)
}

/// `recording`, written to a file, which `edit` changes, and read again.
fn edited(recording: &Recording, edit: impl Fn(String) -> String) -> Recording {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("dukui-recording-{}-{number}.jsonl", std::process::id());
    let path = std::env::temp_dir().join(name);
    recording.save(&path).unwrap();
    std::fs::write(&path, edit(std::fs::read_to_string(&path).unwrap())).unwrap();
    let read = Recording::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    read
}

/// Plays what `app` recorded in another, which must stand as `app` does.
/// That one goes on from there, since a thread has one app at a time.
#[track_caller]
fn plays_as_it_was(mut app: TestApp) -> TestApp {
    let stood = state(&mut app);
    // The one that plays a recording has it as its own past.
    for _ in 0..2 {
        let recording = saved(&app.recording());
        drop(app);
        app = TestApp::new(ledger());
        let played = app.replay(&recording);
        assert!(played.is_whole(), "{played}");
        assert_eq!(state(&mut app), stood);
    }
    app
}

#[test]
fn what_the_person_does_is_done_again() {
    let mut app = TestApp::new(ledger());
    app.click(Role::TextField, "Note");
    app.type_text("Rent");
    app.run(DeskCommand::Add);
    app.advance(Duration::from_secs(40));
    app.type_text("Food");
    app.run(DeskCommand::Add);
    app.press("Ctrl+Z");
    app.run(DeskCommand::Draw);
    app.type_text("Taxi");
    app.press("Ctrl+Z");
    app.press("Ctrl+Shift+Z");
    let recording = app.recording();

    // It goes on as the first would: the same IDs and the same undo.
    let goes_on = |mut app: TestApp| {
        let undone = app.undo_names();
        app.run(DeskCommand::Add);
        app.run(DeskCommand::Draw);
        app.press("Ctrl+Z");
        (undone, state(&mut app))
    };
    let first = goes_on(app);
    let mut again = TestApp::new(ledger());
    assert!(again.replay(&recording).is_whole());
    assert_eq!(goes_on(again), first);
}

#[test]
fn what_tasks_timers_and_streams_brought_comes_again() {
    let mut app = TestApp::new(ledger());
    app.stream("prices");
    app.run(DeskCommand::Load { fails: false });
    app.settle();
    app.run(DeskCommand::Load { fails: true });
    app.settle();
    app.run(DeskCommand::Look(true));
    app.stream("prices").send("12".to_owned());
    app.advance(Duration::from_secs(3));
    app.stream("prices").send("13".to_owned());
    app.run(DeskCommand::Look(false));
    app.advance(Duration::from_secs(5));
    plays_as_it_was(app);
}

#[test]
fn what_was_asked_is_answered_again() {
    let mut app = TestApp::new(ledger());
    let folder = app.test_folder();
    let file = folder.file("Plan.txt", "a plan");
    app.set_home(folder.path());
    app.run(DeskCommand::Choose);
    app.answer_file_chooser([file.path()]);
    app.run(DeskCommand::Choose);
    app.cancel_file_chooser();
    app.run(DeskCommand::Locate);
    app.answer_permission(PermissionState::Denied);
    app.run(DeskCommand::Pick);
    app.answer_emoji_picker("\u{1f389}");
    let mut again = plays_as_it_was(app);
    assert_eq!(again.permission_question(), None);
}

#[test]
fn a_question_that_waits_waits_again() {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Locate);
    let mut again = plays_as_it_was(app);
    assert!(again.permission_question().is_some());
    again.answer_permission(PermissionState::Granted);
    assert!(state(&mut again)[0].contains("Granted"));
}

#[test]
fn windows_open_and_close_again() {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Another("second".to_owned()));
    app.run(DeskCommand::Another("third".to_owned()));
    let folder = app.test_folder();
    let [plan, notes] = ["Plan.txt", "Notes.txt"].map(|name| folder.file(name, "a plan"));
    app.open_files([&plan]);
    app.open_files([&plan, &notes]);
    assert!(state(&mut app)[4].contains("of Plan.txt and Notes.txt"));
    let _ = app.window(1);
    app.press("Ctrl+W");
    let _ = app.window(0);
    app.run(DeskCommand::Leave);
    app.press("Ctrl+Shift+N");
    app.run(DeskCommand::Draw);
    assert_eq!(app.windows(), 4, "{:?}", state(&mut app));
    plays_as_it_was(app);
}

#[test]
fn windows_of_the_last_run_and_stored_models_are_as_they_were() {
    let mut app = TestApp::new(ledger());
    app.click(Role::TextField, "Note");
    app.type_text("Rent");
    app.run(DeskCommand::Add);
    app.run(DeskCommand::Another("second".to_owned()));
    app.run(DeskCommand::Draw);
    let mut app = app.restarted(Ending::SignOut, ledger());
    assert_eq!(app.windows(), 2);
    app.run(DeskCommand::Add);
    let kept = app.stored::<Ledger>();
    assert_eq!(kept.entries.len(), 2);
    // It writes what the first left, though it read no file.
    assert_eq!(plays_as_it_was(app).stored::<Ledger>(), kept);
}

#[test]
fn what_another_program_wrote_in_a_stored_file_is_there_again() {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Add);
    let mut kept = app.stored::<Ledger>();
    kept.entries[0].what = "from a terminal".to_owned();
    crate::stored::write(&app.data_folder(), &kept).unwrap();
    app.go_and_come_back();
    app.run(DeskCommand::Add);
    kept = app.stored::<Ledger>();
    assert_eq!((kept.entries.len(), &*kept.entries[0].what), (2, "from a terminal"));
    assert_eq!(plays_as_it_was(app).stored::<Ledger>(), kept);
}

#[test]
fn a_task_that_had_not_ended_starts_once_the_recording_has() {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Load { fails: false });
    app.settle();
    // As if the app had been left before the task ended.
    let of_no_task = |line: &&str| !line.contains(r#"{"task":"#);
    let cut = |text: String| text.lines().filter(of_no_task).collect::<Vec<_>>().join("\n");
    let (cut, ended) = (edited(&app.recording(), cut), state(&mut app));
    drop(app);
    let mut again = TestApp::new(ledger());
    assert_eq!(again.replay(&cut).steps(), 1);
    again.settle();
    assert_eq!(state(&mut again), ended);
}

#[test]
fn a_secret_is_written_nowhere() {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Tell(Secret::new("hunter2")));
    let recording = saved(&app.recording());
    drop(app);
    let text = recording.text().unwrap();
    assert!(text.contains("recorded-desk.tell") && !text.contains("hunter2"), "{text}");
    let mut again = TestApp::new(ledger());
    assert_eq!(again.replay(&recording).steps(), 1);
}

/// A window that asks for a password.
#[derive(Default)]
struct SignIn {
    password: Secret,
    tried: usize,
}

#[derive(Commands)]
#[commands(prefix = "recorded-sign-in")]
enum SignInCommand {
    #[command(internal)]
    Password(Secret),
    #[command(internal)]
    Try,
}

impl Component for SignIn {
    type Command = SignInCommand;

    fn view(&self) -> Element<SignInCommand> {
        col![
            password_field(&self.password, SignInCommand::Password)
                .on_submit(SignInCommand::Try)
                .accessible_name(Text::verbatim("Password")),
            text(Text::data(&format!("tried {}", self.tried))),
        ]
        .into_element()
    }

    fn run(&mut self, command: SignInCommand, _: &mut Cx<SignIn>) {
        match command {
            SignInCommand::Password(password) => self.password = password,
            SignInCommand::Try => self.tried = self.password.expose_secret().len(),
        }
    }
}

#[test]
fn a_password_that_is_typed_is_written_nowhere() {
    let app = || TestApp::new(App::new("org.example.sign-in").window(SignIn::default));
    let mut first = app();
    first.click(Role::PasswordField, "Password");
    first.type_text("hunter2");
    first.press("Left");
    first.type_text("9");
    first.press("Enter");
    first.expect(Role::Label, "tried 8");
    let recording = saved(&first.recording());
    drop(first);
    // Neither the whole nor what any one key made of it.
    let text = recording.text().unwrap();
    assert!(text.contains("recorded-sign-in.password"), "{text}");
    for part in ["hunter", "hun", "r92", "\"h\""] {
        assert!(!text.contains(part), "{part} is in {text}");
    }
    let mut again = app();
    assert_eq!(again.replay(&recording).to_string(), "Kept all 9 steps");
    again.expect(Role::Label, "tried 0");
}

#[test]
fn a_recording_is_played_up_to_a_step() {
    let mut app = TestApp::new(ledger());
    let mut states = vec![state(&mut app)];
    for _ in 0..5 {
        app.run(DeskCommand::Draw);
        states.push(state(&mut app));
    }
    let recording = app.recording();
    drop(app);
    for (step, then) in states.iter().enumerate() {
        let mut again = TestApp::new(ledger());
        let played = again.replay_to(&recording, Some(step));
        assert_eq!((played.steps(), &state(&mut again)), (step, then));
    }
}

/// What playing an app's recording says, after `edit` changed it as if the
/// app were another now, and what the app shows then.
fn played_as(edit: impl Fn(String) -> String) -> (String, String) {
    let mut app = TestApp::new(ledger());
    app.run(DeskCommand::Draw);
    app.run(DeskCommand::Load { fails: true });
    app.settle();
    app.run(DeskCommand::Draw);
    let recording = edited(&app.recording(), edit);
    drop(app);
    let mut again = TestApp::new(ledger());
    let played = again.replay(&recording);
    assert!(!played.is_whole());
    (played.to_string(), state(&mut again).concat())
}

#[test]
fn a_command_that_changed_ends_the_playing_before_it() {
    let takes_more = played_as(|text| text.replace(r#"{"fails":true}"#, "{}"));
    assert_eq!(takes_more.0, "Kept up to step 1 of 4: `Load` takes one thing more");
    assert!(takes_more.1.contains("told: [\""), "the first is kept: {}", takes_more.1);

    let gone = played_as(|text| text.replace("recorded-desk.loaded", "recorded-desk.was-read"));
    assert_eq!(gone.0, "Kept up to step 2 of 4: there is no `WasRead` any more");

    let other = played_as(|text| text.replace(r#""looked""#, r#""sought""#));
    assert_eq!(other.0, "Kept up to step 2 of 4: `Loaded` takes something else now");

    let nobody = played_as(|text| text.replace(r#""Desk""#, r#""Table""#));
    assert_eq!(nobody.0, "Kept up to step 0 of 4: there is no such `Table` to run `Draw`");
}

#[test]
fn an_app_that_reads_chance_by_itself_goes_another_way() {
    let mut app = TestApp::new(ledger());
    SLIPS.set(true);
    for _ in 0..70 {
        app.run(DeskCommand::Add);
    }
    let recording = app.recording();
    assert_eq!(recording.steps(), 140);
    drop(app);
    SLIPS.set(false);
    let played = TestApp::new(ledger()).replay(&recording);
    assert_eq!((played.steps(), played.differs_from()), (140, Some(100)));
    assert_eq!(played.to_string(), "Kept all 140 steps. It went another way before step 100");
}

/// A window whose elements have no id.
#[derive(Default)]
struct Form {
    fields: [String; 2],
}

#[derive(Commands)]
#[commands(prefix = "recorded-form")]
enum FormCommand {
    #[command(internal)]
    First(String),
    #[command(internal)]
    Second(String),
}

impl Component for Form {
    type Command = FormCommand;

    fn view(&self) -> Element<FormCommand> {
        let lines = (0..60).map(|line| text(Text::data(&format!("Line {line}"))));
        col![
            text_field(&self.fields[0], FormCommand::First).accessible_name(Text::data("First")),
            text_field(&self.fields[1], FormCommand::Second).accessible_name(Text::data("Second")),
            scroll(col(lines)).height(Length::Fixed(120.0)),
        ]
        .into_element()
    }

    fn run(&mut self, command: FormCommand, _: &mut Cx<Form>) {
        match command {
            FormCommand::First(typed) => self.fields[0] = typed,
            FormCommand::Second(typed) => self.fields[1] = typed,
        }
    }
}

#[test]
fn an_app_and_a_component_of_it_by_itself_play_each_others_recordings() {
    let whole: fn() -> TestApp =
        || TestApp::new(App::new("org.example.form").window(Form::default));
    let alone: fn() -> TestApp = || TestApp::showing(Form::default());
    for (records, plays) in [(whole, alone), (alone, whole)] {
        let mut app = records();
        app.click(Role::TextField, "Second");
        app.type_text("lamp");
        let recording = saved(&app.recording());
        drop(app);
        let mut app = plays();
        let played = app.replay(&recording);
        assert!(played.is_whole() && played.steps() > 0, "{played}");
        assert_eq!(app.find(Role::TextField, "Second").value(), "lamp");
    }
}

#[test]
#[should_panic(expected = "another app: org.example.form, and this is org.example.ledger")]
fn a_recording_of_another_app_is_not_played() {
    let recording = TestApp::new(App::new("org.example.form").window(Form::default)).recording();
    TestApp::new(ledger()).replay(&recording);
}

#[test]
fn the_focus_the_caret_and_the_scrolls_are_where_they_were() {
    let form = || App::new("org.example.form").window(Form::default);
    let mut app = TestApp::new(form());
    app.click(Role::TextField, "Second");
    app.type_text("lam");
    app.press("Left");
    app.scroll(Role::Label, "Line 0", Vector::new(0.0, 90.0));
    let stands = |app: &mut TestApp| app.find(Role::Label, "Line 5").place();
    let (stood, recording) = (stands(&mut app), saved(&app.recording()));
    drop(app);
    let mut app = TestApp::new(form());
    let at_first = stands(&mut app);
    drop(app);
    assert_ne!(stood, at_first, "it is scrolled");
    let mut app = TestApp::new(form());
    app.replay(&recording);
    assert_eq!(stands(&mut app), stood);
    app.type_text("p");
    assert_eq!(app.find(Role::TextField, "Second").value(), "lapm");
}
