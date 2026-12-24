// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

fn source(file: &str, text: &str) -> Source {
    Source { file: file.into(), text: text.into() }
}

/// What is said of `text`, an app of one file: each finding as its rule, its
/// line and column, and what it names.
fn said(text: &str) -> Vec<String> {
    let findings = look(&[source("src/main.rs", &format!("use dukui::prelude::*;\n{text}"))]);
    findings.iter().map(told).collect()
}

fn told(finding: &Finding) -> String {
    let line = finding.place.as_ref().unwrap().line - 1;
    let named = finding.message.split('`').nth(1).unwrap();
    format!("{} {line}:{} {named}", finding.rule, finding.column.unwrap())
}

/// What is said of `code`, which `run` does.
fn in_run(code: &str) -> Vec<String> {
    said(&format!(
        "use std::time::Instant;\nimpl Component for Notes {{\nfn run(&mut self, command: \
         NotesCommand, cx: &mut Cx<Notes>) {{\n{code}\n}}\n}}"
    ))
}

#[test]
fn a_call_that_asks_the_clock_or_chance_is_named_by_whatever_path() {
    for (uses, call) in [
        ("use std::time::Instant;", "Instant::now"),
        ("use std::time::SystemTime;", "SystemTime::now"),
        ("use std::{fmt, time::{self, Duration}};", "time::SystemTime::now"),
        ("use std::time::{Duration, Instant as Moment};", "Moment::now"),
        ("use std::time::*;", "Instant::now"),
        ("", "std::time::Instant::now"),
        ("", "::std::time::Instant::now"),
        ("use jiff::{Timestamp, Zoned};", "Timestamp::now"),
        ("use jiff::Zoned;", "Zoned::now"),
        ("use chrono::prelude::*;\nuse chrono::Local;", "Local::now"),
        ("", "chrono::Utc::now"),
        ("use rand::random;", "random"),
        ("", "rand::rng"),
        ("use rand::{Rng, thread_rng};", "thread_rng"),
        ("", "getrandom::fill"),
        ("use uuid::Uuid;", "Uuid::new_v4"),
    ] {
        let start = uses.lines().count();
        let text = format!("{uses}\nfn add(cx: &mut Cx<Notes>) {{\n    let a = {call}(b);\n}}");
        let named = call.trim_start_matches("::");
        let column = 13 + call.len() - named.len();
        let wanted = format!("unrecorded {}:{column} {named}", start.max(1) + 2);
        assert_eq!(said(&text), [wanted], "{call}");
    }
}

#[test]
fn a_name_of_something_else_asks_nothing() {
    for uses in [
        "use web_time::Instant;",
        "use crate::clock::Instant;",
        "struct Instant;",
        "use std::time::Duration;",
        // Two modules of the file, each with its own.
        "use std::time::Instant;\nmod a { use web_time::Instant; }",
    ] {
        let text = format!("{uses}\nfn add(cx: &mut Cx<Notes>) {{ Instant::now(); }}");
        assert_eq!(said(&text), [""; 0], "{uses}");
    }
    let other = "fn add(cx: &mut Cx<Notes>) { cx.now(); system::now(); self.rng.random(); }";
    assert_eq!(said(other), [""; 0]);
}

#[test]
fn a_call_is_found_wherever_run_makes_it() {
    for code in [
        "self.at = Some(Instant::now());",
        "if a || b { Instant::now(); }",
        "match a { Some(1 | 2) | None => Instant::now(), _ => b }",
        "let a = Notes { at: Instant::now(), ..Notes::default() };",
        "let a = vec![1, Instant::now()];",
        "cx.spawn(load(Instant::now()), NotesCommand::Loaded);",
        "self.at.get_or_insert_with(Instant::now);",
        "let a = self.at.unwrap_or_else(|| Instant::now());",
        "Option::map(a, |a| Instant::now());",
        "for a in b.iter().map(|b: &B| -> C { c(b, Instant::now()) }) {}",
        "let a = b.map(|b| b.c(|| 1, d)).then(|| Instant::now());",
        "let a = move || 1; Instant::now();",
        "let a = |b| Few::<A, B>::new(b); Instant::now();",
        "let a = b.collect::<Result<A, B>>().unwrap_or(Instant::now());",
        "async fn a() {} Instant::now();",
    ] {
        let found = in_run(code);
        assert!(matches!(found.as_slice(), [one] if one.ends_with("Instant::now")), "{code}");
    }
}

