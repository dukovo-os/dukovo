// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder of an SFTP server as folder-server's files.
//!
//! The server knows files by path alone, so folder-server's `Paths` numbers
//! them, and `Kept` answers the looks that follow a listing and those at
//! the folders on the way to a file.
//!
//! Owners and modes: SFTP gives the numbers of accounts on the server,
//! which say nothing here, so every file is shown as the person's who has
//! the folder open, with the server's mode. A file that belongs to another
//! account than the one signed in there may still be theirs to write,
//! through a group or for all. Such a file is shown with the owner's bits
//! being the bits of all three, so that the kernel here does not refuse
//! what the server would allow. The server decides in the end.
//!
//! A connection that was lost is made again by the next call, and the open
//! files with it, by their paths, if they are still the same ([`Known`]).
//! What may be done twice is done again when the connection was lost under
//! it.
//!
//! A server without OpenSSH's `fsync` is not told to save a file, and a sync
//! asks it nothing: the protocol has no other word for it. Whether what was
//! written is there is then known by the file's size after it is closed, for
//! which the server is asked.
//!
//! A file is looked at as it is opened, and again when somebody asks after it
//! was read, each of which is a way there and back. To make up for one of
//! them, the answer to closing a file that was only read is not waited for.
//!
//! Nothing is logged. An `EIO` is mostly the server's `FAILURE`, whose
//! reason is in the server's own log, and `ENOTCONN` says that the
//! connection was lost.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use folder_server::{
    ANSWER_MAX, Changes, Errno, FileAttr, FileType, Files, Kept, Known, Links, Listed,
    ListingBound, Made, Paths, ROOT, Said, Space, TimeOrNow, Who, is_lost, is_name,
};

use crate::client::{Client, Stream};
use crate::wire::{Attrs, Name, open};

/// After this long without an answer, a call that may not be made twice
/// first makes sure that the connection is there.
const STALE_AFTER: Duration = Duration::from_secs(10);

/// How long leaving may take.
const LEAVE_WITHIN: Duration = Duration::from_secs(3);

/// The way to a server, for the first connection and for each after one was
/// lost.
pub trait Server: Send {
    /// What it makes.
    type Stream: Stream;

    /// Makes a stream to the server's SFTP subsystem, by `until`.
    ///
    /// # Errors
    ///
    /// An error of [`is_lost`] when the server is not to be reached, and
    /// `EACCES` when it does not take who asks.
    fn connect(&mut self, until: Instant) -> Result<Self::Stream, Errno>;
}

/// An open file.
struct Open {
    node: u64,
    /// The server's name for it, and the connection's number it is of.
    handle: Vec<u8>,
    connection: u64,
    /// The `OPEN` flags it was opened with.
    flags: u32,
    known: Known,
    said: Said<Attrs>,
}

/// A folder of an SFTP server.
pub struct SftpFs<S: Server> {
    server: S,
    client: Client<S::Stream>,
    /// How many connections there were.
    connection: u64,
    /// When the server last answered.
    answered: Instant,
    /// The longest a call takes, and [`STALE_AFTER`]: tests shorten both.
    pub(crate) answer_max: Duration,
    pub(crate) stale_after: Duration,
    /// The folder's path on the server, absolute.
    top: PathBuf,
    home: PathBuf,
    /// Whom the files are shown as belonging to.
    shown: Who,
    /// The number on the server of the account signed in there, if it could
    /// be told.
    signed_in: Option<u32>,
    keeps: Duration,
    paths: Paths,
    kept: Kept<u64, Attrs>,
    open: HashMap<u64, Open>,
    last_handle: u64,
    /// Where links may lead; anywhere if none.
    links: Option<Links>,
}

fn kind_of(mode: u32) -> FileType {
    match mode & libc::S_IFMT {
        libc::S_IFDIR => FileType::Directory,
        libc::S_IFLNK => FileType::Symlink,
        libc::S_IFIFO => FileType::NamedPipe,
        libc::S_IFSOCK => FileType::Socket,
        libc::S_IFCHR => FileType::CharDevice,
        libc::S_IFBLK => FileType::BlockDevice,
        _ => FileType::RegularFile,
    }
}

