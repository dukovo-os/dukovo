// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What came of a call, as the result of a tool or a resource's contents
//! (design 43.2, "Answers", and 43.4's table of failures).

use manifest::bundle::actions::{Action, ActionKind, VALUE};
use mcp::content::Block;
use mcp::resource::{Body, Contents, Resource};
use mcp::server::Failure;
use mcp::tool::ToolResult;
use serde_json::{Value, json};

use super::{View, arguments, quoted, resource};
use crate::catalog::App;
use crate::catalog::address::Address;
use crate::catalog::tool as catalog_tool;
use crate::told::Told;

/// The key of a result's `_meta` that says the app stopped the work.
const CANCELED_KEY: &str = "org.dukovo/canceled";

/// What a client is told of an answer that its output schema does not hold.
const NOT_WHAT_IT_SAYS: &str = "the tool's answer is not what its output schema says";

/// The most characters of a name that an app gives.
const NAME_MOST: usize = 80;

/// `name` as one line with nothing hidden, at most [`NAME_MOST`] characters.
pub(super) fn clean(name: &str) -> String {
    let shown = |c: &char| !c.is_control() && manifest::unseen::shown_as_is(*c);
    name.chars().filter(shown).take(NAME_MOST).collect()
}

/// The result that says `told`.
pub(super) fn told(told: &Told) -> ToolResult {
    let mut result = ToolResult::error(told.to_string());
    if told.is_stopped() {
        result.meta.insert(CANCELED_KEY.into(), true.into());
    }
    result
}

/// Whether the reply of the command `action` is a value and not `done`.
pub(super) fn returns(action: &Action) -> bool {
    let done = action.output_schema.as_ref().is_none_or(|schema| {
        let mut properties = schema.properties();
        properties.sort_unstable();
        properties == ["done", "undo"]
    });
    action.kind == ActionKind::Command && !done
}

/// The link to the resource that reads what `value`, a command's reply,
/// names, when it is an ID that a template of `app` takes.
fn link(view: &View<'_>, app: &App, action: &Action, value: &Value) -> Option<Resource> {
    if !returns(action) || !action.output_wrapped {
        return None;
    }
    let schema = action.output_schema.as_ref()?.json();
    let kind = schema["properties"][VALUE]["$ref"].as_str()?.strip_prefix("#/$defs/")?;
    if !app.actions.ids.iter().any(|id| id == kind) {
        return None;
    }
    let id = match value {
        Value::String(id) => id.clone(),
        Value::Number(id) => id.to_string(),
        _ => return None,
    };
    let prefix = view.prefixes()?.prefix(&app.key)?;
    let query = resource::template_of(app, kind)?;
    let address =
        Address { prefix: prefix.into(), query: query.id.clone(), id: Some(id), arguments: vec![] };
    Some(Resource {
        uri: address.to_string(),
        name: format!("{prefix}_{}", query.name),
        mime_type: Some(catalog_tool::media_type(query).into()),
        ..Resource::default()
    })
}

/// The result of a call of `action` of `app` that ended with `came`, which
/// is a value, a command that ran, or a [`Told`].
pub(super) fn of(
    view: &View<'_>,
    app: &App,
    action: &Action,
    came: Result<Option<Value>, Told>,
) -> ToolResult {
    match came {
        Ok(Some(value)) => {
            let linked = link(view, app, action, &value);
            let mut result = ToolResult::value(value, action.output_wrapped);
            // The client's own check against the schema would fail on it,
            // and its model would see a fault of the protocol.
            let fits = action.output_schema.as_ref().is_none_or(|schema| {
                let answer = result.structured.as_ref();
                answer.is_some_and(|answer| arguments::answer_fits(schema.json(), answer))
            });
            if !fits {
                return ToolResult::error(NOT_WHAT_IT_SAYS);
            }
            if action.quotes()
                && let Some(mut answer) = result.structured.take()
            {
                // With no structured answer: many clients show their model
                // that alone, which would be marks with no texts.
                let Ok(texts) = quoted::marked(action, &mut answer) else {
                    return ToolResult::error(NOT_WHAT_IT_SAYS);
                };
                let parts = [Some(answer.to_string()), texts];
                result.content = parts.into_iter().flatten().map(Block::Text).collect();
            }
            match linked {
                Some(link) => result.with_link(link),
                None => result,
            }
        }
        Ok(None) => ToolResult::value(json!({ "done": true }), false),
        Err(why) => told(&why),
    }
}

/// The result of a command that ran and left the undo step `undo`.
pub(super) fn done(undo: Option<&str>) -> ToolResult {
    let mut value = json!({ "done": true });
    if let Some(undo) = undo {
        value["undo"] = clean(undo).into();
    }
    ToolResult::value(value, false)
}

/// What the resource `uri` holds, which is what the query `action` answered
/// in `result`.
pub(super) fn contents(uri: String, action: &Action, result: &ToolResult) -> Contents {
    let body = Body::Text(text(result));
    Contents { uri, mime_type: Some(catalog_tool::media_type(action).into()), body }
}

/// The text of a result, its parts one under the other.
pub(super) fn text(result: &ToolResult) -> String {
    let texts = result.content.iter().filter_map(|block| match block {
        Block::Text(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n\n")
}

/// The error that answers, in another method than a tool's call, what was
/// told in `told`, about the resource or prompt `name`.
pub(super) fn failure(told: &Told, name: &str) -> Failure {
    match told {
        Told::NoSuchAction | Told::NoWindow => Failure::NoResource(name.into()),
        Told::Arguments(why) => Failure::Params(why.clone()),
        other => Failure::Internal(other.to_string()),
    }
}
