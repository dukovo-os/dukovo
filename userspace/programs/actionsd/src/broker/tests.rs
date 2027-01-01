// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests play everything around the service: the kernel that says who
//! connects, bundled, the desktop, the apps and the clients.

use dukui_actions_protocol::{
    Ask, By as MarkBy, Call, End, FromApp, Go, Held, Mark, ToApp, VERSION,
};
use serde_json::{Value, json};
use sysapi::lineage::{LoginKind, Process};

use super::*;
use crate::catalog::App;
use crate::samples::{NOW, Scratch, assistant, mail, notes};
use crate::state::WhoLeft;
use crate::told::Told;

mod boxes;
mod data;
mod page;
mod stopped;

const ME: u32 = 1000;
const SCREEN: u64 = 40;
const TERMINAL: u64 = 100;
const SHELL: u64 = 300;
const PTS: u64 = 7;

const ACTIONS: FileId = FileId { mount: 1, file: 10 };
const NUKESH: FileId = FileId { mount: 1, file: 11 };
const BUNDLE: FileId = FileId { mount: 1, file: 13 };
const SETTINGS: FileId = FileId { mount: 1, file: 14 };
const AUTHD: FileId = FileId { mount: 1, file: 15 };
const OTHER: FileId = FileId { mount: 9, file: 12 };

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

fn lineage(processes: Vec<Process>) -> Lineage {
    Lineage { processes, cut: false }
}

/// The shell of a terminal the system started, and what is above it.
fn shell() -> Vec<Process> {
    vec![
        process(SHELL, "/system/commands/nukesh", NUKESH),
        process(TERMINAL, "/system/commands/terminal", OTHER),
    ]
}

/// `actions` as `number`, run by `above`.
fn actions(number: u64, above: Vec<Process>) -> Lineage {
    let mut processes = vec![process(number, "/system/commands/actions", ACTIONS)];
    processes.extend(above);
    lineage(processes)
}

/// `actions`, run by the program `agent` that the person ran in a terminal.
fn agent(agent: u64) -> Lineage {
    let mut above = vec![process(agent, "/home/ada/agent", OTHER)];
    above.extend(shell());
    actions(agent + 1000, above)
}

/// The same from a sign-in over SSH.
fn over_ssh(agent: u64) -> Lineage {
    let mut far = actions(agent + 1000, vec![process(agent, "/home/ada/agent", OTHER)]);
    for process in &mut far.processes {
        (process.login, process.login_kind) = (77, Some(LoginKind::Ssh));
    }
    far
}

/// A catalog of `apps`, each of the kind of its short name, by which the
/// clients here ask for it.
fn catalog(mut apps: Vec<App>) -> Catalog {
    for app in &mut apps {
        let kinds = if app.actions.list.is_empty() { json!([]) } else { json!([app.short]) };
        app.actions.kinds = serde_json::from_value(kinds).unwrap();
    }
    Catalog::of(apps)
}

/// The service, and what it wants done that no step looked at yet.
struct World {
    broker: Broker,
    does: Vec<Does>,
    now: Now,
    conns: u64,
    asked: u64,
    folder: Scratch,
}

impl World {
    /// The service of a desktop with one terminal, just started.
    fn starting(name: &str) -> World {
        let folder = Scratch::new(&format!("broker-{name}"));
        let mut world = World::on(folder);
        let told = [Does::Stopped { heard: 0, stopped: false }];
        assert_eq!(world.broker.does(), told, "the window server hears first how it is");
        world
    }

    fn on(folder: Scratch) -> World {
        let here = Here {
            account: ME,
            account_name: "ada".into(),
            actions: ACTIONS,
            bundle: BUNDLE,
            shell: NUKESH,
            settings: Some(SETTINGS),
            authd: Some(AUTHD),
            terminal: Shown { id: "org.dukovo.terminal".into(), name: "Terminal".into() },
            managed: Vec::new(),
            in_conversation: Vec::new(),
            run: [7; 16],
        };
        let store = Store::new(folder.dir());
        let open = Box::new(crate::catalog::read_file);
        let broker = Broker::open(here, store, open, NOW).unwrap();
        World { broker, does: Vec::new(), now: NOW, conns: 0, asked: 0, folder }
    }

    /// The same, told of its session and of the apps.
    fn new(name: &str) -> World {
        let mut world = World::starting(name);
        world.is_told_of(vec![notes(), mail()]);
        world
    }

    fn is_told_of(&mut self, apps: Vec<App>) {
        self.hears(Heard::Session(SCREEN));
        self.hears(Heard::Terminal(TERMINAL));
        self.hears(Heard::Installed(catalog(apps)));
    }

