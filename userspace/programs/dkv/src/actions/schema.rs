// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The JSON Schema of the folder's types: the text form of a value, as
//! dukui-commands(5) describes it under VALUES, which is what a client
//! sends and is answered with.
//!
//! A declared type goes in the schema's `$defs` under its own ID, so that
//! the reader of a manifest can tell an ID from a number, and a record
//! that holds itself, such as a tree's row, has an end.

use std::collections::{BTreeMap, BTreeSet};

use manifest::bundle::actions::{
    DESCRIPTION_MAX, QUOTED, VALUE, ValueSchema, check_description, pattern,
};
use serde_json::{Map, Value, json};

use super::folder::{Argument, Entry, Shape, Type, Variant};

/// The types only the person can give, by dropping a file or typing into a
/// control: no script and no client carries one.
pub(super) const PERSONS: [&str; 4] = ["secret", "file-ref", "edit", "rich-edit"];

/// The type of a text that somebody else wrote, such as a file's name. Only
/// an answer holds one.
const QUOTED_TEXT: &str = "quoted";

/// The built-in type that names an open document, which is an ID as the
/// app's own are.
const DOCUMENT_ID: &str = "document-id";

/// Makes the schemas of one folder's types.
#[derive(Clone, Copy)]
pub(super) struct Schemas<'a> {
    /// The types the app and its libraries declare.
    pub types: &'a BTreeMap<String, Shape>,
}

/// The parts of a schema in the making: the declared types it refers to.
type Used = BTreeSet<String>;

