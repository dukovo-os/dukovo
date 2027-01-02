// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Queries, prompts and completions by their IDs (sections 9.12 to 9.14 of
//! the design), with a client's arguments and answers as JSON.
//!
//! `#[queries]` and `#[prompts]` write how an owner is asked by name, and
//! `declare` lists it; this finds the owner among the app's models,
//! windows and parts. A query that no owner answers is one its owner's
//! `declare` leaves out, which the commands folder's test names.

#[cfg(test)]
mod tests;

use dukui_actions_protocol::{Arguments, Message, NAMES_MOST, Shown, Stricter};
use serde_json::{Map, Value};

use super::words::{ActsOn, Node, Reader, Words};
use crate::Text;
use crate::folder::{ArgSchema, Entry, PromptSchema, QuerySchema, Shape, TypeRef, Types};
use crate::i18n::pieces::{Raw, Var};
use crate::ids::Address;
use crate::query::{OfferedPrompts, OfferedQueries, PromptPart};
use crate::runtime::Runtime;
use crate::task::Making;

/// The most characters of a name or a string that a prompt's text quotes
/// (section 9.13).
const QUOTED_MOST: usize = 80;

/// The answer of a query asked by its ID. An `Err` is why the app could
/// not answer, in English.
pub enum Answer {
    /// It was in hand.
    Now(Result<Value, String>),
    /// A task makes it.
    Later(Making<Result<Value, String>>),
}

impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Answer::Now(answer) => f.debug_tuple("Now").field(answer).finish(),
            Answer::Later(_) => f.write_str("Later(..)"),
        }
    }
}

/// An owner's queries, the one asked for among them.
struct FoundQuery {
    offered: OfferedQueries,
    schema: QuerySchema,
    types: Types,
}

/// An owner's prompts, the one asked for among them.
struct FoundPrompt {
    offered: OfferedPrompts,
    name: String,
    args: Vec<ArgSchema>,
    message: Entry,
    types: Types,
}

impl Runtime {
    /// Whether `owner`, a model or a component, answers the query `id` of a
    /// client. A private query answers the app's own tests alone.
    pub(crate) fn answers(&mut self, owner: Address, id: &str) -> bool {
        self.query_of(owner, id).is_some_and(|found| !found.schema.flags.contains(&"private"))
    }

    fn query_of(&mut self, owner: Address, id: &str) -> Option<FoundQuery> {
        let offered = self.offering_of(owner)?.queries?;
        let name = id.strip_prefix(offered.prefix)?.strip_prefix('.')?;
        let mut types = Types::default();
        let schema = (offered.schemas)(&mut types).into_iter().find(|query| query.name == name)?;
        Some(FoundQuery { offered, schema, types })
    }

    fn prompt_of(&mut self, owner: Address, id: &str) -> Option<FoundPrompt> {
        let offered = self.offering_of(owner)?.prompts?;
        let name = id.strip_prefix(offered.prefix)?.strip_prefix('.')?;
        let mut types = Types::default();
        let schema =
            (offered.schemas)(&mut types).into_iter().find(|prompt| prompt.name == name)?;
        let PromptSchema { name, args, message, .. } = schema;
        Some(FoundPrompt { offered, name, args, message, types })
    }

    /// The first owner that has the query `id`.
    pub(crate) fn query_owner(&mut self, id: &str) -> Option<Address> {
        self.owners().into_iter().find(|&owner| self.query_of(owner, id).is_some())
    }

    /// Asks `owner` the query `id`.
    ///
    /// # Errors
    ///
    /// When it has no such query, or the arguments are not the query's: in
    /// English, naming the argument.
    pub(crate) fn ask(
        &mut self,
        owner: Address,
        id: &str,
        arguments: &Arguments,
    ) -> Result<Answer, String> {
        let missing = || format!("the app has no query `{id}`");
        let found = self.query_of(owner, id).ok_or_else(missing)?;
        let (ask, name) = (found.offered.ask, found.schema.name);
        self.with_owner(owner, |state| ask(state, &name, arguments))
            .flatten()
            .ok_or_else(missing)?
    }

