// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `prompts/get` (design 43.2, "Prompts"): the app's messages, with each
//! query they name asked one after another, as the client's own read, and
//! put in under its address.

use std::collections::VecDeque;

use dukui_actions_protocol::{Arguments, Message};
use manifest::bundle::actions::{Action, ActionId, ActionKind};
use mcp::connection::Key;
use mcp::content::Block;
use mcp::prompt::{PromptMessage, Role};
use mcp::protocol::Reply;
use mcp::resource::{Body, Contents};
use mcp::server::Failure;
use serde_json::Value;

use super::{Desk, Pending, View, arguments, resource, result};
use crate::catalog::App;
use crate::catalog::address::Address;
use crate::state::{Came, Order, Wants};
use crate::told::Told;

/// The most messages of one prompt, queries among them: an app's prompt
/// has a few.
const MESSAGES_MOST: usize = 32;

/// The most bytes of one prompt's messages: one query's answer is at most
/// an app's frame, and a prompt of many of them would fill the service.
const BYTES_MOST: usize = 4 << 20;

/// A prompt whose queries are being asked.
#[derive(Debug)]
pub(super) struct Prompting {
    pub(super) key: Key,
    prompt: (crate::who::AppKey, String),
    description: Option<String>,
    waiting: VecDeque<Message>,
    messages: Vec<PromptMessage>,
    bytes: usize,
    /// The number of the query asked now.
    pub(super) embedded: Option<u64>,
    /// Its query, and the address the answer goes under.
    query: ActionId,
    uri: String,
}

/// The address an answer of a query of `app` with `given` is put under: one
/// that reads the same again.
fn address(prefix: &str, app: &App, action: &Action, given: &Arguments) -> Address {
    let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    let one = match given.len() {
        1 => resource::path_argument(app, action).and_then(|name| given.get(name)).map(text),
        _ => None,
    };
    // An address has no empty part.
    let one = one.filter(|one| !one.is_empty());
    let arguments = match &one {
        Some(_) => Vec::new(),
        None => given.iter().map(|(name, value)| (name.clone(), text(value))).collect(),
    };
    Address { prefix: prefix.into(), query: action.id.clone(), id: one, arguments }
}

impl Desk {
    /// `prompts/get` of `name`, which is on the client's list.
    pub(super) fn prompt(
        &mut self,
        view: &View<'_>,
        key: Key,
        name: &str,
        given: Vec<(String, String)>,
    ) {
        let found = view.prefixes().and_then(|all| all.by_tool(name)).and_then(|(app, id)| {
            let app = view.reach(app)?;
            let action = app.action(&id.0).filter(|a| a.kind == ActionKind::Prompt)?;
            Some((app, action))
        });
        let Some((app, action)) = found else {
            let why = Failure::Params("there is no such prompt".into());
            return self.answer(view, key, Err(why));
        };
        let typed: Arguments = given
            .into_iter()
            .map(|(name, text)| {
                let value = resource::typed(action, &name, &text);
                (name, value)
            })
            .collect();
        if let Err(why) = arguments::check(action.input_schema.json(), &typed) {
            return self.answer(view, key, Err(Failure::Params(why)));
        }
        let texts = view.state.catalog.texts(&app.key);
        let description = texts
            .description(&action.id.0)
            .map(str::to_owned)
            .or_else(|| action.description.as_ref().map(|d| d.0.clone()));
        let prompting = Prompting {
            key,
            prompt: (app.key.clone(), action.id.0.clone()),
            description,
            waiting: VecDeque::new(),
            messages: Vec::new(),
            bytes: 0,
            embedded: None,
            query: ActionId(String::new()),
            uri: String::new(),
        };
        let wants =
            Wants::Prompt { app: app.key.clone(), prompt: action.id.clone(), arguments: typed };
        self.want(Pending::Prompt(Box::new(prompting)), wants);
    }

    /// The app gave the messages of the prompt under `number`.
    pub(super) fn prompt_began(
        &mut self,
        view: &View<'_>,
        number: u64,
        mut prompting: Prompting,
        came: Came,
    ) {
        match came {
            Came::Prompted(messages) if messages.len() <= MESSAGES_MOST => {
                prompting.waiting = messages.into();
                self.go_on(view, number, prompting);
            }
            Came::Told(told) => self.fail_prompt(view, prompting.key, &told),
            _ => {
                let why = Failure::Internal("the app's prompt cannot be used".into());
                self.answer(view, prompting.key, Err(why));
            }
        }
    }

