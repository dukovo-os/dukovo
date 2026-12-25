// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the power menu asks of sessiond(8), on its socket: one line, and
//! one line in answer, as `session` asks it (session(1)).
//!
//! What sessiond refuses it says why, and the person reads that: with other
//! people signed in, how an administrator shuts down all the same. `service
//! status sessiond` says whether it runs and what its log says.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use accounts::request::Answer;
use dukui::{Text, t};
use settings_file::desktop::PowerButton;
use sysapi::deadline::Deadline;

use crate::search::Action;

/// Where sessiond answers.
pub const SOCKET: &str = "/system/live/sessiond/socket";

/// How long sessiond has to take a request and answer it.
const WAIT: Duration = Duration::from_secs(2);

/// How long sessiond has to eject, which writes what is left to the disk.
const EJECT_WAIT: Duration = Duration::from_secs(60);

/// The most bytes of an answer, which is a sentence.
const ANSWER_MOST: u64 = 1024;

/// The most characters of sessiond's reason shown to the person.
const WHY_MOST: usize = 200;

/// What can be asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Lock the screen.
    Lock,
    /// Let another person sign in.
    SwitchUser,
    /// End the session.
    SignOut,
    /// Put the machine to sleep.
    Sleep,
    /// Start the machine again.
    Restart,
    /// Turn the machine off.
    ShutDown,
}

impl Ask {
    /// All of them, in the order of the power menu.
    pub const ALL: [Ask; 6] =
        [Ask::Lock, Ask::SwitchUser, Ask::SignOut, Ask::Sleep, Ask::Restart, Ask::ShutDown];

    /// The word sessiond takes.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Ask::Lock => "lock",
            Ask::SwitchUser => "switch",
            Ask::SignOut => "sign-out",
            Ask::Sleep => "sleep",
            Ask::Restart => "restart",
            Ask::ShutDown => "shut-down",
        }
    }

    /// What a menu calls it.
    #[must_use]
    pub fn name(self) -> Text {
        match self {
            Ask::Lock => t!("lock"),
            Ask::SwitchUser => t!("switch-user"),
            Ask::SignOut => t!("sign-out"),
            Ask::Sleep => t!("sleep"),
            Ask::Restart => t!("restart"),
            Ask::ShutDown => t!("shut-down"),
        }
    }

    /// What the search's action `action` asks, if it is the session's.
    #[must_use]
    pub fn of(action: Action) -> Option<Ask> {
        match action {
            Action::Lock => Some(Ask::Lock),
            Action::SwitchUser => Some(Ask::SwitchUser),
            Action::SignOut => Some(Ask::SignOut),
            Action::Sleep => Some(Ask::Sleep),
            Action::Restart => Some(Ask::Restart),
            Action::ShutDown => Some(Ask::ShutDown),
            Action::DarkTheme | Action::DoNotDisturb | Action::Run => None,
        }
    }
}

impl From<PowerButton> for Ask {
    fn from(button: PowerButton) -> Ask {
        match button {
            PowerButton::ShutDown => Ask::ShutDown,
            PowerButton::Restart => Ask::Restart,
            PowerButton::Sleep => Ask::Sleep,
            PowerButton::SignOut => Ask::SignOut,
            PowerButton::Lock => Ask::Lock,
        }
    }
}

/// The words for the person when sessiond refuses `ask` with `why`.
fn refused(ask: Ask, why: &str) -> Text {
    let why: String = why.chars().filter(|c| !c.is_control()).take(WHY_MOST).collect();
    t!("session-refused", what = ask.name(), why = Text::data(&why))
}

/// Says `line` to sessiond at `socket` and gives the line it answers,
/// waiting two seconds at the most.
///
/// # Errors
///
/// Why there is no answer, in words for the person that name `what`.
pub fn line(socket: &Path, line: &str, what: Text) -> Result<String, Text> {
    let said = UnixStream::connect(socket).and_then(|stream| {
        let mut asked = Deadline::new(&stream, WAIT)?;
        asked.write_all(format!("{line}\n").as_bytes())?;
        let mut answer = String::new();
        BufReader::new(asked.take(ANSWER_MOST)).read_line(&mut answer)?;
        Ok(answer)
    });
    match said {
        Ok(answer) if answer.is_empty() => Err(t!("session-closed", what = what)),
        Ok(answer) => Ok(answer),
        Err(e) if e.kind() == io::ErrorKind::TimedOut => Err(t!("session-silent", what = what)),
        Err(_) => Err(t!("session-gone", what = what)),
    }
}

/// Asks sessiond at `socket`, which is [`SOCKET`] but in tests, and waits
/// for its answer, two seconds at the most.
///
/// # Errors
///
/// Why it was not done, in words for the person.
pub fn ask(socket: &Path, ask: Ask) -> Result<(), Text> {
    match Answer::decode(&line(socket, ask.word(), ask.name())?) {
        Answer::Done(_) => Ok(()),
        Answer::Refused(why) => Err(refused(ask, &why)),
    }
}

/// Whether `why` says that programs still use a volume: the one that was to
/// be ejected or another of its disk.
fn in_use(why: &str) -> bool {
    [" still uses ", " still use "].iter().any(|uses| why.contains(uses))
        || why.ends_with(" is still in use.")
}

