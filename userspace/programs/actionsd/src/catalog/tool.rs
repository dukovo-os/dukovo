// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a client sees of an app's actions: its tools, resources, resource
//! templates and prompts, from the manifest alone.
//!
//! A manifest names an action's icon in the system's set and carries no
//! drawing of it, so none of these has an icon.

use manifest::bundle::actions::{Action, ActionKind, ActionOwner, Risk};
use mcp::prompt::{Argument, Prompt, Role};
use mcp::resource::{Resource, ResourceTemplate};
use mcp::tool::{Annotations, Tool};
use serde_json::{Map, Value, json};

use super::address::SCHEME;
use super::{App, Prefixes, Texts};

/// The media type of every query's answer.
const JSON: &str = "application/json";

/// The identifiers of `uses` that reach outside the machine.
const OUTSIDE: [&str; 5] =
    ["network.outbound", "network.local", "mail.send", "messages.send", "link.open"];

/// The arguments DukUI adds to a component's tool (design 43.4).
const WINDOW: &str = "_window";
const TARGET: &str = "_target";

/// The argument that names a document.
const DOCUMENT: &str = "document";

/// The app's actions that are offered, in the order of their IDs.
fn by_id(app: &App) -> Vec<&Action> {
    let mut actions: Vec<&Action> = super::prefix::offered(app).collect();
    actions.sort_by(|a, b| a.id.0.cmp(&b.id.0));
    actions
}

/// The arguments' schema as the tool shows it.
pub(crate) fn input(app: &App, action: &Action, prefixes: &Prefixes) -> Value {
    let mut schema = action.input_schema.json().clone();
    for (argument, query) in action.choices.iter() {
        let Some(query) = app.action(&query.0) else { continue };
        let tool = prefixes.tool(&app.key, query);
        let property = schema.pointer_mut("/properties").and_then(|all| all.get_mut(argument));
        let Some(property) = property.and_then(Value::as_object_mut) else { continue };
        if tool.is_empty() {
            continue;
        }
        let values = format!("Values from `{tool}`.");
        let described = match property.get("description").and_then(Value::as_str) {
            Some(before) => format!("{before} {values}"),
            None => values,
        };
        property.insert("description".into(), described.into());
    }
    if action.owner == ActionOwner::Component
        && let Some(fields) = schema.as_object_mut()
    {
        let properties = fields.entry("properties").or_insert_with(|| Value::Object(Map::new()));
        properties[WINDOW] = json!({
            "type": "integer",
            "description": "A window's number, from the apps tool.",
        });
        properties[TARGET] = json!({
            "type": "string",
            "description": "Which part of the window, as an ambiguous answer names it.",
        });
    }
    schema
}

/// The schema of the answer of `action`, as a client is told it. An answer
/// with texts that somebody else wrote has none: it is handed out in parts,
/// not as one value.
#[must_use]
pub fn output(action: &Action) -> Option<Value> {
    let schema = action.output_schema.as_ref().filter(|_| !action.quotes());
    schema.map(|schema| schema.json().clone())
}

/// The media type of what the query `action` answers, read as a resource.
#[must_use]
pub fn media_type(action: &Action) -> &'static str {
    if action.quotes() { "text/plain" } else { JSON }
}

/// The tool of `action`, a command or a query of `app`, none when the
/// client is not offered it.
#[must_use]
pub fn tool(app: &App, texts: &Texts, prefixes: &Prefixes, action: &Action) -> Option<Tool> {
    let name = prefixes.tool(&app.key, action);
    if name.is_empty() || action.kind == ActionKind::Prompt {
        return None;
    }
    let title = texts.title(&action.id.0).map(str::to_owned);
    let risk = app.risk(action);
    let outside = action.uses.iter().any(|used| OUTSIDE.contains(&used.0.as_str()));
    Some(Tool {
        name,
        title: title.clone(),
        description: action.description.as_ref().map_or_default(|d| d.0.clone()),
        input: input(app, action, prefixes),
        output: output(action),
        annotations: Annotations {
            title,
            read_only: action.kind == ActionKind::Query || risk == Risk::View,
            destructive: risk == Risk::Destructive,
            idempotent: action.idempotent,
            open_world: outside,
        },
        icons: Vec::new(),
    })
}