/// The type of a file whose server may not have said.
fn kind(attrs: &Attrs) -> FileType {
    attrs.mode.map_or(FileType::RegularFile, kind_of)
}

/// The `OPEN` flags for open(2)'s `flags`, without what makes a file, and
/// without `APPEND`: the kernel says where each write goes, and one handle
/// may write for a program that appends and for one that does not.
fn open_flags(flags: i32) -> u32 {
    match flags & libc::O_ACCMODE {
        libc::O_WRONLY => open::WRITE,
        libc::O_RDWR => open::READ | open::WRITE,
        _ => open::READ,
    }
}

/// A time as version 3 has it, in 32 bits of seconds since 1970.
fn seconds(time: TimeOrNow) -> u32 {
    let time = match time {
        TimeOrNow::SpecificTime(time) => time,
        TimeOrNow::Now => SystemTime::now(),
    };
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    u32::try_from(since.as_secs()).unwrap_or(u32::MAX)
}

/// What `attrs` say of an open file.
fn known(attrs: &Attrs) -> Known {
    Known::new(attrs.size, attrs.times.map(|(_, modified)| modified.into()), None)
}

/// Reads the names in an open folder that can be files'.
fn read_names<S: Stream>(
    client: &mut Client<S>,
    handle: &[u8],
    answer_max: Duration,
) -> Result<Vec<Name>, Errno> {
    let mut names = Vec::new();
    let mut said = ListingBound::default();
    while let Some(more) = client.readdir(handle)? {
        said.add(more.len(), more.iter().map(|name| name.name.len()).sum())?;
        names.extend(more.into_iter().filter(|name| is_name(OsStr::from_bytes(&name.name))));
        client.begin(Instant::now() + answer_max);
    }
    Ok(names)
}

impl<S: Server> SftpFs<S> {
    /// The folder `top` of `server`, a path there that is relative to the
    /// home folder of the account signed in. Its files are shown as
    /// `shown`'s, and what a listing said of them is kept for `keeps`, which
    /// is also how long the kernel may keep it. All is there by `until`.
    ///
    /// # Errors
    ///
    /// `ENOENT`, `EACCES` or `ENOTDIR` when `top` is no folder that can be
    /// opened, and what the connection fails with.
    pub fn new(
        mut server: S,
        top: PathBuf,
        shown: Who,
        keeps: Duration,
        until: Instant,
    ) -> Result<SftpFs<S>, Errno> {
        let mut client = Client::new(server.connect(until)?, until)?;
        let asked = top.into_os_string().into_vec();
        let top = client.realpath(if asked.is_empty() { b"." } else { &asked })?;
        if kind(&client.stat(&top)?) != FileType::Directory {
            return Err(libc::ENOTDIR);
        }
        // The protocol does not say who signed in. Their home folder, where
        // relative paths begin, is most likely theirs.
        let home = PathBuf::from(OsString::from_vec(client.realpath(b".")?));
        let signed_in = client.stat(b".").ok().and_then(|home| home.owner).map(|(uid, _)| uid);
        Ok(SftpFs {
            server,
            client,
            connection: 0,
            answered: Instant::now(),
            answer_max: ANSWER_MAX,
            stale_after: STALE_AFTER,
            top: PathBuf::from(OsString::from_vec(top)),
            home,
            shown,
            signed_in,
            keeps,
            paths: Paths::new(),
            kept: Kept::new(keeps),
            open: HashMap::new(),
            last_handle: 0,
            links: None,
        })
    }

    /// The home folder there of the account signed in, from the top of that
    /// computer.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Has links lead to files of this folder alone, which is seen at
    /// `path`: for whoever does not trust the server with the rest.
    #[must_use]
    pub fn seen_at(self, path: PathBuf) -> SftpFs<S> {
        let links = Some(Links::new(path, Some(self.top.clone())));
        SftpFs { links, ..self }
    }