#[test]
fn what_a_task_a_thread_or_a_later_closure_asks_is_right() {
    for code in [
        "cx.spawn(async move { load(Instant::now()).await }, NotesCommand::Loaded);",
        "cx.spawn(async { Instant::now() }, NotesCommand::Loaded);",
        "cx.spawn_blocking(move || Instant::now(), NotesCommand::Loaded);",
        "cx.spawn_blocking(Instant::now, NotesCommand::Loaded);",
        "cx.stream(ticks(|| Instant::now()), NotesCommand::Ticked);",
        "cx.run_apart(|| Instant::now());",
        "std::thread::spawn(move || { let a = Instant::now(); a });",
        "cx.spawn(load().map(|a| (a, Instant::now())), NotesCommand::Loaded);",
        "cx.stream((a, b.map(Instant::now)), NotesCommand::Loaded);",
        "let work = move || Few::<A, B>::new(Instant::now()); cx.spawn_blocking(work, a);",
        "let work = async move |a: A| { Instant::now() }; cx.spawn(work, a);",
        "let work = |a: A| -> Result<A, B> { Instant::now() };",
        "match a { B => |a| Instant::now(), _ => return || Instant::now() }",
        "let at: fn() -> Instant = Instant::now;",
        "async fn load() { Instant::now(); }",
    ] {
        assert_eq!(in_run(code), [""; 0], "{code}");
    }
}

