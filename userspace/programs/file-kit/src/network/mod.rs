// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders of other computers, as remote-files(8) serves them to the
//! person ([`file_work::network`]): the places there are
//! ([`Network::places`]), connecting to one, and the computers that say
//! they are there ([`Network::computers`]), with the words for all that
//! ([`words`]).
//!
//! remote-files runs while somebody is connected to it. So the places that
//! are kept are read from the file they are written down in
//! ([`Network::kept`]), and it is asked only by a window that is at one of
//! them.

use std::io::{self, BufReader};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use dukui::Commands;
use dukui::subscription::{self, Subscription};
use file_work::lines;
use file_work::network::{Ask, Computer, KEPT, Kept, KeptList, Place, Say, Why};
use file_work::served::Folder;
use tokio::sync::oneshot;

use crate::following::Following;

mod follow;
pub mod words;

/// Where the places are told of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Network {
    /// The socket of the person's remote-files.
    socket: PathBuf,
    /// The file with the places that are kept.
    kept: PathBuf,
    /// The socket of discoverd(8).
    discovery: PathBuf,
    /// What this computer is called, which is none of the others.
    own: String,
}

impl Network {
    /// That of the person with the number `uid` and the home `home`, on the
    /// computer called `own`.
    #[must_use]
    pub fn of(uid: u32, home: &str, own: &str) -> Network {
        Network {
            socket: Folder::Network.socket(uid).into(),
            kept: file_work::join(home, KEPT).into(),
            discovery: sysapi::discovery::SOCKET.into(),
            own: own.to_owned(),
        }
    }

    /// One whose remote-files, file and discoverd are in `folder`.
    #[must_use]
    pub fn in_folder(folder: &Path) -> Network {
        Network {
            socket: folder.join("network"),
            kept: folder.join("places.json"),
            discovery: folder.join("discoverd"),
            own: "desk".into(),
        }
    }

    /// Tells which places are kept, now and after each change, whether
    /// remote-files runs or not.
    #[must_use]
    pub fn kept<C: Commands>(&self, make: impl Fn(Arc<[Place]>) -> C + 'static) -> Subscription<C> {
        self.list(move |list| make(list.places.iter().filter_map(Kept::place).collect()))
    }

    /// The same with all that is written down of each.
    #[must_use]
    pub fn list<C: Commands>(
        &self,
        make: impl Fn(Arc<KeptList>) -> C + 'static,
    ) -> Subscription<C> {
        let kept = self.kept.clone();
        subscription::stream(("file-kit.kept-places", kept.clone()), move || {
            let kept = kept.clone();
            Following::start("kept places", move |bell, to| follow::kept(&kept, bell, to))
        })
        .map(make)
    }

    /// Tells which places there are and how each of them stands, now and
    /// after each change. remote-files runs for as long.
    #[must_use]
    pub fn places<C: Commands>(
        &self,
        make: impl Fn(Arc<[Place]>) -> C + 'static,
    ) -> Subscription<C> {
        let network = self.clone();
        subscription::stream(("file-kit.places", network.clone()), move || {
            let network = network.clone();
            Following::start("places", move |bell, to| follow::served(&network, bell, to))
        })
        .map(make)
    }

    /// Tells which computers share files, now and whenever one comes or
    /// goes. The network is asked for them only for as long.
    #[must_use]
    pub fn computers<C: Commands>(
        &self,
        make: impl Fn(Arc<[Computer]>) -> C + 'static,
    ) -> Subscription<C> {
        let network = self.clone();
        subscription::stream(("file-kit.computers", network.clone()), move || {
            let (socket, own) = (network.discovery.clone(), network.own.clone());
            Following::start("computers", move |bell, to| {
                follow::computers(&socket, &own, bell, to);
            })
        })
        .map(make)
    }

    /// Asks remote-files, and gives its answer. It gives up what it does
    /// for that once nobody waits for the answer.
    pub async fn ask(&self, ask: Ask) -> Say {
        let other = |error: io::Error| Say::Failed(Why::Other(error.to_string()));
        let stream = match UnixStream::connect(&self.socket) {
            Ok(stream) => stream,
            // authd makes the socket at the sign-in of whoever may use it.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Say::Failed(Why::TurnedOff);
            }
            Err(error) => return other(error),
        };
        // What closes the connection when this future is dropped.
        let line = match stream.try_clone() {
            Ok(clone) => Hangs(clone),
            Err(error) => return other(error),
        };
        let (sender, answer) = oneshot::channel();
        let started = thread::Builder::new().name("network".to_owned()).spawn(move || {
            let _ = sender.send(answered(stream, &ask).unwrap_or_else(other));
        });
        if let Err(error) = started {
            return other(error);
        }
        let said = answer.await;
        drop(line);
        said.unwrap_or_else(|_| other(io::ErrorKind::UnexpectedEof.into()))
    }
}

/// What ends the connection when it goes, for the thread that reads it too.
struct Hangs(UnixStream);

impl Drop for Hangs {
    fn drop(&mut self) {
        // One that ended already has nothing to end.
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

fn answered(mut stream: UnixStream, ask: &Ask) -> io::Result<Say> {
    lines::write(&mut stream, ask)?;
    lines::read(&mut BufReader::new(stream))?.ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
}

/// The places that there are after `kept` was told of the file: those that
/// are kept, standing as `known` had it, and those that are only connected
/// to.
#[must_use]
pub fn joined(kept: &[Place], known: &[Place]) -> Arc<[Place]> {
    let is_same = |one: &Place, other: &Place| one.path == other.path;
    let with_name = kept.iter().map(|place| match known.iter().find(|one| is_same(one, place)) {
        Some(known) => Place { name: place.name.clone(), is_kept: true, ..known.clone() },
        None => place.clone(),
    });
    let is_passing = |place: &&Place| !place.is_kept && !kept.iter().any(|one| is_same(one, place));
    with_name.chain(known.iter().filter(is_passing).cloned()).collect()
}

#[cfg(test)]
mod tests;
