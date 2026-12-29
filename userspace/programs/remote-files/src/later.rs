// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of a place that is connected to when somebody first looks into
//! it, so that a computer that is away holds up nobody at sign-in.
//!
//! The place's thread and the list of places share how it stands
//! ([`Standing`]): the list tells people, and hands the place the connection
//! that a person just signed in with.

use std::ffi::OsStr;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use file_work::network::State;
use folder_server::{
    Changes, Errno, FileAttr, Files, Followers, Listed, Made, ROOT, Space, Who, folder, is_lost,
};

use crate::connect::Opened;
use crate::trouble::{Again, Trouble};

/// How long a computer that was not reached is left alone: much looks into a
/// folder at once, and each would wait as long as the first.
const REST: Duration = Duration::from_secs(5);

/// How a place stands. A clone is the same.
#[derive(Clone)]
pub struct Standing {
    inner: Arc<Mutex<Inner>>,
    followers: Followers,
}

struct Inner {
    state: State,
    protocol: Option<String>,
    is_encrypted: bool,
    /// A connection for the place to go on with.
    handed: Option<Box<dyn Files>>,
    /// Whether the place has had a connection, by which its files are
    /// numbered: another cannot take its place.
    has_files: bool,
    /// What keeps those files from connecting again.
    again: Again,
}

/// What of a place's standing its list tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stands {
    /// How it stands.
    pub state: State,
    /// How it is reached.
    pub protocol: Option<String>,
    /// Whether what is sent is encrypted.
    pub is_encrypted: bool,
}

impl Standing {
    /// That of a place nobody has looked into, of which `followers` hear.
    #[must_use]
    pub fn new(followers: Followers) -> Standing {
        let inner = Inner {
            state: State::Waiting,
            protocol: None,
            is_encrypted: false,
            handed: None,
            has_files: false,
            again: Again::default(),
        };
        Standing { inner: Arc::new(Mutex::new(inner)), followers }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How it stands now.
    #[must_use]
    pub fn stands(&self) -> Stands {
        let inner = self.lock();
        let protocol = inner.protocol.clone().filter(|_| inner.state == State::Connected);
        Stands { state: inner.state, protocol, is_encrypted: inner.is_encrypted }
    }

    /// Whether it was ever connected.
    #[must_use]
    pub fn was_reached(&self) -> bool {
        self.lock().has_files
    }

    /// Hands the place `opened` to go on with. Gives it back if the place
    /// has files already.
    ///
    /// # Errors
    ///
    /// `opened`, which was not taken.
    pub fn hand(&self, opened: Opened) -> Result<(), Opened> {
        let mut inner = self.lock();
        if inner.has_files {
            return Err(opened);
        }
        self.connected(&mut inner, &opened);
        inner.handed = Some(opened.files);
        Ok(())
    }

    fn connected(&self, inner: &mut Inner, opened: &Opened) {
        inner.protocol = Some(opened.protocol.clone());
        inner.is_encrypted = opened.is_encrypted;
        inner.has_files = true;
        inner.again = opened.again.clone();
        self.set(inner, State::Connected);
    }

    fn set(&self, inner: &mut Inner, state: State) {
        if inner.state != state {
            inner.state = state;
            self.followers.changed();
        }
    }
}

/// What connects.
pub type Connect = Box<dyn FnMut() -> Result<Opened, Trouble> + Send>;

/// The files of a place.
pub struct Later {
    owner: Who,
    standing: Standing,
    connect: Connect,
    files: Option<Box<dyn Files>>,
    /// When the last try failed, and with what.
    failed: Option<(Instant, Errno)>,
}

impl Later {
    /// Those of a place that stands as `standing` says and is connected to by
    /// `connect`.
    #[must_use]
    pub fn new(owner: Who, standing: Standing, connect: Connect) -> Later {
        Later { owner, standing, connect, files: None, failed: None }
    }

    /// The files, once the computer is connected to.
    fn files(&mut self) -> Result<&mut Box<dyn Files>, Errno> {
        if self.files.is_none() {
            self.files = Some(self.connected()?);
        }
        self.files.as_mut().ok_or(libc::EIO)
    }

    fn connected(&mut self) -> Result<Box<dyn Files>, Errno> {
        if let Some(files) = self.standing.lock().handed.take() {
            return Ok(files);
        }
        if let Some((at, error)) = self.failed
            && at.elapsed() < REST
        {
            return Err(error);
        }
        let connected = (self.connect)();
        let mut inner = self.standing.lock();
        // The person signed in meanwhile.
        if let Some(files) = inner.handed.take() {
            return Ok(files);
        }
        match connected {
            Ok(opened) => {
                self.standing.connected(&mut inner, &opened);
                Ok(opened.files)
            }
            Err(trouble) => {
                self.standing.set(&mut inner, trouble.state());
                drop(inner);
                crate::report(&format!("a place is not connected to: {trouble:?}"));
                let error = trouble.errno();
                self.failed = Some((Instant::now(), error));
                Err(error)
            }
        }
    }

