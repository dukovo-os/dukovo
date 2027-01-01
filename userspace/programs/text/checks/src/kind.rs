// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What kind of text a file holds, told by its name and then by its first
//! line. The kind picks the checks, the colors and whether the file can be
//! tidied.

/// The kinds the Text editor knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Plain text, and every file that is nothing more particular.
    Text,
    /// Markdown.
    Markdown,
    /// JSON as RFC 8259 has it.
    Json,
    /// JSON that may hold comments and a comma after the last item.
    JsonComments,
    /// One JSON value on each line.
    JsonLines,
    /// TOML 1.1.
    Toml,
    /// YAML 1.2.
    Yaml,
    /// Sections and `key = value` lines, loosely.
    Ini,
    /// A log, which grows line by line.
    Log,
    /// A shell script.
    Shell,
    /// A unified diff or a patch.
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

/// Names that say the kind whole, before any ending does.
const NAMES: &[(&str, Kind)] = &[
    ("cargo.lock", Kind::Toml),
    ("tsconfig.json", Kind::JsonComments),
    ("jsconfig.json", Kind::JsonComments),
    ("devcontainer.json", Kind::JsonComments),
    (".editorconfig", Kind::Ini),
    (".gitconfig", Kind::Ini),
    ("syslog", Kind::Log),
    (".bashrc", Kind::Shell),
    (".bash_profile", Kind::Shell),
    (".bash_logout", Kind::Shell),
    (".profile", Kind::Shell),
    (".zshrc", Kind::Shell),
    (".zprofile", Kind::Shell),
];

/// Endings, without their dot.
const ENDINGS: &[(&str, Kind)] = &[
    ("txt", Kind::Text),
    ("md", Kind::Markdown),
    ("markdown", Kind::Markdown),
    ("json", Kind::Json),
    ("jsonc", Kind::JsonComments),
    ("jsonl", Kind::JsonLines),
    ("ndjson", Kind::JsonLines),
    ("toml", Kind::Toml),
    ("yaml", Kind::Yaml),
    ("yml", Kind::Yaml),
    ("ini", Kind::Ini),
    ("cfg", Kind::Ini),
    ("desktop", Kind::Ini),
    ("log", Kind::Log),
    ("sh", Kind::Shell),
    ("bash", Kind::Shell),
    ("zsh", Kind::Shell),
    ("diff", Kind::Diff),
    ("patch", Kind::Diff),
    ("html", Kind::Html),
    ("htm", Kind::Html),
    ("css", Kind::Css),
    ("py", Kind::Python),
    ("rs", Kind::Rust),
];

impl Kind {
    /// The kind of the file called `name` (the name alone, no folders)
    /// whose text starts with `first_line`.
    pub fn of(name: &str, first_line: &str) -> Kind {
        Kind::of_name(name).unwrap_or_else(|| Kind::of_first_line(first_line))
    }

    fn of_name(name: &str) -> Option<Kind> {
        let mut name = name.to_ascii_lowercase();
        if let Some((_, kind)) = NAMES.iter().find(|(known, _)| *known == name) {
            return Some(*kind);
        }
        // A log that was rotated keeps its kind: `web.log.2` is a log.
        while let Some((rest, number)) = name.rsplit_once('.') {
            if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                break;
            }
            name.truncate(rest.len());
        }
        if name == "syslog" {
            return Some(Kind::Log);
        }
        let (_, ending) = name.rsplit_once('.')?;
        ENDINGS.iter().find(|(known, _)| *known == ending).map(|(_, kind)| *kind)
    }

    fn of_first_line(line: &str) -> Kind {
        let line = line.trim_start_matches('\u{feff}').trim_end();
        if let Some(command) = line.strip_prefix("#!") {
            return Kind::of_interpreter(command);
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
            Kind::Html
        } else if line.starts_with("diff --git ") || line.starts_with("--- a/") {
            Kind::Diff
        } else if line.starts_with("%YAML") || line == "---" {
            Kind::Yaml
        } else if line == "{" || line.starts_with("{\"") || line == "[" {
            Kind::Json
        } else {
            Kind::Text
        }
    }

    /// The kind of a script whose first line is `#!` and then `command`.
    fn of_interpreter(command: &str) -> Kind {
        let mut words = command.split_ascii_whitespace();
        let mut program = words.next().unwrap_or("");
        if program.ends_with("/env") {
            program = words.find(|word| !word.starts_with('-')).unwrap_or("");
        }
        let program = program.rsplit('/').next().unwrap_or("");
        match program {
            "sh" | "bash" | "dash" | "zsh" | "nukesh" => Kind::Shell,
            _ if program.starts_with("python") => Kind::Python,
            _ => Kind::Text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_the_kind_before_the_first_line_does() {
        assert_eq!(Kind::of("a.toml", "#!/bin/sh"), Kind::Toml);
        assert_eq!(Kind::of("README.MD", ""), Kind::Markdown);
        assert_eq!(Kind::of("tsconfig.json", "{"), Kind::JsonComments);
        assert_eq!(Kind::of("web.log.2", ""), Kind::Log);
        assert_eq!(Kind::of("syslog.1", ""), Kind::Log);
        assert_eq!(Kind::of(".bashrc", ""), Kind::Shell);
        assert_eq!(Kind::of("notes.txt", "#!/bin/sh"), Kind::Text);
    }

    #[test]
    fn a_first_line_says_the_kind_of_a_file_without_an_ending() {
        assert_eq!(Kind::of("run", "#!/bin/sh -e"), Kind::Shell);
        assert_eq!(Kind::of("run", "#!/usr/bin/env -S python3 -I"), Kind::Python);
        assert_eq!(Kind::of("run", "#!/usr/bin/perl"), Kind::Text);
        assert_eq!(Kind::of("page", "<!DOCTYPE HTML>"), Kind::Html);
        assert_eq!(Kind::of("change", "diff --git a/x b/x"), Kind::Diff);
        assert_eq!(Kind::of("conf", "{"), Kind::Json);
        assert_eq!(Kind::of("sshd_config", "# This is sshd's file."), Kind::Text);
    }
}
