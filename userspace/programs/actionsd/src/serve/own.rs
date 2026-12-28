// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The service's own tools, `apps`, `request_access` and `call` (design
//! 43.3), and which tool a `tools/call` means.

use std::collections::BTreeSet;

use dukui_actions_protocol::Arguments;
use manifest::bundle::actions::{Action, ActionKind};
use mcp::connection::Key;
use mcp::elicit::Retry;
use mcp::protocol::{ClientCan, Reply};
use mcp::tool::{Annotations, Tool, ToolResult};
use serde_json::{Map, Value, json};

use super::result::{self, clean};
use super::{Desk, Pending, Showed, View, Wish, arguments};
use crate::catalog::{App, From, tool as catalog_tool};
use crate::state::Wants;
use crate::told::Told;

/// The most bytes of one answer of `apps` as it is sent, about 10,000
/// tokens, past which hosts warn about a tool's result or cut it.
const ANSWER_MOST: usize = 32 * 1024;

/// What the result around the text of an answer takes of [`ANSWER_MOST`].
const AROUND: usize = 1024;

fn schema(properties: &Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

fn apps_schema() -> Value {
    let text = json!({"type": "string"});
    schema(
        &json!({
            "app": {"type": "string", "description": "An app's tool prefix, for its actions in \
                    full."},
            "actions": {"type": "array", "items": text, "description": "Action IDs or tool names \
                        of that app, for their schemas only."},
            "cursor": {"type": "string", "description": "Where a long answer goes on."},
        }),
        &[],
    )
}

fn access_schema() -> Value {
    schema(
        &json!({"app": {"type": "string", "description": "An app's name, or a kind of app such \
                        as \"notes\" or \"mail\"."}}),
        &["app"],
    )
}

fn call_schema() -> Value {
    schema(
        &json!({
            "app": {"type": "string", "description": "The app's tool prefix."},
            "action": {"type": "string", "description": "The action's ID or tool name."},
            "arguments": {"type": "object", "description": "As the action's tool takes them."},
        }),
        &["app", "action"],
    )
}

fn tool(name: &str, title: &str, description: &str, input: Value, hints: &Annotations) -> Tool {
    Tool {
        name: name.into(),
        title: Some(title.into()),
        description: description.into(),
        input,
        output: None,
        annotations: Annotations { title: Some(title.into()), ..hints.clone() },
        icons: Vec::new(),
    }
}

/// The three tools, which come before every app's.
pub(super) fn tools() -> Vec<Tool> {
    let reads = Annotations { read_only: true, idempotent: true, ..Annotations::default() };
    // It runs any granted action, so its hints are the widest of any.
    let widest = Annotations { destructive: true, open_world: true, ..Annotations::default() };
    vec![
        tool(
            "apps",
            "Apps",
            "Lists the apps you may use and their actions, or one app's actions in full.",
            apps_schema(),
            &reads,
        ),
        tool(
            "request_access",
            "Request access",
            "Asks the person to let you use an app.",
            access_schema(),
            &Annotations::default(),
        ),
        tool(
            "call",
            "Call an action",
            "Runs an action that your tool list does not show.",
            call_schema(),
            &widest,
        ),
    ]
}

/// The actions of `app` that have a tool, in the order of their IDs.
fn offered<'a>(view: &View<'_>, app: &'a App) -> Vec<(&'a Action, String)> {
    let Some(prefixes) = view.prefixes() else { return Vec::new() };
    let mut actions: Vec<(&Action, String)> = app
        .actions
        .list
        .iter()
        .filter(|action| action.kind != ActionKind::Prompt)
        .map(|action| (action, prefixes.tool(&app.key, action)))
        .filter(|(_, name)| !name.is_empty())
        .collect();
    actions.sort_by(|a, b| a.0.id.0.cmp(&b.0.id.0));
    actions
}

