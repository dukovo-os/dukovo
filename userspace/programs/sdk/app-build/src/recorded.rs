// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test that begins where a recording ends, written into an app's project:
//! what "Make a Test of This" in DukUI's inspector asks of the tool that
//! runs the app.
//!
//! The recording goes into `tests/recordings`. The test goes where the
//! app's other tests are, in the module `tests` of the file with the
//! function that makes the app, or in one that is added there. It fails until
//! the developer writes its last line, which says what the window shows: a
//! test that checks nothing would pass for ever.

use std::fs::{self, File};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use toml::Table;

use crate::{Context, Error, Result, beside};

/// Where the recordings that tests play are kept, in the project.
const RECORDINGS: [&str; 2] = ["tests", "recordings"];
/// How many files are there at most. An app asks for the tests, and one
/// that never stops asking must not fill the disk.
const RECORDINGS_MOST: usize = 200;
/// The longest recording that a test is made of, in bytes: ten times what an
/// afternoon in an app takes. It goes into the project, and its history.
pub const RECORDING_MOST: usize = 1 << 20;
/// How many tests are made of the same step.
const SAME_STEP_MOST: usize = 100;
/// How long a file of code must stay as it was read before the test goes
/// into it. An editor that writes a file anew leaves it empty for a moment.
const QUIET: Duration = Duration::from_millis(50);
/// How many times that is tried while the file is being saved.
const TRIES: usize = 5;

/// A test that was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// Its name.
    pub name: String,
    /// The file it is in, from the project's folder on.
    pub file: PathBuf,
    /// The line of that file which the developer is to write.
    pub line: usize,
}

/// Writes a test into the project in `folder` that plays `recording`, a
/// recording's text which ends after the step `step` of the app whose
/// program is `program`.
///
/// # Errors
///
/// If no function of the project's makes the app, or a file cannot be read
/// or written. The project is then as it was.
pub fn write(folder: &Path, program: &str, step: u64, recording: &str) -> Result<Written> {
    write_after(folder, program, step, recording, &|| thread::sleep(QUIET))
}

/// [`write`], which calls `quiet` for the time in which nobody else may
/// write the file.
fn write_after(
    folder: &Path,
    program: &str,
    step: u64,
    recording: &str,
    quiet: &dyn Fn(),
) -> Result<Written> {
    if recording.len() > RECORDING_MOST {
        return Err(Error::new("there are too many steps before it"));
    }
    let mut last = Ok(None);
    for _ in 0..TRIES {
        last = try_to_write(folder, program, step, recording, quiet);
        // The thread keeps each file that it parsed, for the places in it.
        proc_macro2::extra::invalidate_current_thread_spans();
        match last {
            Ok(Some(written)) => return Ok(written),
            Ok(None) => {}
            // It may be half of what an editor writes.
            Err(_) => quiet(),
        }
    }
    let busy = "the file for the test is being saved all the time";
    Err(last.err().unwrap_or_else(|| Error::new(busy).hint("Make the test again in a moment.")))
}

/// Writes the test, or gives none if the file for it changed meanwhile.
fn try_to_write(
    folder: &Path,
    program: &str,
    step: u64,
    recording: &str,
    quiet: &dyn Fn(),
) -> Result<Option<Written>> {
    let Place { file, source, tests, maker } = place(folder, program)?;
    let name = unused(|more| {
        let name = format!("after_step_{step}{}", more.replace('-', "_"));
        (!source.contains(&format!("fn {name}("))).then_some(name)
    })?;
    let recordings: PathBuf = RECORDINGS.iter().collect();
    let (played, is_there) = unused(|more| {
        let played = recordings.join(format!("step-{step}{more}.jsonl"));
        // The same recording is there once, whoever plays it.
        match fs::read(folder.join(&played)) {
            Ok(there) => (there == recording.as_bytes()).then_some((played, true)),
            Err(error) => (error.kind() == ErrorKind::NotFound).then_some((played, false)),
        }
    })?;
    let (with, line) = with_test(&source, &tests, &test(&name, &maker, &played));
    let played = folder.join(played);
    if !is_there {
        keep(&played, recording)?;
    }
    let written = replace(&folder.join(&file), &source, &with, quiet);
    if !is_there && !matches!(written, Ok(true)) {
        // Without its test nobody plays it.
        let _ = fs::remove_file(&played);
    }
    Ok(written?.then_some(Written { name, file, line }))
}

