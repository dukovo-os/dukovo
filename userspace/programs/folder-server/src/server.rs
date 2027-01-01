// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel's requests, each given to its place and answered from there.
//!
//! What is about the folders above the places is answered at once, by what
//! the tree has: a look at `/network`, or at the root of a place, asks no
//! other computer. A place is asked first when somebody looks into it.

use std::ffi::OsStr;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use fuser::{
    FileAttr, FileType, Filesystem, KernelConfig, ReplyAttr, ReplyCreate, ReplyData,
    ReplyDirectory, ReplyEmpty, ReplyEntry, ReplyOpen, ReplyStatfs, ReplyWrite, Request, Session,
    SessionACL, TimeOrNow,
};

use crate::listing;
use crate::nodes::Node;
use crate::place::{Place, Worker};
use crate::tree::{Child, FolderId, PlaceId, Tree};
use crate::{Changes, Errno, Listed, Made, ROOT, Who, dated, folder, is_name};

/// The most bytes of one write.
const WRITE_MAX: u32 = 1 << 20;

/// How long the kernel may keep what it is told of a folder above the
/// places.
const FOLDERS_KEEP: Duration = Duration::from_secs(1);

/// The number in a listing that says a name's node has no number yet, as
/// libfuse's `FUSE_UNKNOWN_INO`.
const NOT_NUMBERED: u64 = 0xffff_ffff;

/// How long after an accept(2) that failed the next one is tried.
const ACCEPT_AGAIN: Duration = Duration::from_secs(1);

/// The most names of an answer: each takes 32 bytes or more of its 8 KiB.
const LISTED_AT_ONCE: usize = 256;

/// `renameat2`'s flag that a name which is there is not replaced.
const NOREPLACE: u32 = 1;

/// Where a connection stands that is to be served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begins {
    /// Nobody has answered on it yet.
    New,
    /// The kernel's `INIT` has been answered, by this program's maker or by
    /// an earlier server.
    Going,
}

/// Serves `tree` on `connection`, a descriptor of `/devices/fuse`, until
/// the kernel lets go of the filesystem.
///
/// # Errors
///
/// What the connection fails with.
pub fn serve(
    tree: &Tree,
    connection: OwnedFd,
    #[cfg_attr(
        not(target_os = "radix"),
        allow(unused_variables, reason = "only Radix's fuser takes up a connection that goes on")
    )]
    begins: Begins,
) -> io::Result<()> {
    let server = Server { tree: tree.clone() };
    #[cfg(target_os = "radix")]
    let mut session = match begins {
        Begins::New => Session::from_fd(server, connection, SessionACL::All),
        Begins::Going => Session::from_fd_initialized(server, connection, SessionACL::All),
    };
    #[cfg(not(target_os = "radix"))]
    let mut session = Session::from_fd(server, connection, SessionACL::All);
    session.run()
}

/// The next connection to `listener`, however long that takes. What accept(2)
/// fails with goes to `report`: a connection that ended before it was taken,
/// or a moment without a free descriptor, ends no server.
pub fn next_connection(listener: &UnixListener, report: fn(&str)) -> UnixStream {
    loop {
        match listener.accept() {
            Ok((stream, _)) => return stream,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                report(&format!("a connection was not taken: {error}"));
                std::thread::sleep(ACCEPT_AGAIN);
            }
        }
    }
}

struct Server {
    tree: Tree,
}

/// Where a request goes.
enum To {
    Folder(FolderId),
    /// A place, and its number of the node.
    Place(Arc<Place>, PlaceId, u64),
}

/// A call that has no answer yet: while there is one, the server is not
/// idle.
struct Running(Tree);

impl Drop for Running {
    fn drop(&mut self) {
        let mut inner = self.0.lock();
        inner.running -= 1;
        inner.asked = Instant::now();
    }
}