    fn fail_prompt(&mut self, view: &View<'_>, key: Key, told: &Told) {
        let why = match told {
            Told::Arguments(why) => Failure::Params(why.clone()),
            other => Failure::Internal(other.to_string()),
        };
        self.answer(view, key, Err(why));
    }

    /// Puts in the messages up to the next query, and asks that.
    fn go_on(&mut self, view: &View<'_>, number: u64, mut prompting: Prompting) {
        while let Some(message) = prompting.waiting.pop_front() {
            match message {
                Message::Text { assistant, text } => {
                    let role = if assistant { Role::Assistant } else { Role::User };
                    prompting.bytes += text.len();
                    prompting.messages.push(PromptMessage { role, content: Block::Text(text) });
                }
                Message::Query { query, arguments } => {
                    let Some((order, uri)) = asks(view, &prompting.prompt.0, &query, arguments)
                    else {
                        let why = "the app's prompt names a query it cannot have";
                        let why = Failure::Internal(why.into());
                        return self.answer(view, prompting.key, Err(why));
                    };
                    prompting.query = order.action.clone();
                    prompting.uri = uri;
                    let embedded = self.want(Pending::Embedded(number), Wants::Call(order));
                    prompting.embedded = Some(embedded);
                    self.pending.insert(number, Pending::Prompt(Box::new(prompting)));
                    return;
                }
            }
        }
        if prompting.bytes > BYTES_MOST {
            let why = Failure::Internal("the prompt is too long".into());
            return self.answer(view, prompting.key, Err(why));
        }
        let reply =
            Reply::Prompt { description: prompting.description, messages: prompting.messages };
        self.answer(view, prompting.key, Ok(reply));
    }

    /// The query of the prompt under `number` ended.
    pub(super) fn embedded_ended(&mut self, view: &View<'_>, number: u64, came: Came) {
        let Some(Pending::Prompt(mut prompting)) = self.pending.remove(&number) else { return };
        prompting.embedded = None;
        let value = match came {
            Came::Value(value) => value,
            Came::Told(told) => return self.fail_prompt(view, prompting.key, &told),
            _ => return self.fail_prompt(view, prompting.key, &Told::NotNow),
        };
        let found = view
            .reach(&prompting.prompt.0)
            .and_then(|app| Some((app, app.action(&prompting.query.0)?)));
        let Some((app, action)) = found else {
            return self.fail_prompt(view, prompting.key, &Told::TakenBack);
        };
        let answered = result::of(view, app, action, Ok(Some(value)));
        if answered.is_error {
            let why = Failure::Internal(result::text(&answered));
            return self.answer(view, prompting.key, Err(why));
        }
        let text = answered.structured.map_or_else(String::new, |value| value.to_string());
        prompting.bytes += text.len();
        let contents = Contents {
            uri: std::mem::take(&mut prompting.uri),
            mime_type: Some(resource::JSON.into()),
            body: Body::Text(text),
        };
        let content = Block::Embedded(contents);
        prompting.messages.push(PromptMessage { role: Role::User, content });
        if prompting.bytes > BYTES_MOST {
            let why = Failure::Internal("the prompt is too long".into());
            return self.answer(view, prompting.key, Err(why));
        }
        self.go_on(view, number, *prompting);
    }
}

/// The call of the query `query` that a prompt of `app` names, and the
/// address its answer goes under.
fn asks(
    view: &View<'_>,
    app: &crate::who::AppKey,
    query: &str,
    given: Arguments,
) -> Option<(Order, String)> {
    let app = view.reach(app)?;
    let action = app.action(query).filter(|a| a.kind == ActionKind::Query && a.scriptable)?;
    arguments::check(action.input_schema.json(), &given).ok()?;
    let prefix = view.prefixes()?.prefix(&app.key)?;
    let uri = address(prefix, app, action, &given).to_string();
    let order = Order {
        app: app.key.clone(),
        action: action.id.clone(),
        arguments: given,
        window: None,
        target: None,
    };
    Some((order, uri))
}
