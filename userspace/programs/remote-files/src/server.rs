// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's programs ask by the socket beside `/network`
//! ([`file_work::network`]).

use std::io::{self, BufReader};
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use file_work::lines;
use file_work::network::{Address, Ask, Connect, Kind, Say, SignIn, Why};
use folder_server::{Tree, Who};
use sysapi::poll::{PollFd, poll};

use crate::connect::{Connector, Given, Way, look_for};
use crate::places::Places;
use crate::secrets::{passphrase_of, password_of};
use crate::trouble::Trouble;

/// How long nobody has to have asked anything before the program ends, and
/// how often that is looked at.
const IDLE: Duration = Duration::from_mins(10);
const LOOK: Duration = Duration::from_secs(30);

/// The most connections at once.
const CONNECTIONS_MAX: usize = 64;

/// The server. A clone is the same.
#[derive(Clone)]
pub struct Server {
    tree: Tree,
    places: Places,
    connector: Connector,
    /// The person's name here, which is most likely theirs elsewhere.
    name: Arc<str>,
    connections: Arc<AtomicUsize>,
}

/// The names in its place of the folder that `to` leads to, for a person
/// whose home is `home` there.
fn names_in(to: &Address, home: &[String]) -> Vec<String> {
    match to.kind {
        Kind::Smb => to.folder.iter().skip(1).cloned().collect(),
        Kind::Sftp if !to.from_top => home.iter().chain(&to.folder).cloned().collect(),
        Kind::Nfs | Kind::Sftp => to.folder.clone(),
    }
}

/// Whether whoever asked by `stream` is gone. They say nothing while they
/// wait.
fn has_left(stream: &UnixStream) -> bool {
    let mut wanted = [PollFd::new(stream.as_fd(), libc::POLLIN)];
    poll(&mut wanted, Some(Duration::ZERO)).is_err() || wanted[0].revents() != 0
}

impl Server {
    /// One for the person `name`, whose places are `places` in `tree`.
    #[must_use]
    pub fn new(tree: Tree, places: Places, connector: Connector, name: &str) -> Server {
        let connections = Arc::default();
        Server { tree, places, connector, name: name.into(), connections }
    }

