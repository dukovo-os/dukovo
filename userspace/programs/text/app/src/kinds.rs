// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kinds of text the editor knows, and what each brings: its colors,
//! whether its lines have numbers and wrap, what closes by itself, how a
//! comment is written and how deep a level goes (design sections 4 and 5).
//!
//! Which kind a file is comes from its name and its first line, which
//! [`text_checks::Kind::of`] reads. A file of a wrong kind is a row missing
//! there.

use dukui::prelude::*;
use dukui_code::Language;
use text_checks::Kind as Checked;

/// A kind of text.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Plain text.
    #[default]
    Text,
    /// Markdown.
    Markdown,
    /// JSON.
    Json,
    /// JSON that may hold comments.
    JsonComments,
    /// One JSON value on each line.
    JsonLines,
    /// TOML.
    Toml,
    /// YAML.
    Yaml,
    /// Sections with `key = value` lines.
    Ini,
    /// A log.
    Log,
    /// A shell script.
    Shell,
    /// A patch.
    Diff,
    /// HTML.
    Html,
    /// CSS.
    Css,
    /// Python.
    Python,
    /// Rust.
    Rust,
}

/// The kinds that stand in the menu itself. The others are under More.
pub const USUAL: [Kind; 7] =
    [Kind::Text, Kind::Markdown, Kind::Json, Kind::JsonComments, Kind::Toml, Kind::Yaml, Kind::Ini];

/// The kinds under More.
pub const OTHERS: [Kind; 8] = [
    Kind::JsonLines,
    Kind::Log,
    Kind::Shell,
    Kind::Diff,
    Kind::Html,
    Kind::Css,
    Kind::Python,
    Kind::Rust,
];

