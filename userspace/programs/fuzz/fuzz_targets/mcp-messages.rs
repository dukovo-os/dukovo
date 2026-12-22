// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The MCP server's reading of what a client sends (the `mcp` crate,
//! ADR 0692): any bytes, as lines on a pipe and as one message or batch
//! with HTTPS headers, to a server that has everything and answers
//! whatever it is asked. Nothing panics, every line written is one JSON
//! value, and what a client can make grow stays within its bounds, also
//! where the client reads nothing before the server stops reading.
//!
//! The input's first byte picks how the server and the client behave
//! ([`Way`]). The rest is what the client sends, and its length decides
//! whether the costly bounds are tried too.

#![forbid(unsafe_code)]
#![no_main]

use std::cell::Cell;
use std::time::UNIX_EPOCH;

use libfuzzer_sys::fuzz_target;
use mcp::connection::{Connection, Event, LISTED_BYTES, OPEN_MAX, QUEUE_BYTES, QUEUE_MAX};
use mcp::content::{Block, Implementation};
use mcp::elicit::{
    Binding, CHOICES_MAX, Choice, Forms, InputRequired, KEY, NotAsked, Retry, SPENT_EACH, SPENT_MAX,
};
use mcp::page::{PAGE_BYTES, PAGE_ITEMS};
use mcp::prompt::{Argument, COMPLETION_MAX, Prompt, PromptMessage, Role};
use mcp::protocol::{CLIENT_WORD_MAX, Headers, Reply, Step};
use mcp::resource::{Body, Contents, Resource, ResourceTemplate};
use mcp::rpc::{BATCH_MAX, MESSAGE_MAX};
use mcp::seal::{SEALED_MAX, Sealer};
use mcp::server::{Capabilities, Exchange, Failure, Server, Turn};
use mcp::stdio::Stdio;
use mcp::subscribe::{Change, SUBSCRIPTIONS_MAX, URIS_MAX};
use mcp::tasks::{State, TASKS_EACH, TASKS_MAX, Tasks};
use mcp::tool::{Tool, ToolResult};
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};

/// The client on the pipe.
const CLIENT: &str = "c0";
/// How many clients ask for tasks and answer forms: enough that a store's
/// total is reached and not only each one's share.
const CLIENTS: usize = 20;
/// One length of input in so many tries the bounds that take a tenth of a
/// second and more to reach. An input the fuzzer makes from such a one has
/// mostly another length, so nearly all of them stay quick.
const COSTLY: usize = 64;
/// The messages and events that may wait past [`QUEUE_MAX`]: what the
/// server says of the open requests and the subscriptions, and what the
/// last batch read comes to.
const OWN_MAX: usize = 4 * (OPEN_MAX + SUBSCRIPTIONS_MAX + BATCH_MAX);
/// The most bytes this server puts into one of those, beside what it says
/// back of the client's own.
const OWN_BYTES: usize = 8 * 1024;
/// How many lists of a server with much to list are long: more than the
/// queue has room for. Each takes a tenth of a second here, so once the
/// client has been stopped by them the rest are short.
const LONG_LISTS: usize = 12;

/// How a run goes: the input's first byte, and whether the rest has a
/// length that tries the costly bounds.
#[derive(Clone, Copy)]
struct Way(u8, bool);

impl Way {
    /// How many bytes the client writes at a time.
    fn piece(self) -> usize {
        usize::from(self.0) + 1
    }

    /// The client reads each message as it comes, and not only once the
    /// server has stopped reading.
    fn reads(self) -> bool {
        self.0 % 4 != 3
    }

    /// The server's lists are long, for a client that lets them wait.
    fn is_long(self) -> bool {
        self.1 && self.0 & 0x1f == 0x13
    }

    /// Tasks and answered forms gather, one with each byte.
    fn gathers(self) -> bool {
        self.1 && self.0 == 0
    }

    /// The server takes what it is to do as it comes.
    fn serves(self) -> bool {
        self.0 & 0x20 == 0
    }

    /// The longest message the server takes.
    fn message_max(self) -> usize {
        if self.0 & 0x40 == 0 { MESSAGE_MAX } else { 256 }
    }

    fn is_multiple_of(self, of: u8) -> bool {
        self.0.is_multiple_of(of)
    }
}

struct Everything {
    sealer: Sealer,
    way: Way,
    long_lists: Cell<usize>,
}

