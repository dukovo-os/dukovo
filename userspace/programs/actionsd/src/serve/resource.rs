// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Resources: what an address names, the documents that are open, a read,
//! and the completion of an argument (design 43.2).

use dukui_actions_protocol::Arguments;
use manifest::bundle::actions::{Action, ActionKind, ActionOwner};
use mcp::connection::Key;
use mcp::prompt::{COMPLETION_MAX, Completion, Reference, Role};
use mcp::protocol::Reply;
use mcp::resource::{Body, Contents, Resource};
use mcp::server::Failure;
use serde_json::Value;

use super::own::paced;
use super::result::{self, clean};
use super::{Desk, Pending, Showed, View, arguments};
use crate::catalog::address::{Address, SCHEME};
use crate::catalog::{App, skill, tool};
use crate::state::{Came, Order, Wants};

/// The media type of every query's answer.
pub(super) const JSON: &str = "application/json";

/// The argument that names a document, and the type of its ID.
const DOCUMENT: &str = "document";
const DOCUMENT_ID: &str = "document-id";

/// The most open documents of one app that are listed: more windows than a
/// person has.
const DOCUMENTS_MOST: usize = 256;

/// The longest ID of a document listed, and the longest value a completion
/// is asked for.
const ID_MOST: usize = 256;
const TYPED_MOST: usize = 1000;

/// Whether `action` is a query of a document.
fn of_document(action: &Action) -> bool {
    action.scriptable
        && action.kind == ActionKind::Query
        && action.owner == ActionOwner::Document
        && action.input_schema.properties() == [DOCUMENT]
}

/// Whether `app` has queries of documents.
pub(super) fn has_documents(app: &App) -> bool {
    app.actions.list.iter().any(of_document)
}

/// The group of `action`, which names the documents it reads.
fn group(action: &Action) -> Option<&str> {
    action.id.0.split_once('.').map(|(group, _)| group)
}

/// The type of the ID the argument `name` of `action` takes, if it is one
/// of the app's.
fn id_type<'a>(app: &App, action: &'a Action, name: &str) -> Option<&'a str> {
    let schema = action.input_schema.json();
    let reference = schema["properties"][name]["$ref"].as_str()?.strip_prefix("#/$defs/")?;
    app.actions.ids.iter().any(|id| id == reference).then_some(reference)
}

/// The query of the model of `app` that reads what an ID of the type `kind`
/// names.
pub(super) fn template_of<'a>(app: &'a App, kind: &str) -> Option<&'a Action> {
    app.actions.list.iter().find(|action| {
        action.scriptable
            && action.kind == ActionKind::Query
            && action.owner == ActionOwner::Model
            && matches!(action.input_schema.properties().as_slice(),
                [name] if id_type(app, action, name) == Some(kind))
    })
}

/// The open documents of `app` as resources, and the names given out.
pub(super) fn documents(
    view: &View<'_>,
    app: &App,
    prefix: &str,
) -> (Vec<Resource>, Option<Showed>) {
    let queries: Vec<&Action> = app.actions.list.iter().filter(|a| of_document(a)).collect();
    let mut resources = Vec::new();
    let mut ids = Vec::new();
    let open = view.running.documents(&app.key);
    for document in open.iter().filter(|d| d.id.len() <= ID_MOST).take(DOCUMENTS_MOST) {
        for query in &queries {
            if group(query) != Some(document.group.as_str()) {
                continue;
            }
            let address = Address {
                prefix: prefix.into(),
                query: query.id.clone(),
                id: Some(document.id.clone()),
                arguments: Vec::new(),
            };
            resources.push(Resource {
                uri: address.to_string(),
                name: format!("{prefix}_{}", query.name),
                title: Some(clean(&document.name)),
                description: query.description.as_ref().map(|d| d.0.clone()),
                mime_type: Some(JSON.into()),
                size: None,
                icons: Vec::new(),
                audience: vec![Role::User, Role::Assistant],
            });
            let id = (DOCUMENT_ID.to_owned(), document.id.clone());
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let shown = (!ids.is_empty()).then(|| Showed {
        app: app.key.clone(),
        what: "the names of its open documents".into(),
        ids,
    });
    (resources, shown)
}

/// The value of the argument `name` of `action` that `text` writes: the
/// text itself where the schema takes a string, else its JSON.
pub(super) fn typed(action: &Action, name: &str, text: &str) -> Value {
    let root = action.input_schema.json();
    let string = Value::from(text);
    if arguments::fits(root, &root["properties"][name], &string) {
        return string;
    }
    serde_json::from_str(text).unwrap_or(string)
}

/// The argument of the query `action` that an address takes as `/VALUE`:
/// the ID of one of the app's, or the document.
pub(super) fn path_argument<'a>(app: &App, action: &'a Action) -> Option<&'a str> {
    let properties = action.input_schema.properties();
    let [name] = properties.as_slice() else { return None };
    let takes = match action.owner {
        ActionOwner::Model => id_type(app, action, name).is_some(),
        ActionOwner::Document => of_document(action),
        ActionOwner::Component => false,
    };
    takes.then_some(*name)
}

