// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A phone as a place of `/phones`: its storages are the folders at its
//! top, and its files and folders are in them.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use folder_server::{
    Changes, Errno, FileAttr, FileType, Files, Listed, Made, ROOT, Space, Who, dated, folder,
};

use crate::phone::{Access, Folder, Object, Phone};
use crate::pipe::Pipe;
use crate::ptp::response;
use crate::session::Error;
use crate::turns::{Turn, Turns};

/// How long after the last read or write work on the files is taken to go
/// on: a copy goes from one to the next in far less.
const AT_WORK: Duration = Duration::from_secs(10);

/// The bytes a program had best read and write at once.
const BLOCK: u32 = 1 << 20;

/// A phone, for the threads that use it.
pub type Shared<P> = Arc<Turns<Used<P>>>;

/// A phone, and how it is used.
#[derive(Debug)]
pub struct Used<P> {
    /// The phone.
    pub phone: Phone<P>,
    /// How many of its files are open.
    open: usize,
    /// When something was last done with one.
    last: Option<Instant>,
}

impl<P: Pipe> Used<P> {
    /// `phone`, not used yet.
    pub fn new(phone: Phone<P>) -> Used<P> {
        Used { phone, open: 0, last: None }
    }

    /// Whether somebody works on its files.
    #[must_use]
    pub fn is_at_work(&self) -> bool {
        self.open > 0 || self.last.is_some_and(|last| last.elapsed() < AT_WORK)
    }
}

/// What a number of the kernel's stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    /// The phone.
    Top,
    /// The top of a storage.
    Storage(u32),
    /// A file or folder.
    Object(u32),
}

/// A file that a program has open.
#[derive(Clone, Copy, Debug)]
struct Opened {
    node: u64,
    /// Whether it may write.
    writes: bool,
}

/// The files of a phone, for whom they are served.
pub struct Served<P> {
    shared: Shared<P>,
    owner: Who,
    since: SystemTime,
    opened: HashMap<u64, Opened>,
    last_handle: u64,
}

impl<P: Pipe> Served<P> {
    /// The files of `shared`, as `owner`'s.
    pub fn new(shared: Shared<P>, owner: Who) -> Served<P> {
        let since = SystemTime::now();
        Served { shared, owner, since, opened: HashMap::new(), last_handle: 0 }
    }

    fn handle(&mut self, node: u64, writes: bool) -> u64 {
        self.last_handle += 1;
        self.opened.insert(self.last_handle, Opened { node, writes });
        self.last_handle
    }

    fn opened(&self, handle: u64) -> Result<Opened, Errno> {
        self.opened.get(&handle).copied().ok_or(libc::EBADF)
    }

    /// The phone, with what it told of heard.
    fn phone(&self) -> Result<Turn<'_, Used<P>>, Errno> {
        let mut used = self.shared.take();
        used.phone.follow().map_err(errno)?;
        Ok(used)
    }

    /// The object of `handle`, on the phone that has it.
    fn object(&self, handle: u64) -> Result<(Turn<'_, Used<P>>, u32), Errno> {
        let node = self.opened(handle)?.node;
        let mut used = self.shared.take();
        used.last = Some(Instant::now());
        match place(&mut used.phone, node)? {
            Node::Object(object) => Ok((used, object)),
            _ => Err(libc::EISDIR),
        }
    }

    /// What the kernel is told of `node`.
    fn told(&self, phone: &Phone<P>, node: Node) -> Result<FileAttr, Errno> {
        let ino = number(phone, node);
        let write = |storage: u32| phone.access(storage) > Access::Read;
        let (storage, object) = match node {
            Node::Top => {
                return Ok(FileAttr { ino, ..dated(folder(self.owner, 0o500), self.since) });
            }
            Node::Storage(storage) => (storage, None),
            Node::Object(handle) => {
                let object = phone.object(handle).ok_or(libc::ENOENT)?;
                (object.folder.storage, Some(object))
            }
        };
        let of = folder(self.owner, if write(storage) { 0o700 } else { 0o500 });
        let time = |seconds: Option<i64>| {
            let seconds = seconds.and_then(|seconds| u64::try_from(seconds).ok())?;
            UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
        };
        let changed = object.and_then(|object| time(object.changed.or(object.taken)));
        let made = object.and_then(|object| time(object.taken));
        let changed = changed.unwrap_or(self.since);
        let of = FileAttr { ino, crtime: made.unwrap_or(changed), ..dated(of, changed) };
        Ok(match object {
            Some(object) if !object.is_folder => FileAttr {
                size: object.size,
                blocks: object.size.div_ceil(512),
                kind: FileType::RegularFile,
                perm: if phone.access(storage) == Access::Write { 0o600 } else { 0o400 },
                nlink: 1,
                blksize: BLOCK,
                ..of
            },
            _ => of,
        })
    }
}

