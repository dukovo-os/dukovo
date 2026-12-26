// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The connection to authd(8): the person's keyring, the reader of their SSH
//! keys, and the word that they signed out.

use std::io::{self, BufReader};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use file_work::lines;
use file_work::network::Secret;
use file_work::served::{Asked, Told};
use sysapi::net;

use crate::keys::{Connection, Keys};
use crate::secrets::Authd;

/// How long authd has to answer. It does so at once, unless much else asks
/// it.
const ANSWER: Duration = Duration::from_secs(20);

/// authd, by the connection it started this program with.
pub struct Link {
    stream: UnixStream,
    /// None once authd left something unanswered: what it says after that
    /// could be taken for the answer to another question.
    answers: Mutex<Option<Receiver<Told>>>,
}

/// Why there is nothing more from authd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// The person signed out.
    SignedOut,
    /// authd is gone. Another one starts, which does not know this program:
    /// it goes on for the programs that see its folder, without the keyring.
    Gone,
}

impl Link {
    /// The connection `stream`. `over` is called once, when nothing more
    /// comes from it.
    ///
    /// # Errors
    ///
    /// When the connection cannot be read beside being written to.
    pub fn new(stream: UnixStream, over: impl FnOnce(Over) + Send + 'static) -> io::Result<Link> {
        let mut from = BufReader::new(stream.try_clone()?);
        let (answer, answers) = channel();
        thread::spawn(move || {
            while let Ok(Some(told)) = lines::read::<Told>(&mut from) {
                if told == Told::End {
                    return over(Over::SignedOut);
                }
                // Nobody waits for one that comes too late.
                let _ = answer.send(told);
            }
            over(Over::Gone);
        });
        Ok(Link { stream, answers: Mutex::new(Some(answers)) })
    }

    fn ask(&self, asked: &Asked, with: &[BorrowedFd<'_>]) -> Result<Told, String> {
        // One question at a time, and its answer.
        let mut held = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        let answers = held.as_ref().ok_or("authd is gone")?;
        let mut line = Vec::new();
        lines::write(&mut line, asked).map_err(|error| error.to_string())?;
        net::send_with_fds(&self.stream, &line, with).map_err(|error| format!("authd: {error}"))?;
        match answers.recv_timeout(ANSWER) {
            Ok(Told::Refused(why)) => Err(why),
            Ok(told) => Ok(told),
            Err(_) => {
                *held = None;
                Err("authd does not answer".into())
            }
        }
    }
}

impl Authd for Link {
    fn secret(&self, name: &str) -> Option<Secret> {
        match self.ask(&Asked::Secret(name.into()), &[]) {
            Ok(Told::Secret(secret)) => secret,
            Ok(_) => None,
            Err(why) => {
                crate::report(&format!("no password from the keyring: {why}"));
                None
            }
        }
    }

    fn keep(&self, name: &str, secret: &Secret) -> Result<(), String> {
        self.ask(&Asked::Keep { name: name.into(), secret: secret.clone() }, &[]).map(drop)
    }

    fn forget(&self, name: &str) {
        if let Err(why) = self.ask(&Asked::Forget(name.into()), &[]) {
            crate::report(&format!("a password stays in the keyring: {why}"));
        }
    }

    fn keys(&self, until: Instant) -> Result<Box<dyn Keys + Send>, String> {
        let (ours, theirs) = UnixStream::pair().map_err(|error| error.to_string())?;
        self.ask(&Asked::Keys, &[theirs.as_fd()])?;
        Ok(Box::new(Connection::new(ours, until)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link whose authd answers each of `told` once it was asked, and
    /// what it was asked. The channel says why it is over.
    fn link(told: Vec<Told>) -> (Link, Receiver<Over>, thread::JoinHandle<Vec<Asked>>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (over, is_over) = channel();
        let link = Link::new(ours, move |why| over.send(why).unwrap()).unwrap();
        let authd = thread::spawn(move || {
            let mut from = BufReader::new(&theirs);
            let answer = |told| {
                let asked = lines::read(&mut from).unwrap().unwrap();
                lines::write(&mut &theirs, &told).unwrap();
                asked
            };
            told.into_iter().map(answer).collect()
        });
        (link, is_over, authd)
    }

    #[test]
    fn authd_is_asked_for_passwords_one_at_a_time() {
        let secret = Secret("horse".into());
        let told = vec![Told::Secret(Some(secret.clone())), Told::Refused("no".into()), Told::Done];
        let (link, is_over, authd) = link(told);
        assert_eq!(link.secret("network smb://nas"), Some(secret.clone()));
        assert_eq!(link.keep("x", &secret), Err("no".into()));
        link.forget("network smb://nas");
        let forget = Asked::Forget("network smb://nas".into());
        assert_eq!(authd.join().unwrap().last(), Some(&forget));
        assert_eq!(is_over.recv(), Ok(Over::Gone));
        assert_eq!(link.secret("network smb://nas"), None);
    }

    #[test]
    fn authd_says_when_the_person_signs_out() {
        let (link, is_over, _) = link(vec![Told::End]);
        assert!(link.keep("x", &Secret(String::new())).is_err());
        assert_eq!(is_over.recv(), Ok(Over::SignedOut));
    }
}
