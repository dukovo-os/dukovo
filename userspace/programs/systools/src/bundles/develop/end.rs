// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why an app that ran from its developer's folder ended, in words
//! (`dkv::develop::News::Ended`): what it wrote as it panicked, what
//! reportd(8) keeps of its crash, or the signal that ended it.

use std::time::Duration;

use dkv::develop::News;

use crate::bundles::sheet;
use crate::reports::client::{Client, QUICK};
use crate::reports::protocol::{Crash, Kind, Request};
use crate::util::signal_name;

/// The status of a program that ended with a panic.
const PANICKED: i32 = 101;
/// The signals of which reportd keeps a crash.
const CRASHES: [i32; 7] = [
    libc::SIGILL,
    libc::SIGTRAP,
    libc::SIGABRT,
    libc::SIGBUS,
    libc::SIGFPE,
    libc::SIGSEGV,
    libc::SIGSYS,
];
/// How often reportd is asked for a crash, and how long apart: it has the
/// record as the program ends, and the words once it read the program's
/// symbols.
const TRIES: u32 = 20;
const APART: Duration = Duration::from_millis(100);
/// The most characters of why: some lines of a panic's message.
const WHY_MOST: usize = 1000;

/// What a run has seen of an app's permissions: how often each thing it was
/// refused was, in the order it was said, and those it used.
type Seen = (Vec<u32>, Vec<String>);

/// The signal that ended a program of the exit status `code`, if one did.
fn signal_of(code: i32) -> Option<i32> {
    code.checked_sub(128).filter(|signal| (1..=64).contains(signal))
}

/// That the app that was `process` ended with the status `code`, and why, as
/// far as the system tells: a crash as reportd has it, else the signal. With
/// a status of its own, none.
pub fn of(code: i32, process: u64, seen: Seen) -> News {
    let crash = signal_of(code)
        .filter(|signal| CRASHES.contains(signal))
        .and_then(|_| kept(process, &asks_reportd, APART));
    by_crash(code, crash, seen)
}

/// See [`of`]: with `crash`, what reportd keeps of it.
fn by_crash(code: i32, crash: Option<Crash>, (refused, used): Seen) -> News {
    let (why, frames) = match crash {
        Some(crash) => (Some(sheet::shown(&crash.what, WHY_MOST)), crash.frames),
        None => (signal_of(code).map(by_signal), Vec::new()),
    };
    News::Ended { code, why, frames, refused, used }
}

fn by_signal(signal: i32) -> String {
    match signal_name(signal) {
        Some(name) => format!("ended by SIG{name}"),
        None => format!("ended by signal {signal}"),
    }
}

/// The crashes reportd keeps of this person's; none when it does not say.
fn asks_reportd() -> Option<Vec<Crash>> {
    let request = Request { ask: "crashes".into(), ..Request::default() };
    Client::new().list(&request, QUICK).ok()
}

/// What reportd says of the crash of `process`, as `crashes` lists it, asked
/// again while it is not there.
fn kept(process: u64, crashes: &impl Fn() -> Option<Vec<Crash>>, apart: Duration) -> Option<Crash> {
    // A crash's ID is its time and its process.
    let ends = format!("-{process}");
    for _ in 0..TRIES {
        let of_it = |crash: &Crash| crash.kind == Kind::Signal && crash.id.ends_with(&ends);
        if let Some(crash) = crashes()?.into_iter().find(of_it) {
            return Some(crash);
        }
        std::thread::sleep(apart);
    }
    None
}

/// The last news of a run that ended with the status `code`: `said`, which
/// is what the system tells of it, with the message of the panic in `error`,
/// the end of what the app wrote to its standard error. An end that was
/// asked for (`stopped`) needs no reason.
pub fn last(code: i32, said: News, error: &str, stopped: bool) -> News {
    let News::Ended { why, frames, refused, used, .. } = said else { return said };
    let signal = signal_of(code);
    let ended_badly = code == PANICKED || signal.is_some();
    let why = match signal {
        _ if ended_badly && panic_in(error).is_some() => panic_in(error),
        Some(libc::SIGKILL) if stopped => {
            Some("killed, as it did not end when it was asked to".into())
        }
        Some(libc::SIGTERM | libc::SIGINT | libc::SIGHUP) if stopped => None,
        _ => why,
    };
    News::Ended { code, why, frames, refused, used }
}

