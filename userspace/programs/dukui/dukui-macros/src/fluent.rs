// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's English messages, read from `i18n/en-US/*.ftl` beside its
//! `Cargo.toml` (section 14.1 of the design): each message's ID, whether
//! it has a value, its attributes, and the variables each part uses, so
//! a macro can say that a message or an argument is missing.
//!
//! A message carries its English into the program (`Text::message_in`):
//! its own entry, then every term and message it refers to, followed
//! through their own references, so the English formats by itself
//! wherever it is read. A reference that no English file defines is
//! refused when the files are read, so it never reaches the screen as
//! `{-brand-name}`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fluent_syntax::ast;
use proc_macro2::{Span, TokenStream};
use quote::quote;

/// The messages of every English file, by ID.
pub(crate) struct Messages {
    files: Vec<PathBuf>,
    messages: BTreeMap<String, Message>,
}

/// One message: the variables its value uses, if it has a value, and those
/// each attribute uses. A part's variables include those of the messages
/// it places, as Fluent formats a placed message with the same arguments.
pub(crate) struct Message {
    pub value: Option<BTreeSet<String>>,
    pub attributes: BTreeMap<String, BTreeSet<String>>,
    /// Of the variables each attribute uses, those its text places: the
    /// rest only choose a variant of a select.
    pub placed: BTreeMap<String, BTreeSet<String>>,
    /// The entry as Fluent source, without the comment above it, then
    /// each term and message it refers to, directly or through another.
    /// A message embeds it as its English.
    pub source: String,
}

impl Message {
    /// Every variable the message uses, in its value or any attribute.
    pub fn variables(&self) -> BTreeSet<&str> {
        self.value
            .iter()
            .chain(self.attributes.values())
            .flat_map(|names| names.iter().map(String::as_str))
            .collect()
    }
}

/// The folder of the English messages, as the errors name it.
const FOLDER: &str = "i18n/en-US";