    /// What the card of a client's read of the query `id` of `owner` is to
    /// say: the `.card` of the query's message, its arguments read as names,
    /// and what [`Component::reads`](crate::Component::reads) adds.
    ///
    /// # Errors
    ///
    /// When `owner` has no such query, or no card can say what it is asked.
    pub(crate) fn query_card(
        &mut self,
        owner: Address,
        id: &str,
        arguments: &Arguments,
    ) -> Result<Shown, String> {
        let found =
            self.query_of(owner, id).ok_or_else(|| format!("the app has no query `{id}`"))?;
        let words = Words::current();
        let mut source = found.schema.message;
        let nodes = nodes_of(&found.schema.args, &found.types, arguments);
        let mut acts = ActsOn::new();
        self.reads_of(owner, id, arguments, &mut acts);
        let mut reader = Reader::new(self, owner);
        let read = reader.arguments(&source, &nodes);
        // Without its message a card names the query alone.
        let vars: Vec<Var> = read.iter().flat_map(|argument| argument.vars.clone()).collect();
        if words.pieces(&source.id, source.english, Some("card"), &vars).is_none() {
            source = Entry::of(id);
        }
        reader.card(&source, None, read, Some(acts), false).map_err(|why| why.in_english())
    }

    /// How much stricter than its marks say the person is asked about the
    /// query `id` of `owner` with these arguments.
    pub(crate) fn query_strictness(
        &mut self,
        owner: Address,
        id: &str,
        arguments: &Arguments,
    ) -> Option<Stricter> {
        let mut acts = ActsOn::new();
        self.reads_of(owner, id, arguments, &mut acts);
        acts.how_strict()
    }

    /// What `argument` of the query or the prompt `action` may be for
    /// someone who has typed `typed`: the best matches first, at most
    /// [`NAMES_MOST`], and whether there are more.
    pub(crate) fn complete(
        &mut self,
        action: &str,
        argument: &str,
        typed: &str,
    ) -> (Vec<String>, bool) {
        let Some((owner, args, types)) = self.arguments_of(action) else {
            return Default::default();
        };
        let Some(argument) = args.into_iter().find(|arg| arg.name == argument) else {
            return Default::default();
        };
        let offered = self.values_of(owner, &argument, &types);
        let typed = typed.to_lowercase();
        let words: Vec<&str> = typed.split_whitespace().collect();
        let mut matches = offered.into_iter().filter(|(value, name)| {
            let haystack = format!("{name} {value}").to_lowercase();
            words.iter().all(|word| haystack.contains(word))
        });
        let values = matches.by_ref().take(NAMES_MOST).map(|(value, _)| value).collect();
        (values, matches.next().is_some())
    }

    /// The owner, the arguments and the types of the query or the prompt
    /// `id`.
    fn arguments_of(&mut self, id: &str) -> Option<(Address, Vec<ArgSchema>, Types)> {
        self.owners().into_iter().find_map(|owner| {
            if let Some(found) = self.query_of(owner, id) {
                return Some((owner, found.schema.args, found.types));
            }
            self.prompt_of(owner, id).map(|found| (owner, found.args, found.types))
        })
    }

    /// Each value `argument` may take, with the name a person reads for it.
    fn values_of(
        &mut self,
        owner: Address,
        argument: &ArgSchema,
        types: &Types,
    ) -> Vec<(String, String)> {
        let ty = element(&argument.ty);
        if let Some(choices) = &argument.choices {
            let listed = self.offering_of(owner).and_then(|offering| offering.queries);
            let Some(listed) = listed else { return Vec::new() };
            let id = format!("{}.{choices}", listed.prefix);
            return self.listed(owner, &id, ty);
        }
        let TypeRef::Declared(kind) = ty else {
            return match ty {
                TypeRef::Builtin("bool") => {
                    ["true", "false"].map(|value| (value.to_owned(), value.to_owned())).to_vec()
                }
                _ => Vec::new(),
            };
        };
        match types.iter().find(|(id, _)| id == kind).map(|(_, shape)| shape) {
            Some(Shape::Variants(variants)) => {
                let words = Words::current();
                variants
                    .iter()
                    .map(|variant| {
                        let message = match &variant.label {
                            Some(Entry { id, english: Some(english) }) => {
                                Text::message_in(id.clone(), english)
                            }
                            _ => Text::message(format!("{kind}-{}", variant.name)),
                        };
                        (variant.name.clone(), words.format(&message))
                    })
                    .collect()
            }
            _ => match self.list_query(owner, kind) {
                Some((lister, id)) => self.listed(lister, &id, ty),
                None => Vec::new(),
            },
        }
    }

