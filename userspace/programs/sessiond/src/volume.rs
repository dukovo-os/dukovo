// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sound, which audiod(8) owns (ADR 1209): `volume` on sessiond's
//! socket reads audiod's state file and asks each change on audiod's
//! socket, which takes sessiond's account and no other person's, and so
//! does a volume key of the window server in front.
//!
//! Nothing waits: a change is written as it is asked, and its answer read
//! when the loop sees it come. A connection that says `keys mine` stays
//! open while a screen session is in front, so that audiod leaves the
//! volume keys to sessiond.

use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

use accounts::request::Answer;
use display::screen_link::{LevelKind, Said, VolumeKey};
use screen_loan::Retry;
use sysapi::net;

use crate::sessions::Number;

/// What audiod writes the sound's state to.
const STATE: &str = "/system/live/audio/state.json";

/// audiod's socket.
const SOCKET: &str = "/system/live/audio/socket";

/// How long audiod has to answer, in nanoseconds: it is on the same
/// machine, and writes a small file first.
const ANSWER_WITHIN: u64 = 5_000_000_000;

/// The longest answer read.
const LINE_MOST: usize = 256;

/// How many changes may wait for audiod at once; more are refused at
/// once, as a key held down faster than audiod answers gains nothing.
const ASKING_MOST: usize = 16;

/// Who a change of the sound was asked by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    /// The connection of this number on sessiond's socket.
    Client(u64),
    /// A volume key of session `number`'s window server.
    Key(Number),
}

/// The answer to `volume`: what audiod last wrote.
pub fn answer() -> Answer {
    match std::fs::read_to_string(STATE).map_err(|err| err.to_string()).and_then(|t| words(&t)) {
        Ok(words) => Answer::Done(words),
        Err(why) => refused(&why),
    }
}

fn refused(why: &str) -> Answer {
    Answer::Refused(format!("the sound is not there: {why}"))
}

/// `N%` or `N% muted`, of the state file's text.
fn words(state: &str) -> Result<String, String> {
    let state: serde_json::Value = serde_json::from_str(state).map_err(|err| err.to_string())?;
    let percent = state["percent"].as_u64().ok_or("no volume in the state file")?;
    let muted = if state["muted"].as_bool() == Some(true) { " muted" } else { "" };
    Ok(format!("{}%{muted}", percent.min(100)))
}

/// The line of audiod's socket for a volume key.
pub fn key_line(key: VolumeKey) -> &'static str {
    match key {
        VolumeKey::Up => "volume up",
        VolumeKey::Down => "volume down",
        VolumeKey::Mute => "mute toggle",
    }
}

/// The level the window server is to show for `answer`, as
/// [`Audiod::heard`] gives it: a muted sound shows none.
pub fn level(answer: &Answer) -> Option<Said> {
    let Answer::Done(said) = answer else { return None };
    let (percent, muted) = match said.split_once(' ') {
        Some((percent, _)) => (percent, true),
        None => (said.as_str(), false),
    };
    let percent: u8 = percent.strip_suffix('%')?.parse().ok().filter(|&p| p <= 100)?;
    let kind = if muted { LevelKind::Muted } else { LevelKind::Volume };
    Some(Said::Level { kind, percent: if muted { 0 } else { percent } })
}

/// audiod's `40` or `40 muted` as `40%` or `40% muted`.
fn percent_words(said: &str) -> String {
    match said.split_once(' ') {
        Some((percent, rest)) => format!("{percent}% {rest}"),
        None => format!("{said}%"),
    }
}

/// A change that waits for its answer.
#[derive(Debug)]
struct Asking {
    stream: Option<UnixStream>,
    asker: Asker,
    answer: Vec<u8>,
    until: u64,
}

/// sessiond's end of audiod.
#[derive(Debug)]
pub struct Audiod {
    socket: &'static Path,
    asking: Vec<Asking>,
    /// The connection that holds the volume keys.
    keys: Option<UnixStream>,
    /// Whether it is to hold them.
    holds: bool,
    retry: Retry,
}

impl Audiod {
    /// audiod at its socket, to connect to.
    pub fn new() -> Audiod {
        Audiod::at(Path::new(SOCKET))
    }

    fn at(socket: &'static Path) -> Audiod {
        Audiod { socket, asking: Vec::new(), keys: None, holds: false, retry: Retry::none() }
    }

    /// Writes `line` on a connection of its own.
    fn write(&self, line: &str) -> std::io::Result<UnixStream> {
        let stream = net::connect_now(self.socket)?;
        (&stream).write_all(format!("{line}\n").as_bytes())?;
        Ok(stream)
    }

    /// Asks the change `line` for `asker` at `now`. One that cannot be
    /// asked is answered by the next [`Audiod::heard`].
    pub fn ask(&mut self, line: &str, asker: Asker, now: u64) {
        let written = if self.asking.len() >= ASKING_MOST {
            Err("it has too many changes to answer".to_owned())
        } else {
            self.write(line).map_err(|err| err.to_string())
        };
        let (stream, answer, until) = match written {
            Ok(stream) => (Some(stream), Vec::new(), now.saturating_add(ANSWER_WITHIN)),
            Err(why) => (None, Answer::Refused(why).encode().into_bytes(), now),
        };
        self.asking.push(Asking { stream, asker, answer, until });
    }

    /// Holds the volume keys from `now`, or gives them back.
    pub fn hold_keys(&mut self, holds: bool, now: u64) {
        if !holds {
            self.keys = None;
            self.retry = Retry::none();
        } else if self.keys.is_none() && (!self.holds || self.retry.is_due(now)) {
            self.retry.tried();
            match self.write("keys mine") {
                Ok(stream) => self.keys = Some(stream),
                Err(_) => self.retry.failed(now),
            }
        }
        self.holds = holds;
    }

