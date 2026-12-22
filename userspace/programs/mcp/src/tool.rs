// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tools: how the list shows one, and what a call answers, in every
//! revision alike.
//!
//! The revisions before 2026-07-28 allow only a JSON object as structured
//! content and at an output schema's root, and their clients check it. A
//! value that is not an object therefore goes out as `{"value": ...}` in
//! every revision, and its schema says so.
//!
//! Whether a tool's answers are wrapped is decided once, from the type and
//! never from a value: an optional record is an object in one answer and
//! null in the next, and its one schema has the wrapper. [`output_schema`]
//! gives the schema and the decision together, and [`ToolResult::value`]
//! takes the decision back.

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
    /// The JSON Schema of its structured content, which has an object at
    /// its root: [`Output::schema`].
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

/// What a tool answers with, as [`output_schema`] settles it.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// The JSON Schema of the structured content.
    pub schema: Value,
    /// Whether each value goes out as `{"value": ...}`, for
    /// [`ToolResult::value`].
    pub wrapped: bool,
}

/// Whether every value of `schema` is an object, going by its `type` or by
/// that of the definition its `$ref` leads to. A choice of several schemas
/// is none, even one between objects.
fn is_object(schema: &Value) -> bool {
    let definitions = schema.get("$defs").and_then(Value::as_object).map_or(0, Map::len);
    let mut here = schema;
    // A chain of references longer than there are definitions is a circle.
    for _ in 0..=definitions {
        if here.get("type").and_then(Value::as_str) == Some("object") {
            return true;
        }
        let next = here
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|reference| reference.strip_prefix('#'))
            .and_then(|pointer| schema.pointer(pointer));
        let Some(next) = next else {
            return false;
        };
        here = next;
    }
    false
}

/// The output of a tool whose value has `schema`: `schema` itself for an
/// object, and else an object with one required member, `value`, that holds
/// it. The wrapper takes over `$defs`, so that the references `#/$defs/...`
/// still resolve.
pub fn output_schema(mut schema: Value) -> Output {
    if is_object(&schema) {
        // Clients of the older revisions want the word at the root, where
        // a reference alone does not have it.
        schema["type"] = "object".into();
        return Output { schema, wrapped: false };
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
    Output { schema: wrapper, wrapped: true }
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
    /// The answer that is `value`: structured, put into `{"value": ...}`
    /// when the tool's answers are `wrapped` ([`Output::wrapped`]), and the
    /// same JSON in a text block for a client that reads only text.
    ///
    /// A value that is no object where none is wrapped breaks the tool's
    /// own schema. No revision could carry it, so the call has failed.
    pub fn value(value: Value, wrapped: bool) -> ToolResult {
        if !wrapped && !value.is_object() {
            return ToolResult::error("the tool's answer is not what its output schema says");
        }
        let structured = if wrapped { json!({ VALUE: value }) } else { value };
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
    fn an_answer_is_wrapped_when_its_tool_s_are_and_whatever_it_holds() {
        let object = ToolResult::value(json!({ "done": true }), false);
        assert_eq!(object.structured, Some(json!({ "done": true })));
        assert_eq!(object.content, [Block::Text(r#"{"done":true}"#.into())]);
        for value in [json!([1, 2]), json!("text"), json!(7), json!(null), json!({ "id": 1 })] {
            let result = ToolResult::value(value.clone(), true);
            let wrapped = json!({ "value": value });
            assert_eq!(result.structured.as_ref(), Some(&wrapped));
            assert_eq!(result.content, [Block::Text(wrapped.to_string())]);
        }
        let broken = ToolResult::value(json!(null), false);
        assert!(broken.is_error && broken.structured.is_none());
    }

    /// The two types whose values may be objects and whose schemas say
    /// more: the answer has the schema's one shape for each value.
    #[test]
    fn an_optional_record_and_an_enum_with_fields_are_wrapped_for_every_value() {
        let record = json!({ "type": "object", "properties": { "id": { "type": "string" } } });
        let optional = json!({ "anyOf": [record, { "type": "null" }] });
        let shape = json!({ "oneOf": [
            { "type": "object", "properties": { "circle": { "type": "number" } } },
            { "type": "object", "properties": { "square": { "type": "number" } } },
        ] });
        for (schema, values) in [
            (optional, [json!({ "id": "a" }), json!(null)]),
            (shape, [json!({ "circle": 1 }), json!({ "square": 2 })]),
        ] {
            let output = output_schema(schema.clone());
            assert!(output.wrapped, "{schema}");
            assert_eq!(output.schema["properties"], json!({ "value": schema }));
            assert_eq!(output.schema["required"], json!(["value"]));
            for value in values {
                let result = ToolResult::value(value.clone(), output.wrapped);
                assert_eq!(result.structured, Some(json!({ "value": value })));
            }
        }
    }

    #[test]
    fn a_reference_is_followed_to_its_end_and_an_object_s_schema_says_so_at_its_root() {
        let object = json!({ "type": "object", "properties": {} });
        assert_eq!(output_schema(object.clone()), Output { schema: object, wrapped: false });
        let definitions = json!({
            "Alias": { "$ref": "#/$defs/Note" },
            "Note": { "type": "object" },
            "Id": { "type": "string" },
            "Name": { "$ref": "#/$defs/Id" },
            "This": { "$ref": "#/$defs/That" },
            "That": { "$ref": "#/$defs/This" },
        });
        for (name, wrapped) in [
            ("Note", false),
            ("Alias", false),
            ("Id", true),
            ("Name", true),
            ("This", true),
            ("Missing", true),
        ] {
            let reference = format!("#/$defs/{name}");
            let output = output_schema(json!({ "$ref": reference, "$defs": definitions }));
            assert_eq!(output.wrapped, wrapped, "{name}");
            assert_eq!(output.schema["type"], "object", "{name}");
            assert_eq!(output.schema["$defs"], definitions, "{name}");
            let holds =
                if wrapped { &output.schema["properties"]["value"] } else { &output.schema };
            assert_eq!(holds["$ref"], reference, "{name}");
        }
    }

    #[test]
    fn a_schema_that_is_no_object_s_is_wrapped_with_its_definitions_at_the_root() {
        let list = json!({
            "type": "array",
            "items": { "$ref": "#/$defs/Id" },
            "$defs": { "Id": { "type": "string" } },
        });
        assert_eq!(
            output_schema(list).schema,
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
