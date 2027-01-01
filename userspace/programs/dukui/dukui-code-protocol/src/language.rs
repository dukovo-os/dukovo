// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The languages that the system reads, and how a file's is known.

/// A language that code-parser(8) reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[repr(u8)]
pub enum Language {
    /// Markdown.
    Markdown = 1,
    /// JSON.
    Json = 2,
    /// JSON with comments.
    JsonWithComments = 3,
    /// A value of JSON on each line.
    JsonLines = 4,
    /// TOML.
    Toml = 5,
    /// YAML.
    Yaml = 6,
    /// Settings in sections, `key = value`.
    Ini = 7,
    /// What a program wrote down as it ran.
    Log = 8,
    /// A script for the shell.
    Shell = 9,
    /// A list of changes.
    Diff = 10,
    /// HTML.
    Html = 11,
    /// CSS.
    Css = 12,
    /// Python.
    Python = 13,
    /// Rust.
    Rust = 14,
}

/// A language, its names, the first of which is its own, and the ends of
/// its files' names, in small letters.
type Row = (Language, &'static [&'static str], &'static [&'static str]);

const TABLE: &[Row] = &[
    (Language::Markdown, &["markdown", "md"], &["md", "markdown", "mdown", "mkd"]),
    (Language::Json, &["json"], &["json", "webmanifest", "geojson", "ipynb"]),
    (Language::JsonWithComments, &["jsonc"], &["jsonc"]),
    (Language::JsonLines, &["jsonl", "ndjson"], &["jsonl", "ndjson"]),
    (Language::Toml, &["toml"], &["toml"]),
    (Language::Yaml, &["yaml", "yml"], &["yaml", "yml"]),
    (
        Language::Ini,
        &["ini", "desktop"],
        &["ini", "cfg", "desktop", "service", "timer", "socket", "mount", "properties"],
    ),
    (Language::Log, &["log"], &["log"]),
    (Language::Shell, &["shell", "sh", "bash"], &["sh", "bash", "ksh", "zsh"]),
    (Language::Diff, &["diff", "patch"], &["diff", "patch"]),
    (Language::Html, &["html", "htm"], &["html", "htm", "xhtml"]),
    (Language::Css, &["css"], &["css"]),
    (Language::Python, &["python", "py"], &["py", "pyi", "pyw"]),
    (Language::Rust, &["rust", "rs"], &["rs"]),
];

/// Files that are known by their whole name.
const FILES: &[(&str, Language)] = &[
    (".bashrc", Language::Shell),
    (".editorconfig", Language::Ini),
    (".gitconfig", Language::Ini),
    (".gitmodules", Language::Ini),
    (".profile", Language::Shell),
    ("Cargo.lock", Language::Toml),
    ("syslog", Language::Log),
];

/// Words in the first line of a script, after `#!`, with whose language they
/// name.
const SHELLS: &[&str] = &["sh", "bash", "dash", "ksh", "zsh", "nukesh"];

impl Language {
    /// Each of them, in the order of their numbers.
    pub const ALL: &[Language] = &[
        Language::Markdown,
        Language::Json,
        Language::JsonWithComments,
        Language::JsonLines,
        Language::Toml,
        Language::Yaml,
        Language::Ini,
        Language::Log,
        Language::Shell,
        Language::Diff,
        Language::Html,
        Language::Css,
        Language::Python,
        Language::Rust,
    ];

