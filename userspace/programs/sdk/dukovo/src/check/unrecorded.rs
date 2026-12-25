// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the app asks the clock or chance by itself, and not DukUI. A
//! recording holds what DukUI gave the app, so one that is played makes the
//! same answers again; what the app asks elsewhere has another answer each
//! time, and the app may go another way than it went (dukovo-check(7)).
//!
//! Only what DukUI runs is played: the methods of a component and of a
//! model, what is given a `Cx`, and what these call in the same file. A task
//! may ask what it likes, as its result comes in as a command, which the
//! recording holds.

mod calls;

use std::path::{Path, PathBuf};

use app_build::bundle::At;

use self::calls::{Call, Code, Function};
use super::{Finding, Level, Source, allowed, spot_in};

/// The rule's name.
pub(super) const RULE: &str = "unrecorded";

/// The traits whose methods DukUI runs.
const RUN_BY_DUKUI: [&str; 2] = ["Component", "Model"];

/// What a call asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// The time.
    Clock,
    /// A random number.
    Chance,
    /// A random ID.
    Id,
}

/// The functions that ask, by their whole paths.
const ASKS: [(&str, Asked); 11] = [
    ("chrono::Local::now", Asked::Clock),
    ("chrono::Utc::now", Asked::Clock),
    ("getrandom::fill", Asked::Chance),
    ("jiff::Timestamp::now", Asked::Clock),
    ("jiff::Zoned::now", Asked::Clock),
    ("rand::random", Asked::Chance),
    ("rand::rng", Asked::Chance),
    ("rand::thread_rng", Asked::Chance),
    ("std::time::Instant::now", Asked::Clock),
    ("std::time::SystemTime::now", Asked::Clock),
    ("uuid::Uuid::new_v4", Asked::Id),
];

/// The advice for each call in `sources`, the app's own files, that asks the
/// clock or chance where a recording is played. An app that is not made with
/// DukUI has no recordings.
pub(super) fn look(sources: &[Source]) -> Vec<Finding> {
    if !sources.iter().any(|source| source.text.contains("dukui::")) {
        return Vec::new();
    }
    let code: Vec<Code> = sources.iter().map(|source| code_of(&source.text)).collect();
    let for_tests: Vec<PathBuf> = sources
        .iter()
        .zip(&code)
        .flat_map(|(source, code)| code.tests.iter().flat_map(|name| files_of(&source.file, name)))
        .collect();
    let is_for_tests =
        |file: &Path| for_tests.iter().any(|tests| file.with_extension("").starts_with(tests));
    sources
        .iter()
        .zip(&code)
        .filter(|(source, _)| !is_for_tests(&source.file))
        .flat_map(|(source, code)| of_file(source, code))
        .collect()
}

/// What `text` calls, if it may ask or names modules for tests: to read a
/// whole file by its tokens takes far longer than to look for a word.
fn code_of(text: &str) -> Code {
    let mut last = ASKS.iter().filter_map(|(path, _)| path.rsplit("::").next());
    let matters = text.contains("cfg(") || last.any(|name| text.contains(name));
    if matters { calls::read(text) } else { Code::default() }
}

/// Where the module `name` of `file` may be, without its ending: beside a
/// crate's first file or a `mod.rs`, and else in the folder of its name.
fn files_of(file: &Path, name: &str) -> [PathBuf; 2] {
    [file.with_file_name(name), file.with_extension("").join(name)]
}

/// The findings of one file.
fn of_file(source: &Source, code: &Code) -> Vec<Finding> {
    let mut asking: Vec<(&Function, &Call, Asked)> = played(code)
        .flat_map(|function| function.calls.iter().map(move |call| (function, call)))
        .filter_map(|(function, call)| Some((function, call, asked(code, &call.path)?)))
        .collect();
    asking.sort_by_key(|(_, call, _)| (call.line, call.column));
    let allowed = allowed::marks(&source.text).allowed;
    let allowed: Vec<_> = allowed.iter().filter(|allowed| allowed.rule == RULE).collect();
    let spot = |line, column| spot_in(&source.text, &source.file, At { line, column });
    let findings = asking
        .iter()
        .filter(|(_, call, _)| !allowed.iter().any(|allowed| allowed.of.contains(&call.line)))
        .map(|(function, call, asked)| {
            let of = if *asked == Asked::Clock { "the clock" } else { "chance" };
            let what = format!(
                "`{}` asks {of} by itself, so the app may go another way when a recording is \
                 played",
                call.path.join("::")
            );
            Finding::new(Level::Advice, RULE, what)
                .found_at(spot(call.line, call.column))
                .fixed_by(instead(*asked, function))
        });
    let unused = allowed
        .iter()
        .filter(|allowed| !asking.iter().any(|(_, call, _)| allowed.of.contains(&call.line)))
        .map(|allowed| {
            let what = format!("`{RULE}` is allowed here, and nothing breaks it");
            Finding::new(Level::Advice, "unused-allow", what)
                .found_at(spot(allowed.line, 1))
                .fixed_by("Take the line away.")
        });
    findings.chain(unused).collect()
}

