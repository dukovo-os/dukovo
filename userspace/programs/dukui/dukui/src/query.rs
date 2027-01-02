// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Queries and prompts (sections 9.12, 9.13 and 9.14 of the design): the
//! typed handle `#[queries]` writes for each query, the answer that may
//! come later, the prompt a method builds, and what a model or a
//! component declares besides its commands.
//!
//! `#[queries]` and `#[prompts]` write the impls of [`Queries`],
//! [`Prompts`], [`DocumentQueries`] and [`DocumentPrompts`]; the commands
//! folder's test reads them through [`model_declared`] and
//! [`component_declared`] when it writes a group's file.

use std::any::{Any, TypeId};
use std::fmt;
use std::future::Future;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value as Json};

use crate::actions::Answer as Asked;

use crate::component::{Component, Declare};
use crate::encoding::{Out, Value, read_newtype};
use crate::folder::{FolderType, PromptSchema, QuerySchema, TypeRef, Types};
use crate::ids::ModelId;
use crate::task::Making;
use crate::{CommandArg, Model, Text};

/// A model or a component that gives names to the IDs of type `K`, which
/// cards, undo names and the actions log show in place of the ID
/// (section 9.2). It lists the type in its `declare` with
/// `d.names::<K>()`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` declares names for `{K}`, but has no `impl Names<{K}> for {Self}`",
    label = "`{Self}` does not name `{K}`",
    note = "Add one with `fn name(&self, id: &{K}) -> Option<Text>`."
)]
pub trait Names<K> {
    /// What a person reads for `id`, or `None` when this owner does not
    /// know it.
    fn name(&self, id: &K) -> Option<Text>;
}

/// The queries of a model or a component: what its `#[queries]` block
/// writes.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` declares queries, but has no `#[queries]` block",
    note = "Add one with `#[queries] impl {Self} {{ .. }}`. A document type's block is \
            `#[queries(document)]`, and is declared in the document's `declare`."
)]
pub trait Queries {
    /// Each query's schema, after declaring in `types` the app's types
    /// they use.
    fn query_schemas(types: &mut Types) -> Vec<QuerySchema>;

    /// The prefix of the queries' IDs.
    fn query_prefix() -> &'static str {
        ""
    }

    /// Asks `owner` the query `name` with `arguments`, or none when it has
    /// no such query.
    fn query_ask(
        owner: &Self,
        name: &str,
        arguments: &Map<String, Json>,
    ) -> Option<Result<Asked, String>> {
        let _ = (owner, name, arguments);
        None
    }
}

/// The prompts of a model or a component: what its `#[prompts]` block
/// writes.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` declares prompts, but has no `#[prompts]` block",
    note = "Add one with `#[prompts] impl {Self} {{ .. }}`. A document type's block is \
            `#[prompts(document)]`, and is declared in the document's `declare`."
)]
pub trait Prompts {
    /// Each prompt's schema, after declaring in `types` the app's types
    /// they use.
    fn prompt_schemas(types: &mut Types) -> Vec<PromptSchema>;

    /// The prefix of the prompts' IDs.
    fn prompt_prefix() -> &'static str {
        ""
    }

    /// Builds the prompt `name` of `owner` with `arguments`, or none when
    /// it has no such prompt.
    fn prompt_build(
        owner: &Self,
        name: &str,
        arguments: &Map<String, Json>,
    ) -> Option<Result<Prompt, String>> {
        let _ = (owner, name, arguments);
        None
    }
}

/// The queries of a document type: what `#[queries(document)]` writes. A
/// model's or a component's `d.queries()` needs [`Queries`] and does not
/// compile against these.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}`'s queries are not a document's",
    note = "write `#[queries(document)]` on the block of a document type's queries"
)]
pub trait DocumentQueries {
    /// Each query's schema, with the `document` argument DukUI adds.
    fn query_schemas(types: &mut Types) -> Vec<QuerySchema>;
}

/// The prompts of a document type: what `#[prompts(document)]` writes.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}`'s prompts are not a document's",
    note = "write `#[prompts(document)]` on the block of a document type's prompts"
)]
pub trait DocumentPrompts {
    /// Each prompt's schema, with the `document` argument DukUI adds.
    fn prompt_schemas(types: &mut Types) -> Vec<PromptSchema>;
}

