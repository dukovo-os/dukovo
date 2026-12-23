// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's project: what `dukovo new` writes and what `dukovo init` adds to
//! one that exists (dukovo(1)).
//!
//! [`templates`] holds the text of every file, [`new`] writes a project in a
//! folder of its own and [`init`] makes one of a Cargo package. This module
//! holds what the two share: the kinds of project, the rules of its names,
//! and the files of an editor and of GitHub.
//!
//! A project that does not build or pass its test as written is a fault of
//! the templates: the tests of `userspace/programs/sdk/samples` and of each
//! template's source say where.

pub mod init;
pub mod new;
mod templates;

use std::fs;
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};
use serde_json::json;

use crate::cli::{Flag, Given, flag};

/// The options that say the same to `new` and `init`.
const KIND: Flag = flag("kind", Some("KIND"), "app, command, service or files");
const EDITOR: Flag = flag("editor", Some("EDITOR"), "add the tasks of an editor: code or zed");
const GITHUB: Flag = flag("github", None, "add the workflow that tests it on GitHub");
const ID: Flag = flag("id", Some("ID"), "its ID, such as org.example.notes");
const SDK: Flag = flag("sdk", Some("NUMBER"), "the SDK it is built with, such as 1.0");

/// The publisher part of an ID until the person has one.
const ID_PREFIX: &str = "org.example";

/// The longest name: the last part of an ID holds no more.
const LONGEST_NAME: usize = 63;

/// What a name cannot be, besides a keyword of Rust's: a package of Cargo's
/// own or of Rust's, the crate an app depends on, or a device of Windows.
const TAKEN_NAMES: &[&str] = &[
    "alloc",
    "aux",
    "build",
    "com1",
    "com2",
    "com3",
    "com4",
    "com5",
    "com6",
    "com7",
    "com8",
    "com9",
    "con",
    "core",
    "deps",
    "dukui",
    "examples",
    "incremental",
    "lpt1",
    "lpt2",
    "lpt3",
    "lpt4",
    "lpt5",
    "lpt6",
    "lpt7",
    "lpt8",
    "lpt9",
    "nul",
    "prn",
    "proc-macro",
    "std",
    "test",
];

/// Rust's keywords, the reserved ones among them.
const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// What a project is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// An app with a window.
    #[default]
    App,
    /// A program for the terminal.
    Command,
    /// A program that runs by itself and answers others.
    Service,
    /// Files for others to use, with no program.
    Files,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::App, Kind::Command, Kind::Service, Kind::Files];

    /// The word `--kind` takes and `bundle.toml` holds.
    pub const fn name(self) -> &'static str {
        match self {
            Kind::App => "app",
            Kind::Command => "command",
            Kind::Service => "service",
            Kind::Files => "files",
        }
    }

    /// The kind `word` names.
    pub fn named(word: &str) -> Result<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.name() == word).ok_or_else(|| {
            Error::new(format!("there is no kind of project `{word}`"))
                .hint("A project is an app, a command, a service or files.")
        })
    }

    /// Whether it has a program, and so a `Cargo.toml` and a toolchain.
    pub const fn has_program(self) -> bool {
        !matches!(self, Kind::Files)
    }
}

/// An editor that gets tasks to run and test the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editor {
    /// Visual Studio Code.
    Code,
    /// Zed.
    Zed,
}

impl Editor {
    fn named(word: &str) -> Result<Editor> {
        match word {
            "code" => Ok(Editor::Code),
            "zed" => Ok(Editor::Zed),
            _ => Err(Error::new(format!("there is no editor `{word}`"))
                .hint("`--editor code` is Visual Studio Code, and `--editor zed` is Zed.")),
        }
    }
}

/// The files a project is given besides its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Extras {
    /// Whose tasks, if anyone's.
    pub editor: Option<Editor>,
    /// Whether GitHub tests it.
    pub github: bool,
}

impl Extras {
    /// As `--editor` and `--github` say.
    pub fn given(given: &Given) -> Result<Extras> {
        let editor = given.value(EDITOR.name).map(Editor::named).transpose()?;
        Ok(Extras { editor, github: given.has(GITHUB.name) })
    }

