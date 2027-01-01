// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An AI client that asks an app without pause, as actionsd(8) brings its
//! calls (ADR 1045): the same query [`EVERY`] so often.
//!
//! actionsd itself is not in these rows, which have no bundles and no
//! person signed in. This program connects to the app's own socket in its
//! place, and speaks the same protocol.

use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dukui_actions_protocol::frame::{Frames, frame};
use dukui_actions_protocol::{
    Arguments, CALLS_MOST, Call, Client, End, FromApp, Go, ToApp, VERSION,
};
use sysapi::poll::{PollFd, poll_until};

/// From one call to the next: a thousand of them a second.
const EVERY: Duration = Duration::from_millis(1);

/// How many calls were made, and how many the app answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Calls that fell due.
    pub due: u64,
    /// Those the app gave its value for.
    pub answered: u64,
}

/// The client, which calls until [`finish`](Caller::finish).
#[derive(Debug)]
pub struct Caller {
    stop: Arc<AtomicBool>,
    calling: JoinHandle<Result<Tally, String>>,
}

impl Caller {
    /// Connects to the app that listens at `socket` and calls its query
    /// `query` with `arguments` over and over.
    ///
    /// # Errors
    ///
    /// When nothing listens there.
    pub fn start(socket: &Path, query: &str, arguments: Arguments) -> Result<Caller, String> {
        let failed = |why: std::io::Error| format!("{}: {why}", socket.display());
        let stream = UnixStream::connect(socket).map_err(failed)?;
        let stop = Arc::new(AtomicBool::new(false));
        let told = Arc::clone(&stop);
        let call = Call {
            call: 0,
            client: Client { number: 1, name: "dukui-speed".into(), app: None, key: "7f".into() },
            action: query.into(),
            arguments,
            window: None,
            target: None,
            go: Go::Run,
        };
        let calling = std::thread::Builder::new()
            .name("caller".into())
            .spawn(move || calls(&stream, call, &told))
            .map_err(failed)?;
        Ok(Caller { stop, calling })
    }

    /// Stops calling. Returns what became of the calls.
    ///
    /// # Errors
    ///
    /// When the app hung up, or answered a call with anything but a value.
    pub fn finish(self) -> Result<Tally, String> {
        self.stop.store(true, Ordering::Relaxed);
        self.calling.join().unwrap_or_else(|_| Err("the calls ended in a panic".to_owned()))
    }
}

/// Makes `call` each time one is due, until `stop`. While as many as an app
/// may have wait for their answers, the next is left out, as actionsd holds
/// it back.
fn calls(mut stream: &UnixStream, mut call: Call, stop: &AtomicBool) -> Result<Tally, String> {
    let failed = |why: std::io::Error| format!("the connection to the app: {why}");
    let mut tally = Tally::default();
    let mut waiting = 0;
    let mut frames = Frames::default();
    let mut bytes = vec![0; 64 << 10];
    let mut due = Instant::now();
    let hello = frame(&ToApp::Hello { version: VERSION }).map_err(|why| why.to_string())?;
    stream.write_all(&hello).map_err(failed)?;
    while !stop.load(Ordering::Relaxed) {
        while Instant::now() >= due {
            due += EVERY;
            tally.due += 1;
            if waiting < CALLS_MOST {
                call.call += 1;
                waiting += 1;
                let said = frame(&ToApp::Call(call.clone())).map_err(|why| why.to_string())?;
                stream.write_all(&said).map_err(failed)?;
            }
        }
        let mut heard = [PollFd::new(stream.as_fd(), libc::POLLIN)];
        match poll_until(&mut heard, Some(due)) {
            Ok(0) => continue,
            Ok(_) => {}
            Err(why) if why.kind() == ErrorKind::Interrupted => continue,
            Err(why) => return Err(failed(why)),
        }
        match stream.read(&mut bytes).map_err(failed)? {
            0 => return Err("the app hung up on its client".to_owned()),
            read => frames.take(&bytes[..read]),
        }
        while let Some(message) = frames.message().map_err(|why| why.to_string())? {
            match message {
                FromApp::Ended { end: End::Value { .. }, .. } => {
                    waiting -= 1;
                    tally.answered += 1;
                }
                FromApp::Ended { end, .. } => return Err(format!("a call ended with {end:?}")),
                _ => {}
            }
        }
    }
    Ok(tally)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use serde_json::Value;

    use super::*;

    /// An app that says hello and answers `calls` of them with `end`.
    fn app(name: &str, calls: u64, end: End) -> (std::path::PathBuf, JoinHandle<Vec<ToApp>>) {
        let folder = std::env::temp_dir().join(format!("caller-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&folder);
        let listener = UnixListener::bind(&folder).unwrap();
        let running = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut frames, mut heard) = (Frames::<ToApp>::default(), Vec::new());
            let mut bytes = [0; 4096];
            let mut answered = 0;
            loop {
                match stream.read(&mut bytes) {
                    Ok(read) if read > 0 => frames.take(&bytes[..read]),
                    _ => return heard,
                }
                while let Some(message) = frames.message().unwrap() {
                    if let ToApp::Call(call) = &message
                        && answered < calls
                    {
                        answered += 1;
                        let (call, end) = (call.call, end.clone());
                        let ended = FromApp::Ended { call, end, touched: Vec::new() };
                        // The caller may have ended meanwhile.
                        if stream.write_all(&frame(&ended).unwrap()).is_err() {
                            return heard;
                        }
                    }
                    heard.push(message);
                }
            }
        });
        (folder, running)
    }

    fn called(name: &str, calls: u64, end: End) -> (Result<Tally, String>, Vec<ToApp>) {
        let (socket, app) = app(name, calls, end);
        let caller = Caller::start(&socket, "note.text", Arguments::new()).unwrap();
        std::thread::sleep(Duration::from_millis(600));
        let tally = caller.finish();
        std::fs::remove_file(socket).unwrap();
        (tally, app.join().unwrap())
    }

    #[test]
    fn an_app_that_answers_is_called_again_and_again() {
        let value = Value::from("a text");
        let (tally, heard) = called("answers", u64::MAX, End::Value { value });
        let tally = tally.unwrap();
        assert!(tally.due > 300 && tally.answered > 300, "{tally:?}");
        assert_eq!(heard[0], ToApp::Hello { version: VERSION });
        assert!(heard[1..].iter().all(|said| matches!(said, ToApp::Call(call) if call.call > 0)));
    }

    #[test]
    fn an_app_that_falls_behind_has_no_more_calls_waiting_than_it_may() {
        let (tally, heard) = called("silent", 5, End::Value { value: Value::Null });
        let tally = tally.unwrap();
        assert_eq!(tally.answered, 5);
        assert!(tally.due > heard.len() as u64);
        assert_eq!(heard.len(), 1 + 5 + CALLS_MOST);
    }

    #[test]
    fn a_call_that_is_refused_ends_the_row() {
        let (tally, _) = called("refuses", 1, End::NotNow);
        assert_eq!(tally, Err("a call ended with NotNow".to_owned()));
    }
}
