// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the agent asks authd(8): the SSH keys of the person's keyring. A
//! locked keyring answers with a refusal, which authd logs for the agent,
//! whose own output goes nowhere.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;

use accounts::item::{About, Kind};
use accounts::request::{self, Answer, Request};
use accounts::wipe;
use ssh_agent::agent::{Stored, Vault};
use ssh_key::PublicKey;
use zeroize::Zeroizing;

/// More than a whole keyring's list.
const ANSWER_MAX: u64 = 64 * 1024 * 1024;

pub fn ask(request: &Request) -> io::Result<Answer> {
    let mut stream = UnixStream::connect(accounts::SOCKET)?;
    stream.write_all(&request.encode())?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = Zeroizing::new(String::new());
    stream.take(ANSWER_MAX).read_to_string(&mut answer)?;
    Ok(Answer::decode(&answer))
}

fn done(request: &Request) -> Option<Zeroizing<String>> {
    match ask(request) {
        Ok(Answer::Done(text)) => Some(Zeroizing::new(text)),
        _ => None,
    }
}

/// The public form of the key of the line `line`.
fn public(line: &str) -> Option<Vec<u8>> {
    PublicKey::from_openssh(line.trim()).ok()?.to_bytes().ok()
}

/// The keyring, through authd.
pub struct Keyring;

impl Vault for Keyring {
    fn keys(&mut self) -> Vec<Stored> {
        let Some(items) = done(&Request::KeyringItems) else { return Vec::new() };
        let mut words = items.split('\t');
        let mut keys = Vec::new();
        while let (Some(name), Some(about)) = (words.next(), words.next()) {
            let Some(about) = About::parse(about).filter(|about| about.kind == Kind::SshKey) else {
                continue;
            };
            let public = public(about.detail("public")).or_else(|| {
                let private = self.private(name)?;
                let key = ssh_key::PrivateKey::from_openssh(private.as_bytes()).ok()?;
                key.public_key().to_bytes().ok()
            });
            if let Some(public) = public {
                keys.push(Stored { name: name.to_owned(), public });
            }
        }
        keys
    }

    fn private(&mut self, name: &str) -> Option<Zeroizing<String>> {
        let item = done(&Request::KeyringItem { name: name.to_owned() })?;
        let (_, secret) = item.rsplit_once('\t')?;
        let secret = request::unhex(secret)?;
        match String::from_utf8(secret) {
            Ok(text) => Some(Zeroizing::new(text)),
            Err(err) => {
                wipe(&mut err.into_bytes());
                None
            }
        }
    }
}
