// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each part of the protocol over one connection, in every revision that
//! has it.

use std::time::UNIX_EPOCH;

use super::*;
use crate::content::Block;
use crate::elicit::{Binding, Choice, Forms, KEY};
use crate::fixtures::{Everything, stateless};
use crate::prompt::{Completion, PromptMessage, Reference, Role};
use crate::protocol::{HANDSHAKE, STATELESS};
use crate::resource::{Body, Contents, Resource};
use crate::tasks::{Served, State, TaskRequest, Tasks};
use crate::tool::ToolResult;

/// The bytes around what a message carries, at the most.
const AROUND: usize = 1024;

/// Every revision, the newest first.
const REVISIONS: [&str; 5] = [STATELESS, HANDSHAKE[0], HANDSHAKE[1], HANDSHAKE[2], HANDSHAKE[3]];

/// A connection of one revision, to the server with everything.
struct Client {
    server: Everything,
    connection: Connection,
    revision: &'static str,
    next: u64,
}

impl Client {
    fn new(revision: &'static str) -> Client {
        let server = Everything::new();
        let mut client = Client { server, connection: Connection::new(), revision, next: 100 };
        if !client.modern() {
            client.send(&json!({
                "jsonrpc": "2.0",
                "id": 0,
                "method": "initialize",
                "params": { "protocolVersion": revision, "capabilities": {} },
            }));
            assert_eq!(client.sent()[0]["result"]["protocolVersion"], revision);
        }
        client
    }

    fn modern(&self) -> bool {
        self.revision == STATELESS
    }

    fn send(&mut self, message: &Value) {
        let text = message.to_string();
        self.connection.feed(&self.server, text.as_bytes()).expect("not busy");
    }

    /// Sends a request with the era's envelope, and gives its ID.
    fn ask(&mut self, method: &str, params: &Value) -> u64 {
        self.next += 1;
        let params = if self.modern() { stateless(params) } else { params.clone() };
        self.send(&json!({ "jsonrpc": "2.0", "id": self.next, "method": method,
            "params": params }));
        self.next
    }

    fn tell(&mut self, method: &str, params: &Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn sent(&mut self) -> Vec<Value> {
        std::iter::from_fn(|| self.connection.next_message())
            .map(|line| serde_json::from_str(&line).expect("JSON"))
            .collect()
    }

    /// The one request waiting for the server.
    fn request(&mut self) -> (Key, Step) {
        match self.connection.next_event() {
            Some(Event::Request { key, step, .. }) => (key, step),
            other => panic!("not a request: {other:?}"),
        }
    }

    fn answer(&mut self, key: Key, reply: Result<Reply, Failure>) -> bool {
        self.connection.answer(&self.server, key, reply)
    }

    /// Fills the queue with answers, up to its last message.
    fn stops_reading(&mut self) {
        while self.connection.held().messages < QUEUE_MAX - 1 {
            self.ask(if self.modern() { "tools/list" } else { "ping" }, &json!({}));
        }
    }

    /// Subscribes to `uri` in the legacy way, and the server agrees.
    fn subscribes(&mut self, uri: &str) {
        let result = self.result("resources/subscribe", &json!({ "uri": uri }), Some(Reply::Done));
        assert_eq!(result, json!({}));
    }

    fn changed(&mut self, change: &Change) {
        self.connection.changed(&self.server, change);
    }

    /// Asks, and gives the answer's result, served by `reply` when the
    /// server has something to do.
    fn result(&mut self, method: &str, params: &Value, reply: Option<Reply>) -> Value {
        let id = self.ask(method, params);
        if let Some(reply) = reply {
            let (key, _) = self.request();
            assert!(self.answer(key, Ok(reply)));
        }
        let mut sent = self.sent();
        assert_eq!(sent.len(), 1, "{method}: {sent:?}");
        assert_eq!(sent[0]["id"], id);
        assert!(sent[0].get("error").is_none(), "{}", sent[0]);
        sent.remove(0)["result"].take()
    }

    /// Asks, and gives the answer's error.
    fn error(&mut self, method: &str, params: &Value) -> Value {
        self.ask(method, params);
        let mut sent = self.sent();
        assert_eq!(sent.len(), 1, "{method}: {sent:?}");
        sent.remove(0)["error"].take()
    }

    /// `expected`, with what 2026-07-28 adds to every result: its type,
    /// the server's name, and the caching hints when `ttl` is given.
    fn era(&self, mut expected: Value, ttl: Option<u64>) -> Value {
        if self.modern() {
            if expected.get("resultType").is_none() {
                expected["resultType"] = "complete".into();
            }
            expected["_meta"][protocol::SERVER_KEY] = self.server.about().json();
            if let Some(ttl) = ttl {
                expected["ttlMs"] = ttl.into();
                expected["cacheScope"] = "private".into();
            }
        }
        expected
    }
}

#[test]
fn a_tool_s_list_and_result_are_the_same_in_every_revision() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        let list = client.result("tools/list", &json!({}), None);
        let tool = &list["tools"][0];
        assert_eq!(tool["title"], "Notes", "{revision}");
        assert_eq!(tool["icons"][0]["theme"], "light");
        assert_eq!(tool["outputSchema"]["required"], json!(["value"]));
        assert_eq!(
            tool["annotations"],
            json!({
                "title": "Notes",
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false,
            })
        );
        assert_eq!(list, client.era(json!({ "tools": list["tools"] }), Some(60_000)));
        let call = json!({ "name": "notes" });
        let reply = Reply::Tool(ToolResult::value(json!(["a"]), true));
        let result = client.result("tools/call", &call, Some(reply));
        let expected = json!({
            "content": [{ "type": "text", "text": r#"{"value":["a"]}"# }],
            "structuredContent": { "value": ["a"] },
            "isError": false,
        });
        assert_eq!(result, client.era(expected, None), "{revision}");
        let reply = Reply::Tool(ToolResult::error("no"));
        let result = client.result("tools/call", &call, Some(reply));
        assert_eq!(result["isError"], true);
        assert!(result.get("structuredContent").is_none());
    }
}

#[test]
fn resources_templates_and_reads_are_answered_in_every_revision() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        let resources = client.result("resources/list", &json!({}), None);
        let expected = json!({ "resources": [
            { "uri": "note:0", "name": "note 0" },
            { "uri": "note:1", "name": "note 1" },
        ] });
        assert_eq!(resources, client.era(expected, Some(60_000)), "{revision}");
        let templates = client.result("resources/templates/list", &json!({}), None);
        let expected =
            json!({ "resourceTemplates": [{ "uriTemplate": "note:{id}", "name": "note" }] });
        assert_eq!(templates, client.era(expected, Some(60_000)));
        let contents = vec![Contents {
            uri: "note:0".into(),
            mime_type: None,
            body: Body::Text("milk".into()),
        }];
        let read = client.result(
            "resources/read",
            &json!({ "uri": "note:0" }),
            Some(Reply::Contents(contents)),
        );
        let expected = json!({ "contents": [{ "uri": "note:0", "text": "milk" }] });
        assert_eq!(read, client.era(expected, Some(0)));
        let id = client.ask("resources/read", &json!({ "uri": "note:9" }));
        let (key, step) = client.request();
        assert_eq!(step, Step::Read("note:9".into()));
        client.answer(key, Err(Failure::NoResource("note:9".into())));
        let code = if client.modern() { rpc::PARAMS } else { rpc::NO_RESOURCE };
        let sent = client.sent();
        assert_eq!((&sent[0]["id"], &sent[0]["error"]["code"]), (&json!(id), &json!(code)));
    }
}

