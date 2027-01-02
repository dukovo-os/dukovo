// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's text, coded and this parser together: the colors come back, and
//! nothing that happens to a parser reaches the app.

#![forbid(unsafe_code)]

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use coded::parser::Parser;
use coded::serve::{REST, Service as Coded};
use dukui::merging::{Finding, Names, Rule, Rules, State as MergeState, Structure, names_after};
use dukui::prelude::Token as Color;
use dukui::{Decoration, Decorations, Edit, TextDocument};
use dukui_code::{Highlighter, Language, Plain, Service, Span, State, Token};

const PATIENCE: Duration = Duration::from_secs(60);

/// The tests end parsers, and a test is not to end another's.
static ONE: Mutex<()> = Mutex::new(());

/// A text in an editor.
struct App {
    document: TextDocument,
    colors: Highlighter,
    answers: Receiver<()>,
    _alone: MutexGuard<'static, ()>,
}

/// A coded that starts the parser of this package, as `name`.
fn coded(name: &str) -> PathBuf {
    coded_that_rests(name, &Arc::default())
}

/// A coded that has no parser to give while `rests`.
fn coded_that_rests(name: &str, rests: &Arc<AtomicBool>) -> PathBuf {
    coded_that_counts(name, rests, &Arc::default())
}

/// As [`coded_that_rests`], and `started` counts the parsers it gave.
fn coded_that_counts(name: &str, rests: &Arc<AtomicBool>, started: &Arc<AtomicUsize>) -> PathBuf {
    let (rests, started) = (Arc::clone(rests), Arc::clone(started));
    let socket = std::env::temp_dir().join(format!("code-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        let parser = Path::new(env!("CARGO_BIN_EXE_code-parser"));
        let start = Box::new(move |socket: OwnedFd| {
            if rests.load(Ordering::Acquire) {
                return Err(io::ErrorKind::ResourceBusy.into());
            }
            started.fetch_add(1, Ordering::AcqRel);
            Parser::start(parser, &socket)
        });
        Coded::new(listener, REST, start).unwrap().serve().unwrap();
    });
    socket
}

impl App {
    fn new(socket: &Path, language: Language, text: &str) -> App {
        let alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let document = TextDocument::from(text);
        let (tell, answers) = channel();
        let colors = Service::at(socket).highlighter(language, &document);
        let colors = colors.on_answer(move || {
            // The test may be over.
            let _ = tell.send(());
        });
        App { document, colors, answers, _alone: alone }
    }

    fn replace(&mut self, from: &str, to: &str) {
        let start = self.document.find(from).unwrap();
        self.document.apply(Edit::replace(start..start + from.len(), to)).unwrap();
        self.colors.changed(&self.document);
    }

    fn spans(&self) -> Vec<Span> {
        self.colors.spans(0..self.document.len().min(4000))
    }

    /// Waits until `is_so`.
    fn until(&self, what: &str, is_so: impl Fn(&App) -> bool) {
        let end = Instant::now() + PATIENCE;
        while !is_so(self) {
            let left = end.saturating_duration_since(Instant::now());
            assert!(self.answers.recv_timeout(left).is_ok(), "{what}: {:?}", self.colors.state());
        }
    }

    /// The words of the kind `token`.
    fn words(&self, token: Token) -> Vec<String> {
        let spans = self.spans().into_iter().filter(|span| span.token == token);
        spans.map(|span| self.document.slice(span.range).into_owned()).collect()
    }

    /// Of which kind is what comes first after `before`.
    fn kind_after(&self, before: &str) -> Option<Token> {
        let at = self.document.find(before).unwrap() + before.len();
        self.spans().into_iter().find(|span| span.range.start == at).map(|span| span.token)
    }
}

/// Ends the parsers that this process started.
fn end_parser() {
    let of_this = std::process::id().to_string();
    let ended = Command::new("pkill").args(["-KILL", "-P", &of_this, "code-parser"]).status();
    assert!(ended.unwrap().success(), "a parser ran");
}

#[test]
fn colors_folds_and_brackets_come_back_and_follow_what_is_typed() {
    let text = "fn main() {\n    let one = 1;\n}\n";
    let mut app = App::new(&coded("typed"), Language::Rust, text);
    assert_eq!((app.spans(), app.colors.state()), (vec![], State::Waiting));
    app.until("colored", |app| app.words(Token::Keyword) == ["fn", "let"]);
    assert_eq!(app.colors.state(), State::Colored);
    app.replace("one = 1", "one = \"1\"");
    app.until("a string", |app| !app.words(Token::String).is_empty());
    app.until("folds", |app| !app.colors.folds().is_empty());
    let fold = app.colors.folds()[0].clone();
    assert_eq!(app.document.slice(fold).lines().count(), 3);
    let open = app.document.find("{").unwrap();
    app.until("brackets", |app| app.colors.around(open..open).is_some());
    let (_, close) = app.colors.around(open..open).unwrap().brackets.unwrap();
    assert_eq!(app.document.slice(close), "}");
}

