// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check behind the test `#[derive(Commands)]` generates (section 9.11
//! of the design): a group's file against its [`GroupSchema`], and what
//! the macros cannot check because only this test knows the owner's
//! prefix: the Fluent messages of its sensitive queries and prompts.
//!
//! A failure is a panic with a report that names the file, each line
//! that differs, and `DUKUI_BLESS=1 cargo test`, which writes the file.
//! The environment is read once into [`Environment`], so the tests of
//! this module pass it in and set no process variable.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use fluent_syntax::ast;

use super::keys;
use super::write::{OtherFile, render};
use super::{ArgSchema, FORMAT, GroupSchema, TypeRef};

/// The commands folder, beside `Cargo.toml`.
const FOLDER: &str = "commands";

/// The folder of the app's English messages, beside `Cargo.toml`.
const MESSAGES: &str = "i18n/en-US";

/// The names DukUI keeps for itself, which the runtime and the derives
/// read too.
const RESERVED: &str = include_str!("../../../interface/reserved.toml");

/// What the process's environment says to the check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Environment {
    /// `DUKUI_BLESS=1`, or `DUKUI_COMMANDS=write`, which writes these files
    /// alone and no golden image: write the file from the code.
    pub bless: bool,
    /// `CI` is set (to anything but `false`, `0` or nothing): a missing
    /// file fails as a different one does, instead of being written.
    /// `bless` still writes it.
    pub ci: bool,
}

impl Environment {
    /// The environment of this process.
    #[must_use]
    pub fn of_process() -> Environment {
        Environment {
            bless: std::env::var_os("DUKUI_BLESS").is_some_and(|value| value == "1")
                || std::env::var_os("DUKUI_COMMANDS").is_some_and(|value| value == "write"),
            ci: std::env::var_os("CI").is_some_and(|value| {
                !["", "0", "false"].contains(&value.to_string_lossy().as_ref())
            }),
        }
    }
}

/// Checks `group`'s file under `manifest_dir`, the folder of the app's
/// `Cargo.toml`: the test `#[derive(Commands)]` generates calls it.
///
/// # Panics
///
/// With a report when the file differs from the code, is missing under
/// `CI`, was written by a newer DukUI, names a prefix DukUI keeps, or
/// when the group's owner leaves something undeclared or lacks a Fluent
/// message.
///
/// A group that is `of_a_test` ([`is_of_a_test`]) is no part of the app, so
/// its file is not missed and none is written. One that is there is checked.
pub fn check_group(manifest_dir: &str, group: &GroupSchema, of_a_test: bool) {
    let folder = Path::new(manifest_dir);
    let environment = Environment::of_process();
    let checked = if of_a_test && !file_of(folder, group).exists() {
        verify_group(folder, group)
    } else {
        verify(folder, group, environment)
    };
    if let Err(report) = checked {
        panic!("{report}");
    }
}

/// Whether a group derived in `module` is a test's own: in a module for
/// tests by its name, `tests` or one that ends in `_tests`, or in a crate
/// of the folder `tests`, for which alone Cargo names a folder `for_tests`
/// as it builds it.
#[must_use]
pub fn is_of_a_test(module: &str, for_tests: Option<&str>) -> bool {
    let is_for_tests = |name: &str| {
        name == "test" || name == "tests" || name.ends_with("_test") || name.ends_with("_tests")
    };
    for_tests.is_some() || module.split("::").any(is_for_tests)
}

/// Where the file of `group` is.
fn file_of(manifest_dir: &Path, group: &GroupSchema) -> PathBuf {
    manifest_dir.join(FOLDER).join(format!("{}.toml", group.prefix))
}