impl Schemas<'_> {
    /// The schema of `entry`'s arguments: an object with a property for
    /// each, which it requires unless it is an `option`.
    pub fn arguments(self, entry: &Entry) -> Result<ValueSchema, String> {
        if let Some(argument) = entry.args.iter().find(|arg| self.holds(&arg.ty, &[QUOTED_TEXT])) {
            return Err(format!(
                "`{}` of the type `{QUOTED_TEXT}`, which only an answer has: an argument is what \
                 the client itself writes, so it is a `string`",
                argument.name
            ));
        }
        let mut used = Used::new();
        let mut root = self.object(&entry.args, &mut used)?;
        if let Some((name, (low, high))) = entry.value.as_ref().zip(range(entry))
            && let Some(Value::Object(schema)) =
                root.get_mut("properties").and_then(|all| all.get_mut(name))
            && matches!(schema.get("type").and_then(Value::as_str), Some("integer" | "number"))
        {
            schema.insert("minimum".into(), low);
            schema.insert("maximum".into(), high);
        }
        self.whole(root, used)
    }

    /// The schema of what a query, or a command marked `returns`, answers:
    /// a value that is no object goes out as `{"value": ..}`, since many
    /// clients take only an object. With the schema comes whether the value
    /// is wrapped so.
    pub fn answer(self, ty: &Type) -> Result<(ValueSchema, bool), String> {
        let mut used = Used::new();
        let (root, wrapped) = match self.root(ty, &mut used)? {
            Some(object) => (object, false),
            None => {
                let object = json!({
                    "type": "object",
                    "properties": {VALUE: self.of(ty, &mut used)?},
                    "required": [VALUE],
                    "additionalProperties": false,
                });
                (object, true)
            }
        };
        Ok((self.whole(root, used)?, wrapped))
    }

    /// The schema of a value that is an object, written out rather than
    /// referred to, as a client asks of a schema's root.
    fn root(self, ty: &Type, used: &mut Used) -> Result<Option<Value>, String> {
        let Type::Named(mut name) = ty.clone() else { return Ok(None) };
        // One step for each declared type is as many as newtypes that do
        // not go round in a circle can take.
        for _ in 0..=self.types.len() {
            match self.types.get(&name) {
                Some(Shape::Fields(fields)) => return self.object(fields, used).map(Some),
                Some(Shape::Newtype(Type::Named(inner))) => name.clone_from(inner),
                Some(_) => return Ok(None),
                None => return Ok(builtin(&name).filter(|schema| schema["type"] == "object")),
            }
        }
        Ok(None)
    }

    /// Adds the `$defs` that `root` needs, and theirs.
    fn whole(self, mut root: Value, used: Used) -> Result<ValueSchema, String> {
        let mut defs = Map::new();
        let mut next: Vec<String> = used.into_iter().collect();
        while let Some(name) = next.pop() {
            if defs.contains_key(&name) {
                continue;
            }
            let mut more = Used::new();
            let schema = match self.types.get(&name) {
                None => json!({"type": "string", "pattern": pattern::U64}),
                Some(Shape::Newtype(inner)) => self.of(inner, &mut more)?,
                Some(Shape::Fields(fields)) => self.object(fields, &mut more)?,
                Some(Shape::Variants(variants)) => self.variants(variants, &mut more)?,
            };
            defs.insert(name, schema);
            next.extend(more);
        }
        if !defs.is_empty() {
            root["$defs"] = Value::Object(defs);
        }
        ValueSchema::new(root)
    }

    /// The schema of a value of type `ty`.
    fn of(self, ty: &Type, used: &mut Used) -> Result<Value, String> {
        match ty {
            Type::Named(name) if self.types.contains_key(name) || name == DOCUMENT_ID => {
                used.insert(name.clone());
                Ok(json!({"$ref": format!("#/$defs/{name}")}))
            }
            Type::Named(name) => builtin(name).ok_or_else(|| {
                format!("the type `{name}`, which no script or client can write a value of")
            }),
            Type::Of(kind, Some(of)) => {
                let of = self.of(of, used)?;
                match kind.as_str() {
                    "keys" | "list" => Ok(json!({"type": "array", "items": of})),
                    "option" => Ok(json!({"anyOf": [of, {"type": "null"}]})),
                    _ => Err(format!(
                        "a `{kind}`, which DukUI hands a command and no script or client can write"
                    )),
                }
            }
            Type::Of(kind, None) => Err(format!("a `{kind}` of nothing")),
            Type::Tuple(items) => {
                let schemas =
                    items.iter().map(|item| self.of(item, used)).collect::<Result<Vec<_>, _>>()?;
                let length = schemas.len();
                Ok(json!({
                    "type": "array", "prefixItems": schemas,
                    "minItems": length, "maxItems": length,
                }))
            }
        }
    }

    /// An object with a property for each of `fields`.
    fn object(self, fields: &[Argument], used: &mut Used) -> Result<Value, String> {
        let mut properties = Map::new();
        let mut required = Vec::new();
        for field in fields {
            let mut schema = self.of(&field.ty, used)?;
            // One that a client's model may not be handed is a finding of
            // its own, which names the argument.
            let description = field.description.as_deref().map(one_line);
            let fits = |text: &String| check_description(text, DESCRIPTION_MAX).is_ok();
            if let Some(description) = description.filter(fits) {
                schema["description"] = description.into();
            }
            properties.insert(field.name.clone(), schema);
            if !matches!(&field.ty, Type::Of(kind, _) if kind == "option") {
                required.push(field.name.as_str());
            }
        }
        let mut object = json!({
            "type": "object", "properties": properties, "additionalProperties": false,
        });
        if !required.is_empty() {
            object["required"] = required.into();
        }
        Ok(object)
    }

    /// An enum: its plain variants by their names, and each that carries
    /// something as a map of its name to its fields.
    fn variants(self, variants: &[Variant], used: &mut Used) -> Result<Value, String> {
        let plain: Vec<&str> =
            variants.iter().filter(|v| v.fields.is_empty()).map(|v| v.name.as_str()).collect();
        let mut choices = Vec::new();
        if !plain.is_empty() {
            choices.push(json!({"type": "string", "enum": plain}));
        }
        for variant in variants.iter().filter(|variant| !variant.fields.is_empty()) {
            choices.push(json!({
                "type": "object",
                "properties": {variant.name.as_str(): self.object(&variant.fields, used)?},
                "required": [variant.name],
                "additionalProperties": false,
            }));
        }
        match choices.len() {
            0 => Err("an enum with no variants, which has no value".into()),
            1 => Ok(choices.remove(0)),
            _ => Ok(json!({"oneOf": choices})),
        }
    }

    /// The declared types that are IDs: a type of the app's own made of an
    /// integer. A type made of text is none, since a client may write
    /// anything in it.
    pub fn ids(self) -> BTreeSet<String> {
        let is_id = |shape: &Shape| matches!(shape, Shape::Newtype(Type::Named(of)) if integer(of).is_some());
        self.types
            .iter()
            .filter(|(_, shape)| is_id(shape))
            .map(|(id, _)| id.clone())
            .chain([DOCUMENT_ID.to_owned()])
            .collect()
    }

    /// Whether a value of `ty` is one only the person can give, or holds
    /// one.
    pub fn is_the_persons(self, ty: &Type) -> bool {
        self.holds(ty, &PERSONS)
    }

    /// Whether `ty` is one of the types `sought`, or holds one.
    fn holds(self, ty: &Type, sought: &[&str]) -> bool {
        let mut met = BTreeSet::new();
        let mut next = vec![ty];
        while let Some(ty) = next.pop() {
            match ty {
                Type::Named(name) if sought.contains(&name.as_str()) => return true,
                Type::Named(name) => {
                    if let Some(shape) = self.types.get(name)
                        && met.insert(name)
                    {
                        next.extend(parts(shape));
                    }
                }
                Type::Of(_, of) => next.extend(of.as_deref()),
                Type::Tuple(items) => next.extend(items),
            }
        }
        false
    }
}

