// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands folder (sections 9.11 and 27.3 of the design, and
//! dukui-commands(5)): the language-neutral record of an app's commands,
//! queries and prompts, one TOML file per group, kept in the source tree
//! beside `Cargo.toml` so that a change to the app's interface shows up
//! in review.
//!
//! `#[derive(Commands)]` gives each group a [`GroupSchema`], built when
//! its generated test runs: the group's commands, and what its owner
//! declares (its queries, prompts and names). The test compares the
//! group's file with it, writes the file the first time, and writes it
//! again with `DUKUI_BLESS=1`; with `CI` set, a missing file fails as a
//! difference does. A failure prints the difference and the command
//! that writes the new file.

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};

mod check;
mod keys;
mod write;

// The shortcut reader `keys` applies, as the derive's crate has it.
use crate::keymap::written as shortcut;

use crate::encoding::{Out, Value};
use crate::stored::Fields;
use crate::stored::encode::Tree;

pub use check::{Environment, check_group, is_of_a_test};
pub use write::{OtherFile, render};

/// The version of the folder's format, written as `format` at the top
/// of each file. A file without it is format 1.
pub const FORMAT: u32 = 1;

/// A type as the folder names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeRef {
    /// A built-in type, by its folder name: `bool`, `u64`, `string`,
    /// `date-time`, `decimal`, `url`.
    Builtin(&'static str),
    /// A type of the app's, declared under `[types.<id>]`, by its ID.
    Declared(String),
    /// A wrapper and what it holds: `keys`, `list` and `option` of a type,
    /// `changed` of a key, and `result` of a reply's type, or of nothing
    /// for a command that does not return.
    Of {
        /// `keys`, `list`, `option`, `changed` or `result`.
        kind: &'static str,
        /// What it holds.
        of: Option<Box<TypeRef>>,
    },
    /// A tuple of the types, in order.
    Tuple(Vec<TypeRef>),
    /// A value of the app's own that never leaves the app: an internal
    /// command's argument whose type is not wholly built in or declared.
    Native,
}

impl TypeRef {
    /// `kind` of `of`.
    #[must_use]
    pub fn of(kind: &'static str, of: TypeRef) -> TypeRef {
        TypeRef::Of { kind, of: Some(Box::new(of)) }
    }
}

/// A declared type's shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A newtype of a built-in: `type = "u64"`.
    Newtype(TypeRef),
    /// An enum: `variants`, each a name or a name with fields.
    Variants(Vec<Variant>),
    /// A record: `fields`.
    Fields(Vec<Field>),
}

/// One variant of a declared enum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    /// Its name in kebab case.
    pub name: String,
    /// The fields it carries, none for a plain variant.
    pub fields: Vec<Field>,
    /// What a person reads for it, with its English entry, where a person
    /// picks it: none in a type that only a query answers with.
    pub label: Option<Entry>,
}

/// One field of a record or of a variant, or one argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Its name in kebab case.
    pub name: String,
    /// Its type.
    pub ty: TypeRef,
}

/// The types a group's file declares, by ID, gathered as its commands',
/// queries' and prompts' types are named.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Types {
    declared: BTreeMap<String, Declared>,
    /// Two Rust types that have the same ID, which the folder cannot tell
    /// apart: the check reports them.
    clashes: BTreeSet<String>,
}

/// One declared type: the Rust type that declared it, and its shape, which
/// is `None` while it is being made.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Declared {
    rust: TypeId,
    rust_name: &'static str,
    shape: Option<Shape>,
}

impl Types {
    /// Declares the type `id`, the Rust type `T`, whose shape `shape`
    /// gives, and names it. A type is declared once: a type that refers to
    /// itself, such as a tree's row, finds itself already named while its
    /// shape is made. Another Rust type with the same ID, such as a second
    /// `Pair` in another module, is a clash the check reports.
    pub fn declare<T: ?Sized + 'static>(
        &mut self,
        id: &str,
        shape: impl FnOnce(&mut Types) -> Shape,
    ) -> TypeRef {
        match self.declared.get(id) {
            None => {
                let rust = TypeId::of::<T>();
                let rust_name = std::any::type_name::<T>();
                self.declared.insert(id.to_owned(), Declared { rust, rust_name, shape: None });
                let made = shape(self);
                if let Some(declared) = self.declared.get_mut(id) {
                    declared.shape = Some(made);
                }
            }
            Some(found) if found.rust != TypeId::of::<T>() => {
                self.clashes.insert(format!(
                    "`{}` and `{}` are both the type `{id}` in the commands folder, which names a \
                     type by its name alone. Rename one of them.",
                    found.rust_name,
                    std::any::type_name::<T>()
                ));
            }
            Some(_) => {}
        }
        TypeRef::Declared(id.to_owned())
    }

    /// Each declared type with its shape, in the order of their IDs.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Shape)> {
        self.declared
            .iter()
            .filter_map(|(id, declared)| Some((id.as_str(), declared.shape.as_ref()?)))
    }

    /// Each clash of two Rust types with one ID, as a sentence.
    pub fn clashes(&self) -> impl Iterator<Item = &str> {
        self.clashes.iter().map(String::as_str)
    }
}