    /// Answers those who connect to `listener`.
    ///
    /// # Errors
    ///
    /// What accept(2) fails with.
    pub fn answer(&self, listener: &UnixListener) -> io::Result<()> {
        listener.set_nonblocking(false)?;
        loop {
            let stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if self.connections.fetch_add(1, Ordering::SeqCst) >= CONNECTIONS_MAX {
                self.connections.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let server = self.clone();
            thread::spawn(move || {
                // Whoever asked is gone, or never spoke these words.
                let _ = server.converse(&stream);
                server.connections.fetch_sub(1, Ordering::SeqCst);
            });
        }
    }

    pub(crate) fn converse(&self, stream: &UnixStream) -> io::Result<()> {
        let mut to = stream;
        let mut from = BufReader::new(stream);
        while let Some(ask) = lines::read::<Ask>(&mut from)? {
            let said = match ask {
                Ask::Places => {
                    let look = || self.places.all();
                    return self.places.followers().follow(stream, look, |places| {
                        lines::write(&mut to, &Say::Places(places.clone()))
                    });
                }
                Ask::Shares(ask) => self.shares(&ask),
                Ask::Connect(ask) => self.connect(&ask, || has_left(stream)),
                Ask::Disconnect(path) => done(self.places.disconnect(&path)),
                Ask::Forget(path) => done(self.places.forget(&path)),
                Ask::Keep { path, name } => done(self.places.keep(&path, name)),
            };
            lines::write(&mut to, &said)?;
        }
        Ok(())
    }

    /// The way to where `ask` leads, by what the person said and what is
    /// known from before.
    fn way(&self, ask: &Connect) -> Way {
        let mut way = self.places.way(&ask.to);
        way.at = ask.at.or(way.at);
        match &ask.sign_in {
            Some(SignIn::Guest) => (way.is_guest, way.address.user) = (true, None),
            Some(SignIn::Name { name, .. }) => {
                (way.is_guest, way.address.user) = (false, Some(name.clone()));
            }
            Some(SignIn::Key { .. }) | None => {}
        }
        if way.address.kind == Kind::Sftp && way.address.user.is_none() {
            // ssh(1) begins with it too, and a key may be all that is needed.
            way.address.user = Some(self.name.to_string());
        }
        way
    }

    /// Does `work` with what the person said in `ask`, and remembers it if it
    /// was right.
    fn signing_in<T>(
        &self,
        ask: &Connect,
        way: &Way,
        work: impl FnOnce(&Given<'_>) -> Result<T, Trouble>,
    ) -> Result<T, Say> {
        let mut given = Given { host_key: ask.host_key.as_deref(), ..Given::default() };
        match &ask.sign_in {
            Some(SignIn::Name { password, .. }) => given.password = Some(password),
            Some(SignIn::Key { key, passphrase, .. }) => given.passphrase = Some((key, passphrase)),
            Some(SignIn::Guest) | None => {}
        }
        let done = work(&given).map_err(|trouble| {
            let asks = matches!(trouble, Trouble::SignIn { .. });
            let guests = asks && !way.is_guest && self.connector.takes_guests(way);
            trouble.said(way.address.user.as_deref().unwrap_or(&self.name), guests)
        })?;
        match &ask.sign_in {
            Some(SignIn::Name { password, keep, .. }) => {
                self.connector.secrets.take(&password_of(&way.address), password, *keep);
            }
            Some(SignIn::Key { key, passphrase, keep }) => {
                self.connector.secrets.take(&passphrase_of(key), passphrase, *keep);
            }
            Some(SignIn::Guest) | None => {}
        }
        self.places.signed_in(way);
        Ok(done)
    }

    fn shares(&self, ask: &Connect) -> Say {
        let way = self.way(ask);
        let shares = self.signing_in(ask, &way, |given| self.connector.shares(&way, given));
        match shares {
            Ok(shares) => {
                let addresses: Vec<_> = shares.iter().map(|share| share.address.clone()).collect();
                self.places.offer(&way.address, &addresses);
                Say::Shares(shares)
            }
            Err(said) => said,
        }
    }

    /// Connects to where `ask` leads, unless `has_left` says that nobody
    /// waits for it any more.
    fn connect(&self, ask: &Connect, has_left: impl FnOnce() -> bool) -> Say {
        let way = self.way(ask);
        let kind = way.address.kind;
        if way.address.path().is_none() {
            return Say::Failed(Why::NoFolder);
        }
        let stands = self.places.stands(&way.address).filter(|_| ask.sign_in.is_none());
        let connected = if let Some((path, home)) = stands {
            Ok((path, names_in(&ask.to, &home)))
        } else {
            let opened = self.signing_in(ask, &way, |given| {
                let mut opened = self.connector.open(&way, given)?;
                let names = names_in(&ask.to, &opened.home);
                look_for(&mut opened, self.connector.owner, kind, &names)
                    .inspect_err(|_| opened.files.end())?;
                Ok((opened, names))
            });
            let (mut opened, names) = match opened {
                Ok(opened) => opened,
                Err(said) => return said,
            };
            if has_left() {
                opened.files.end();
                return Say::Failed(Why::NoAnswer);
            }
            let path = self.places.connected(way, opened, ask.sign_in.is_some());
            path.map(|path| (path, names))
        };
        let connected = connected.and_then(|(path, names)| {
            // One that is kept is written down as it is reached now.
            if let Some(name) = self.places.kept_as(&path).or(ask.keep.then_some(None)) {
                self.places.keep(&path, name)?;
            }
            Ok(names.iter().fold(path, |path, name| file_work::join(&path, name)))
        });
        connected.map_or_else(Say::Failed, Say::Connected)
    }

    /// Waits until nobody has asked anything for a while, and nothing would
    /// be lost by ending.
    pub fn wait_idle(&self) {
        while self.connections.load(Ordering::SeqCst) > 0
            || self.tree.idle() < IDLE
            || self.places.has_passing()
            || self.connector.secrets.has_typed()
        {
            thread::sleep(LOOK);
        }
    }
}

fn done(done: Result<(), Why>) -> Say {
    done.map_or_else(Say::Failed, |()| Say::Done)
}

/// Whom files that others own belong to here.
#[must_use]
pub fn owner() -> Who {
    Who { uid: sysapi::process::uid(), gid: sysapi::process::gid() }
}