/// Asks sessiond at `socket` to make the volume `name` safe to pull out. It
/// waits for the disk, so it is not for the thread that draws.
///
/// A notification of authd's tells the person that the volume can be pulled
/// out, or which programs still use it, so neither is anything to say here.
///
/// # Errors
///
/// Why it was not done otherwise, in words for the person.
pub fn eject(socket: &Path, name: &str) -> Result<(), Text> {
    let refused = |why: &str| {
        let why: String = why.chars().filter(|c| !c.is_control()).take(WHY_MOST).collect();
        Text::data(&why)
    };
    if name.is_empty() || name.len() > 255 || name.chars().any(char::is_control) {
        return Err(t!("eject-gone"));
    }
    let said = UnixStream::connect(socket).and_then(|stream| {
        let mut asked = Deadline::new(&stream, EJECT_WAIT)?;
        asked.write_all(format!("eject {name}\n").as_bytes())?;
        let mut line = String::new();
        BufReader::new(asked.take(ANSWER_MOST)).read_line(&mut line)?;
        Ok(line)
    });
    match said {
        Ok(line) if !line.is_empty() => match Answer::decode(&line) {
            Answer::Done(_) => Ok(()),
            Answer::Refused(why) if in_use(&why) => Ok(()),
            Answer::Refused(why) => Err(refused(&why)),
        },
        _ => Err(t!("eject-gone")),
    }
}

/// [`ask`] on a thread of its own, which gives `heard` what came of it.
///
/// # Errors
///
/// When no thread can be made.
pub fn start(
    socket: PathBuf,
    request: Ask,
    heard: impl FnOnce(Result<(), Text>) + Send + 'static,
) -> io::Result<()> {
    thread::Builder::new().name("session".into()).spawn(move || heard(ask(&socket, request)))?;
    Ok(())
}

/// The most of updated's list that is read: far more than the apps of a
/// machine fill.
const UPDATES_MOST: u64 = 64 * 1024;

/// Whether the list `told` of updated(8), one item a line, has a system
/// update that waits for the person. An app's item begins with an ID, which
/// has a dot, and a system's with a name, which has none. A line that begins
/// with "tonight " means that the computer restarts for it by itself. A list
/// that cannot be read has none.
#[must_use]
pub fn update_waits(told: &Path) -> bool {
    let mut text = String::new();
    let read = File::open(told).and_then(|file| file.take(UPDATES_MOST).read_to_string(&mut text));
    let system = |line: &str| {
        let first = line.split(' ').next();
        first.is_some_and(|first| !first.is_empty() && !first.contains('.'))
    };
    read.is_ok()
        && !text.lines().any(|line| line.starts_with("tonight "))
        && text.lines().any(system)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;
    use std::time::Instant;

    use super::*;
    use crate::text::english;

    /// What `ask` comes to when sessiond reads its line and answers
    /// `answer`, and the line it read.
    fn answered(request: Ask, answer: &'static str) -> (Result<(), Text>, String) {
        let folder = crate::scratch::folder("session");
        let socket = folder.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut read = String::new();
            BufReader::new(&stream).read_line(&mut read).unwrap();
            (&stream).write_all(answer.as_bytes()).unwrap();
            read
        });
        let (sender, heard) = mpsc::channel();
        start(socket, request, move |got| sender.send(got).unwrap()).unwrap();
        let got = heard.recv_timeout(Duration::from_secs(10)).unwrap();
        let read = server.join().unwrap();
        fs::remove_dir_all(folder).unwrap();
        (got, read)
    }

    #[test]
    fn each_is_asked_by_sessionds_word() {
        let words = Ask::ALL.map(|a| answered(a, "ok\n"));
        assert!(words.iter().all(|(got, _)| got.is_ok()));
        assert_eq!(
            words.map(|(_, read)| read),
            ["lock\n", "switch\n", "sign-out\n", "sleep\n", "restart\n", "shut-down\n"]
        );
    }

    #[test]
    fn a_refusal_is_said_in_words_for_the_person() {
        for (answer, want) in [
            ("no others are signed in\n", "Sleep: others are signed in"),
            ("", "Sleep: the sign-in service closed without an answer."),
        ] {
            let why = answered(Ask::Sleep, answer).0.unwrap_err();
            assert_eq!(english(&why), want, "{answer:?}");
        }
        let gone = ask(Path::new("/nonexistent/socket"), Ask::Lock).unwrap_err();
        assert_eq!(english(&gone), "Lock: the sign-in service is not running.");
    }

    #[test]
    fn a_sessiond_that_says_nothing_is_given_up_after_two_seconds() {
        let folder = crate::scratch::folder("silent");
        let socket = folder.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let began = Instant::now();
        let why = ask(&socket, Ask::Lock).unwrap_err();
        assert_eq!(english(&why), "Lock: the sign-in service did not answer.");
        assert!(began.elapsed() >= WAIT);
        drop(listener);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_power_button_and_the_search_ask_the_same() {
        assert_eq!(Ask::from(PowerButton::ShutDown), Ask::ShutDown);
        assert_eq!(Action::ALL.into_iter().filter_map(Ask::of).collect::<Vec<_>>(), Ask::ALL);
    }

    #[test]
    fn only_that_a_volume_is_in_use_is_left_to_its_notification() {
        for why in [
            "Terminal still uses HOLIDAY.",
            "Cat and Terminal still use HOLIDAY.",
            "A, B and 3 more still use HOLIDAY.",
            "HOLIDAY is still in use.",
        ] {
            assert!(in_use(why), "{why}");
        }
        assert!(!in_use("there is no such volume to pull out"));
    }
}