    /// The connections to wait on.
    pub fn waited_on(&self) -> Vec<BorrowedFd<'_>> {
        let asking = self.asking.iter().filter_map(|asking| asking.stream.as_ref());
        asking.chain(&self.keys).map(AsFd::as_fd).collect()
    }

    /// When there is something to do of itself.
    pub fn due(&self) -> Option<u64> {
        let late = self.asking.iter().map(|asking| asking.until).min();
        [late, self.retry.due()].into_iter().flatten().min()
    }

    /// The answers that came by `now`, `N%` or `N% muted` where the change
    /// was made. A held connection that audiod ended is made again soon.
    pub fn heard(&mut self, now: u64) -> Vec<(Asker, Answer)> {
        let mut heard = Vec::new();
        self.asking.retain_mut(|asking| match read(asking, now) {
            Some(answer) => {
                heard.push((asking.asker, answer));
                false
            }
            None => true,
        });
        if let Some(stream) = &mut self.keys {
            let mut bytes = [0u8; LINE_MOST];
            match stream.read(&mut bytes) {
                Ok(1..) => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => {}
                _ => {
                    self.keys = None;
                    self.retry = Retry::away(now);
                }
            }
        }
        heard
    }
}

/// The answer to `asking`, once it came whole or is late at `now`.
fn read(asking: &mut Asking, now: u64) -> Option<Answer> {
    let mut bytes = [0u8; LINE_MOST];
    while !asking.answer.contains(&b'\n') {
        let Some(stream) = &mut asking.stream else { break };
        match stream.read(&mut bytes) {
            Ok(0) => break,
            Ok(read) if asking.answer.len() + read > LINE_MOST => break,
            Ok(read) => asking.answer.extend_from_slice(&bytes[..read]),
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock && asking.until > now => return None,
            Err(_) => break,
        }
    }
    let line = asking.answer.split(|&b| b == b'\n').next().unwrap_or_default();
    let line = String::from_utf8_lossy(line);
    if line.is_empty() {
        return Some(refused("audiod did not answer"));
    }
    Some(match Answer::decode(&line) {
        Answer::Done(said) => Answer::Done(percent_words(&said)),
        Answer::Refused(why) => refused(&why),
    })
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::testing::soon;

    fn audiod_at(name: &str) -> (Audiod, UnixListener) {
        let folder =
            std::env::temp_dir().join(format!("sessiond-audiod-{}-{name}", std::process::id()));
        let _ = std::fs::create_dir_all(&folder);
        let socket = folder.join("socket");
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let socket: &'static Path = Box::leak(socket.into_boxed_path());
        (Audiod::at(socket), listener)
    }

    /// The next connection and the line on it.
    fn taken(listener: &UnixListener) -> (UnixStream, String) {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        (stream, line)
    }

    #[test]
    fn a_change_waits_for_nothing_and_its_answer_comes_later() {
        let (mut audiod, listener) = audiod_at("change");
        audiod.ask(key_line(VolumeKey::Up), Asker::Key(40), 0);
        let (stream, line) = taken(&listener);
        assert_eq!(line, "volume up\n");
        // audiod is slow: nothing is heard, and nothing blocks.
        assert_eq!(audiod.heard(1), []);
        assert_eq!(audiod.due(), Some(ANSWER_WITHIN));
        (&stream).write_all(Answer::Done("45".into()).encode().as_bytes()).unwrap();
        assert_eq!(audiod.heard(2), [(Asker::Key(40), Answer::Done("45%".into()))]);
        audiod.ask("mute", Asker::Client(7), 0);
        let late = audiod.heard(ANSWER_WITHIN);
        assert!(matches!(&late[..], [(Asker::Client(7), Answer::Refused(_))]), "{late:?}");
    }

    #[test]
    fn the_keys_are_held_while_wanted_and_asked_again_of_an_audiod_that_ended() {
        let (mut audiod, listener) = audiod_at("keys");
        audiod.hold_keys(true, 0);
        audiod.hold_keys(true, 1);
        let (stream, line) = taken(&listener);
        assert_eq!(line, "keys mine\n");
        drop(stream);
        assert!(soon(|| {
            audiod.heard(5);
            audiod.keys.is_none()
        }));
        let again = audiod.due().unwrap();
        audiod.hold_keys(true, again);
        let (stream, _) = taken(&listener);
        // Given back: the connection ends.
        audiod.hold_keys(false, again);
        assert!(soon(|| matches!((&stream).read(&mut [0; 1]), Ok(0))));
        assert_eq!(audiod.due(), None);
    }

    #[test]
    fn the_volume_is_said_as_a_percent_and_a_muted_one_shows_none() {
        assert_eq!(words(r#"{"percent":40,"muted":false,"outputs":[]}"#).unwrap(), "40%");
        assert_eq!(words(r#"{"percent":40,"muted":true}"#).unwrap(), "40% muted");
        assert!(words("").is_err());
        assert_eq!(percent_words("5 muted"), "5% muted");
        let shows = |said: &str| level(&Answer::Done(said.into()));
        assert_eq!(shows("40%"), Some(Said::Level { kind: LevelKind::Volume, percent: 40 }));
        assert_eq!(shows("40% muted"), Some(Said::Level { kind: LevelKind::Muted, percent: 0 }));
        assert_eq!(level(&Answer::Refused("no".into())), None);
    }
}