/// The tools of `app`, in the order of their actions' IDs.
#[must_use]
pub fn tools(app: &App, texts: &Texts, prefixes: &Prefixes) -> Vec<Tool> {
    by_id(app).into_iter().filter_map(|action| tool(app, texts, prefixes, action)).collect()
}

/// Whether the argument `name` of `action` is one of the app's IDs.
fn is_id(app: &App, action: &Action, name: &str) -> bool {
    let schema = action.input_schema.json();
    let reference = schema["properties"][name]["$ref"].as_str();
    reference
        .and_then(|reference| reference.strip_prefix("#/$defs/"))
        .is_some_and(|kind| app.actions.ids.iter().any(|id| id == kind))
}

/// The queries of `app` that are resources, each with the variable of its
/// template: none for a model's query with no argument, the ID for one of
/// an ID alone, and the document for a document's.
fn readable(app: &App) -> Vec<(&Action, Option<&str>)> {
    let queries = by_id(app).into_iter().filter(|action| action.kind == ActionKind::Query);
    queries
        .filter_map(|action| match (action.owner, action.input_schema.properties().as_slice()) {
            (ActionOwner::Model, []) => Some((action, None)),
            (ActionOwner::Model, [name]) if is_id(app, action, name) => Some((action, Some(*name))),
            (ActionOwner::Document, [DOCUMENT]) => Some((action, Some(DOCUMENT))),
            _ => None,
        })
        .collect()
}

/// The resources of `app`, whose prefix is `prefix`: its model's queries
/// that take nothing. Its open documents are the service's to list.
#[must_use]
pub fn resources(app: &App, texts: &Texts, prefix: &str) -> Vec<Resource> {
    let plain = readable(app).into_iter().filter(|(_, variable)| variable.is_none());
    plain
        .map(|(action, _)| Resource {
            uri: format!("{SCHEME}{prefix}/{}", action.id),
            name: format!("{prefix}_{}", action.name),
            title: texts.title(&action.id.0).map(str::to_owned),
            description: action.description.as_ref().map(|d| d.0.clone()),
            mime_type: Some(media_type(action).into()),
            size: None,
            icons: Vec::new(),
            audience: vec![Role::User, Role::Assistant],
        })
        .collect()
}

/// The resource templates of `app`, whose prefix is `prefix`.
#[must_use]
pub fn templates(app: &App, texts: &Texts, prefix: &str) -> Vec<ResourceTemplate> {
    readable(app)
        .into_iter()
        .filter_map(|(action, variable)| {
            let variable = variable?;
            Some(ResourceTemplate {
                uri_template: format!("{SCHEME}{prefix}/{}/{{{variable}}}", action.id),
                name: format!("{prefix}_{}", action.name),
                title: texts.title(&action.id.0).map(str::to_owned),
                description: action.description.as_ref().map(|d| d.0.clone()),
                mime_type: Some(media_type(action).into()),
                icons: Vec::new(),
                audience: vec![Role::User, Role::Assistant],
            })
        })
        .collect()
}

/// The prompts of `app`, in the order of their IDs.
#[must_use]
pub fn prompts(app: &App, texts: &Texts, prefixes: &Prefixes) -> Vec<Prompt> {
    let prompts = by_id(app).into_iter().filter(|action| action.kind == ActionKind::Prompt);
    prompts
        .filter_map(|action| {
            let name = prefixes.tool(&app.key, action);
            if name.is_empty() {
                return None;
            }
            let schema = action.input_schema.json();
            let required = schema["required"].as_array();
            let arguments = action.input_schema.properties().into_iter().map(|argument| Argument {
                name: argument.to_owned(),
                title: None,
                description: schema["properties"][argument]["description"]
                    .as_str()
                    .map(str::to_owned),
                required: required.is_some_and(|all| all.iter().any(|one| one == argument)),
            });
            let described = texts.description(&action.id.0).map(str::to_owned);
            Some(Prompt {
                name,
                title: texts.title(&action.id.0).map(str::to_owned),
                description: described.or_else(|| action.description.as_ref().map(|d| d.0.clone())),
                arguments: arguments.collect(),
                icons: Vec::new(),
            })
        })
        .collect()
}