    /// The query that lists the IDs of the type `kind`: one with no
    /// arguments, of an owner that names them, whose answer is a list of
    /// them or of records that hold one. A sensitive query is read only
    /// after its card, so it completes nothing.
    fn list_query(&mut self, first: Address, kind: &str) -> Option<(Address, String)> {
        let owners = std::iter::once(first).chain(self.owners()).collect::<Vec<_>>();
        owners.into_iter().find_map(|owner| {
            let offering = self.offering_of(owner)?;
            offering.names.iter().find(|names| names.kind == kind)?;
            let offered = offering.queries?;
            let mut types = Types::default();
            let queries = (offered.schemas)(&mut types);
            let query = queries.into_iter().find(|query| {
                query.args.is_empty() && is_read(query) && lists(&query.returns, kind, &types)
            })?;
            Some((owner, format!("{}.{}", offered.prefix, query.name)))
        })
    }

    /// The IDs of the type `kind` that a query of the app's lists, for a
    /// test that makes up the arguments of a client's commands.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn listed_ids(&mut self, kind: &str) -> Vec<u64> {
        let Some(first) = self.owners().first().copied() else { return Vec::new() };
        let Some((lister, id)) = self.list_query(first, kind) else { return Vec::new() };
        // A folder's type is by its name, which a builtin's text reads like.
        let ty = TypeRef::Declared(kind.to_owned());
        let listed = self.listed(lister, &id, &ty);
        listed.into_iter().filter_map(|(value, _)| value.parse().ok()).collect()
    }

    /// The values of the type `ty` that the query `id` of `owner` answers
    /// with, each with its name.
    fn listed(&mut self, owner: Address, id: &str, ty: &TypeRef) -> Vec<(String, String)> {
        let Some(found) = self.query_of(owner, id) else { return Vec::new() };
        if !is_read(&found.schema) {
            return Vec::new();
        }
        // A completion answers at once, so a list that comes later gives none.
        let Ok(Answer::Now(Ok(answer))) = self.ask(owner, id, &Map::new()) else {
            return Vec::new();
        };
        self.named(owner, id, ty, answer)
            .into_iter()
            .filter_map(|(value, name)| {
                let value = match value {
                    Value::String(value) => value,
                    value @ (Value::Number(_) | Value::Bool(_)) => value.to_string(),
                    _ => return None,
                };
                let name = name.unwrap_or_else(|| value.clone());
                Some((value, name))
            })
            .collect()
    }

    /// Whether the query `id` of `owner` may be read for a list of choices:
    /// one the app has, that no card has to allow first.
    pub(crate) fn lists_choices(&mut self, owner: Address, id: &str) -> bool {
        self.query_of(owner, id).is_some_and(|found| is_read(&found.schema))
    }

    /// The values of the type `ty` in `answer`, the answer of the query `id`
    /// of `owner`: each with the name a person reads for it, as a card words
    /// it, or none where no owner names it.
    pub(crate) fn named(
        &mut self,
        owner: Address,
        id: &str,
        ty: &TypeRef,
        answer: Value,
    ) -> Vec<(Value, Option<String>)> {
        let (Some(found), Value::Array(items)) = (self.query_of(owner, id), answer) else {
            return Vec::new();
        };
        let kind = match ty {
            TypeRef::Declared(kind) => kind.as_str(),
            TypeRef::Builtin(kind) => kind,
            _ => "",
        };
        let words = Words::current();
        items
            .into_iter()
            .filter_map(|item| {
                let item = match item {
                    Value::Object(fields) => {
                        let field = field_of(&found.schema.returns, kind, &found.types)?;
                        fields.get(&field)?.clone()
                    }
                    item => item,
                };
                let name = self.name_of_id(owner, kind, &item).map(|name| words.format(&name));
                Some((item, name))
            })
            .collect()
    }

    /// The messages of the prompt `id`.
    ///
    /// # Errors
    ///
    /// Why there are none, in English.
    pub(crate) fn prompt(
        &mut self,
        id: &str,
        arguments: &Arguments,
    ) -> Result<Vec<Message>, String> {
        let (owner, found) = self
            .owners()
            .into_iter()
            .find_map(|owner| self.prompt_of(owner, id).map(|found| (owner, found)))
            .ok_or_else(|| format!("the app has no prompt `{id}`"))?;
        let (build, name) = (found.offered.build, &found.name);
        let prompt = self
            .with_owner(owner, |state| build(state, name, arguments))
            .flatten()
            .ok_or_else(|| format!("the app has no prompt `{id}`"))??;
        let nodes = nodes_of(&found.args, &found.types, arguments);
        let mut messages = self.prompt_text(owner, &found.message, &nodes);
        for part in prompt.parts() {
            messages.push(match part {
                PromptPart::Query { id, arguments, write } => {
                    self.embedded_query(id, write(arguments.as_ref())?)?
                }
                PromptPart::User(text) => text_message(false, Words::current().format(text)),
                PromptPart::Assistant(text) => text_message(true, Words::current().format(text)),
            });
        }
        Ok(messages)
    }

    /// The prompt's own message. A name or a string that it places is data:
    /// it goes in cleaned and quoted, with a message after it that says so,
    /// so that it never reads as the person's instruction (section 9.13).
    fn prompt_text(
        &mut self,
        owner: Address,
        source: &Entry,
        nodes: &[(String, Node)],
    ) -> Vec<Message> {
        let words = Words::current();
        let mut reader = Reader::new(self, owner);
        let mut quoted = Vec::new();
        let mut vars: Vec<Var> = Vec::new();
        for ((name, value), argument) in nodes.iter().zip(reader.arguments(source, nodes)) {
            for mut var in argument.vars {
                if var.name == *name && is_data(value) {
                    let clean = cleaned(&var.shown);
                    let text = Text::message("dukui-card-quoted").arg("name", Text::data(&clean));
                    var.shown = words.format(&text);
                    var.raw = Raw::Text(var.shown.clone());
                    quoted.push(var.name.clone());
                }
                vars.push(var);
            }
        }
        let Some(pieced) = words.pieces(&source.id, source.english, None, &vars) else {
            crate::log::bug(format_args!("the prompt's message {} is missing", source.id));
            return Vec::new();
        };
        let mut messages = vec![text_message(false, pieced.text())];
        if quoted.iter().any(|name| pieced.placed.contains(name)) {
            let note = words.format(&Text::message("dukui-card-quoted-is-data"));
            messages.push(text_message(false, note));
        }
        messages
    }

    /// A query that a prompt attaches, with its arguments by their names.
    fn embedded_query(&mut self, id: &str, given: Value) -> Result<Message, String> {
        let owner = self.query_owner(id);
        let found = owner.and_then(|owner| self.query_of(owner, id));
        let found = found.ok_or_else(|| format!("the app has no query `{id}`"))?;
        let names = found.schema.args.iter().map(|arg| arg.name.clone());
        let values = match (given, found.schema.args.len()) {
            (_, 0) => Vec::new(),
            (value, 1) => vec![value],
            (Value::Array(values), count) if values.len() == count => values,
            _ => return Err(format!("`{id}` is attached with arguments that are not its own")),
        };
        let arguments = names.zip(values).collect();
        Ok(Message::Query { query: id.to_owned(), arguments })
    }
}

