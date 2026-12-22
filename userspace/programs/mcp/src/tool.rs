// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tools: how the list shows one, and what a call answers, in every
//! revision alike.
//!
//! The revisions before 2026-07-28 allow only a JSON object as structured
//! content and at an output schema's root, and their clients check it. A
//! value that is not an object therefore goes out as `{"value": ...}` in
//! every revision, and its schema says so ([`output_schema`]).

use serde_json::{Map, Value, json};

use crate::content::{Block, Icon, put_icons, put_text};
use crate::resource::Resource;

/// The member that holds a value that is not an object.
pub const VALUE: &str = "value";

/// What a tool's call does, for a client's own prompts to its user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Annotations {
    /// A name a person reads, which the older revisions read here.
    pub title: Option<String>,
    /// It changes nothing.
    pub read_only: bool,
    /// It may destroy data.
    pub destructive: bool,
    /// Running it twice leaves what running it once leaves.
    pub idempotent: bool,
    /// It reaches outside the machine.
    pub open_world: bool,
}

/// A tool, as `tools/list` shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    /// The name a client calls it by.
    pub name: String,
    /// The name a person reads.
    pub title: Option<String>,
    /// What it does and when to use it, for the client.
    pub description: String,
    /// The JSON Schema of its arguments, an object's.
    pub input: Value,
    /// The JSON Schema of its structured content, made by
    /// [`output_schema`].
    pub output: Option<Value>,
    /// What it does.
    pub annotations: Annotations,
    /// Its icons.
    pub icons: Vec<Icon>,
}

impl Tool {
    /// The tool as the list shows it. Every one of the four hints is
    /// sent, since a hint that is left out means the riskier answer.
    pub(crate) fn json(&self) -> Value {
        let mut annotations = json!({
            "readOnlyHint": self.annotations.read_only,
            "destructiveHint": self.annotations.destructive,
            "idempotentHint": self.annotations.idempotent,
            "openWorldHint": self.annotations.open_world,
        });
        put_text(&mut annotations, "title", self.annotations.title.as_deref());
        let mut tool = json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input,
            "annotations": annotations,
        });
        put_text(&mut tool, "title", self.title.as_deref());
        put_icons(&mut tool, &self.icons);
        if let Some(output) = &self.output {
            tool["outputSchema"] = output.clone();
        }
        tool
    }
}

/// Whether a value of `schema` is something other than an object, going
/// by the schema's `type` or by the definition its `$ref` names.
fn is_wrapped(schema: &Value) -> bool {
    let target = schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|reference| reference.strip_prefix('#'))
        .and_then(|pointer| schema.pointer(pointer));
    target.unwrap_or(schema).get("type").and_then(Value::as_str) != Some("object")
}

/// The output schema of a tool whose value has `schema`: `schema` itself
/// for an object, and else an object with one required member, `value`,
/// that holds it. The wrapper takes over `$defs`, so that the references
/// `#/$defs/...` still resolve.
pub fn output_schema(mut schema: Value) -> Value {
    if !is_wrapped(&schema) {
        return schema;
    }
    let definitions = schema.as_object_mut().and_then(|fields| fields.remove("$defs"));
    let mut wrapper = json!({
        "type": "object",
        "properties": { VALUE: schema },
        "required": [VALUE],
        "additionalProperties": false,
    });
    if let Some(definitions) = definitions {
        wrapper["$defs"] = definitions;
    }
    wrapper
}

/// What a tool's call answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolResult {
    /// What the client's model reads.
    pub content: Vec<Block>,
    /// The value the output schema describes.
    pub structured: Option<Value>,
    /// The call failed, and the content says why.
    pub is_error: bool,
    /// The result's `_meta`.
    pub meta: Map<String, Value>,
}

impl ToolResult {
    /// The answer that is `value`: structured, wrapped when it is not an
    /// object, and the same JSON in a text block for a client that reads
    /// only text.
    pub fn value(value: Value) -> ToolResult {
        let structured = if value.is_object() { value } else { json!({ VALUE: value }) };
        ToolResult {
            content: vec![Block::Text(structured.to_string())],
            structured: Some(structured),
            ..ToolResult::default()
        }
    }

    /// The call failed for `reason`. It carries no structured content,
    /// since a client checks that against the tool's output schema even
    /// for a failure, and would refuse the reason.
    pub fn error(reason: impl Into<String>) -> ToolResult {
        ToolResult {
            content: vec![Block::Text(reason.into())],
            is_error: true,
            ..ToolResult::default()
        }
    }

    /// Adds a link to `resource`, such as the one the call made.
    #[must_use]
    pub fn with_link(mut self, resource: Resource) -> ToolResult {
        self.content.push(Block::Link(resource));
        self
    }

    /// The result as JSON, without what only an era adds.
    pub(crate) fn json(&self) -> Value {
        let mut result = json!({
            "content": self.content.iter().map(Block::json).collect::<Vec<Value>>(),
            "isError": self.is_error,
        });
        if let Some(structured) = &self.structured {
            result["structuredContent"] = structured.clone();
        }
        if !self.meta.is_empty() {
            result["_meta"] = Value::Object(self.meta.clone());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_goes_as_it_is_and_any_other_value_is_wrapped() {
        let object = ToolResult::value(json!({ "done": true }));
        assert_eq!(object.structured, Some(json!({ "done": true })));
        for value in [json!([1, 2]), json!("text"), json!(7), json!(null)] {
            let result = ToolResult::value(value.clone());
            let wrapped = json!({ "value": value });
            assert_eq!(result.structured.as_ref(), Some(&wrapped));
            assert_eq!(result.content, [Block::Text(wrapped.to_string())]);
        }
    }

    #[test]
    fn a_schema_that_is_no_object_s_is_wrapped_with_its_definitions_at_the_root() {
        let object = json!({ "type": "object", "properties": {} });
        assert_eq!(output_schema(object.clone()), object);
        let named = json!({ "$ref": "#/$defs/Note", "$defs": { "Note": { "type": "object" } } });
        assert_eq!(output_schema(named.clone()), named);

        let list = json!({
            "type": "array",
            "items": { "$ref": "#/$defs/Id" },
            "$defs": { "Id": { "type": "string" } },
        });
        assert_eq!(
            output_schema(list),
            json!({
                "type": "object",
                "properties": {
                    "value": { "type": "array", "items": { "$ref": "#/$defs/Id" } },
                },
                "required": ["value"],
                "additionalProperties": false,
                "$defs": { "Id": { "type": "string" } },
            })
        );
    }

    #[test]
    fn a_failure_has_no_structured_content() {
        let result = ToolResult::error("the note is gone").json();
        assert_eq!(
            result,
            json!({
                "content": [{ "type": "text", "text": "the note is gone" }],
                "isError": true,
            })
        );
    }
}
