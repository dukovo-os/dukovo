// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The grammars, and what the files of `grammars/` say of them.
//!
//! Such a file is a query of tree-sitter's. A name after `@` is that of a
//! [`Token`], or says that what is found there is read by another grammar:
//! `@in.css`. Of two patterns for the same bytes the first counts, and what
//! is within something counts more than what is around it.

use std::cell::OnceCell;

use dukui_code_protocol::{Language, Token};
use tree_sitter::Query;

/// A grammar and its file. A language has one, and Markdown has another for
/// the words of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    /// JSON, JSON with comments and JSON Lines.
    Json,
    /// TOML.
    Toml,
    /// YAML.
    Yaml,
    /// INI.
    Ini,
    /// Shell.
    Shell,
    /// The output of diff(1).
    Diff,
    /// HTML.
    Html,
    /// CSS.
    Css,
    /// Python.
    Python,
    /// Rust.
    Rust,
    /// Markdown's blocks.
    Markdown,
    /// The words in them.
    MarkdownWords,
}

/// What a place that a query found is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// This.
    Token(Token),
    /// Text of another grammar.
    Within(Syntax),
    /// Text of a language that its block names.
    Named,
}

/// The query of a grammar.
#[derive(Debug)]
pub(crate) struct Colors {
    pub(crate) query: Query,
    /// What each capture of it is, by its number.
    pub(crate) found: Vec<Found>,
}

impl Syntax {
    /// All of them.
    pub const ALL: [Syntax; 12] = [
        Syntax::Json,
        Syntax::Toml,
        Syntax::Yaml,
        Syntax::Ini,
        Syntax::Shell,
        Syntax::Diff,
        Syntax::Html,
        Syntax::Css,
        Syntax::Python,
        Syntax::Rust,
        Syntax::Markdown,
        Syntax::MarkdownWords,
    ];

    /// The one that reads `language`; none for a log, which has no grammar.
    #[must_use]
    pub fn of(language: Language) -> Option<Syntax> {
        Some(match language {
            Language::Json | Language::JsonWithComments | Language::JsonLines => Syntax::Json,
            Language::Toml => Syntax::Toml,
            Language::Yaml => Syntax::Yaml,
            Language::Ini => Syntax::Ini,
            Language::Shell => Syntax::Shell,
            Language::Diff => Syntax::Diff,
            Language::Html => Syntax::Html,
            Language::Css => Syntax::Css,
            Language::Python => Syntax::Python,
            Language::Rust => Syntax::Rust,
            Language::Markdown => Syntax::Markdown,
            _ => return None,
        })
    }

    fn of_name(name: &str) -> Option<Syntax> {
        match name {
            "words" => Some(Syntax::MarkdownWords),
            name => Language::named(name).and_then(Syntax::of),
        }
    }

    fn files(self) -> (tree_sitter::Language, &'static str) {
        macro_rules! file {
            ($name:literal) => {
                include_str!(concat!("../grammars/", $name, ".scm"))
            };
        }
        match self {
            Syntax::Json => (tree_sitter_json::LANGUAGE.into(), file!("json")),
            Syntax::Toml => (tree_sitter_toml_ng::LANGUAGE.into(), file!("toml")),
            Syntax::Yaml => (tree_sitter_yaml::LANGUAGE.into(), file!("yaml")),
            Syntax::Ini => (tree_sitter_ini::LANGUAGE.into(), file!("ini")),
            Syntax::Shell => (tree_sitter_bash::LANGUAGE.into(), file!("shell")),
            Syntax::Diff => (tree_sitter_diff::LANGUAGE.into(), file!("diff")),
            Syntax::Html => (tree_sitter_html::LANGUAGE.into(), file!("html")),
            Syntax::Css => (tree_sitter_css::LANGUAGE.into(), file!("css")),
            Syntax::Python => (tree_sitter_python::LANGUAGE.into(), file!("python")),
            Syntax::Rust => (tree_sitter_rust::LANGUAGE.into(), file!("rust")),
            Syntax::Markdown => (tree_sitter_md::LANGUAGE.into(), file!("markdown")),
            Syntax::MarkdownWords => {
                (tree_sitter_md::INLINE_LANGUAGE.into(), file!("markdown-inline"))
            }
        }
    }

    /// Its grammar.
    #[must_use]
    pub fn grammar(self) -> tree_sitter::Language {
        self.files().0
    }