fn text_message(assistant: bool, text: String) -> Message {
    Message::Text { assistant, text }
}

/// Whether a client reads the query with no card, and may at all.
fn is_read(query: &QuerySchema) -> bool {
    !query.flags.contains(&"sensitive") && !query.flags.contains(&"private")
}

/// The type of one value of `ty`, through the wrappers around it.
fn element(ty: &TypeRef) -> &TypeRef {
    match ty {
        TypeRef::Of { kind: "option" | "list" | "keys", of: Some(of) } => element(of),
        ty => ty,
    }
}

/// Whether a value of `ty` is a name or words someone chose, which a
/// prompt's text quotes: not a number, a date or a choice the app declares.
fn is_data(value: &Node) -> bool {
    match value {
        Node::Str(_) => true,
        Node::Named(kind, _) => !matches!(kind.as_str(), "date" | "time" | "date-time"),
        Node::List(items) => items.iter().any(is_data),
        Node::Record(fields) => fields.iter().any(|(_, value)| is_data(value)),
        _ => false,
    }
}

/// `text` on one line, without the characters a person does not see, and at
/// most [`QUOTED_MOST`] characters.
fn cleaned(text: &str) -> String {
    let shown = text.chars().filter_map(|c| {
        if c.is_whitespace() { Some(' ') } else { consent::shown_as_is(c).then_some(c) }
    });
    let mut cleaned: String = shown.take(QUOTED_MOST + 1).collect();
    if cleaned.chars().count() > QUOTED_MOST {
        cleaned.pop();
        cleaned.pop();
        cleaned.push('…');
    }
    cleaned
}