#[test]
fn a_long_list_comes_in_pages_in_every_revision() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        client.server.resources = 1001;
        let first = client.result("resources/list", &json!({}), None);
        assert_eq!(first["resources"].as_array().map(Vec::len), Some(1000), "{revision}");
        let cursor = json!({ "cursor": first["nextCursor"] });
        let last = client.result("resources/list", &cursor, None);
        assert_eq!(last["resources"][0]["uri"], "note:1000");
        assert!(last.get("nextCursor").is_none());
        let error = client.error("resources/list", &json!({ "cursor": "made-up" }));
        assert_eq!(error["code"], rpc::PARAMS);
    }
}

#[test]
fn prompts_and_completion_are_answered_in_every_revision() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        let list = client.result("prompts/list", &json!({}), None);
        let expected = json!({ "prompts": [{
            "name": "summarize",
            "description": "Summarizes a note.",
            "arguments": [{ "name": "note", "required": true }],
        }] });
        assert_eq!(list, client.era(expected, Some(60_000)), "{revision}");
        for wrong in [
            json!({ "name": "other" }),
            json!({ "name": "summarize" }),
            json!({ "name": "summarize", "arguments": { "note": 1 } }),
        ] {
            assert_eq!(client.error("prompts/get", &wrong)["code"], rpc::PARAMS, "{wrong}");
        }
        let get = json!({ "name": "summarize", "arguments": { "note": "1" } });
        let message = PromptMessage { role: Role::User, content: Block::Text("Sum.".into()) };
        let reply = Reply::Prompt { description: None, messages: vec![message] };
        let result = client.result("prompts/get", &get, Some(reply));
        let expected = json!({ "messages": [
            { "role": "user", "content": { "type": "text", "text": "Sum." } },
        ] });
        assert_eq!(result, client.era(expected, None));
        for (reference, meant) in [
            (
                json!({ "type": "ref/prompt", "name": "summarize" }),
                Reference::Prompt("summarize".into()),
            ),
            (
                json!({ "type": "ref/resource", "uri": "note:{id}" }),
                Reference::Resource("note:{id}".into()),
            ),
        ] {
            let asked = json!({ "ref": reference, "argument": { "name": "id", "value": "1" } });
            client.ask("completion/complete", &asked);
            let (key, step) = client.request();
            let completion = Completion {
                reference: meant,
                argument: "id".into(),
                value: "1".into(),
                context: Vec::new(),
            };
            assert_eq!(step, Step::Complete(completion));
            client.answer(key, Ok(Reply::Completion(vec!["10".into()])));
            let expected =
                json!({ "completion": { "values": ["10"], "total": 1, "hasMore": false } });
            assert_eq!(client.sent()[0]["result"], client.era(expected, None));
        }
    }
}

#[test]
fn progress_grows_and_stops_with_the_answer_in_every_revision() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        client.ask("tools/call", &json!({ "name": "notes", "_meta": { "progressToken": "p" } }));
        let (key, _) = client.request();
        client.connection.progress(key, 0.0, Some("waiting"));
        let first = client.sent();
        assert_eq!(first[0]["method"], "notifications/progress", "{revision}");
        assert_eq!(
            first[0]["params"],
            json!({ "progressToken": "p", "progress": 0.0, "total": 1.0, "message": "waiting" })
        );
        client.connection.progress(key, 0.5, None);
        client.connection.progress(key, 0.25, None);
        let unsent = client.sent();
        assert_eq!(unsent.len(), 1, "a notice not yet sent is replaced");
        assert_eq!(unsent[0]["params"]["progress"], 0.501);
        client.answer(key, Ok(Reply::Tool(ToolResult::value(json!({}), false))));
        client.connection.progress(key, 0.9, None);
        assert_eq!(client.sent().len(), 1);
    }
}

