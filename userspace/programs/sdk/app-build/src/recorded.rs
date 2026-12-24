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

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use toml::Table;

use crate::{Context, Error, Result};

/// Where the recordings that tests play are kept, in the project.
const RECORDINGS: [&str; 2] = ["tests", "recordings"];
/// How many tests are made of the same step.
const SAME_STEP_MOST: usize = 100;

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
/// recording's text which ends after the step `step`.
///
/// # Errors
///
/// If no function of the project's makes the app, or a file cannot be read
/// or written. The project is then as it was.
pub fn write(folder: &Path, step: u64, recording: &str) -> Result<Written> {
    let (root, maker, tests) = place(folder)?;
    let (file, source) = match &tests {
        Tests::File(file) => (file.clone(), read(folder, file)?.0),
        Tests::Inside(_) | Tests::None => (root.clone(), read(folder, &root)?.0),
    };
    let name = unused(|more| {
        let name = format!("after_step_{step}{}", more.replace('-', "_"));
        (!source.contains(&format!("fn {name}("))).then_some(name)
    })?;
    let recordings: PathBuf = RECORDINGS.iter().collect();
    let played = unused(|more| {
        let played = recordings.join(format!("step-{step}{more}.jsonl"));
        // The same recording is there once, whoever plays it.
        let is_free = match fs::read_to_string(folder.join(&played)) {
            Ok(there) => there == recording,
            Err(error) => error.kind() == ErrorKind::NotFound,
        };
        is_free.then_some(played)
    })?;
    let (source, line) = with_test(&source, &tests, &test(&name, &maker, &played));
    let recordings = folder.join(recordings);
    fs::create_dir_all(&recordings).context(|| format!("making {}", recordings.display()))?;
    let played = folder.join(played);
    let is_there = played.exists();
    fs::write(&played, recording)
        .context(|| format!("writing {}", played.display()))
        .and_then(|()| replace(&folder.join(&file), &source))
        .inspect_err(|_| {
            if !is_there {
                // Without its test nobody plays it.
                let _ = fs::remove_file(&played);
            }
        })?;
    Ok(Written { name, file, line })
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

/// Where the tests of a file of code are.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tests {
    /// In a file of their own.
    File(PathBuf),
    /// In the file itself, up to the brace at this byte.
    Inside(usize),
    /// Nowhere yet.
    None,
}

/// The file with the function that makes the app, that function's name, and
/// where the tests of that file are.
fn place(folder: &Path) -> Result<(PathBuf, String, Tests)> {
    for root in roots(folder)? {
        if !folder.join(&root).is_file() {
            continue;
        }
        let (source, code) = read(folder, &root)?;
        if let Some(maker) = maker(&code) {
            let tests = match module_of_tests(&code) {
                None => Tests::None,
                Some(Some(module)) => Tests::Inside(end_of(&source, &module)),
                Some(None) => Tests::File(file_of_tests(folder, &root)?),
            };
            return Ok((root, maker, tests));
        }
    }
    Err(Error::new("no function of the app's code makes the app for a test")
        .hint("Give src/main.rs one, `fn app() -> App`, and call it in `main`."))
}

/// The files that a program or the library of the project may begin with, the
/// likeliest first.
fn roots(folder: &Path) -> Result<Vec<PathBuf>> {
    let path = folder.join("Cargo.toml");
    let cargo: Table =
        crate::error::read(&path)?.parse().context(|| format!("reading {}", path.display()))?;
    let path_of = |table: &toml::Value| Some(PathBuf::from(table.get("path")?.as_str()?));
    let programs = cargo.get("bin").and_then(|programs| programs.as_array());
    let programs = programs.into_iter().flatten().flat_map(|program| {
        let name = program.get("name").and_then(|name| name.as_str());
        let usual = name.map(|name| Path::new("src").join("bin").join(format!("{name}.rs")));
        path_of(program).or(usual)
    });
    let usual = |name: &str| Path::new("src").join(name);
    let library = cargo.get("lib").and_then(path_of).unwrap_or_else(|| usual("lib.rs"));
    Ok(programs.chain([usual("main.rs"), library]).collect())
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

/// The file with the module `tests` of the file `root`, beside it.
fn file_of_tests(folder: &Path, root: &Path) -> Result<PathBuf> {
    let beside = |name: PathBuf| root.with_file_name(name);
    [beside("tests.rs".into()), beside(Path::new("tests").join("mod.rs"))]
        .into_iter()
        .find(|file| folder.join(file).is_file())
        .ok_or_else(|| {
            Error::new(format!("the file of `mod tests` in {} is not there", root.display()))
        })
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
fn has_word(code: TokenStream, word: &str) -> bool {
    code.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == word,
        TokenTree::Group(group) => has_word(group.stream(), word),
        _ => false,
    })
}

/// The function in `code` that takes nothing and returns an `App`: the one
/// that `main` calls, or the first. A preview's is none, as it shows the app
/// in a state of its own.
fn maker(code: &[TokenTree]) -> Option<String> {
    let mut makers = Vec::new();
    let mut main = None;
    let mut is_preview = false;
    for (at, token) in code.iter().enumerate() {
        let after = |count: usize| code.get(at + count);
        if is_mark(Some(token), '#') {
            let says = group(after(1), Delimiter::Bracket).map(Group::stream);
            is_preview |= says.is_some_and(|says| has_word(says, "preview"));
        }
        if !is_word(Some(token), "fn") {
            continue;
        }
        let of_a_preview = std::mem::take(&mut is_preview);
        let Some(TokenTree::Ident(name)) = after(1) else { continue };
        if name == "main" {
            let body = code[at..].iter().find_map(|token| group(Some(token), Delimiter::Brace));
            main = body.map(Group::stream);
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
            makers.push(name.to_string());
        }
    }
    let called = |name: &&String| main.as_ref().is_some_and(|main| has_word(main.clone(), name));
    makers.iter().find(called).or(makers.first()).cloned()
}

/// The module `tests` in `code`, if there is one: what it holds, or none
/// when that is in another file.
fn module_of_tests(code: &[TokenTree]) -> Option<Option<Group>> {
    let at = code
        .windows(2)
        .position(|two| is_word(two.first(), "mod") && is_word(two.get(1), "tests"))?;
    Some(group(code.get(at + 2), Delimiter::Brace).cloned())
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
        Tests::File(_) => (source, format!("\n{test}"), ""),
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

/// Has the file `path` hold `source` at once, or else what it held.
fn replace(path: &Path, source: &str) -> Result<()> {
    let writing = || format!("writing {}", path.display());
    // What a link leads to is written, and not the link.
    let path = fs::canonicalize(path).context(writing)?;
    let beside = path.with_extension("rs.new");
    fs::write(&beside, source)
        .and_then(|()| fs::set_permissions(&beside, fs::metadata(&path)?.permissions()))
        .and_then(|()| fs::rename(&beside, &path))
        .inspect_err(|_| {
            // Half a file is no use to anybody.
            let _ = fs::remove_file(&beside);
        })
        .context(writing)
}

#[cfg(test)]
mod tests;