    /// The language of the file `name`, by its name or else by its
    /// `first_line`; none when no grammar claims it, and it shows as plain
    /// text. Only the last part of a path counts.
    ///
    /// ```
    /// use dukui_code_protocol::Language;
    ///
    /// assert_eq!(Language::for_file("notes.md", ""), Some(Language::Markdown));
    /// assert_eq!(Language::for_file("start", "#!/bin/sh"), Some(Language::Shell));
    /// assert_eq!(Language::for_file("plan.txt", "Dear Ada,"), None);
    /// ```
    #[must_use]
    pub fn for_file(name: &str, first_line: &str) -> Option<Language> {
        let name = name.rsplit('/').next().unwrap_or(name);
        if let Some(&(_, language)) = FILES.iter().find(|(file, _)| *file == name) {
            return Some(language);
        }
        // A log that was put aside has a number after its name.
        let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        let end = name.rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase());
        let by_name = end.and_then(|end| {
            TABLE.iter().find(|(_, _, ends)| ends.contains(&end.as_str())).map(|row| row.0)
        });
        by_name.or_else(|| Language::by_first_line(first_line))
    }

    /// The language that a file says it is in.
    fn by_first_line(line: &str) -> Option<Language> {
        let line = line.trim_start_matches('\u{feff}').trim();
        if let Some(command) = line.strip_prefix("#!") {
            let mut words = command.split_whitespace().map(|word| {
                let program = word.rsplit('/').next().unwrap_or(word);
                program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')
            });
            // `/usr/bin/env -S python3` names the program after itself.
            let program = words.find(|word| *word != "env" && !word.starts_with('-'))?;
            return match program {
                "python" => Some(Language::Python),
                shell if SHELLS.contains(&shell) => Some(Language::Shell),
                _ => None,
            };
        }
        let starts = |start: &str| {
            line.get(..start.len()).is_some_and(|first| first.eq_ignore_ascii_case(start))
        };
        if starts("<!doctype html") || starts("<html") {
            Some(Language::Html)
        } else if starts("diff --git ") {
            Some(Language::Diff)
        } else if starts("%yaml ") {
            Some(Language::Yaml)
        } else {
            None
        }
    }

    /// The language with this name, in letters of either size, as a block of
    /// code in Markdown names it: `markdown`, `json`, `rust` or `rs`.
    #[must_use]
    pub fn named(name: &str) -> Option<Language> {
        let is_it = |(_, names, _): &&Row| names.iter().any(|one| one.eq_ignore_ascii_case(name));
        TABLE.iter().find(is_it).map(|row| row.0)
    }

    /// Its own name, which [`Language::named`] knows.
    #[must_use]
    pub fn name(self) -> &'static str {
        // Each has a row.
        TABLE.iter().find(|row| row.0 == self).map_or("", |row| row.1[0])
    }

    pub(crate) fn from_number(number: u8) -> Option<Language> {
        Language::ALL.iter().copied().find(|language| *language as u8 == number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_has_a_name_of_its_own_and_is_found_by_it() {
        assert_eq!(TABLE.len(), Language::ALL.len());
        for &language in Language::ALL {
            assert_eq!(Language::named(language.name()), Some(language), "{language:?}");
            assert_eq!(Language::from_number(language as u8), Some(language));
        }
        assert_eq!(Language::named("RS"), Some(Language::Rust));
        assert_eq!(Language::named("cobol"), None);
        assert_eq!(Language::from_number(0), None);
        assert_eq!(Language::from_number(15), None);
    }

    #[test]
    fn a_files_language_is_known_by_its_name_first() {
        let by_name = |name| Language::for_file(name, "#!/bin/sh");
        for (name, language) in [
            ("README.MD", Language::Markdown),
            ("/etc/x/web.toml", Language::Toml),
            ("Cargo.lock", Language::Toml),
            (".bashrc", Language::Shell),
            ("system.log.2", Language::Log),
            ("a.tar.json", Language::Json),
            ("web.service", Language::Ini),
        ] {
            assert_eq!(by_name(name), Some(language), "{name}");
        }
        assert_eq!(Language::for_file("folder.md/plan", ""), None);
    }

    #[test]
    fn a_file_whose_name_says_nothing_is_known_by_its_first_line() {
        let by_line = |line| Language::for_file("start", line);
        for (line, language) in [
            ("#!/bin/sh -e", Language::Shell),
            ("#! /usr/bin/env -S python3.15 -u", Language::Python),
            ("<!DOCTYPE HTML>", Language::Html),
            ("\u{feff}<html lang=\"de\">", Language::Html),
            ("diff --git a/x b/x", Language::Diff),
            ("%YAML 1.2", Language::Yaml),
        ] {
            assert_eq!(by_line(line), Some(language), "{line}");
        }
        for line in ["", "#!", "#!/usr/bin/env", "#!/usr/bin/perl", "<é", "Dear Ada,"] {
            assert_eq!(by_line(line), None, "{line}");
        }
    }
}