#[test]
fn a_cancel_ends_a_request_with_no_answer_in_every_revision() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        let call = json!({ "name": "notes", "_meta": { "progressToken": 1 } });
        let id = client.ask("tools/call", &call);
        let (key, _) = client.request();
        client.connection.progress(key, 0.5, None);
        client.tell("notifications/cancelled", &json!({ "requestId": id, "reason": "enough" }));
        let canceled = Event::Canceled { key, reason: Some("enough".into()) };
        assert_eq!(client.connection.next_event(), Some(canceled), "{revision}");
        assert!(!client.answer(key, Ok(Reply::Done)));
        assert!(client.sent().is_empty());
        // One the server has not taken is not given to it.
        let id = client.ask("tools/call", &json!({ "name": "notes" }));
        client.tell("notifications/cancelled", &json!({ "requestId": id }));
        assert_eq!(client.connection.next_event(), None);
        // A cancel of what is not open is let be.
        client.tell("notifications/cancelled", &json!({ "requestId": id }));
        client.tell("notifications/cancelled", &json!({}));
        assert!(client.sent().is_empty() && client.connection.next_event().is_none());
    }
}

#[test]
fn a_legacy_client_hears_of_lists_and_of_what_it_subscribed_to() {
    for revision in HANDSHAKE {
        let mut client = Client::new(revision);
        let note = Change::Resource("note:0".into());
        client.changed(&note);
        assert!(client.sent().is_empty(), "{revision}");
        let result =
            client.result("resources/subscribe", &json!({ "uri": "note:0" }), Some(Reply::Done));
        assert_eq!(result, json!({}));
        for change in [Change::Tools, Change::Prompts, Change::Resources, note.clone()] {
            client.changed(&change);
            client.changed(&change);
        }
        let sent = client.sent();
        let methods: Vec<&Value> = sent.iter().map(|notice| &notice["method"]).collect();
        assert_eq!(
            methods,
            [
                "notifications/tools/list_changed",
                "notifications/prompts/list_changed",
                "notifications/resources/list_changed",
                "notifications/resources/updated",
            ]
        );
        assert_eq!(sent[3]["params"], json!({ "uri": "note:0" }));
        let result = client.result("resources/unsubscribe", &json!({ "uri": "note:0" }), None);
        assert_eq!(result, json!({}));
        client.changed(&note);
        assert!(client.sent().is_empty());
        for method in ["subscriptions/listen", "skills/list", "tasks/get"] {
            assert_eq!(client.error(method, &json!({}))["code"], rpc::NO_METHOD, "{method}");
        }
    }
}

#[test]
fn a_listen_is_acknowledged_first_and_only_when_the_server_says() {
    let mut client = Client::new(STATELESS);
    let id = client.ask(
        "subscriptions/listen",
        &json!({ "notifications": {
            "toolsListChanged": true,
            "resourceSubscriptions": ["note:0", "note:1"],
        } }),
    );
    let (key, step) = client.request();
    let Step::Listen(mut filter) = step else {
        panic!("not a listen: {step:?}");
    };
    client.changed(&Change::Tools);
    assert!(client.sent().is_empty(), "nothing before the acknowledgment");
    assert!(!client.answer(key, Ok(Reply::Done)));
    // The server refuses one of the two resources.
    filter.uris.pop();
    assert!(client.connection.acknowledge(key, &filter));
    let subscription = json!({ SUBSCRIPTION_KEY: id });
    assert_eq!(
        client.sent(),
        [json!({
            "jsonrpc": "2.0",
            "method": "notifications/subscriptions/acknowledged",
            "params": {
                "_meta": subscription,
                "notifications": {
                    "toolsListChanged": true,
                    "resourceSubscriptions": ["note:0"],
                },
            },
        })]
    );
    for change in [
        Change::Tools,
        Change::Prompts,
        Change::Resource("note:0".into()),
        Change::Resource("note:1".into()),
    ] {
        client.changed(&change);
    }
    let sent = client.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[1]["params"], json!({ "_meta": subscription, "uri": "note:0" }));

    assert!(client.connection.end_subscription(&client.server, key));
    let sent = client.sent();
    assert_eq!(sent[0]["id"], id);
    assert_eq!(sent[0]["result"]["resultType"], "complete");
    assert_eq!(sent[0]["result"]["_meta"][SUBSCRIPTION_KEY], id);
    assert_eq!(sent[1]["method"], "notifications/cancelled");
    assert_eq!(sent[1]["params"], json!({ "requestId": id }));
    client.changed(&Change::Tools);
    assert!(client.sent().is_empty());
}