    /// Makes the connection again if it was lost.
    fn ready(&mut self, until: Instant) -> Result<(), Errno> {
        if self.client.is_over() {
            self.client = Client::new(self.server.connect(until)?, until)?;
            self.connection += 1;
        }
        self.client.begin(until);
        Ok(())
    }

    /// Makes `call`, by `until`.
    fn once<T>(
        &mut self,
        until: Instant,
        call: impl FnOnce(&mut Client<S::Stream>) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        self.ready(until)?;
        let done = call(&mut self.client);
        if !self.client.is_over() {
            self.answered = Instant::now();
        }
        done
    }

    /// Makes `call`, and once more if the connection was lost under it: only
    /// for what may be done twice.
    fn twice<T>(
        &mut self,
        call: impl Fn(&mut Client<S::Stream>) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        let until = Instant::now() + self.answer_max;
        match self.once(until, &call) {
            Err(error) if is_lost(error) && Instant::now() < until => self.once(until, &call),
            done => done,
        }
    }

    /// Makes a call that may not be made twice. Nothing noticed a connection
    /// that was lost while nobody asked: after a while, a look at the folder
    /// finds that out first.
    fn single<T>(
        &mut self,
        call: impl FnOnce(&mut Client<S::Stream>) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        if self.answered.elapsed() >= self.stale_after {
            let top = self.path(ROOT)?;
            self.twice(|client| client.stat(&top))?;
        }
        self.once(Instant::now() + self.answer_max, call)
    }

    /// Makes `call`, which may be made twice, on the open file `handle`. It
    /// is opened again first if it is of a connection that was lost.
    fn on_file<T>(
        &mut self,
        handle: u64,
        call: impl Fn(&mut Client<S::Stream>, &[u8]) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        let until = Instant::now() + self.answer_max;
        match self.on_file_once(until, handle, &call) {
            Err(error) if is_lost(error) && Instant::now() < until => {
                self.on_file_once(until, handle, &call)
            }
            done => done,
        }
    }

    fn on_file_once<T>(
        &mut self,
        until: Instant,
        handle: u64,
        call: impl Fn(&mut Client<S::Stream>, &[u8]) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        self.ready(until)?;
        let connection = self.connection;
        let open = self.open.get(&handle).ok_or(libc::EBADF)?;
        if open.connection != connection {
            let (node, flags, mut was) = (open.node, open.flags, open.known);
            // What it was may be gone from its path meanwhile.
            let stale = |error| if error == libc::ENOENT { libc::ESTALE } else { error };
            let path = self.path(node).map_err(stale)?;
            let opened = self.once(until, |client| {
                let handle = client.open(&path, flags, Attrs::default())?;
                match client.fstat(&handle).and_then(|now| was.is_again(&known(&now))) {
                    Ok(()) => Ok(handle),
                    Err(error) => {
                        // Why it is not the file is the error to tell.
                        let _ = client.close(&handle);
                        Err(error)
                    }
                }
            });
            let open = self.open.get_mut(&handle).ok_or(libc::EBADF)?;
            open.handle = opened.map_err(stale)?;
            (open.connection, open.known) = (connection, was);
        }
        let handle = self.open.get(&handle).ok_or(libc::EBADF)?.handle.clone();
        self.once(until, |client| call(client, &handle))
    }

    /// The path on the server of `below`, which is relative to the folder.
    fn on_server(&self, below: &Path) -> Vec<u8> {
        let path =
            if below.as_os_str().is_empty() { self.top.clone() } else { self.top.join(below) };
        path.into_os_string().into_vec()
    }

    fn path(&self, node: u64) -> Result<Vec<u8>, Errno> {
        Ok(self.on_server(&self.paths.path(node)?))
    }

    fn path_in(&self, folder: u64, name: &OsStr) -> Result<Vec<u8>, Errno> {
        Ok(self.on_server(&self.paths.path_in(folder, name)?))
    }

