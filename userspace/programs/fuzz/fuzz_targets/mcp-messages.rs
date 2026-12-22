// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The MCP server's reading of what a client sends (the `mcp` crate,
//! ADR 0692): any bytes, as lines on a pipe and as one message or batch
//! with HTTPS headers, to a server that has everything and answers
//! whatever it is asked. Nothing panics, every line written is one JSON
//! value, and what a client can make grow stays within its bounds.

#![forbid(unsafe_code)]
#![no_main]

use std::time::UNIX_EPOCH;

use libfuzzer_sys::fuzz_target;
use mcp::connection::{Connection, Event};
use mcp::content::{Block, Implementation};
use mcp::elicit::{Binding, Choice, Forms};
use mcp::prompt::{Argument, Prompt, PromptMessage, Role};
use mcp::protocol::{Headers, Reply, Step};
use mcp::resource::{Body, Contents, Resource};
use mcp::seal::Sealer;
use mcp::server::{Capabilities, Exchange, Failure, Server, Turn};
use mcp::stdio::Stdio;
use mcp::subscribe::Change;
use mcp::tasks::{State, Tasks};
use mcp::tool::{Tool, ToolResult};
use serde_json::{Map, json};

struct Everything {
    sealer: Sealer,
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

    fn cursors(&self) -> Option<&Sealer> {
        Some(&self.sealer)
    }

    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "t".into(),
            title: None,
            description: String::new(),
            input: json!({ "type": "object" }),
            output: None,
            annotations: Default::default(),
            icons: Vec::new(),
        }]
    }

    fn resources(&self) -> Vec<Resource> {
        vec![Resource { uri: "a:1".into(), name: "1".into(), ..Resource::default() }]
    }

    fn prompts(&self) -> Vec<Prompt> {
        let argument = Argument { name: "a".into(), required: true, ..Argument::default() };
        vec![Prompt { name: "p".into(), arguments: vec![argument], ..Prompt::default() }]
    }
}

/// What the server does about `step`, chosen by `pick`.
fn reply(step: &Step, pick: u8, tasks: &mut Tasks, forms: &Forms) -> Result<Reply, Failure> {
    if pick.is_multiple_of(7) {
        return Err(Failure::NoResource("a:1".into()));
    }
    Ok(match step {
        Step::Call { name, arguments, .. } => match pick % 3 {
            0 => {
                let binding = Binding { client: "c", tool: name, arguments };
                let choice = Choice { value: "v".into(), title: "v".into() };
                let asked = forms.ask(&binding, "?", &[choice], UNIX_EPOCH);
                Reply::Input(asked.map_err(|_| Failure::Internal("random".into()))?)
            }
            1 => match tasks.create("c", UNIX_EPOCH) {
                Ok(task) => Reply::Task(Box::new(task.clone())),
                Err(_) => Reply::Done,
            },
            _ => Reply::Tool(ToolResult::value(json!([pick]))),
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
        Step::Task(request) => match tasks.serve("c", request, UNIX_EPOCH) {
            Ok(served) => Reply::Served(served),
            Err(_) => return Err(Failure::Params("no task".into())),
        },
        _ => Reply::Done,
    })
}

/// Serves what the connection asks, as `pick` decides.
fn serve(
    server: &Everything,
    connection: &mut Connection,
    pick: u8,
    tasks: &mut Tasks,
    forms: &mut Forms,
) {
    while let Some(event) = connection.next_event() {
        let Event::Request { key, step, retry, .. } = event else {
            continue;
        };
        if let Some(retry) = retry {
            let none = Map::new();
            let binding = Binding { client: "c", tool: "t", arguments: &none };
            let _ = forms.answer(&binding, &retry, UNIX_EPOCH);
        }
        connection.progress(key, f64::from(pick) / 100.0, Some("on"));
        match &step {
            Step::Listen(filter) if !pick.is_multiple_of(5) => {
                connection.acknowledge(key, filter);
                if pick.is_multiple_of(11) {
                    connection.end_subscription(server, key);
                }
            }
            // Left open, so that requests gather and may be canceled.
            _ if pick.is_multiple_of(13) => {}
            _ => {
                let made = reply(&step, pick, tasks, forms);
                connection.answer(server, key, made);
            }
        }
    }
    for change in [Change::Tools, Change::Resource("a:1".into())] {
        connection.changed(server, &change);
    }
    let made = tasks.create("c", UNIX_EPOCH).map(|task| task.id().to_string());
    if let Ok(id) = made
        && let Some(task) = tasks.set(&id, State::Canceled, None, UNIX_EPOCH)
    {
        connection.task_changed(task);
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&pick, sent)) = data.split_first() else {
        return;
    };
    let (Ok(sealer), Ok(mut forms)) = (Sealer::new(), Forms::new()) else {
        return;
    };
    let server = Everything { sealer };
    let mut tasks = Tasks::default();

    let mut pipe = Stdio::new();
    let mut rest = sent;
    while !rest.is_empty() {
        let cut = rest.len().min(usize::from(pick) + 1);
        let taken = pipe.read(&server, &rest[..cut]);
        // Bytes are left behind only while too much waits.
        assert!(taken == cut || pipe.connection.is_busy());
        rest = &rest[taken..];
        serve(&server, &mut pipe.connection, pick, &mut tasks, &mut forms);
        while let Some(line) = pipe.write() {
            assert_eq!(line.iter().filter(|byte| **byte == b'\n').count(), 1);
        }
    }

    let headers = Headers {
        version: sent.split(|byte| *byte == b'\n').nth(1),
        method: sent.split(|byte| *byte == b'\n').nth(2),
        name: None,
    };
    for headers in [None, Some(headers)] {
        let mut exchange = Exchange::new(sent, headers);
        while let Turn::Need(step) = exchange.turn(&server) {
            let made = reply(&step, pick, &mut tasks, &forms);
            exchange.answer(&server, made);
        }
    }
});
