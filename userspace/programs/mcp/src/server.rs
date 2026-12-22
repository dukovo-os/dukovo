// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a server is, and the exchange of one message or batch that comes
//! and goes whole, as over HTTPS.
//!
//! A [`Server`] is made for one client, since what it lists depends on
//! what that client may reach. It says what it is and what it has; the
//! work of a request is the caller's, between [`Exchange::turn`] and
//! [`Exchange::answer`], so that it may wait however it waits.

use std::collections::VecDeque;

use serde_json::{Value, json};

use crate::content::Implementation;
use crate::prompt::Prompt;
use crate::protocol::{self, Era, Headers, Reply, Step};
use crate::resource::{Resource, ResourceTemplate};
use crate::rpc::{self, Error, Id, Incoming, Message, Refused};
use crate::seal::Sealer;
use crate::skills::{self, Skill};
use crate::tasks;
use crate::tool::Tool;

/// What a server offers. A method of what it does not offer is a method
/// there is not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// Tools.
    pub tools: bool,
    /// Notices that the list of tools changed.
    pub tools_changed: bool,
    /// Prompts.
    pub prompts: bool,
    /// Notices that the list of prompts changed.
    pub prompts_changed: bool,
    /// Resources.
    pub resources: bool,
    /// Notices that the list of resources changed.
    pub resources_changed: bool,
    /// Subscriptions to a resource's changes.
    pub resources_subscribe: bool,
    /// `completion/complete`.
    pub completions: bool,
    /// The Tasks extension.
    pub tasks: bool,
    /// The Skills extension, which needs resources.
    pub skills: bool,
}

impl Capabilities {
    /// The capabilities as `era` writes them. The extensions are of
    /// 2026-07-28 and are not named to an older client.
    pub(crate) fn json(self, era: Era) -> Value {
        let mut all = json!({});
        for (name, has, changed) in [
            ("tools", self.tools, self.tools_changed),
            ("prompts", self.prompts, self.prompts_changed),
            ("resources", self.resources, self.resources_changed),
        ] {
            if has {
                all[name] = if changed { json!({ "listChanged": true }) } else { json!({}) };
            }
        }
        if self.resources && self.resources_subscribe {
            all["resources"]["subscribe"] = true.into();
        }
        if self.completions {
            all["completions"] = json!({});
        }
        if era == Era::Stateless {
            for (extension, has) in
                [(tasks::EXTENSION, self.tasks), (skills::EXTENSION, self.skills)]
            {
                if has {
                    all["extensions"][extension] = json!({});
                }
            }
        }
        all
    }
}

/// An MCP server, as one client sees it.
pub trait Server {
    /// The server's name, version and icons.
    fn about(&self) -> Implementation;

    /// What every client is told when it connects.
    fn instructions(&self) -> String;

    /// What it offers.
    fn capabilities(&self) -> Capabilities;

    /// For how long a client may keep the lists and the answer to
    /// `server/discover`, in milliseconds.
    fn list_ttl_ms(&self) -> u64;

    /// For how long a client may keep a resource's content.
    fn read_ttl_ms(&self) -> u64 {
        0
    }

    /// Whether every result of 2026-07-28 names the server in its
    /// `_meta`, and not only `server/discover`'s.
    fn signs_every_result(&self) -> bool {
        false
    }

    /// What seals a list's cursor. A server that gives none answers every
    /// list in one page.
    fn cursors(&self) -> Option<&Sealer> {
        None
    }

    /// The client's identity, to which a cursor is sealed.
    fn audience(&self) -> &[u8] {
        &[]
    }

    /// The tools, in the order the list gives them.
    fn tools(&self) -> Vec<Tool> {
        Vec::new()
    }

    /// The error for a call of `name`, which is none of `tools`.
    fn unknown_tool(&self, _name: &str, tools: &[Tool]) -> Error {
        let known: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        Error::params(format!("there is no such tool: the tools are {}", known.join(", ")))
    }

    /// The resources, in their order.
    fn resources(&self) -> Vec<Resource> {
        Vec::new()
    }