/// Writes `recording` to the new file `path`.
fn keep(path: &Path, recording: &str) -> Result<()> {
    let folder = path.parent().unwrap_or(path);
    crate::error::make_folder(folder)?;
    let there = fs::read_dir(folder).context(|| format!("reading {}", folder.display()))?;
    if there.count() >= RECORDINGS_MOST {
        return Err(Error::new(format!("{} holds {RECORDINGS_MOST} files", folder.display()))
            .hint("Remove those that no test plays."));
    }
    let writing = || format!("writing {}", path.display());
    let mut file = File::create_new(path).context(writing)?;
    file.write_all(recording.as_bytes())
        .inspect_err(|_| {
            // Half a recording is no use to anybody.
            let _ = fs::remove_file(path);
        })
        .context(writing)
}

/// The first that is `free` of a name with nothing behind it, `-2`, `-3` and
/// so on.
fn unused<T>(free: impl Fn(&str) -> Option<T>) -> Result<T> {
    let behind = |count| if count == 1 { String::new() } else { format!("-{count}") };
    (1..=SAME_STEP_MOST).find_map(|count| free(&behind(count))).ok_or_else(|| {
        Error::new(format!("{SAME_STEP_MOST} tests begin after that step"))
            .hint("Remove some, and their recordings in tests/recordings.")
    })
}

/// Where a test goes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    /// The file, from the project's folder on.
    file: PathBuf,
    /// What it holds.
    source: String,
    /// Where in it the tests are.
    tests: Tests,
    /// The function that makes the app, in the module above that of the
    /// tests.
    maker: String,
}

/// Where the tests in a file of code are.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tests {
    /// Everywhere: the file is theirs.
    Whole,
    /// Up to the brace at this byte.
    Inside(usize),
    /// Nowhere yet.
    None,
}

/// Where a test of the app goes whose program is `program`.
fn place(folder: &Path, program: &str) -> Result<Place> {
    let mut main = None;
    let mut first = None;
    for root in roots(folder, program)? {
        let (source, code) = read(folder, &root)?;
        let functions = functions(&code);
        main = main.or(functions.main);
        let called = |name: &&String| main.as_ref().is_some_and(|main| has_word(main, name));
        if let Some(maker) = functions.makers.iter().find(called) {
            return place_beside(folder, root, source, &code, maker.clone());
        }
        if let (None, Some(maker)) = (&first, functions.makers.into_iter().next()) {
            first = Some((root, source, code, maker));
        }
    }
    let (root, source, code, maker) = first.ok_or_else(|| {
        Error::new("no function of the app's code makes the app for a test")
            .hint("Write one beside `main`, `fn app() -> App`, and call it there.")
    })?;
    place_beside(folder, root, source, &code, maker)
}

/// Where a test goes of the app that `maker` makes in the file `root`, which
/// holds `source`.
fn place_beside(
    folder: &Path,
    root: PathBuf,
    source: String,
    code: &[TokenTree],
    maker: String,
) -> Result<Place> {
    let files = match module_of_tests(code) {
        None => return Ok(Place { file: root, source, tests: Tests::None, maker }),
        Some(Module::Here(module)) => {
            let tests = Tests::Inside(end_of(&source, &module));
            return Ok(Place { file: root, source, tests, maker });
        }
        Some(Module::At(named)) => vec![PathBuf::from(named)],
        Some(Module::Beside) => vec!["tests.rs".into(), Path::new("tests").join("mod.rs")],
        Some(Module::Unclear) => Vec::new(),
    };
    let mut files = files.into_iter().map(|file| root.with_file_name(file));
    let file = files.find(|file| folder.join(file).is_file()).ok_or_else(|| {
        Error::new(format!("the file of `mod tests` in {} is not found", root.display()))
            .hint("Have it be tests.rs beside that file.")
    })?;
    let source = read(folder, &file)?.0;
    Ok(Place { file, source, tests: Tests::Whole, maker })
}

/// The files that the program `program` and the library of the project begin
/// with, as Cargo finds them.
fn roots(folder: &Path, program: &str) -> Result<Vec<PathBuf>> {
    let path = folder.join("Cargo.toml");
    let cargo: Table =
        crate::error::read(&path)?.parse().context(|| format!("reading {}", path.display()))?;
    let path_of = |table: &toml::Value| Some(PathBuf::from(table.get("path")?.as_str()?));
    let named = cargo.get("bin").and_then(|programs| programs.as_array()).and_then(|programs| {
        let is_it = |table: &&toml::Value| {
            table.get("name").and_then(|name| name.as_str()) == Some(program)
        };
        path_of(programs.iter().find(is_it)?)
    });
    let source = Path::new("src");
    let of_its_own = source.join("bin").join(program);
    let usual = [of_its_own.with_file_name(format!("{program}.rs")), of_its_own.join("main.rs")];
    let is_there = |file: &PathBuf| folder.join(file).is_file();
    let begins = named.into_iter().chain(usual).chain([source.join("main.rs")]).find(is_there);
    let library = cargo.get("lib").and_then(path_of).unwrap_or_else(|| source.join("lib.rs"));
    Ok(begins.into_iter().chain(Some(library).filter(is_there)).collect())
}

