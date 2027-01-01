// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person has done with a drive: the request to authd(8), and the
//! words for why it was not done.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use accounts::request::{Answer, Request};
use dukui::format;
use dukui::{Text, t};
use file_work::drives::{Ask, Refused, User};
use tokio::sync::oneshot;

/// The longest answer that is read.
const ANSWER_MAX: u64 = 64 << 10;

/// Has authd do `ask`, and says once it is done. Eject takes as long as the
/// drive needs to write what it still has to get, and the others as long as
/// a person needs for the prompt. Letting go of this does not call it off.
///
/// # Errors
///
/// Why it was not done, for [`refused`].
pub async fn ask(ask: Ask) -> Result<(), Refused> {
    ask_at(accounts::SOCKET.into(), ask).await
}

/// The same, of the authd that listens at `socket`.
///
/// # Errors
///
/// As [`ask`].
pub async fn ask_at(socket: PathBuf, ask: Ask) -> Result<(), Refused> {
    let (sender, answer) = oneshot::channel();
    // A thread of its own: it waits for minutes, and the threads that a
    // program shares for short work are few.
    let thread = std::thread::Builder::new().name("drive".to_owned());
    let started = thread.spawn(move || {
        // Whoever asked may be gone.
        let _ = sender.send(done(&socket, &ask));
    });
    started.map_err(|why| Refused::Failed(why.to_string()))?;
    answer.await.unwrap_or_else(|_| Err(Refused::Failed(String::new())))
}

fn done(socket: &Path, ask: &Ask) -> Result<(), Refused> {
    let line = answer_of(socket, ask).map_err(|why| Refused::Failed(why.to_string()))?;
    match Answer::decode(line.trim_end_matches('\n')) {
        Answer::Done(_) => Ok(()),
        Answer::Refused(why) => Err(serde_json::from_str(&why).unwrap_or(Refused::Failed(why))),
    }
}

fn answer_of(socket: &Path, ask: &Ask) -> io::Result<String> {
    let asked = serde_json::to_string(ask)?;
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(&Request::Drives { asked, typed: None }.encode())?;
    stream.shutdown(Shutdown::Write)?;
    let mut line = String::new();
    BufReader::new(stream.take(ANSWER_MAX)).read_line(&mut line)?;
    if line.is_empty() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(line)
}

/// Why `drive`, by its words, was not ejected, unlocked or renamed:
/// "Terminal is using SANDISK". For [`Refused::Canceled`] a window need not
/// say anything: the person has just closed the prompt.
#[must_use]
pub fn refused(refused: &Refused, drive: Text) -> Text {
    match refused {
        Refused::InUse(users) => in_use(users, drive),
        Refused::Gone => t!("file-kit-drive-gone", drive = drive),
        Refused::NotAllowed => t!("file-kit-drive-not-allowed", drive = drive),
        Refused::Canceled => t!("file-kit-drive-left", drive = drive),
        Refused::TooLong(most) => t!("file-kit-drive-name-too-long", count = *most),
        Refused::Character(letter) => {
            let letter = format::file_name(letter.encode_utf8(&mut [0; 4])).into_owned();
            t!("file-kit-drive-name-character", character = letter)
        }
        Refused::ReadOnly => t!("file-kit-drive-is-read-only"),
        Refused::Failed(why) if why.is_empty() => t!("file-kit-drive-failed", drive = drive),
        Refused::Failed(why) => {
            t!("file-kit-drive-failed-why", drive = drive, why = why.clone())
        }
    }
}

fn in_use(users: &[User], drive: Text) -> Text {
    let name = |user: &User| format::file_name(&user.name).into_owned();
    match users {
        [] => t!("file-kit-drive-failed", drive = drive),
        [one] => t!("file-kit-drive-used-by-one", program = name(one), drive = drive),
        [one, two] => {
            t!("file-kit-drive-used-by-two", one = name(one), two = name(two), drive = drive)
        }
        [one, more @ ..] => {
            let count = more.len();
            t!("file-kit-drive-used-by-more", one = name(one), count = count, drive = drive)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::scratch::{Scratch, said};

    fn drive() -> Text {
        Text::from("SANDISK".to_owned())
    }

    /// What `ask` gives when authd answers `answer`, and what authd was
    /// asked.
    fn asked(answer: &'static str, ask: &Ask) -> (Result<(), Refused>, Vec<u8>) {
        let scratch = Scratch::new();
        let socket = scratch.path("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let authd = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            request
        });
        let result = done(Path::new(&socket), ask);
        (result, authd.join().unwrap())
    }

    #[test]
    fn a_drive_is_ejected_or_the_answer_says_who_uses_it() {
        let eject = Ask::Eject { name: "SANDISK".into() };
        let (result, request) = asked("ok\n", &eject);
        assert_eq!(result, Ok(()));
        assert_eq!(request, b"drives\0{\"eject\":{\"name\":\"SANDISK\"}}\0");
        let answer = "no {\"in-use\":[{\"name\":\"Terminal\",\"process\":4}]}\n";
        let (result, _) = asked(answer, &eject);
        let words = said(&refused(&result.unwrap_err(), drive()));
        assert_eq!(words, "Terminal is using SANDISK");
        assert!(matches!(asked("", &eject).0, Err(Refused::Failed(_))), "authd ended");
        assert_eq!(asked("no go away\n", &eject).0, Err(Refused::Failed("go away".into())));
        let nobody = done(Path::new("/nowhere/socket"), &eject);
        assert!(matches!(nobody, Err(Refused::Failed(_))));
    }

    #[test]
    fn every_reason_has_words_of_its_own() {
        let user = |name: &str| User { name: name.into(), process: 1 };
        let reasons = [
            Refused::InUse(vec![user("a"), user("b")]),
            Refused::InUse(vec![user("a"), user("b"), user("c")]),
            Refused::Gone,
            Refused::NotAllowed,
            Refused::Canceled,
            Refused::TooLong(11),
            Refused::Character('\u{202e}'),
            Refused::ReadOnly,
            Refused::Failed("it broke".into()),
            Refused::Failed(String::new()),
        ];
        let words = reasons.map(|reason| said(&refused(&reason, drive())));
        for (at, one) in words.iter().enumerate() {
            assert!(!one.is_empty() && !words[..at].contains(one), "{one}");
            assert!(!one.contains('\u{202e}'), "it would turn the sentence around");
        }
        assert_eq!(words[1], "a and 2 more programs are using SANDISK");
    }
}
