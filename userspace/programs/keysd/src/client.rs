// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking keysd, for a program that waits for the answer.

use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;

use zeroize::Zeroizing;

use crate::protocol::{Done, LINE_MAX, Line, Malformed, No, Reply, Request, SOCKET, Why};

/// A connection to keysd.
pub struct Client {
    stream: BufReader<UnixStream>,
}

impl Client {
    /// Connects.
    ///
    /// # Errors
    ///
    /// If nothing answers on keysd's socket.
    pub fn connect() -> io::Result<Client> {
        Client::to(Path::new(SOCKET))
    }

    /// [`Client::connect`], to the socket at `path`.
    ///
    /// # Errors
    ///
    /// If nothing answers there.
    pub fn to(path: &Path) -> io::Result<Client> {
        UnixStream::connect(path).map(Client::on)
    }

    /// One on the connection `stream`.
    #[must_use]
    pub fn on(stream: UnixStream) -> Client {
        Client { stream: BufReader::new(stream) }
    }

    /// Asks `request` and waits until it is done. `line` is told each line
    /// of the answer before the last.
    ///
    /// # Errors
    ///
    /// keysd's refusal, and a [`Why::Failed`] if it cannot be asked.
    pub fn ask(&mut self, request: &Request, line: &mut dyn FnMut(Line)) -> Result<Done, No> {
        // A keysd with no room for a connection says so and closes it, which
        // may be before the request is written.
        let sent = self.stream.get_mut().write_all(request.line().as_bytes());
        loop {
            let said = self.line().map_err(|err| broken(sent.as_ref().err().unwrap_or(&err)))?;
            match Reply::parse(&said).map_err(|err| broken(&err))? {
                Reply::Line(said) => line(said),
                Reply::Ok(ok) => return Done::parse(request, &ok).map_err(|err| broken(&err)),
                Reply::No(no) => return Err(no),
            }
        }
    }

    /// Asks for everything that is plugged in, or for the cards' keys.
    ///
    /// # Errors
    ///
    /// As [`Client::ask`].
    pub fn lines(&mut self, request: &Request) -> Result<Vec<Line>, No> {
        let mut lines = Vec::new();
        self.ask(request, &mut |line| lines.push(line))?;
        Ok(lines)
    }

    fn line(&mut self) -> io::Result<Zeroizing<String>> {
        let mut line = Zeroizing::new(Vec::with_capacity(1024));
        (&mut self.stream).take(LINE_MAX as u64).read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let text = std::str::from_utf8(&line).map_err(|_| io::Error::other(Malformed))?;
        Ok(Zeroizing::new(text.to_owned()))
    }
}

fn broken(err: &dyn std::error::Error) -> No {
    let words = format!("The service for security keys and smart cards does not answer: {err}");
    No::new(Why::Failed, words)
}