    /// Bundled, the desktop's rule and the person's wish to read nothing
    /// are played at once: what is left is what a test looks at.
    fn hears(&mut self, heard: Heard) {
        let mut heard = vec![heard];
        while let Some(one) = heard.pop() {
            self.broker.hears(one, self.now);
            for does in self.broker.does() {
                match does {
                    Does::RunOf { process } => heard.push(Heard::Run { process, run: None }),
                    Does::AskRule { serial, .. } => {
                        heard.push(Heard::Ruled { serial, rule: Rule::Allowed });
                    }
                    other => self.does.push(other),
                }
            }
        }
    }

    fn connects(&mut self, lineage: Lineage) -> Conn {
        self.conns += 1;
        let conn = Conn(self.conns);
        self.hears(Heard::Connected { conn, lineage });
        conn
    }

    fn greets(&mut self, lineage: Lineage, greeting: Greeting) -> Conn {
        let conn = self.connects(lineage);
        self.hears(Heard::Greeted { conn, greeting });
        conn
    }

    /// A client that has said hello.
    fn client(&mut self, lineage: Lineage) -> Conn {
        let conn = self.greets(lineage, Greeting::Mcp);
        let hello = json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "agent", "version": "1"},
        });
        let answer = self.asks(conn, "initialize", &hello);
        assert!(answer["result"]["capabilities"].is_object(), "{answer}");
        self.says(conn, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        conn
    }

    fn says(&mut self, conn: Conn, line: &Value) {
        self.hears(Heard::Said { conn, line: line.to_string().into_bytes() });
    }

    /// The client's request, which is not answered yet.
    fn requests(&mut self, conn: Conn, method: &str, params: &Value) -> u64 {
        self.asked += 1;
        let id = self.asked;
        self.says(conn, &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    #[track_caller]
    fn asks(&mut self, conn: Conn, method: &str, params: &Value) -> Value {
        let id = self.requests(conn, method, params);
        self.answer(conn, id)
    }

    #[track_caller]
    fn answer(&mut self, conn: Conn, id: u64) -> Value {
        let lines = self.lines(conn);
        let of = |line: &&Value| line["id"] == id;
        lines.iter().find(of).unwrap_or_else(|| panic!("no answer to {id}: {lines:?}")).clone()
    }

    /// What was written to `conn` since the last time.
    fn lines(&mut self, conn: Conn) -> Vec<Value> {
        self.take(|does| match does {
            Does::Write { conn: to, line } if *to == conn => {
                Some(serde_json::from_str(line).unwrap_or_else(|_| line.clone().into()))
            }
            _ => None,
        })
    }

    /// The text of the answer of a tool.
    #[track_caller]
    fn text(&mut self, conn: Conn, id: u64) -> String {
        self.answer(conn, id)["result"]["content"][0]["text"].as_str().unwrap().into()
    }

    fn take<T>(&mut self, finds: impl Fn(&Does) -> Option<T>) -> Vec<T> {
        let mut found = Vec::new();
        self.does.retain(|does| match finds(does) {
            Some(one) => {
                found.push(one);
                false
            }
            None => true,
        });
        found
    }

    fn is_closed(&mut self, conn: Conn) -> bool {
        !self.take(|does| (*does == Does::Close { conn }).then_some(())).is_empty()
    }

    /// The one card that is out.
    #[track_caller]
    fn card(&mut self) -> (CardNumber, consent::Asks) {
        let mut cards = self.take(|does| match does {
            Does::Card { card, shows, .. } => Some((*card, shows.asks.clone())),
            _ => None,
        });
        assert_eq!(cards.len(), 1);
        cards.remove(0)
    }

    fn person_answers(&mut self, answer: Answer) {
        let (card, _) = self.card();
        self.hears(Heard::Answered { card, answer, choice: 0 });
    }

    /// The client `conn` asks for `app` and the person lets it.
    #[track_caller]
    fn is_granted(&mut self, conn: Conn, app: &str) -> String {
        let asks = json!({"name": "request_access", "arguments": {"app": app}});
        let id = self.requests(conn, "tools/call", &asks);
        while self.does.iter().any(|does| matches!(does, Does::Card { .. })) {
            self.person_answers(Answer::Allowed);
        }
        let words = self.text(conn, id);
        assert!(words.contains(app), "{words}");
        words
    }

    /// The app `app` is reached, and says hello with `marks`.
    #[track_caller]
    fn app_runs(&mut self, app: &App, marks: Vec<Mark>) -> Link {
        let reached = self.take(|does| match does {
            Does::Reach { app } => Some(app.clone()),
            _ => None,
        });
        assert_eq!(reached, std::slice::from_ref(&app.key));
        self.conns += 1;
        let link = Link(self.conns);
        let app = app.key.clone();
        self.hears(Heard::Reached { app, link: Ok(link), process: Some(900) });
        let message =
            FromApp::Hello { version: VERSION, windows: vec![], documents: vec![], marks };
        self.hears(Heard::App { link, message: Box::new(message) });
        link
    }

    #[track_caller]
    fn app_gets(&mut self, link: Link) -> Call {
        let calls = self.take(|does| match does {
            Does::Tell { link: to, message: ToApp::Call(call) } if *to == link => {
                Some(call.clone())
            }
            _ => None,
        });
        assert_eq!(calls.len(), 1);
        calls.into_iter().next().unwrap()
    }

    fn passes(&mut self, time: Duration) {
        let until = self.now.after(time);
        while self.broker.next_tick() <= until.tick {
            let next = self.broker.next_tick();
            self.now = self.now.after(next.saturating_sub(self.now.tick));
            self.hears(Heard::Ticked);
            assert!(self.broker.next_tick() > self.now.tick, "a time that came comes again");
        }
        self.now = until;
    }

    /// The person types `actions` at the prompt: its connection.
    fn typed(&mut self, greeting: Greeting) -> Conn {
        self.asked += 1;
        let number = 5000 + self.asked;
        let vouches = self.greets(lineage(shell()), Greeting::Typed(number));
        let asked = self.take(|does| match does {
            Does::Typed { serial, process: TERMINAL, terminal: PTS } => Some(*serial),
            _ => None,
        });
        assert_eq!(asked.len(), 1);
        self.hears(Heard::WasTyped { serial: asked[0], typed: true });
        assert_eq!(self.lines(vouches), [json!("typed")]);
        assert!(self.is_closed(vouches));
        self.hears(Heard::Left { conn: vouches });
        self.greets(actions(number, shell()), greeting)
    }

    /// What the person's own request `ask` is answered.
    fn managed(&mut self, ask: &Value) -> Vec<Value> {
        let conn = self.typed(Greeting::Manage);
        self.answers(conn, ask)
    }

    /// What the request `ask` is answered that Settings makes.
    fn shown(&mut self, ask: &Value) -> Vec<Value> {
        let conn = self.settings();
        self.answers(conn, ask)
    }

    /// A connection of Settings', which runs as the process 210.
    fn settings(&mut self) -> Conn {
        let settings = process(210, "/system/commands/settings", SETTINGS);
        let authd = Process { user: 0, login: 0, ..process(5, "/system/commands/authd", AUTHD) };
        self.greets(actions(211, vec![settings, authd]), Greeting::Manage)
    }

    /// All that `ask` on the connection `conn` is answered.
    fn answers(&mut self, conn: Conn, ask: &Value) -> Vec<Value> {
        self.says(conn, ask);
        let mut lines = self.lines(conn);
        while !self.is_closed(conn) {
            self.hears(Heard::Written { conn });
            assert!(self.broker.next_tick() <= self.now.tick, "nothing more comes: {lines:?}");
            self.hears(Heard::Ticked);
            lines.extend(self.lines(conn));
        }
        lines
    }
}

fn lists_notes() -> Value {
    json!({"name": "notes_note_list", "arguments": {}})
}

#[test]
fn a_client_is_named_once_the_session_and_the_apps_are_known() {
    let mut world = World::starting("first");
    let conn = world.greets(agent(310), Greeting::Mcp);
    assert_eq!(world.does, [Does::Hold { conn, on: true }]);
    world.hears(Heard::Session(SCREEN));
    world.hears(Heard::Terminal(TERMINAL));
    assert_eq!(world.does.len(), 1, "without the apps it would have none");
    world.hears(Heard::Installed(catalog(vec![notes()])));
    assert_eq!(world.does.last(), Some(&Does::Hold { conn, on: false }));
    // Its end is watched, and that of each process bundled was asked about.
    let watched = world.take(|does| match does {
        Does::Watch { process } => Some(*process),
        _ => None,
    });
    assert_eq!(watched, [310, SHELL, 310]);
}

#[test]
fn a_call_goes_through_the_person_and_the_app_and_back() {
    let mut world = World::new("whole");
    let conn = world.client(agent(310));
    let tools = world.asks(conn, "tools/list", &json!({}));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 3);
    let words = world.is_granted(conn, "notes");
    // The names are those the client has from now on.
    assert!(words.contains("notes_note_list"), "{words}");
    let tools = world.asks(conn, "tools/list", &json!({}));
    assert!(tools.to_string().contains("notes_note_list"));

    let id = world.requests(conn, "tools/call", &lists_notes());
    let link = world.app_runs(&notes(), Vec::new());
    let call = world.app_gets(link);
    assert_eq!((call.action.as_str(), call.go), ("note.list", Go::Run));
    let end = End::Value { value: json!({"names": ["Milk"]}) };
    let message = FromApp::Ended { call: call.call, end, touched: Vec::new() };
    world.hears(Heard::App { link, message: Box::new(message) });
    let text = world.text(conn, id);
    assert!(text.contains("Milk"), "{text}");

    // The log has it, for the person alone.
    let log = world.managed(&json!({"ask": "log"}));
    assert!(log.iter().any(|line| line.to_string().contains("note.list")), "{log:?}");
    assert_eq!(log.last(), Some(&json!({"say": "end"})));
    let listed = world.managed(&json!({"ask": "list"}));
    assert_eq!(listed[0]["app"], "org.example.notes");
    // Settings shows them both to the person, and changes nothing.
    assert_eq!(world.shown(&json!({"ask": "log"})), log);
    assert_eq!(world.shown(&json!({"ask": "list"})), listed);
    let other = world.shown(&json!({"ask": "log", "client": "somebody else"}));
    assert_eq!(other, [json!({"say": "end"})]);
    for ask in [json!({"ask": "remote", "on": true}), json!({"ask": "stop", "on": true})] {
        assert_eq!(world.shown(&ask)[0]["why"], actions::manage::TYPE_IT, "{ask}");
    }
    let taken = world.shown(&json!({"ask": "remove", "client": "Terminal's client"}));
    assert_eq!(taken[0]["why"], actions::manage::TYPE_IT);
    assert_eq!(world.managed(&json!({"ask": "list"})), listed);
}