impl Server {
    /// Where a request about the kernel's `number` goes.
    fn to(&self, number: u64) -> Result<To, Errno> {
        let mut inner = self.tree.lock();
        inner.asked = Instant::now();
        match inner.node(number).ok_or(libc::ESTALE)? {
            Node::Folder(folder) => Ok(To::Folder(folder)),
            Node::In(id, node) => {
                let place = inner.place(id).ok_or(libc::ESTALE)?;
                Ok(To::Place(place, id, node))
            }
        }
    }

    fn running(&self) -> Running {
        self.tree.lock().running += 1;
        Running(self.tree.clone())
    }

    /// Has `work` done at the place of node `number`, and `answer` told what
    /// came of it. In a folder above the places it fails with `above`.
    fn at<T>(
        &self,
        number: u64,
        above: Errno,
        work: impl FnOnce(&mut Worker, u64) -> Result<T, Errno> + Send + 'static,
        answer: impl FnOnce(Result<T, Errno>) + Send + 'static,
    ) {
        let (place, node) = match self.to(number) {
            Ok(To::Place(place, _, node)) => (place, node),
            Ok(To::Folder(_)) => return answer(Err(above)),
            Err(err) => return answer(Err(err)),
        };
        let running = self.running();
        place.call(move |worker| {
            let done = worker.and_then(|worker| work(worker, node));
            let ended = done.as_ref().map(drop).map_err(|&err| err);
            answer(done);
            drop(running);
            ended
        });
    }

    /// [`Server::at`], for what finds or makes a file in the folder
    /// `number`: `answer` gets its attributes, with the number that the
    /// kernel is given for it, and how long they keep.
    fn finds<T: 'static>(
        &self,
        number: u64,
        above: Errno,
        work: impl FnOnce(&mut Worker, u64) -> Result<(FileAttr, T), Errno> + Send + 'static,
        answer: impl FnOnce(Result<(FileAttr, Duration, T), Errno>) + Send + 'static,
    ) {
        let id = match self.to(number) {
            Ok(To::Place(_, id, _)) => id,
            Ok(To::Folder(_)) => return answer(Err(above)),
            Err(err) => return answer(Err(err)),
        };
        let tree = self.tree.clone();
        let found = move |worker: &mut Worker, node| {
            let (attributes, more) = work(worker, node)?;
            let ino = tree.lock().give(id, attributes.ino);
            Ok((FileAttr { ino, ..attributes }, worker.files.keeps(), more))
        };
        self.at(number, above, found, answer);
    }

    /// The attributes of a folder above the places, or of the root of one.
    fn above(&self, number: u64) -> FileAttr {
        // The person's to look into; what is in it is not made by hand.
        let attributes = dated(folder(self.tree.owner, 0o500), self.tree.made);
        FileAttr { ino: number, ..attributes }
    }

    /// The attributes of the root of a place, which none was asked about.
    fn place_root(&self, number: u64) -> FileAttr {
        FileAttr { perm: 0o700, ..self.above(number) }
    }

    /// Whether `number` is the root of a place in a tree of several.
    fn is_place_root(&self, number: u64) -> bool {
        let inner = self.tree.lock();
        inner.alone.is_none() && matches!(inner.node(number), Some(Node::In(_, ROOT)))
    }

    /// Finds `name` in a folder above the places.
    fn find_above(&self, folder: FolderId, name: &OsStr) -> Result<FileAttr, Errno> {
        let name = name.to_str().ok_or(libc::ENOENT)?;
        let (number, child) = {
            let mut inner = self.tree.lock();
            let child = inner.child(folder, name).ok_or(libc::ENOENT)?;
            let node = match child {
                Child::Folder(folder) => Node::Folder(folder),
                Child::Place(place) => Node::In(place, ROOT),
            };
            (inner.nodes.give(node), child)
        };
        Ok(match child {
            Child::Folder(_) => self.above(number),
            Child::Place(_) => self.place_root(number),
        })
    }
}

