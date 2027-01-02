// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading a commands folder (dukui-commands(5)), the record of an app's
//! commands that every language's DukUI writes the same way.
//!
//! The files are a program's work, but a hand may have been in them, and
//! what they say decides what an AI client is offered. So a key the format
//! does not have is refused: a misspelled `flags` would otherwise lose the
//! mark that makes the person be asked.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use manifest::bundle::actions::is_kebab;
use manifest::bundle::tested::feed_digest;
use serde::Deserialize;
use serde::de::IgnoredAny;

use super::{Finding, Findings};
use crate::sums::{self, Hasher};

/// The version of the folder's format this build reads. A file without
/// one is format 1.
const FORMAT: u32 = 1;

/// A commands folder: the app's own, or a library's.
#[derive(Clone, Debug, Default)]
pub(super) struct Folder {
    /// Its files, in the order of their names.
    pub groups: Vec<Group>,
    /// The types its files declare, each once, by ID.
    pub types: BTreeMap<String, Shape>,
    /// The digest of its files, in hex.
    pub digest: String,
}

/// One file: a command group and what its owner declares.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Group {
    /// The version of the format.
    pub format: Option<u32>,
    /// The group's prefix, which names the file.
    pub prefix: String,
    /// What runs the group; a group that names no owner is a component's.
    pub owner: Owner,
    /// The groups whose commands its views may show.
    pub uses: Vec<String>,
    /// The commands anyone may send, by name.
    pub commands: BTreeMap<String, Entry>,
    /// The commands only the app sends.
    pub internal: BTreeMap<String, Entry>,
    /// The owner's queries.
    pub queries: BTreeMap<String, Entry>,
    /// The owner's prompts.
    pub prompts: BTreeMap<String, Entry>,
    /// The owner's events.
    pub events: BTreeMap<String, Event>,
    /// The types the file declares.
    pub types: BTreeMap<String, Shape>,
    /// The model the group sets the settings of, by its file's name.
    pub stored: BTreeMap<String, Stored>,
    widgets: IgnoredAny,
    #[serde(rename = "c-include")]
    c_include: IgnoredAny,
    #[serde(rename = "cpp-include")]
    cpp_include: IgnoredAny,
}

/// A model of settings, which the app keeps in a file of its own.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Stored {
    /// The version of the file's form.
    pub version: Option<u32>,
    /// Whether the app holds the values to a rule beside their types and
    /// ranges.
    pub checked: bool,
    /// What each setting is until the person changes it, by its key.
    pub defaults: BTreeMap<String, toml::Value>,
}

/// What runs a group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Owner {
    Model,
    #[default]
    Component,
    Document,
}

/// A command, a query or a prompt.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub(super) struct Entry {
    pub description: Option<String>,
    pub flags: Vec<String>,
    pub args: Vec<Argument>,
    /// The argument the command sets.
    pub value: Option<String>,
    pub returns: Option<Type>,
    pub uses: Vec<String>,
    /// The standard command it handles, by name (`Delete`).
    pub standard: Option<String>,
    pub icon: Option<String>,
    pub shortcut: Vec<String>,
    pub global_shortcut: Option<String>,
    pub gamepad: Vec<String>,
    pub bind: BTreeMap<String, IgnoredAny>,
    /// The range of its value, as the attribute writes it.
    pub range: Option<String>,
    pub id: Option<String>,
    /// The Fluent ID of its message, when its name does not give it.
    pub message: Option<String>,
    /// The arguments that the text of its card does not place.
    pub card_leaves_out: Vec<String>,
    c: IgnoredAny,
    cpp: IgnoredAny,
    c_init: IgnoredAny,
}

impl Entry {
    /// Whether it has the flag `name`.
    pub fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|flag| flag == name)
    }

    /// Whether its `uses` names one of `identifiers`.
    pub fn uses_any(&self, identifiers: &[&str]) -> bool {
        self.uses.iter().any(|used| identifiers.contains(&used.as_str()))
    }
}

/// An event an owner offers.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Event {
    pub fields: Vec<Argument>,
    description: IgnoredAny,
    sensitive: IgnoredAny,
}