fn verify(
    manifest_dir: &Path,
    group: &GroupSchema,
    environment: Environment,
) -> Result<(), String> {
    let folder = manifest_dir.join(FOLDER);
    let path = file_of(manifest_dir, group);
    let name = format!("{FOLDER}/{}.toml", group.prefix);
    let existing = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("{name} could not be read: {error}")),
    };
    if let Some(text) = &existing {
        refuse_newer_format(&name, text)?;
    }
    verify_group(manifest_dir, group)?;
    let expected = render(group, &other_files(&folder, &path));
    match existing {
        Some(text) if text == expected => Ok(()),
        None if !environment.ci => write(&folder, &path, &name, &expected),
        _ if environment.bless => write(&folder, &path, &name, &expected),
        Some(text) => Err(difference(&name, &text, &expected)),
        None => Err(format!(
            "{name} is missing, and a missing file is not written when CI is set.\n{}",
            difference(&name, "", &expected)
        )),
    }
}

/// Checks what is to say of `group` without its file.
fn verify_group(manifest_dir: &Path, group: &GroupSchema) -> Result<(), String> {
    refuse_reserved(&group.prefix)?;
    let mut problems: Vec<String> = group
        .undeclared
        .iter()
        .map(|call| {
            format!(
                "The owner of `{}` offers something it does not declare. Add `{call}` to its \
                 `declare`.",
                group.prefix
            )
        })
        .collect();
    problems.extend(group.types.clashes().map(str::to_owned));
    problems.extend(shared_names(group));
    problems.extend(key_problems(group));
    problems.extend(fluent_problems(manifest_dir, group));
    if problems.is_empty() { Ok(()) } else { Err(problems.join("\n")) }
}

/// A command and a query, or a query and a prompt, of one name: a client
/// reaches each by `<prefix>.<name>`, so two of one name would be one tool.
fn shared_names(group: &GroupSchema) -> Vec<String> {
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    let mut problems = Vec::new();
    let named = group
        .commands
        .iter()
        .filter(|command| !command.internal)
        .map(|command| (command.name.as_str(), "command"))
        .chain(group.queries.iter().map(|query| (query.name.as_str(), "query")))
        .chain(group.prompts.iter().map(|prompt| (prompt.name.as_str(), "prompt")));
    for (name, kind) in named {
        if let Some(earlier) = seen.insert(name, kind) {
            problems.push(format!(
                "`{}.{name}` is both a {earlier} and a {kind}, and a client reaches each by that \
                 ID. Give one another name with `id = \"..\"`.",
                group.prefix
            ));
        }
    }
    problems
}

/// The shortcuts and controller buttons of `group`'s commands that the
/// derive would refuse, for a group written by hand or by a language's
/// own tool that never met the derive.
fn key_problems(group: &GroupSchema) -> Vec<String> {
    let mut problems = Vec::new();
    for command in &group.commands {
        let id = format!("{}.{}", group.prefix, command.name);
        let ordinary = command.shortcuts.iter().chain(command.binds.iter().map(|bind| &bind.keys));
        for written in ordinary {
            if let Err(why) = super::shortcut::parse_sequence(written) {
                problems.push(format!("`{id}`: {why}"));
            }
        }
        if let Some(written) = &command.global_shortcut
            && let Err(why) = keys::global_shortcut(written)
        {
            problems.push(format!("`{id}`: {why}"));
        }
        for written in &command.gamepad {
            if let Err(why) = keys::gamepad(written) {
                problems.push(format!("`{id}`: {why}"));
            }
        }
    }
    problems
}

/// Writes `text` to a file beside `path` and renames it over `path`, so a
/// test that reads the folder at the same time sees the old file or the
/// new one, never half of one.
fn write(folder: &Path, path: &Path, name: &str, text: &str) -> Result<(), String> {
    let partial = path.with_extension(format!("toml.{}.partial", std::process::id()));
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(&partial, text))
        .and_then(|()| fs::rename(&partial, path))
        .map_err(|error| {
            let _ = fs::remove_file(&partial);
            format!("{name} could not be written: {error}")
        })
}

