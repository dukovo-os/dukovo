// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the power menu asks of sessiond(8), on its socket: one line, and
//! one line in answer, as `session` asks it (session(1)).
//!
//! What sessiond refuses it says why, and the person reads that: with other
//! people signed in, how an administrator shuts down all the same. `service
//! status sessiond` says whether it runs and what its log says.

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
            Action::DarkTheme | Action::Run => None,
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

/// Asks sessiond at `socket`, which is [`SOCKET`] but in tests, and waits
/// for its answer, two seconds at the most.
///
/// # Errors
///
/// Why it was not done, in words for the person.
pub fn ask(socket: &Path, ask: Ask) -> Result<(), Text> {
    let said = UnixStream::connect(socket).and_then(|stream| {
        let mut asked = Deadline::new(&stream, WAIT)?;
        asked.write_all(format!("{}\n", ask.word()).as_bytes())?;
        let mut line = String::new();
        BufReader::new(asked.take(ANSWER_MOST)).read_line(&mut line)?;
        Ok(line)
    });
    match said {
        Ok(line) if line.is_empty() => Err(t!("session-closed", what = ask.name())),
        Ok(line) => match Answer::decode(&line) {
            Answer::Done(_) => Ok(()),
            Answer::Refused(why) => Err(refused(ask, &why)),
        },
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            Err(t!("session-silent", what = ask.name()))
        }
        Err(_) => Err(t!("session-gone", what = ask.name())),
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
}