/// What `declare` listed for a type, read after running it.
#[doc(hidden)]
#[derive(Debug, PartialEq)]
pub struct Declared {
    /// The ID types it gives names for.
    pub names: Vec<TypeId>,
    /// Its queries, when `declare` called `queries()`.
    pub queries: Option<Vec<QuerySchema>>,
    /// Its prompts, when `declare` called `prompts()`.
    pub prompts: Option<Vec<PromptSchema>>,
}

/// What the model `T` declares, with the types its queries and prompts
/// use declared in `types`.
#[doc(hidden)]
pub fn model_declared<T: Model>(types: &mut Types) -> Declared {
    let mut declare = Declare::of_type();
    T::declare(&mut declare);
    declare.read(types)
}

/// What the component `T` declares, with the types its queries and
/// prompts use declared in `types`.
#[doc(hidden)]
pub fn component_declared<T: Component>(types: &mut Types) -> Declared {
    let mut declare = Declare::of_type();
    T::declare(&mut declare);
    declare.read(types)
}

impl<T> Declare<T> {
    fn read(self, types: &mut Types) -> Declared {
        Declared {
            names: self.names,
            queries: self.queries.map(|schemas| schemas(types)),
            prompts: self.prompts.map(|schemas| schemas(types)),
        }
    }
}

/// What a type offers at run time, with the type itself hidden: the
/// runtime holds its owners without their types.
pub(crate) struct Offering {
    pub(crate) names: Vec<NameOf>,
    pub(crate) queries: Option<OfferedQueries>,
    pub(crate) prompts: Option<OfferedPrompts>,
}

/// The names an owner gives the IDs of one type.
#[derive(Clone)]
pub(crate) struct NameOf {
    /// The ID type's name in the commands folder.
    pub(crate) kind: String,
    /// The name of the ID that `id` writes, as `owner` knows it.
    pub(crate) name: fn(&dyn Any, &Json) -> Option<Text>,
}

/// A `#[queries]` block of an owner.
#[derive(Clone, Copy)]
pub(crate) struct OfferedQueries {
    pub(crate) prefix: &'static str,
    pub(crate) schemas: fn(&mut Types) -> Vec<QuerySchema>,
    pub(crate) ask: Ask,
}

/// A `#[prompts]` block of an owner.
#[derive(Clone, Copy)]
pub(crate) struct OfferedPrompts {
    pub(crate) prefix: &'static str,
    pub(crate) schemas: fn(&mut Types) -> Vec<PromptSchema>,
    pub(crate) build: Build,
}

/// [`Queries::query_ask`] of a type that is not named.
pub(crate) type Ask = fn(&dyn Any, &str, &Map<String, Json>) -> Option<Result<Asked, String>>;

/// [`Prompts::prompt_build`] of a type that is not named.
pub(crate) type Build = fn(&dyn Any, &str, &Map<String, Json>) -> Option<Result<Prompt, String>>;

/// Refuses an argument that is none of `names`, so that a client that
/// misspells one hears of it.
///
/// # Errors
///
/// Naming the argument.
#[doc(hidden)]
pub fn only_arguments(arguments: &Map<String, Json>, names: &[&str]) -> Result<(), String> {
    match arguments.keys().find(|given| !names.contains(&given.as_str())) {
        Some(unknown) => Err(format!("`{unknown}` is not an argument of this query or prompt")),
        None => Ok(()),
    }
}

/// The argument `name` as its type reads it; a missing one is null, which
/// only an `Option` takes.
///
/// # Errors
///
/// Naming the argument.
#[doc(hidden)]
pub fn read_argument<T: Value>(arguments: &Map<String, Json>, name: &str) -> Result<T, String> {
    let given = arguments.get(name);
    T::read(given.cloned().unwrap_or(Json::Null)).map_err(|why| match given {
        Some(_) => format!("`{name}` is not right: {why}"),
        None => format!("the argument `{name}` is missing"),
    })
}

fn to_json<T: Value>(value: &T) -> Result<Json, String> {
    serde_json::to_value(Out(value)).map_err(|why| format!("the answer cannot be written: {why}"))
}

/// The answer of a query as JSON.
#[doc(hidden)]
pub fn answer<T: Value + Send + 'static>(later: Later<T>) -> Asked {
    later.into_asked(|value| to_json(&value))
}

