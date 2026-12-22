// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Prompts, and `completion/complete`, which completes a prompt's
//! argument or a resource template's variable.

use serde_json::{Map, Value, json};

use crate::content::{Block, Icon, put_icons, put_text};
use crate::rpc::Error;

/// The most values one completion answers with.
pub const COMPLETION_MAX: usize = 100;

/// An argument of a prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Argument {
    /// The name a client sends it by.
    pub name: String,
    /// The name a person reads.
    pub title: Option<String>,
    /// What it is for.
    pub description: Option<String>,
    /// Whether it must be given.
    pub required: bool,
}

/// A prompt, as `prompts/list` shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prompt {
    /// The name a client asks for it by.
    pub name: String,
    /// The name a person reads.
    pub title: Option<String>,
    /// What it asks of the client's model.
    pub description: Option<String>,
    /// Its arguments.
    pub arguments: Vec<Argument>,
    /// Its icons.
    pub icons: Vec<Icon>,
}

impl Prompt {
    /// The prompt as JSON.
    pub(crate) fn json(&self) -> Value {
        let arguments: Vec<Value> = self
            .arguments
            .iter()
            .map(|argument| {
                let mut object = json!({ "name": argument.name, "required": argument.required });
                put_text(&mut object, "title", argument.title.as_deref());
                put_text(&mut object, "description", argument.description.as_deref());
                object
            })
            .collect();
        let mut prompt = json!({ "name": self.name, "arguments": arguments });
        put_text(&mut prompt, "title", self.title.as_deref());
        put_text(&mut prompt, "description", self.description.as_deref());
        put_icons(&mut prompt, &self.icons);
        prompt
    }
}

/// Who says a message of a prompt, or whom a resource is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The person.
    User,
    /// The client's model.
    Assistant,
}

impl Role {
    /// The role as JSON writes it.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

/// One message of a prompt.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptMessage {
    /// Who says it.
    pub role: Role,
    /// What is said.
    pub content: Block,
}

impl PromptMessage {
    /// The message as JSON.
    pub(crate) fn json(&self) -> Value {
        json!({ "role": self.role.word(), "content": self.content.json() })
    }
}

/// What a completion completes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reference {
    /// An argument of the prompt of this name.
    Prompt(String),
    /// A variable of the resource template at this address.
    Resource(String),
}

/// A `completion/complete`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// What is completed.
    pub reference: Reference,
    /// The argument or variable.
    pub argument: String,
    /// What is typed of it.
    pub value: String,
    /// The arguments already settled.
    pub context: Vec<(String, String)>,
}

/// The completion that `params` ask for.
///
/// # Errors
///
/// Parameters that are not a completion's.
pub(crate) fn completion(params: &Map<String, Value>) -> Result<Completion, Error> {
    let bad = || Error::params("the completion names no reference and argument");
    let reference = params.get("ref").and_then(Value::as_object).ok_or_else(bad)?;
    let text = |object: &Map<String, Value>, key: &str| {
        object.get(key).and_then(Value::as_str).map(str::to_string)
    };
    let reference = match text(reference, "type").as_deref() {
        Some("ref/prompt") => Reference::Prompt(text(reference, "name").ok_or_else(bad)?),
        Some("ref/resource") => Reference::Resource(text(reference, "uri").ok_or_else(bad)?),
        _ => return Err(bad()),
    };
    let argument = params.get("argument").and_then(Value::as_object).ok_or_else(bad)?;
    let settled = params
        .get("context")
        .and_then(|context| context.get("arguments"))
        .and_then(Value::as_object);
    let context = settled
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
        .collect();
    Ok(Completion {
        reference,
        argument: text(argument, "name").ok_or_else(bad)?,
        value: text(argument, "value").ok_or_else(bad)?,
        context,
    })
}

/// The result of a completion with `values`, the best first. Only the
/// first [`COMPLETION_MAX`] are sent, and the result says how many there
/// are.
pub(crate) fn completed(values: &[String]) -> Value {
    let shown = &values[..values.len().min(COMPLETION_MAX)];
    json!({
        "completion": {
            "values": shown,
            "total": values.len(),
            "hasMore": values.len() > shown.len(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(value: &Value) -> Map<String, Value> {
        value.as_object().expect("an object").clone()
    }

    #[test]
    fn both_kinds_of_reference_are_read() {
        let asked = completion(&params(&json!({
            "ref": { "type": "ref/prompt", "name": "summarize" },
            "argument": { "name": "note", "value": "we" },
            "context": { "arguments": { "folder": "work" } },
        })))
        .expect("a completion");
        assert_eq!(asked.reference, Reference::Prompt("summarize".into()));
        assert_eq!((asked.argument.as_str(), asked.value.as_str()), ("note", "we"));
        assert_eq!(asked.context, [("folder".to_string(), "work".to_string())]);
        let asked = completion(&params(&json!({
            "ref": { "type": "ref/resource", "uri": "dukovo://notes/{note}" },
            "argument": { "name": "note", "value": "" },
        })))
        .expect("a completion");
        assert_eq!(asked.reference, Reference::Resource("dukovo://notes/{note}".into()));
    }

    #[test]
    fn what_is_no_completion_is_refused() {
        for wrong in [
            json!({}),
            json!({ "ref": { "type": "ref/tool", "name": "x" },
                    "argument": { "name": "a", "value": "" } }),
            json!({ "ref": { "type": "ref/prompt" }, "argument": { "name": "a", "value": "" } }),
            json!({ "ref": { "type": "ref/prompt", "name": "p" }, "argument": { "name": "a" } }),
        ] {
            assert!(completion(&params(&wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_completion_holds_at_most_a_hundred_values() {
        let many: Vec<String> = (0..150).map(|n| n.to_string()).collect();
        let result = completed(&many);
        assert_eq!(result["completion"]["values"].as_array().map(Vec::len), Some(100));
        assert_eq!(result["completion"]["total"], 150);
        assert_eq!(result["completion"]["hasMore"], true);
        let few = completed(&many[..2]);
        assert_eq!(
            few["completion"],
            json!({ "values": ["0", "1"], "total": 2, "hasMore": false })
        );
    }
}