/// Refuses a prefix that DukUI keeps: one of `prefixes`, or one that
/// begins with `message-ids` (`dukui-`).
fn refuse_reserved(prefix: &str) -> Result<(), String> {
    let kept: toml::Table = RESERVED
        .parse()
        .map_err(|error| format!("interface/reserved.toml is not TOML: {error}"))?;
    let listed = kept
        .get("prefixes")
        .and_then(toml::Value::as_array)
        .is_some_and(|names| names.iter().any(|name| name.as_str() == Some(prefix)));
    let begins = kept
        .get("message-ids")
        .and_then(toml::Value::as_str)
        .is_some_and(|start| prefix.starts_with(start));
    if listed || begins {
        return Err(format!(
            "`{prefix}` is a command group DukUI keeps for itself (dukui-reserved(7)). Choose \
             another prefix with `#[commands(prefix = \"..\")]`."
        ));
    }
    Ok(())
}

/// Refuses a file whose `format` is newer than [`FORMAT`].
fn refuse_newer_format(name: &str, text: &str) -> Result<(), String> {
    let Ok(table) = text.parse::<toml::Table>() else {
        return Ok(());
    };
    match table.get("format").and_then(toml::Value::as_integer) {
        Some(format) if format > i64::from(FORMAT) => Err(format!(
            "{name} is format {format}, and this DukUI reads format {FORMAT}: a newer DukUI wrote \
             it. Build the app with that DukUI or a newer one."
        )),
        _ => Ok(()),
    }
}

/// The folder's other files, which decide where a type is written.
fn other_files(folder: &Path, own: &Path) -> Vec<OtherFile> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path != own && path.extension().is_some_and(|extension| extension == "toml"))
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| {
            let stem = path.file_stem()?.to_string_lossy();
            OtherFile::parse(&fs::read_to_string(path).ok()?, &stem)
        })
        .collect()
}

/// The lines of `file` and of `code` that the other lacks, in order, each
/// marked with where it is, and the command that writes the file.
fn difference(name: &str, file: &str, code: &str) -> String {
    let file: Vec<&str> = file.lines().collect();
    let code: Vec<&str> = code.lines().collect();
    // `shared[i][j]` is how many lines the tails from `i` and `j` share
    // in order, so walking forward keeps the longest common run.
    let mut shared = vec![vec![0_usize; code.len() + 1]; file.len() + 1];
    for i in (0..file.len()).rev() {
        for j in (0..code.len()).rev() {
            shared[i][j] = if file[i] == code[j] {
                shared[i + 1][j + 1] + 1
            } else {
                shared[i + 1][j].max(shared[i][j + 1])
            };
        }
    }
    let mut report = format!("{name} differs from the code:\n");
    let (mut i, mut j) = (0, 0);
    while i < file.len() || j < code.len() {
        if i < file.len() && j < code.len() && file[i] == code[j] {
            i += 1;
            j += 1;
        } else if j == code.len() || (i < file.len() && shared[i + 1][j] >= shared[i][j + 1]) {
            report.push_str(&format!("- in the file, line {}: {}\n", i + 1, file[i]));
            i += 1;
        } else {
            report.push_str(&format!("+ from the code, line {}: {}\n", j + 1, code[j]));
            j += 1;
        }
    }
    report.push_str(
        "Run `dukovo test` to write the file from the code, or `DUKUI_BLESS=1 cargo test` where \
         there is no `dukovo`.",
    );
    report
}

/// One Fluent message: whether it has a value, and the variables of its
/// value and of each attribute.
struct Message {
    file: String,
    value: Option<BTreeSet<String>>,
    attributes: BTreeMap<String, BTreeSet<String>>,
}