/// The answer of a query that may fail, whose error a client reads in
/// English.
#[doc(hidden)]
pub fn answer_result<T: Value + Send + 'static>(later: Later<Result<T, Text>>) -> Asked {
    later.into_asked(|value| match value {
        Ok(value) => to_json(&value),
        Err(why) => Err(why.in_english()),
    })
}

/// What a prompt's `.query(..)` takes as arguments: one value, a tuple for
/// several, `()` for none.
#[doc(hidden)]
pub trait PromptArgs: Send + 'static {
    /// The arguments as JSON: null for none, an array for a tuple.
    fn to_arguments(&self) -> Result<Json, String>;
}

impl PromptArgs for () {
    fn to_arguments(&self) -> Result<Json, String> {
        Ok(Json::Null)
    }
}

impl<T: Value + Send + 'static> PromptArgs for T {
    fn to_arguments(&self) -> Result<Json, String> {
        to_json(self)
    }
}

/// The typed handle of one query: its name, its owner's prefix and type,
/// and how to ask an owner. `#[queries]` writes one as a constant of the
/// owner for each query, so the compiler checks the arguments `A` and the
/// answer `R` of a test's `app.query(Library::TEXT, note)` and of a
/// prompt's `.query(Library::TEXT, note)`.
pub struct Query<A, R> {
    name: &'static str,
    prefix: &'static str,
    owner: fn() -> TypeId,
    ask: fn(&dyn Any, A) -> Option<Later<R>>,
}

impl<A, R> Query<A, R> {
    /// The handle of the query `name` of the group `prefix`, owned by the
    /// type `owner` gives, which `ask` asks. Only `#[queries]` calls it.
    #[doc(hidden)]
    #[must_use]
    pub const fn new(
        name: &'static str,
        prefix: &'static str,
        owner: fn() -> TypeId,
        ask: fn(&dyn Any, A) -> Option<Later<R>>,
    ) -> Query<A, R> {
        Query { name, prefix, owner, ask }
    }

    /// The query's ID: its owner's command prefix and its name
    /// (`note.text`).
    #[must_use]
    pub fn id(&self) -> String {
        format!("{}.{}", self.prefix, self.name)
    }

    /// The query's name, the part of its ID after the prefix.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The prefix of the group its owner runs.
    #[must_use]
    pub fn prefix(&self) -> &'static str {
        self.prefix
    }

    /// The type of the model, component or document that answers it.
    #[must_use]
    pub fn owner(&self) -> TypeId {
        (self.owner)()
    }

    /// Asks `owner` the query, or `None` when `owner` is not of the
    /// handle's owner type.
    pub(crate) fn ask(&self, owner: &dyn Any, arguments: A) -> Option<Later<R>> {
        (self.ask)(owner, arguments)
    }
}

impl<A, R> Clone for Query<A, R> {
    fn clone(&self) -> Query<A, R> {
        *self
    }
}

impl<A, R> Copy for Query<A, R> {}

impl<A, R> fmt::Debug for Query<A, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Query").field(&self.id()).finish()
    }
}

/// A query's answer that is not in hand yet (section 9.12): a value
/// already known, or a task that makes it. A query whose answer is kept
/// in a file or comes from a server returns `Later<T>` in place of `T`.
pub struct Later<T>(Answer<T>);

enum Answer<T> {
    Ready(T),
    Made(Making<T>),
}

impl<T> Later<T> {
    /// An answer already in hand, for a query that answers some calls
    /// from memory and others from a task.
    #[must_use]
    pub fn ready(value: T) -> Later<T> {
        Later(Answer::Ready(value))
    }

    /// An answer a task makes. The task holds only what the method copied
    /// from `&self`, so it cannot change the model.
    #[must_use]
    pub fn spawn(task: impl Future<Output = T> + Send + 'static) -> Later<T> {
        Later(Answer::Made(Making::Awaits(Box::pin(task))))
    }

    /// An answer that `work` makes, which waits in the kernel (a file, a
    /// service call that blocks), on the app's blocking pool. It holds
    /// only what the method copied from `&self`, as [`Later::spawn`] does.
    #[must_use]
    pub fn spawn_blocking(work: impl FnOnce() -> T + Send + 'static) -> Later<T> {
        Later(Answer::Made(Making::Blocks(Box::new(work))))
    }