    /// The resource templates, in their order.
    fn templates(&self) -> Vec<ResourceTemplate> {
        Vec::new()
    }

    /// The prompts, in their order.
    fn prompts(&self) -> Vec<Prompt> {
        Vec::new()
    }

    /// The skills, in their order.
    fn skills(&self) -> Vec<Skill> {
        Vec::new()
    }
}

/// Why a server has no reply to a [`Step`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// There is no resource at this address, which each era says with an
    /// error of its own.
    NoResource(String),
    /// The request's parameters are wrong, for this reason.
    Params(String),
    /// The server could not serve it, for this reason.
    Internal(String),
}

impl Failure {
    /// The error `era` answers it with.
    pub(crate) fn error(&self, era: Era) -> Error {
        match self {
            Failure::NoResource(uri) => Error::no_resource(uri, era == Era::Handshake),
            Failure::Params(why) => Error::params(why.clone()),
            Failure::Internal(why) => Error::internal(why.clone()),
        }
    }
}

/// What is answered to a client's bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Answered {
    /// The HTTP status: 202 when there is no body.
    pub status: u16,
    /// The answer, or nothing, for notifications.
    pub body: Option<Value>,
}

impl Answered {
    /// No answer: what was sent was taken.
    pub fn nothing() -> Answered {
        Answered { status: 202, body: None }
    }

    /// The answer that refuses `refused`.
    fn refusal(refused: Refused) -> Answered {
        let Refused { id, error } = refused;
        Answered { status: error.status, body: Some(rpc::answer(id.as_ref(), Err(error))) }
    }
}

/// What an exchange needs next.
#[derive(Debug, PartialEq)]
pub enum Turn {
    /// The server does this and gives [`Exchange::answer`] its reply.
    Need(Step),
    /// Nothing: this is the answer.
    Done(Answered),
}

/// The exchange of one message or batch. A batch's messages are served
/// one after another, in their order.
#[derive(Debug)]
pub struct Exchange<'a> {
    headers: Option<Headers<'a>>,
    waiting: VecDeque<Result<Message, Refused>>,
    batch: bool,
    answers: Vec<Value>,
    /// The status of a single message's answer.
    status: u16,
    /// The request the server is serving.
    serving: Option<(Id, Era)>,
    refused: Option<Refused>,
}