/// The number of `node` for the kernel. After a session was opened anew the
/// phone may give its numbers to other files, so each session has its own.
fn number<P: Pipe>(phone: &Phone<P>, node: Node) -> u64 {
    let session = u64::from(phone.era()) << 34;
    match node {
        Node::Top => ROOT,
        Node::Storage(storage) => session | 1 << 33 | u64::from(storage),
        Node::Object(handle) => session | 1 << 32 | u64::from(handle),
    }
}

/// What the kernel's `number` stands for, in the session that is open: one
/// of an earlier session is nothing, as it may be another file by now.
fn place<P: Pipe>(phone: &mut Phone<P>, number: u64) -> Result<Node, Errno> {
    if number == ROOT {
        return Ok(Node::Top);
    }
    phone.ready().map_err(errno)?;
    if number >> 34 != u64::from(phone.era()) {
        return Err(libc::ESTALE);
    }
    let of = (number & u64::from(u32::MAX)) as u32;
    Ok(if number & 1 << 33 != 0 { Node::Storage(of) } else { Node::Object(of) })
}

/// The folder that `node` is.
fn within<P: Pipe>(phone: &Phone<P>, node: Node) -> Result<Folder, Errno> {
    match node {
        // What is there is the phone's to say.
        Node::Top => Err(libc::EPERM),
        Node::Storage(storage) => Ok(Folder { storage, handle: 0 }),
        Node::Object(handle) => {
            let object = phone.object(handle).ok_or(libc::ENOENT)?;
            let storage = object.folder.storage;
            if object.is_folder { Ok(Folder { storage, handle }) } else { Err(libc::ENOTDIR) }
        }
    }
}

/// The folder that the kernel's `number` stands for.
fn folder_at<P: Pipe>(phone: &mut Phone<P>, number: u64) -> Result<Folder, Errno> {
    let node = place(phone, number)?;
    within(phone, node)
}

/// The object `name` in `folder`, if there is one.
fn find<P: Pipe>(phone: &mut Phone<P>, folder: Folder, name: &OsStr) -> Result<Option<u32>, Errno> {
    // The names of a phone are all text.
    let Some(name) = name.to_str() else { return Ok(None) };
    if let Some(&found) = phone.names(folder).map_err(errno)?.get(name) {
        return Ok(Some(found));
    }
    // It may be one that the phone did not describe before.
    phone.look_at(folder).map_err(errno)?;
    Ok(phone.names(folder).map_err(errno)?.get(name).copied())
}

/// `name`, if the phone may have something of that name made in `folder`.
fn new_name<'a, P: Pipe>(
    phone: &Phone<P>,
    folder: Folder,
    name: &'a OsStr,
) -> Result<&'a str, Errno> {
    if phone.access(folder.storage) != Access::Write {
        return Err(libc::EROFS);
    }
    let name = name.to_str().ok_or(libc::EINVAL)?;
    if Phone::<P>::takes_name(name) { Ok(name) } else { Err(libc::ENAMETOOLONG) }
}

/// What the kernel is told of `error`.
fn errno(error: Error) -> Errno {
    match error {
        Error::Said(code) => match code {
            response::INVALID_OBJECT_HANDLE | response::INVALID_STORAGE_ID => libc::ENOENT,
            response::STORE_FULL => libc::ENOSPC,
            response::OBJECT_TOO_LARGE => libc::EFBIG,
            response::OBJECT_WRITE_PROTECTED | response::STORE_READ_ONLY => libc::EROFS,
            response::ACCESS_DENIED | response::STORE_NOT_AVAILABLE => libc::EACCES,
            response::DEVICE_BUSY => libc::EBUSY,
            response::OPERATION_NOT_SUPPORTED | response::PARAMETER_NOT_SUPPORTED => {
                libc::EOPNOTSUPP
            }
            _ => libc::EIO,
        },
        Error::TimedOut => libc::ETIMEDOUT,
        Error::Broken => libc::EIO,
        Error::Unplugged => libc::ENODEV,
        Error::NotEmpty => libc::ENOTEMPTY,
    }
}