/// Who runs a group's commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A model: `owner = "model"`.
    Model,
    /// A component: `owner = "component"`.
    Component,
}

/// A group's file: everything `#[derive(Commands)]` and its owner's
/// `declare` say of it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupSchema {
    /// The group's prefix, which names the file.
    pub prefix: String,
    /// Who runs it, when the group names its owner.
    pub owner: Option<Owner>,
    /// The prefixes of the groups whose commands its views may show.
    pub uses: Vec<String>,
    /// Its commands, internal ones included, in the enum's order.
    pub commands: Vec<CommandSchema>,
    /// Its owner's queries.
    pub queries: Vec<QuerySchema>,
    /// Its owner's prompts.
    pub prompts: Vec<PromptSchema>,
    /// The file its owner is kept in, when that is a model of settings.
    pub stored: Option<StoredSchema>,
    /// The types its commands, queries and prompts use.
    pub types: Types,
    /// What its owner offers but does not declare, each as the call to
    /// add to `declare` (section 9.14): the test fails on any.
    pub undeclared: Vec<String>,
}

/// A model of settings and the file it is kept in, which an app's own pages
/// in Settings are made from (ADR 1273).
#[derive(Clone, Debug, PartialEq)]
pub struct StoredSchema {
    /// The file's name, without `.toml`.
    pub name: &'static str,
    /// The version of the file's form.
    pub version: u32,
    /// Whether the app holds its values to `#[stored(check = ..)]`.
    pub checked: bool,
    /// What each setting is until the person changes it, by its key, as the
    /// file has it.
    pub defaults: Vec<(String, String)>,
}

/// A stored model whose fields are settings, which `#[derive(Settings)]`
/// says of one that names its file.
#[doc(hidden)]
pub trait SettingsFile: crate::StoredFile + crate::Model {
    /// Whether it has a `check` of its own.
    const CHECKED: bool;
}

/// One command of a group's file.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandSchema {
    /// Its name in the file, the part of its ID after the prefix.
    pub name: String,
    /// Whether it is internal, written under `[internal.<name>]`.
    pub internal: bool,
    /// Its doc comment; an internal command has none in the folder.
    pub description: Option<String>,
    /// Its arguments, in order.
    pub args: Vec<ArgSchema>,
    /// The argument it sets.
    pub value: Option<String>,
    /// The type of its answer, for a command marked `returns`.
    pub returns: Option<TypeRef>,
    /// The app permissions its work relies on.
    pub uses: Vec<&'static str>,
    /// Its flags, by their folder names: `destructive`, `confirm`,
    /// `always-ask`, `view`, `local`, `long`, `not-scriptable`,
    /// `no-merge`, `bridge`, `while-locked`.
    pub flags: Vec<&'static str>,
    /// The standard command it handles, by name (`Delete`).
    pub standard: Option<String>,
    /// Its icon.
    pub icon: Option<String>,
    /// Its default shortcuts.
    pub shortcuts: Vec<String>,
    /// The shortcut it proposes for working from anywhere.
    pub global_shortcut: Option<String>,
    /// Its game controller bindings.
    pub gamepad: Vec<String>,
    /// Its `bind`s, each a shortcut that sends it with its value fixed.
    pub binds: Vec<Bind>,
    /// Its range, as the attribute writes it (`0.0..=1.0`).
    pub range: Option<String>,
    /// The name `#[command(id = ..)]` fixes, when it differs from the
    /// variant's.
    pub id: Option<String>,
    /// The Fluent ID of its message, which follows the variant's name,
    /// when `id` fixes another: nothing else in the folder has it.
    pub message: Option<String>,
    /// What the `.card` of its English message uses, when it has one.
    pub card: Option<Card>,
}

/// The arguments a `.card` uses, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    /// Those its text places, whatever a select around them chooses on.
    pub placed: Vec<&'static str>,
    /// Those a select chooses on.
    pub chosen_on: Vec<&'static str>,
}

/// One `bind` of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bind {
    /// The shortcut, as the attribute writes it.
    pub keys: String,
    /// The value it sets, in the TOML a stored model's file has for it: a
    /// 64-bit integer is a string, and no value is `{ none = true }`.
    pub value: String,
}