/// The next names of folder `node` from `cursor` on, as many as one answer
/// has room for, each with the cursor after it. From 0 on it is listed anew.
fn read_on(
    worker: &mut Worker,
    who: Who,
    node: u64,
    cursor: i64,
) -> Result<Vec<(i64, Listed)>, Errno> {
    let Worker { files, listings, .. } = worker;
    let mut cursor = cursor;
    if cursor == 0 || listings.from(node, cursor).is_none() {
        let from = listing::place(cursor);
        let mut listed = files.list(who, node)?;
        // Another computer says what is in it: what is no name goes.
        listed.retain(|listed| is_name(&listed.name));
        cursor = listings.keep(node, listed, from);
    }
    let names = listings.from(node, cursor).unwrap_or_default().iter().take(LISTED_AT_ONCE);
    Ok(names.enumerate().map(|(i, listed)| (cursor + i as i64 + 1, listed.clone())).collect())
}

fn who(request: &Request<'_>) -> Who {
    Who { uid: request.uid(), gid: request.gid() }
}

fn entry(reply: ReplyEntry) -> impl FnOnce(Result<(FileAttr, Duration, ()), Errno>) {
    move |done| match done {
        Ok((attributes, keeps, ())) => reply.entry(&keeps, &attributes, 0),
        Err(err) => reply.error(err),
    }
}

fn empty(reply: ReplyEmpty) -> impl FnOnce(Result<(), Errno>) {
    move |done| match done {
        Ok(()) => reply.ok(),
        Err(err) => reply.error(err),
    }
}

fn data(reply: ReplyData) -> impl FnOnce(Result<Vec<u8>, Errno>) {
    move |done| match done {
        Ok(data) => reply.data(&data),
        Err(err) => reply.error(err),
    }
}

/// Answers with the attributes of the kernel's node `number`.
fn attributes(reply: ReplyAttr, number: u64) -> impl FnOnce(Result<(FileAttr, Duration), Errno>) {
    move |done| match done {
        Ok((attributes, keeps)) => reply.attr(&keeps, &FileAttr { ino: number, ..attributes }),
        Err(err) => reply.error(err),
    }
}

impl Filesystem for Server {
    fn init(&mut self, _: &Request<'_>, config: &mut KernelConfig) -> Result<(), Errno> {
        // The kernel's own most stays if that is less.
        let _ = config.set_max_write(WRITE_MAX);
        Ok(())
    }

    fn lookup(&mut self, req: &Request<'_>, parent: u64, name: &OsStr, reply: ReplyEntry) {
        if let Ok(To::Folder(folder)) = self.to(parent) {
            let found = self.find_above(folder, name).map(|found| (found, FOLDERS_KEEP, ()));
            return entry(reply)(found);
        }
        let (who, name) = (who(req), name.to_owned());
        let work = move |worker: &mut Worker, node| {
            worker.files.look_up(who, node, &name).map(|found| (found, ()))
        };
        self.finds(parent, libc::ENOENT, work, entry(reply));
    }

    fn forget(&mut self, _: &Request<'_>, ino: u64, count: u64) {
        let (place, count) = {
            let mut inner = self.tree.lock();
            inner.asked = Instant::now();
            let Some((ino, count)) = inner.let_go.add(ino, count) else { return };
            let node = if inner.alone.is_some() {
                inner.node(ino)
            } else {
                inner.nodes.forget(ino, count)
            };
            let place = match node {
                // The root of a place in a tree was found by the tree.
                Some(Node::In(id, node)) if node != ROOT => {
                    inner.place(id).map(|place| (place, node))
                }
                _ => None,
            };
            (place, count)
        };
        if let Some((place, node)) = place {
            place.always(move |worker| worker.files.forget(node, count));
        }
    }

    fn getattr(&mut self, req: &Request<'_>, ino: u64, handle: Option<u64>, reply: ReplyAttr) {
        match self.to(ino) {
            Ok(To::Folder(_)) => return reply.attr(&FOLDERS_KEEP, &self.above(ino)),
            Ok(To::Place(..)) if self.is_place_root(ino) => {
                return reply.attr(&FOLDERS_KEEP, &self.place_root(ino));
            }
            _ => {}
        }
        let who = who(req);
        let work = move |worker: &mut Worker, node| {
            let found = match handle {
                Some(handle) => worker.files.look_through(who, node, handle),
                None => worker.files.attributes(who, node),
            };
            Ok((found?, worker.files.keeps()))
        };
        self.at(ino, libc::ENOENT, work, attributes(reply, ino));
    }