/// What the owner's sensitive queries and prompts need of the English
/// messages, as the macros check a command's labels.
fn fluent_problems(manifest_dir: &Path, group: &GroupSchema) -> Vec<String> {
    let sensitive: Vec<_> =
        group.queries.iter().filter(|query| query.flags.contains(&"sensitive")).collect();
    if sensitive.is_empty() && group.prompts.is_empty() {
        return Vec::new();
    }
    let (messages, first_file) = match read_messages(manifest_dir) {
        Ok(read) => read,
        Err(problem) => return vec![problem],
    };
    let prefix = &group.prefix;
    let mut problems = Vec::new();
    for query in sensitive {
        let id = format!("{prefix}-query-{}", query.name);
        let names = variable_names(&query.args);
        let owner = format!("{prefix}.{}", query.name);
        let Some(message) = messages.get(&id) else {
            problems.push(format!(
                "`{id}` is not in {MESSAGES}. Add a message such as `{id} =` with the attribute \
                 `.card = what a client would read` to {first_file}."
            ));
            continue;
        };
        if !message.attributes.contains_key("card") {
            problems.push(format!(
                "`{id}` has no `.card` attribute, which the sensitive query `{owner}` needs. Add \
                 a line such as `.card = what a client would read` under it in {}.",
                message.file
            ));
        }
        problems.extend(unknown_variables(&id, message, &owner, &names));
    }
    for prompt in &group.prompts {
        let id = format!("{prefix}-prompt-{}", prompt.name);
        let names = variable_names(&prompt.args);
        let owner = format!("{prefix}.{}", prompt.name);
        let Some(message) = messages.get(&id) else {
            problems.push(format!(
                "`{id}` is not in {MESSAGES}. Add a line such as `{id} = the text of the prompt` \
                 with the attribute `.description = how a client lists it` to {first_file}."
            ));
            continue;
        };
        if message.value.is_none() {
            problems.push(format!(
                "`{id}` has no text, which the prompt `{owner}` needs. Give it a value, as in \
                 `{id} = the text of the prompt`, in {}.",
                message.file
            ));
        }
        if !message.attributes.contains_key("description") {
            problems.push(format!(
                "`{id}` has no `.description` attribute, which the prompt `{owner}` needs. Add a \
                 line such as `.description = how a client lists it` under it in {}.",
                message.file
            ));
        }
        problems.extend(unknown_variables(&id, message, &owner, &names));
    }
    problems
}

/// The variables a message may use for `args`: each argument's name, and
/// `<name>-count` for a list, which a message counts (section 9.2).
fn variable_names(args: &[ArgSchema]) -> Vec<String> {
    let mut names = Vec::new();
    for arg in args {
        names.push(arg.name.clone());
        if matches!(arg.ty, TypeRef::Of { kind: "keys" | "list", .. }) {
            names.push(format!("{}-count", arg.name));
        }
    }
    names
}

/// An error for each variable of `message` that is not one of the
/// variables `names` of what `owner` names.
fn unknown_variables(id: &str, message: &Message, owner: &str, names: &[String]) -> Vec<String> {
    let used: BTreeSet<&str> = message
        .value
        .iter()
        .chain(message.attributes.values())
        .flat_map(|variables| variables.iter().map(String::as_str))
        .collect();
    used.into_iter()
        .filter(|variable| !names.iter().any(|name| name == variable))
        .map(|variable| {
            let known = if names.is_empty() {
                "it takes no arguments".to_owned()
            } else {
                format!("its arguments are {}", names.join(", "))
            };
            format!(
                "`{id}` uses `${variable}`, which is not an argument of `{owner}`: {known}. \
                 Change it in {}.",
                message.file
            )
        })
        .collect()
}

/// The messages of every `.ftl` file in `i18n/en-US`, and the file a new
/// message is best added to.
fn read_messages(manifest_dir: &Path) -> Result<(BTreeMap<String, Message>, String), String> {
    let folder = manifest_dir.join(MESSAGES);
    let entries = fs::read_dir(&folder).map_err(|_| {
        format!(
            "{MESSAGES} is missing: the app's English messages go in {MESSAGES}/main.ftl beside \
             its Cargo.toml"
        )
    })?;
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "ftl"))
        .collect();
    paths.sort();
    let mut messages = BTreeMap::new();
    for path in &paths {
        let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let file = format!("{MESSAGES}/{file}");
        let source = fs::read_to_string(path)
            .map_err(|error| format!("{file} could not be read: {error}"))?;
        let resource = fluent_syntax::parser::parse(source.as_str()).map_err(|(_, errors)| {
            let first = errors.first().map_or_default(|error| format!(": {error}"));
            format!("{file} is not valid Fluent{first}")
        })?;
        for entry in resource.body {
            if let ast::Entry::Message(message) = entry {
                messages.insert(message.id.name.to_owned(), message_of(&file, &message));
            }
        }
    }
    let first_file = paths.first().and_then(|path| path.file_name()).map_or_else(
        || format!("{MESSAGES}/main.ftl"),
        |name| format!("{MESSAGES}/{}", name.to_string_lossy()),
    );
    Ok((messages, first_file))
}