impl Bind {
    /// The `bind` of `keys` to `value`.
    ///
    /// # Panics
    ///
    /// When TOML has no form for the value: a duration past what ISO 8601
    /// writes.
    #[doc(hidden)]
    #[must_use]
    pub fn of<T: Value>(keys: &str, value: &T) -> Bind {
        match Tree::of(&Out(value)) {
            Ok(tree) => Bind { keys: keys.to_owned(), value: tree.into_value().to_string() },
            Err(why) => panic!("the `bind` of {keys} has no form in the commands folder: {why}"),
        }
    }
}

/// One argument of a command, a query or a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgSchema {
    /// Its name in kebab case.
    pub name: String,
    /// Its type.
    pub ty: TypeRef,
    /// The query that lists the values it may take now.
    pub choices: Option<String>,
    /// Its doc comment, which a client reads beside it.
    pub description: Option<String>,
}

/// One query of a group's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuerySchema {
    /// Its name in the file, the part of its ID after the prefix.
    pub name: String,
    /// Its doc comment.
    pub description: String,
    /// Its arguments, in order.
    pub args: Vec<ArgSchema>,
    /// The type of its answer.
    pub returns: TypeRef,
    /// The app permissions its work relies on.
    pub uses: Vec<&'static str>,
    /// `sensitive`, `private` or `local`.
    pub flags: Vec<&'static str>,
    /// What its card is worded with, `<prefix>-query-<name>`.
    pub message: Entry,
}

/// One prompt of a group's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptSchema {
    /// Its name in the file, the part of its ID after the prefix.
    pub name: String,
    /// Its doc comment.
    pub description: String,
    /// Its arguments, in order.
    pub args: Vec<ArgSchema>,
    /// What it says, `<prefix>-prompt-<name>`.
    pub message: Entry,
}

/// A message by its ID, with the English entry that a macro wrote beside
/// it. A program of the system has no folder of messages, so that entry is
/// all it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The message's ID.
    pub id: String,
    /// Its lines in the English file, and those it refers to.
    pub english: Option<&'static str>,
}

impl Entry {
    /// The message `id` alone, for the app's folder of messages to have.
    pub(crate) fn of(id: impl Into<String>) -> Entry {
        Entry { id: id.into(), english: None }
    }

    /// The message `<prefix>-<kind>-<name>` of a query or a prompt, whose
    /// English is in `written`: the macro does not know a model's prefix, so
    /// it writes each message whose ID ends so.
    #[must_use]
    pub fn among(
        written: &[(&'static str, &'static str)],
        prefix: &str,
        kind: &str,
        name: &str,
    ) -> Entry {
        let id = format!("{prefix}-{kind}-{name}");
        let english = written.iter().find(|(of, _)| *of == id).map(|(_, english)| *english);
        Entry { id, english }
    }
}

/// A type the folder can name: every [`CommandArg`](crate::CommandArg),
/// every type that derives `QueryValue`, and what DukUI hands a command
/// (`Result<R, Text>`, `Changed<K>`). An internal command's argument of
/// any other type is `native`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a type a command, a query or a prompt can name",
    note = "derive `CommandArg` on a value a command takes, or `QueryValue` on what a query \
            answers with"
)]
pub trait FolderType {
    /// Its type in the folder, after declaring in `types` the app's types
    /// it is made of.
    fn folder_type(types: &mut Types) -> TypeRef;
}

/// The prefix of the command group a model or a component runs, which
/// its queries and prompts take (`note.notes`): `#[derive(Commands)]`
/// writes it for the type its `model = ..` or `component = ..` names.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` declares queries or prompts, but no command group names it",
    note = "add `model = {Self}` or `component = {Self}` to its group's `#[commands(..)]`"
)]
pub trait OwnerPrefix {
    /// The group's prefix.
    const PREFIX: &'static str;
}

/// The prefix of a command group, which names its file: `#[derive(Commands)]`
/// writes it, so a group's file can name the groups its views use.
#[doc(hidden)]
pub trait GroupPrefix {
    /// The group's prefix.
    const PREFIX: &'static str;
}

/// Asks, for generated code, whether the owner `O` offers what its
/// `declare` must list: names for `K`, a `#[queries]` block, a
/// `#[prompts]` block. Each question is a pair of traits, one for the
/// probe that answers yes when the bound holds, one for its reference
/// that answers no, so method resolution on a concrete type picks.
#[doc(hidden)]
pub struct Offers<O, K = ()>(std::marker::PhantomData<fn() -> (O, K)>);