#[test]
fn a_client_ends_its_listen_with_a_cancel_and_a_refused_one_has_an_error() {
    let mut client = Client::new(STATELESS);
    let listen = json!({ "notifications": { "toolsListChanged": true } });
    let id = client.ask("subscriptions/listen", &listen);
    let (key, step) = client.request();
    let Step::Listen(filter) = step else {
        panic!("not a listen");
    };
    client.connection.acknowledge(key, &filter);
    client.changed(&Change::Tools);
    client.tell("notifications/cancelled", &json!({ "requestId": id }));
    assert_eq!(client.connection.next_event(), Some(Event::Canceled { key, reason: None }));
    assert_eq!(client.sent().len(), 1, "the acknowledgment alone");
    client.ask("subscriptions/listen", &listen);
    let (key, _) = client.request();
    client.answer(key, Err(Failure::Params("no".into())));
    assert_eq!(client.sent()[0]["error"]["code"], rpc::PARAMS);
}

#[test]
fn a_task_stands_for_a_call_and_its_state_is_heard_of() {
    let mut client = Client::new(STATELESS);
    let mut tasks = Tasks::default();
    let now = UNIX_EPOCH;
    client.ask("tools/call", &json!({ "name": "notes" }));
    let (key, _) = client.request();
    let task = tasks.create("a client", now).expect("room").clone();
    let id = task.id().to_string();
    client.answer(key, Ok(Reply::Task(Box::new(task))));
    let result = client.sent()[0]["result"].take();
    assert_eq!(result["resultType"], "task");
    assert_eq!((&result["taskId"], &result["status"]), (&json!(id), &json!("working")));
    assert_eq!(result["pollIntervalMs"], 1000);

    let listen =
        client.ask("subscriptions/listen", &json!({ "notifications": { "taskIds": [id] } }));
    let (key, step) = client.request();
    let Step::Listen(filter) = step else {
        panic!("not a listen");
    };
    client.connection.acknowledge(key, &filter);
    assert_eq!(client.sent()[0]["params"]["notifications"], json!({ "taskIds": [id] }));
    let done = State::Completed(json!({ "content": [] }));
    client.connection.task_changed(tasks.set(&id, done, None, now).expect("the task"));
    let notice = client.sent().remove(0);
    assert_eq!(notice["method"], "notifications/tasks");
    assert_eq!(notice["params"]["_meta"][SUBSCRIPTION_KEY], listen);
    assert_eq!(notice["params"]["result"], json!({ "content": [] }));

    for (method, params) in [
        ("tasks/get", json!({ "taskId": id })),
        ("tasks/update", json!({ "taskId": id, "inputResponses": {} })),
        ("tasks/cancel", json!({ "taskId": id })),
    ] {
        client.ask(method, &params);
        let (key, step) = client.request();
        let Step::Task(request) = step else {
            panic!("not about a task");
        };
        let served = tasks.serve("a client", &request, now).expect("the task");
        client.answer(key, Ok(Reply::Served(served.clone())));
        let result = client.sent()[0]["result"].take();
        assert_eq!(result["resultType"], "complete", "{method}");
        match served {
            Served::State(_) => assert_eq!(result["status"], "completed"),
            _ => assert_eq!(result, client.era(json!({}), None)),
        }
        assert_eq!(matches!(request, TaskRequest::Get(_)), method == "tasks/get");
    }
}

#[test]
fn a_client_that_does_not_declare_an_extension_gets_no_task_and_no_form() {
    let mut client = Client::new(STATELESS);
    let meta = json!({
        protocol::VERSION_KEY: STATELESS,
        protocol::CAPABILITIES_KEY: {},
    });
    for (id, method, params) in [
        (1, "tasks/get", json!({ "taskId": "a", "_meta": meta })),
        (
            2,
            "subscriptions/listen",
            json!({ "notifications": { "taskIds": ["a"] }, "_meta": meta }),
        ),
    ] {
        client.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let error = client.sent()[0]["error"].take();
        assert_eq!(error["code"], rpc::MISSING_CAPABILITY, "{method}");
        assert_eq!(
            error["data"]["requiredCapabilities"],
            json!({ "extensions": { "io.modelcontextprotocol/tasks": {} } })
        );
    }
    client.send(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": { "name": "notes", "_meta": meta } }));
    let (key, _) = client.request();
    let task = Tasks::default().create("c", UNIX_EPOCH).expect("room").clone();
    client.answer(key, Ok(Reply::Task(Box::new(task))));
    assert_eq!(client.sent()[0]["error"]["code"], rpc::INTERNAL);
}

#[test]
fn an_ambiguous_target_is_asked_as_input_and_answered_by_a_retry() {
    let mut client = Client::new(STATELESS);
    let mut forms = Forms::new().expect("random bytes");
    let arguments = Map::new();
    let binding = Binding { client: "a client", tool: "notes", arguments: &arguments };
    let choices = [Choice { value: "one".into(), title: "list 1".into() }];
    client.ask("tools/call", &json!({ "name": "notes" }));
    let (key, _) = client.request();
    let asked = forms.ask(&binding, KEY, "Which?", &choices, UNIX_EPOCH).expect("asked");
    let state = asked.state.clone();
    client.answer(key, Ok(Reply::Input(asked)));
    let result = client.sent()[0]["result"].take();
    assert_eq!(result["resultType"], "input_required");
    assert_eq!(result["requestState"], state);
    assert_eq!(result["inputRequests"]["target"]["method"], "elicitation/create");
    client.ask(
        "tools/call",
        &json!({
            "name": "notes",
            "requestState": state,
            "inputResponses": { "target": { "action": "accept", "content": { "target": "one" } } },
        }),
    );
    let Some(Event::Request { retry: Some(retry), .. }) = client.connection.next_event() else {
        panic!("no retry");
    };
    assert_eq!(forms.answer(&binding, KEY, &retry, UNIX_EPOCH).as_deref(), Some("one"));
}

#[test]
fn skills_are_listed_and_got_from_2026_07_28_on_and_their_files_are_resources() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        let file = json!({ "uri": "skill://notes/review/SKILL.md" });
        client.ask("resources/read", &file);
        assert!(matches!(client.request().1, Step::Read(uri) if uri.starts_with("skill://")));
        if !client.modern() {
            for method in ["skills/list", "skills/get"] {
                assert_eq!(client.error(method, &file)["code"], rpc::NO_METHOD, "{revision}");
            }
            continue;
        }
        let list = client.result("skills/list", &json!({}), None);
        assert_eq!(list["skills"][0]["uri"], file["uri"]);
        assert_eq!(list["skills"][0]["resources"][0]["size"], 21);
        assert_eq!(list, client.era(json!({ "skills": list["skills"] }), Some(60_000)));
        let got = client.result("skills/get", &file, None);
        assert_eq!(got, client.era(json!({ "skill": list["skills"][0] }), Some(60_000)));
        let error = client.error("skills/get", &json!({ "uri": "skill://x/SKILL.md" }));
        assert_eq!(error["code"], rpc::PARAMS);
    }
}