#[test]
fn a_client_that_is_refused_hears_why_when_it_asks_something() {
    let mut world = World::new("refused");
    // Nothing the system started is above it.
    let above = vec![process(310, "/home/ada/agent", OTHER)];
    let conn = world.greets(actions(900, above), Greeting::Mcp);
    world.says(conn, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    assert!(world.lines(conn).is_empty());
    let answer = world.asks(conn, "tools/list", &json!({}));
    assert!(!answer["error"]["message"].as_str().unwrap().is_empty());
    assert!(world.is_closed(conn));
}

#[test]
fn a_connection_that_says_nothing_is_ended() {
    let mut world = World::new("silent");
    let silent = world.connects(agent(310));
    let refused = world.greets(over_ssh(320), Greeting::Mcp);
    world.passes(GREETS_WITHIN - Duration::from_secs(1));
    assert!(!world.is_closed(silent) && !world.is_closed(refused));
    world.passes(Duration::from_secs(1));
    assert!(world.is_closed(silent) && world.is_closed(refused));
}

#[test]
fn one_program_does_not_take_every_connection() {
    let mut world = World::new("many");
    let conns: Vec<Conn> =
        (0..CONNS_OF_ONE).map(|_| world.greets(agent(310), Greeting::Mcp)).collect();
    let is_let_in = |world: &mut World, process| {
        let conn = world.greets(agent(process), Greeting::Mcp);
        let answer = world.asks(conn, "ping", &json!({}));
        if answer["error"]["message"] != TOO_MANY {
            return true;
        }
        assert!(world.is_closed(conn));
        world.hears(Heard::Left { conn });
        false
    };
    assert!(!is_let_in(&mut world, 310));
    // Others come in, up to what the service holds of all.
    let others = (1..).take_while(|other| is_let_in(&mut world, 400 + other)).count();
    assert_eq!(others, CONNS_MOST - CONNS_OF_ONE);
    assert!(conns.iter().all(|conn| !world.is_closed(*conn)));
    // One that left makes room.
    world.hears(Heard::Left { conn: conns[0] });
    assert!(is_let_in(&mut world, 310));
}

#[test]
fn a_connection_too_many_is_told_so_in_what_it_speaks() {
    let mut world = World::new("too-many");
    for _ in 0..CONNS_OF_ONE {
        world.connects(agent(310));
    }
    let manages = world.greets(agent(310), Greeting::Manage);
    assert_eq!(world.lines(manages), [json!({"say": "error", "why": TOO_MANY})]);
    assert!(world.is_closed(manages));
    let types = world.greets(agent(310), Greeting::Typed(9));
    assert_eq!(world.lines(types), [json!("not typed")], "the line runs all the same");
    // Those that say nothing keep nobody else from hearing it.
    let more: Vec<Conn> = (2..REFUSED_MOST).map(|_| world.connects(agent(310))).collect();
    assert!(more.iter().all(|conn| !world.is_closed(*conn)));
    let last = world.connects(agent(310));
    let said = world.lines(last);
    assert_eq!(said[0]["error"]["message"], TOO_MANY);
    assert_eq!(said[0].get("id"), None, "it asked nothing");
    assert!(world.is_closed(last));
    world.passes(GREETS_WITHIN);
    assert!(more.iter().all(|conn| world.is_closed(*conn)));
}

#[test]
fn a_client_is_named_though_a_process_above_it_ended_before_bundled_answered() {
    let mut world = World::new("ended-asked");
    let conn = Conn(700);
    world.broker.hears(Heard::Connected { conn, lineage: agent(310) }, world.now);
    world.broker.hears(Heard::Greeted { conn, greeting: Greeting::Mcp }, world.now);
    let asked = |world: &mut World| {
        let asked = world.broker.does().into_iter().find_map(|does| match does {
            Does::RunOf { process } => Some(process),
            _ => None,
        });
        asked.expect("bundled is asked about a process")
    };
    let process = asked(&mut world);
    world.broker.hears(Heard::Ended { process }, world.now);
    assert_eq!(asked(&mut world), process, "it is asked about again");
    world.hears(Heard::Run { process, run: None });
    let tools = world.asks(conn, "ping", &json!({}));
    assert!(tools["result"].is_object(), "{tools}");
}

#[test]
fn an_app_that_asks_for_the_service_is_reached_once_bundled_said_which_it_is() {
    let mut world = World::starting("app-wants");
    let run = Run { app: notes().key, name: "Notes".into(), launched: true, clients: vec![] };
    // The window server says so as the service starts, before bundled said
    // which apps there are.
    world.broker.hears(Heard::AppWants { process: 700 }, world.now);
    assert_eq!(world.broker.does(), []);
    world.is_told_of(vec![notes(), mail()]);
    let asks = |world: &mut World, process, run| {
        let mut world_does = world.broker.does();
        world_does.extend(std::mem::take(&mut world.does));
        world.broker.hears(Heard::AppWants { process }, world.now);
        world_does.extend(world.broker.does());
        let asked = |does: &Does| matches!(does, Does::RunOf { process: of } if *of == process);
        assert!(world_does.iter().any(asked), "{world_does:?}");
        world.broker.hears(Heard::Run { process, run }, world.now);
        world.broker.does()
    };
    // Bundled of these tests says at once that a process is no app.
    assert_eq!(asks(&mut world, 701, None), []);
    assert_eq!(asks(&mut world, 702, Some(run)), [Does::Reach { app: notes().key }]);
    // What was found out of a process holds as long as it runs.
    world.broker.hears(Heard::AppWants { process: 701 }, world.now);
    assert_eq!(world.broker.does(), []);
}

#[test]
fn a_no_for_good_to_what_a_mark_is_on_is_kept_at_once() {
    let mut world = World::new("kept-at-once");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    world.requests(conn, "tools/call", &lists_notes());
    let mark = Mark {
        number: 1,
        item: "Milk".into(),
        action: "note.set-pinned".into(),
        by: MarkBy::Client { name: "Terminal's client".into() },
        at: NOW.wall - 60,
    };
    let link = world.app_runs(&notes(), vec![mark]);
    let held = Held::Marked { wants: consent::Wants::Send, address: None, marks: vec![1] };
    let message = FromApp::Ask(Ask { ask: 1, follows: None, held });
    world.hears(Heard::App { link, message: Box::new(message) });
    let kept = world.folder.path.join("marks.json");
    assert!(!kept.exists());
    world.person_answers(Answer::Never);
    let kept = std::fs::read_to_string(kept).unwrap();
    assert!(kept.contains("\"refused\":[[1,"), "{kept}");
}

#[test]
fn a_client_hears_of_the_apps_it_was_given_and_of_no_other() {
    let mut world = World::new("own-part");
    let nothing = world.client(agent(310));
    let notes_only = world.client(agent(320));
    world.is_granted(notes_only, "notes");
    world.lines(notes_only);
    let version = |app: App, version: &str| App { version: version.into(), ..app };
    // An app that comes, one that is updated, and one that goes.
    for apps in [vec![notes(), mail(), assistant()], vec![notes(), version(mail(), "9.0")], {
        vec![notes()]
    }] {
        world.hears(Heard::Installed(catalog(apps)));
        world.passes(Duration::from_secs(2));
        assert_eq!(world.lines(nothing), [] as [Value; 0]);
        assert_eq!(world.lines(notes_only), [] as [Value; 0]);
    }
    for apps in [vec![version(notes(), "9.0"), mail()], vec![mail()]] {
        world.hears(Heard::Installed(catalog(apps)));
        world.passes(Duration::from_secs(2));
        assert_eq!(world.lines(nothing), [] as [Value; 0]);
        let said = world.lines(notes_only);
        let tools = |line: &Value| line["method"] == "notifications/tools/list_changed";
        assert!(said.iter().any(tools), "{said:?}");
    }
}

#[test]
fn only_the_person_ends_the_marks_of_a_client_by_taking_an_app_back() {
    for types in [true, false] {
        let mut world = World::new(&format!("marks-back-{types}"));
        let conn = world.client(agent(310));
        world.is_granted(conn, "notes");
        world.requests(conn, "tools/call", &lists_notes());
        let link = world.app_runs(&notes(), Vec::new());
        world.app_gets(link);
        let shows = json!({"name": "notes_note_show", "arguments": {"note": "7"}});
        world.requests(conn, "tools/call", &shows);
        world.app_gets(link);
        let client = world.managed(&json!({"ask": "list"}))[0]["client"].clone();
        let mark = Mark {
            number: 1,
            item: "Milk".into(),
            action: "note.show".into(),
            by: MarkBy::Client { name: client.as_str().unwrap().into() },
            at: NOW.wall,
        };
        world.hears(Heard::App {
            link,
            message: Box::new(FromApp::Marks { left: vec![mark], ended: Vec::new() }),
        });
        let ask = json!({"ask": "remove", "client": client, "app": "notes"});
        if types {
            world.managed(&ask);
        } else {
            let conn = world.greets(agent(310), Greeting::Manage);
            world.says(conn, &ask);
        }
        let ends = Does::Tell { link, message: ToApp::EndMarks { marks: vec![1] } };
        assert_eq!(world.does.contains(&ends), types, "{:?}", world.does);
    }
}

#[test]
fn programs_of_other_sign_ins_wait_for_the_persons_yes_on_a_card() {
    let mut world = World::new("remote");
    let refused = world.greets(over_ssh(320), Greeting::Mcp);
    let answer = world.asks(refused, "tools/list", &json!({}));
    assert_eq!(answer["error"]["message"], REMOTES_ARE_OFF);

    for (answer, last) in [(Answer::Refused, "error"), (Answer::Allowed, "end")] {
        let conn = world.typed(Greeting::Manage);
        world.says(conn, &json!({"ask": "remote", "on": true}));
        assert!(world.lines(conn).is_empty(), "the person has not answered");
        world.person_answers(answer);
        assert_eq!(world.lines(conn).last().unwrap()["say"], last);
        world.hears(Heard::Left { conn });
    }
    assert_eq!(world.managed(&json!({"ask": "remote"}))[0]["on"], true);

    let far = world.client(over_ssh(330));
    let near = world.client(agent(310));
    assert_eq!(world.managed(&json!({"ask": "remote", "on": false}))[0]["on"], false);
    assert!(world.is_closed(far) && !world.is_closed(near));
}

#[test]
fn a_card_of_the_persons_own_request_goes_with_its_connection() {
    let mut world = World::new("gives-up");
    let conn = world.typed(Greeting::Manage);
    world.says(conn, &json!({"ask": "remote", "on": true}));
    let (card, _) = world.card();
    world.hears(Heard::Left { conn });
    assert_eq!(world.does.last(), Some(&Does::Withdraw { card }));
    // An answer that was on its way allows nothing.
    world.hears(Heard::Answered { card, answer: Answer::Allowed, choice: 0 });
    assert_eq!(world.managed(&json!({"ask": "remote"}))[0]["on"], false);
}

#[test]
fn only_the_person_typing_reads_what_clients_did() {
    let mut world = World::new("not-typed");
    for ask in [json!({"ask": "list"}), json!({"ask": "log"}), json!({"ask": "remote", "on": true})]
    {
        let conn = world.greets(agent(310), Greeting::Manage);
        world.says(conn, &ask);
        let lines = world.lines(conn);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["say"], "error");
        assert!(world.is_closed(conn));
        world.hears(Heard::Left { conn });
    }
}