impl Messages {
    /// Reads every `.ftl` file of `root`'s `i18n/en-US`.
    pub fn load(root: &Path) -> Result<Messages, String> {
        let folder = root.join(FOLDER);
        let entries = std::fs::read_dir(&folder).map_err(|_| {
            format!(
                "{FOLDER} is missing: the app's English messages go in {FOLDER}/main.ftl beside \
                 its Cargo.toml"
            )
        })?;
        let mut files = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == "ftl") {
                let source = std::fs::read_to_string(&path)
                    .map_err(|error| format!("{} could not be read: {error}", path.display()))?;
                files.push((path, source));
            }
        }
        files.sort();
        Messages::parse_files(files)
    }

    /// Parses `files`, each a path and its text.
    pub fn parse_files(files: Vec<(PathBuf, String)>) -> Result<Messages, String> {
        let messages = read_messages(&files)?;
        Ok(Messages { files: files.into_iter().map(|(path, _)| path).collect(), messages })
    }

    /// The message `id`.
    pub fn get(&self, id: &str) -> Option<&Message> {
        self.messages.get(id)
    }

    /// Each message whose ID ends in `ending`, by its ID.
    pub fn ending(&self, ending: &str) -> impl Iterator<Item = (&str, &Message)> {
        let all = self.messages.iter();
        all.filter(move |(id, _)| id.ends_with(ending)).map(|(id, message)| (&**id, message))
    }

    /// The message `id`, or the error that says to add it, with a line
    /// such as `id = <example>`.
    pub fn require(&self, id: &str, example: &str, span: Span) -> syn::Result<&Message> {
        self.get(id).ok_or_else(|| {
            syn::Error::new(
                span,
                format!(
                    "`{id}` is not in {FOLDER}. Add a line such as `{id} = {example}` to {}.",
                    self.first_file()
                ),
            )
        })
    }

    /// The file a new message is best added to: the first English file,
    /// or `main.ftl` when there is none.
    pub fn first_file(&self) -> String {
        self.files.first().and_then(|path| path.file_name()).map_or_else(
            || format!("{FOLDER}/main.ftl"),
            |name| format!("{FOLDER}/{}", name.to_string_lossy()),
        )
    }

    /// Tokens that make the compiler build the crate again when an English
    /// file changes, as it does for a file `include_str!` reads.
    pub fn tracking(&self) -> TokenStream {
        let files = self.files.iter().filter(|path| path.is_absolute()).map(|path| {
            let path = path.to_string_lossy();
            quote! { const _: &str = include_str!(#path); }
        });
        quote! { #(#files)* }
    }
}

/// A message or a term of the English files.
struct Entry<'a> {
    file: &'a Path,
    /// The entry, without the comment above it.
    entry: ast::Entry<&'a str>,
    /// What each part uses: the value under the empty name, which no
    /// attribute can have, and each attribute under its own.
    parts: BTreeMap<String, Uses>,
}

/// What one part of an entry uses.
#[derive(Default)]
struct Uses {
    variables: BTreeSet<String>,
    /// Those of `variables` that the text places, outside the selector of
    /// a select.
    placed: BTreeSet<String>,
    /// The entries it refers to, each by its key and the part named: a
    /// message by its ID, a term by its ID behind a hyphen, as a
    /// placeable names them.
    references: BTreeSet<(String, String)>,
}

/// Every message of `files`, each with the English it embeds.
fn read_messages(files: &[(PathBuf, String)]) -> Result<BTreeMap<String, Message>, String> {
    let mut entries = BTreeMap::new();
    for (path, source) in files {
        let resource = fluent_syntax::parser::parse(source.as_str()).map_err(|(_, errors)| {
            let first = errors.first().map_or_else(String::new, |error| format!(": {error}"));
            format!("{} is not valid Fluent{first}", path.display())
        })?;
        entries.extend(resource.body.into_iter().filter_map(|entry| Entry::of(path, entry)));
    }
    refuse_undefined(&entries)?;
    Ok(entries
        .keys()
        .filter(|key| !key.starts_with('-'))
        .map(|key| (key.clone(), Message::of(key, &entries)))
        .collect())
}

impl<'a> Entry<'a> {
    /// The key and the entry of a message or a term; none for a comment.
    fn of(file: &'a Path, entry: ast::Entry<&'a str>) -> Option<(String, Entry<'a>)> {
        let (key, parts, entry) = match entry {
            ast::Entry::Message(message) => (
                message.id.name.to_owned(),
                parts_of(message.value.as_ref(), &message.attributes),
                ast::Entry::Message(ast::Message { comment: None, ..message }),
            ),
            ast::Entry::Term(term) => (
                format!("-{}", term.id.name),
                parts_of(Some(&term.value), &term.attributes),
                ast::Entry::Term(ast::Term { comment: None, ..term }),
            ),
            _ => return None,
        };
        Some((key, Entry { file, entry, parts }))
    }
}

fn parts_of(
    value: Option<&ast::Pattern<&str>>,
    attributes: &[ast::Attribute<&str>],
) -> BTreeMap<String, Uses> {
    let value = value.map(|pattern| (String::new(), Uses::of(pattern)));
    let attributes = attributes
        .iter()
        .map(|attribute| (attribute.id.name.to_owned(), Uses::of(&attribute.value)));
    value.into_iter().chain(attributes).collect()
}

/// Refuses a reference to a term, a message or an attribute that no
/// English file defines: Fluent would show it as `{-brand-name}`.
fn refuse_undefined(entries: &BTreeMap<String, Entry<'_>>) -> Result<(), String> {
    for (key, entry) in entries {
        for (target, part) in entry.parts.values().flat_map(|uses| &uses.references) {
            let defined = entries.get(target).is_some_and(|found| found.parts.contains_key(part));
            if !defined {
                let placed =
                    if part.is_empty() { target.clone() } else { format!("{target}.{part}") };
                return Err(format!(
                    "{}: `{key}` refers to `{{ {placed} }}`, which no English file defines. \
                     Define it in an English file, or take the reference out.",
                    entry.file.display()
                ));
            }
        }
    }
    Ok(())
}

impl Message {
    fn of(key: &str, entries: &BTreeMap<String, Entry<'_>>) -> Message {
        let mut value = None;
        let mut attributes = BTreeMap::new();
        let mut placed = BTreeMap::new();
        for (name, uses) in entries.get(key).into_iter().flat_map(|entry| &entry.parts) {
            let variables = variables(uses, entries, |uses| &uses.variables);
            if name.is_empty() {
                value = Some(variables);
            } else {
                attributes.insert(name.clone(), variables);
                let of_text = self::variables(uses, entries, |uses| &uses.placed);
                placed.insert(name.clone(), of_text);
            }
        }
        Message { value, attributes, placed, source: english(key, entries) }
    }
}

/// The variables `uses` names, all or the placed ones as `which` picks,
/// and those of the messages it places, followed through theirs: a placed
/// message is formatted with the same arguments. A term is not followed,
/// as it takes only the arguments its call gives, which `uses` already
/// names.
fn variables(
    uses: &Uses,
    entries: &BTreeMap<String, Entry<'_>>,
    which: impl Fn(&Uses) -> &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut found = which(uses).clone();
    let mut seen = BTreeSet::new();
    let mut next: Vec<&(String, String)> = uses.references.iter().collect();
    while let Some(reference) = next.pop() {
        let (target, part) = reference;
        if target.starts_with('-') || !seen.insert(reference) {
            continue;
        }
        let Some(placed) = entries.get(target).and_then(|entry| entry.parts.get(part)) else {
            continue;
        };
        found.extend(which(placed).iter().cloned());
        next.extend(&placed.references);
    }
    found
}

/// The Fluent source of the entry `key`, then of every entry it refers to,
/// directly or through another, in the order of their keys.
fn english(key: &str, entries: &BTreeMap<String, Entry<'_>>) -> String {
    let mut needed: BTreeSet<&str> = BTreeSet::new();
    let mut next = vec![key];
    while let Some(at) = next.pop() {
        let Some(entry) = entries.get(at) else { continue };
        for (target, _) in entry.parts.values().flat_map(|uses| &uses.references) {
            if target != key && needed.insert(target) {
                next.push(target);
            }
        }
    }
    let body = std::iter::once(key)
        .chain(needed)
        .filter_map(|at| entries.get(at))
        .map(|entry| entry.entry.clone())
        .collect();
    fluent_syntax::serializer::serialize(&ast::Resource { body })
}

impl Uses {
    fn of(pattern: &ast::Pattern<&str>) -> Uses {
        let mut uses = Uses::default();
        pattern_uses(pattern, &mut uses);
        uses
    }
}

fn pattern_uses(pattern: &ast::Pattern<&str>, uses: &mut Uses) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            expression_uses(expression, uses);
        }
    }
}