    fn setattr(
        &mut self,
        req: &Request<'_>,
        ino: u64,
        mode: Option<u32>,
        uid: Option<u32>,
        gid: Option<u32>,
        size: Option<u64>,
        atime: Option<TimeOrNow>,
        mtime: Option<TimeOrNow>,
        _ctime: Option<SystemTime>,
        fh: Option<u64>,
        _crtime: Option<SystemTime>,
        _chgtime: Option<SystemTime>,
        _bkuptime: Option<SystemTime>,
        _flags: Option<u32>,
        reply: ReplyAttr,
    ) {
        if self.is_place_root(ino) {
            return reply.error(libc::EPERM);
        }
        let who = who(req);
        let mode = mode.map(|mode| mode & 0o7777);
        let changes =
            Changes { mode, uid, gid, size, accessed: atime, modified: mtime, handle: fh };
        let work = move |worker: &mut Worker, node| {
            let now = if changes.is_empty() {
                worker.files.attributes(who, node)?
            } else {
                worker.ahead.changed(node);
                worker.files.set(who, node, &changes)?
            };
            Ok((now, worker.files.keeps()))
        };
        self.at(ino, libc::EPERM, work, attributes(reply, ino));
    }

    fn readlink(&mut self, req: &Request<'_>, ino: u64, reply: ReplyData) {
        let who = who(req);
        let work = move |worker: &mut Worker, node| worker.files.read_link(who, node);
        self.at(ino, libc::EINVAL, work, data(reply));
    }

    fn mknod(
        &mut self,
        req: &Request<'_>,
        parent: u64,
        name: &OsStr,
        mode: u32,
        umask: u32,
        _rdev: u32,
        reply: ReplyEntry,
    ) {
        let (who, name) = (who(req), name.to_owned());
        let bits = mode & !umask & 0o7777;
        let work = move |worker: &mut Worker, node| {
            let files = &mut worker.files;
            let made = match mode & libc::S_IFMT {
                libc::S_IFIFO => files.make(who, node, &name, Made::Fifo, bits)?,
                libc::S_IFSOCK => files.make(who, node, &name, Made::Socket, bits)?,
                libc::S_IFREG => {
                    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL;
                    let (made, handle) = files.create(who, node, &name, bits, flags)?;
                    files.close(handle)?;
                    made
                }
                _ => return Err(libc::EPERM),
            };
            Ok((made, ()))
        };
        self.finds(parent, libc::EACCES, work, entry(reply));
    }

    fn mkdir(
        &mut self,
        req: &Request<'_>,
        parent: u64,
        name: &OsStr,
        mode: u32,
        umask: u32,
        reply: ReplyEntry,
    ) {
        let (who, name) = (who(req), name.to_owned());
        let bits = mode & !umask & 0o7777;
        let work = move |worker: &mut Worker, node| {
            worker.files.make(who, node, &name, Made::Folder, bits).map(|made| (made, ()))
        };
        self.finds(parent, libc::EACCES, work, entry(reply));
    }

    fn unlink(&mut self, req: &Request<'_>, parent: u64, name: &OsStr, reply: ReplyEmpty) {
        let (who, name) = (who(req), name.to_owned());
        let work = move |worker: &mut Worker, node| worker.files.remove(who, node, &name, false);
        self.at(parent, libc::EACCES, work, empty(reply));
    }

    fn rmdir(&mut self, req: &Request<'_>, parent: u64, name: &OsStr, reply: ReplyEmpty) {
        let (who, name) = (who(req), name.to_owned());
        let work = move |worker: &mut Worker, node| worker.files.remove(who, node, &name, true);
        self.at(parent, libc::EACCES, work, empty(reply));
    }