#[test]
fn a_program_takes_back_only_a_grant_and_learns_nothing_by_it() {
    let mut world = World::new("program-removes");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let asks = json!({"name": "request_access", "arguments": {"app": "mail"}});
    world.requests(conn, "tools/call", &asks);
    world.person_answers(Answer::Never);
    let id = world.requests(conn, "tools/call", &lists_notes());
    let refusals = |world: &mut World| {
        let list = world.managed(&json!({"ask": "list"}));
        list.into_iter().filter(|line| line["say"] == "refusal").collect::<Vec<_>>()
    };
    let kept = refusals(&mut world);
    assert!(!kept.is_empty());

    let name = "Terminal's client";
    let mut heard: Vec<Vec<Value>> = Vec::new();
    for ask in [
        json!({"ask": "remove", "client": "Nobody"}),
        json!({"ask": "remove", "client": "Terminal's client (refused)"}),
        json!({"ask": "remove", "client": name, "app": "Mail"}),
        json!({"ask": "remove", "client": name, "app": "Notes"}),
        json!({"ask": "remove", "client": name}),
    ] {
        let program = world.greets(agent(320), Greeting::Manage);
        world.says(program, &ask);
        heard.push(world.lines(program));
        assert!(world.is_closed(program));
        world.hears(Heard::Left { conn: program });
    }
    assert_eq!(heard[0].len(), 2, "{heard:?}");
    assert_eq!((&heard[0][0]["say"], &heard[0][1]["say"]), (&json!("done"), &json!("end")));
    assert!(heard.iter().all(|one| *one == heard[0]), "{heard:?}");
    assert_eq!(world.text(conn, id), Told::TakenBack.to_string());
    let left = world.managed(&json!({"ask": "list"}));
    assert!(left.iter().all(|line| line["say"] != "grant"), "{left:?}");
    assert_eq!(refusals(&mut world), kept);

    let log = world.managed(&json!({"ask": "log"}));
    let took = |line: &&Value| {
        line["result"].as_str().is_some_and(|result| result.starts_with("took back"))
    };
    let by: Vec<&Value> = log.iter().filter(took).map(|line| &line["client"]).collect();
    assert_eq!(by, [name, name], "the app, and then the rest");
}