    /// The answer as JSON, which `write` makes of the value.
    fn into_asked(self, write: impl FnOnce(T) -> Result<Json, String> + Send + 'static) -> Asked
    where
        T: 'static,
    {
        match self.0 {
            Answer::Ready(value) => Asked::Now(write(value)),
            Answer::Made(making) => Asked::Later(making.then(write)),
        }
    }

    /// The value, when it was given with [`Later::ready`].
    pub(crate) fn into_ready(self) -> Result<T, Later<T>> {
        match self.0 {
            Answer::Ready(value) => Ok(value),
            made @ Answer::Made(_) => Err(Later(made)),
        }
    }
}

impl<T> fmt::Debug for Later<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Answer::Ready(_) => f.write_str("Later::ready(..)"),
            Answer::Made(Making::Awaits(_)) => f.write_str("Later::spawn(..)"),
            Answer::Made(Making::Blocks(_)) => f.write_str("Later::spawn_blocking(..)"),
        }
    }
}

/// What a prompt method returns (section 9.13): the parts of the
/// message a client gets, in order. The prompt's own text, from the
/// app's Fluent message, comes first; the part of DukUI that serves
/// `prompts/get` adds it and turns each part into an MCP message.
#[derive(Debug, Default)]
pub struct Prompt {
    parts: Vec<PromptPart>,
}

/// One part of a [`Prompt`].
#[derive(Debug)]
pub(crate) enum PromptPart {
    /// The answer of a query, embedded as a resource.
    Query {
        /// The query's ID.
        id: String,
        /// The arguments it is asked with, of the handle's type `A`.
        arguments: Box<dyn Any + Send>,
        /// Writes `arguments` as JSON.
        write: fn(&dyn Any) -> Result<Json, String>,
    },
    /// A message of the app's own, from the person.
    User(Text),
    /// A message of the app's own, from the assistant's side.
    Assistant(Text),
}

impl Prompt {
    /// A prompt with nothing added to its text.
    #[must_use]
    pub fn new() -> Prompt {
        Prompt::default()
    }

    /// Embeds the answer of `query` asked with `arguments`: one value, a
    /// tuple for several, `()` for none.
    #[must_use]
    pub fn query<A: PromptArgs, R>(mut self, query: Query<A, R>, arguments: A) -> Prompt {
        let write: fn(&dyn Any) -> Result<Json, String> = |arguments| {
            arguments
                .downcast_ref::<A>()
                .ok_or_else(|| "the arguments are of another type".to_owned())?
                .to_arguments()
        };
        let part = PromptPart::Query { id: query.id(), arguments: Box::new(arguments), write };
        self.parts.push(part);
        self
    }

    /// Adds a message of the app's own from the person: translated text,
    /// never the app's data.
    #[must_use]
    pub fn user(mut self, text: Text) -> Prompt {
        self.parts.push(PromptPart::User(text));
        self
    }

    /// Adds a message of the app's own from the assistant's side:
    /// translated text, never the app's data.
    #[must_use]
    pub fn assistant(mut self, text: Text) -> Prompt {
        self.parts.push(PromptPart::Assistant(text));
        self
    }

    /// The parts, in order.
    pub(crate) fn parts(&self) -> &[PromptPart] {
        &self.parts
    }
}

/// The ID DukUI gives a document when it opens, which is the first
/// argument of each query of a document type (section 9.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(u64);

impl DocumentId {
    /// The ID of the document whose model is `model`.
    pub(crate) fn of_model(model: ModelId) -> DocumentId {
        DocumentId(model.number())
    }

    /// The ID with this number.
    #[cfg(test)]
    pub(crate) fn from_number(number: u64) -> DocumentId {
        DocumentId(number)
    }
}

impl FolderType for DocumentId {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Builtin("document-id")
    }
}

impl CommandArg for DocumentId {}

impl Value for DocumentId {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_newtype_struct("document-id", &Out(&self.0))
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<DocumentId, D::Error> {
        read_newtype("document-id", from).map(DocumentId)
    }
}

impl Serialize for DocumentId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.write(serializer)
    }
}

impl<'de> Deserialize<'de> for DocumentId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<DocumentId, D::Error> {
        DocumentId::read(deserializer)
    }
}