    fn symlink(
        &mut self,
        req: &Request<'_>,
        parent: u64,
        name: &OsStr,
        target: &Path,
        reply: ReplyEntry,
    ) {
        let (who, name, target) = (who(req), name.to_owned(), target.as_os_str().to_owned());
        let work = move |worker: &mut Worker, node| {
            let made = worker.files.make(who, node, &name, Made::Link(&target), 0o777)?;
            Ok((made, ()))
        };
        self.finds(parent, libc::EACCES, work, entry(reply));
    }

    fn rename(
        &mut self,
        req: &Request<'_>,
        parent: u64,
        name: &OsStr,
        newparent: u64,
        newname: &OsStr,
        flags: u32,
        reply: ReplyEmpty,
    ) {
        let replace = match flags {
            0 => true,
            NOREPLACE => false,
            // What Linux has besides, no server of files does.
            _ => return reply.error(libc::EINVAL),
        };
        let to = match self.beside(parent, newparent) {
            Ok(to) => to,
            Err(err) => return reply.error(err),
        };
        let (who, name, newname) = (who(req), name.to_owned(), newname.to_owned());
        let work = move |worker: &mut Worker, from| {
            worker.files.rename(who, (from, &name), (to, &newname), replace)
        };
        self.at(parent, libc::EACCES, work, empty(reply));
    }

    fn link(
        &mut self,
        req: &Request<'_>,
        ino: u64,
        newparent: u64,
        newname: &OsStr,
        reply: ReplyEntry,
    ) {
        let node = match self.beside(newparent, ino) {
            Ok(node) => node,
            Err(err) => return reply.error(err),
        };
        let (who, name) = (who(req), newname.to_owned());
        let work = move |worker: &mut Worker, folder| {
            worker.files.link(who, node, folder, &name).map(|made| (made, ()))
        };
        self.finds(newparent, libc::EACCES, work, entry(reply));
    }

    fn open(&mut self, req: &Request<'_>, ino: u64, flags: i32, reply: ReplyOpen) {
        let who = who(req);
        let work = move |worker: &mut Worker, node| {
            if flags & libc::O_TRUNC != 0 {
                worker.ahead.changed(node);
            }
            worker.files.open(who, node, flags)
        };
        self.at(ino, libc::EISDIR, work, |done| match done {
            Ok(handle) => reply.opened(handle, 0),
            Err(err) => reply.error(err),
        });
    }

    fn create(
        &mut self,
        req: &Request<'_>,
        parent: u64,
        name: &OsStr,
        mode: u32,
        umask: u32,
        flags: i32,
        reply: ReplyCreate,
    ) {
        let (who, name) = (who(req), name.to_owned());
        let bits = mode & !umask & 0o7777;
        let work = move |worker: &mut Worker, node| {
            let (made, handle) = worker.files.create(who, node, &name, bits, flags)?;
            // One that was there may be cut off.
            worker.ahead.changed(made.ino);
            Ok((made, handle))
        };
        self.finds(parent, libc::EACCES, work, |done| match done {
            Ok((attributes, keeps, handle)) => reply.created(&keeps, &attributes, 0, handle, 0),
            Err(err) => reply.error(err),
        });
    }

    fn read(
        &mut self,
        _: &Request<'_>,
        ino: u64,
        fh: u64,
        offset: i64,
        size: u32,
        _flags: i32,
        _lock_owner: Option<u64>,
        reply: ReplyData,
    ) {
        let Ok(offset) = u64::try_from(offset) else { return reply.error(libc::EINVAL) };
        let work = move |worker: &mut Worker, node| worker.read(node, fh, offset, size);
        self.at(ino, libc::EISDIR, work, data(reply));
    }

    fn write(
        &mut self,
        _: &Request<'_>,
        ino: u64,
        fh: u64,
        offset: i64,
        data: &[u8],
        _write_flags: u32,
        _flags: i32,
        _lock_owner: Option<u64>,
        reply: ReplyWrite,
    ) {
        let Ok(offset) = u64::try_from(offset) else { return reply.error(libc::EINVAL) };
        let data = data.to_vec();
        let work = move |worker: &mut Worker, node| {
            worker.ahead.changed(node);
            worker.files.write(fh, offset, &data)
        };
        self.at(ino, libc::EISDIR, work, |done| match done {
            Ok(written) => reply.written(written),
            Err(err) => reply.error(err),
        });
    }