    /// The files for a project of `kind`, each with its path in it.
    pub fn files(self, kind: Kind) -> Vec<(String, String)> {
        let mut files = Vec::new();
        let tasks: &[&str] =
            if kind.has_program() { &["dukovo run", "dukovo test"] } else { &["dukovo pack"] };
        match self.editor {
            Some(Editor::Code) => {
                let tasks: Vec<_> = tasks
                    .iter()
                    .map(|line| {
                        json!({
                            "label": line, "type": "shell", "command": line,
                            "problemMatcher": ["$rustc"],
                        })
                    })
                    .collect();
                let tasks = json!({ "version": "2.0.0", "tasks": tasks });
                files.push((".vscode/tasks.json".to_string(), pretty(&tasks)));
                let extensions: &[&str] = if kind.has_program() {
                    &["rust-lang.rust-analyzer", "tamasfe.even-better-toml"]
                } else {
                    &["tamasfe.even-better-toml"]
                };
                let extensions = json!({ "recommendations": extensions });
                files.push((".vscode/extensions.json".to_string(), pretty(&extensions)));
            }
            Some(Editor::Zed) => {
                let tasks: Vec<_> =
                    tasks.iter().map(|line| json!({ "label": line, "command": line })).collect();
                files.push((".zed/tasks.json".to_string(), pretty(&json!(tasks))));
            }
            None => {}
        }
        if self.github {
            files.extend(templates::github(kind));
        }
        files
    }
}

/// `value` as a file of JSON a person reads.
fn pretty(value: &serde_json::Value) -> String {
    format!("{value:#}\n")
}

/// Whether `name` can name a project: the last part of an app's ID and a
/// Cargo package's name.
pub fn check_name(name: &str) -> Result<()> {
    let why = if name.is_empty() {
        "it is empty".to_string()
    } else if name.len() > LONGEST_NAME {
        format!("it is longer than {LONGEST_NAME} characters")
    } else if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        "it does not start with a lowercase letter".to_string()
    } else if let Some(bad) =
        name.chars().find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-'))
    {
        format!("it has `{}`", bad.escape_debug())
    } else if name.ends_with('-') || name.contains("--") {
        "it has a hyphen at its end or two in a row".to_string()
    } else if TAKEN_NAMES.contains(&name) || KEYWORDS.contains(&name) {
        "Cargo, Rust or Windows has a use of its own for it".to_string()
    } else {
        return Ok(());
    };
    Err(Error::new(format!("`{}` cannot name a project: {why}", name.escape_debug())).hint(
        "A name is lowercase letters, digits and single hyphens, and starts with a letter:\n\
             `notes`, `my-notes`.",
    ))
}

/// The ID of the project `name`: what `--id` says, checked by the manifest's
/// own rules, or one under `org.example`.
pub fn id_of(name: &str, given: Option<&str>) -> Result<String> {
    let id = given.map_or_else(|| format!("{ID_PREFIX}.{name}"), ToString::to_string);
    manifest::bundle::check_id(&id)
        .map_err(|why| Error::new(why).hint("An ID is given with `--id org.example.notes`."))?;
    Ok(id)
}

/// The SDK's number: what `--sdk` says, or that of this release of
/// `dukovo`, its version's first two numbers.
pub fn sdk_number(given: Option<&str>) -> Result<String> {
    let Some(number) = given else {
        let mut parts = env!("CARGO_PKG_VERSION").split('.');
        let (major, minor) = (parts.next(), parts.next());
        return Ok(format!("{}.{}", major.unwrap_or_default(), minor.unwrap_or_default()));
    };
    let is_number = |part: &str| {
        (1..=3).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    match number.split_once('.') {
        Some((major, minor)) if is_number(major) && is_number(minor) => Ok(number.to_string()),
        _ => Err(Error::new(format!("`{}` is no number of an SDK", number.escape_debug()))
            .hint("An SDK's number is that of its Dukovo, such as 1.0.")),
    }
}

/// The name as people read it: each word between hyphens capitalized, as
/// `my-notes` is `My Notes`.
pub fn title(name: &str) -> String {
    let words: Vec<String> = name
        .split(['-', '_'])
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + letters.as_str()
            })
        })
        .collect();
    words.join(" ")
}

