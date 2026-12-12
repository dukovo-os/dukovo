// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's English messages, read from `i18n/en-US/*.ftl` beside its
//! `Cargo.toml` (section 14.1 of the design): each message's ID, whether
//! it has a value, its attributes, and the variables each part uses, so
//! a macro can say that a message or an argument is missing.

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
/// each attribute uses.
pub(crate) struct Message {
    pub value: Option<BTreeSet<String>>,
    pub attributes: BTreeMap<String, BTreeSet<String>>,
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
        let mut messages = BTreeMap::new();
        for (path, source) in &files {
            let resource =
                fluent_syntax::parser::parse(source.as_str()).map_err(|(_, errors)| {
                    let first =
                        errors.first().map_or_else(String::new, |error| format!(": {error}"));
                    format!("{} is not valid Fluent{first}", path.display())
                })?;
            for entry in resource.body {
                if let ast::Entry::Message(message) = entry {
                    messages.insert(message.id.name.to_owned(), Message::of(&message));
                }
            }
        }
        Ok(Messages { files: files.into_iter().map(|(path, _)| path).collect(), messages })
    }

    /// The message `id`.
    pub fn get(&self, id: &str) -> Option<&Message> {
        self.messages.get(id)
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

impl Message {
    fn of(message: &ast::Message<&str>) -> Message {
        let value = message.value.as_ref().map(|pattern| {
            let mut names = BTreeSet::new();
            pattern_variables(pattern, &mut names);
            names
        });
        let attributes = message
            .attributes
            .iter()
            .map(|attribute| {
                let mut names = BTreeSet::new();
                pattern_variables(&attribute.value, &mut names);
                (attribute.id.name.to_owned(), names)
            })
            .collect();
        Message { value, attributes }
    }
}

fn pattern_variables(pattern: &ast::Pattern<&str>, names: &mut BTreeSet<String>) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            expression_variables(expression, names);
        }
    }
}

fn expression_variables(expression: &ast::Expression<&str>, names: &mut BTreeSet<String>) {
    match expression {
        ast::Expression::Select { selector, variants } => {
            inline_variables(selector, names);
            for variant in variants {
                pattern_variables(&variant.value, names);
            }
        }
        ast::Expression::Inline(inline) => inline_variables(inline, names),
    }
}

fn inline_variables(inline: &ast::InlineExpression<&str>, names: &mut BTreeSet<String>) {
    match inline {
        ast::InlineExpression::VariableReference { id } => {
            names.insert(id.name.to_owned());
        }
        ast::InlineExpression::FunctionReference { arguments, .. } => {
            arguments_variables(arguments, names);
        }
        ast::InlineExpression::TermReference { arguments: Some(arguments), .. } => {
            arguments_variables(arguments, names);
        }
        ast::InlineExpression::Placeable { expression } => expression_variables(expression, names),
        _ => {}
    }
}

fn arguments_variables(arguments: &ast::CallArguments<&str>, names: &mut BTreeSet<String>) {
    for positional in &arguments.positional {
        inline_variables(positional, names);
    }
    for named in &arguments.named {
        inline_variables(&named.value, names);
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