    /// Asks what node `node` is, through `handle` if it is open.
    fn ask(&mut self, node: u64, handle: Option<u64>) -> Result<Attrs, Errno> {
        if let Some(handle) = handle {
            return self.on_file(handle, Client::fstat);
        }
        let path = self.path(node)?;
        // The folder itself may be reached through a link.
        self.twice(|client| if node == ROOT { client.stat(&path) } else { client.lstat(&path) })
    }

    fn lstat(&mut self, path: &[u8]) -> Result<Attrs, Errno> {
        self.twice(|client| client.lstat(path))
    }

    /// Lets go of what listings said of `name` in `folder`, which was made,
    /// removed or replaced there, and of the folder, whose times that alters.
    fn name_changed(&mut self, folder: u64, name: &OsStr) {
        self.kept.changed(|listed| *listed == folder, name);
        self.changed(folder);
    }

    /// Lets go of what a listing said of node `node`, and opening it.
    fn changed(&mut self, node: u64) {
        let open = self.open.values_mut().filter(|open| open.node == node);
        open.for_each(|open| open.said.forget());
        if let Some((folder, name)) = self.paths.place(node) {
            self.kept.changed(|listed| *listed == folder, name);
        }
    }

    /// Has the server be asked what node `node` is, whatever a listing said.
    fn ask_again(&mut self, node: u64) {
        if let Some((folder, name)) = self.paths.place(node) {
            self.kept.ask_again(|listed| *listed == folder, name);
        }
    }

    /// Takes note that the server has `attrs` at the path of node `node`,
    /// which is open. If that is another file, or one that somebody else
    /// wrote to, it gets a number of its own, so that the kernel opens it and
    /// does not take the open one for it.
    fn found_again(&mut self, node: u64, attrs: &Attrs) {
        let now = known(attrs);
        let mut is_other = false;
        for open in self.open.values_mut().filter(|open| open.node == node) {
            open.said.forget();
            is_other |= open.known.clone().is_again(&now).is_err();
        }
        if is_other && let Some((folder, name)) = self.paths.place(node) {
            let name = name.to_owned();
            self.paths.removed(folder, &name);
        }
    }

    /// The attributes of node `node`, of what the server says.
    fn attr(&self, node: u64, attrs: &Attrs) -> FileAttr {
        let mode = attrs.mode.unwrap_or(libc::S_IFREG | 0o600);
        let is_anothers = self.signed_in.zip(attrs.owner).is_some_and(|(me, (uid, _))| me != uid);
        let mut perm = mode & 0o7777;
        if is_anothers {
            perm |= (perm & 0o070) << 3 | (perm & 0o007) << 6;
        }
        let (accessed, modified) = attrs.times.unwrap_or_default();
        let time = |seconds: u32| UNIX_EPOCH + Duration::from_secs(seconds.into());
        let size = attrs.size.unwrap_or(0);
        FileAttr {
            ino: node,
            size,
            blocks: size.div_ceil(512),
            atime: time(accessed),
            mtime: time(modified),
            ctime: time(modified),
            crtime: time(modified),
            kind: kind_of(mode),
            perm: perm as u16,
            nlink: 1,
            uid: self.shown.uid,
            gid: self.shown.gid,
            rdev: 0,
            blksize: 32 << 10,
            flags: 0,
        }
    }

    /// The attributes of `name` in `folder`, whose number the kernel is
    /// given once more.
    fn given(&mut self, folder: u64, name: &OsStr, attrs: &Attrs) -> FileAttr {
        let node = self.paths.give(folder, name);
        self.attr(node, attrs)
    }

    /// [`SftpFs::given`], for what was just made at `path`.
    fn made(&mut self, folder: u64, name: &OsStr, path: &[u8]) -> Result<FileAttr, Errno> {
        let attrs = self.lstat(path)?;
        Ok(self.given(folder, name, &attrs))
    }