impl<O, K> Offers<O, K> {
    /// The probe of `O` and `K`.
    #[must_use]
    pub fn new() -> Offers<O, K> {
        Offers(std::marker::PhantomData)
    }
}

impl<O, K> Default for Offers<O, K> {
    fn default() -> Offers<O, K> {
        Offers::new()
    }
}

/// Yes, `O` offers names, queries or prompts.
#[doc(hidden)]
pub trait Offered {
    /// Whether `O` has `impl Names<K>`.
    fn names(&self) -> bool {
        true
    }
}

/// No, it does not.
#[doc(hidden)]
pub trait NotOffered {
    /// Whether `O` has `impl Names<K>`.
    fn names(&self) -> bool {
        false
    }
}

impl<O: crate::Names<K>, K> Offered for Offers<O, K> {}
impl<O, K> NotOffered for &Offers<O, K> {}

/// Yes, `O` has a `#[queries]` block.
#[doc(hidden)]
pub trait QueriesOffered {
    /// Whether `O` has a `#[queries]` block.
    fn queries(&self) -> bool {
        true
    }
}

/// No, it has none.
#[doc(hidden)]
pub trait QueriesNotOffered {
    /// Whether `O` has a `#[queries]` block.
    fn queries(&self) -> bool {
        false
    }
}

impl<O: crate::__private::Queries> QueriesOffered for Offers<O> {}
impl<O> QueriesNotOffered for &Offers<O> {}

/// Yes, `O` has a `#[prompts]` block.
#[doc(hidden)]
pub trait PromptsOffered {
    /// Whether `O` has a `#[prompts]` block.
    fn prompts(&self) -> bool {
        true
    }
}

/// No, it has none.
#[doc(hidden)]
pub trait PromptsNotOffered {
    /// Whether `O` has a `#[prompts]` block.
    fn prompts(&self) -> bool {
        false
    }
}

impl<O: crate::__private::Prompts> PromptsOffered for Offers<O> {}
impl<O> PromptsNotOffered for &Offers<O> {}

/// Names the folder type of `T`, or `native` when it has none: the
/// derive names an internal command's fields through it, since a field
/// of an internal command need not be a `CommandArg`. It works by method
/// resolution on a concrete type, so it serves only generated code.
#[doc(hidden)]
pub struct Probe<T>(std::marker::PhantomData<T>);

impl<T> Probe<T> {
    /// The probe of `T`.
    #[must_use]
    pub fn new() -> Probe<T> {
        Probe(std::marker::PhantomData)
    }
}

impl<T> Default for Probe<T> {
    fn default() -> Probe<T> {
        Probe::new()
    }
}

/// Answers for a type that is a [`FolderType`]; autoref makes it the
/// first choice.
#[doc(hidden)]
pub trait Typed {
    /// The type's folder type.
    fn folder_type(&self, types: &mut Types) -> TypeRef;
}

impl<T: FolderType> Typed for Probe<T> {
    fn folder_type(&self, types: &mut Types) -> TypeRef {
        T::folder_type(types)
    }
}

/// Answers `native` for any other type.
#[doc(hidden)]
pub trait Untyped {
    /// `native`.
    fn folder_type(&self, types: &mut Types) -> TypeRef;
}

impl<T> Untyped for &Probe<T> {
    fn folder_type(&self, _types: &mut Types) -> TypeRef {
        TypeRef::Native
    }
}

/// Answers for a model of settings that has a file.
#[doc(hidden)]
pub trait KeptSettings {
    /// What the folder says of the file.
    fn stored(&self) -> Option<StoredSchema>;
}

impl<T: SettingsFile> KeptSettings for Probe<T> {
    fn stored(&self) -> Option<StoredSchema> {
        let table = |value: &T| Tree::of(value).ok().and_then(Tree::into_table).unwrap_or_default();
        // A file that lacks a key and one that is not there give a field of
        // `#[stored(default)]` two values: such a setting is not said.
        let (missing, first) = (table(&Fields::start()), table(&T::default()));
        let defaults = first.into_iter().filter(|(key, value)| {
            key != crate::stored::VERSION_KEY && missing.get(key) == Some(value)
        });
        Some(StoredSchema {
            name: T::NAME,
            version: T::VERSION,
            checked: T::CHECKED,
            defaults: defaults.map(|(key, value)| (key, value.to_string())).collect(),
        })
    }
}

/// Answers nothing for any other owner.
#[doc(hidden)]
pub trait KeepsNoSettings {
    /// Nothing.
    fn stored(&self) -> Option<StoredSchema>;
}

impl<T> KeepsNoSettings for &Probe<T> {
    fn stored(&self) -> Option<StoredSchema> {
        None
    }
}
