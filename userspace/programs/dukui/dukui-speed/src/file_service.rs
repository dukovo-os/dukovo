// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8) for the rows of Atlas, on a machine where nobody is signed in.
//!
//! authd(8) starts a person's docd once they are, and Atlas without one
//! tries to reach it again and again, which is no window at rest. So here
//! docd itself serves, as it ships, and this program plays the little that
//! it asks of authd: the socket to listen on.

use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use accounts::request::{Answer, Request};
use docd::outside::{Given, Outside};
use file_work::allow::Asked;
use file_work::plan::Person;
use sysapi::net;

/// Serves the files of whoever runs this, with the home `home`, at `socket`
/// until it is ended. `socket` is there once programs can connect.
///
/// # Errors
///
/// Why it cannot serve.
pub fn serve(socket: &Path, home: &str) -> io::Result<()> {
    let authd = socket.with_extension("authd");
    let asked = UnixListener::bind(&authd)?;
    let programs = UnixListener::bind(socket)?;
    std::thread::Builder::new()
        .name("authd".into())
        .spawn(move || play_authd(&asked, &programs))?;
    let person = Person { uid: sysapi::process::uid(), home: home.to_owned() };
    Outside::new(Given::of(person, &authd))?.serve()
}

/// Answers whoever connects to `asked` as authd does, and gives docd
/// `programs` to listen on.
fn play_authd(asked: &UnixListener, programs: &UnixListener) {
    // docd takes the end of the connection that it serves by for authd's.
    let mut kept = Vec::new();
    for docd in asked.incoming().flatten() {
        if answer(&docd, programs).is_ok() {
            kept.push(docd);
        }
    }
}

fn answer(docd: &UnixStream, programs: &UnixListener) -> io::Result<()> {
    let mut request = Vec::new();
    (&*docd).read_to_end(&mut request)?;
    let asked = match Request::decode(&request) {
        Ok(Request::Files { ref asked, .. }) => serde_json::from_str(asked)?,
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    let done = Answer::Done(String::new()).encode();
    match asked {
        Asked::Serve => net::send_with_fds(docd, done.as_bytes(), &[programs.as_fd()]),
        Asked::Running(_) => net::send_with_fds(docd, done.as_bytes(), &[]),
        // No row asks for work as root, nor for which app opens a file.
        Asked::Allow { .. } | Asked::Bundled => Err(io::ErrorKind::Unsupported.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use docd::authd::Authd;

    use super::*;

    // docd as a whole serves on Dukovo alone, whose kernel tells it who
    // connects.
    #[test]
    fn docd_gets_its_socket_and_an_answer_to_each_word_of_its_work() {
        let folder = std::env::temp_dir().join(format!("speed-docd-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let (at, socket) = (folder.join("authd"), folder.join("docd"));
        let asked = UnixListener::bind(&at).unwrap();
        let programs = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || play_authd(&asked, &programs));

        let mut line = Authd::at(&at).connect().unwrap();
        let listens = line.serve().unwrap();
        let mut atlas = UnixStream::connect(&socket).unwrap();
        atlas.write_all(b"hello").unwrap();
        drop(atlas);
        let mut heard = String::new();
        listens.accept().unwrap().0.read_to_string(&mut heard).unwrap();
        assert_eq!(heard, "hello");

        Authd::at(&at).connect().unwrap().say(&Asked::Running(None)).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