    /// `EEXIST` if making `path` failed because something is there: OpenSSH
    /// says no more than `FAILURE` of that.
    fn taken(&mut self, error: Errno, path: &[u8]) -> Errno {
        if error == libc::EIO && self.lstat(path).is_ok() { libc::EEXIST } else { error }
    }

    /// The names in the folder at `path` that can be files'. A large folder
    /// is many answers, each with a time of its own.
    fn names(&mut self, path: &[u8]) -> Result<Vec<Name>, Errno> {
        let answer_max = self.answer_max;
        self.twice(|client| {
            let handle = client.opendir(path)?;
            let names = read_names(client, &handle, answer_max);
            // All that was wanted of it is read, or its error is at hand.
            let _ = client.close(&handle);
            names
        })
    }

    /// Why the rename of `from` to `to` failed, where OpenSSH says no more
    /// than `FAILURE`.
    fn why_not_renamed(
        &mut self,
        error: Errno,
        from: &[u8],
        to: &[u8],
        may_replace: bool,
    ) -> Errno {
        if error != libc::EIO {
            return error;
        }
        let Ok(there) = self.lstat(to) else { return error };
        if !may_replace {
            return libc::EEXIST;
        }
        if kind(&there) != FileType::Directory {
            return error;
        }
        match self.lstat(from) {
            Ok(moved) if kind(&moved) != FileType::Directory => libc::EISDIR,
            _ if self.names(to).is_ok_and(|names| !names.is_empty()) => libc::ENOTEMPTY,
            _ => error,
        }
    }

    /// Why writing `length` bytes to node `node` failed: OpenSSH says no more
    /// than `FAILURE` of a disk that is full.
    fn why_not_written(&mut self, error: Errno, node: u64, length: u64) -> Errno {
        if error != libc::EIO || !self.client.extensions().statvfs {
            return error;
        }
        let Ok(path) = self.path(node) else { return error };
        let room = self.twice(|client| client.statvfs(&path));
        let is_full = room.is_ok_and(|room| room.available.saturating_mul(room.block) < length);
        if is_full { libc::ENOSPC } else { error }
    }

    /// Keeps a file that this connection opened as `flags` say.
    fn keep_open(&mut self, node: u64, handle: Vec<u8>, flags: u32, attrs: &Attrs) -> u64 {
        self.last_handle += 1;
        let (connection, known) = (self.connection, known(attrs));
        let said = Said::new(*attrs, self.keeps);
        self.open.insert(self.last_handle, Open { node, handle, connection, flags, known, said });
        self.last_handle
    }

    /// Notes what happens to node `node` wherever it is open.
    fn note(&mut self, node: u64, happens: impl Fn(&mut Known)) {
        let open = self.open.values_mut().filter(|open| open.node == node);
        open.for_each(|open| happens(&mut open.known));
    }

    /// What `changes` ask of a file that is `before`, as SFTP says it.
    fn new_attrs(changes: &Changes, before: &Attrs) -> Attrs {
        // Both times go together: the one that stays is sent as it was.
        let times = (changes.accessed.is_some() || changes.modified.is_some()).then(|| {
            let (accessed, modified) = before.times.unwrap_or_default();
            (changes.accessed.map_or(accessed, seconds), changes.modified.map_or(modified, seconds))
        });
        let mode = changes.mode.map(|mode| mode & 0o7777);
        Attrs { size: changes.size, owner: None, mode, times }
    }
}

impl<S: Server> Files for SftpFs<S> {
    fn keeps(&self) -> Duration {
        self.keeps
    }

    fn look_up(&mut self, _: Who, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        // What is open is asked for, however newly it was listed: whoever
        // opens the name from here on may get the file that is open.
        let open = self.paths.at(folder, name);
        let open = open.filter(|node| self.open.values().any(|open| open.node == *node));
        let kept = self.kept.find(&folder, name).copied().filter(|_| open.is_none());
        let attrs = match kept.or_else(|| self.kept.way(&folder, name).copied()) {
            Some(attrs) => attrs,
            None => {
                let path = self.path_in(folder, name)?;
                let attrs = self.lstat(&path)?;
                if let Some(node) = open {
                    self.found_again(node, &attrs);
                }
                if attrs.mode.is_some_and(|mode| mode & libc::S_IFMT == libc::S_IFDIR) {
                    self.kept.put_way(folder, name, attrs);
                }
                attrs
            }
        };
        Ok(self.given(folder, name, &attrs))
    }