/// An argument, or a field of a record, of a variant or of an event.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "WrittenArgument")]
pub(super) struct Argument {
    pub name: String,
    pub ty: Type,
    /// The query that lists what it may be.
    pub choices: Option<String>,
    pub description: Option<String>,
}

/// A type as the folder names it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "WrittenType")]
pub(super) enum Type {
    /// A built-in type, or one the folder declares.
    Named(String),
    /// A wrapper, such as `option`, and what it holds.
    Of(String, Option<Box<Type>>),
    /// A tuple.
    Tuple(Vec<Type>),
}

/// A declared type's shape.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "WrittenShape")]
pub(super) enum Shape {
    Newtype(Type),
    Variants(Vec<Variant>),
    Fields(Vec<Argument>),
}

/// A variant of a declared enum, with the fields it carries.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "WrittenVariant")]
pub(super) struct Variant {
    pub name: String,
    pub fields: Vec<Argument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenArgument {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    of: Option<Of>,
    #[serde(rename = "section")]
    _section: Option<IgnoredAny>,
    choices: Option<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WrittenType {
    Name(String),
    Wrapped {
        #[serde(rename = "type")]
        kind: String,
        of: Option<Of>,
    },
}

/// What a wrapper holds: one type, or a tuple's.
#[derive(Deserialize)]
#[serde(untagged)]
enum Of {
    One(Box<Type>),
    Items(Vec<Type>),
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum WrittenShape {
    Newtype {
        #[serde(rename = "type")]
        ty: Type,
    },
    Variants {
        variants: Vec<Variant>,
    },
    Fields {
        fields: Vec<Argument>,
    },
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum WrittenVariant {
    Plain(String),
    Carrying { name: String, fields: Vec<Argument> },
}

impl Type {
    fn of(kind: String, of: Option<Of>) -> Type {
        match of {
            Some(Of::Items(items)) => Type::Tuple(items),
            Some(Of::One(one)) => Type::Of(kind, Some(one)),
            None if ["result", "tuple"].contains(&kind.as_str()) => Type::Of(kind, None),
            None => Type::Named(kind),
        }
    }
}

impl From<WrittenType> for Type {
    fn from(written: WrittenType) -> Type {
        match written {
            WrittenType::Name(name) => Type::Named(name),
            WrittenType::Wrapped { kind, of } => Type::of(kind, of),
        }
    }
}

impl From<WrittenArgument> for Argument {
    fn from(written: WrittenArgument) -> Argument {
        Argument {
            name: written.name,
            ty: Type::of(written.kind, written.of),
            choices: written.choices,
            description: written.description,
        }
    }
}

impl From<WrittenShape> for Shape {
    fn from(written: WrittenShape) -> Shape {
        match written {
            WrittenShape::Newtype { ty } => Shape::Newtype(ty),
            WrittenShape::Variants { variants } => Shape::Variants(variants),
            WrittenShape::Fields { fields } => Shape::Fields(fields),
        }
    }
}

impl From<WrittenVariant> for Variant {
    fn from(written: WrittenVariant) -> Variant {
        match written {
            WrittenVariant::Plain(name) => Variant { name, fields: Vec::new() },
            WrittenVariant::Carrying { name, fields } => Variant { name, fields },
        }
    }
}

impl Folder {
    /// Reads the `*.toml` files of `dir`, none when there is no such
    /// folder. `shown` is what a finding calls the folder.
    ///
    /// # Errors
    ///
    /// Why the folder or a file cannot be read from the disk.
    pub fn read(dir: &Path, shown: &str, findings: &mut Findings) -> Result<Folder, String> {
        let mut files = Vec::new();
        for (name, path) in entries(dir)? {
            if path.extension().is_some_and(|extension| extension == "toml") && path.is_file() {
                let bytes = fs::read(&path)
                    .map_err(|err| format!("{} cannot be read: {err}", path.display()))?;
                files.push((name, bytes));
            }
        }
        Ok(Folder::of_files(&files, shown, findings))
    }

    fn of_files(files: &[(String, Vec<u8>)], shown: &str, findings: &mut Findings) -> Folder {
        let named: Vec<(&str, &[u8])> =
            files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
        let mut folder = Folder { digest: digest(&named), ..Folder::default() };
        for (name, bytes) in named {
            let shown = format!("{shown}/{name}");
            match read_group(name, bytes) {
                Ok(group) => folder.take(group, &shown, findings),
                Err((rule, why)) => findings.push(Finding::refuses(rule, format!("{shown} {why}"))),
            }
        }
        folder
    }

    /// Adds a file's group, and its types to the folder's.
    fn take(&mut self, mut group: Group, shown: &str, findings: &mut Findings) {
        for (id, shape) in std::mem::take(&mut group.types) {
            if self.types.get(&id).is_some_and(|earlier| *earlier != shape) {
                findings.push(Finding::refuses(
                    "folder-file",
                    format!(
                        "{shown} declares the type {id}, and an earlier file of the folder \
                         declares another by that name. Rename one of the two types, and run \
                         the app's tests with DUKUI_BLESS=1 to write the files again."
                    ),
                ));
            }
            self.types.insert(id, shape);
        }
        self.groups.push(group);
    }
}

/// The names in `dir` with their paths, in the order of the names; none
/// when there is no such folder.
pub(super) fn entries(dir: &Path) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    let failed = |err: std::io::Error| format!("{} cannot be read: {err}", dir.display());
    let listing = match fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(failed(err)),
    };
    let mut entries = Vec::new();
    for entry in listing {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name().into_string().map_err(|name| {
            format!("{} has a file whose name is not UTF-8: {}", dir.display(), name.display())
        })?;
        entries.push((name, entry.path()));
    }
    entries.sort();
    Ok(entries)
}

/// The digest of a commands folder's files, in hex, by which a test's
/// record names the folder it was made with.
#[must_use]
pub fn digest(files: &[(&str, &[u8])]) -> String {
    let mut hasher = Hasher::default();
    feed_digest(files, |bytes| hasher.update(bytes));
    sums::hex(&hasher.finish())
}

/// Reads one file: its group, or the rule it breaks and why, as the rest
/// of a sentence that begins with the file's name.
fn read_group(name: &str, bytes: &[u8]) -> Result<Group, (&'static str, String)> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| ("folder-file", "is not UTF-8 text, as the format is.".to_owned()))?;
    // The version alone first: a later format may hold what this one does
    // not know.
    #[derive(Deserialize)]
    struct Version {
        format: Option<u32>,
    }
    let failed = |err: toml::de::Error| {
        let line = err.span().map_or(1, |span| text[..span.start].matches('\n').count() + 1);
        let why = format!(
            "does not read, at line {line}: {}. Run the app's tests with DUKUI_BLESS=1 to write it \
             from the code.",
            err.message().trim_end()
        );
        ("folder-file", why)
    };
    let version: Version = toml::from_str(text).map_err(failed)?;
    let format = version.format.unwrap_or(1);
    if format > FORMAT {
        let why = format!(
            "is format {format}, which a newer DukUI writes, and this build reads up to format \
             {FORMAT}. Update the build tools, or build the app with an earlier DukUI."
        );
        return Err(("folder-format", why));
    }
    let group: Group = toml::from_str(text).map_err(failed)?;
    if format!("{}.toml", group.prefix) != name || !is_kebab(&group.prefix) {
        let why = format!(
            "says its group's prefix is `{}`, and a file is named by its prefix. Run the app's \
             tests with DUKUI_BLESS=1 to write it from the code.",
            group.prefix.escape_debug()
        );
        return Err(("folder-file", why));
    }
    let sections = [&group.commands, &group.internal, &group.queries, &group.prompts];
    if let Some(bad) = sections.iter().flat_map(|s| s.keys()).find(|name| !is_kebab(name)) {
        let why = format!("names `{}`, which is not in kebab case.", bad.escape_debug());
        return Err(("folder-file", why));
    }
    Ok(group)
}