fn expression_uses(expression: &ast::Expression<&str>, uses: &mut Uses) {
    match expression {
        ast::Expression::Select { selector, variants } => {
            let mut chosen_on = Uses::default();
            inline_uses(selector, &mut chosen_on);
            uses.variables.append(&mut chosen_on.variables);
            uses.references.append(&mut chosen_on.references);
            for variant in variants {
                pattern_uses(&variant.value, uses);
            }
        }
        ast::Expression::Inline(inline) => inline_uses(inline, uses),
    }
}

fn inline_uses(inline: &ast::InlineExpression<&str>, uses: &mut Uses) {
    let part = |attribute: &Option<ast::Identifier<&str>>| {
        attribute.as_ref().map_or_else(String::new, |attribute| attribute.name.to_owned())
    };
    match inline {
        ast::InlineExpression::VariableReference { id } => {
            uses.variables.insert(id.name.to_owned());
            uses.placed.insert(id.name.to_owned());
        }
        ast::InlineExpression::FunctionReference { arguments, .. } => {
            arguments_uses(arguments, uses);
        }
        ast::InlineExpression::MessageReference { id, attribute } => {
            uses.references.insert((id.name.to_owned(), part(attribute)));
        }
        ast::InlineExpression::TermReference { id, attribute, arguments } => {
            uses.references.insert((format!("-{}", id.name), part(attribute)));
            if let Some(arguments) = arguments {
                arguments_uses(arguments, uses);
            }
        }
        ast::InlineExpression::Placeable { expression } => expression_uses(expression, uses),
        _ => {}
    }
}

fn arguments_uses(arguments: &ast::CallArguments<&str>, uses: &mut Uses) {
    for positional in &arguments.positional {
        inline_uses(positional, uses);
    }
    for named in &arguments.named {
        inline_uses(&named.value, uses);
    }
}

#[cfg(test)]
mod tests {
    use super::Messages;
    use proc_macro2::Span;
    use std::path::PathBuf;

    fn english(source: &str) -> Messages {
        Messages::parse_files(vec![(PathBuf::from("i18n/en-US/main.ftl"), source.into())]).unwrap()
    }

    #[test]
    fn a_message_knows_the_variables_of_each_part() {
        let messages = english(
            "note-set-pinned = Pinned\n    .undo = { $pinned ->\n        [true] Pin Note\n       \
             *[false] Unpin Note\n    }\n    .card = Rename { $note } to { NUMBER($count) }\n",
        );
        let pinned = messages.get("note-set-pinned").unwrap();
        assert!(pinned.value.as_ref().unwrap().is_empty());
        assert_eq!(pinned.attributes["undo"].iter().collect::<Vec<_>>(), ["pinned"]);
        assert_eq!(pinned.variables().into_iter().collect::<Vec<_>>(), ["count", "note", "pinned"]);
    }

    #[test]
    fn a_variable_only_a_select_chooses_on_is_not_placed() {
        let messages = english(
            "who = { $name }\n\
             note-delete = Delete\n    .card = { $count ->\n        [one] Delete { $note }\n       \
             *[other] Delete { NUMBER($count) } of { who }\n    }\n    .undo = { $all ->\n        \
             [true] All\n       *[false] Some\n    }\n",
        );
        let delete = messages.get("note-delete").unwrap();
        let placed = |of: &str| delete.placed[of].iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(placed("card"), ["count", "name", "note"]);
        assert!(placed("undo").is_empty());
        assert!(delete.attributes["undo"].contains("all"));
    }