impl Server for Everything {
    fn about(&self) -> Implementation {
        Implementation { name: "fuzzed".into(), version: "1".into(), ..Implementation::default() }
    }

    fn instructions(&self) -> String {
        String::new()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            tools: true,
            tools_changed: true,
            prompts: true,
            prompts_changed: true,
            resources: true,
            resources_changed: true,
            resources_subscribe: true,
            completions: true,
            tasks: true,
            skills: true,
        }
    }

    fn list_ttl_ms(&self) -> u64 {
        1
    }

    fn signs_every_result(&self) -> bool {
        true
    }

    fn message_max(&self) -> usize {
        self.way.message_max()
    }

    fn cursors(&self) -> Option<(&Sealer, &[u8])> {
        Some((&self.sealer, CLIENT.as_bytes()))
    }

    fn tools(&self) -> Vec<Tool> {
        let is_long = self.long_lists.get() > 0;
        // Two of the long ones fill most of a page.
        let length = if is_long {
            self.long_lists.set(self.long_lists.get() - 1);
            PAGE_BYTES / 2 - 1024
        } else {
            0
        };
        ["t", "u"]
            .map(|name| Tool {
                name: name.into(),
                title: None,
                description: "x".repeat(length),
                input: json!({ "type": "object" }),
                output: None,
                annotations: Default::default(),
                icons: Vec::new(),
            })
            .into()
    }

    fn resources(&self) -> Vec<Resource> {
        vec![Resource { uri: "a:1".into(), name: "1".into(), ..Resource::default() }]
    }

    fn templates(&self) -> Vec<ResourceTemplate> {
        vec![ResourceTemplate::default(); PAGE_ITEMS + 1]
    }

    fn prompts(&self) -> Vec<Prompt> {
        let argument = Argument { name: "a".into(), required: true, ..Argument::default() };
        vec![Prompt { name: "p".into(), arguments: vec![argument], ..Prompt::default() }]
    }
}

/// The server, and what it keeps for its clients.
struct World {
    way: Way,
    server: Everything,
    tasks: Tasks,
    forms: Forms,
    /// How often it served.
    rounds: usize,
    /// Each task made, after its owner.
    made: Vec<(String, String)>,
    /// How many answers of each client were taken, all at one instant.
    answered: [usize; CLIENTS],
}

impl World {
    /// The question a call is answered with.
    fn asks(&self, binding: &Binding<'_>, choices: usize) -> Result<InputRequired, NotAsked> {
        let choice = |n: usize| Choice { value: n.to_string(), title: n.to_string() };
        let choices: Vec<Choice> = (0..choices).map(choice).collect();
        let asked = self.forms.ask(binding, KEY, "?", &choices, UNIX_EPOCH);
        assert_eq!(matches!(asked, Err(NotAsked::TooMany)), choices.len() > CHOICES_MAX);
        if let Ok(asked) = &asked {
            assert!(asked.state.len() <= SEALED_MAX);
        }
        asked
    }

    /// What the server does about `step`.
    fn reply(&mut self, step: &Step) -> Result<Reply, Failure> {
        let Way(pick, _) = self.way;
        if pick.is_multiple_of(7) {
            return Err(Failure::NoResource("a:1".into()));
        }
        Ok(match step {
            Step::Call { name, arguments, .. } => match pick % 3 {
                0 => {
                    let binding = Binding { client: CLIENT, tool: name, arguments };
                    let asked = self.asks(&binding, usize::from(pick));
                    Reply::Input(asked.map_err(|_| Failure::Internal("not asked".into()))?)
                }
                1 => match self.tasks.create(CLIENT, UNIX_EPOCH) {
                    Ok(task) => Reply::Task(Box::new(task.clone())),
                    Err(_) => Reply::Done,
                },
                _ => {
                    let link = Resource { uri: "a:1".into(), ..Resource::default() };
                    Reply::Tool(ToolResult::value(json!([pick]), true).with_link(link))
                }
            },
            Step::Read(uri) => Reply::Contents(vec![Contents {
                uri: uri.clone(),
                mime_type: None,
                body: Body::Blob(vec![pick]),
            }]),
            Step::Prompt { .. } => {
                let message = PromptMessage { role: Role::User, content: Block::Text("x".into()) };
                Reply::Prompt { description: None, messages: vec![message] }
            }
            Step::Complete(_) => Reply::Completion(vec!["x".into(); usize::from(pick)]),
            Step::Task(request) => match self.tasks.serve(CLIENT, request, UNIX_EPOCH) {
                Ok(served) => Reply::Served(served),
                Err(_) => return Err(Failure::Params("no task".into())),
            },
            _ => Reply::Done,
        })
    }