impl<P: Pipe + Send + 'static> Files for Served<P> {
    fn look_up(&mut self, _: Who, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        let mut used = self.phone()?;
        let phone = &mut used.phone;
        let found = match place(phone, folder)? {
            Node::Top => {
                let storage = phone.storages().iter().find(|storage| name == &*storage.name);
                storage.map(|storage| Node::Storage(storage.id))
            }
            node => {
                let folder = within(phone, node)?;
                find(phone, folder, name)?.map(Node::Object)
            }
        };
        self.told(phone, found.ok_or(libc::ENOENT)?)
    }

    // What the phone has is known by its own numbers, whoever holds them.
    fn forget(&mut self, _: u64, _: u64) {}

    fn attributes(&mut self, _: Who, node: u64) -> Result<FileAttr, Errno> {
        let mut used = self.phone()?;
        let node = place(&mut used.phone, node)?;
        self.told(&used.phone, node)
    }

    fn set(&mut self, _: Who, node: u64, changes: &Changes) -> Result<FileAttr, Errno> {
        let mut used = self.phone()?;
        let phone = &mut used.phone;
        let place = place(phone, node)?;
        let is = self.told(phone, place)?;
        // A phone keeps no rights, and sets the times itself.
        let other = |new: Option<u32>, is: u32| new.is_some_and(|new| new != is);
        if other(changes.mode.map(|mode| mode & 0o7777), is.perm.into())
            || other(changes.uid, is.uid)
            || other(changes.gid, is.gid)
            || changes.accessed.is_some()
            || changes.modified.is_some()
        {
            return Err(libc::EPERM);
        }
        if let Some(size) = changes.size {
            let Node::Object(handle) = place else { return Err(libc::EISDIR) };
            if is.kind != FileType::RegularFile {
                return Err(libc::EISDIR);
            }
            if is.perm & 0o200 == 0 {
                return Err(libc::EROFS);
            }
            phone.set_size(handle, size).map_err(errno)?;
            // One that nobody has open is done with at once.
            if !self.opened.values().any(|opened| opened.node == node) {
                phone.finish(handle).map_err(errno)?;
            }
        }
        self.told(phone, place)
    }

    fn make(
        &mut self,
        _: Who,
        folder: u64,
        name: &OsStr,
        made: Made<'_>,
        _: u32,
    ) -> Result<FileAttr, Errno> {
        if made != Made::Folder {
            return Err(libc::EPERM);
        }
        let mut used = self.phone()?;
        let phone = &mut used.phone;
        let folder = folder_at(phone, folder)?;
        if find(phone, folder, name)?.is_some() {
            return Err(libc::EEXIST);
        }
        let name = new_name(phone, folder, name)?;
        let handle = phone.make(folder, name, true).map_err(errno)?;
        self.told(phone, Node::Object(handle))
    }

    fn remove(&mut self, _: Who, folder: u64, name: &OsStr, is_folder: bool) -> Result<(), Errno> {
        let mut used = self.phone()?;
        used.last = Some(Instant::now());
        let phone = &mut used.phone;
        let folder = folder_at(phone, folder)?;
        let handle = find(phone, folder, name)?.ok_or(libc::ENOENT)?;
        let found = phone.object(handle).ok_or(libc::ENOENT)?;
        match (found.is_folder, is_folder) {
            (true, false) => return Err(libc::EISDIR),
            (false, true) => return Err(libc::ENOTDIR),
            _ => {}
        }
        if phone.access(folder.storage) < Access::Delete {
            return Err(libc::EROFS);
        }
        phone.delete(handle).map_err(errno)
    }

    fn rename(
        &mut self,
        _: Who,
        (from, name): (u64, &OsStr),
        (to, new): (u64, &OsStr),
        replace: bool,
    ) -> Result<(), Errno> {
        let mut used = self.phone()?;
        used.last = Some(Instant::now());
        let phone = &mut used.phone;
        let from = folder_at(phone, from)?;
        let to = folder_at(phone, to)?;
        let handle = find(phone, from, name)?.ok_or(libc::ENOENT)?;
        if from.storage != to.storage {
            return Err(libc::EXDEV);
        }
        let taken = find(phone, to, new)?;
        if taken == Some(handle) {
            return Ok(());
        }
        let new = new_name(phone, to, new)?;
        let name = phone.object(handle).ok_or(libc::ENOENT)?.name.clone();
        let aside = match taken {
            None => None,
            Some(_) if !replace => return Err(libc::EEXIST),
            Some(taken) => Some(put_aside(phone, handle, (taken, to, new))?),
        };
        let done = move_and_rename(phone, handle, &name, from, to, new);
        match (aside, done) {
            (Some(aside), Ok(())) => phone.delete(aside).map_err(errno),
            // What was to be replaced is there again.
            (Some(aside), Err(error)) => {
                let _ = phone.rename(aside, new);
                Err(error)
            }
            (None, done) => done,
        }
    }

    fn open(&mut self, _: Who, node: u64, flags: i32) -> Result<u64, Errno> {
        let writes = flags & libc::O_ACCMODE != libc::O_RDONLY;
        let mut used = self.phone()?;
        let phone = &mut used.phone;
        let place = place(phone, node)?;
        let is = self.told(phone, place)?;
        let Node::Object(handle) = place else { return Err(libc::EISDIR) };
        if is.kind != FileType::RegularFile {
            return Err(libc::EISDIR);
        }
        if writes && is.perm & 0o200 == 0 {
            return Err(libc::EROFS);
        }
        if writes && flags & libc::O_TRUNC != 0 && is.size > 0 {
            phone.set_size(handle, 0).map_err(errno)?;
        }
        // Whoever read one whose end is not known would have a part of it
        // and take it for all.
        if phone.object(handle).is_none_or(|object| !object.has_size) {
            return Err(libc::EIO);
        }
        used.open += 1;
        drop(used);
        Ok(self.handle(node, writes))
    }

    fn create(
        &mut self,
        who: Who,
        folder: u64,
        name: &OsStr,
        _: u32,
        flags: i32,
    ) -> Result<(FileAttr, u64), Errno> {
        let mut used = self.phone()?;
        let phone = &mut used.phone;
        let folder = folder_at(phone, folder)?;
        if let Some(there) = find(phone, folder, name)? {
            if flags & libc::O_EXCL != 0 {
                return Err(libc::EEXIST);
            }
            let node = number(phone, Node::Object(there));
            drop(used);
            let handle = self.open(who, node, flags)?;
            return Ok((self.attributes(who, node)?, handle));
        }
        let name = new_name(phone, folder, name)?;
        let made = phone.make(folder, name, false).map_err(errno)?;
        let told = self.told(phone, Node::Object(made))?;
        used.open += 1;
        drop(used);
        Ok((told, self.handle(told.ino, true)))
    }

    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
        let (mut used, object) = self.object(handle)?;
        let left = used.phone.object(object).ok_or(libc::ENOENT)?.size.saturating_sub(offset);
        let size = usize::try_from(left.min(size.into())).map_err(|_| libc::EIO)?;
        let mut bytes = vec![0; size];
        let count = used.phone.read(object, offset, &mut bytes).map_err(errno)?;
        bytes.truncate(count);
        Ok(bytes)
    }

    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, Errno> {
        if !self.opened(handle)?.writes {
            return Err(libc::EBADF);
        }
        let (mut used, object) = self.object(handle)?;
        used.phone.write(object, offset, data).map_err(errno)?;
        u32::try_from(data.len()).map_err(|_| libc::EINVAL)
    }

    fn sync(&mut self, handle: u64) -> Result<(), Errno> {
        if !self.opened(handle)?.writes {
            return Ok(());
        }
        match self.object(handle) {
            Ok((mut used, object)) => used.phone.finish(object).map_err(errno),
            // It is gone, and what was written with it.
            Err(libc::ENOENT) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn close(&mut self, handle: u64) -> Result<(), Errno> {
        let done = self.sync(handle);
        if self.opened.remove(&handle).is_some() {
            let mut used = self.shared.take();
            used.open = used.open.saturating_sub(1);
        }
        done
    }

    fn list(&mut self, _: Who, node: u64) -> Result<Vec<Listed>, Errno> {
        let mut used = self.phone()?;
        let phone = &mut used.phone;
        let node = place(phone, node)?;
        if node == Node::Top {
            let listed = phone.storages().iter().map(|storage| Listed {
                name: storage.name.clone().into(),
                kind: FileType::Directory,
            });
            return Ok(listed.collect());
        }
        let folder = within(phone, node)?;
        phone.look_at(folder).map_err(errno)?;
        let names: Vec<(String, u32)> =
            phone.names(folder).map_err(errno)?.iter().map(|(n, &h)| (n.clone(), h)).collect();
        let is_folder = |handle: u32| phone.object(handle).is_some_and(|object| object.is_folder);
        let listed = names.into_iter().map(|(name, handle)| Listed {
            name: name.into(),
            kind: if is_folder(handle) { FileType::Directory } else { FileType::RegularFile },
        });
        Ok(listed.collect())
    }

    fn space(&mut self, _: Who, _: u64) -> Result<Space, Errno> {
        let mut used = self.phone()?;
        let phone = &mut used.phone;
        let mut space = Space { block: 4096, name_max: 254, ..Space::default() };
        for storage in phone.storages().to_vec() {
            // One that does not say is counted as full.
            let free = match phone.free(storage.id) {
                Err(Error::Said(_)) => 0,
                free => free.map_err(errno)?,
            } / u64::from(space.block);
            space.blocks += storage.info.capacity / u64::from(space.block);
            space.free += free;
            if phone.access(storage.id) == Access::Write {
                space.available += free;
            }
        }
        Ok(space)
    }

    fn end(&mut self) {
        self.shared.take().phone.close();
    }
}

/// Gives `taken`, which is to be replaced by `handle` as `name` in `folder`,
/// a name that nothing has, so that it is there until that is done.
fn put_aside<P: Pipe>(
    phone: &mut Phone<P>,
    handle: u32,
    (taken, folder, name): (u32, Folder, &str),
) -> Result<u32, Errno> {
    let is_folder = |object: Option<&Object>| object.is_some_and(|object| object.is_folder);
    match (is_folder(phone.object(handle)), is_folder(phone.object(taken))) {
        (true, false) => return Err(libc::ENOTDIR),
        (false, true) => return Err(libc::EISDIR),
        (true, true) => {
            let itself = Folder { handle: taken, ..folder };
            if !phone.is_empty(itself).map_err(errno)? {
                return Err(libc::ENOTEMPTY);
            }
        }
        (false, false) => {}
    }
    let names = phone.names(folder).map_err(errno)?;
    let aside = crate::names::free(format!(".{name}.old"), |name| names.contains_key(name));
    if !Phone::<P>::takes_name(&aside) {
        return Err(libc::ENAMETOOLONG);
    }
    phone.rename(taken, &aside).map_err(errno)?;
    Ok(taken)
}

/// Has `handle`, which is `name` in `from`, be `new` in `to`, where nothing
/// is. The phone does one after the other: whichever comes first must find
/// its name free.
fn move_and_rename<P: Pipe>(
    phone: &mut Phone<P>,
    handle: u32,
    name: &str,
    from: Folder,
    to: Folder,
    new: &str,
) -> Result<(), Errno> {
    let across = |error: Error| match errno(error) {
        // Whoever asked copies it instead.
        libc::EOPNOTSUPP => libc::EXDEV,
        error => error,
    };
    if from == to {
        return phone.rename(handle, new).map_err(errno);
    }
    if name == new {
        return phone.move_to(handle, to).map_err(across);
    }
    if !phone.names(to).map_err(errno)?.contains_key(name) {
        phone.move_to(handle, to).map_err(across)?;
        let renamed = phone.rename(handle, new).map_err(errno);
        if renamed.is_err() {
            let _ = phone.move_to(handle, from);
        }
        renamed
    } else if !phone.names(from).map_err(errno)?.contains_key(new) {
        phone.rename(handle, new).map_err(errno)?;
        let moved = phone.move_to(handle, to).map_err(across);
        if moved.is_err() {
            let _ = phone.rename(handle, name);
        }
        moved
    } else {
        Err(libc::EXDEV)
    }
}

#[cfg(test)]
mod tests;