/// How a comment is written: to the end of its line, or around a block.
pub type Comments = (Option<&'static str>, Option<(&'static str, &'static str)>);

impl Kind {
    /// The kind of the file called `name` whose text starts with
    /// `first_line`.
    #[must_use]
    pub fn of(name: &str, first_line: &str) -> Kind {
        Kind::of_checked(Checked::of(name, first_line))
    }

    /// The kind that the checks have as `kind`.
    #[must_use]
    pub fn of_checked(kind: Checked) -> Kind {
        match kind {
            Checked::Text => Kind::Text,
            Checked::Markdown => Kind::Markdown,
            Checked::Json => Kind::Json,
            Checked::JsonComments => Kind::JsonComments,
            Checked::JsonLines => Kind::JsonLines,
            Checked::Toml => Kind::Toml,
            Checked::Yaml => Kind::Yaml,
            Checked::Ini => Kind::Ini,
            Checked::Log => Kind::Log,
            Checked::Shell => Kind::Shell,
            Checked::Diff => Kind::Diff,
            Checked::Html => Kind::Html,
            Checked::Css => Kind::Css,
            Checked::Python => Kind::Python,
            Checked::Rust => Kind::Rust,
        }
    }

    /// The kind as the checks have it.
    #[must_use]
    pub fn checked(self) -> Checked {
        match self {
            Kind::Text => Checked::Text,
            Kind::Markdown => Checked::Markdown,
            Kind::Json => Checked::Json,
            Kind::JsonComments => Checked::JsonComments,
            Kind::JsonLines => Checked::JsonLines,
            Kind::Toml => Checked::Toml,
            Kind::Yaml => Checked::Yaml,
            Kind::Ini => Checked::Ini,
            Kind::Log => Checked::Log,
            Kind::Shell => Checked::Shell,
            Kind::Diff => Checked::Diff,
            Kind::Html => Checked::Html,
            Kind::Css => Checked::Css,
            Kind::Python => Checked::Python,
            Kind::Rust => Checked::Rust,
        }
    }

    /// The language whose colors it has. Plain text has none.
    #[must_use]
    pub fn language(self) -> Option<Language> {
        Some(match self {
            Kind::Text => return None,
            Kind::Markdown => Language::Markdown,
            Kind::Json => Language::Json,
            Kind::JsonComments => Language::JsonWithComments,
            Kind::JsonLines => Language::JsonLines,
            Kind::Toml => Language::Toml,
            Kind::Yaml => Language::Yaml,
            Kind::Ini => Language::Ini,
            Kind::Log => Language::Log,
            Kind::Shell => Language::Shell,
            Kind::Diff => Language::Diff,
            Kind::Html => Language::Html,
            Kind::Css => Language::Css,
            Kind::Python => Language::Python,
            Kind::Rust => Language::Rust,
        })
    }

    /// Whether it is read as a letter is: text and Markdown, whose lines
    /// wrap and have no numbers unless the person says otherwise.
    #[must_use]
    pub fn is_prose(self) -> bool {
        matches!(self, Kind::Text | Kind::Markdown)
    }

    /// Whether the checks have more to say of it than what holds for every
    /// text.
    #[must_use]
    pub fn has_checks(self) -> bool {
        self.is_data() || matches!(self, Kind::JsonLines | Kind::Ini)
    }

    /// Whether its settings can be held to a schema.
    #[must_use]
    pub fn is_data(self) -> bool {
        matches!(self, Kind::Json | Kind::JsonComments | Kind::Toml | Kind::Yaml)
    }

    /// Whether it can be tidied up.
    #[must_use]
    pub fn tidies(self) -> bool {
        self.is_json() || self == Kind::Toml
    }

    /// Whether it is JSON that fits on one line.
    #[must_use]
    pub fn is_json(self) -> bool {
        matches!(self, Kind::Json | Kind::JsonComments)
    }

    /// The level of indentation of a file that has none yet.
    #[must_use]
    pub fn indent(self) -> Indent {
        match self {
            Kind::Json | Kind::JsonComments | Kind::JsonLines | Kind::Yaml => Indent::Spaces(2),
            _ => Indent::Spaces(4),
        }
    }

    /// The brackets and quotes that close by themselves. Text and Markdown
    /// have none, where an apostrophe is a letter.
    #[must_use]
    pub fn pairs(self) -> &'static [(char, char)] {
        match self {
            Kind::Json | Kind::JsonComments | Kind::JsonLines => {
                &[('{', '}'), ('[', ']'), ('"', '"')]
            }
            Kind::Toml | Kind::Yaml | Kind::Shell | Kind::Python => {
                &[('{', '}'), ('[', ']'), ('(', ')'), ('"', '"'), ('\'', '\'')]
            }
            Kind::Css | Kind::Rust => &[('{', '}'), ('[', ']'), ('(', ')'), ('"', '"')],
            Kind::Text | Kind::Markdown | Kind::Ini | Kind::Log | Kind::Diff | Kind::Html => &[],
        }
    }

    /// How a comment is written in it. Without either it has none.
    #[must_use]
    pub fn comments(self) -> Comments {
        match self {
            Kind::JsonComments | Kind::Rust => (Some("//"), Some(("/*", "*/"))),
            Kind::Toml | Kind::Yaml | Kind::Shell | Kind::Python | Kind::Ini => (Some("#"), None),
            Kind::Css => (None, Some(("/*", "*/"))),
            Kind::Html | Kind::Markdown => (None, Some(("<!--", "-->"))),
            Kind::Text | Kind::Json | Kind::JsonLines | Kind::Log | Kind::Diff => (None, None),
        }
    }

    /// The kind whose [`key`](Kind::key) is `key`.
    #[must_use]
    pub fn of_key(key: &str) -> Option<Kind> {
        USUAL.into_iter().chain(OTHERS).find(|kind| kind.key() == key)
    }

    /// The name of the kind in the files the editor keeps, which never
    /// changes.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Markdown => "markdown",
            Kind::Json => "json",
            Kind::JsonComments => "json-comments",
            Kind::JsonLines => "json-lines",
            Kind::Toml => "toml",
            Kind::Yaml => "yaml",
            Kind::Ini => "ini",
            Kind::Log => "log",
            Kind::Shell => "shell",
            Kind::Diff => "diff",
            Kind::Html => "html",
            Kind::Css => "css",
            Kind::Python => "python",
            Kind::Rust => "rust",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, OTHERS, USUAL};

    #[test]
    fn a_file_is_what_its_name_and_then_its_first_line_say() {
        assert_eq!(Kind::of("web.toml", ""), Kind::Toml);
        assert_eq!(Kind::of("web.log.2", ""), Kind::Log);
        assert_eq!(Kind::of("backup", "#!/system/commands/bash"), Kind::Shell);
        assert_eq!(Kind::of("Groceries", "Milk"), Kind::Text);
    }

    #[test]
    fn each_kind_is_in_the_menu_once_and_is_known_to_the_checks_by_the_same_name() {
        for kind in USUAL.into_iter().chain(OTHERS) {
            let times = USUAL.iter().chain(&OTHERS).filter(|other| **other == kind).count();
            assert_eq!(times, 1, "{kind:?}");
            assert_eq!(format!("{kind:?}"), format!("{:?}", kind.checked()));
        }
        assert_eq!(USUAL.len() + OTHERS.len(), 15);
    }
}
