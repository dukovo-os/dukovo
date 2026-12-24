// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `bundle develop --news` writes, shown as it comes (design 6).
//!
//! The app's text comes with the time it arrived, a refusal is said once,
//! and a command's output is written as the command wrote it, since a
//! script may read it. When a line of the app is missing from the terminal,
//! it is in the news that is no [`News`] of this version, which is passed
//! over. The pieces of a trace come between the lines, and are kept as they
//! are.

use std::collections::VecDeque;
use std::io::Write as _;

use dkv::develop::{News, Said, Told};
use serde::Deserialize;
use serde_json::json;

use crate::advice::Refusal;
use crate::machine::Stream;
use crate::outside::Lines;
use crate::played::{self, Played};
use crate::run::{advice, recorded};
use crate::say::{Say, Tone, printable};
use crate::times;
use crate::trace::Kept;

/// A line of the app's text is cut after this many bytes: wider than any
/// terminal, and small enough to keep a few hundred.
const TEXT_MOST: usize = 4096;
/// The last lines of a run that a report of a bad end holds.
const KEPT: usize = 200;
/// The line in which an app says that it reads its words and pictures anew
/// when it is sent SIGUSR1 (`dukui`'s `app::told`), which ends any other.
const HEARS: &str = "dukovo-hears: SIGUSR1";
/// The start of the line in which an app says that its first window shows
/// (`dukui`'s `app::desktop`). JSON follows.
const SHOWN: &str = "dukovo-shown: ";
/// The message of a panic is a few lines at most.
const WHY_MOST: usize = 2000;

/// How an app ended, as the news says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    /// Its exit code.
    pub code: i32,
    /// Why, when it ended badly.
    pub why: Option<String>,
    /// Return addresses at the end.
    pub frames: Vec<u64>,
}

/// What a run has been heard to do.
#[derive(Debug)]
pub struct Outcome {
    /// Whether the app started.
    pub started: bool,
    /// How it ended, if the news said.
    pub end: Option<End>,
    /// What it showed of the app's permissions, after the runs before it.
    pub seen: advice::Seen,
    /// The last lines of the run.
    pub log: Vec<String>,
    /// How far the app played the recording it began with.
    pub played: Option<Played>,
    /// Why the app's next version cannot go on where it stood.
    pub unkept: Option<String>,
    /// Whether the app said that it hears what `dukovo` tells it.
    pub heard: bool,
    /// The trace of the run, for one that asked for it.
    pub trace: Option<Kept>,
}

/// The app that is run, as far as showing its news goes.
#[derive(Clone, Debug)]
pub struct Shown {
    /// Where it runs, as news names it.
    pub machine: String,
    /// Whether it is a command, whose output is its own.
    pub command: bool,
    /// Whether it is told elsewhere that the app starts, shows itself and
    /// goes on where another stood.
    pub told: bool,
    /// Whether it was asked for its recording, or to begin with one: only
    /// then does what it says of that count, and what it asks for.
    pub asked: bool,
}

/// An app's first window, as the app says it.
#[derive(Clone, Copy, Debug, Deserialize)]
struct FirstFrame {
    /// How long after its start the app drew it.
    after_ms: u32,
    width: u32,
    height: u32,
}

impl FirstFrame {
    /// What `line` of an app's standard error says of it, if it does.
    fn read(line: &str) -> Option<FirstFrame> {
        serde_json::from_str(line.strip_prefix(SHOWN)?).ok()
    }
}

/// Shows a run's news as it comes.
#[derive(Debug)]
pub struct Log {
    say: Say,
    app: Shown,
    /// The news and what comes between.
    news: Told,
    /// What takes the pieces of a trace.
    trace: Option<Kept>,
    /// The lines of `bundle develop`'s own errors.
    errors: Lines,
    /// The app's text, which the news hands on in pieces.
    out: Lines,
    err: Lines,
    seen: advice::Seen,
    started: bool,
    shown: bool,
    end: Option<End>,
    played: Option<Played>,
    unkept: Option<String>,
    /// The test that it asks for.
    test: Option<recorded::Asked>,
    /// The process that hands signals on to the app.
    process: Option<u32>,
    /// Whether the app says that it hears SIGUSR1.
    hears: bool,
    kept: VecDeque<String>,
}

impl Log {
    /// Nothing heard yet of a run of `app`, whose permissions `seen` follows.
    #[must_use]
    pub fn new(say: Say, app: Shown, seen: advice::Seen) -> Log {
        let err = Lines::new(TEXT_MOST);
        let err = if app.asked { err.longer(recorded::ASKS, recorded::LONGEST) } else { err };
        Log {
            say,
            app,
            news: Told::default(),
            trace: None,
            errors: Lines::new(TEXT_MOST),
            out: Lines::new(TEXT_MOST),
            err,
            seen,
            started: false,
            shown: false,
            end: None,
            played: None,
            unkept: None,
            test: None,
            process: None,
            hears: false,
            kept: VecDeque::new(),
        }
    }