#[test]
fn a_long_log_is_read_a_part_at_a_turn() {
    let world = World::new("long-log");
    let World { folder, .. } = world;
    let mut log = crate::log::Log::open(&Store::new(folder.dir())).unwrap();
    for _ in 0..100 {
        let what = What::Read { what: "x".repeat(200) };
        let app = InApp { key: notes().key, name: "Notes".into() };
        log.write(Record { at: NOW.wall, by: By::App, app: Some(app), what }).unwrap();
    }
    let path = folder.path.join("log/2026-12-22.jsonl");
    let some = std::fs::read(&path).unwrap();
    std::fs::write(&path, some.repeat(40)).unwrap();
    let mut world = World::on(folder);
    world.is_told_of(vec![notes()]);
    world.passes(Duration::ZERO);

    // None of it is of the app that is asked about.
    let conn = world.typed(Greeting::Manage);
    world.says(conn, &json!({"ask": "log", "app": "mail"}));
    let mut turns = 0;
    while !world.is_closed(conn) {
        assert!(world.broker.next_tick() <= world.now.tick, "the next part is due");
        world.hears(Heard::Ticked);
        turns += 1;
    }
    assert!(turns > 3, "{turns}");
    assert_eq!(world.lines(conn), [json!({"say": "end"})]);
}

