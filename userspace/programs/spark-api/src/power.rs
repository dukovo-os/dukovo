// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is said at Spark's power socket (spark(8), ADR 1182): who puts the
//! machine to sleep, who hears of it before and after, who keeps it awake,
//! and who hears that it is about to shut down.
//!
//! A client writes one [`Request`] on a line. `sleep` is answered once the
//! machine is awake again, by [`woke`]'s line or an `error:`. `awake` is
//! answered `ok:` at once and keeps the machine from sleeping by itself
//! until the connection closes, so that a program that ends or fails lets
//! go of it. `watch` stays open too: Spark writes [`Event`]s on it, and the
//! client answers with [`Reply`]s. `status` is answered with a [`Status`] as
//! a line of JSON.
//!
//! Nothing here opens the socket, so that these rules are tested on the
//! host; Spark's side is the `power-sleep` boot test.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::{self, Display, Formatter};

use serde::{Deserialize, Serialize};

/// The socket. Anyone may connect: Spark decides by who asks.
pub const SOCKET: &str = "/system/live/spark/power";

/// The longest name `awake` takes, in bytes.
pub const WHO_MOST: usize = 64;

/// The longest reason it takes, in bytes.
pub const WHY_MOST: usize = 200;

/// How long Spark waits for the watchers to get ready before the machine
/// sleeps without the word of those that have not, in seconds.
pub const READY_WITHIN: u64 = 5;

/// How long Spark waits for the watchers to get ready before it stops the
/// services for a shutdown, a restart or a halt, in seconds. What a person
/// has open closes in that time.
pub const SHUT_DOWN_WITHIN: u64 = 10;

/// How long a watcher that hears the power button has to take a press
/// before Spark powers the machine off for it, in seconds.
pub const TAKEN_WITHIN: u64 = 3;

/// A request, as a line of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// `sleep [for=SECONDS] [idle]`.
    Sleep(Sleep),
    /// `watch [button]`: to hear when the machine sleeps, wakes and shuts
    /// down, and with `button` each press of the power button.
    Watch {
        /// Whether the presses of the power button go to it.
        button: bool,
    },
    /// `awake WHO: WHY`: the machine does not go to sleep by itself while
    /// this connection is open.
    Awake {
        /// Who asks, in a word or a few.
        who: String,
        /// What it is doing.
        why: String,
    },
    /// `status`.
    Status,
}

/// How the machine is to sleep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sleep {
    /// After how many seconds it wakes by itself; without, it does not.
    pub for_seconds: Option<u64>,
    /// Whether nobody asked for it, and the machine is only idle: `awake`
    /// keeps it from that alone.
    pub idle: bool,
}

impl Request {
    /// The request on `line`, or what is wrong with it.
    pub fn parse(line: &str) -> Result<Request, String> {
        let line = line.trim();
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "sleep" => sleep(rest).map(Request::Sleep),
            "watch" => match rest.trim() {
                "" => Ok(Request::Watch { button: false }),
                "button" => Ok(Request::Watch { button: true }),
                other => Err(format!("watch takes `button` or nothing, not `{other}`")),
            },
            "awake" => awake(rest),
            "status" if rest.is_empty() => Ok(Request::Status),
            "" => Err("an empty request".to_string()),
            other => Err(format!("the power socket does not know `{other}`")),
        }
    }
}

impl Display for Request {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Request::Sleep(sleep) => {
                f.write_str("sleep")?;
                if let Some(seconds) = sleep.for_seconds {
                    write!(f, " for={seconds}")?;
                }
                if sleep.idle { f.write_str(" idle") } else { Ok(()) }
            }
            Request::Watch { button: false } => f.write_str("watch"),
            Request::Watch { button: true } => f.write_str("watch button"),
            Request::Awake { who, why } => write!(f, "awake {who}: {why}"),
            Request::Status => f.write_str("status"),
        }
    }
}

/// The words after `sleep`.
fn sleep(words: &str) -> Result<Sleep, String> {
    let mut asked = Sleep::default();
    for word in words.split_whitespace() {
        match word.split_once('=') {
            Some(("for", seconds)) => match seconds.parse() {
                Ok(seconds) if seconds > 0 => asked.for_seconds = Some(seconds),
                _ => return Err(format!("`{seconds}` is not a number of seconds from 1 on")),
            },
            None if word == "idle" => asked.idle = true,
            _ => return Err(format!("sleep takes for=SECONDS and idle, not `{word}`")),
        }
    }
    Ok(asked)
}

/// The words after `awake`. They are shown to people and written to the
/// log, so each is a line of plain letters.
fn awake(words: &str) -> Result<Request, String> {
    let Some((who, why)) = words.split_once(':') else {
        return Err("awake takes WHO: WHY".to_string());
    };
    let (who, why) = (who.trim(), why.trim());
    let plain = |text: &str, most: usize| {
        !text.is_empty() && text.len() <= most && !text.chars().any(char::is_control)
    };
    if !plain(who, WHO_MOST) {
        return Err(format!("who asks is a name of 1 to {WHO_MOST} bytes"));
    }
    if !plain(why, WHY_MOST) {
        return Err(format!("why is a line of 1 to {WHY_MOST} bytes"));
    }
    Ok(Request::Awake { who: who.to_string(), why: why.to_string() })
}