    /// Has `trace` take the pieces of the run's trace.
    #[must_use]
    pub fn tracing(self, trace: Option<Kept>) -> Log {
        Log { trace, ..self }
    }

    /// Whether the app has started.
    #[must_use]
    pub fn has_started(&self) -> bool {
        self.started
    }

    /// Whether the app's window is there, as far as somebody says so. An app
    /// that hears what it is told has opened it.
    #[must_use]
    pub fn has_shown(&self) -> bool {
        self.shown || self.hears
    }

    /// How far the app played the recording it began with, once it said so.
    #[must_use]
    pub fn played(&self) -> Option<&Played> {
        self.played.as_ref()
    }

    /// The process to send SIGUSR1 to, by which the app reads its words and
    /// pictures anew. None while the app does not say that it hears it.
    #[must_use]
    pub fn hears(&self) -> Option<u32> {
        self.process.filter(|_| self.hears)
    }

    /// The test that the app asked for since this was last called.
    pub fn take_test(&mut self) -> Option<recorded::Asked> {
        self.test.take()
    }

    /// Takes in what `bundle develop` wrote on `stream`.
    pub fn hear(&mut self, stream: Stream, bytes: &[u8]) {
        match stream {
            Stream::Out => {
                let mut news = Vec::new();
                let trace = &mut self.trace;
                self.news.take(bytes, |said| match said {
                    Said::Line(line) => {
                        news.extend(std::str::from_utf8(line).ok().and_then(News::read));
                    }
                    Said::Trace(piece) => {
                        if let Some(trace) = trace {
                            trace.put(piece);
                        }
                    }
                });
                for news in news {
                    self.on_news(news);
                }
            }
            Stream::Err => {
                let mut lines = Vec::new();
                self.errors.push(bytes, |line| lines.push(line.to_string()));
                for line in lines {
                    self.said_by_bundle(&line);
                }
            }
        }
    }

    /// Shows what is left without an end of line, and gives what was heard.
    #[must_use]
    pub fn finish(mut self) -> Outcome {
        let mut rest = Vec::new();
        self.errors.finish(|line| rest.push(line.to_string()));
        for line in rest {
            self.said_by_bundle(&line);
        }
        self.finish_text(Stream::Out);
        self.finish_text(Stream::Err);
        Outcome {
            started: self.started,
            end: self.end,
            seen: self.seen,
            log: self.kept.into(),
            played: self.played,
            unkept: self.unkept,
            heard: self.hears,
            trace: self.trace,
        }
    }

    fn on_news(&mut self, news: News) {
        if let Some(refusal) = self.seen.hear(&news).cloned() {
            self.on_refused(&refusal);
        }
        match news {
            News::Started { id, process, .. } => {
                self.process = process;
                // One that was started again by itself has yet to say so.
                (self.shown, self.hears, self.played) = (false, false, None);
                self.on_started(&id);
            }
            News::Out { text } => self.text(Stream::Out, &text),
            News::Err { text } => self.text(Stream::Err, &text),
            News::Refused(_) => {}
            News::Ended { code, why, frames, .. } => {
                let why = why.map(|why| {
                    let lines = why.lines().map(|line| printable(line, TEXT_MOST));
                    lines.collect::<Vec<_>>().join("\n").chars().take(WHY_MOST).collect()
                });
                self.end = Some(End { code, why, frames });
            }
        }
    }

    fn on_started(&mut self, id: &str) {
        self.started = true;
        if self.app.command || self.app.told {
            return;
        }
        let id = printable(id, TEXT_MOST);
        let id = id.strip_suffix(dkv::develop::SUFFIX).unwrap_or(&id);
        self.say.news(
            Tone::Good,
            "running",
            &format!("{id} on {}. Ctrl+C stops it", self.app.machine),
            &[("id", json!(id)), ("machine", json!(self.app.machine))],
        );
    }

    fn on_shown(&mut self, FirstFrame { after_ms, width, height }: FirstFrame) {
        self.shown = true;
        let text = format!("window open, {width} by {height}, first frame after {after_ms} ms");
        let clock = times::clock(times::now());
        self.keep(format!("{clock}  {text}"));
        if self.app.told {
            return;
        }
        self.say.lines(&self.say.tone(Tone::Faint, &format!("{clock}  {text}")));
        self.say.object(&json!({
            "kind": "shown", "time": clock,
            "after_ms": after_ms, "width": width, "height": height,
        }));
    }