impl<'a> Exchange<'a> {
    /// The exchange of `bytes`, which came with `headers` when they came
    /// by HTTPS.
    pub fn new(bytes: &[u8], headers: Option<Headers<'a>>) -> Exchange<'a> {
        let mut exchange = Exchange {
            headers,
            waiting: VecDeque::new(),
            batch: false,
            answers: Vec::new(),
            status: 200,
            serving: None,
            refused: None,
        };
        match rpc::parse(bytes) {
            Ok(Incoming::One(message)) => exchange.waiting.push_back(Ok(message)),
            Ok(Incoming::Batch(messages)) => {
                match protocol::batch(&messages, exchange.headers.as_ref()) {
                    Ok(()) => {
                        exchange.batch = true;
                        exchange.waiting = messages.into();
                    }
                    Err(error) => exchange.refused = Some(Refused { id: None, error }),
                }
            }
            Err(refused) => exchange.refused = Some(refused),
        }
        exchange
    }

    /// Serves messages until the server has something to do or all is
    /// answered.
    pub fn turn(&mut self, server: &(impl Server + ?Sized)) -> Turn {
        if let Some(refused) = self.refused.take() {
            return Turn::Done(Answered::refusal(refused));
        }
        while let Some(message) = self.waiting.pop_front() {
            match message {
                Ok(Message::Notification { method, params }) => {
                    // By HTTPS alone is a notification that is out of
                    // order answered, since its answer needs a status.
                    let headers = self.headers.as_ref();
                    let checked = protocol::notification(&method, &params, headers);
                    if let (Err(error), true) = (checked, headers.is_some()) {
                        self.status = error.status;
                        self.answers.push(rpc::answer(None, Err(error)));
                    }
                }
                Ok(Message::Request { id, method, params }) => {
                    let headers = self.headers.as_ref();
                    match protocol::request(&method, &params, headers, server) {
                        Ok(Step::Answer(result)) => self.push(&id, Ok(result)),
                        Ok(step) => {
                            let era = protocol::era_of(&params);
                            self.serving = Some((id, era));
                            return Turn::Need(step);
                        }
                        Err(error) => self.push(&id, Err(error)),
                    }
                }
                Err(Refused { id, error }) => {
                    self.answers.push(rpc::answer(id.as_ref(), Err(error)));
                }
            }
        }
        let answers = std::mem::take(&mut self.answers);
        let status = self.status;
        Turn::Done(if answers.is_empty() {
            Answered::nothing()
        } else if self.batch {
            Answered { status: 200, body: Some(Value::Array(answers)) }
        } else {
            Answered { status, body: answers.into_iter().next() }
        })
    }

    /// Takes the server's reply to the step it was given.
    pub fn answer(&mut self, server: &(impl Server + ?Sized), reply: Result<Reply, Failure>) {
        let Some((id, era)) = self.serving.take() else {
            return;
        };
        let outcome = match reply {
            Ok(reply) => Ok(protocol::shape(era, server, &reply)),
            Err(failure) => Err(failure.error(era)),
        };
        self.push(&id, outcome);
    }

    /// Writes the answer to the request `id`.
    fn push(&mut self, id: &Id, outcome: Result<Value, Error>) {
        self.status = outcome.as_ref().err().map_or(200, |error| error.status);
        self.answers.push(rpc::answer(Some(id), outcome));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{Console, Everything, stateless};
    use crate::tool::ToolResult;

    /// The answer to `sent`, with each step answered by `reply`.
    fn run(server: &impl Server, sent: &Value, reply: impl Fn(&Step) -> Reply) -> Answered {
        let text = sent.to_string();
        let mut exchange = Exchange::new(text.as_bytes(), None);
        loop {
            match exchange.turn(server) {
                Turn::Need(step) => exchange.answer(server, Ok(reply(&step))),
                Turn::Done(answered) => return answered,
            }
        }
    }

    fn done(_: &Step) -> Reply {
        Reply::Tool(ToolResult::value(json!({ "ok": true })))
    }

    fn asks(id: u64, method: &str, params: &Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    #[test]
    fn a_batch_is_answered_in_its_order_with_a_step_for_each_call() {
        let batch = json!([
            asks(1, "ping", &json!({})),
            { "jsonrpc": "2.0", "method": "notifications/initialized" },
            asks(2, "tools/call", &json!({ "name": "read" })),
            asks(3, "resources/list", &json!({})),
        ]);
        let answered = run(&Console, &batch, done);
        let answers = answered.body.expect("answers");
        let ids: Vec<&Value> =
            answers.as_array().expect("a list").iter().map(|a| &a["id"]).collect();
        assert_eq!(ids, [&json!(1), &json!(2), &json!(3)]);
        assert_eq!(answers[1]["result"]["structuredContent"], json!({ "ok": true }));
        assert_eq!(answers[2]["error"]["code"], rpc::NO_METHOD);
        let told = json!([{ "jsonrpc": "2.0", "method": "notifications/initialized" }]);
        assert_eq!(run(&Console, &told, done), Answered { status: 202, body: None });
    }

    #[test]
    fn a_failure_is_answered_as_its_era_says_it() {
        let server = Everything::new();
        for (params, code) in [
            (json!({ "uri": "a:b" }), rpc::NO_RESOURCE),
            (stateless(&json!({ "uri": "a:b" })), rpc::PARAMS),
        ] {
            let text = asks(1, "resources/read", &params).to_string();
            let mut exchange = Exchange::new(text.as_bytes(), None);
            assert_eq!(exchange.turn(&server), Turn::Need(Step::Read("a:b".into())));
            exchange.answer(&server, Err(Failure::NoResource("a:b".into())));
            let Turn::Done(answered) = exchange.turn(&server) else {
                panic!("not done");
            };
            let body = answered.body.expect("an answer");
            assert_eq!(body["error"]["code"], code);
            assert_eq!(body["error"]["data"], json!({ "uri": "a:b" }));
        }
    }
}