#[test]
fn the_shell_that_turns_other_sign_ins_on_is_known_until_it_ends() {
    let mut world = World::new("remote-shell");
    let conn = world.typed(Greeting::Manage);
    // Whose it is was asked before, and watched for as long as that counts.
    world.does.clear();
    world.says(conn, &json!({"ask": "remote", "on": true}));
    world.person_answers(Answer::Allowed);
    let watch = Does::Watch { process: SHELL };
    assert!(world.does.contains(&watch), "{:?}", world.does);
    assert_eq!(world.broker.state.clients.iter().count(), 1);
    world.hears(Heard::Ended { process: SHELL });
    assert_eq!(world.broker.state.clients.iter().count(), 0);
}

#[test]
fn taking_an_app_back_ends_what_the_client_does_there() {
    let mut world = World::new("back");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let id = world.requests(conn, "tools/call", &lists_notes());
    let link = world.app_runs(&notes(), Vec::new());
    let call = world.app_gets(link);
    let client = world.managed(&json!({"ask": "list"}))[0]["client"].clone();
    let done = world.managed(&json!({"ask": "remove", "client": client}));
    assert_eq!(done[0]["say"], "done", "{done:?}");
    assert!(!world.text(conn, id).is_empty());
    let cancel = Does::Tell { link, message: ToApp::Cancel { call: call.call } };
    assert!(world.does.contains(&cancel), "{:?}", world.does);
    // The client is still there, with nothing.
    let tools = world.asks(conn, "tools/list", &json!({}));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 3);
}