    /// What `bundle develop` says itself: why it cannot run the app.
    fn said_by_bundle(&mut self, line: &str) {
        let line = printable(line, TEXT_MOST);
        self.keep(line.clone());
        if self.say.is_json() {
            self.say.object(&json!({"kind": "err", "text": line}));
        } else {
            // Nobody reads it when standard error is closed.
            let _ = writeln!(std::io::stderr().lock(), "{line}");
        }
    }

    fn text(&mut self, stream: Stream, text: &str) {
        let mut lines = Vec::new();
        let held = match stream {
            Stream::Out => &mut self.out,
            Stream::Err => &mut self.err,
        };
        held.push(text.as_bytes(), |line| lines.push(line.to_string()));
        for line in lines {
            self.show(stream, &line);
        }
    }

    fn finish_text(&mut self, stream: Stream) {
        let mut lines = Vec::new();
        let held = match stream {
            Stream::Out => &mut self.out,
            Stream::Err => &mut self.err,
        };
        held.finish(|line| lines.push(line.to_string()));
        for line in lines {
            self.show(stream, &line);
        }
    }

    /// Shows a line the app wrote.
    fn show(&mut self, stream: Stream, line: &str) {
        let of_the_past = self.app.asked && stream == Stream::Err;
        if of_the_past && let Some(test) = recorded::Asked::read(line, self.say) {
            self.test = test;
            return;
        }
        let line = plain_but_tabs(line);
        // Once: a second one is the app's own words.
        if stream == Stream::Err
            && !self.app.command
            && !self.shown
            && let Some(first) = FirstFrame::read(&line)
        {
            self.on_shown(first);
            return;
        }
        if of_the_past && line == HEARS {
            self.hears = true;
            return;
        }
        let clock = times::clock(times::now());
        self.keep(format!("{clock}  {line}"));
        if of_the_past
            && self.played.is_none()
            && let Some(played) = Played::read(&line)
        {
            if !self.app.told {
                played.say(self.say);
            }
            self.played = Some(played);
            return;
        }
        if of_the_past && let Some(why) = played::unkept(&line) {
            self.unkept = Some(why);
            return;
        }
        let kind = match stream {
            Stream::Out => "out",
            Stream::Err => "err",
        };
        if self.say.is_json() {
            self.say.object(&json!({"kind": kind, "time": clock, "text": line}));
        } else if !self.app.command {
            self.say.lines(&format!("{}  {line}", self.say.tone(Tone::Faint, &clock)));
        } else if stream == Stream::Out {
            self.say.lines(&line);
        } else {
            // Nobody reads it when standard error is closed.
            let _ = writeln!(std::io::stderr().lock(), "{line}");
        }
    }

    /// Says a refusal as it happens: `bundle develop` says each thing once.
    fn on_refused(&mut self, refusal: &Refusal) {
        let Refusal { permission, words, place, .. } = refusal;
        let place = place.as_ref();
        let at = place.map_or_else(String::new, |at| format!(", {}:{}", at.file, at.line));
        let clock = times::clock(times::now());
        let text = format!("refused: {permission}, {words}{at}");
        self.keep(format!("{clock}  {text}"));
        let time = self.say.tone(Tone::Faint, &clock);
        self.say.lines(&format!("{time}  {}", self.say.tone(Tone::Notice, &text)));
        self.say.object(&json!({
            "kind": "refused-now", "time": clock, "permission": permission, "words": words,
            "file": place.map(|at| &at.file), "line": place.map(|at| at.line),
        }));
    }

    fn keep(&mut self, line: String) {
        if self.kept.len() == KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(line);
    }
}