/// The message of the last panic in `error`, what a program wrote to its
/// standard error, with its place: `panicked at src/main.rs:12:5: no such
/// file`.
fn panic_in(error: &str) -> Option<String> {
    let (_, last) = error.rsplit_once(" panicked at ")?;
    let mut lines = last.lines();
    let place = lines.next()?.trim_end_matches(':');
    let is_after =
        |line: &&str| !line.starts_with("note: ") && !line.starts_with("stack backtrace");
    let message: Vec<&str> = lines.take_while(is_after).map(str::trim).collect();
    let message = message.join(" ");
    let whole = match message.trim() {
        "" => format!("panicked at {place}"),
        message => format!("panicked at {place}: {message}"),
    };
    Some(sheet::shown(&whole, WHY_MOST))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn crash(id: &str, kind: Kind, what: &str) -> Crash {
        Crash {
            id: id.into(),
            kind,
            program: "notes".into(),
            version: None,
            service: None,
            user: 1000,
            at: 1,
            what: what.into(),
            signature: "3fa2c4d19e0b7a61".into(),
            seen: 1,
            reported: None,
            frames: vec![0x40, 0x80],
        }
    }

    fn ended(code: i32) -> News {
        of(code, 12, Seen::default())
    }

    fn why(news: News) -> Option<String> {
        match news {
            News::Ended { why, .. } => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_crash_is_the_one_of_its_process_once_reportd_has_it() {
        let asked = Cell::new(0);
        let crashes = || {
            asked.set(asked.get() + 1);
            let mut all = vec![
                crash("20261113T100211-40", Kind::Signal, "another's"),
                crash("20261113T100211-12", Kind::Panic, "a service's"),
            ];
            if asked.get() > 2 {
                all.push(crash("20261113T100212-12", Kind::Signal, "SIGSEGV in\u{1b} draw"));
            }
            Some(all)
        };
        let found = kept(12, &crashes, Duration::ZERO).unwrap();
        assert!(found.what.starts_with("SIGSEGV in"), "{found:?}");
        assert_eq!(asked.get(), 3);
        assert_eq!(kept(13, &crashes, Duration::ZERO), None, "it is asked for only so long");
        assert_eq!(kept(12, &|| None, Duration::ZERO), None);
        let News::Ended { why, frames, .. } = by_crash(139, Some(found), Seen::default()) else {
            unreachable!()
        };
        assert_eq!((why.as_deref(), frames), (Some("SIGSEGV in  draw"), vec![0x40, 0x80]));
    }

    #[test]
    fn an_end_with_a_status_of_its_own_has_no_reason_and_a_signal_is_named() {
        assert_eq!(why(ended(0)), None);
        assert_eq!(why(ended(3)), None);
        assert_eq!(why(ended(128 + libc::SIGKILL)).as_deref(), Some("ended by SIGKILL"));
        assert_eq!(why(ended(128 + 40)).as_deref(), Some("ended by signal 40"));
    }

    #[test]
    fn a_panics_message_is_why_an_app_ended_badly() {
        let error = "loading\nthread 'main' (7) panicked at src/main.rs:12:5:\nno such note\n  \
                     and more\nnote: run with `RUST_BACKTRACE=1` environment variable\n";
        let ends = |code, error| why(last(code, ended(code), error, false));
        let said = Some("panicked at src/main.rs:12:5: no such note and more".to_string());
        assert_eq!(ends(101, error), said);
        assert_eq!(ends(0, error), None, "a thread of it panicked, and it went on");
        assert_eq!(
            ends(101, "thread 'x' panicked at a.rs:1:1:\n").as_deref(),
            Some("panicked at a.rs:1:1")
        );
        assert_eq!(ends(101, "no panic"), None);
        // It aborts on a panic: the message says more than the signal.
        let aborted = News::Ended {
            code: 134,
            why: Some("SIGABRT in abort".into()),
            frames: vec![1],
            refused: vec![2],
            used: vec!["display".into()],
        };
        let News::Ended { why, frames, refused, used, .. } = last(134, aborted, error, false)
        else {
            panic!("it is an end");
        };
        assert_eq!((why, frames, refused, used), (said, vec![1], vec![2], vec!["display".into()]));
    }

    #[test]
    fn an_end_that_was_asked_for_has_no_reason_unless_it_was_killed() {
        let ends = |signal: i32| why(last(128 + signal, ended(128 + signal), "", true));
        assert_eq!(ends(libc::SIGTERM), None);
        assert_eq!(ends(libc::SIGHUP), None);
        assert!(ends(libc::SIGKILL).unwrap().contains("did not end when it was asked to"));
    }
}