    fn forget(&mut self, node: u64, count: u64) {
        self.paths.forget(node, count);
    }

    fn attributes(&mut self, _: Who, node: u64) -> Result<FileAttr, Errno> {
        let kept = self.paths.place(node).and_then(|(folder, name)| self.kept.find(&folder, name));
        let attrs = match kept {
            Some(&attrs) => attrs,
            None => self.ask(node, None)?,
        };
        Ok(self.attr(node, &attrs))
    }

    fn look_through(&mut self, who: Who, node: u64, handle: u64) -> Result<FileAttr, Errno> {
        let Some(open) = self.open.get(&handle) else { return self.attributes(who, node) };
        let attrs = match open.said.get() {
            Some(attrs) => attrs,
            None => self.ask(node, Some(handle))?,
        };
        Ok(self.attr(node, &attrs))
    }

    fn set(&mut self, _: Who, node: u64, changes: &Changes) -> Result<FileAttr, Errno> {
        let is_other = |new: Option<u32>, shown| new.is_some_and(|new| new != shown);
        if is_other(changes.uid, self.shown.uid) || is_other(changes.gid, self.shown.gid) {
            return Err(libc::EPERM);
        }
        let handle = changes.handle.filter(|handle| self.open.contains_key(handle));
        let before = self.ask(node, handle)?;
        let attrs = Self::new_attrs(changes, &before);
        if attrs != Attrs::default() {
            self.changed(node);
            let length = attrs.size.or(before.size).unwrap_or(0);
            self.note(node, |known| known.resizes(length));
            if let Some(handle) = handle {
                self.on_file(handle, |client, handle| client.fsetstat(handle, attrs))?;
            } else {
                // SETSTAT follows a link, to a file that was not meant.
                if node != ROOT && kind(&before) == FileType::Symlink {
                    return Err(libc::EOPNOTSUPP);
                }
                let path = self.path(node)?;
                self.twice(|client| client.setstat(&path, attrs))?;
            }
        }
        let after = self.ask(node, handle)?;
        self.note(node, |open| open.is_now(&known(&after)));
        Ok(self.attr(node, &after))
    }

    fn read_link(&mut self, _: Who, node: u64) -> Result<Vec<u8>, Errno> {
        let path = self.path(node)?;
        let target = self.twice(|client| client.readlink(&path))?;
        if target.contains(&0) {
            return Err(libc::EIO);
        }
        let Some(links) = &self.links else { return Ok(target) };
        let folder = self.paths.folder(node);
        let folder = folder.as_ref().map(|(folder, is_sure)| (folder.as_path(), *is_sure));
        links.text(&target, folder).ok_or(libc::EACCES)
    }

    fn make(
        &mut self,
        _: Who,
        folder: u64,
        name: &OsStr,
        made: Made<'_>,
        mode: u32,
    ) -> Result<FileAttr, Errno> {
        let path = self.path_in(folder, name)?;
        let done = match made {
            Made::Folder => {
                let attrs = Attrs { mode: Some(mode), ..Attrs::default() };
                self.single(|client| client.mkdir(&path, attrs))
            }
            Made::Link(target) => self.single(|client| client.symlink(target.as_bytes(), &path)),
            Made::Fifo | Made::Socket => return Err(libc::EPERM),
        };
        self.name_changed(folder, name);
        done.map_err(|error| self.taken(error, &path))?;
        self.made(folder, name, &path)
    }

