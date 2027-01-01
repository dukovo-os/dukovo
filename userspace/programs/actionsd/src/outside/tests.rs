// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop with real sockets and the real clock, and a stand-in at each
//! end: the desktop, which speaks the Wayland wire by hand, bundled, an app
//! and the clients. The kernel's word on processes is made up.
//!
//! The test drives [`Outside::turn`] on its own thread and reads what the
//! loop wrote between the turns, with a limit on how long it waits.

use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::fs::File;
use std::io::{Read as _, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;
use std::time::Instant;

use actions::Greeting;
use consent::DESKTOP;
use dukui_actions_protocol::frame::{Frames, frame};
use dukui_actions_protocol::{
    By as MarkBy, Call, End, FromApp, Go, Mark, Piece, Shown, ToApp, VERSION,
};
use serde_json::{Value, json};
use sysapi::dir::Dir;
use sysapi::lineage::{LoginKind, Process};
use sysapi::poll::{self, PollFd};
use window_protocols::consent::{Answer, card, object};

use super::*;
use crate::broker::Here;
use crate::catalog::testing::{Folders, manifest, query};
use crate::samples::Scratch;
use crate::store::Store;

/// How long a test waits for what it expects before it fails.
const PATIENCE: Duration = Duration::from_secs(5);

/// The longest one turn is left to wait, so that a loop that does not do
/// what a test expects fails the test and does not hang it.
const TURN_MOST: Duration = Duration::from_secs(2);

const ME: u32 = 1000;
const SCREEN: u64 = 40;
const TERMINAL: u64 = 100;
const SHELL: u64 = 300;
const APP_PROCESS: u64 = 900;
const PTS: u64 = 7;

const ACTIONS: FileId = FileId { mount: 1, file: 10 };
const NUKESH: FileId = FileId { mount: 1, file: 11 };
const BUNDLE: FileId = FileId { mount: 1, file: 13 };
const OTHER: FileId = FileId { mount: 9, file: 12 };

const APP: &str = "org.example.notes";

thread_local! {
    /// Who the kernel says connects next.
    static LINEAGE: RefCell<Lineage> = RefCell::new(agent(310));
    /// The processes the kernel says ended.
    static ENDED: RefCell<BTreeSet<u64>> = const { RefCell::new(BTreeSet::new()) };
}

const KERNEL: Kernel = Kernel {
    lineage: |_| Ok(LINEAGE.with_borrow(Clone::clone)),
    peer: |_| Ok(APP_PROCESS),
    has_ended: |process| ENDED.with_borrow(|ended| ended.contains(&process)),
};

fn process(number: u64, path: &str, file: FileId) -> Process {
    Process {
        number,
        user: ME,
        login: SCREEN,
        login_kind: Some(LoginKind::Screen),
        terminal: Some(PTS),
        foreground: true,
        file: Some(file),
        programs: 1,
        path: path.into(),
        path_cut: false,
    }
}

/// `actions`, run by the program `agent` that the person ran in a terminal.
fn agent(agent: u64) -> Lineage {
    let mut lineage = typed(agent + 1000);
    lineage.processes.insert(1, process(agent, "/home/ada/agent", OTHER));
    lineage
}

/// The process of `bundle` that asks for a run.
const BUNDLES: u64 = 400;

/// `actions`, run by `bundle`, which the program `agent` ran.
fn bundled_by(program: u64) -> Lineage {
    let mut lineage = agent(program);
    lineage.processes.insert(1, process(BUNDLES, "/system/commands/bundle", BUNDLE));
    lineage
}

/// `actions` as the process `number`, which the person ran in a terminal.
fn typed(number: u64) -> Lineage {
    let mut lineage = shell();
    lineage.processes.insert(0, process(number, "/system/commands/actions", ACTIONS));
    lineage
}

fn shell() -> Lineage {
    let processes = vec![
        process(SHELL, "/system/commands/nukesh", NUKESH),
        process(TERMINAL, "/system/commands/terminal", OTHER),
    ];
    Lineage { processes, cut: false }
}

fn over_ssh(number: u64) -> Lineage {
    let mut far = agent(number);
    far.processes.truncate(2);
    for process in &mut far.processes {
        (process.login, process.login_kind) = (77, Some(LoginKind::Ssh));
    }
    far
}

/// Takes what `stream`, which does not block, has now into `kept`. False at
/// its end.
fn drain(stream: &UnixStream, kept: &mut Vec<u8>) -> bool {
    let mut chunk = [0; 4096];
    loop {
        match (&*stream).read(&mut chunk) {
            Ok(0) => return false,
            Ok(count) => kept.extend_from_slice(&chunk[..count]),
            Err(error) => return error.kind() == io::ErrorKind::WouldBlock,
        }
    }
}

/// The first whole line of `kept`, taken out of it.
fn take_line(kept: &mut Vec<u8>) -> Option<String> {
    let end = kept.iter().position(|byte| *byte == b'\n')?;
    let mut line: Vec<u8> = kept.drain(..=end).collect();
    line.pop();
    Some(String::from_utf8(line).unwrap())
}

/// A request of the desktop's side of the wire.
struct Request {
    object: u32,
    opcode: u16,
    args: Vec<u8>,
}

impl Request {
    /// The argument of 32 bits at the word `at`.
    fn word(&self, at: usize) -> u32 {
        u32::from_ne_bytes(*self.args[4 * at..].first_chunk().unwrap())
    }
}

/// The desktop's end of the wire.
struct FakeDesktop {
    stream: UnixStream,
    read: Vec<u8>,
    fds: Vec<OwnedFd>,
    /// The number of the registry and of `dukovo_consent_v1`.
    registry: u32,
    consent: u32,
    /// The cards that are out: each one's number and file.
    cards: VecDeque<(u32, consent::Card)>,
}

impl FakeDesktop {
    /// Answers the registry and the roundtrip that [`Desktop::new`] waits
    /// for.
    fn greeted(stream: UnixStream) -> FakeDesktop {
        stream.set_nonblocking(true).unwrap();
        let mut desktop = FakeDesktop {
            stream,
            read: Vec::new(),
            fds: Vec::new(),
            registry: 0,
            consent: 0,
            cards: VecDeque::new(),
        };
        let callback = loop {
            let request = desktop.next().unwrap_or_else(|| {
                let mut waits = [PollFd::new(desktop.stream.as_fd(), libc::POLLIN)];
                poll::poll(&mut waits, Some(PATIENCE)).unwrap();
                assert!(desktop.receive(), "the service sends nothing");
                desktop.next().expect("a whole request")
            });
            // wl_display: get_registry is opcode 1, sync is 0.
            match (request.object, request.opcode) {
                (1, 1) => desktop.registry = request.word(0),
                (1, 0) => break request.word(0),
                _ => panic!("an early request to {}", request.object),
            }
        };
        let interface = b"dukovo_consent_v1\0\0\0";
        let mut global = 1_u32.to_ne_bytes().to_vec();
        global.extend(18_u32.to_ne_bytes());
        global.extend(interface);
        global.extend(1_u32.to_ne_bytes());
        desktop.event(desktop.registry, 0, &global);
        desktop.words(callback, 0, &[0]);
        desktop
    }

    /// Reads once, with the descriptors that come beside the bytes.
    fn receive(&mut self) -> bool {
        let mut chunk = [0; 4096];
        match sysapi::net::receive_with_fds(&self.stream, &mut chunk, &mut self.fds, 64) {
            Ok(0) => false,
            Ok(count) => {
                self.read.extend_from_slice(&chunk[..count]);
                true
            }
            Err(_) => false,
        }
    }

    /// The next whole request of what was read.
    fn next(&mut self) -> Option<Request> {
        let header: [u8; 8] = *self.read.first_chunk()?;
        let object = u32::from_ne_bytes(*header.first_chunk().unwrap());
        let word = u32::from_ne_bytes(*header.last_chunk().unwrap());
        let size = (word >> 16) as usize;
        if self.read.len() < size {
            return None;
        }
        let args = self.read.drain(..size).skip(8).collect();
        Some(Request { object, opcode: word as u16, args })
    }

    fn event(&self, object: u32, opcode: u16, args: &[u8]) {
        let size = 8 + args.len() as u32;
        let mut message = object.to_ne_bytes().to_vec();
        message.extend((size << 16 | u32::from(opcode)).to_ne_bytes());
        message.extend(args);
        (&self.stream).write_all(&message).unwrap();
    }

    fn words(&self, object: u32, opcode: u16, args: &[u32]) {
        let args: Vec<u8> = args.iter().flat_map(|word| word.to_ne_bytes()).collect();
        self.event(object, opcode, &args);
    }

    /// Takes in what the service sent, and answers what needs no person.
    fn pump(&mut self) {
        while self.receive() {}
        while let Some(request) = self.next() {
            if request.object == self.registry {
                // wl_registry.bind: the new object's number is the last word.
                self.consent = request.word(request.args.len() / 4 - 1);
                self.words(self.consent, object::SESSION, &[0, SCREEN as u32]);
                self.words(self.consent, object::TERMINAL, &[0, TERMINAL as u32]);
                self.words(self.consent, object::LOCKED, &[0]);
            } else if request.object == self.consent {
                match request.opcode {
                    object::CARD => self.card(&request),
                    // The person pressed Enter there.
                    object::TYPED => {
                        self.words(self.consent, object::WAS_TYPED, &[request.word(0), 1]);
                    }
                    // The person's managers allow every client.
                    object::ASK_RULE => {
                        self.words(self.consent, object::RULE, &[request.word(0), 0]);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Reads the card's file from where it stands, as far as its size.
    fn card(&mut self, request: &Request) {
        let (number, size) = (request.word(0), request.word(3) as usize);
        let mut file = File::from(self.fds.remove(0));
        let mut bytes = vec![0; size];
        file.read_exact(&mut bytes).expect("the card's file holds its size from the start");
        self.cards.push_back((number, consent::Card::read(&bytes).unwrap()));
    }

    fn person_allows(&mut self) {
        self.person_answers(Answer::Allowed);
    }

    fn person_answers(&mut self, answer: Answer) {
        let (card, _) = self.cards.pop_front().expect("a card is out");
        // dukovo_consent_card_v1: shown, then answered.
        self.words(card, 0, &[]);
        self.words(card, 1, &[answer as u32, 0]);
    }

    /// The person says yes to a card with acts, which is worth `serial`.
    fn person_allows_acts(&mut self, serial: u32) {
        let (card, _) = &self.cards[0];
        self.words(*card, card::MAY_ACT, &[serial]);
        self.person_allows();
    }

    /// The window server hands over the connection to the app `id`, whose
    /// other end this gives.
    fn hands_over(&self, id: &str) -> FakeApp {
        let (given, stream) = UnixStream::pair().unwrap();
        stream.set_nonblocking(true).unwrap();
        // A string goes with its length, its end and as far as a whole word.
        let mut text = id.as_bytes().to_vec();
        text.resize((id.len() / 4 + 1) * 4, 0);
        let size = 8 + 4 + text.len() as u32;
        let mut message = self.consent.to_ne_bytes().to_vec();
        message.extend((size << 16 | u32::from(object::APP_CONNECTION)).to_ne_bytes());
        message.extend((id.len() as u32 + 1).to_ne_bytes());
        message.extend(text);
        sysapi::net::send_with_fds(&self.stream, &message, &[given.as_fd()]).unwrap();
        FakeApp { stream, frames: Frames::default() }
    }

    fn locks(&self, locked: bool) {
        self.words(self.consent, object::LOCKED, &[u32::from(locked)]);
    }
}

/// bundled's end, and the app it reaches.
struct FakeBundled {
    stream: UnixStream,
    read: Vec<u8>,
    /// Its line of the answer to `apps`.
    listed: String,
    app: Option<FakeApp>,
    /// The runs it was told to let go on.
    allowed: Vec<String>,
}

impl FakeBundled {
    fn pump(&mut self) {
        drain(&self.stream, &mut self.read);
        while let Some(line) = take_line(&mut self.read) {
            if line == "apps" {
                let answer = format!("{}end\n", self.listed);
                (&self.stream).write_all(answer.as_bytes()).unwrap();
            } else if line.starts_with("run-of\t") {
                (&self.stream).write_all(b"error no app\n").unwrap();
            } else if line.starts_with("asked\t") {
                let answer = format!("wants\t{APP}\tK\t{BUNDLES}\tread\t/users/ada\tls\t-l\n");
                (&self.stream).write_all(answer.as_bytes()).unwrap();
            } else if let Some(run) = line.strip_prefix("allow\t") {
                self.allowed.push(run.into());
                (&self.stream).write_all(b"ok allowed\n").unwrap();
            } else {
                assert_eq!(line, format!("reach\t{APP}"));
                let (ours, theirs) = UnixStream::pair().unwrap();
                ours.set_nonblocking(true).unwrap();
                sysapi::net::send_with_fds(&self.stream, b"ok reached\n", &[theirs.as_fd()])
                    .unwrap();
                self.app = Some(FakeApp { stream: ours, frames: Frames::default() });
            }
        }
    }
}

struct FakeApp {
    stream: UnixStream,
    frames: Frames<ToApp>,
}

impl FakeApp {
    fn says(&mut self, message: &FromApp) {
        self.stream.write_all(&frame(message).unwrap()).unwrap();
    }

    /// The next message, if it came.
    fn gets(&mut self) -> Option<ToApp> {
        let mut bytes = Vec::new();
        drain(&self.stream, &mut bytes);
        self.frames.take(&bytes);
        self.frames.message().unwrap()
    }
}

/// A client.
struct FakeClient {
    stream: UnixStream,
    /// What it has not sent yet.
    out: VecDeque<u8>,
    read: Vec<u8>,
    ended: bool,
    asked: u64,
}

impl FakeClient {
    /// Sends what the socket takes, and reads nothing.
    fn send(&mut self) {
        while !self.out.is_empty() {
            match self.stream.write(self.out.as_slices().0) {
                Ok(count) => drop(self.out.drain(..count)),
                Err(_) => break,
            }
        }
    }

    /// Sends, and reads what came.
    fn pump(&mut self) {
        self.send();
        self.ended |= !drain(&self.stream, &mut self.read);
    }

    /// Takes what came.
    fn line(&mut self) -> Option<Value> {
        self.pump();
        take_line(&mut self.read).map(|line| serde_json::from_str(&line).unwrap())
    }

    fn says(&mut self, line: &str) {
        self.out.extend(line.bytes());
        self.out.push_back(b'\n');
        self.send();
    }

    fn requests(&mut self, method: &str, params: &Value) -> u64 {
        self.asked += 1;
        let request =
            json!({"jsonrpc": "2.0", "id": self.asked, "method": method, "params": params});
        self.says(&request.to_string());
        self.asked
    }

    /// Pings under IDs of `length` bytes, which the answers give back:
    /// much to read for a client that reads none of it.
    fn floods(&mut self, pings: usize, length: usize) {
        for n in 0..pings {
            let id = format!("{n}{}", "x".repeat(length));
            self.says(&json!({"jsonrpc": "2.0", "id": id, "method": "ping"}).to_string());
        }
    }
}

/// The service and everything around it.
struct World {
    outside: Outside,
    desktop: FakeDesktop,
    bundled: FakeBundled,
    path: std::path::PathBuf,
    folder: Scratch,
}

impl World {
    /// The service of a desktop with one terminal and one app, which has a
    /// query `note.list`, one that takes a text and one that asks the
    /// person, just started.
    fn new(name: &str) -> World {
        let folder = Scratch::new(&format!("outside-{name}"));
        let mut folders = Folders::default();
        let mut secrets = query("note.secrets", json!({}));
        secrets["risk"] = "sensitive".into();
        let find = query("note.find", json!({"text": {"type": "string"}}));
        let actions = vec![query("note.list", json!({})), find, secrets];
        let source = folders.install(&manifest(APP, "Notes", actions), &[]);
        let app = folder.path.join("app");
        for ((_, path), bytes) in &folders.0 {
            let at = app.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, bytes).unwrap();
        }
        let listed =
            format!("app\t{APP}\t{}\t{}\tother\t{}\n", source.version, source.key, app.display());

        std::fs::create_dir(folder.path.join("store")).unwrap();
        let store = Store::new(Dir::open(folder.path.join("store").to_str().unwrap()).unwrap());
        let here = Here {
            account: ME,
            account_name: "ada".into(),
            actions: ACTIONS,
            bundle: BUNDLE,
            shell: NUKESH,
            settings: None,
            authd: None,
            terminal: consent::App { id: "org.dukovo.terminal".into(), name: "Terminal".into() },
            managed: Vec::new(),
            in_conversation: Vec::new(),
            run: [7; 16],
        };
        let broker = Broker::open(here, store, Box::new(crate::catalog::read_file), now()).unwrap();

        let path = folder.path.join("socket");
        let clients = UnixListener::bind(&path).unwrap();
        let (desktop, far_desktop) = UnixStream::pair().unwrap();
        let (bundled, far_bundled) = UnixStream::pair().unwrap();
        far_bundled.set_nonblocking(true).unwrap();
        let greeting = thread::spawn(move || FakeDesktop::greeted(far_desktop));
        let desktop = Desktop::new(desktop).unwrap();
        let given = Given { clients, bundled, desktop, languages: vec!["en-US".into()] };
        let mut outside = Outside::new(broker, given, KERNEL).unwrap();
        // As serve() begins.
        outside.bundled.ask(Ask::Apps).unwrap();
        let bundled = FakeBundled {
            stream: far_bundled,
            read: Vec::new(),
            listed,
            app: None,
            allowed: Vec::new(),
        };
        World { outside, desktop: greeting.join().unwrap(), bundled, path, folder }
    }

    fn step(&mut self) {
        self.outside.looks = self.outside.looks.min(now().tick + TURN_MOST);
        self.outside.turn().unwrap();
    }

    /// Turns the loop until `found` finds something.
    #[track_caller]
    fn until<T>(&mut self, what: &str, mut found: impl FnMut(&mut World) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            self.desktop.pump();
            self.bundled.pump();
            if let Some(found) = found(self) {
                return found;
            }
            assert!(start.elapsed() < PATIENCE, "waited in vain for {what}");
            self.step();
        }
    }

    /// A connection of the process `lineage` that has sent nothing.
    fn connects(&mut self, lineage: Lineage) -> FakeClient {
        LINEAGE.set(lineage);
        let stream = UnixStream::connect(&self.path).unwrap();
        stream.set_nonblocking(true).unwrap();
        let before = self.outside.clients.len();
        self.until("the connection to be let in", |world| {
            (world.outside.clients.len() > before).then_some(())
        });
        FakeClient { stream, out: VecDeque::new(), read: Vec::new(), ended: false, asked: 0 }
    }

    #[track_caller]
    fn line(&mut self, client: &mut FakeClient) -> Value {
        self.until("a line for the client", |_| client.line())
    }

    /// The answer to the request `id`; notices before it are passed over.
    #[track_caller]
    fn answer(&mut self, client: &mut FakeClient, id: u64) -> Value {
        loop {
            let line = self.line(client);
            if line["id"] == id {
                return line;
            }
        }
    }

    /// A client of the process `lineage` that has said hello.
    fn client(&mut self, lineage: Lineage) -> FakeClient {
        let mut client = self.connects(lineage);
        client.says(Greeting::Mcp.line().trim_end());
        let hello = json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "agent", "version": "1"},
        });
        let id = client.requests("initialize", &hello);
        let answer = self.answer(&mut client, id);
        assert!(answer["result"]["capabilities"].is_object(), "{answer}");
        client.says(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        client
    }

    /// The client asks for the app, and the request's ID.
    fn asks_for_notes(client: &mut FakeClient) -> u64 {
        let asks = json!({"name": "request_access", "arguments": {"app": "Notes"}});
        client.requests("tools/call", &asks)
    }

    #[track_caller]
    fn is_granted(&mut self, client: &mut FakeClient) {
        let id = World::asks_for_notes(client);
        let answer = loop {
            let came = self.until("a card or the answer", |world| {
                while let Some(line) = client.line() {
                    if line["id"] == id {
                        return Some(Some(line));
                    }
                }
                (!world.desktop.cards.is_empty()).then_some(None)
            });
            match came {
                Some(answer) => break answer,
                None => self.desktop.person_allows(),
            }
        };
        assert!(answer.to_string().contains("notes_note_list"), "{answer}");
    }

    /// The client calls the app's query, the app is reached and says hello,
    /// and gets the call: its number and the request's ID.
    #[track_caller]
    fn calls(&mut self, client: &mut FakeClient) -> (u64, u64) {
        let call = json!({"name": "notes_note_list", "arguments": {}});
        let id = client.requests("tools/call", &call);
        self.until("the app to be reached", |world| world.bundled.app.is_some().then_some(()));
        let hello =
            FromApp::Hello { version: VERSION, windows: vec![], documents: vec![], marks: vec![] };
        self.bundled.app.as_mut().unwrap().says(&hello);
        let version = self.app_gets();
        assert!(matches!(version, ToApp::Hello { version: VERSION }), "{version:?}");
        match self.app_gets() {
            ToApp::Call(call) => (call.call, id),
            other => panic!("{other:?}"),
        }
    }

    #[track_caller]
    fn app_gets(&mut self) -> ToApp {
        self.until("a message for the app", |world| world.bundled.app.as_mut()?.gets())
    }
}

#[test]
fn a_client_that_greets_is_answered_and_its_card_reaches_the_desktop() {
    let mut world = World::new("card");
    let mut client = world.client(agent(310));
    World::asks_for_notes(&mut client);
    let card = world.until("a card", |world| world.desktop.cards.front().cloned());
    assert!(matches!(card.1.asks, consent::Asks::Use { .. }), "{:?}", card.1);
}

#[test]
fn the_persons_yes_on_a_card_brings_the_client_its_answer() {
    let mut world = World::new("yes");
    let mut client = world.client(agent(310));
    world.is_granted(&mut client);
}

#[test]
fn an_app_is_reached_through_bundled_and_its_answer_goes_to_the_client() {
    let mut world = World::new("app");
    let mut client = world.client(agent(310));
    world.is_granted(&mut client);
    let (call, id) = world.calls(&mut client);
    let end = End::Value { value: json!({"done": true}) };
    let ended = FromApp::Ended { call, end, touched: Vec::new() };
    world.bundled.app.as_mut().unwrap().says(&ended);
    let answer = world.answer(&mut client, id);
    assert!(answer["result"]["content"][0]["text"].as_str().unwrap().contains("done"), "{answer}");
}

#[test]
fn a_run_that_reaches_data_goes_on_once_bundled_has_the_persons_yes() {
    let mut world = World::new("data");
    let mut asks = world.connects(bundled_by(310));
    asks.says("data 4");
    world.until("the card", |world| (!world.desktop.cards.is_empty()).then_some(()));
    assert!(matches!(world.desktop.cards[0].1.asks, consent::Asks::Data(_)));
    assert!(world.bundled.allowed.is_empty());
    world.desktop.person_allows();
    let answer = world.line(&mut asks);
    assert_eq!(answer, json!({"say": "end"}));
    assert_eq!(world.bundled.allowed, ["4"]);

    // Whoever asks next is gone before the person answers.
    let mut asks = world.connects(bundled_by(310));
    asks.says("data 5");
    world.until("the card", |world| (!world.desktop.cards.is_empty()).then_some(()));
    drop(asks);
    world.until("the service to notice", |world| world.outside.clients.is_empty().then_some(()));
    world.desktop.person_allows();
    for _ in 0..3 {
        world.step();
        world.bundled.pump();
    }
    assert_eq!(world.bundled.allowed, ["4"]);
}

#[test]
fn a_held_client_that_ends_leaves_and_the_loop_waits() {
    let mut world = World::new("held");
    let mut client = world.client(agent(310));
    world.is_granted(&mut client);
    let (call, _) = world.calls(&mut client);
    client.floods(16, 1 << 19);
    world.until("the client to be held", |world| {
        client.send();
        let held = world.outside.clients.values().all(|talk| !talk.client.wants_read());
        held.then_some(())
    });
    drop(client);
    let cancel = world.app_gets();
    assert!(matches!(cancel, ToApp::Cancel { call: canceled } if canceled == call), "{cancel:?}");
    assert!(world.outside.clients.is_empty());

    let span = Duration::from_millis(100);
    let (start, mut turns) = (Instant::now(), 0);
    while start.elapsed() < span {
        world.outside.looks = world.outside.looks.min(now().tick + span);
        world.outside.turn().unwrap();
        turns += 1;
    }
    assert!(turns < 20, "the loop turned {turns} times in {span:?}");
}

#[test]
fn a_refused_client_hears_why_and_is_let_go_once_it_read_that() {
    let mut world = World::new("refused");
    let mut client = world.connects(over_ssh(320));
    client.says("mcp");
    let id = client.requests("tools/list", &json!({}));
    let answer = world.answer(&mut client, id);
    let why = answer["error"]["message"].as_str().unwrap();
    assert!(why.contains("desktop session"), "{why}");
    world.until("the end of the connection", |world| {
        client.pump();
        (client.ended && world.outside.clients.is_empty()).then_some(())
    });
}

#[test]
fn a_refused_client_that_reads_nothing_is_let_go_after_its_time() {
    let mut world = World::new("deaf");
    let mut client = world.connects(over_ssh(320));
    // More than the socket takes, so that the last words wait.
    let talk = world.outside.clients.values_mut().next().unwrap();
    talk.client.send(&"x".repeat(1 << 21)).unwrap();
    client.says("mcp");
    client.says(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    let ends = world.until("the connection to be closed", |world| {
        world.outside.clients.values().find_map(|talk| talk.ends)
    });
    assert!(ends <= now().tick + LAST_WORDS);
    for talk in world.outside.clients.values_mut() {
        talk.ends = Some(now().tick);
    }
    world.until("the client to be let go", |world| world.outside.clients.is_empty().then_some(()));
}

#[test]
fn a_client_that_does_not_read_holds_nobody_up_and_is_read_no_further() {
    let mut world = World::new("unread");
    let mut deaf = world.client(agent(310));
    deaf.floods(24, 1 << 19);
    world.until("the client to be held", |world| {
        deaf.send();
        let held = world.outside.clients.values().any(|talk| !talk.client.wants_read());
        held.then_some(())
    });
    let mut other = world.client(agent(320));
    let id = other.requests("tools/list", &json!({}));
    let answer = world.answer(&mut other, id);
    assert!(answer["result"]["tools"].is_array(), "{answer}");
    deaf.send();
    // What the service holds for it is a few megabytes, and the rest stays
    // with the client.
    assert!(deaf.out.len() > 4 << 20, "{} bytes are left to send", deaf.out.len());
}

/// The service after an app told of a mark, which is not yet written.
fn marked(name: &str) -> World {
    let mut world = World::new(name);
    let mut client = world.client(agent(310));
    world.is_granted(&mut client);
    let (call, id) = world.calls(&mut client);
    let mark = Mark {
        number: 1,
        by: MarkBy::Client { name: "Agent".into() },
        action: "note.erase".into(),
        item: "Milk".into(),
        at: now().wall,
    };
    let app = world.bundled.app.as_mut().unwrap();
    app.says(&FromApp::Marks { left: vec![mark], ended: Vec::new() });
    let end = End::Value { value: json!({"done": true}) };
    app.says(&FromApp::Ended { call, end, touched: Vec::new() });
    world.answer(&mut client, id);
    assert!(!world.folder.path.join("store/marks.json").exists());
    world
}

#[test]
fn the_end_of_the_desktop_ends_the_service_which_keeps_what_changed() {
    let World { outside, desktop, bundled: _bundled, folder, .. } = marked("no-desktop");
    drop(desktop);
    let Err(why) = outside.serve();
    assert_eq!(why, Stopped::Desktop);
    let marks = std::fs::read_to_string(folder.path.join("store/marks.json")).unwrap();
    assert!(marks.contains("Milk"), "{marks}");
}

#[test]
fn the_end_of_bundled_ends_the_service_which_keeps_what_changed() {
    let World { outside, desktop: _desktop, bundled, folder, .. } = marked("no-bundled");
    drop(bundled);
    let Err(why) = outside.serve();
    assert_eq!(why, Stopped::Failed("bundled is gone: the connection ended".into()));
    let marks = std::fs::read_to_string(folder.path.join("store/marks.json")).unwrap();
    assert!(marks.contains("Milk"), "{marks}");
}

/// The app, asked for the words of the card of a query that asks the person
/// each time: the call and the request's ID.
fn asked_for_words(world: &mut World, client: &mut FakeClient) -> (Call, u64) {
    world.is_granted(client);
    let call = json!({"name": "notes_note_secrets", "arguments": {}});
    let id = client.requests("tools/call", &call);
    world.until("the app to be reached", |world| world.bundled.app.is_some().then_some(()));
    let hello =
        FromApp::Hello { version: VERSION, windows: vec![], documents: vec![], marks: vec![] };
    world.bundled.app.as_mut().unwrap().says(&hello);
    world.app_gets();
    let ToApp::Call(call) = world.app_gets() else { panic!("no call") };
    assert_eq!(call.go, Go::Ask);
    (call, id)
}

/// The words the app gives for it.
fn reads_them(call: &Call) -> FromApp {
    let shown = Shown {
        says: vec![Piece::Words("Reads them".into())],
        lines: Vec::new(),
        question: String::new(),
        items: Vec::new(),
        acts_on: None,
        stricter: None,
        acts: Vec::new(),
        by_prompt: false,
    };
    FromApp::Ready { call: call.call, shown }
}

#[test]
fn a_yes_that_came_just_before_the_lock_ends_with_it() {
    let mut world = World::new("yes-lock");
    // What the person typing relaxed ends with a lock.
    let mut vouches = world.connects(shell());
    vouches.says(Greeting::Typed(5000).line().trim_end());
    world.until("the word that it was typed", |_| {
        vouches.pump();
        take_line(&mut vouches.read)
    });
    let mut client = world.client(typed(5000));
    let (call, _) = asked_for_words(&mut world, &mut client);
    world.bundled.app.as_mut().unwrap().says(&reads_them(&call));
    world.until("a card", |world| (!world.desktop.cards.is_empty()).then_some(()));
    // Both are there when the loop reads.
    world.desktop.person_answers(Answer::Relaxed);
    world.desktop.locks(true);
    assert!(matches!(world.app_gets(), ToApp::Run { .. }), "the yes was one");
    world.desktop.locks(false);
    client.requests("tools/call", &json!({"name": "notes_note_secrets", "arguments": {}}));
    let ToApp::Call(call) = world.app_gets() else { panic!("no call") };
    assert_eq!(call.go, Go::Ask, "nothing the person relaxed outlives the lock");
}

#[test]
fn calls_wait_for_an_app_that_reads_nothing_and_its_connection_stays() {
    let mut world = World::new("unread-app");
    let mut clients = [(); 2].map(|()| world.client(agent(310)));
    world.is_granted(&mut clients[0]);
    world.calls(&mut clients[0]);
    // Together they are more than waits for one app.
    let text = "7".repeat(900 << 10);
    let find = json!({"name": "notes_note_find", "arguments": {"text": text}});
    for client in &mut clients {
        for _ in 0..8 {
            client.requests("tools/call", &find);
        }
        world.until("the calls to be read", |_| {
            client.pump();
            client.out.is_empty().then_some(())
        });
    }
    world.outside.looks = now().tick + Duration::from_millis(50);
    world.outside.turn().unwrap();
    assert_eq!(world.outside.apps.len(), 1);
    // Once it reads, it gets them all.
    for _ in 0..16 {
        let ToApp::Call(call) = world.app_gets() else { panic!("no call") };
        let end = End::Value { value: json!({}) };
        let ended = FromApp::Ended { call: call.call, end, touched: Vec::new() };
        world.bundled.app.as_mut().unwrap().says(&ended);
    }
}

#[test]
fn a_card_that_cannot_be_shown_goes_unanswered_and_the_client_hears_so() {
    let mut world = World::new("unshown");
    let mut client = world.client(agent(310));
    let (call, id) = asked_for_words(&mut world, &mut client);
    // The loop's own steps, with the card made longer than a window server
    // takes on its way out.
    let outside = &mut world.outside;
    let link = *outside.apps.keys().next().unwrap();
    let message = reads_them(&call);
    outside.broker.hears(Heard::App { link, message: Box::new(message) }, now());
    let mut cards = 0;
    for mut does in outside.broker.does() {
        if let Does::Card { shows, .. } = &mut does {
            shows.name = "x".repeat(consent::NAME_MOST + 1);
            cards += 1;
        }
        outside.act(does).unwrap();
    }
    assert_eq!(cards, 1);
    outside.hear([]).unwrap();
    outside.write().unwrap();
    let answer = world.answer(&mut client, id);
    let words = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(words, "The person did not answer.");
    assert!(world.desktop.cards.is_empty());
}

#[test]
fn an_app_that_sends_no_frame_is_let_go_and_its_calls_end() {
    let mut world = World::new("garbage");
    let mut client = world.client(agent(310));
    world.is_granted(&mut client);
    let (_, id) = world.calls(&mut client);
    world.bundled.app.as_mut().unwrap().stream.write_all(&[0xff; 8]).unwrap();
    let answer = world.answer(&mut client, id);
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    assert!(world.outside.apps.is_empty());
    let mut rest = Vec::new();
    assert!(!drain(&world.bundled.app.as_ref().unwrap().stream, &mut rest));
}

#[test]
fn a_process_that_ended_is_noticed_soon_though_its_connection_stays() {
    let mut world = World::new("outlived");
    let mut client = world.client(agent(310));
    world.outside.looks = now().tick + LOOKS_EVERY;
    let next = world.outside.next_time();
    assert!(next <= now().tick + LOOKS_AT_OPEN_EVERY, "it looks every few seconds");
    ENDED.with_borrow_mut(|ended| ended.insert(310));
    // The time comes, and that of all the others does not.
    world.outside.looks_at_open = now().tick;
    let start = Instant::now();
    while !client.ended {
        assert!(start.elapsed() < PATIENCE, "it is not noticed");
        world.desktop.pump();
        world.outside.turn().unwrap();
        client.pump();
    }
    assert!(world.outside.broker.ends_with_clients().is_empty(), "nobody is left to look at");
}

#[test]
fn a_process_that_ended_is_noticed_soon_after_its_connection_ends() {
    let mut world = World::new("ended");
    let first = world.client(agent(310));
    let mut second = world.client(agent(310));
    ENDED.with_borrow_mut(|ended| ended.insert(310));
    drop(first);
    world.until("the first to leave", |world| (world.outside.clients.len() == 1).then_some(()));
    assert!(world.outside.looks <= now().tick + LOOKS_AFTER);
    world.until("the second to be closed", |_| {
        second.pump();
        second.ended.then_some(())
    });
}

#[test]
fn the_desktop_s_app_comes_over_the_window_server_and_the_one_from_before_is_over() {
    let mut world = World::new("desktop-app");
    world.until("the protocol", |world| (world.desktop.consent != 0).then_some(()));
    // One for another app is let go.
    let mut other = world.desktop.hands_over("org.example.notes");
    let mut first = world.desktop.hands_over(DESKTOP);
    let hello =
        FromApp::Hello { version: VERSION, windows: vec![], documents: vec![], marks: vec![] };
    first.says(&hello);
    let greeting = world.until("the hello", |_| first.gets());
    assert_eq!(greeting, ToApp::Hello { version: VERSION });
    assert!(other.stream.read(&mut [0; 1]).is_ok_and(|count| count == 0), "it is closed");

    // The desktop starts anew: the connection from before is over.
    let mut second = world.desktop.hands_over(DESKTOP);
    second.says(&hello);
    world.until("the hello", |_| second.gets());
    assert!(first.stream.read(&mut [0; 1]).is_ok_and(|count| count == 0), "it is closed");
}

#[test]
fn a_yes_to_acts_is_heard_with_its_serial_before_it() {
    let mut world = World::new("acts-yes");
    let mut client = world.client(typed(5000));
    let (call, _) = asked_for_words(&mut world, &mut client);
    world.bundled.app.as_mut().unwrap().says(&reads_them(&call));
    world.until("a card", |world| (!world.desktop.cards.is_empty()).then_some(()));
    world.desktop.person_allows_acts(41);
    let heard = world.outside.desktop.read().unwrap();
    let [Heard::Shown(_), Heard::Answered { answer: Answer::Allowed, .. }] = &heard[1..] else {
        panic!("{heard:?}")
    };
    assert!(matches!(heard[0], Heard::MayAct { serial, .. } if serial.get() == 41));
}