    fn flush(&mut self, _: &Request<'_>, _: u64, _: u64, _: u64, reply: ReplyEmpty) {
        // What was written has been given on already.
        reply.ok();
    }

    fn fsync(&mut self, _: &Request<'_>, ino: u64, fh: u64, _data: bool, reply: ReplyEmpty) {
        self.at(ino, libc::EISDIR, move |worker, _| worker.files.sync(fh), empty(reply));
    }

    fn release(
        &mut self,
        _: &Request<'_>,
        ino: u64,
        fh: u64,
        _flags: i32,
        _lock_owner: Option<u64>,
        _flush: bool,
        reply: ReplyEmpty,
    ) {
        // The kernel waits for no answer to it.
        reply.ok();
        if let Ok(To::Place(place, ..)) = self.to(ino) {
            let report = self.tree.report;
            place.always(move |worker| {
                worker.ahead.closed(fh);
                if let Err(error) = worker.files.close(fh) {
                    let error = io::Error::from_raw_os_error(error);
                    report(&format!("the end of a file may not have been written: {error}"));
                }
            });
        }
    }

    fn opendir(&mut self, _: &Request<'_>, _ino: u64, _flags: i32, reply: ReplyOpen) {
        // Read on in by the cursor of a listing.
        reply.opened(0, 0);
    }

    fn readdir(
        &mut self,
        req: &Request<'_>,
        ino: u64,
        _fh: u64,
        offset: i64,
        mut reply: ReplyDirectory,
    ) {
        match self.to(ino) {
            Ok(To::Folder(folder)) => {
                let inner = self.tree.lock();
                let Some(names) = inner.children(folder) else { return reply.error(libc::ENOENT) };
                let from = usize::try_from(offset).unwrap_or(0);
                for (i, name) in names.enumerate().skip(from) {
                    if reply.add(NOT_NUMBERED, i as i64 + 1, FileType::Directory, name) {
                        break;
                    }
                }
                drop(inner);
                reply.ok();
            }
            Ok(To::Place(..)) => {
                let who = who(req);
                let work = move |worker: &mut Worker, node| read_on(worker, who, node, offset);
                self.at(ino, libc::ENOTDIR, work, move |done| match done {
                    Ok(names) => {
                        for (cursor, listed) in names {
                            if reply.add(NOT_NUMBERED, cursor, listed.kind, listed.name) {
                                break;
                            }
                        }
                        reply.ok();
                    }
                    Err(err) => reply.error(err),
                });
            }
            Err(err) => reply.error(err),
        }
    }

    fn releasedir(&mut self, _: &Request<'_>, _: u64, _: u64, _: i32, reply: ReplyEmpty) {
        reply.ok();
    }

    fn statfs(&mut self, req: &Request<'_>, ino: u64, reply: ReplyStatfs) {
        let who = who(req);
        let work = move |worker: &mut Worker, node| worker.files.space(who, node);
        self.at(ino, libc::EOPNOTSUPP, work, |done| match done {
            Ok(space) => reply.statfs(
                space.blocks,
                space.free,
                space.available,
                space.files,
                space.files_free,
                space.block,
                space.name_max,
                space.block,
            ),
            Err(err) => reply.error(err),
        });
    }
}

impl Server {
    /// The place's number of node `other`, if it is in the same place as
    /// `number`.
    fn beside(&self, number: u64, other: u64) -> Result<u64, Errno> {
        match (self.to(number)?, self.to(other)?) {
            (To::Place(_, one, _), To::Place(_, two, node)) if one == two => Ok(node),
            (To::Place(..), To::Place(..)) => Err(libc::EXDEV),
            _ => Err(libc::EACCES),
        }
    }
}