/// `line` without control characters, its tabs left.
fn plain_but_tabs(line: &str) -> String {
    let parts: Vec<String> = line.split('\t').map(|part| printable(part, TEXT_MOST)).collect();
    parts.join("\t")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use dkv::develop::Refused;

    use super::*;
    use crate::advice::{Advice, Place};
    use crate::say::{Form, hold};

    /// What an app writes when its window opens.
    const SHOWS: &str = "dukovo-shown: {\"after_ms\":41,\"width\":760,\"height\":480}\n";

    fn app() -> Shown {
        Shown { machine: "the test machine".into(), command: false, told: false, asked: false }
    }

    fn seen() -> advice::Seen {
        advice::Seen::new(Path::new(""), &[], Advice::default())
    }

    /// What a run of `app` shows and gives when it hears `news`, one line
    /// each.
    fn heard(app: Shown, news: &[News]) -> (Outcome, Vec<String>) {
        hold(|| {
            let mut log = Log::new(Say::uncolored(Form::Lines), app, seen());
            for one in news {
                log.hear(Stream::Out, format!("{}\n", one.line()).as_bytes());
            }
            log.finish()
        })
    }

    fn started() -> News {
        News::Started {
            id: "org.example.notes.dev".into(),
            name: "Notes".into(),
            version: "0.1.0".into(),
            process: None,
        }
    }

    fn refused(permission: Option<&str>, asked: bool) -> News {
        News::Refused(Refused {
            permission: permission.map(String::from),
            what: "connect to sync.example.org, port 443".into(),
            asked,
            frames: vec![1],
        })
    }

    /// A line as it is shown, without the time.
    fn after_time(line: &str) -> &str {
        line.split_once("  ").map_or(line, |(_, rest)| rest)
    }

    #[test]
    fn a_run_says_that_it_runs_when_its_window_opens_and_what_the_app_writes() {
        let news = [
            started(),
            News::Err { text: SHOWS.into() },
            News::Out { text: "one\ntw".into() },
            News::Out { text: "o\u{1b}[2J\tx".into() },
        ];
        let (outcome, said) = heard(app(), &news);
        assert_eq!(said[0], "running  org.example.notes on the test machine. Ctrl+C stops it");
        assert_eq!(after_time(&said[1]), "window open, 760 by 480, first frame after 41 ms");
        assert_eq!(after_time(&said[2]), "one");
        assert_eq!(after_time(&said[3]), "two [2J\tx");
        assert_eq!(said[2].find("  "), Some(8), "a time such as 21:41:07: {}", said[2]);
        assert!(outcome.started && outcome.end.is_none());
        assert_eq!(outcome.log.len(), 3);
    }

    #[test]
    fn the_window_is_said_once_for_each_start_and_never_of_a_command() {
        let shows = || News::Err { text: SHOWS.into() };
        let words = |app, news: &[News]| {
            let said = heard(app, news).1;
            said.iter().map(|line| after_time(line).to_owned()).collect::<Vec<_>>()
        };
        let window = "window open, 760 by 480, first frame after 41 ms";
        let said = words(app(), &[shows(), shows(), started(), shows()]);
        let runs = "org.example.notes on the test machine. Ctrl+C stops it";
        assert_eq!(said, [window, SHOWS.trim_end(), runs, window]);
        assert_eq!(words(app(), &[News::Out { text: SHOWS.into() }]), [SHOWS.trim_end()]);
        let no_json = "dukovo-shown: soon";
        assert_eq!(words(app(), &[News::Err { text: format!("{no_json}\n") }]), [no_json]);
        let command = Shown { command: true, ..app() };
        assert!(FirstFrame::read(SHOWS.trim_end()).is_some());
        assert_eq!(words(command, &[News::Out { text: SHOWS.into() }]), [SHOWS.trim_end()]);
    }

    #[test]
    fn a_refusal_is_said_as_it_happens_and_one_a_person_chose_is_not() {
        let news = [
            refused(Some("network.outbound"), false),
            refused(Some("network.local"), true),
            refused(None, false),
        ];
        let (_, said) = heard(app(), &news);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(
            after_time(&said[0]),
            "refused: network.outbound, connect to sync.example.org, port 443"
        );
    }

    #[test]
    fn a_refusal_has_its_line_for_a_person_and_for_a_program() {
        let place = Some(Place { file: "src/main.rs".into(), line: 33 });
        let (permission, words) = ("network.outbound".into(), "open a network connection".into());
        let refusal = Refusal { permission, words, count: 1, place };
        let said = |form| {
            let say = Say::uncolored(form);
            hold(|| Log::new(say, app(), seen()).on_refused(&refusal)).1.concat()
        };
        assert_eq!(
            after_time(&said(Form::Lines)),
            "refused: network.outbound, open a network connection, src/main.rs:33"
        );
        let object: serde_json::Value = serde_json::from_str(&said(Form::Json)).unwrap();
        assert_eq!((&object["file"], &object["line"]), (&json!("src/main.rs"), &json!(33)));
    }

    #[test]
    fn a_command_is_heard_in_its_own_words_without_times() {
        let command = Shown { command: true, ..app() };
        let news = [started(), News::Out { text: "42\n".into() }];
        assert_eq!(heard(command, &news).1, ["42"]);
    }

    #[test]
    fn how_the_app_ended_is_kept_and_news_of_a_later_version_is_passed_over() {
        let ended = News::Ended {
            code: 101,
            why: Some("panicked: no\u{7}\nsecond line".into()),
            frames: vec![7],
            refused: Vec::new(),
            used: vec!["display".into()],
        };
        let (outcome, said) = heard(app(), &[started(), ended]);
        let why = outcome.end.and_then(|end| end.why);
        assert_eq!(why.as_deref(), Some("panicked: no \nsecond line"));
        assert_eq!(outcome.seen.end().runs.len(), 1);
        assert_eq!(said.len(), 1);
        let (outcome, _) = hold(|| {
            let mut log = Log::new(Say::uncolored(Form::Quiet), app(), seen());
            log.hear(Stream::Out, b"{\"kind\":\"sang\"}\nno JSON\n");
            log.finish()
        });
        assert!(!outcome.started && outcome.end.is_none());
    }
}