    /// Does what the connection asks.
    fn serve(&mut self, connection: &mut Connection) {
        let way = self.way;
        while let Some(event) = connection.next_event() {
            let (key, step, retry) = match event {
                Event::Request { key, step, retry, .. } => (key, step, retry),
                Event::Unsubscribed(uri) => {
                    assert!(connection.resource_subscriptions().all(|held| held != uri));
                    continue;
                }
                Event::Canceled { key, .. } => {
                    assert!(!connection.answer(&self.server, key, Ok(Reply::Done)));
                    continue;
                }
            };
            if let Some(retry) = retry {
                let none = Map::new();
                let binding = Binding { client: CLIENT, tool: "t", arguments: &none };
                // The client was sent no state before it wrote this.
                assert_eq!(self.forms.answer(&binding, KEY, &retry, UNIX_EPOCH), None);
            }
            connection.progress(key, f64::from(way.0) / 100.0, Some("on"));
            match &step {
                Step::Listen(filter) if !way.is_multiple_of(5) => {
                    connection.acknowledge(key, filter);
                    if way.is_multiple_of(11) {
                        connection.end_subscription(&self.server, key);
                    }
                }
                // Left open, so that requests gather and may be canceled.
                _ if way.is_multiple_of(13) => {}
                _ => {
                    let made = self.reply(&step);
                    connection.answer(&self.server, key, made);
                }
            }
        }
        for change in [Change::Tools, Change::Resource("a:1".into())] {
            connection.changed(&self.server, &change);
        }
        if way.is_multiple_of(17) {
            connection.end_resource_subscription("a:1");
            assert!(connection.resource_subscriptions().all(|uri| uri != "a:1"));
        }
    }

    /// Makes one of the clients a task that ends, and has one answer a
    /// form. The next client's turn comes once one is past its share.
    fn keeps(&mut self, connection: &mut Connection) {
        let round = self.rounds;
        self.rounds += 1;
        let client = format!("c{}", round / (TASKS_EACH + 1) % CLIENTS);
        let made = self.tasks.create(&client, UNIX_EPOCH).map(|task| task.id().to_string());
        if let Ok(id) = made {
            if let Some(task) = self.tasks.set(&id, State::Canceled, None, UNIX_EPOCH) {
                connection.task_changed(task);
            }
            self.made.push((client, id));
        }
        let number = round / (SPENT_EACH + 1) % CLIENTS;
        let client = format!("c{number}");
        let none = Map::new();
        let binding = Binding { client: &client, tool: "t", arguments: &none };
        if let Ok(asked) = self.asks(&binding, 1) {
            let response = json!({ "action": "accept", "content": { KEY: "0" } });
            let responses = Map::from_iter([(KEY.to_string(), response)]);
            let retry = Retry { responses, state: asked.state };
            if self.forms.answer(&binding, KEY, &retry, UNIX_EPOCH).is_some() {
                self.answered[number] += 1;
            }
        }
    }

    /// Each client's tasks and spent states, and all of them, are within
    /// their bounds.
    fn check(&self) {
        let mut kept = [0; CLIENTS];
        for (number, kept) in kept.iter_mut().enumerate() {
            let client = format!("c{number}");
            let own = self.made.iter().filter(|(owner, _)| *owner == client);
            *kept = own.filter(|(owner, id)| self.tasks.get(owner, id).is_some()).count();
        }
        assert!(kept.iter().all(|kept| *kept <= TASKS_EACH), "{kept:?} tasks");
        assert!(kept.iter().sum::<usize>() <= TASKS_MAX, "{kept:?} tasks");
        assert!(self.answered.iter().all(|taken| *taken <= SPENT_EACH), "{:?}", self.answered);
        assert!(self.answered.iter().sum::<usize>() <= SPENT_MAX, "{:?}", self.answered);
    }
}