#[cfg(test)]
mod tests {
    use std::any::TypeId;
    use std::collections::BTreeMap;

    use super::{
        Declared, DocumentId, DocumentQueries, Later, Names, Prompt, PromptPart, Prompts, Queries,
        Query, component_declared, model_declared,
    };
    use crate::folder::{ArgSchema, Entry, OwnerPrefix, PromptSchema, QuerySchema, TypeRef, Types};
    use crate::{
        Attributes, CommandState, Commands, Component, Cx, Declare, Element, Model, ModelCommands,
        ModelCx, Text,
    };

    #[derive(Default)]
    struct Library {
        notes: BTreeMap<u64, String>,
    }

    #[derive(Clone, Debug, PartialEq)]
    enum NoteCommand {
        #[expect(dead_code, reason = "the tests name the group, never run it")]
        Clear,
    }

    impl Commands for NoteCommand {
        fn id(&self) -> &'static str {
            "note.clear"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    impl ModelCommands for NoteCommand {
        type Model = Library;
    }

    impl OwnerPrefix for Library {
        const PREFIX: &'static str = "note";
    }

    impl Names<u64> for Library {
        fn name(&self, id: &u64) -> Option<Text> {
            self.notes.get(id).map(|title| Text::data(title))
        }
    }

    // The block `#[queries]` writes for `Library`, and `#[prompts]` for
    // its prompts.
    impl Library {
        fn titles(&self) -> Vec<String> {
            self.notes.values().cloned().collect()
        }

        fn text(&self, note: u64) -> Result<String, Text> {
            self.notes.get(&note).cloned().ok_or_else(|| Text::message("note-missing"))
        }

        const TITLES: Query<(), Vec<String>> = Query::new(
            "titles",
            <Library as OwnerPrefix>::PREFIX,
            TypeId::of::<Library>,
            |owner: &dyn std::any::Any, (): ()| {
                owner.downcast_ref::<Library>().map(|owner| Later::ready(owner.titles()))
            },
        );

        const TEXT: Query<u64, Result<String, Text>> = Query::new(
            "text",
            <Library as OwnerPrefix>::PREFIX,
            TypeId::of::<Library>,
            |owner: &dyn std::any::Any, argument_0: u64| {
                owner.downcast_ref::<Library>().map(|owner| Later::ready(owner.text(argument_0)))
            },
        );
    }

    impl Queries for Library {
        fn query_schemas(types: &mut Types) -> Vec<QuerySchema> {
            vec![QuerySchema {
                name: "text".to_owned(),
                description: "The text of one note.".to_owned(),
                args: vec![ArgSchema {
                    name: "note".to_owned(),
                    ty: <u64 as crate::folder::FolderType>::folder_type(types),
                    choices: None,
                    description: None,
                }],
                returns: <String as crate::folder::FolderType>::folder_type(types),
                uses: Vec::new(),
                flags: vec!["sensitive"],
                message: Entry::of("note-query-text"),
            }]
        }
    }

    impl Prompts for Library {
        fn prompt_schemas(_types: &mut Types) -> Vec<PromptSchema> {
            vec![PromptSchema {
                name: "summarize-note".to_owned(),
                description: "Asks for a summary.".to_owned(),
                args: Vec::new(),
                message: Entry::of("note-prompt-summarize-note"),
            }]
        }
    }

    impl Model for Library {
        type Command = NoteCommand;

        fn declare(d: &mut Declare<Library>) {
            d.names::<u64>().queries().prompts().reports_touched();
        }

        fn run(&mut self, _command: NoteCommand, _cx: &mut ModelCx<Library>) {
            self.notes.clear();
        }
    }

    struct Window;

    #[derive(Clone, Debug, PartialEq)]
    enum WindowCommand {
        #[expect(dead_code, reason = "the tests name the group, never run it")]
        Close,
    }

    impl Commands for WindowCommand {
        fn id(&self) -> &'static str {
            "window.close"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    impl Component for Window {
        type Command = WindowCommand;

        fn view(&self) -> Element<WindowCommand> {
            unreachable!("the declaration is read without a view")
        }

        fn run(&mut self, _command: WindowCommand, _cx: &mut Cx<Window>) {}

        fn command_state(&self, _command: &WindowCommand) -> CommandState {
            CommandState::available()
        }
    }