/// The text of the project's `file` of code, and what it says.
fn read(folder: &Path, file: &Path) -> Result<(String, Vec<TokenTree>)> {
    let source = crate::error::read(&folder.join(file))?;
    let code: TokenStream = source.parse().map_err(|error| {
        Error::new(format!("{} is not whole: {error}", file.display()))
            .hint("Finish what you write there, and make the test then.")
    })?;
    Ok((source, code.into_iter().collect()))
}

fn is_word(token: Option<&TokenTree>, word: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(ident)) if ident == word)
}

fn is_mark(token: Option<&TokenTree>, mark: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == mark)
}

fn group(token: Option<&TokenTree>, delimiter: Delimiter) -> Option<&Group> {
    match token {
        Some(TokenTree::Group(group)) if group.delimiter() == delimiter => Some(group),
        _ => None,
    }
}

/// Whether `word` is anywhere in `code`.
fn has_word(code: &TokenStream, word: &str) -> bool {
    code.clone().into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == word,
        TokenTree::Group(group) => has_word(&group.stream(), word),
        _ => false,
    })
}

/// What the functions in a file of code say of how the app begins.
#[derive(Default)]
struct Functions {
    /// Those that take nothing and return an `App`. A preview's is none of
    /// them, as it shows the app in a state of its own.
    makers: Vec<String>,
    /// What `main` does.
    main: Option<TokenStream>,
}

fn functions(code: &[TokenTree]) -> Functions {
    let mut functions = Functions::default();
    let mut is_preview = false;
    for (at, token) in code.iter().enumerate() {
        let after = |count: usize| code.get(at + count);
        if is_mark(Some(token), '#') {
            let says = group(after(1), Delimiter::Bracket).map(Group::stream);
            is_preview |= says.is_some_and(|says| has_word(&says, "preview"));
        }
        if !is_word(Some(token), "fn") {
            continue;
        }
        let of_a_preview = std::mem::take(&mut is_preview);
        let Some(TokenTree::Ident(name)) = after(1) else { continue };
        if name == "main" {
            let body = code[at..].iter().find_map(|token| group(Some(token), Delimiter::Brace));
            functions.main = body.map(Group::stream);
            continue;
        }
        let takes_nothing =
            group(after(2), Delimiter::Parenthesis).is_some_and(|takes| takes.stream().is_empty());
        let returns = is_mark(after(3), '-') && is_mark(after(4), '>');
        let is_whole = is_mark(after(6), ':') && is_mark(after(7), ':');
        let what = if is_word(after(5), "dukui") && is_whole { 8 } else { 5 };
        let an_app =
            is_word(after(what), "App") && group(after(what + 1), Delimiter::Brace).is_some();
        if takes_nothing && returns && an_app && !of_a_preview {
            functions.makers.push(name.to_string());
        }
    }
    functions
}

/// Where what the module `tests` holds is.
enum Module {
    /// Between its braces.
    Here(Group),
    /// In a file of its own, where Rust looks for it.
    Beside,
    /// In the file that its `path` names.
    At(String),
    /// In a file that it names in another way.
    Unclear,
}

/// The module `tests` in `code`, if there is one.
fn module_of_tests(code: &[TokenTree]) -> Option<Module> {
    let mut path = None;
    for (at, token) in code.iter().enumerate() {
        if is_mark(Some(token), '#')
            && let Some(says) = group(code.get(at + 1), Delimiter::Bracket).map(Group::stream)
            && has_word(&says, "path")
        {
            path = Some(says);
        }
        if !is_word(Some(token), "mod") {
            continue;
        }
        let path = path.take();
        if !is_word(code.get(at + 1), "tests") {
            continue;
        }
        if let Some(module) = group(code.get(at + 2), Delimiter::Brace) {
            return Some(Module::Here(module.clone()));
        }
        return Some(
            path.map_or(Module::Beside, |path| named_by(path).map_or(Module::Unclear, Module::At)),
        );
    }
    None
}