#[test]
fn a_parser_that_is_killed_in_the_middle_leaves_the_app_whole() {
    let mut text = "[\n".to_owned();
    while text.len() < 2 << 20 {
        text.push_str("  {\"name\": \"one\", \"size\": 12, \"is\": [true, null]},\n");
    }
    text.push_str("  0\n]\n");
    let mut app = App::new(&coded("killed"), Language::Json, &text);
    // It is at rest when it ends: another takes the text.
    app.until("colored", |app| app.words(Token::Key).len() > 100);
    app.until("folds", |app| !app.colors.folds().is_empty());
    let before = app.spans();
    end_parser();
    assert_eq!(app.spans(), before);
    app.replace("true", "12");
    app.until("the number", |app| app.kind_after("\"is\": [") == Some(Token::Number));
    // It is at work.
    app.replace("null", "[");
    end_parser();
    app.replace("[]}", "null]}");
    app.until("null again", |app| app.kind_after("[12, ") == Some(Token::Constant));
    assert_eq!(app.colors.state(), State::Colored);
    assert_eq!(app.document.len(), text.len() - 2);
}

/// As when coded is started again: an update does that.
#[test]
fn a_service_that_was_gone_for_a_moment_is_asked_again_at_once() {
    let rests = Arc::default();
    let app = App::new(&coded_that_rests("rests", &rests), Language::Json, "[1]");
    app.until("colored", |app| app.words(Token::Number) == ["1"]);
    rests.store(true, Ordering::Release);
    end_parser();
    app.until("plain", |app| app.colors.state() == State::Plain(Plain::NoService));
    rests.store(false, Ordering::Release);
    let since = Instant::now();
    app.until("colored again", |app| app.colors.state() == State::Colored);
    assert!(since.elapsed() < Duration::from_secs(30), "{:?}", since.elapsed());
}

#[test]
fn without_the_service_the_text_is_plain_and_says_so() {
    let mut app = App::new(Path::new("/nowhere/coded"), Language::Json, "[1]");
    assert!(app.spans().is_empty());
    let plain = State::Plain(Plain::NoService);
    app.until("plain", |app| app.colors.state() == plain);
    app.replace("1", "2");
    assert!(app.spans().is_empty() && app.colors.folds().is_empty());
    assert_eq!(app.colors.state(), plain);
}

/// Wakes the thread that waits for a task.
struct Waits(Thread);