    #[test]
    fn a_handle_names_its_query_its_prefix_and_its_owner() {
        assert_eq!(Library::TEXT.id(), "note.text");
        assert_eq!(Library::TEXT.name(), "text");
        assert_eq!(Library::TEXT.prefix(), "note");
        assert_eq!(Library::TEXT.owner(), TypeId::of::<Library>());
        assert_eq!(format!("{:?}", Library::TITLES), "Query(\"note.titles\")");
    }

    #[test]
    fn a_handle_asks_its_owner_and_refuses_another_type() {
        let mut library = Library::default();
        library.notes.insert(7, "Groceries".to_owned());
        let answer = Library::TEXT.ask(&library, 7).and_then(|later| later.into_ready().ok());
        assert_eq!(answer, Some(Ok("Groceries".to_owned())));
        let missing = Library::TEXT.ask(&library, 8).and_then(|later| later.into_ready().ok());
        assert_eq!(missing, Some(Err(Text::message("note-missing"))));
        let titles = Library::TITLES.ask(&library, ()).and_then(|later| later.into_ready().ok());
        assert_eq!(titles, Some(vec!["Groceries".to_owned()]));
        assert!(Library::TEXT.ask(&Window, 7).is_none());
    }

    #[test]
    fn a_later_answer_is_ready_or_spawned() {
        assert_eq!(Later::ready(3).into_ready().ok(), Some(3));
        let spawned = Later::spawn(async { 3 });
        assert_eq!(format!("{spawned:?}"), "Later::spawn(..)");
        assert!(spawned.into_ready().is_err());
        let blocking = Later::spawn_blocking(|| 3);
        assert_eq!(format!("{blocking:?}"), "Later::spawn_blocking(..)");
    }

    #[test]
    fn a_model_declares_names_queries_and_prompts() {
        let mut types = Types::default();
        let declared = model_declared::<Library>(&mut types);
        assert_eq!(declared.names, vec![TypeId::of::<u64>()]);
        assert_eq!(declared.queries.as_ref().map(Vec::len), Some(1));
        assert_eq!(declared.prompts.as_ref().map(Vec::len), Some(1));
        let query = &declared.queries.unwrap_or_default()[0];
        assert_eq!(query.args[0].ty, TypeRef::Builtin("u64"));
        assert_eq!(query.returns, TypeRef::Builtin("string"));
    }

    #[test]
    fn a_component_that_declares_nothing_has_nothing() {
        let mut types = Types::default();
        assert_eq!(
            component_declared::<Window>(&mut types),
            Declared { names: Vec::new(), queries: None, prompts: None }
        );
    }

    #[test]
    fn the_name_of_an_id_comes_from_the_owner() {
        let mut library = Library::default();
        library.notes.insert(1, "Plans".to_owned());
        assert_eq!(Names::<u64>::name(&library, &1), Some(Text::data("Plans")));
        assert_eq!(Names::<u64>::name(&library, &2), None);
    }

    #[test]
    fn a_prompt_keeps_its_parts_in_order() {
        let prompt = Prompt::new()
            .query(Library::TEXT, 7)
            .user(Text::message("ask"))
            .assistant(Text::message("answer"));
        let parts = prompt.parts();
        assert_eq!(parts.len(), 3);
        match &parts[0] {
            PromptPart::Query { id, arguments, .. } => {
                assert_eq!(id, "note.text");
                assert_eq!(arguments.downcast_ref::<u64>(), Some(&7));
            }
            other => panic!("the first part is {other:?}"),
        }
        assert!(matches!(&parts[1], PromptPart::User(text) if *text == Text::message("ask")));
        assert!(
            matches!(&parts[2], PromptPart::Assistant(text) if *text == Text::message("answer"))
        );
    }

    #[test]
    fn a_document_id_is_a_built_in_type() {
        let mut types = Types::default();
        assert_eq!(
            <DocumentId as crate::folder::FolderType>::folder_type(&mut types),
            TypeRef::Builtin("document-id")
        );
        assert_eq!(DocumentId::from_number(4), DocumentId::from_number(4));
        // Documents are declared with their own trait, which a model's `queries()` cannot take.
        fn _document_queries<T: DocumentQueries>() {}
    }
}