/// One line of an `apps` answer: an action of a granted app, a granted app
/// with none, or a system app that is not granted.
enum Item<'a> {
    Of(&'a App, Value),
    Bare(&'a App),
    System(Value),
}

/// What an entry of `apps` takes of an answer.
fn size(value: &Value) -> usize {
    // As it is sent: inside a JSON string.
    serde_json::to_string(&value.to_string()).map_or(ANSWER_MOST, |text| text.len())
}

/// The app's entry, before its actions.
fn head(view: &View<'_>, app: &App, with_windows: bool) -> Value {
    let prefix = view.prefixes().and_then(|all| all.prefix(&app.key));
    let mut head = json!({"app": clean(&app.name), "prefix": prefix});
    if with_windows {
        let open = if view.holds(app) { view.running.windows(&app.key) } else { &[] };
        let windows: Vec<u32> = open.iter().take(64).map(|w| w.number).collect();
        head["windows"] = windows.into();
    }
    head
}

/// The items of one app in full, those of `only` alone when it is given.
fn full<'a>(
    view: &View<'_>,
    app: &'a App,
    prefix: &str,
    only: Option<&Vec<Value>>,
) -> Vec<Item<'a>> {
    let texts = view.state.catalog.texts(&app.key);
    let only: Option<BTreeSet<&str>> = only.and_then(|only| {
        let prefixes = view.prefixes()?;
        let named = only.iter().filter_map(Value::as_str);
        Some(named.filter_map(|name| Some(prefixes.by_name(prefix, name)?.1.0.as_str())).collect())
    });
    let Some(prefixes) = view.prefixes() else { return Vec::new() };
    let items = offered(view, app)
        .into_iter()
        .filter(|(action, _)| only.as_ref().is_none_or(|only| only.contains(action.id.0.as_str())))
        .map(|(action, name)| {
            let mut entry = json!({
                "id": action.id.0,
                "tool": name,
                "title": texts.title(&action.id.0),
                "description": action.description.as_ref().map(|d| d.0.as_str()),
                // As the tool takes them, which a client may check them
                // against.
                "inputSchema": catalog_tool::input(app, action, prefixes),
            });
            if let Some(output) = catalog_tool::output(action) {
                entry["outputSchema"] = output;
            }
            if size(&entry) > ANSWER_MOST - 2 * AROUND {
                entry = json!({
                    "id": action.id.0,
                    "tool": name,
                    "schemas": "too long to show here: see the tool in the tool list",
                });
            }
            Item::Of(app, entry)
        });
    let items: Vec<Item<'a>> = items.collect();
    if items.is_empty() { vec![Item::Bare(app)] } else { items }
}

/// The items of every app the client is told of.
fn overview<'a>(view: &'a View<'a>) -> Vec<Item<'a>> {
    let mut items = Vec::new();
    let granted = view.reaches();
    for app in &granted {
        let texts = view.state.catalog.texts(&app.key);
        let actions = offered(view, app);
        if actions.is_empty() {
            items.push(Item::Bare(app));
        }
        items.extend(actions.into_iter().map(|(action, name)| {
            let title = texts.title(&action.id.0);
            Item::Of(app, json!({"id": action.id.0, "tool": name, "title": title}))
        }));
    }
    let mut system = view.state.catalog.system();
    system.retain(|app| app.from == From::Sealed && !granted.iter().any(|g| g.key == app.key));
    items.extend(
        system
            .into_iter()
            .map(|app| Item::System(json!({"name": clean(&app.name), "id": app.key.id}))),
    );
    items
}