#[test]
fn what_each_era_names_itself_as() {
    let mut client = Client::new(STATELESS);
    let discover = client.result("server/discover", &json!({}), None);
    assert_eq!(
        discover["capabilities"],
        json!({
            "tools": { "listChanged": true },
            "prompts": { "listChanged": true },
            "resources": { "listChanged": true, "subscribe": true },
            "completions": {},
            "extensions": {
                "io.modelcontextprotocol/tasks": {},
                "io.modelcontextprotocol/skills": {},
            },
        })
    );
    assert_eq!(discover["_meta"][protocol::SERVER_KEY]["icons"][0]["sizes"], json!(["48x48"]));
    for revision in HANDSHAKE {
        let mut client = Client::new(revision);
        let again = json!({ "protocolVersion": revision });
        let result = client.result("initialize", &again, None);
        assert!(result["capabilities"].get("extensions").is_none(), "{revision}");
        assert_eq!(result["serverInfo"]["name"], "everything");
    }
}

#[test]
fn several_requests_are_open_at_once_and_answered_in_any_order() {
    let mut client = Client::new(STATELESS);
    let call = json!({ "name": "notes" });
    let first = client.ask("tools/call", &call);
    let second = client.ask("tools/call", &call);
    let (one, _) = client.request();
    let (two, _) = client.request();
    for key in [two, one] {
        client.answer(key, Ok(Reply::Tool(ToolResult::value(json!({}), false))));
    }
    let ids: Vec<Value> = client.sent().iter().map(|sent| sent["id"].clone()).collect();
    assert_eq!(ids, [json!(second), json!(first)]);
}

#[test]
fn what_a_client_opens_has_a_most() {
    let mut client = Client::new(STATELESS);
    let call = json!({ "name": "notes" });
    for _ in 0..OPEN_MAX {
        client.ask("tools/call", &call);
    }
    assert!(client.sent().is_empty());
    assert_eq!(client.error("tools/call", &call)["code"], rpc::INTERNAL);
    // The same ID as an open request's is refused.
    client.send(&json!({ "jsonrpc": "2.0", "id": 101, "method": "tools/list",
        "params": stateless(&json!({})) }));
    assert_eq!(client.sent()[0]["error"]["code"], rpc::INVALID);

    let mut client = Client::new(STATELESS);
    let listen = json!({ "notifications": { "toolsListChanged": true } });
    for _ in 0..SUBSCRIPTIONS_MAX {
        client.ask("subscriptions/listen", &listen);
    }
    assert_eq!(client.error("subscriptions/listen", &listen)["code"], rpc::INTERNAL);

    let mut client = Client::new(STATELESS);
    let uris: Vec<String> = (0..URIS_MAX).map(|n| format!("note:{n}")).collect();
    client.ask(
        "subscriptions/listen",
        &json!({ "notifications": {
        "resourceSubscriptions": uris } }),
    );
    let one = json!({ "notifications": { "resourceSubscriptions": ["note:x"] } });
    assert_eq!(client.error("subscriptions/listen", &one)["code"], rpc::INTERNAL);

    let mut client = Client::new(HANDSHAKE[0]);
    for n in 0..URIS_MAX {
        client.subscribes(&format!("note:{n}"));
    }
    let one = json!({ "uri": "note:x" });
    assert_eq!(client.error("resources/subscribe", &one)["code"], rpc::INTERNAL);
    client.connection.end_resource_subscription("note:0");
    client.subscribes("note:x");
}

#[test]
fn a_subscription_nobody_reads_ends_with_an_error() {
    let mut client = Client::new(STATELESS);
    let uris: Vec<String> = (0..URIS_MAX).map(|n| format!("note:{n}")).collect();
    let mut keys = Vec::new();
    for _ in 0..5 {
        client.ask(
            "subscriptions/listen",
            &json!({ "notifications": {
            "toolsListChanged": true,
            "promptsListChanged": true,
            "resourcesListChanged": true,
        } }),
        );
        let (key, step) = client.request();
        let Step::Listen(filter) = step else {
            panic!("not a listen");
        };
        client.connection.acknowledge(key, &filter);
        keys.push(key);
    }
    client.sent();
    let id = client.ask(
        "subscriptions/listen",
        &json!({ "notifications": { "resourceSubscriptions": uris } }),
    );
    let (key, step) = client.request();
    let Step::Listen(filter) = step else {
        panic!("not a listen");
    };
    client.connection.acknowledge(key, &filter);
    client.sent();
    // The notice after the next finds no room.
    client.stops_reading();
    client.changed(&Change::Resource("note:0".into()));
    client.changed(&Change::Resource("note:1".into()));
    assert_eq!(client.connection.next_event(), Some(Event::Canceled { key, reason: None }));
    let sent = client.sent();
    let ended: Vec<&Value> = sent.iter().filter(|message| message["id"] == id).collect();
    assert_eq!(ended[0]["error"]["code"], rpc::INTERNAL);
    assert!(sent.len() <= QUEUE_MAX + 1);
}