/// The `short_name` an app with the ID `id` needs in `bundle.toml`: an app's
/// actions are named by its ID's last part, which must be letters and digits
/// alone, so one with a hyphen says another.
pub fn short_name(id: &str) -> Option<String> {
    let last = id.rsplit('.').next().unwrap_or(id);
    let plain: String = last.chars().filter(char::is_ascii_alphanumeric).take(32).collect();
    (plain != last).then_some(plain)
}

/// Where the file `relative`, with `/` between its parts, is below `folder`.
fn below(folder: &Path, relative: &str) -> PathBuf {
    relative.split('/').fold(folder.to_path_buf(), |path, part| path.join(part))
}

/// Writes `text` to the file `relative` below `folder`, making its folders.
fn write_file(folder: &Path, relative: &str, text: &str) -> Result<()> {
    let path = below(folder, relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context(|| format!("making {}", parent.display()))?;
    }
    fs::write(&path, text).context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A new, empty folder for the test `name`.
    pub fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("dukovo-project-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Every file and folder below `folder`, by its path with `/`, sorted.
    pub fn listing(folder: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut pending = vec![(folder.to_path_buf(), String::new())];
        while let Some((here, prefix)) = pending.pop() {
            for entry in fs::read_dir(&here).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.path().is_dir() {
                    pending.push((entry.path(), format!("{name}/")));
                    found.push(format!("{name}/"));
                } else {
                    found.push(name);
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_name_is_the_last_part_of_an_id_and_a_package_name() {
        for name in ["notes", "a", "my-notes-2", &"a".repeat(63)] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        let long = "a".repeat(64);
        for name in [
            "", "Notes", "1st", "-a", "a-", "a--b", "a_b", "a.b", "a b", "a/b", "..", "ä", "dukui",
            "test", "std", "con", "fn", "async", &long,
        ] {
            let why = check_name(name).unwrap_err();
            assert!(why.message.contains("cannot name a project"), "{name}: {why}");
            assert!(why.hint.is_some(), "{name}");
        }
    }

    #[test]
    fn an_id_follows_the_manifests_rules() {
        assert_eq!(id_of("notes", None).unwrap(), "org.example.notes");
        assert_eq!(id_of("notes", Some("net.ada.notes")).unwrap(), "net.ada.notes");
        for id in ["notes", "org.Example.notes", "org..notes", "org.example.-a", "org.exa mple"] {
            assert!(id_of("notes", Some(id)).unwrap_err().message.contains("reverse DNS"), "{id}");
        }
        assert!(id_of(&"a".repeat(63), None).is_ok());
    }

    #[test]
    fn the_sdk_is_this_releases_unless_another_is_named() {
        let release = env!("CARGO_PKG_VERSION");
        assert!(release.starts_with(&format!("{}.", sdk_number(None).unwrap())));
        assert_eq!(sdk_number(Some("1.1")).unwrap(), "1.1");
        for wrong in ["1", "1.", ".1", "1.1.0", "one.two", "1.1-beta", "1234.0", "../1.0"] {
            assert!(sdk_number(Some(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn titles_and_short_names_come_from_the_name() {
        assert_eq!(title("my-notes-2"), "My Notes 2");
        assert_eq!(title("the_app"), "The App");
        assert_eq!(short_name("org.example.notes"), None);
        assert_eq!(short_name("org.example.my-notes-2").as_deref(), Some("mynotes2"));
        let long = format!("org.example.{}-b", "a".repeat(40));
        assert_eq!(short_name(&long).map(|name| name.len()), Some(32));
    }

    #[test]
    fn an_editor_gets_tasks_to_run_and_test() {
        let code = Extras { editor: Some(Editor::Code), github: false }.files(Kind::App);
        assert_eq!(code[0].0, ".vscode/tasks.json");
        assert_eq!(code[1].0, ".vscode/extensions.json");
        let tasks: serde_json::Value = serde_json::from_str(&code[0].1).unwrap();
        assert_eq!(tasks["tasks"][0]["command"], "dukovo run");
        assert_eq!(tasks["tasks"][1]["command"], "dukovo test");
        let zed = Extras { editor: Some(Editor::Zed), github: false }.files(Kind::Files);
        assert_eq!(zed[0].0, ".zed/tasks.json");
        assert!(zed[0].1.contains("dukovo pack") && !zed[0].1.contains("dukovo test"));
        assert!(Extras::default().files(Kind::App).is_empty());
    }
}