#[test]
fn an_app_taken_back_on_a_full_disk_says_that_it_holds_until_a_restart_and_the_list_does_too() {
    let mut world = World::new("back-full");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let in_the_way = world.folder.path.join("grants.json");
    let _ = std::fs::remove_file(&in_the_way);
    std::fs::create_dir_all(&in_the_way).unwrap();
    let client = world.managed(&json!({"ask": "list"}))[0]["client"].clone();
    let done = world.managed(&json!({"ask": "remove", "client": client}));
    let said = Value::from(done).to_string();
    assert!(said.contains("only until the desktop starts again"), "{said}");
    let tools = world.asks(conn, "tools/list", &json!({}));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 3, "it holds all the same");
    let not_kept = |world: &mut World| {
        let list = world.managed(&json!({"ask": "list"}));
        list.iter().any(|line| line["say"] == "not-kept")
    };
    assert!(not_kept(&mut world));
    std::fs::remove_dir(&in_the_way).unwrap();
    world.passes(Duration::from_secs(120));
    assert!(!not_kept(&mut world), "it is written once the disk has room");
}

#[test]
fn a_program_that_ended_takes_its_grants_and_connections_with_it() {
    let mut world = World::new("ended");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    world.hears(Heard::Ended { process: 310 });
    assert!(world.is_closed(conn));
    assert_eq!(world.managed(&json!({"ask": "list"})), [json!({"say": "end"})]);
}