    /// How many lines of a text it can read. The grammar of YAML counts them
    /// in 16 bits, and takes what comes after for a mistake.
    pub(crate) fn lines_max(self) -> usize {
        match self {
            Syntax::Yaml => 32_000,
            _ => usize::MAX,
        }
    }

    /// How many bytes a tree has for each byte of its text, with what a parse
    /// needs besides: by a text as people write them, and some more. A text
    /// that is nothing but brackets has several times as many.
    pub(crate) fn weight(self) -> usize {
        match self {
            Syntax::Ini | Syntax::Diff | Syntax::Html | Syntax::Css => 48,
            Syntax::Json | Syntax::Toml | Syntax::Shell | Syntax::Python | Syntax::Rust => 64,
            Syntax::Markdown | Syntax::MarkdownWords => 176,
            Syntax::Yaml => 256,
        }
    }

    /// The parts of its tree that can be folded, if they have more than one
    /// line.
    pub(crate) fn folds(self) -> &'static [&'static str] {
        match self {
            Syntax::Json => &["object", "array"],
            Syntax::Toml => &["table", "table_array_element", "array", "inline_table", "string"],
            Syntax::Yaml => {
                &["block_mapping_pair", "block_sequence_item", "flow_mapping", "flow_sequence"]
            }
            Syntax::Ini => &["section"],
            Syntax::Shell => &[
                "compound_statement",
                "subshell",
                "do_group",
                "if_statement",
                "case_statement",
                "case_item",
                "array",
                "heredoc_body",
            ],
            Syntax::Diff => &["block", "hunk"],
            Syntax::Html => &["element", "script_element", "style_element", "comment"],
            Syntax::Css => &["block", "keyframe_block_list", "comment"],
            Syntax::Python => &[
                "function_definition",
                "class_definition",
                "if_statement",
                "elif_clause",
                "else_clause",
                "for_statement",
                "while_statement",
                "with_statement",
                "try_statement",
                "except_clause",
                "finally_clause",
                "match_statement",
                "case_clause",
                "dictionary",
                "list",
                "set",
                "tuple",
                "argument_list",
                "parameters",
                "string",
            ],
            Syntax::Rust => &[
                "block",
                "declaration_list",
                "field_declaration_list",
                "field_initializer_list",
                "enum_variant_list",
                "match_block",
                "use_list",
                "arguments",
                "parameters",
                "array_expression",
                "token_tree",
                "macro_definition",
                "block_comment",
                "raw_string_literal",
            ],
            Syntax::Markdown => {
                &["section", "fenced_code_block", "minus_metadata", "plus_metadata", "html_block"]
            }
            Syntax::MarkdownWords => &[],
        }
    }
}

/// The queries, each made when it is first needed: that takes a few
/// milliseconds for a large grammar.
#[derive(Debug, Default)]
pub struct Queries([OnceCell<Option<Colors>>; Syntax::ALL.len()]);

impl Queries {
    /// The query of `syntax`; none for a file that does not fit its grammar,
    /// which the tests below do not let pass.
    pub(crate) fn of(&self, syntax: Syntax) -> Option<&Colors> {
        self.0[syntax as usize].get_or_init(|| Colors::read(syntax).ok()).as_ref()
    }
}

impl Colors {
    fn read(syntax: Syntax) -> Result<Colors, String> {
        let (grammar, file) = syntax.files();
        let query = Query::new(&grammar, file).map_err(|why| why.to_string())?;
        let found = |name: &&str| match name.strip_prefix("in.") {
            Some("named") => Some(Found::Named),
            Some(name) => Syntax::of_name(name).map(Found::Within),
            None => Token::named(name).map(Found::Token),
        };
        let names = query.capture_names().iter();
        let found = names.map(|name| found(name).ok_or_else(|| format!("@{name} is nothing")));
        Ok(Colors { found: found.collect::<Result<_, _>>()?, query })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_grammars_file_fits_it() {
        for syntax in Syntax::ALL {
            if let Err(why) = Colors::read(syntax) {
                panic!("{syntax:?}: {why}");
            }
        }
    }

    #[test]
    fn what_folds_is_in_the_grammar() {
        for syntax in Syntax::ALL {
            let grammar = syntax.grammar();
            for kind in syntax.folds() {
                assert_ne!(grammar.id_for_node_kind(kind, true), 0, "{syntax:?}: {kind}");
            }
        }
    }

    #[test]
    fn every_language_but_a_log_has_a_grammar() {
        for &language in Language::ALL {
            assert_eq!(Syntax::of(language).is_none(), language == Language::Log);
        }
    }
}