/// One page of `items` from `start`, and the apps whose actions it tells.
fn page<'a>(
    view: &View<'_>,
    items: &[Item<'a>],
    start: usize,
    with_windows: bool,
) -> (String, Vec<&'a App>) {
    let mut apps: Vec<(&App, Value, Vec<Value>)> = Vec::new();
    let mut system = Vec::new();
    let mut taken = start.min(items.len());
    let mut bytes = AROUND;
    for item in &items[taken..] {
        let (app, entry) = match item {
            Item::Of(app, entry) => (Some(*app), Some(entry)),
            Item::Bare(app) => (Some(*app), None),
            Item::System(entry) => (None, Some(entry)),
        };
        let opens = app.filter(|app| apps.last().is_none_or(|(last, ..)| last.key != app.key));
        let head = opens.map(|app| head(view, app, with_windows));
        let more = head.as_ref().map_or(0, size) + entry.map_or(0, size);
        if taken > start && bytes + more > ANSWER_MOST - AROUND {
            break;
        }
        bytes += more;
        taken += 1;
        if let (Some(app), Some(head)) = (opens, head) {
            apps.push((app, head, Vec::new()));
        }
        match (app, entry) {
            (Some(_), Some(entry)) => {
                if let Some((.., actions)) = apps.last_mut() {
                    actions.push(entry.clone());
                }
            }
            (None, Some(entry)) => system.push(entry.clone()),
            (_, None) => {}
        }
    }
    let told: Vec<&App> = apps.iter().map(|(app, ..)| *app).collect();
    let apps: Vec<Value> = apps
        .into_iter()
        .map(|(_, mut head, actions)| {
            head["actions"] = actions.into();
            head
        })
        .collect();
    let mut answer = json!({"apps": apps});
    if !system.is_empty() {
        answer["system"] = system.into();
    }
    if taken < items.len() {
        answer["cursor"] = taken.to_string().into();
    }
    (answer.to_string(), told)
}

/// The text of `apps` with `given`, and the apps it tells of.
fn apps<'a>(view: &'a View<'a>, given: &Arguments) -> Result<(String, Vec<&'a App>), Told> {
    let start = match given.get("cursor").and_then(Value::as_str) {
        None => 0,
        Some(cursor) => cursor
            .parse()
            .map_err(|_| Told::Arguments("`cursor` is what the answer before gave.".into()))?,
    };
    let Some(prefix) = given.get("app").and_then(Value::as_str) else {
        return Ok(page(view, &overview(view), start, true));
    };
    let (app, prefix) = view.reach_prefix(prefix).ok_or(Told::NoSuchAction)?;
    let only = given.get("actions").and_then(Value::as_array);
    Ok(page(view, &full(view, app, prefix, only), start, false))
}

/// The text that answers a yes to `request_access`.
fn granted(view: &View<'_>, app: &App) -> String {
    // The client's names are made again only after this answer.
    let prefixes = view.named().map_or_else(Default::default, |named| view.state.prefixes(named));
    let mut text = format!(
        "You may use {} (prefix {}). Actions, by ID and tool name:\n",
        clean(&app.name),
        prefixes.prefix(&app.key).unwrap_or_default()
    );
    let mut actions: Vec<&Action> = app
        .actions
        .list
        .iter()
        .filter(|action| action.kind != ActionKind::Prompt)
        .filter(|action| !prefixes.tool(&app.key, action).is_empty())
        .collect();
    actions.sort_by(|a, b| a.id.0.cmp(&b.id.0));
    for action in actions {
        let line = format!("{} {}\n", action.id, prefixes.tool(&app.key, action));
        if text.len() + line.len() > ANSWER_MOST - 2 * AROUND {
            text.push_str("More: see `apps`.\n");
            break;
        }
        text.push_str(&line);
    }
    text.push_str("The tool list has changed; list tools again, or use `call`.");
    text
}

fn said(text: String) -> ToolResult {
    ToolResult { content: vec![mcp::content::Block::Text(text)], ..ToolResult::default() }
}

/// Counts what the desk answers itself in the client's pace (design 43.4,
/// step 2), against the service's own tools.
pub(super) fn paced(view: &View<'_>) -> Result<(), Told> {
    let Some(named) = view.named() else { return Ok(()) };
    view.state.pace.borrow_mut().call(&named.identity, None, view.now.tick)
}

