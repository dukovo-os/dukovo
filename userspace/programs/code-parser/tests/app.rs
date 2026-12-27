// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's text, coded and this parser together: the colors come back, and
//! nothing that happens to a parser reaches the app.

#![forbid(unsafe_code)]

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use coded::parser::Parser;
use coded::serve::{REST, Service as Coded};
use dukui::{Edit, TextDocument};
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
    let rests = Arc::clone(rests);
    let socket = std::env::temp_dir().join(format!("code-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        let parser = Path::new(env!("CARGO_BIN_EXE_code-parser"));
        let start = Box::new(move |socket: OwnedFd| {
            if rests.load(Ordering::Acquire) {
                return Err(io::ErrorKind::ResourceBusy.into());
            }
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
