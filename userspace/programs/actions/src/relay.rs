// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `actions mcp`: the bytes of standard input go to actionsd and its bytes
//! to standard output, unread, until either side ends.
//!
//! One `poll` waits for all three descriptors and each direction holds one
//! chunk, so a side that does not read stops the other from writing, and
//! neither direction waits for the other. Standard input and output are
//! left blocking, since the client's end may share them: each is used only
//! when `poll` says so, for no more than a pipe takes at once.

use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

use sysapi::poll::PollFd;

/// The most held in each direction, and written at once: a pipe that is
/// ready to be written takes this much without waiting (PIPE_BUF).
const CHUNK: usize = 4096;

/// Which side ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The client closed standard input, or no longer reads the output.
    Client,
    /// actionsd closed the connection.
    Service,
}

/// The bytes on their way in one direction.
#[derive(Default)]
struct Held {
    bytes: Vec<u8>,
    sent: usize,
}

impl Held {
    fn is_empty(&self) -> bool {
        self.sent == self.bytes.len()
    }

    /// Reads one chunk from `from`, when nothing is held. Returns false at
    /// its end.
    fn fill(&mut self, from: &mut impl Read) -> io::Result<bool> {
        self.bytes.resize(CHUNK, 0);
        self.sent = 0;
        match from.read(&mut self.bytes) {
            Ok(count) => {
                self.bytes.truncate(count);
                Ok(count > 0)
            }
            Err(err) => {
                self.bytes.clear();
                if retried(&err) { Ok(true) } else { Err(err) }
            }
        }
    }