/// The file that the attribute `path = "…"` names, if it is a plain one.
fn named_by(attribute: TokenStream) -> Option<String> {
    let says: Vec<_> = attribute.into_iter().collect();
    let [TokenTree::Ident(word), TokenTree::Punct(is), TokenTree::Literal(file)] = &says[..] else {
        return None;
    };
    let file = file.to_string();
    let file = file.strip_prefix('"')?.strip_suffix('"')?;
    (word == "path" && is.as_char() == '=' && !file.contains('\\')).then(|| file.to_owned())
}

/// The byte of `source` at which `module` ends: its closing brace.
fn end_of(source: &str, module: &Group) -> usize {
    let end = module.span_close().start();
    let lines = source.split_inclusive('\n');
    let before: usize = lines.clone().take(end.line - 1).map(str::len).sum();
    let line = lines.skip(end.line - 1).flat_map(str::chars);
    before + line.take(end.column).map(char::len_utf8).sum::<usize>()
}

/// The line that a developer is to write, as it stands in the test: no
/// window has a label without a name.
const TO_WRITE: &str = "app.expect(Role::Label, \"\");";

/// The code of the test `name` of the app that the function `maker` makes,
/// which plays the file `played` of the project.
fn test(name: &str, maker: &str, played: &Path) -> String {
    // As a program names it on each system.
    let played: Vec<_> = played.iter().map(|part| part.to_string_lossy()).collect();
    let played = played.join("/");
    format!(
        "#[test]\n\
         fn {name}() {{\n    \
             use dukui::Recording;\n    \
             use dukui::access::Role;\n    \
             use dukui::testing::TestApp;\n\
         \n    \
             let recording = Recording::read(\"{played}\").unwrap();\n    \
             let mut app = TestApp::new(super::{maker}());\n    \
             let played = app.replay(&recording);\n    \
             assert!(played.is_whole(), \"{{played}}\");\n    \
             // What does the window show now?\n    \
             {TO_WRITE}\n\
         }}\n"
    )
}

/// `source` with `test` at the end of `tests`, and the line that is to be
/// written.
fn with_test(source: &str, tests: &Tests, test: &str) -> (String, usize) {
    let (before, test, after) = match tests {
        Tests::Whole => (source, format!("\n{test}"), ""),
        Tests::None => {
            let test = indented(test, "    ");
            (source, format!("\n#[cfg(test)]\nmod tests {{\n{test}}}\n"), "")
        }
        Tests::Inside(end) => {
            let (before, after) = source.split_at(*end);
            let kept = before.trim_end_matches([' ', '\t']);
            let indent = &before[kept.len()..];
            let test = indented(test, &format!("{indent}    "));
            (kept, format!("\n{test}{indent}"), after)
        }
    };
    let ends = if before.ends_with('\n') || before.is_empty() { "" } else { "\n" };
    // A file with no line yet begins with the test.
    let test =
        if before.is_empty() { test.trim_start().to_owned() } else { format!("{ends}{test}") };
    let test = if source.contains("\r\n") { test.replace('\n', "\r\n") } else { test };
    let whole = format!("{before}{test}{after}");
    let until = whole[before.len()..].find(TO_WRITE).map_or(0, |at| before.len() + at);
    let line = whole[..until].matches('\n').count() + 1;
    (whole, line)
}

/// `code` with `indent` before each line that is not empty.
fn indented(code: &str, indent: &str) -> String {
    code.lines()
        .map(|line| if line.is_empty() { "\n".to_owned() } else { format!("{indent}{line}\n") })
        .collect()
}

/// Has the file `path`, which held `was`, hold `source` at once, or gives
/// false if it holds something else by now. `quiet` is called for the time in
/// which that is seen.
fn replace(path: &Path, was: &str, source: &str, quiet: &dyn Fn()) -> Result<bool> {
    let writing = || format!("writing {}", path.display());
    // What a link leads to is written, and not the link.
    let path = fs::canonicalize(path).context(writing)?;
    let beside = beside(&path);
    let replaced = File::create_new(&beside).and_then(|mut file| {
        file.write_all(source.as_bytes())?;
        file.set_permissions(fs::metadata(&path)?.permissions())?;
        // The name must not lead to it before all of it is on the disk.
        file.sync_all()?;
        drop(file);
        quiet();
        let is_as_it_was = fs::read(&path)? == was.as_bytes();
        if is_as_it_was {
            fs::rename(&beside, &path)?;
        }
        Ok(is_as_it_was)
    });
    if !matches!(replaced, Ok(true)) {
        let _ = fs::remove_file(&beside);
    }
    replaced.context(writing)
}

#[cfg(test)]
mod tests;
