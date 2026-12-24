// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the server of a person's `/network` asks authd by its link: the
//! passwords of other computers in the person's keyring, and the reader of
//! their SSH keys.
//!
//! That server reads what other computers send it, so it gets only what it
//! needs: the entries whose names begin with one of [`SECRETS`], and a
//! connection to a process that signs with the keys and hands out none. One
//! that says anything else is ended.

use std::io;
use std::mem;
use std::os::fd::{AsFd, OwnedFd};

use accounts::request;
use file_work::network::Secret;
use file_work::served::{Asked, Folder, SECRETS, Told};
use sysapi::net;

use super::Server;
use crate::authd::Authd;
use crate::signin;
use crate::util;

/// The longest question, in bytes: a password and its name are far
/// shorter.
const QUESTION_MAX: usize = 64 << 10;

/// How many readers of their keys a person has at once: one for each
/// computer that is being connected to.
const READERS_MAX: usize = 16;

impl Server {
    /// Reads what came on its link: the next question with the descriptor
    /// that came with it. None while there is no whole one.
    fn hear(&mut self) -> io::Result<Option<(Asked, Option<OwnedFd>)>> {
        let mut buffer = [0; 4096];
        match net::receive_with_fds(&self.link, &mut buffer, &mut self.given, 1) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => self.heard.extend_from_slice(&buffer[..count]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        }
        buffer.fill(0);
        std::hint::black_box(&buffer);
        let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why);
        match self.heard.iter().position(|&byte| byte == b'\n') {
            None if self.heard.len() > QUESTION_MAX => Err(bad("too long a question")),
            None => Ok(None),
            Some(end) if end + 1 < self.heard.len() => Err(bad("two questions at once")),
            Some(_) => {
                let mut line = mem::take(&mut self.heard);
                let asked = serde_json::from_slice(&line);
                accounts::wipe(&mut line);
                // Its words can hold a password.
                let asked = asked.map_err(|_| bad("no question"))?;
                Ok(Some((asked, self.given.pop())))
            }
        }
    }
}

/// Whether the server may have the keyring's entry `name`.
fn is_its(name: &str) -> bool {
    SECRETS.iter().any(|first| name.starts_with(first)) && request::keyring_name(name)
}

impl Authd {
    /// The server of the account `uid`'s `/network` said something.
    pub(super) fn network_server_asked(&mut self, uid: u32) {
        let which = (uid, Folder::Network);
        let server = |authd: &mut Authd| authd.served.of.get_mut(&which)?.server.take();
        let Some(mut server) = server(self) else { return };
        match server.hear() {
            Ok(None) => {}
            Ok(Some((asked, given))) => server.tell(&self.answer_server(uid, asked, given)),
            Err(error) => {
                // One that ended is reaped with its process.
                server.is_heard = false;
                if error.kind() != io::ErrorKind::UnexpectedEof {
                    let why = util::strip_os_error(&error);
                    eprintln!("authd: the server of {}: {why}", Folder::Network.path());
                    server.kill();
                }
            }
        }
        if let Some(served) = self.served.of.get_mut(&which) {
            served.server = Some(server);
        }
    }

    fn answer_server(&mut self, uid: u32, asked: Asked, given: Option<OwnedFd>) -> Told {
        let closed = || Told::Refused("the keyring is closed".into());
        match asked {
            Asked::Secret(name) | Asked::Keep { name, .. } | Asked::Forget(name)
                if !is_its(&name) =>
            {
                Told::Refused("that entry is not the network's".into())
            }
            Asked::Secret(name) => {
                let secret = self.keyrings.get(&uid).and_then(|keyring| keyring.get(&name));
                let text = secret.and_then(|secret| String::from_utf8(secret.to_vec()).ok());
                Told::Secret(text.map(Secret))
            }
            Asked::Keep { name, secret } => {
                let Some(keyring) = self.keyrings.get_mut(&uid) else { return closed() };
                let mut secret = secret.0.into_bytes();
                let kept = keyring.keep(&name, &secret);
                accounts::wipe(&mut secret);
                kept.map_or_else(Told::Refused, |()| Told::Done)
            }
            Asked::Forget(name) => {
                let Some(keyring) = self.keyrings.get_mut(&uid) else { return closed() };
                keyring.forget(&name).map_or_else(Told::Refused, |()| Told::Done)
            }
            Asked::Keys => match given {
                Some(given) => {
                    self.start_key_reader(uid, &given).map_or_else(Told::Refused, |()| Told::Done)
                }
                None => Told::Refused("no connection came with it".into()),
            },
        }
    }

    /// Starts the reader of the SSH keys of the account `uid`, which is
    /// asked by `connection` and ends with it.
    fn start_key_reader(&mut self, uid: u32, connection: &OwnedFd) -> Result<(), String> {
        if self.served.readers.values().filter(|&&of| of == uid).count() >= READERS_MAX {
            return Err("too many readers of their keys run".into());
        }
        let account = self.server_account(uid)?;
        let process = signin::served::start_key_reader(&account.whom(), connection.as_fd())?;
        let process = i32::try_from(process).map_err(|err| err.to_string())?;
        self.served.readers.insert(process, uid);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::time::Instant;

    use file_work::lines;

    use super::*;

    /// A server that is no process, and its end of the link.
    fn server() -> (Server, UnixStream) {
        let (link, theirs) = UnixStream::pair().unwrap();
        link.set_nonblocking(true).unwrap();
        (Server::new(0, link, Folder::Network, Instant::now()), theirs)
    }

    #[test]
    fn a_question_is_heard_whole_with_what_came_with_it() {
        let (mut server, theirs) = server();
        assert!(server.hear().unwrap().is_none());
        (&theirs).write_all(b"\"ke").unwrap();
        assert!(server.hear().unwrap().is_none());
        net::send_with_fds(&theirs, b"ys\"\n", &[theirs.as_fd()]).unwrap();
        assert!(matches!(server.hear(), Ok(Some((Asked::Keys, Some(_))))));
        lines::write(&mut &theirs, &Asked::Forget("network smb://nas".into())).unwrap();
        let (asked, given) = server.hear().unwrap().unwrap();
        assert_eq!(asked, Asked::Forget("network smb://nas".into()));
        assert!(given.is_none());
        drop(theirs);
        assert_eq!(server.hear().unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_server_that_says_what_it_should_not_is_not_heard() {
        for said in [&b"\"keys\"\n\"keys\"\n"[..], b"{}\n", b"\n", b"\xff\n"] {
            let (mut server, mut theirs) = server();
            theirs.write_all(said).unwrap();
            assert_eq!(server.hear().unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
        let (mut server, mut theirs) = server();
        let mut heard = Ok(None);
        for _ in 0..=QUESTION_MAX / 4096 {
            theirs.write_all(&[b'x'; 4096]).unwrap();
            heard = server.hear();
        }
        assert_eq!(heard.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn it_has_the_networks_passwords_and_no_other_secret() {
        assert!(is_its("network smb://dana@nas"));
        assert!(is_its("ssh /users/dana/.ssh/id_ed25519"));
        for name in ["https://github.com dana", "krb5 HOME.ARPA", "networks", "", "ssh a\nb"] {
            assert!(!is_its(name), "{name}");
        }
    }
}