/// The field of the records in a list of `ty` that holds a `kind`.
fn field_of(ty: &TypeRef, kind: &str, types: &Types) -> Option<String> {
    let TypeRef::Of { kind: "list", of: Some(item) } = ty else { return None };
    let TypeRef::Declared(record) = &**item else { return None };
    let Some(Shape::Fields(fields)) =
        types.iter().find(|(id, _)| id == record).map(|(_, shape)| shape)
    else {
        return None;
    };
    let holds = |ty: &TypeRef| matches!(ty, TypeRef::Declared(name) if name == kind);
    fields.iter().find(|field| holds(&field.ty)).map(|field| field.name.clone())
}

/// Whether a query that returns `ty` lists IDs of the type `kind`.
fn lists(ty: &TypeRef, kind: &str, types: &Types) -> bool {
    let TypeRef::Of { kind: "list", of: Some(item) } = ty else { return false };
    matches!(&**item, TypeRef::Declared(name) if name == kind)
        || field_of(ty, kind, types).is_some()
}

/// The arguments of a client's call, with what each is by the schema, in
/// the schema's order.
fn nodes_of(args: &[ArgSchema], types: &Types, given: &Arguments) -> Vec<(String, Node)> {
    args.iter()
        .map(|arg| {
            let value = given.get(&arg.name).unwrap_or(&Value::Null);
            (arg.name.clone(), node_of(&arg.ty, types, value, 0))
        })
        .collect()
}

/// `value` as a [`Node`] of the type `ty`. A value that does not match its
/// type, which the query refuses when it is asked, reads as it is written.
fn node_of(ty: &TypeRef, types: &Types, value: &Value, depth: u8) -> Node {
    // A type may refer to itself, so a client's value bounds no depth.
    if value.is_null() || depth > 16 {
        return Node::None;
    }
    let written = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let inner = |ty, value| node_of(ty, types, value, depth + 1);
    match (ty, value) {
        (TypeRef::Of { kind: "option", of: Some(of) }, _) => inner(of, value),
        (TypeRef::Of { of: Some(of), .. }, Value::Array(items)) => {
            Node::List(items.iter().take(NAMES_MOST).map(|item| inner(of, item)).collect())
        }
        (TypeRef::Builtin("bool"), Value::Bool(value)) => Node::Bool(*value),
        (TypeRef::Builtin(name @ ("date" | "time" | "date-time" | "document-id")), _) => {
            Node::Named((*name).to_owned(), Box::new(Node::Str(written(value))))
        }
        (TypeRef::Builtin("string" | "char"), _) => Node::Str(written(value)),
        (TypeRef::Declared(id), _) => {
            match types.iter().find(|(name, _)| name == id).map(|(_, shape)| shape) {
                Some(Shape::Newtype(of)) => Node::Named(id.clone(), Box::new(inner(of, value))),
                Some(Shape::Variants(variants)) => {
                    let variant = written(value);
                    let label = variants.iter().find(|found| found.name == variant);
                    let label = label.and_then(|found| found.label.clone());
                    Node::Choice { of: id.clone(), variant, label }
                }
                Some(Shape::Fields(fields)) => Node::Record(
                    fields
                        .iter()
                        .map(|field| {
                            let value = value.get(&field.name).unwrap_or(&Value::Null);
                            (field.name.clone(), inner(&field.ty, value))
                        })
                        .collect(),
                ),
                None => Node::Str(written(value)),
            }
        }
        (_, Value::String(digits)) => Node::Wide(digits.clone()),
        _ => Node::Int(written(value)),
    }
}