/// The types a declared type is made of.
fn parts(shape: &Shape) -> Vec<&Type> {
    match shape {
        Shape::Newtype(ty) => vec![ty],
        Shape::Fields(fields) => fields.iter().map(|field| &field.ty).collect(),
        Shape::Variants(variants) => {
            variants.iter().flat_map(|variant| &variant.fields).map(|field| &field.ty).collect()
        }
    }
}

/// The schema of an integer type: a decimal string for one that a JSON
/// number cannot hold whole.
fn integer(name: &str) -> Option<Value> {
    let number =
        |low: i64, high: i64| Some(json!({"type": "integer", "minimum": low, "maximum": high}));
    let text = |pattern: &str| Some(json!({"type": "string", "pattern": pattern}));
    match name {
        "i8" => number(i8::MIN.into(), i8::MAX.into()),
        "i16" => number(i16::MIN.into(), i16::MAX.into()),
        "i32" => number(i32::MIN.into(), i32::MAX.into()),
        "u8" => number(0, u8::MAX.into()),
        "u16" => number(0, u16::MAX.into()),
        "u32" => number(0, u32::MAX.into()),
        "i64" => text(pattern::I64),
        "u64" => text(pattern::U64),
        "i128" => text(pattern::I128),
        "u128" => text(pattern::U128),
        _ => None,
    }
}

/// The schema of a built-in type that a command, or a query's answer, may
/// hold.
fn builtin(name: &str) -> Option<Value> {
    let text = |pattern: &str| json!({"type": "string", "pattern": pattern});
    let floats = |names: &[&str]| {
        let properties: Map<String, Value> =
            names.iter().map(|name| ((*name).to_owned(), json!({"type": "number"}))).collect();
        json!({
            "type": "object", "properties": properties, "required": names,
            "additionalProperties": false,
        })
    };
    let schema = match name {
        "bool" => json!({"type": "boolean"}),
        "f32" | "f64" => json!({"type": "number"}),
        "string" | "color" | "font-family" | "time-zone" | "relative-path" => {
            json!({"type": "string"})
        }
        QUOTED_TEXT => json!({"type": "string", QUOTED: true}),
        "char" => json!({"type": "string", "minLength": 1, "maxLength": 1}),
        "decimal" => text(pattern::DECIMAL),
        "duration" => text(pattern::DURATION),
        "time" => text(pattern::TIME),
        "url" => text(pattern::URL),
        "date" | "date-time" => json!({"type": "string", "format": name}),
        "weekday" => json!({"type": "string", "enum": [
            "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday",
        ]}),
        "hour-cycle" => json!({"type": "string", "enum": ["H12", "H23"]}),
        // Markdown, which is what clients write, or the blocks it stands for.
        "rich-text" => json!({"anyOf": [
            {"type": "string"},
            {"type": "array", "items": {
                "type": "object",
                "properties": {"kind": {"type": "string"}},
                "required": ["kind"],
            }},
        ]}),
        "point" | "vector" => floats(&["x", "y"]),
        "size" => floats(&["width", "height"]),
        "rect" => {
            let mut rect = floats(&["origin", "size"]);
            rect["properties"]["origin"] = floats(&["x", "y"]);
            rect["properties"]["size"] = floats(&["width", "height"]);
            rect
        }
        "transform" => {
            let mut transform = floats(&["offset", "scale", "rotation"]);
            transform["properties"]["offset"] = floats(&["x", "y"]);
            transform
        }
        // Nothing a client writes fits: the command is listed so that the
        // person can see it, and never offered.
        _ if PERSONS.contains(&name) => json!({"not": {}}),
        _ => return integer(name),
    };
    Some(schema)
}

/// The answer of a command that is not marked `returns`: that it is done,
/// and the name of the undo step it recorded, if any.
pub(super) fn done() -> Value {
    json!({
        "type": "object",
        "properties": {"done": {"const": true}, "undo": {"type": "string"}},
        "required": ["done"],
        "additionalProperties": false,
    })
}

/// The ends of an entry's `range`, when it is two numbers: one written with
/// the names of constants says nothing here.
pub(super) fn range(entry: &Entry) -> Option<(Value, Value)> {
    let (low, high) = entry.range.as_ref()?.split_once("..=")?;
    let end = |text: &str| -> Option<Value> {
        let text = text.trim().replace('_', "");
        text.parse::<i64>().ok().map(Value::from).or_else(|| {
            text.parse::<f64>().ok().filter(|number| number.is_finite()).map(Value::from)
        })
    };
    Some((end(low)?, end(high)?))
}

/// A description as one line, as a client's model reads it: the paragraphs
/// of a doc comment follow each other.
pub(super) fn one_line(text: &str) -> String {
    text.split([' ', '\n', '\t', '\r'])
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