#[test]
fn an_app_that_was_removed_keeps_nothing_also_while_the_service_did_not_run() {
    let mut world = World::starting("removed");
    world.is_told_of(vec![notes(), assistant()]);
    let runs = Run {
        app: assistant().key,
        name: "Assistant".into(),
        launched: true,
        clients: vec![OTHER],
    };
    world.broker.runs.insert(600, Known::App(runs));
    let own = vec![process(600, "/applications/assistant/assistant", OTHER)];
    let conn = world.client(actions(601, own));
    world.is_granted(conn, "notes");
    let kept = |world: &mut World| world.managed(&json!({"ask": "list"})).len() - 1;
    assert_eq!(kept(&mut world), 1);

    let World { folder, .. } = world;
    let mut world = World::on(folder);
    world.is_told_of(vec![notes(), assistant()]);
    assert_eq!(kept(&mut world), 1);
    let World { folder, .. } = world;
    let mut world = World::on(folder);
    world.is_told_of(vec![notes()]);
    assert_eq!(kept(&mut world), 0);
}

#[test]
fn a_locked_session_shows_no_first_card() {
    let mut world = World::new("locked");
    let conn = world.client(agent(310));
    world.hears(Heard::Locked(true));
    let asks = json!({"name": "request_access", "arguments": {"app": "notes"}});
    world.requests(conn, "tools/call", &asks);
    // The desktop keeps the card until the person is back.
    let (card, _) = world.card();
    world.hears(Heard::Answered { card, answer: Answer::Away, choice: 0 });
    assert!(world.does.iter().any(|does| matches!(does, Does::Write { .. })));
}

#[test]
fn the_secure_screen_hears_which_client_had_an_app_ask() {
    let mut world = World::new("asks");
    let asks = |world: &mut World, app: &str| {
        world.hears(Heard::WhoAsks { serial: 9, app: app.into() });
        let mut said = world.take(|does| match does {
            Does::Left { serial: 9, left } => Some(left.clone()),
            _ => None,
        });
        assert_eq!(said.len(), 1);
        said.remove(0)
    };
    assert_eq!(asks(&mut world, "org.example.notes"), None);
    assert_eq!(asks(&mut world, "org.example.nobody"), None);

    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    world.requests(conn, "tools/call", &lists_notes());
    let mark = Mark {
        number: 1,
        item: "Milk".into(),
        action: "note.set-pinned".into(),
        by: MarkBy::Client { name: "Terminal's client".into() },
        at: NOW.wall - 60,
    };
    world.app_runs(&notes(), vec![mark]);
    let left = WhoLeft {
        who: None,
        name: "Terminal's client".into(),
        command: "note.set-pinned".into(),
        ago: 60,
    };
    assert_eq!(asks(&mut world, "org.example.notes"), Some(left));
}

#[test]
fn a_call_that_waits_for_a_card_is_a_task_for_a_client_that_takes_one() {
    let mut world = World::new("waiting-task");
    let conn = world.client(agent(310));
    let asks = json!({
        "name": "request_access",
        "arguments": {"app": "notes"},
    });
    let id = world.requests(conn, "tools/call", &asks);
    while world.does.iter().any(|does| matches!(does, Does::Card { .. })) {
        world.person_answers(Answer::Allowed);
    }
    world.text(conn, id);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities":
            {"extensions": {"io.modelcontextprotocol/tasks": {}}},
    });
    let mut call = lists_notes();
    call["_meta"] = meta;
    // The app is not there yet, so the call waits.
    let answer = world.asks(conn, "tools/call", &call);
    assert_eq!(answer["result"]["resultType"], "task", "{answer}");
}