/// What `connection` holds for a client that sent `sent` bytes is within
/// its bounds.
fn check(connection: &Connection, sent: usize) {
    let held = connection.held();
    assert!(held.open <= OPEN_MAX, "{held:?}");
    assert!(held.subscriptions <= SUBSCRIPTIONS_MAX, "{held:?}");
    assert!(held.resources <= URIS_MAX, "{held:?}");
    assert!(held.listed <= LISTED_BYTES, "{held:?}");
    assert!(held.messages + held.events <= QUEUE_MAX + OWN_MAX, "{held:?}");
    // The page that passes the most is kept whole, in the queue and among
    // the answers that wait for the rest of their batch.
    let most = 2 * (QUEUE_BYTES + PAGE_BYTES) + OWN_MAX * (OWN_BYTES + sent);
    assert!(held.bytes <= most, "{held:?}");
    if let Some(info) = connection.client_info() {
        for word in [&info.name, &info.version] {
            assert!(word.chars().count() <= CLIENT_WORD_MAX, "{info:?}");
        }
    }
}

/// `line` is one JSON value on a line of its own, and a batch's holds no
/// more than a batch may.
fn check_line(line: &[u8]) {
    assert_eq!(line.iter().filter(|byte| **byte == b'\n').count(), 1);
    if line.starts_with(b"[") {
        let all: Vec<IgnoredAny> = serde_json::from_slice(line).expect("JSON");
        assert!((1..=BATCH_MAX).contains(&all.len()));
    } else {
        let _: IgnoredAny = serde_json::from_slice(line).expect("JSON");
    }
}

/// What a result lists is no longer than a list may be.
fn check_answer(answer: &Value) {
    for (list, most) in [
        ("/result/tools", PAGE_ITEMS),
        ("/result/resources", PAGE_ITEMS),
        ("/result/resourceTemplates", PAGE_ITEMS),
        ("/result/prompts", PAGE_ITEMS),
        ("/result/completion/values", COMPLETION_MAX),
    ] {
        let listed = answer.pointer(list).and_then(Value::as_array);
        assert!(listed.is_none_or(|listed| listed.len() <= most), "{list}");
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&pick, sent)) = data.split_first() else {
        return;
    };
    let (Ok(sealer), Ok(forms)) = (Sealer::new(), Forms::new()) else {
        return;
    };
    let way = Way(pick, sent.len().is_multiple_of(COSTLY));
    let mut world = World {
        way,
        server: Everything {
            sealer,
            way,
            long_lists: Cell::new(if way.is_long() { LONG_LISTS } else { 0 }),
        },
        tasks: Tasks::default(),
        forms,
        rounds: 0,
        made: Vec::new(),
        answered: [0; CLIENTS],
    };

    let mut pipe = Stdio::new();
    let mut rest = sent;
    while !rest.is_empty() {
        let cut = rest.len().min(way.piece());
        let taken = pipe.read(&world.server, &rest[..cut]);
        // Bytes are left behind only while too much waits.
        let stopped = taken < cut;
        assert!(!stopped || pipe.connection.is_busy());
        rest = &rest[taken..];
        check(&pipe.connection, sent.len());
        if way.serves() || stopped {
            world.serve(&mut pipe.connection);
        }
        if way.gathers() || world.rounds == 0 {
            world.keeps(&mut pipe.connection);
        }
        check(&pipe.connection, sent.len());
        if way.reads() || stopped {
            while let Some(line) = pipe.write() {
                check_line(&line);
            }
            assert_eq!(pipe.connection.held().messages, 0);
        }
        if stopped {
            world.server.long_lists.set(0);
        }
    }
    world.server.long_lists.set(0);
    world.serve(&mut pipe.connection);
    check(&pipe.connection, sent.len());
    world.check();

    let headers = Headers {
        version: sent.split(|byte| *byte == b'\n').nth(1),
        method: sent.split(|byte| *byte == b'\n').nth(2),
        name: None,
    };
    for headers in [None, Some(headers)] {
        let mut exchange = Exchange::new(&world.server, sent, headers);
        let body = loop {
            match exchange.turn(&world.server) {
                Turn::Need(step) => {
                    let made = world.reply(&step);
                    exchange.answer(&world.server, made);
                }
                Turn::Done(answered) => break answered.body,
            }
        };
        match &body {
            Some(Value::Array(all)) => {
                assert!(all.len() <= BATCH_MAX);
                all.iter().for_each(check_answer);
            }
            Some(one) => check_answer(one),
            None => {}
        }
        if sent.len() > way.message_max() {
            assert!(body.is_some_and(|body| body.get("error").is_some()));
        }
    }
});
