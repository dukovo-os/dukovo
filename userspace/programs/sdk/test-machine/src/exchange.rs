// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A request and its answer on a local socket: a connection each, a line
//! each way, `ok TEXT` or `no WHY` as authd(8) and sessiond(8) answer.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use accounts::request::Answer;
use sysapi::deadline::Deadline;

/// The longest line read, with its newline: sessiond's list of the
/// machine's few sessions is the longest there is.
const LINE_MAX: u64 = 4096;

/// Asks the service that listens on `socket` for `request`, and gives what
/// it answers within `wait`.
///
/// # Errors
///
/// The words to say if the service does not answer or refuses.
pub fn ask(socket: &str, request: &str, wait: Duration) -> Result<String, String> {
    let failed = |err: std::io::Error| format!("{socket}: {err}");
    let stream = UnixStream::connect(socket).map_err(failed)?;
    let mut timed = Deadline::new(&stream, wait).map_err(failed)?;
    timed.write_all(format!("{request}\n").as_bytes()).map_err(failed)?;
    match Answer::decode(&read_line(timed).map_err(failed)?) {
        Answer::Done(text) => Ok(text),
        Answer::Refused(why) => Err(why),
    }
}

/// The line that comes from `source`, without its newline.
///
/// # Errors
///
/// What reading fails with, and InvalidData for bytes that are no text.
pub fn read_line(source: impl Read) -> std::io::Result<String> {
    let mut line = String::new();
    BufReader::new(source.take(LINE_MAX)).read_line(&mut line)?;
    line.truncate(line.trim_end_matches('\n').len());
    Ok(line)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    /// What [`ask`] gives when a service answers `answer`, and the request
    /// it saw.
    fn answered(name: &str, answer: &'static str) -> (Result<String, String>, String) {
        let socket =
            std::env::temp_dir().join(format!("test-machine-{name}-{}", std::process::id()));
        // A run that was stopped may have left it.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let service = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_line(&stream).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            request
        });
        let got = ask(socket.to_str().unwrap(), "start developer", Duration::from_secs(20));
        std::fs::remove_file(&socket).unwrap();
        (got, service.join().unwrap())
    }

    #[test]
    fn a_request_is_a_line_and_so_is_its_answer() {
        let (answer, request) = answered("done", "ok 3\n");
        assert_eq!(answer, Ok("3".into()));
        assert_eq!(request, "start developer");
    }

    #[test]
    fn a_refusal_is_an_error_in_the_services_words() {
        let (answer, _) = answered("refused", "no only root may ask that\n");
        assert_eq!(answer, Err("only root may ask that".into()));
    }

    #[test]
    fn a_service_that_is_not_there_is_named() {
        let why = ask("/nowhere/socket", "list", Duration::from_secs(1)).unwrap_err();
        assert!(why.starts_with("/nowhere/socket: "), "{why}");
    }

    #[test]
    fn a_line_without_an_end_is_cut() {
        let line = read_line(&vec![b'x'; 10_000][..]).unwrap();
        assert_eq!(line.len() as u64, LINE_MAX);
    }
}