fn message_of(file: &str, message: &ast::Message<&str>) -> Message {
    let variables = |pattern: &ast::Pattern<&str>| {
        let mut names = BTreeSet::new();
        pattern_variables(pattern, &mut names);
        names
    };
    Message {
        file: file.to_owned(),
        value: message.value.as_ref().map(variables),
        attributes: message
            .attributes
            .iter()
            .map(|attribute| (attribute.id.name.to_owned(), variables(&attribute.value)))
            .collect(),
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
        ast::InlineExpression::FunctionReference { arguments, .. }
        | ast::InlineExpression::TermReference { arguments: Some(arguments), .. } => {
            for positional in &arguments.positional {
                inline_variables(positional, names);
            }
            for named in &arguments.named {
                inline_variables(&named.value, names);
            }
        }
        ast::InlineExpression::Placeable { expression } => expression_variables(expression, names),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{Environment, check_group, is_of_a_test, verify, verify_group};
    use crate::folder::write::tests::{NOTE_FILE, arg, command, note_group};
    use crate::folder::{Bind, CommandSchema, GroupSchema, PromptSchema, TypeRef};

    const BLESS: Environment = Environment { bless: true, ci: false };
    const CI: Environment = Environment { bless: false, ci: true };
    const PLAIN: Environment = Environment { bless: false, ci: false };

    const MESSAGES: &str = "note-query-text =\n    .card = the text of { $note }\n\
                            note-prompt-summarize-note = Summarize { $note }.\n    \
                            .description = Summarizes one note\n";

    /// A folder of its own under the system's temporary folder, removed
    /// when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("dukui-check-{}-{test}", std::process::id()));
            // A folder left by an earlier run is not wanted, and none is the usual case.
            fs::remove_dir_all(&dir).ok();
            fs::create_dir_all(&dir).expect("the temporary folder can be made");
            Scratch(dir)
        }

        fn put(&self, relative: &str, text: &str) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().expect("a file has a folder")).expect("folder");
            fs::write(path, text).expect("the file can be written");
        }

        fn read(&self, relative: &str) -> String {
            fs::read_to_string(self.0.join(relative)).expect("the file is there")
        }

        fn with_messages(self) -> Scratch {
            self.put("i18n/en-US/main.ftl", MESSAGES);
            self
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // The folder is in the temporary directory, so a failure to remove it is harmless.
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn a_group_of_a_test_leaves_no_file_and_is_checked_all_the_same() {
        let dir = Scratch::new("of-a-test").with_messages();
        let folder = dir.path().to_str().expect("the path is text");
        check_group(folder, &note_group(), true);
        assert!(!dir.path().join("commands").exists());
        let kept = GroupSchema { prefix: "media".into(), ..note_group() };
        assert!(verify_group(dir.path(), &kept).is_err(), "its prefix is DukUI's");
        dir.put("commands/note.toml", "format = 1\nprefix = \"note\"\n");
        let stale = std::panic::catch_unwind(|| check_group(folder, &note_group(), true));
        assert!(stale.is_err(), "a file that is there is held to the code");
    }

    #[test]
    fn a_group_is_a_test_s_by_its_module_or_by_the_folder_tests() {
        assert!(is_of_a_test("suits::app::tests::pages", None));
        assert!(is_of_a_test("dukui::host::guard_tests", None));
        assert!(is_of_a_test("counter", Some("/target/tmp")));
        assert!(!is_of_a_test("contests::latest", None));
    }

    #[test]
    fn a_missing_file_is_written_and_the_check_passes() {
        let dir = Scratch::new("missing").with_messages();
        verify(dir.path(), &note_group(), PLAIN).expect("a missing file passes");
        assert_eq!(dir.read("commands/note.toml"), NOTE_FILE);
        verify(dir.path(), &note_group(), PLAIN).expect("the file written matches");
    }

    #[test]
    fn a_missing_file_fails_when_ci_is_set_and_is_not_written() {
        let dir = Scratch::new("ci").with_messages();
        let report = verify(dir.path(), &note_group(), CI).expect_err("CI fails");
        assert!(report.contains("commands/note.toml is missing"), "{report}");
        assert!(report.contains("+ from the code, line 1: format = 1"), "{report}");
        assert!(!dir.path().join("commands/note.toml").exists());
    }

    #[test]
    fn a_differing_file_fails_with_each_line_marked_and_the_command_that_writes_it() {
        let dir = Scratch::new("differs").with_messages();
        dir.put("commands/note.toml", &NOTE_FILE.replace("\"Delete\"", "\"Cut\""));
        let report = verify(dir.path(), &note_group(), PLAIN).expect_err("a difference fails");
        assert!(report.contains("- in the file, line 10: standard = \"Cut\""), "{report}");
        assert!(report.contains("+ from the code, line 10: standard = \"Delete\""), "{report}");
        assert!(report.contains("DUKUI_BLESS=1 cargo test"), "{report}");
        assert!(
            report.lines().filter(|line| line.starts_with(['-', '+'])).count() == 2,
            "{report}"
        );
    }

    #[test]
    fn blessing_writes_a_differing_file() {
        let dir = Scratch::new("bless").with_messages();
        dir.put("commands/note.toml", "format = 1\nprefix = \"note\"\n");
        verify(dir.path(), &note_group(), BLESS).expect("blessing passes");
        assert_eq!(dir.read("commands/note.toml"), NOTE_FILE);
    }

    #[test]
    fn a_file_from_a_newer_format_is_refused_even_when_blessing() {
        let dir = Scratch::new("newer").with_messages();
        dir.put("commands/note.toml", "format = 2\nprefix = \"note\"\n");
        let report = verify(dir.path(), &note_group(), BLESS).expect_err("a newer format fails");
        assert!(report.contains("format 2"), "{report}");
        assert!(report.contains("a newer DukUI wrote it"), "{report}");
        assert_eq!(dir.read("commands/note.toml"), "format = 2\nprefix = \"note\"\n");
    }

    #[test]
    fn a_prefix_dukui_keeps_is_refused() {
        let dir = Scratch::new("reserved");
        for prefix in ["media", "dukui-chat"] {
            let group = GroupSchema { prefix: prefix.into(), ..note_group() };
            let report = verify(dir.path(), &group, PLAIN).expect_err("a kept prefix fails");
            assert!(
                report.contains(&format!("`{prefix}` is a command group DukUI keeps")),
                "{report}"
            );
        }
        assert!(!dir.path().join("commands").exists());
    }

    fn refused_keys(command: CommandSchema) -> String {
        let dir = Scratch::new("keys").with_messages();
        let group = GroupSchema { commands: vec![command], ..note_group() };
        let report = verify(dir.path(), &group, PLAIN).expect_err("the keys are refused");
        assert!(!dir.path().join("commands").exists(), "nothing is written for a refusal");
        report
    }

    #[test]
    fn a_gamepad_name_outside_the_standard_layout_is_refused() {
        let report =
            refused_keys(CommandSchema { gamepad: vec!["Cross".into()], ..command("talk") });
        assert!(
            report.starts_with("`note.talk`: Gamepad binding `Cross` names `Cross`"),
            "{report}"
        );
        assert!(report.contains("DpadUp"), "the names are listed: {report}");
        let report =
            refused_keys(CommandSchema { gamepad: vec!["South".into()], ..command("talk") });
        assert!(report.contains("does the same in every app"), "{report}");
    }

    #[test]
    fn a_global_shortcut_that_does_not_read_or_holds_no_modifier_is_refused() {
        let global = |written: &str| {
            refused_keys(CommandSchema { global_shortcut: Some(written.into()), ..command("talk") })
        };
        assert!(global("Ctrl+Sve").contains("`note.talk`: Shortcut `Ctrl+Sve` names no key"));
        assert!(global("F9").contains("holds none of Ctrl, Alt or Super"));
        assert!(global("Shift+F9").contains("taken from every app"));
        assert!(global("Ctrl+Alt+A Ctrl+B").contains("is a sequence of two chords"));
    }

    #[test]
    fn a_shortcut_of_three_chords_is_refused() {
        let report = refused_keys(CommandSchema {
            shortcuts: vec!["Ctrl+K Ctrl+C Ctrl+D".into()],
            ..command("talk")
        });
        assert!(report.contains("presses 3 chords one after another"), "{report}");
    }

    #[test]
    fn keys_that_read_pass_the_check() {
        let dir = Scratch::new("keys-pass").with_messages();
        let talk = CommandSchema {
            shortcuts: vec!["Ctrl+K Ctrl+C".into()],
            global_shortcut: Some("Super+Space".into()),
            gamepad: vec!["RightTrigger+RightStick".into(), "Misc".into()],
            binds: vec![Bind::of("Ctrl+1", &true)],
            ..command("talk")
        };
        let group = GroupSchema { commands: vec![talk], ..note_group() };
        verify(dir.path(), &group, PLAIN).expect("readable keys are recorded");
    }

    #[test]
    fn an_undeclared_item_fails_naming_the_call_to_add() {
        let dir = Scratch::new("undeclared").with_messages();
        let mut group = note_group();
        group.undeclared = vec!["queries.add(Note::pinned)".into()];
        let report = verify(dir.path(), &group, PLAIN).expect_err("an undeclared item fails");
        assert!(report.contains("Add `queries.add(Note::pinned)` to its `declare`"), "{report}");
    }

    #[test]
    fn a_type_is_written_in_the_file_of_the_first_prefix_that_uses_it() {
        let dir = Scratch::new("once").with_messages();
        verify(dir.path(), &note_group(), PLAIN).expect("note is written");
        let mut notes = note_group();
        notes.prefix = "notes".into();
        notes.queries.clear();
        notes.prompts.clear();
        notes.commands = vec![CommandSchema {
            args: vec![arg("note", TypeRef::Declared("note-id".into()))],
            ..command("open")
        }];
        verify(dir.path(), &notes, PLAIN).expect("notes is written");
        let text = dir.read("commands/notes.toml");
        assert!(!text.contains("[types.note-id]"), "{text}");
        assert!(dir.read("commands/note.toml").contains("[types.note-id]"));
        verify(dir.path(), &notes, CI).expect("the file written matches");
        verify(dir.path(), &note_group(), CI).expect("note still matches");
    }

    #[test]
    fn what_the_tests_and_the_last_release_keep_in_the_folder_is_not_read() {
        let dir = Scratch::new("kept").with_messages();
        let earlier = "format = 1\nprefix = \"a\"\n\n[types.note-id]\ntype = \"u64\"\n";
        dir.put("commands/.tests/a.toml", earlier);
        dir.put("commands/.released/a.toml", earlier);
        verify(dir.path(), &note_group(), PLAIN).expect("a missing file passes");
        assert_eq!(dir.read("commands/note.toml"), NOTE_FILE);
        verify(dir.path(), &note_group(), CI).expect("the file written matches");
    }

    #[test]
    fn a_sensitive_query_without_a_card_names_the_line_to_add() {
        let dir = Scratch::new("card");
        dir.put(
            "i18n/en-US/main.ftl",
            "note-query-text = The text\nnote-prompt-summarize-note = Go\n    .description = d\n",
        );
        let report = verify(dir.path(), &note_group(), PLAIN).expect_err("no card fails");
        assert!(report.contains("`note-query-text` has no `.card` attribute"), "{report}");
        assert!(report.contains("in i18n/en-US/main.ftl"), "{report}");
    }

    #[test]
    fn a_sensitive_query_without_a_message_names_where_to_add_it() {
        let dir = Scratch::new("no-message");
        dir.put("i18n/en-US/main.ftl", "other = x\n");
        let report = verify(dir.path(), &note_group(), PLAIN).expect_err("no message fails");
        assert!(report.contains("`note-query-text` is not in i18n/en-US"), "{report}");
        assert!(report.contains("`note-prompt-summarize-note` is not in i18n/en-US"), "{report}");
    }

    #[test]
    fn a_prompt_needs_a_text_and_a_description() {
        let dir = Scratch::new("prompt");
        dir.put(
            "i18n/en-US/main.ftl",
            "note-query-text =\n    .card = c\nnote-prompt-summarize-note =\n    .other = x\n",
        );
        let report = verify(dir.path(), &note_group(), PLAIN).expect_err("an empty prompt fails");
        assert!(report.contains("`note-prompt-summarize-note` has no text"), "{report}");
        assert!(report.contains("`note-prompt-summarize-note` has no `.description`"), "{report}");
    }

    #[test]
    fn a_variable_that_is_not_an_argument_is_named() {
        let dir = Scratch::new("variable");
        dir.put(
            "i18n/en-US/main.ftl",
            "note-query-text =\n    .card = the text of { $title }\n\
             note-prompt-summarize-note = Summarize { $note } for { $reader }.\n    \
             .description = d\n",
        );
        let report = verify(dir.path(), &note_group(), PLAIN).expect_err("a variable fails");
        assert!(
            report.contains(
                "`note-query-text` uses `$title`, which is not an argument of `note.text`"
            ),
            "{report}"
        );
        assert!(report.contains("`note-prompt-summarize-note` uses `$reader`"), "{report}");
        assert!(!report.contains("`$note`"), "{report}");
    }

    #[test]
    fn a_group_without_sensitive_queries_or_prompts_needs_no_messages() {
        let dir = Scratch::new("no-messages");
        let mut group = note_group();
        group.queries.retain(|query| !query.flags.contains(&"sensitive"));
        group.prompts = Vec::<PromptSchema>::new();
        verify(dir.path(), &group, PLAIN).expect("no messages are read");
    }

    #[test]
    fn a_command_and_a_query_of_one_name_are_refused() {
        let dir = Scratch::new("shared-name").with_messages();
        let mut group = note_group();
        group.commands.push(command("text"));
        let report = verify(dir.path(), &group, PLAIN).expect_err("one name fails");
        assert!(report.contains("`note.text` is both a command and a query"), "{report}");
    }

    #[test]
    fn two_rust_types_of_one_name_are_reported() {
        let dir = Scratch::new("clash").with_messages();
        let mut group = note_group();
        group
            .types
            .declare::<u8>("pair", |_| crate::folder::Shape::Newtype(TypeRef::Builtin("u8")));
        group
            .types
            .declare::<u16>("pair", |_| crate::folder::Shape::Newtype(TypeRef::Builtin("u16")));
        let report = verify(dir.path(), &group, PLAIN).expect_err("a clash fails");
        assert!(report.contains("`u8` and `u16` are both the type `pair`"), "{report}");
    }

    #[test]
    fn a_list_argument_may_be_counted_and_no_other() {
        let dir = Scratch::new("count");
        dir.put(
            "i18n/en-US/main.ftl",
            "note-query-text =\n    .card = the text of { $note-count } notes\n\
             note-prompt-summarize-note = Summarize { $note-count } notes.\n    \
             .description = d\n",
        );
        let mut group = note_group();
        let report = verify(dir.path(), &group, PLAIN).expect_err("a count of one fails");
        assert!(report.contains("uses `$note-count`"), "{report}");
        for args in [&mut group.queries[1].args, &mut group.prompts[0].args] {
            args[0].ty = TypeRef::of("keys", TypeRef::Builtin("u64"));
        }
        verify(dir.path(), &group, PLAIN).expect("a list is counted");
    }

    #[test]
    fn a_file_is_written_whole_and_leaves_nothing_beside_it() {
        let dir = Scratch::new("whole").with_messages();
        verify(dir.path(), &note_group(), PLAIN).expect("a missing file passes");
        let names: Vec<String> = fs::read_dir(dir.path().join("commands"))
            .expect("the folder is there")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["note.toml"]);
    }
}
