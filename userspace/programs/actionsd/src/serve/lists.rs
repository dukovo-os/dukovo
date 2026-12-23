// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the server says it is and lists, as one client sees it: the
//! [`Server`] the connection asks.
//!
//! The service's own three tools come first, then those of the apps the
//! client reaches, in the order they were granted, each app's by ID. Lists
//! of resources, templates, prompts and skills follow the same order.

use std::cell::RefCell;

use manifest::bundle::actions::ActionKind;
use mcp::content::Implementation;
use mcp::prompt::Prompt;
use mcp::resource::{Resource, ResourceTemplate};
use mcp::rpc::{Error, MESSAGE_LIMIT};
use mcp::seal::Sealer;
use mcp::server::{Capabilities, Server};
use mcp::skills::Skill;
use mcp::tasks::{State as TaskState, Tasks};
use mcp::tool::Tool;
use serde_json::{Map, Value};

use super::{Showed, View, own, resource, task};
use crate::catalog::address::SCHEME;
use crate::catalog::{skill, tool};

/// For how long a client may keep a list, which change notices cut short.
const LIST_TTL_MS: u64 = 60_000;

const INSTRUCTIONS: &str = "These tools reach the apps of the person at this computer. `apps` \
    lists the apps you may use and their actions, and gives one app's actions in full when it is \
    named; `request_access` asks the person to let you use another; `call` runs an action that \
    your tool list does not show, named by its ID or its tool name. A skill's `allowed-tools` \
    covers only the tools it names, so your host's own prompt for `call` still applies when `call` \
    runs one of them. A change waits for the person's yes on a card, which may take a minute, and \
    a refusal is the person's answer, not a fault to retry.";

/// The [`Server`] for one request.
pub(super) struct Serving<'a> {
    view: &'a View<'a>,
    sealer: Option<&'a Sealer>,
    audience: Vec<u8>,
    /// The desk's tasks, where requests are read.
    tasks: Option<&'a Tasks>,
    /// The names that a list of resources gave out.
    pub(super) shown: RefCell<Vec<Showed>>,
}

impl<'a> Serving<'a> {
    pub(super) fn new(view: &'a View<'a>, sealer: Option<&'a Sealer>) -> Serving<'a> {
        let audience = view.named().map(|named| format!("{:?}", named.identity).into_bytes());
        let audience = audience.unwrap_or_default();
        Serving { view, sealer, audience, tasks: None, shown: RefCell::default() }
    }

    /// With the desk's `tasks`, whose polls while they go on are free.
    pub(super) fn with_tasks(self, tasks: &'a Tasks) -> Serving<'a> {
        Serving { tasks: Some(tasks), ..self }
    }

    /// Whether `name` is a tool of the service's own or of an app the
    /// client reaches.
    fn has_tool(&self, name: &str) -> bool {
        if own::tools().iter().any(|tool| tool.name == name) {
            return true;
        }
        let found = self.view.prefixes().and_then(|all| {
            let (app, id) = all.by_tool(name)?;
            let app = self.view.reach(app)?;
            let action = app.action(&id.0)?;
            Some(action.scriptable && action.kind != ActionKind::Prompt)
        });
        found == Some(true)
    }

    /// Whether the request of `method` is counted in the pace by whoever
    /// answers it, or costs nothing.
    fn counted_elsewhere(&self, method: &str, params: &Map<String, Value>) -> bool {
        let text = |name: &str| params.get(name).and_then(Value::as_str);
        match method {
            "tools/call" => text("name").is_some_and(|name| self.has_tool(name)),
            "resources/read" => text("uri").is_some_and(|uri| uri.starts_with(SCHEME)),
            "completion/complete" => true,
            // A client polls each of its tasks once a second.
            "tasks/get" => {
                let found = text("taskId").and_then(|id| self.tasks?.get(task::OWNER, id));
                found.is_some_and(|task| {
                    matches!(task.state(), TaskState::Working | TaskState::InputRequired(_))
                })
            }
            _ => false,
        }
    }
}

impl Server for Serving<'_> {
    fn admits(&self, method: &str, params: &Map<String, Value>) -> Result<(), Error> {
        if self.counted_elsewhere(method, params) {
            return Ok(());
        }
        own::paced(self.view).map_err(|told| Error::internal(told.to_string()))
    }

    fn find_tool(&self, name: &str) -> Result<(), Error> {
        if self.has_tool(name) { Ok(()) } else { Err(self.unknown_tool(name, &[])) }
    }

    fn about(&self) -> Implementation {
        Implementation {
            name: "actions".into(),
            title: None,
            version: env!("CARGO_PKG_VERSION").into(),
            icons: Vec::new(),
        }
    }

    fn instructions(&self) -> String {
        INSTRUCTIONS.into()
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
        LIST_TTL_MS
    }

    fn signs_every_result(&self) -> bool {
        true
    }

    fn message_max(&self) -> usize {
        MESSAGE_LIMIT
    }

    fn cursors(&self) -> Option<(&Sealer, &[u8])> {
        Some((self.sealer?, &self.audience))
    }

    fn tools(&self) -> Vec<Tool> {
        let mut tools = own::tools();
        let Some(prefixes) = self.view.prefixes() else { return tools };
        for app in self.view.reaches() {
            let texts = self.view.state.catalog.texts(&app.key);
            tools.extend(tool::tools(app, texts, prefixes));
        }
        tools
    }

    fn unknown_tool(&self, _name: &str, _tools: &[Tool]) -> Error {
        Error::params("Unknown tool")
    }

    fn resources(&self) -> Vec<Resource> {
        let Some(prefixes) = self.view.prefixes() else { return Vec::new() };
        let mut all = Vec::new();
        for app in self.view.reaches() {
            let Some(prefix) = prefixes.prefix(&app.key) else { continue };
            let texts = self.view.state.catalog.texts(&app.key);
            all.extend(tool::resources(app, texts, prefix));
            if self.view.holds(app) {
                let (documents, shown) = resource::documents(self.view, app, prefix);
                all.extend(documents);
                self.shown.borrow_mut().extend(shown);
            }
        }
        all
    }

    fn templates(&self) -> Vec<ResourceTemplate> {
        let Some(prefixes) = self.view.prefixes() else { return Vec::new() };
        let mut all = Vec::new();
        for app in self.view.reaches() {
            let Some(prefix) = prefixes.prefix(&app.key) else { continue };
            all.extend(tool::templates(app, self.view.state.catalog.texts(&app.key), prefix));
        }
        all
    }

    fn prompts(&self) -> Vec<Prompt> {
        let Some(prefixes) = self.view.prefixes() else { return Vec::new() };
        let apps = self.view.reaches();
        apps.into_iter()
            .flat_map(|app| tool::prompts(app, self.view.state.catalog.texts(&app.key), prefixes))
            .collect()
    }

    fn skills(&self) -> Vec<Skill> {
        let Some(prefixes) = self.view.prefixes() else { return Vec::new() };
        let apps = self.view.reaches();
        apps.into_iter()
            .filter_map(|app| Some((app, prefixes.prefix(&app.key)?)))
            .flat_map(|(app, prefix)| skill::list(app, prefix, self.view.open))
            .collect()
    }
}