    #[test]
    fn a_message_keeps_its_entry_as_source_without_its_comment() {
        let messages = english(
            "# Shown on the toolbar.\nnote-new = New note\n    .tooltip = Make a note\nother = Other\n",
        );
        assert_eq!(
            messages.get("note-new").unwrap().source,
            "note-new = New note\n    .tooltip = Make a note\n"
        );
    }

    #[test]
    fn a_message_carries_the_terms_and_messages_it_refers_to() {
        let messages = english(
            "-brand = Dukovo\n-brand-long = { -brand } OS\nwelcome = Welcome to { -brand-long }. \
             { tip }\ntip = Ask { -brand }\nother = Other\n",
        );
        assert_eq!(
            messages.get("welcome").unwrap().source,
            "welcome = Welcome to { -brand-long }. { tip }\n-brand = Dukovo\n\
             -brand-long = { -brand } OS\ntip = Ask { -brand }\n"
        );
        assert_eq!(messages.get("other").unwrap().source, "other = Other\n");
        assert!(messages.get("-brand").is_none(), "a term is no message a macro can name");
    }

    #[test]
    fn a_placed_message_brings_its_variables_and_a_term_only_its_arguments() {
        let messages = english(
            "-brand = { $case ->\n    [genitive] Dukovo's\n   *[other] Dukovo\n}\n\
             greeting = Hello, { $name }\n    .title = Hi { $title }\n\
             welcome = { greeting } You have { $count } notes.\n    .title = { greeting.title }\n\
             about = About { -brand(case: \"genitive\") }\n",
        );
        let welcome = messages.get("welcome").unwrap();
        assert_eq!(welcome.value.as_ref().unwrap().iter().collect::<Vec<_>>(), ["count", "name"]);
        assert_eq!(welcome.attributes["title"].iter().collect::<Vec<_>>(), ["title"]);
        assert!(messages.get("about").unwrap().value.as_ref().unwrap().is_empty());
    }

    #[test]
    fn messages_that_place_each_other_are_read() {
        let messages = english("ping = { pong } { $a }\npong = { ping } { $b }\n");
        let ping = messages.get("ping").unwrap();
        assert_eq!(ping.value.as_ref().unwrap().iter().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(ping.source, "ping = { pong } { $a }\npong = { ping } { $b }\n");
    }

    #[test]
    fn a_reference_no_english_file_defines_is_refused() {
        let refused = |source: &str| {
            let files = vec![(PathBuf::from("i18n/en-US/main.ftl"), source.to_owned())];
            Messages::parse_files(files).err().unwrap()
        };
        assert_eq!(
            refused("welcome = Welcome to { -brand-name }\n"),
            "i18n/en-US/main.ftl: `welcome` refers to `{ -brand-name }`, which no English file \
             defines. Define it in an English file, or take the reference out."
        );
        let attribute = refused("save = Save\nsave-all = { save.title } all\n");
        assert!(attribute.contains("`save-all` refers to `{ save.title }`"), "{attribute}");
        let no_value = refused("card =\n    .title = Card\nopen = Open { card }\n");
        assert!(no_value.contains("`open` refers to `{ card }`"), "{no_value}");
        let in_term = refused("-brand = { -maker } Notes\n");
        assert!(in_term.contains("`-brand` refers to `{ -maker }`"), "{in_term}");
    }

    #[test]
    fn references_across_english_files_resolve() {
        let messages = Messages::parse_files(vec![
            (PathBuf::from("i18n/en-US/brand.ftl"), "-brand = Dukovo\n".to_owned()),
            (PathBuf::from("i18n/en-US/main.ftl"), "about = About { -brand }\n".to_owned()),
        ])
        .unwrap();
        assert_eq!(
            messages.get("about").unwrap().source,
            "about = About { -brand }\n-brand = Dukovo\n"
        );
    }

    #[test]
    fn an_attribute_only_message_has_no_value() {
        let messages = english("note-delete =\n    .card = Delete { $notes }\n");
        assert!(messages.get("note-delete").unwrap().value.is_none());
    }

    #[test]
    fn a_missing_message_names_the_line_to_add() {
        let messages = english("other = Other\n");
        let error = messages.require("counter-increment", "Increment", Span::call_site());
        assert_eq!(
            error.err().unwrap().to_string(),
            "`counter-increment` is not in i18n/en-US. Add a line such as \
             `counter-increment = Increment` to i18n/en-US/main.ftl."
        );
    }

    #[test]
    fn a_file_that_is_not_fluent_is_named() {
        let error = Messages::parse_files(vec![(PathBuf::from("main.ftl"), "= nothing\n".into())]);
        assert!(error.err().unwrap().starts_with("main.ftl is not valid Fluent"));
    }

    #[test]
    fn no_english_folder_says_where_it_goes() {
        let error = Messages::load(&PathBuf::from("/nonexistent")).err().unwrap();
        assert!(error.starts_with("i18n/en-US is missing"));
    }
}