/// Why the machine woke.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Woken {
    /// The time it was to sleep for was over.
    Timer,
    /// The power button was pressed.
    PowerButton,
    /// The lid was opened.
    Lid,
    /// A key or a mouse button was pressed.
    Key,
    /// A battery ran low.
    Battery,
    /// The machine itself needs to run: it is too hot, or its host or its
    /// uninterruptible power supply asks it to shut down.
    System,
}

impl Woken {
    /// Each reason.
    pub const ALL: [Woken; 6] =
        [Woken::Timer, Woken::PowerButton, Woken::Lid, Woken::Key, Woken::Battery, Woken::System];

    /// The reason's word on the socket, and in [`Status`].
    pub fn word(self) -> &'static str {
        match self {
            Woken::Timer => "timer",
            Woken::PowerButton => "power-button",
            Woken::Lid => "lid",
            Woken::Key => "key",
            Woken::Battery => "battery",
            Woken::System => "system",
        }
    }

    /// The reason `word` names.
    pub fn named(word: &str) -> Option<Woken> {
        Woken::ALL.into_iter().find(|woken| woken.word() == word)
    }

    /// The reason in words that follow "woken by".
    pub fn words(self) -> &'static str {
        match self {
            Woken::Timer => "its timer",
            Woken::PowerButton => "the power button",
            Woken::Lid => "the lid",
            Woken::Key => "a key or a mouse button",
            Woken::Battery => "a low battery",
            Woken::System => "the machine itself",
        }
    }
}

/// What Spark tells a watcher, as a line of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The machine is about to sleep: the watcher does what it must first
    /// and answers [`Reply::Ready`], within [`READY_WITHIN`].
    Sleep,
    /// The machine woke after this many seconds, or did not get to sleep
    /// if there is no reason.
    Woke(Option<(Woken, u64)>),
    /// The power button was pressed: the watcher answers [`Reply::Taken`]
    /// within [`TAKEN_WITHIN`] and decides what it does.
    Button,
    /// The machine is about to power off, restart or halt, and every
    /// service runs yet: the watcher does what it must first and answers
    /// [`Reply::Ready`], within [`SHUT_DOWN_WITHIN`]. Nothing calls it off.
    ShutDown,
}

impl Event {
    /// The event on `line`; none if it is one of a later Spark.
    pub fn parse(line: &str) -> Option<Event> {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            ["sleep"] => Some(Event::Sleep),
            ["button"] => Some(Event::Button),
            ["shut-down"] => Some(Event::ShutDown),
            ["woke"] => Some(Event::Woke(None)),
            ["woke", reason, seconds] => {
                Some(Event::Woke(Some((Woken::named(reason)?, seconds.parse().ok()?))))
            }
            _ => None,
        }
    }
}

impl Display for Event {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Event::Sleep => f.write_str("sleep"),
            Event::Button => f.write_str("button"),
            Event::ShutDown => f.write_str("shut-down"),
            Event::Woke(None) => f.write_str("woke"),
            Event::Woke(Some((woken, seconds))) => write!(f, "woke {} {seconds}", woken.word()),
        }
    }
}

/// What a watcher answers, as a line of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The machine may sleep or shut down: `ready [low=PERCENT]`.
    Ready {
        /// How many percent of its battery wake it when no charger is
        /// plugged in, as the watcher does something then; 0 for none.
        low: u32,
    },
    /// The press of the power button is the watcher's to act on.
    Taken,
}

impl Reply {
    /// The reply on `line`.
    pub fn parse(line: &str) -> Option<Reply> {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            ["taken"] => Some(Reply::Taken),
            ["ready"] => Some(Reply::Ready { low: 0 }),
            ["ready", low] => {
                let low = low.strip_prefix("low=")?.parse().ok()?;
                (low <= 100).then_some(Reply::Ready { low })
            }
            _ => None,
        }
    }
}

impl Display for Reply {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Reply::Taken => f.write_str("taken"),
            Reply::Ready { low: 0 } => f.write_str("ready"),
            Reply::Ready { low } => write!(f, "ready low={low}"),
        }
    }
}

/// The answer to a `sleep`, once the machine is awake again: `ok: woke
/// REASON SECONDS`.
pub fn woke(woken: Woken, seconds: u64) -> String {
    format!("ok: {}\n", Event::Woke(Some((woken, seconds))))
}

/// What `answer`, to a `sleep`, says: why the machine woke and after how
/// many seconds, or why it did not sleep.
pub fn woken(answer: &str) -> Result<(Woken, u64), String> {
    let line = answer.trim_end();
    if let Some(Event::Woke(Some(woke))) = line.strip_prefix("ok: ").and_then(Event::parse) {
        return Ok(woke);
    }
    match line.strip_prefix("error: ") {
        Some(why) => Err(why.to_string()),
        None => Err(format!("Spark answered `{line}`")),
    }
}