impl Desk {
    /// A `tools/call` of `name`, which is on the client's list.
    pub(super) fn tool_call(
        &mut self,
        view: &View<'_>,
        key: Key,
        name: &str,
        given: Map<String, Value>,
        can: ClientCan,
        retry: Option<&Retry>,
    ) {
        let schema = match name {
            "apps" => Some(apps_schema()),
            "request_access" => Some(access_schema()),
            "call" => Some(call_schema()),
            _ => None,
        };
        if let Some(schema) = schema {
            if let Err(why) = arguments::check(&schema, &given) {
                let why = paced(view).err().unwrap_or(Told::Arguments(why));
                let refused = result::told(&why);
                return self.answer(view, key, Ok(Reply::Tool(refused)));
            }
            let text = |name: &str| given.get(name).and_then(Value::as_str).unwrap_or_default();
            return match name {
                "apps" => self.apps(view, key, &given),
                "request_access" => {
                    let words = text("app").to_owned();
                    self.want(Pending::Access(key), Wants::Access { words });
                }
                _ => {
                    let inner = given.get("arguments").and_then(Value::as_object);
                    let inner = inner.cloned().unwrap_or_default();
                    self.call(view, key, (text("app"), text("action")), inner, can, retry);
                }
            };
        }
        let found = view.prefixes().and_then(|all| all.by_tool(name)).and_then(|(app, id)| {
            let app = view.reach(app)?;
            Some((app, app.action(&id.0)?))
        });
        match found {
            Some(found) => self.start(view, key, found, given, can, retry),
            None => {
                let refused = result::told(&Told::NoSuchAction);
                self.answer(view, key, Ok(Reply::Tool(refused)));
            }
        }
    }

    fn apps(&mut self, view: &View<'_>, key: Key, given: &Arguments) {
        let answer = paced(view).and_then(|()| apps(view, given));
        let result = match answer {
            Ok((text, told)) => {
                let shown = told.into_iter().map(|app| {
                    Wish::Showed(Showed {
                        app: app.key.clone(),
                        what: "what it offers, listed by `apps`".into(),
                        ids: Vec::new(),
                    })
                });
                self.wishes.extend(shown);
                said(text)
            }
            Err(told) => result::told(&told),
        };
        self.answer(view, key, Ok(Reply::Tool(result)));
    }

    /// What came of `request_access`.
    pub(super) fn access_ended(&mut self, view: &View<'_>, key: Key, came: crate::state::Came) {
        let result = match came {
            crate::state::Came::Has(app) => match view.state.catalog.app(&app) {
                Some(app) => said(granted(view, app)),
                None => result::told(&Told::Declined),
            },
            crate::state::Came::Told(told) => result::told(&told),
            _ => result::told(&Told::NotNow),
        };
        self.answer(view, key, Ok(Reply::Tool(result)));
    }

    /// The tool `call`.
    fn call(
        &mut self,
        view: &View<'_>,
        key: Key,
        (prefix, action): (&str, &str),
        given: Arguments,
        can: ClientCan,
        retry: Option<&Retry>,
    ) {
        let found = view.prefixes().and_then(|prefixes| {
            let (app, prefix) = view.reach_prefix(prefix)?;
            let (_, id) = prefixes.by_name(prefix, action)?;
            let action = app.action(&id.0).filter(|one| one.kind != ActionKind::Prompt)?;
            Some((app, action, prefixes.tool(&app.key, action)))
        });
        let refused = match found {
            Some((.., tool)) if self.connection.listed(&tool) => {
                paced(view).err().unwrap_or(Told::HasItsOwnTool { tool })
            }
            Some((app, action, _)) => {
                return self.start(view, key, (app, action), given, can, retry);
            }
            None => paced(view).err().unwrap_or(not_offered(view, prefix, action)),
        };
        self.answer(view, key, Ok(Reply::Tool(result::told(&refused))));
    }
}

/// What a client is told that calls the action `id` of the app it calls
/// `prefix`, of which no tool is offered. Of a command that takes what only
/// the person gives it hears whose part that is, if it was given the app;
/// of any other, nothing.
fn not_offered(view: &View<'_>, prefix: &str, id: &str) -> Told {
    let action = view.reach_prefix(prefix).and_then(|(app, _)| app.action(id));
    let the_persons =
        |action: &Action| !action.scriptable && action.input_schema.takes_the_persons();
    if action.is_some_and(the_persons) { Told::OnlyThePerson } else { Told::NoSuchAction }
}