#[test]
fn a_batch_s_answers_go_together_once_all_are_in() {
    for revision in [HANDSHAKE[2], HANDSHAKE[3]] {
        let mut client = Client::new(revision);
        client.send(&json!([
            { "jsonrpc": "2.0", "id": 1, "method": "ping" },
            { "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "notes" } },
            { "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "notes" } },
        ]));
        assert!(client.sent().is_empty(), "{revision}");
        let (two, _) = client.request();
        client.answer(two, Ok(Reply::Tool(ToolResult::value(json!({}), false))));
        assert!(client.sent().is_empty());
        client.tell("notifications/cancelled", &json!({ "requestId": 3 }));
        let sent = client.sent();
        let ids: Vec<&Value> =
            sent[0].as_array().expect("a batch").iter().map(|a| &a["id"]).collect();
        assert_eq!(ids, [&json!(1), &json!(2)]);
    }
    for revision in [HANDSHAKE[0], HANDSHAKE[1]] {
        let mut client = Client::new(revision);
        client.send(&json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }]));
        assert_eq!(client.sent()[0]["error"]["code"], rpc::INVALID, "{revision}");
    }
}

#[test]
fn a_batch_goes_whole_when_its_only_call_is_canceled_before_its_end() {
    let ping = |id: u64| json!({ "jsonrpc": "2.0", "id": id, "method": "ping" });
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "notes" } });
    let cancel = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": { "requestId": 1 } });
    for (batch, answered) in [
        (json!([call, cancel, ping(2)]), vec![json!(2)]),
        (json!([ping(2), call, cancel, ping(3)]), vec![json!(2), json!(3)]),
        (json!([call, cancel]), Vec::new()),
    ] {
        let mut client = Client::new(HANDSHAKE[2]);
        client.send(&batch);
        let sent = client.sent();
        assert_eq!(sent.len(), usize::from(!answered.is_empty()), "{sent:?}");
        for all in sent {
            let ids: Vec<&Value> =
                all.as_array().expect("a list").iter().map(|a| &a["id"]).collect();
            assert_eq!(ids, answered.iter().collect::<Vec<_>>());
        }
        assert!(client.connection.batches.is_empty());
        assert_eq!(client.connection.next_event(), None);
    }
}

#[test]
fn a_client_that_reads_nothing_is_kept_two_pages_and_the_one_that_passed_them() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        // One page of two tools, a little under the most.
        client.server.more_tools = 2;
        client.server.description = PAGE_BYTES / 2 - AROUND;
        let params = if client.modern() { stateless(&json!({})) } else { json!({}) };
        let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": params });
        let list = list.to_string();
        let mut taken = 0;
        while client.connection.feed(&client.server, list.as_bytes()).is_ok() {
            taken += 1;
        }
        assert_eq!(taken, 3, "{revision}");
        let held = client.connection.held();
        assert!(held.bytes >= QUEUE_BYTES && held.bytes < QUEUE_BYTES + PAGE_BYTES, "{held:?}");
        assert!(client.connection.is_busy());
        // Reading one message makes room for the next request.
        assert!(client.connection.next_message().is_some());
        assert!(client.connection.feed(&client.server, list.as_bytes()).is_ok());
        assert_eq!(client.connection.feed(&client.server, list.as_bytes()), Err(Busy));
        assert_eq!(client.sent().len(), 3);
        assert_eq!(client.connection.held().bytes, 0);
    }
}

#[test]
fn the_lists_of_a_batch_stop_where_its_answers_come_to_two_pages() {
    let list = |id: u64| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list" });
    for revision in [HANDSHAKE[2], HANDSHAKE[3]] {
        let mut client = Client::new(revision);
        client.server.more_tools = 2;
        client.server.description = PAGE_BYTES / 2 - AROUND;
        let most = rpc::BATCH_MAX as u64;
        client.send(&(0..most).map(list).collect());
        let held = client.connection.held();
        assert_eq!(held.messages, 1);
        assert!(held.bytes < QUEUE_BYTES + PAGE_BYTES + 16 * AROUND, "{held:?}");
        let sent = client.sent();
        let answers = sent[0].as_array().expect("a batch");
        for (id, answer) in (0..most).zip(answers) {
            assert_eq!(answer["id"], id);
            assert_eq!(answer.get("result").is_some(), id < 3, "{id}");
        }
        assert_eq!(answers[3]["error"]["code"], rpc::INTERNAL);

        // What a batch holds for a call that is not answered counts too,
        // and the client can still cancel the call.
        let call = json!({ "jsonrpc": "2.0", "id": 90, "method": "tools/call",
            "params": { "name": "notes" } });
        client.send(&json!([call, list(91), list(92), list(93), list(94)]));
        client.send(&json!([list(95)]));
        assert_eq!(client.sent()[0][0]["error"]["code"], rpc::INTERNAL);
        assert!(client.connection.held().bytes < QUEUE_BYTES + PAGE_BYTES + 16 * AROUND);
        client.tell("notifications/cancelled", &json!({ "requestId": 90 }));
        assert_eq!(client.sent()[0].as_array().map(Vec::len), Some(4));
        assert_eq!(client.connection.held().bytes, 0);
    }
}