    /// Makes `call`, and tells by how it ends whether the computer is there,
    /// and lets the person in.
    fn on<T>(&mut self, call: impl FnOnce(&mut dyn Files) -> Result<T, Errno>) -> Result<T, Errno> {
        let done = call(&mut **self.files()?);
        let mut inner = self.standing.lock();
        let trouble = inner.again.take().filter(|_| done.is_err());
        let state = match (&trouble, &done) {
            (Some(trouble), _) => trouble.state(),
            (None, Err(error)) if is_lost(*error) => State::Unreachable,
            (None, _) => State::Connected,
        };
        if let Err(error) = &done
            && state != State::Connected
            && inner.state != state
        {
            let error = io::Error::from_raw_os_error(*error);
            let why = trouble.map_or(error.to_string(), |trouble| format!("{trouble:?}"));
            crate::report(&format!("a place is not reached any more: {why}"));
        }
        self.standing.set(&mut inner, state);
        drop(inner);
        done
    }
}

impl Files for Later {
    fn look_up(&mut self, who: Who, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        self.on(|files| files.look_up(who, folder, name))
    }

    fn forget(&mut self, node: u64, count: u64) {
        if let Some(files) = &mut self.files {
            files.forget(node, count);
        }
    }

    fn attributes(&mut self, who: Who, node: u64) -> Result<FileAttr, Errno> {
        // `ls /network/nas` asks what the place is, and does not look into it.
        if node == ROOT && self.files.is_none() {
            return Ok(folder(self.owner, 0o700));
        }
        self.on(|files| files.attributes(who, node))
    }

    fn look_through(&mut self, who: Who, node: u64, handle: u64) -> Result<FileAttr, Errno> {
        self.on(|files| files.look_through(who, node, handle))
    }

    fn set(&mut self, who: Who, node: u64, changes: &Changes) -> Result<FileAttr, Errno> {
        self.on(|files| files.set(who, node, changes))
    }

    fn read_link(&mut self, who: Who, node: u64) -> Result<Vec<u8>, Errno> {
        self.on(|files| files.read_link(who, node))
    }

    fn make(
        &mut self,
        who: Who,
        folder: u64,
        name: &OsStr,
        made: Made<'_>,
        mode: u32,
    ) -> Result<FileAttr, Errno> {
        self.on(|files| files.make(who, folder, name, made, mode))
    }

    fn remove(
        &mut self,
        who: Who,
        folder: u64,
        name: &OsStr,
        is_folder: bool,
    ) -> Result<(), Errno> {
        self.on(|files| files.remove(who, folder, name, is_folder))
    }

    fn rename(
        &mut self,
        who: Who,
        from: (u64, &OsStr),
        to: (u64, &OsStr),
        replace: bool,
    ) -> Result<(), Errno> {
        self.on(|files| files.rename(who, from, to, replace))
    }

    fn link(&mut self, who: Who, node: u64, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        self.on(|files| files.link(who, node, folder, name))
    }

    fn open(&mut self, who: Who, node: u64, flags: i32) -> Result<u64, Errno> {
        self.on(|files| files.open(who, node, flags))
    }

    fn create(
        &mut self,
        who: Who,
        folder: u64,
        name: &OsStr,
        mode: u32,
        flags: i32,
    ) -> Result<(FileAttr, u64), Errno> {
        self.on(|files| files.create(who, folder, name, mode, flags))
    }

    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
        self.on(|files| files.read(handle, offset, size))
    }

    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, Errno> {
        self.on(|files| files.write(handle, offset, data))
    }

    fn sync(&mut self, handle: u64) -> Result<(), Errno> {
        self.on(|files| files.sync(handle))
    }

    fn close(&mut self, handle: u64) -> Result<(), Errno> {
        // It never tries to reach a computer that is lost, so it says nothing
        // about whether it is.
        self.files.as_mut().map_or(Err(libc::EBADF), |files| files.close(handle))
    }

    fn list(&mut self, who: Who, node: u64) -> Result<Vec<Listed>, Errno> {
        self.on(|files| files.list(who, node))
    }

    fn space(&mut self, who: Who, node: u64) -> Result<Space, Errno> {
        self.on(|files| files.space(who, node))
    }

    fn end(&mut self) {
        let mut handed = self.standing.lock().handed.take();
        for files in self.files.iter_mut().chain(&mut handed) {
            files.end();
        }
    }
}
