// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8) and findd(8) for the rows of Atlas, on a machine where nobody is
//! signed in.
//!
//! authd(8) starts a person's docd once they are, and Atlas without one
//! tries to reach it again and again, which is no window at rest. So here
//! docd itself serves, as it ships, and this program plays the little that
//! it asks of authd: the sockets to listen on. The rows that look for files
//! have a findd beside it, which docd would start.

use std::fs;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;

use accounts::request::{Answer, Request};
use docd::looks::Looks;
use docd::looks::kept::Kept;
use docd::outside::{Given, Outside};
use file_inside::Workers;
use file_work::allow::{Asked, Socket};
use file_work::plan::Person;
use findd::inside::Every;
use findd::keeper::Times;
use findd::power::Places;
use findd::shared::Shared;
use settings_file::files::PERSONAL;
use sysapi::net;

/// The folder of findd's own things in the home, which is hidden and so in
/// no index.
const FINDS: &str = ".findd";

/// Serves the files of whoever runs this, with the home `home`, at `socket`
/// until it is ended. `socket` is there once programs can connect.
///
/// # Errors
///
/// Why it cannot serve.
pub fn serve(socket: &Path, home: &str) -> io::Result<()> {
    let authd = socket.with_extension("authd");
    let asked = UnixListener::bind(&authd)?;
    let programs = listens(socket)?;
    std::thread::Builder::new()
        .name("authd".into())
        .spawn(move || play_authd(&asked, &programs))?;
    let person = Person { uid: sysapi::process::uid(), home: home.to_owned() };
    // Making an index of the files meanwhile would take the processor from
    // what is measured.
    let finds = |_| Err(io::Error::other("nothing is looked for here"));
    let mut given = Given { finds, ..Given::of(person, &authd) };
    // The small pictures of a person are kept apart from their home, where
    // the ones of the row before would be found. No phone is here.
    let kept = Kept::new(given.state.join("pictures"));
    let phones = given.state.join("phones");
    given.looks = Looks::new(Workers::new(), kept, given.trash.settings.clone(), phones);
    Outside::new(given)?.serve()
}

/// Finds the files below `home` for whoever connects to `socket`, until this
/// is ended. The index has their names and nothing of what is inside them:
/// the files of the rows have nothing there.
///
/// # Errors
///
/// Why it cannot.
pub fn find(socket: &Path, home: &str) -> io::Result<()> {
    let own = Path::new(home).join(FINDS);
    fs::create_dir(&own)?;
    let settings = own.join("settings.json");
    fs::write(&settings, r#"{"search": {"inside": false}}"#)?;
    let given = findd::service::Given {
        uid: sysapi::process::uid(),
        home: home.to_owned(),
        settings: (settings, Path::new(home).join(PERSONAL)),
        power: Places::default(),
        // It rests as it works so that a person does not feel it, and a row
        // waits for the index.
        times: Times { rests: 0, ..Times::default() },
    };
    let shared = Shared::new(
        own.join("index"),
        given.rules(),
        Box::new(Every::default()),
        Box::new(Vec::new),
    );
    // docd's end of this closes when docd ends, which here never does.
    let (_docd, starter) = UnixStream::pair()?;
    let programs = UnixListener::bind(socket)?;
    programs.set_nonblocking(true)?;
    findd::service::serve(&programs, &starter, &given, &Arc::new(shared))
}

/// The sockets that docd listens on: `socket`, and one beside it for each of
/// the others.
fn listens(socket: &Path) -> io::Result<Vec<UnixListener>> {
    let at = |which| match which {
        Socket::Files => socket.to_owned(),
        Socket::Apps => socket.with_extension("apps"),
        Socket::Find => socket.with_extension("find"),
    };
    Socket::ALL.into_iter().map(|which| UnixListener::bind(at(which))).collect()
}

/// Answers whoever connects to `asked` as authd does, and gives docd
/// `programs` to listen on.
fn play_authd(asked: &UnixListener, programs: &[UnixListener]) {
    // docd takes the end of the connection that it serves by for authd's.
    let mut kept = Vec::new();
    for docd in asked.incoming().flatten() {
        if answer(&docd, programs).is_ok() {
            kept.push(docd);
        }
    }
}

fn answer(docd: &UnixStream, programs: &[UnixListener]) -> io::Result<()> {
    let mut request = Vec::new();
    (&*docd).read_to_end(&mut request)?;
    let asked = match Request::decode(&request) {
        Ok(Request::Files { ref asked, .. }) => serde_json::from_str(asked)?,
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    let done = Answer::Done(String::new()).encode();
    match asked {
        Asked::Serve => {
            let programs: Vec<_> = programs.iter().map(AsFd::as_fd).collect();
            net::send_with_fds(docd, done.as_bytes(), &programs)
        }
        Asked::Running(_) => net::send_with_fds(docd, done.as_bytes(), &[]),
        // No row asks for work as root, for which app opens a file, nor shares
        // a folder.
        Asked::Allow { .. } | Asked::Write { .. } | Asked::Bundled | Asked::Shared(_) => {
            Err(io::ErrorKind::Unsupported.into())
        }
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
    fn docd_gets_its_sockets_and_an_answer_to_each_word_of_its_work() {
        let folder = std::env::temp_dir().join(format!("speed-docd-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let (at, socket) = (folder.join("authd"), folder.join("docd"));
        let asked = UnixListener::bind(&at).unwrap();
        let programs = listens(&socket).unwrap();
        std::thread::spawn(move || play_authd(&asked, &programs));

        let mut line = Authd::at(&at).connect().unwrap();
        let given = line.serve().unwrap();
        assert_eq!(given.iter().map(|(which, _)| *which).collect::<Vec<_>>(), Socket::ALL);
        let mut atlas = UnixStream::connect(&socket).unwrap();
        atlas.write_all(b"hello").unwrap();
        drop(atlas);
        let mut heard = String::new();
        given[0].1.accept().unwrap().0.read_to_string(&mut heard).unwrap();
        assert_eq!(heard, "hello");

        Authd::at(&at).connect().unwrap().say(&Asked::Running(None)).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