#[test]
fn a_subscription_ends_when_too_many_bytes_wait_for_its_client() {
    let mut client = Client::new(STATELESS);
    client.ask("subscriptions/listen", &json!({ "notifications": { "toolsListChanged": true } }));
    let (key, step) = client.request();
    let Step::Listen(filter) = step else {
        panic!("not a listen");
    };
    client.connection.acknowledge(key, &filter);
    client.server.more_tools = 2;
    client.server.description = PAGE_BYTES / 2 - AROUND;
    for _ in 0..3 {
        client.changed(&Change::Tools);
        assert_eq!(client.connection.next_event(), None);
        client.ask("tools/list", &json!({}));
    }
    // The notice of before still waits, and says all that a new one would.
    client.changed(&Change::Tools);
    assert_eq!(client.connection.next_event(), None);
    client.connection.out.withdraw(|tag| matches!(tag, Tag::Changed(..)));
    client.changed(&Change::Tools);
    assert_eq!(client.connection.next_event(), Some(Event::Canceled { key, reason: None }));
}

#[test]
fn a_cancel_is_obeyed_whatever_its_meta_says() {
    let mut client = Client::new(STATELESS);
    for meta in [
        json!({ protocol::VERSION_KEY: STATELESS }),
        json!({ protocol::VERSION_KEY: "1999-01-01", protocol::CAPABILITIES_KEY: {} }),
        json!({ protocol::CAPABILITIES_KEY: 7 }),
    ] {
        let id = client.ask("tools/call", &json!({ "name": "notes" }));
        let (key, _) = client.request();
        client.tell("notifications/cancelled", &json!({ "requestId": id, "_meta": meta }));
        assert_eq!(client.connection.next_event(), Some(Event::Canceled { key, reason: None }));
    }
    assert!(client.sent().is_empty());
}

#[test]
fn the_server_hears_of_a_legacy_subscription_that_its_client_ends() {
    for revision in HANDSHAKE {
        let mut client = Client::new(revision);
        let uri = json!({ "uri": "note:1" });
        client.subscribes("note:1");
        client.subscribes("note:0");
        let held: Vec<&str> = client.connection.resource_subscriptions().collect();
        assert_eq!(held, ["note:0", "note:1"], "{revision}");
        assert_eq!(client.result("resources/unsubscribe", &uri, None), json!({}));
        let ended = Event::Unsubscribed("note:1".into());
        assert_eq!(client.connection.next_event(), Some(ended));
        assert_eq!(client.connection.resource_subscriptions().collect::<Vec<_>>(), ["note:0"]);
        // One that is not there ends with no word to the server.
        assert_eq!(client.result("resources/unsubscribe", &uri, None), json!({}));
        assert_eq!(client.connection.next_event(), None);
    }
}

#[test]
fn a_subscribe_that_is_withdrawn_before_the_server_agrees_subscribes_nobody() {
    let uri = json!({ "uri": "note:0" });
    let mut client = Client::new(HANDSHAKE[0]);
    let asked = client.ask("resources/subscribe", &uri);
    let (key, _) = client.request();
    let ended = client.ask("resources/unsubscribe", &uri);
    assert_eq!(client.connection.next_event(), Some(Event::Canceled { key, reason: None }));
    let sent = client.sent();
    assert_eq!((&sent[0]["id"], &sent[0]["error"]["code"]), (&json!(asked), &json!(rpc::INTERNAL)));
    assert_eq!((&sent[1]["id"], &sent[1]["result"]), (&json!(ended), &json!({})));
    // The person's yes comes too late.
    assert!(!client.answer(key, Ok(Reply::Done)));
    client.changed(&Change::Resource("note:0".into()));
    assert!(client.sent().is_empty());
    assert_eq!(client.connection.held().resources, 0);

    // One the server has not taken is not given to it, and one for
    // another resource goes on.
    client.ask("resources/subscribe", &uri);
    client.ask("resources/subscribe", &json!({ "uri": "note:1" }));
    client.ask("resources/unsubscribe", &uri);
    let (_, step) = client.request();
    assert_eq!(step, Step::Subscribe("note:1".into()));
    assert_eq!(client.connection.next_event(), None);
}

#[test]
fn the_server_ends_a_legacy_subscription_by_its_address() {
    let mut client = Client::new(HANDSHAKE[0]);
    let notes = ["note:0", "note:1"];
    for uri in notes {
        client.subscribes(uri);
    }
    for uri in notes {
        client.changed(&Change::Resource(uri.into()));
    }
    assert!(client.connection.end_resource_subscription("note:0"));
    assert!(!client.connection.end_resource_subscription("note:0"));
    for uri in notes {
        client.changed(&Change::Resource(uri.into()));
    }
    let sent = client.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["params"]["uri"], "note:1");
    assert_eq!(client.connection.next_event(), None);
    assert_eq!(client.connection.resource_subscriptions().collect::<Vec<_>>(), ["note:1"]);
}