    /// Writes once to `to` of what is held.
    fn empty(&mut self, to: &mut impl Write) -> io::Result<()> {
        match to.write(&self.bytes[self.sent..]) {
            Ok(0) => Err(io::ErrorKind::WriteZero.into()),
            Ok(count) => {
                self.sent += count;
                Ok(())
            }
            Err(err) if retried(&err) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn clear(&mut self) {
        self.bytes.clear();
        self.sent = 0;
    }
}

fn retried(err: &io::Error) -> bool {
    matches!(err.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock)
}

/// Passes bytes between the client's `input` and `output` and `service`,
/// until either side ends. What one side sent before it ended still reaches
/// the other.
///
/// # Errors
///
/// What `poll` fails with, or a read or a write that fails for another
/// reason than that the other side has gone.
pub fn relay(
    mut input: impl Read + AsFd,
    mut output: impl Write + AsFd,
    mut service: &UnixStream,
) -> io::Result<Ended> {
    service.set_nonblocking(true)?;
    let (mut up, mut down) = (Held::default(), Held::default());
    let mut ended = None;
    let mut takes = true;
    loop {
        match ended {
            Some(Ended::Client) if up.is_empty() && down.is_empty() => return Ok(Ended::Client),
            Some(Ended::Service) if down.is_empty() => return Ok(Ended::Service),
            _ => {}
        }
        let read_input = ended.is_none() && takes && up.is_empty();
        let read_service = ended.is_none() && down.is_empty();
        let mut events = 0;
        if read_service {
            events |= libc::POLLIN;
        }
        if !up.is_empty() {
            events |= libc::POLLOUT;
        }
        // A descriptor with nothing to wait for is left out: its hang-up
        // would end the wait again and again.
        let mut waited = [
            PollFd::optional(read_input.then(|| input.as_fd()), libc::POLLIN),
            PollFd::optional((events != 0).then(|| service.as_fd()), events),
            PollFd::optional((!down.is_empty()).then(|| output.as_fd()), libc::POLLOUT),
        ];
        match sysapi::poll::poll(&mut waited, None) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
        let [from, to, out] = waited.map(|one| one.revents());
        if out != 0 && down.empty(&mut output).is_err() {
            return Ok(Ended::Client);
        }
        if from != 0 && !up.fill(&mut input)? {
            ended = Some(Ended::Client);
        }
        if to != 0 && !up.is_empty() && up.empty(&mut service).is_err() {
            // It may have said why before it closed, which is still read.
            up.clear();
            takes = false;
        }
        if to != 0 && read_service && ended.is_none() {
            match down.fill(&mut service) {
                Ok(true) => {}
                Ok(false) => ended = Some(Ended::Service),
                Err(err) if err.kind() == io::ErrorKind::ConnectionReset => {
                    ended = Some(Ended::Service);
                }
                Err(err) => return Err(err),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{PipeReader, PipeWriter};
    use std::thread::JoinHandle;

    use super::*;

    /// A relay on a thread, the client's ends and actionsd's.
    struct Run {
        input: PipeWriter,
        output: PipeReader,
        service: UnixStream,
        relay: JoinHandle<Ended>,
    }

    fn run() -> Run {
        let (from, input) = io::pipe().unwrap();
        let (output, to) = io::pipe().unwrap();
        let (ours, service) = UnixStream::pair().unwrap();
        let relay = std::thread::spawn(move || relay(from, to, &ours).unwrap());
        Run { input, output, service, relay }
    }

    fn read(from: &mut impl Read, count: usize) -> Vec<u8> {
        let mut bytes = vec![0; count];
        from.read_exact(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn bytes_go_both_ways_unchanged() {
        let mut run = run();
        run.input.write_all(b"one\n\0\xff").unwrap();
        assert_eq!(read(&mut run.service, 6), b"one\n\0\xff");
        run.service.write_all(b"two").unwrap();
        assert_eq!(read(&mut run.output, 3), b"two");
        drop(run.input);
        assert_eq!(run.relay.join().unwrap(), Ended::Client);
    }

    #[test]
    fn neither_direction_waits_for_the_other() {
        let mut run = run();
        // More than the pipes and the socket hold, sent before anything
        // of it is read back.
        let long = vec![b'x'; 1 << 20];
        let mut sender = run.service.try_clone().unwrap();
        let sent = long.clone();
        let sender = std::thread::spawn(move || sender.write_all(&sent).unwrap());
        run.input.write_all(b"ping").unwrap();
        assert_eq!(read(&mut run.service, 4), b"ping");
        assert_eq!(read(&mut run.output, long.len()), long);
        sender.join().unwrap();
        drop(run.input);
        assert_eq!(run.relay.join().unwrap(), Ended::Client);
    }

    #[test]
    fn what_came_before_the_service_closed_still_reaches_the_client() {
        let mut run = run();
        run.service.write_all(b"why").unwrap();
        drop(run.service);
        assert_eq!(read(&mut run.output, 3), b"why");
        assert_eq!(run.relay.join().unwrap(), Ended::Service);
    }

    #[test]
    fn what_came_before_the_input_ended_still_reaches_the_service() {
        let mut run = run();
        run.input.write_all(b"last").unwrap();
        drop(run.input);
        assert_eq!(read(&mut run.service, 4), b"last");
        assert_eq!(run.relay.join().unwrap(), Ended::Client);
    }

    #[test]
    fn requests_and_answers_under_way_when_the_input_ends_all_arrive() {
        let mut run = run();
        // actionsd reads no request before the client has taken its
        // answers, as when it holds a client that left too much unread.
        let answers = vec![b'a'; 1 << 20];
        let requests = vec![b'r'; 1 << 20];
        let (mut service, long, count) = (run.service, answers.clone(), requests.len());
        let service = std::thread::spawn(move || {
            service.write_all(&long).unwrap();
            (read(&mut service, count), service)
        });
        let sent = requests.clone();
        let sender = std::thread::spawn(move || run.input.write_all(&sent).unwrap());
        assert_eq!(read(&mut run.output, answers.len()), answers);
        sender.join().unwrap();
        let (received, _open) = service.join().unwrap();
        assert_eq!(received, requests);
        assert_eq!(run.relay.join().unwrap(), Ended::Client);
    }

    #[test]
    fn a_client_that_no_longer_reads_ends_it() {
        let mut run = run();
        drop(run.output);
        run.service.write_all(b"lost").unwrap();
        assert_eq!(run.relay.join().unwrap(), Ended::Client);
    }
}