/// Whether DukUI runs `function` of a trait of its own.
fn is_of_dukui(function: &Function) -> bool {
    function.by.as_deref().is_some_and(|by| RUN_BY_DUKUI.contains(&by))
}

/// The functions of `code` that run again when a recording is played: those
/// that DukUI runs, and what they call in the same file.
fn played(code: &Code) -> impl Iterator<Item = &Function> {
    let is_run = |function: &Function| function.takes_cx || is_of_dukui(function);
    let mut is_played: Vec<bool> = code.functions.iter().map(is_run).collect();
    let mut pending: Vec<usize> = (0..is_played.len()).filter(|at| is_played[*at]).collect();
    while let Some(at) = pending.pop() {
        for call in &code.functions[at].calls {
            for (called, function) in code.functions.iter().enumerate() {
                if !is_played[called] && calls(&code.functions[at], call, function) {
                    is_played[called] = true;
                    pending.push(called);
                }
            }
        }
    }
    code.functions.iter().zip(is_played).filter_map(|(function, is)| is.then_some(function))
}

/// Whether `call`, in `from`, is of `function`.
fn calls(from: &Function, call: &Call, function: &Function) -> bool {
    match call.path.as_slice() {
        [name] => function.of.is_none() && *name == function.name,
        [.., of, name] => {
            let of = if of == "Self" { from.of.as_ref() } else { Some(of) };
            of.is_some() && of == function.of.as_ref() && *name == function.name
        }
        [] => false,
    }
}

/// What a call of `path` asks for, if it asks. A name that two parts of the
/// file use for different things tells nothing.
fn asked(code: &Code, path: &[String]) -> Option<Asked> {
    let find = |path: &str| ASKS.iter().find(|(asks, _)| *asks == path).map(|(_, asked)| *asked);
    let whole = |start: &[String], rest: &[String]| find(&[start, rest].concat().join("::"));
    let (first, rest) = path.split_first()?;
    let mut named = code.uses.iter().filter(|(name, _)| name == first).map(|(_, of)| of);
    match named.next() {
        Some(of) => {
            let asked = whole(of, rest)?;
            named.all(|other| whole(other, rest) == Some(asked)).then_some(asked)
        }
        None => {
            find(&path.join("::")).or_else(|| code.globs.iter().find_map(|glob| whole(glob, path)))
        }
    }
}

/// What `function` is to do instead.
fn instead(asked: Asked, function: &Function) -> &'static str {
    // One that is given no `Cx`, as `view`.
    let is_view = is_of_dukui(function);
    match asked {
        Asked::Clock if function.takes_cx => {
            "Use `cx.now()`: a recording holds the time, and a test can set it."
        }
        Asked::Clock if is_view => {
            "Use `dukui::system::now()`: a recording holds the time, and a test can set it."
        }
        Asked::Clock => {
            "Take the time as an argument, from `cx.now()` or, in a view, \
             `dukui::system::now()`."
        }
        Asked::Chance if function.takes_cx => {
            "Use `cx.random()`, or seed a generator with it: it gives the same again when a \
             recording is played."
        }
        Asked::Chance if is_view => {
            "Draw it in `run`, with `cx.random()`, and keep it in the component."
        }
        Asked::Chance => "Take the number as an argument, from `cx.random()`.",
        Asked::Id if function.takes_cx => {
            "Use `Uuid::from_u128(cx.new_id())`: it gives the same again when a recording is \
             played."
        }
        Asked::Id if is_view => {
            "Make it in `run`, with `cx.new_id()`, and keep it in the component."
        }
        Asked::Id => "Take the ID as an argument, from `cx.new_id()`.",
    }
}

#[cfg(test)]
mod tests;
