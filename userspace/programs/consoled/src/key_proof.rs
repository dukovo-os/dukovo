// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A security key or card in place of the password at a prompt (ADR 0990):
//! consoled takes its PIN at the same trusted line, has authd(8) ask the key,
//! and answers the prompt with the ticket that authd gives for it. It never
//! waits for the key: the consoles go on while somebody looks for theirs.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;

use accounts::request::{Answer, Request};
use accounts::security_keys::{KeyUse, PIN_MAX};

use crate::notices::connect_now;

/// The most bytes of authd's answer.
const ANSWER_MAX: usize = 4096;

/// Said when authd does not answer.
const NO_ANSWER: &str = "Security keys do not answer now. Use your password";

/// How a password prompt is being answered.
#[derive(Debug)]
pub enum Way {
    /// With the password.
    Password,
    /// With a key, whose PIN is typed.
    Pin,
    /// With a key, which authd is asking.
    Asked(Proof),
    /// With a key that proved nothing, for the reason in these words.
    Refused(String),
}

/// A proof that authd has the key make.
#[derive(Debug)]
pub struct Proof {
    stream: UnixStream,
    answer: Vec<u8>,
}

/// The way on for `name`, who typed `pin`: authd is asked to ask their key.
pub fn ask(name: &str, pin: &[u8]) -> Way {
    if pin.len() > PIN_MAX {
        return Way::Refused("That is longer than a PIN can be. Type it again".into());
    }
    let mut request =
        Request::KeyProof { name: name.into(), purpose: KeyUse::Elevate, pin: pin.to_vec() };
    let mut bytes = request.encode();
    request.wipe();
    let sent = connect_now(accounts::SOCKET).and_then(|mut stream| {
        stream.write_all(&bytes)?;
        stream.shutdown(Shutdown::Write)?;
        Ok(stream)
    });
    accounts::wipe(&mut bytes);
    match sent {
        Ok(stream) => Way::Asked(Proof { stream, answer: Vec::new() }),
        Err(err) => {
            eprintln!("consoled: cannot have authd ask a security key: {err}");
            Way::Refused(NO_ANSWER.into())
        }
    }
}

impl Proof {
    /// What to poll for the answer.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }

    /// Reads what came of authd's answer: the ticket, or why there is none,
    /// once it is whole.
    pub fn read(&mut self) -> Option<Result<Vec<u8>, String>> {
        let mut buffer = [0u8; 1024];
        loop {
            match self.stream.read(&mut buffer) {
                Ok(n) if n > 0 && self.answer.len() + n <= ANSWER_MAX => {
                    self.answer.extend_from_slice(&buffer[..n]);
                    buffer.fill(0);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return None,
                // It ended, or says more than an answer is.
                Ok(_) | Err(_) => return Some(Err(NO_ANSWER.into())),
            }
            if self.answer.ends_with(b"\n") {
                let words = String::from_utf8_lossy(&self.answer);
                return Some(match Answer::decode(&words) {
                    Answer::Done(ticket) => Ok(ticket.into_bytes()),
                    Answer::Refused(why) => Err(why),
                });
            }
        }
    }

    /// One whose answer comes from `stream`.
    #[cfg(test)]
    pub fn of(stream: UnixStream) -> Proof {
        stream.set_nonblocking(true).unwrap();
        Proof { stream, answer: Vec::new() }
    }
}

impl Drop for Proof {
    fn drop(&mut self) {
        accounts::wipe(&mut self.answer);
    }
}