#[test]
fn a_legacy_client_that_was_slow_hears_of_every_change_once_it_reads() {
    let mut client = Client::new(HANDSHAKE[0]);
    let uris: Vec<String> = (0..URIS_MAX).map(|n| format!("note:{n}")).collect();
    for uri in &uris {
        client.subscribes(uri);
    }
    client.stops_reading();
    client.ask("ping", &json!({}));
    assert!(client.connection.is_busy());
    let lists = [Change::Tools, Change::Prompts, Change::Resources];
    let all: Vec<Change> =
        lists.into_iter().chain(uris.iter().cloned().map(Change::Resource)).collect();
    for change in all.iter().chain(&all) {
        client.changed(change);
    }
    assert_eq!(client.connection.owed.len(), all.len());
    // What is owed of a subscription that ends is owed no longer.
    client.connection.end_resource_subscription("note:7");
    let notices: Vec<Value> =
        client.sent().into_iter().filter(|sent| sent.get("method").is_some()).collect();
    assert_eq!(notices.len(), all.len() - 1);
    assert_eq!(notices[0]["method"], "notifications/tools/list_changed");
    assert!(notices.iter().all(|notice| notice["params"]["uri"] != "note:7"));
    client.changed(&Change::Tools);
    assert_eq!(client.sent().len(), 1);
}

#[test]
fn what_the_client_last_listed_is_known_over_all_its_pages() {
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        assert!(!client.connection.listed("notes"));
        client.server.more_tools = 1000;
        let first = client.result("tools/list", &json!({}), None);
        assert!(client.connection.listed("notes") && client.connection.listed("more_998"));
        assert!(!client.connection.listed("more_999"), "{revision}: it is on the next page");
        client.error("tools/list", &json!({ "cursor": "made-up" }));
        client.result("tools/list", &json!({ "cursor": first["nextCursor"] }), None);
        assert!(client.connection.listed("notes") && client.connection.listed("more_999"));
        // Calling a tool or listing something else is no new list.
        client.result("resources/list", &json!({}), None);
        assert!(client.connection.listed("more_999"));
        client.server.more_tools = 1;
        client.result("tools/list", &json!({ "cursor": null }), None);
        assert!(client.connection.listed("more_0") && !client.connection.listed("more_1"));
    }
}

#[test]
fn a_link_to_a_resource_goes_only_to_a_client_that_knows_the_block() {
    let link = || Resource { uri: "note:9".into(), name: "9".into(), ..Resource::default() };
    for revision in REVISIONS {
        let mut client = Client::new(revision);
        let has_links = !["2024-11-05", "2025-03-26"].contains(&revision);
        let made = ToolResult::value(json!("9"), true).with_link(link());
        let result =
            client.result("tools/call", &json!({ "name": "notes" }), Some(Reply::Tool(made)));
        let blocks = result["content"].as_array().expect("blocks");
        assert_eq!(blocks[0]["text"], r#"{"value":"9"}"#);
        assert_eq!(blocks.len(), if has_links { 2 } else { 1 }, "{revision}");
        if has_links {
            assert_eq!(
                (&blocks[1]["type"], &blocks[1]["uri"]),
                (&json!("resource_link"), &json!("note:9"))
            );
        }
        let messages = [Block::Text("Sum.".into()), Block::Link(link())]
            .map(|content| PromptMessage { role: Role::User, content })
            .into();
        let get = json!({ "name": "summarize", "arguments": { "note": "9" } });
        let reply = Reply::Prompt { description: None, messages };
        let result = client.result("prompts/get", &get, Some(reply));
        let count = result["messages"].as_array().map(Vec::len);
        assert_eq!(count, Some(if has_links { 2 } else { 1 }), "{revision}");
    }
    // Before `initialize` the revision is not known.
    let mut client = Client::new(HANDSHAKE[0]);
    client.connection = Connection::new();
    let made = ToolResult::value(json!({}), false).with_link(link());
    let result = client.result("tools/call", &json!({ "name": "notes" }), Some(Reply::Tool(made)));
    assert_eq!(result["content"].as_array().map(Vec::len), Some(1));
}

#[test]
fn what_a_client_calls_itself_is_kept_from_either_era() {
    let mut connection = Connection::new();
    let server = Everything::new();
    let mut said = |message: &Value| {
        connection.feed(&server, message.to_string().as_bytes()).expect("not busy");
        connection.client_info().map(|info| format!("{} {}", info.name, info.version))
    };
    let begin = |info: &Value| {
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": HANDSHAKE[0], "clientInfo": info } })
    };
    assert_eq!(said(&begin(&json!({}))), None);
    let first = said(&begin(&json!({ "name": "Zed", "version": "1" })));
    assert_eq!(first.as_deref(), Some("Zed 1"));
    let ping = json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" });
    assert_eq!(said(&ping), first);
    let info = json!({ "_meta": { protocol::CLIENT_KEY: { "name": "Helix", "version": "2" } } });
    let list = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list",
        "params": stateless(&info) });
    assert_eq!(said(&list).as_deref(), Some("Helix 2"));
}

#[test]
fn what_is_no_request_is_refused_with_no_id() {
    let mut client = Client::new(HANDSHAKE[2]);
    for (sent, code) in [("x", rpc::PARSE), ("{}", rpc::INVALID), ("[]", rpc::INVALID)] {
        client.connection.feed(&client.server, sent.as_bytes()).expect("not busy");
        let refused = client.sent().remove(0);
        assert_eq!(refused["error"]["code"], code, "{sent}");
        assert!(refused.get("id").is_none(), "{refused}");
    }
}