impl Wake for Waits {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// What `task` ends with.
fn end_of<T>(task: impl Future<Output = T>) -> T {
    let waker = Waker::from(Arc::new(Waits(thread::current())));
    let mut task = pin!(task);
    let end = Instant::now() + PATIENCE;
    loop {
        if let Poll::Ready(value) = task.as_mut().poll(&mut Context::from_waker(&waker)) {
            return value;
        }
        thread::park_timeout(end.saturating_duration_since(Instant::now()));
        assert!(Instant::now() < end, "the task ends");
    }
}

/// Whether a parser of this process runs.
fn has_parser() -> bool {
    let of_this = std::process::id().to_string();
    Command::new("pgrep").args(["-P", &of_this, "code-parser"]).output().unwrap().status.success()
}

/// Waits until no parser of this process runs.
fn no_parser() {
    let end = Instant::now() + PATIENCE;
    while has_parser() {
        assert!(Instant::now() < end, "the parser ends");
        thread::sleep(Duration::from_millis(20));
    }
}

/// `places` of `document`, all in one color.
fn all_in(
    document: &TextDocument,
    color: Color,
    places: impl Iterator<Item = std::ops::Range<usize>>,
) -> Decorations {
    Decorations::new(document, places.map(|place| Decoration::new(place).color(color)))
}

#[test]
fn two_texts_are_colored_at_once_by_one_parser_which_ends_with_them() {
    let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let started = Arc::default();
    let service = Service::at(&coded_that_counts("once", &Arc::default(), &started));
    // Each is longer than what is asked for at a time.
    let numbers = TextDocument::from(format!("[{}1]\n", "1,".repeat(100_000)).as_str());
    let line = "// Words that are no code, and é, which is two bytes\n";
    let comments = TextDocument::from(line.repeat((3 << 19) / line.len()).as_str());
    let of_numbers = all_in(&numbers, Color::Warn, (0..=100_000).map(|at| 2 * at + 1..2 * at + 2));
    let starts = (0..comments.len()).step_by(line.len());
    let of_comments = all_in(&comments, Color::Muted, starts.map(|at| at..at + line.len() - 1));
    // A parser that gets little of a busy computer leaves parts of its answer
    // plain, so the two are asked for until they have all.
    let both_have_all = (0..50).any(|_| {
        let both = (service.colors("a/b.json", &numbers), service.colors("main.rs", &comments));
        let (mut left, right) = (pin!(both.0), both.1);
        assert!(left.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
        let (right, left) = (end_of(right), end_of(left));
        left == of_numbers && right == of_comments
    });
    assert!(both_have_all, "each number and each comment has its color");
    assert_eq!(started.load(Ordering::Acquire), 1);
    no_parser();
}

#[test]
fn a_task_that_is_dropped_ends_the_parser_and_one_without_a_service_ends_plain() {
    let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let service = Service::at(&coded("dropped"));
    let text = TextDocument::from("[1,\n".repeat(200_000).as_str());
    let mut task = Box::pin(service.colors("open.json", &text));
    assert!(task.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
    let end = Instant::now() + PATIENCE;
    while !has_parser() {
        assert!(Instant::now() < end, "a parser starts");
        thread::sleep(Duration::from_millis(5));
    }
    drop(task);
    no_parser();
    let nowhere = Service::at(Path::new("/nowhere/coded"));
    assert_eq!(end_of(nowhere.colors("open.json", &text)), Decorations::new(&text, []));
}

#[test]
fn one_parser_tells_the_lists_of_three_texts_and_the_errors_of_each_try() {
    let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let started = Arc::default();
    let service = Service::at(&coded_that_counts("merged", &Arc::default(), &started));
    let base = "use a::near;\n\nfn a() {\n    if b() {\n        c();\n    }\n    d();\n}\n";
    let one = base
        .replace("near;\n", "near;\nuse b::ship;\n")
        .replace("    }\n    d", "    } else { e(); }\n    d");
    let other = base
        .replace("near;\n", "near;\nuse c::tide;\n")
        .replace("    d();", "    else { f(); }\n    d();");
    let texts = [base, &one, &other].map(str::as_bytes);
    let merge = end_of(service.merged("a.rs", texts, &Rules::ALL));
    assert!(matches!(merge.state(0), MergeState::Filled { by: Rule::List, .. }));
    assert!(merge.text_so_far().text.starts_with(b"use a::near;\nuse b::ship;\nuse c::tide;\n\n"));
    // The lines beside each other do not read together.
    assert_eq!((merge.places(), merge.open()), (2, 1));
    assert_eq!(started.load(Ordering::Acquire), 1);
    no_parser();
}

/// coded starts four parsers for an app in a minute.
#[test]
fn files_that_are_merged_one_after_the_other_have_one_parser() {
    let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let started = Arc::default();
    let service = Service::at(&coded_that_counts("row", &Arc::default(), &started));
    for file in 0..12 {
        let text = |more: &str| format!("use a::near;\n{more}\nfn a{file}() {{}}\n");
        let texts = [text(""), text("use b::ship;\n"), text("use c::tide;\n")];
        let texts = [0, 1, 2].map(|text| texts[text].as_bytes());
        let merge = end_of(service.merged("a.rs", texts, &Rules::ALL));
        assert_eq!(merge.open(), 0, "file {file} was read by the grammar");
    }
    // One may be lost where the computer does something else for long.
    assert!(started.load(Ordering::Acquire) < 4);
    no_parser();
}

#[test]
fn the_names_of_four_texts_show_what_a_merge_brought_apart() {
    let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let started = Arc::default();
    let service = Service::at(&coded_that_counts("names", &Arc::default(), &started));
    let texts = [
        "fn near() {}\nfn a() {}\n",
        "fn close() {}\nfn a() {}\n",
        "fn near() {}\nfn a() { near() }\n",
        "fn close() {}\nfn a() { near() }\n",
    ];
    let asked = texts.map(|text| service.names("a.rs", &TextDocument::from(text)));
    let [base, one, other, result] = asked.map(end_of);
    let found = names_after(&[base], &[one], &[other], &[result]);
    assert!(matches!(&found[..], [Finding::Gone { renamed: Some(_), .. }]), "{found:?}");
    assert_eq!(started.load(Ordering::Acquire), 1);
    no_parser();
}

#[test]
fn a_question_that_nobody_waits_for_ends_the_parser_and_without_one_the_answer_is_empty() {
    let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let service = Service::at(&coded("unasked"));
    let text = TextDocument::from("fn a() {}\n".repeat(100_000).as_str());
    let asked = service.structure("a.rs", &text);
    let end = Instant::now() + PATIENCE;
    while !has_parser() {
        assert!(Instant::now() < end, "a parser starts");
        thread::sleep(Duration::from_millis(5));
    }
    drop(asked);
    no_parser();
    let nowhere = Service::at(Path::new("/nowhere/coded"));
    assert_eq!(end_of(nowhere.structure("a.rs", &text)), Structure::default());
    assert_eq!(end_of(nowhere.names("a.rs", &text)), Names::default());
    let texts = ["a\n", "a\nb\n", "a\nc\n"].map(str::as_bytes);
    let merge = end_of(nowhere.merged("a.rs", texts, &Rules::ALL));
    assert_eq!((merge.places(), merge.open()), (1, 1));
}