    fn remove(&mut self, _: Who, folder: u64, name: &OsStr, is_folder: bool) -> Result<(), Errno> {
        let path = self.path_in(folder, name)?;
        let done = self.single(
            |client| {
                if is_folder { client.rmdir(&path) } else { client.remove(&path) }
            },
        );
        self.name_changed(folder, name);
        done.map_err(|error| {
            let is_full = error == libc::EIO
                && is_folder
                && self.names(&path).is_ok_and(|names| !names.is_empty());
            if is_full { libc::ENOTEMPTY } else { error }
        })?;
        self.paths.removed(folder, name);
        Ok(())
    }

    /// OpenSSH's server does a `RENAME` of a file as a link and an unlink,
    /// so both names are there for a moment. For a folder it looks whether
    /// the new name is free and then renames, so an empty folder that
    /// another makes there in between is replaced. Some other servers replace
    /// a file as well, which the protocol does not want, so the new name is
    /// looked at first; what another makes there right after that is lost.
    fn rename(
        &mut self,
        _: Who,
        from: (u64, &OsStr),
        to: (u64, &OsStr),
        replace: bool,
    ) -> Result<(), Errno> {
        if self.paths.is_within(to.0, from) {
            return Err(libc::EINVAL);
        }
        let (source, target) = (self.path_in(from.0, from.1)?, self.path_in(to.0, to.1)?);
        if !replace {
            match self.lstat(&target) {
                Ok(_) => return Err(libc::EEXIST),
                Err(libc::ENOENT) => {}
                Err(error) => return Err(error),
            }
        }
        let may_replace = replace && self.client.extensions().posix_rename;
        let done = self.single(|client| {
            if may_replace {
                client.posix_rename(&source, &target)
            } else {
                client.rename(&source, &target)
            }
        });
        self.name_changed(from.0, from.1);
        self.name_changed(to.0, to.1);
        done.map_err(|error| self.why_not_renamed(error, &source, &target, may_replace))?;
        self.paths.moved(from, to);
        Ok(())
    }

    fn link(&mut self, _: Who, node: u64, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        if !self.client.extensions().hardlink {
            return Err(libc::EPERM);
        }
        let (source, path) = (self.path(node)?, self.path_in(folder, name)?);
        let done = self.single(|client| client.hardlink(&source, &path));
        self.name_changed(folder, name);
        done.map_err(|error| self.taken(error, &path))?;
        self.made(folder, name, &path)
    }

    fn open(&mut self, _: Who, node: u64, flags: i32) -> Result<u64, Errno> {
        let path = self.path(node)?;
        let asked = open_flags(flags);
        let is_cut = flags & libc::O_TRUNC != 0;
        if is_cut {
            self.changed(node);
            self.note(node, |known| known.resizes(0));
        }
        self.ask_again(node);
        let (handle, attrs) = self.twice(|client| {
            let handle = client.open(&path, asked, Attrs::default())?;
            // `TRUNC` goes only with `CREAT`, which would make a file that
            // another has just removed.
            let empty = Attrs { size: Some(0), ..Attrs::default() };
            let cut = if is_cut { client.fsetstat(&handle, empty) } else { Ok(()) };
            match cut.and_then(|()| client.fstat(&handle)) {
                Ok(attrs) => Ok((handle, attrs)),
                Err(error) => {
                    // The error of the change or the look is the one to tell.
                    let _ = client.close(&handle);
                    Err(error)
                }
            }
        })?;
        Ok(self.keep_open(node, handle, asked, &attrs))
    }