#[test]
fn a_function_counts_when_dukui_or_one_that_counts_runs_it() {
    let text = "use std::time::Instant;
impl Component for Notes {
    fn view(&self) -> Element<NotesCommand> { self.age(); text(day(1)) }
}
impl Notes {
    fn new() -> Notes { Notes { at: Instant::now() } }
    fn age(&self) -> u64 { Self::since(Instant::now()) }
    fn since(at: Instant) -> u64 { Instant::now() - at }
    fn unused(&self) { Instant::now(); }
    fn open(&self, cx: &mut Cx<Notes>) { Other::new(); self.notes.unused(); }
}
impl Other {
    fn new() -> Other { Other(Instant::now()) }
    fn age(&self) { Instant::now(); }
}
impl<T: Into<A>> Model for Store<T> where T: Few<{ 1 }>, {
    fn command_state(&self, command: &StoreCommand) -> CommandState { Instant::now() }
}
fn day<F: Fn(u32) -> u32>(count: u32) -> u64 { Instant::now() }
fn unused() { Instant::now(); }
fn change(tasks: &Tasks, cx: &mut ModelCx<Tasks>) { Instant::now(); }
fn poll(cx: &mut Context<'_>) { Instant::now(); }
fn main() -> dukui::Result { Instant::now(); notes().launch() }
";
    let lines: Vec<_> =
        said(text).iter().map(|said| said.split([' ', ':']).nth(1).unwrap().to_string()).collect();
    assert_eq!(lines, ["7", "8", "13", "17", "19", "21"]);
}

#[test]
fn tests_and_previews_may_ask() {
    let asks = "use std::time::Instant;\nfn add(cx: &mut Cx<Notes>) { Instant::now(); }";
    for text in [
        format!("#[cfg(test)]\nmod tests {{ {asks} }}"),
        format!("#[cfg(all(test, unix))]\nmod tests {{ {asks} }}"),
        format!("#![cfg(test)]\n{asks}"),
        asks.replace("fn add", "#[dukui::preview(golden)]\nfn add"),
        asks.replace("fn add", "#[test]\nfn add"),
    ] {
        assert_eq!(said(&text), [""; 0], "{text}");
    }
    let not = format!("#[cfg(not(test))]\nmod a {{ {asks} }}");
    assert_eq!(said(&not).len(), 1);

    let of = |main: &str, file: &str| {
        let main = format!("use dukui::prelude::*;\n{main}");
        look(&[source("src/main.rs", &main), source(file, asks)]).len()
    };
    for (main, file, count) in [
        ("#[cfg(test)]\nmod tests;", "src/tests.rs", 0),
        ("#[cfg(test)]\nmod tests;", "src/tests/files.rs", 0),
        ("#[cfg(test)]\nmod tests;", "src/tests_of_mine.rs", 1),
        ("#[cfg(test)]\nmod tests;\nmod store;", "src/store.rs", 1),
        ("mod tests;", "src/tests.rs", 1),
    ] {
        assert_eq!(of(main, file), count, "{main} {file}");
    }
}

#[test]
fn a_place_is_let_through_with_a_reason_for_as_long_as_it_asks() {
    let asks = "use std::time::Instant;
#[dukui::allow(unrecorded, reason = \"it is only logged\")]
fn add(cx: &mut Cx<Notes>) { Instant::now(); }";
    assert_eq!(said(asks), [""; 0]);
    let another = asks.replace("unrecorded", "contrast");
    assert_eq!(said(&another), ["unrecorded 3:30 Instant::now"]);
    let idle = asks.replace("Instant::now()", "cx.now()");
    assert_eq!(said(&idle), ["unused-allow 2:1 unrecorded"]);
}

#[test]
fn it_says_what_to_use_where_the_call_is() {
    let of = |text: &str| {
        let text = format!("use dukui::prelude::*;\n{text}");
        let findings = look(&[source("src/main.rs", &text)]);
        let [finding] = findings.as_slice() else { panic!("{findings:?}") };
        assert_eq!(finding.level, Level::Advice);
        finding.fix.clone().unwrap()
    };
    let run = |call: &str| of(&format!("fn add(cx: &mut Cx<Notes>) {{ {call}(); }}"));
    let view =
        |call: &str| of(&format!("impl Component for Notes {{ fn view(&self) {{ {call}(); }} }}"));
    let helper = |call: &str| {
        of(&format!("fn add(cx: &mut Cx<Notes>) {{ now(); }}\nfn now() {{ {call}(); }}"))
    };
    let (clock, chance, id) = ("std::time::Instant::now", "rand::rng", "uuid::Uuid::new_v4");
    assert!(run(clock).starts_with("Use `cx.now()`"));
    assert!(view(clock).starts_with("Use `dukui::system::now()`"));
    assert!(helper(clock).starts_with("Take the time as an argument"));
    assert!(run(chance).starts_with("Use `cx.random()`"));
    assert!(view(chance).starts_with("Draw it in `run`"));
    assert!(helper(chance).starts_with("Take the number as an argument"));
    assert!(run(id).contains("cx.new_id()"));
    assert!(view(id).starts_with("Make it in `run`"));
    assert!(helper(id).starts_with("Take the ID as an argument"));
}

#[test]
fn an_app_without_dukui_and_a_file_that_is_no_rust_say_nothing() {
    let asks = "fn add(cx: &mut Cx<Notes>) { std::time::Instant::now(); }";
    assert_eq!(look(&[source("src/main.rs", asks)]), []);
    assert_eq!(said(&format!("{asks} }}")), [""; 0]);
    assert_eq!(said("fn add(cx: &mut Cx<Notes>) { Instant::now(").len(), 0);
}

#[test]
fn brackets_within_brackets_take_no_stack() {
    let depth = 100_000;
    let (open, close) = ("{".repeat(depth), "}".repeat(depth));
    let text =
        format!("fn add(cx: &mut Cx<Notes>) {{ {open} std::time::Instant::now(); {close} }}");
    assert_eq!(said(&text).len(), 1);
}
