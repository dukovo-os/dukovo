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
use std::io::Write;
use std::path::{Path, PathBuf};

use app_build::bundle::sdk_of_this_release;
use app_build::system_commands;
use app_build::{Context, Error, Result};
use sdk_index::Number;
use serde_json::json;

use crate::cli::{Flag, Given, flag};

/// The options that say the same to `new` and `init`.
const KIND: Flag = flag("kind", Some("KIND"), "app, tool, game, command, service or files");
const EDITOR: Flag = flag("editor", Some("EDITOR"), "add the tasks of an editor: code or zed");
const GITHUB: Flag = flag("github", None, "add the workflow that tests and publishes it on GitHub");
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
    /// An app with a list of pages: a chart, a table, settings and help.
    Tool,
    /// A game in a window, which to the system is an app.
    Game,
    /// A program for the terminal.
    Command,
    /// A program that runs by itself and answers others.
    Service,
    /// Files for others to use, with no program.
    Files,
}

impl Kind {
    const ALL: [Kind; 6] =
        [Kind::App, Kind::Tool, Kind::Game, Kind::Command, Kind::Service, Kind::Files];

    /// The word `--kind` takes. `bundle.toml` holds it too, but for those of
    /// a tool and a game, which to the system are apps.
    pub const fn name(self) -> &'static str {
        match self {
            Kind::App => "app",
            Kind::Tool => "tool",
            Kind::Game => "game",
            Kind::Command => "command",
            Kind::Service => "service",
            Kind::Files => "files",
        }
    }

    /// The kind `word` names.
    pub fn named(word: &str) -> Result<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.name() == word).ok_or_else(|| {
            Error::new(format!("there is no kind of project `{word}`"))
                .hint("A project is an app, a tool, a game, a command, a service or files.")
        })
    }

    /// What a new one is, in a line.
    const fn what(self) -> &'static str {
        match self {
            Kind::App => "A window with buttons, shortcuts, previews and a test. The default.",
            Kind::Tool => {
                "A window with pages beside a list: a chart, a table, settings, help and commands \
                 for AI clients."
            }
            Kind::Game => "A game in a window: comets to shoot down, with its rules tested.",
            Kind::Command => "A program for the terminal.",
            Kind::Service => "A program that runs in the background, here one that answers HTTP.",
            Kind::Files => "Fonts, pictures or other files for people and apps, with no program.",
        }
    }

    /// Whether it has a program, and so a `Cargo.toml` and a toolchain.
    pub const fn has_program(self) -> bool {
        !matches!(self, Kind::Files)
    }

    /// Whether it is a whole program to begin with, which `init` cannot give
    /// a project that has its own.
    const fn is_written_by_new_alone(self) -> bool {
        matches!(self, Kind::Tool | Kind::Game)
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

    /// Refuses the workflow for a project that begins below the top of its
    /// repository, as `is_below` says: GitHub reads those at the top alone.
    fn check_github(self, is_below: bool) -> Result<()> {
        if !(self.github && is_below) {
            return Ok(());
        }
        Err(Error::new("--github is for an app that is at the top of its repository").hint(
            "Leave it out. In a workflow of the repository, `folder:` names the app's folder:\n\
             https://github.com/dukovo-os/setup-dukovo",
        ))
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
    let Some(why) = wrong_with(name) else { return Ok(()) };
    let hint = match fitting_name(name) {
        Some(name) => format!(
            "Type `dukovo new {name}`. What people see it called is `name` in its bundle.toml."
        ),
        None => "A name is lowercase letters, digits and single hyphens, and starts with a \
                 letter:\n`notes`, `my-notes`. What people see it called, in any script, is \
                 `name` in its\nbundle.toml."
            .to_string(),
    };
    let shown: String = name.chars().take(LONGEST_NAME + 1).collect();
    Err(Error::new(format!("`{}` cannot name a project: {why}", shown.escape_debug())).hint(hint))
}

/// Why `name` cannot name a project, or nothing when it can.
fn wrong_with(name: &str) -> Option<String> {
    Some(if name.is_empty() {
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
        return None;
    })
}

/// The name nearest to `name` that can name a project: `my-app` of
/// `My App`. There is none of one in another script, whose letters would
/// be lost, nor of one that says something else, such as a path.
fn fitting_name(name: &str) -> Option<String> {
    let joins = |c: char| matches!(c, ' ' | '_' | '-');
    if name.len() > LONGEST_NAME || !name.chars().all(|c| c.is_ascii_alphanumeric() || joins(c)) {
        return None;
    }
    let words: Vec<&str> = name.split(joins).filter(|word| !word.is_empty()).collect();
    let near = words.join("-").to_ascii_lowercase();
    let mine = format!("my-{near}");
    [near, mine].into_iter().find(|near| wrong_with(near).is_none())
}

/// The ID of the project `name`: what `--id` says, checked by the manifest's
/// own rules, or one under `org.example`.
pub fn id_of(name: &str, given: Option<&str>) -> Result<String> {
    let id = given.map_or_else(|| format!("{ID_PREFIX}.{name}"), ToString::to_string);
    manifest::bundle::check_id(&id)
        .map_err(|why| Error::new(why).hint("An ID is given with `--id org.example.notes`."))?;
    Ok(id)
}

/// Refuses the ID whose last part, which names the app's command, is one of
/// the system's own commands: a Dukovo would not install the app.
pub fn free_command(id: &str) -> Result<()> {
    let last = id.rsplit('.').next().unwrap_or(id);
    if system_commands::has(last) {
        return Err(Error::new(format!("the command `{last}` is one of the system's own"))
            .hint("Give the project another name, or another last part with `--id`."));
    }
    Ok(())
}

/// The SDK's number: what `--sdk` says, or that of this release of
/// `dukovo`.
pub fn sdk_number(given: Option<&str>) -> Result<String> {
    let Some(number) = given else { return Ok(sdk_of_this_release()) };
    let number: Number = number.parse().map_err(|_| {
        Error::new(format!("`{}` is no number of an SDK", number.escape_debug()))
            .hint("It is that of its Dukovo, such as 1.0, or 1.1-beta.1 for a beta.")
    })?;
    Ok(number.to_string())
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

/// Writes `contents` to the file `relative` below `folder`, which is not there,
/// making its folders.
///
/// # Errors
///
/// If something is there, be it a link that leads nowhere, or it cannot be
/// written.
fn write_file(folder: &Path, relative: &str, contents: impl AsRef<[u8]>) -> Result<()> {
    let path = below(folder, relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context(|| format!("making {}", parent.display()))?;
    }
    fs::File::create_new(&path)
        .and_then(|mut file| file.write_all(contents.as_ref()))
        .context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Env;
    use crate::home::Home;
    use crate::say::{Form, Say};

    /// What a command typed in `here` has around it, which asks nothing.
    pub fn env(here: &Path) -> Env {
        Env {
            say: Say::new(Form::Quiet, true),
            home: Home::in_folder(&here.join("home")),
            here: here.to_path_buf(),
            package: None,
            confined: None,
        }
    }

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
    fn a_name_that_almost_fits_gets_the_one_that_does() {
        for (name, near) in [
            ("My App", Some("my-app")),
            ("my_notes", Some("my-notes")),
            ("a--b-", Some("a-b")),
            ("2048", Some("my-2048")),
            ("test", Some("my-test")),
            ("../notes", None),
            ("\u{417}\u{430}\u{43c}\u{435}\u{442}\u{43a}\u{438}", None),
            ("caf\u{e9}", None),
            ("", None),
        ] {
            assert_eq!(fitting_name(name).as_deref(), near, "{name}");
        }
        let hint = check_name("My App").unwrap_err().hint.unwrap();
        assert!(hint.starts_with("Type `dukovo new my-app`."), "{hint}");
        let hint = check_name("caf\u{e9}").unwrap_err().hint.unwrap();
        assert!(hint.contains("in any script"), "{hint}");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_never_written_through_a_link() {
        let folder = scratch("link");
        std::os::unix::fs::symlink(folder.join("elsewhere"), folder.join("bundle.toml")).unwrap();
        let done = write_file(&folder, "bundle.toml", "id");
        let left = folder.join("elsewhere").exists();
        let _ = fs::remove_dir_all(&folder);
        assert!(done.is_err() && !left);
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
        assert_eq!(sdk_number(Some("1.2-beta.1")).unwrap(), "1.2-beta.1", "`sdk use beta`");
        for wrong in ["1", "1.", ".1", "1.1.0", "one.two", "1.1-beta", "12345.0", "../1.0"] {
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
