// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! coded with apps that ask it for parsers. cat(1) stands for the parser: it
//! waits at its socket until that is closed.

#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use coded::parser::Parser;
use coded::serve::Service;
use dukui_code_protocol::service::ask;
use sysapi::deadline::Deadline;
use sysapi::poll::wait_readable;

const PATIENCE: Duration = Duration::from_secs(20);

struct Coded {
    socket: PathBuf,
    /// Why it ended.
    thread: JoinHandle<std::io::Result<()>>,
}

impl Coded {
    /// The service of the test `name`, which rests after `rest`.
    fn new(name: &str, rest: Duration) -> Coded {
        Coded::with(name, move |service| service, rest)
    }

    /// The service, and what is dropped to have it end.
    fn until_told(name: &str) -> (Coded, OwnedFd) {
        let (told, tells) = sysapi::fd::pipe().unwrap();
        (Coded::with(name, move |service| service.until(told), Duration::from_mins(1)), tells)
    }

    fn with(
        name: &str,
        so: impl FnOnce(Service) -> Service + Send + 'static,
        rest: Duration,
    ) -> Coded {
        let socket = std::env::temp_dir().join(format!("coded-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let thread = std::thread::spawn(move || {
            let start = Box::new(|socket: OwnedFd| Parser::start(Path::new("/bin/cat"), &socket));
            so(Service::new(listener, rest, start)?).serve()
        });
        Coded { socket, thread }
    }

    fn connect(&self) -> UnixStream {
        UnixStream::connect(&self.socket).unwrap()
    }
}

fn parser(coded: &UnixStream) -> Option<UnixStream> {
    ask(Deadline::new(coded, PATIENCE).unwrap()).unwrap()
}

fn runs(parser: &UnixStream) -> bool {
    !wait_readable(parser, Duration::from_millis(100)).unwrap()
}

/// Waits until the parser at the other end is gone.
fn ends(mut parser: &UnixStream) {
    assert!(wait_readable(parser, PATIENCE).unwrap());
    assert_eq!(parser.read(&mut [0]).unwrap(), 0);
}

#[test]
fn a_parser_runs_as_long_as_its_app_is_connected() {
    let coded = Coded::new("connected", PATIENCE);
    let (app, other) = (coded.connect(), coded.connect());
    let its = parser(&app).unwrap();
    let others = parser(&other).unwrap();
    assert!(runs(&its) && runs(&others));
    drop(app);
    ends(&its);
    assert!(runs(&others));
}

#[test]
fn an_app_whose_parser_ended_gets_another_but_not_without_end() {
    let coded = Coded::new("again", PATIENCE);
    let app = coded.connect();
    let first = parser(&app).unwrap();
    let second = parser(&app).unwrap();
    ends(&first);
    assert!(runs(&second));
    // A parser that ended by itself is as one that runs.
    drop(second);
    assert!(parser(&app).is_some() && parser(&app).is_some());
    assert!(parser(&app).is_none(), "five in a minute");
    assert!(parser(&app).is_none());
}

#[test]
fn one_program_does_not_take_the_places_of_all() {
    let coded = Coded::new("many", PATIENCE);
    let apps: Vec<UnixStream> = (0..4).map(|_| coded.connect()).collect();
    // The answer says that it was taken in.
    assert!(parser(&apps[3]).is_some());
    ends(&coded.connect());
    // Closed, it would stay open while another test starts a parser: fork(2)
    // gives that all descriptors until it is cat(1).
    apps[3].shutdown(Shutdown::Both).unwrap();
    // It hears that one is gone before it takes in another.
    assert!(parser(&coded.connect()).is_some());
}

#[test]
fn who_says_anything_else_is_not_heard_any_more() {
    let coded = Coded::new("else", PATIENCE);
    let mut app = coded.connect();
    let its = parser(&app).unwrap();
    app.write_all(b"hello").unwrap();
    ends(&app);
    ends(&its);
    assert!(parser(&coded.connect()).is_some());
}

#[test]
fn it_ends_once_nobody_is_connected() {
    let coded = Coded::new("rest", Duration::from_millis(200));
    let app = coded.connect();
    let its = parser(&app).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(runs(&its) && !coded.thread.is_finished());
    drop(app);
    coded.thread.join().unwrap().unwrap();
}

#[test]
fn a_program_that_is_missing_is_no_parser() {
    let missing = UnixStream::pair().unwrap().0;
    assert!(Parser::start(Path::new("/nowhere/code-parser"), &missing.into()).is_err());
}

/// Spark does not see the parsers, which are in domains of their own.
#[test]
fn the_parsers_end_with_the_service_that_is_told_to_end() {
    let (coded, tells) = Coded::until_told("told");
    let app = coded.connect();
    let of_app = parser(&app).unwrap();
    assert!(runs(&of_app));
    drop(tells);
    ends(&of_app);
    coded.thread.join().unwrap().unwrap();
}