    fn create(
        &mut self,
        _: Who,
        folder: u64,
        name: &OsStr,
        mode: u32,
        flags: i32,
    ) -> Result<(FileAttr, u64), Errno> {
        let path = self.path_in(folder, name)?;
        let is_exclusive = flags & libc::O_EXCL != 0;
        let mut asked = open_flags(flags) | open::CREAT;
        if is_exclusive {
            asked |= open::EXCL;
        }
        if flags & libc::O_TRUNC != 0 {
            asked |= open::TRUNC;
        }
        self.name_changed(folder, name);
        let done = self.single(|client| {
            let handle =
                client.open(&path, asked, Attrs { mode: Some(mode), ..Attrs::default() })?;
            match client.fstat(&handle) {
                Ok(attrs) => Ok((handle, attrs)),
                Err(error) => {
                    // The error of the look is the one to tell.
                    let _ = client.close(&handle);
                    Err(error)
                }
            }
        });
        let (handle, attrs) =
            done.map_err(|error| if is_exclusive { self.taken(error, &path) } else { error })?;
        let file = self.given(folder, name, &attrs);
        Ok((file, self.keep_open(file.ino, handle, open_flags(flags), &attrs)))
    }

    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
        self.open.get_mut(&handle).ok_or(libc::EBADF)?.said.forget();
        self.on_file(handle, |client, handle| client.read(handle, offset, size))
    }

    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, Errno> {
        let length = u32::try_from(data.len()).map_err(|_| libc::EINVAL)?;
        let end = offset.checked_add(length.into()).ok_or(libc::EFBIG)?;
        let node = self.open.get(&handle).ok_or(libc::EBADF)?.node;
        self.changed(node);
        self.note(node, |known| known.writes(end));
        let written = self.on_file(handle, |client, handle| client.write(handle, offset, data));
        written.map_err(|error| self.why_not_written(error, node, length.into()))?;
        self.note(node, |known| known.wrote(end));
        Ok(length)
    }

    fn sync(&mut self, handle: u64) -> Result<(), Errno> {
        self.on_file(handle, |client, handle| {
            if client.extensions().fsync { client.fsync(handle) } else { Ok(()) }
        })?;
        let node = self.open.get(&handle).ok_or(libc::EBADF)?.node;
        self.note(node, Known::is_saved);
        self.open.get_mut(&handle).ok_or(libc::EBADF)?.known.is_whole()
    }

    fn close(&mut self, handle: u64) -> Result<(), Errno> {
        let open = self.open.remove(&handle).ok_or(libc::EBADF)?;
        // The server let go of it with its connection.
        if self.client.is_over() || open.connection != self.connection {
            return Ok(());
        }
        let until = Instant::now() + self.answer_max;
        if open.flags & open::WRITE == 0 {
            self.client.begin(until);
            return self.client.let_go(&open.handle);
        }
        // Whoever wrote it looks next whether all of it is there.
        self.ask_again(open.node);
        self.once(until, |client| client.close(&open.handle))
    }

    fn list(&mut self, _: Who, node: u64) -> Result<Vec<Listed>, Errno> {
        let path = self.path(node)?;
        let names = self.names(&path)?;
        let mut listed = Vec::with_capacity(names.len());
        let mut files = HashMap::new();
        for Name { name, attrs } in names {
            let name = OsString::from_vec(name);
            listed.push(Listed { name: name.clone(), kind: kind(&attrs) });
            // Without a type there is nothing to answer a look with.
            if attrs.mode.is_some() {
                files.insert(name, attrs);
            }
        }
        self.kept.put(node, files);
        Ok(listed)
    }

    fn space(&mut self, _: Who, node: u64) -> Result<Space, Errno> {
        if !self.client.extensions().statvfs {
            return Ok(Space::default());
        }
        let path = self.path(node)?;
        let room = self.twice(|client| client.statvfs(&path))?;
        let short = |size: u64| u32::try_from(size).unwrap_or(u32::MAX);
        Ok(Space {
            block: short(room.block),
            blocks: room.blocks,
            free: room.free,
            available: room.available,
            files: room.files,
            files_free: room.files_free,
            name_max: short(room.name_max),
        })
    }

    fn end(&mut self) {
        self.client.begin(Instant::now() + self.answer_max.min(LEAVE_WITHIN));
        for (_, open) in self.open.drain() {
            if open.connection == self.connection {
                // Nobody hears of an error. A connection that is over, or
                // ends with this, is asked nothing more.
                let _ = self.client.close(&open.handle);
            }
        }
    }
}