/// The call that reads what the address `uri` names, when the client may
/// read it and it is there.
pub(super) fn resolve(view: &View<'_>, uri: &str) -> Option<Order> {
    let address = Address::parse(uri).ok()?;
    let (app, _) = view.reach_prefix(&address.prefix)?;
    let action = app.action(&address.query.0)?;
    if action.kind != ActionKind::Query || view.prefixes()?.tool(&app.key, action).is_empty() {
        return None;
    }
    let mut given = Arguments::new();
    if let Some(id) = &address.id {
        let name = path_argument(app, action)?;
        if !address.arguments.is_empty() {
            return None;
        }
        if action.owner == ActionOwner::Document {
            let open = view.running.documents(&app.key);
            open.iter().find(|d| d.id == *id && group(action) == Some(d.group.as_str()))?;
        }
        given.insert(name.to_owned(), typed(action, name, id));
    } else {
        if action.owner == ActionOwner::Document {
            return None;
        }
        for (name, text) in &address.arguments {
            given.insert(name.clone(), typed(action, name, text));
        }
    }
    arguments::check(action.input_schema.json(), &given).ok()?;
    Some(Order {
        app: app.key.clone(),
        action: action.id.clone(),
        arguments: given,
        window: None,
        target: None,
    })
}

impl Desk {
    /// `resources/read`.
    pub(super) fn read(&mut self, view: &View<'_>, key: Key, uri: String) {
        if let Some(rest) = uri.strip_prefix(skill::SCHEME) {
            let prefix = rest.split('/').next().unwrap_or_default();
            let file = view
                .reach_prefix(prefix)
                .and_then(|(app, prefix)| skill::file(app, prefix, &uri, view.open).ok());
            let reply = file.map(|file| Reply::Contents(vec![file]));
            return self.answer(view, key, reply.ok_or(Failure::NoResource(uri)));
        }
        match resolve(view, &uri) {
            Some(order) => {
                self.want(Pending::Read { key, uri }, Wants::Call(order));
            }
            None => {
                let why = paced(view).map_or_else(
                    |told| Failure::Internal(told.to_string()),
                    |()| Failure::NoResource(uri),
                );
                self.answer(view, key, Err(why));
            }
        }
    }

    /// What came of a read.
    pub(super) fn read_ended(&mut self, view: &View<'_>, key: Key, uri: &str, came: Came) {
        let reply = match came {
            Came::Value(value) => contents(view, uri, value).map(|c| Reply::Contents(vec![c])),
            Came::Told(told) => Err(result::failure(&told, uri)),
            _ => Err(Failure::Internal("the resource cannot be read".into())),
        };
        self.answer(view, key, reply);
    }

    /// `completion/complete`.
    pub(super) fn complete(&mut self, view: &View<'_>, key: Key, completion: Completion) {
        let Completion { reference, argument, value: typed, .. } = completion;
        let found = match &reference {
            Reference::Prompt(name) => {
                view.prefixes().and_then(|all| all.by_tool(name)).and_then(|(app, id)| {
                    let action = view.reach(app)?.action(&id.0)?;
                    let is = action.kind == ActionKind::Prompt
                        && action.input_schema.properties().contains(&argument.as_str());
                    is.then(|| (app.clone(), id.0.clone()))
                })
            }
            Reference::Resource(uri) => template(view, uri, &argument),
        };
        let Some((app, action)) = found else {
            let why = Failure::Params("there is no such prompt, resource or argument".into());
            let why = paced(view).map_or_else(|told| Failure::Internal(told.to_string()), |()| why);
            return self.answer(view, key, Err(why));
        };
        if typed.len() > TYPED_MOST {
            let reply = paced(view)
                .map(|()| Reply::Completion(Vec::new()))
                .map_err(|told| Failure::Internal(told.to_string()));
            return self.answer(view, key, reply);
        }
        self.want(Pending::Complete(key), Wants::Complete { app, action, argument, typed });
    }

    /// What came of a completion.
    pub(super) fn complete_ended(&mut self, view: &View<'_>, key: Key, came: Came) {
        let reply = match came {
            Came::Completed { mut values, more } => {
                // The crate says there are more when it is given more than
                // it sends.
                if more && values.len() >= COMPLETION_MAX {
                    values.push(String::new());
                }
                Ok(Reply::Completion(values))
            }
            Came::Told(told) => Err(result::failure(&told, "completion")),
            _ => Err(Failure::Internal("the argument cannot be completed".into())),
        };
        self.answer(view, key, reply);
    }
}

/// The app and the query of the resource template `uri`, whose variable is
/// `argument`.
fn template(view: &View<'_>, uri: &str, argument: &str) -> Option<(crate::who::AppKey, String)> {
    let prefix = uri.strip_prefix(SCHEME)?.split('/').next()?;
    let (app, prefix) = view.reach_prefix(prefix)?;
    let texts = view.state.catalog.texts(&app.key);
    let template =
        tool::templates(app, texts, prefix).into_iter().find(|one| one.uri_template == uri)?;
    let rest = template.uri_template.strip_suffix(&format!("/{{{argument}}}"))?;
    Some((app.key.clone(), rest.rsplit('/').next()?.to_owned()))
}

/// The contents of a resource whose query answered `value`.
fn contents(view: &View<'_>, uri: &str, value: Value) -> Result<Contents, Failure> {
    let gone = || Failure::NoResource(uri.into());
    let order = resolve(view, uri).ok_or_else(gone)?;
    let app = view.state.catalog.app(&order.app).ok_or_else(gone)?;
    let action = app.action(&order.action.0).ok_or_else(gone)?;
    let result = result::of(view, app, action, Ok(Some(value)));
    if result.is_error {
        return Err(Failure::Internal(result::text(&result)));
    }
    let text = result.structured.map_or_else(String::new, |value| value.to_string());
    Ok(Contents { uri: uri.into(), mime_type: Some(JSON.into()), body: Body::Text(text) })
}