/// The answer to `status`. A client ignores the fields it does not know.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// Who keeps the machine from going to sleep by itself, the oldest
    /// first.
    pub awake: Vec<Hold>,
    /// How often the machine has slept since it started.
    pub sleeps: u64,
    /// Its last sleep, if it has slept since it started.
    pub last: Option<Last>,
}

/// An `awake` that is out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hold {
    /// Who asked, in its own words.
    pub who: String,
    /// What it is doing, in its own words.
    pub why: String,
    /// The process that asked.
    pub pid: u64,
    /// The user it acts for.
    pub user: u32,
}

/// A sleep that is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    /// When the machine woke, in seconds since 1970.
    pub woke_at: u64,
    /// What woke it.
    pub woken_by: Woken,
    /// How long it slept, in seconds.
    pub seconds: u64,
    /// For how much of that its processors all rested, in seconds: the
    /// rest went to interrupts that were no reason to wake.
    pub at_rest: u64,
}

impl Status {
    /// The document as a line of JSON.
    pub fn to_line(&self) -> String {
        match serde_json::to_string(self) {
            Ok(json) => format!("{json}\n"),
            Err(err) => format!("error: {err}\n"),
        }
    }

    /// The document `answer` holds, or why there is none.
    pub fn read(answer: &str) -> Result<Status, String> {
        if let Some(why) = answer.strip_prefix("error: ") {
            return Err(why.trim_end().to_string());
        }
        serde_json::from_str(answer).map_err(|err| format!("Spark's answer does not read: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn a_request_reads_as_it_is_written() {
        let all = [
            (Request::Sleep(Sleep::default()), "sleep"),
            (Request::Sleep(Sleep { for_seconds: Some(3600), idle: true }), "sleep for=3600 idle"),
            (Request::Watch { button: false }, "watch"),
            (Request::Watch { button: true }, "watch button"),
            (
                Request::Awake {
                    who: "bundled".into(),
                    why: "installing 3 bundles: a, b, c".into(),
                },
                "awake bundled: installing 3 bundles: a, b, c",
            ),
            (Request::Status, "status"),
        ];
        for (request, line) in all {
            assert_eq!(request.to_string(), line);
            assert_eq!(Request::parse(&format!("{line}\n")), Ok(request));
        }
    }

    #[test]
    fn a_request_that_is_not_one_is_refused() {
        let wrong = [
            "",
            "nap",
            "sleep now",
            "sleep for=0",
            "sleep for=soon",
            "sleep low=3",
            "watch lid",
            "awake",
            "awake bundled",
            "awake : installing",
            "awake bundled:",
            "awake bundled: a\u{7}bell",
            "status all",
        ];
        for line in wrong {
            assert!(Request::parse(line).is_err(), "{line}");
        }
        let long = "x".repeat(WHY_MOST + 1);
        assert!(Request::parse(&format!("awake a: {long}")).is_err());
        assert!(Request::parse(&format!("awake a: {}", &long[1..])).is_ok());
    }

    #[test]
    fn an_event_and_a_reply_read_as_they_are_written() {
        let woke = Woken::ALL.map(|woken| Event::Woke(Some((woken, 90))));
        let plain = [Event::Sleep, Event::Button, Event::ShutDown, Event::Woke(None)];
        for event in plain.into_iter().chain(woke) {
            assert_eq!(Event::parse(&event.to_string()), Some(event));
        }
        assert_eq!(Event::parse("woke bell 3"), None);
        assert_eq!(Event::parse("dream"), None);
        for reply in [Reply::Ready { low: 0 }, Reply::Ready { low: 3 }, Reply::Taken] {
            assert_eq!(Reply::parse(&reply.to_string()), Some(reply));
        }
        for line in ["later", "ready low=101", "ready low=", "ready 3", "taken low=3"] {
            assert_eq!(Reply::parse(line), None, "{line}");
        }
    }

    #[test]
    fn the_answer_to_a_sleep_says_what_woke_the_machine_or_why_it_did_not_sleep() {
        assert_eq!(woken(&woke(Woken::PowerButton, 12)), Ok((Woken::PowerButton, 12)));
        assert_eq!(woken("error: shutting down\n"), Err("shutting down".to_string()));
        assert_eq!(woken(""), Err("Spark answered ``".to_string()));
    }

    #[test]
    fn a_status_reads_as_it_is_written() {
        let status = Status {
            awake: vec![Hold { who: "scp".into(), why: "copying".into(), pid: 41, user: 1000 }],
            sleeps: 2,
            last: Some(Last {
                woke_at: 1_790_000_000,
                woken_by: Woken::Lid,
                seconds: 3600,
                at_rest: 3599,
            }),
        };
        assert_eq!(Status::read(&status.to_line()), Ok(status));
        assert_eq!(Status::read("{\"later\":1}\n"), Ok(Status::default()));
        assert_eq!(Status::read("error: no\n"), Err("no".to_string()));
    }
}
