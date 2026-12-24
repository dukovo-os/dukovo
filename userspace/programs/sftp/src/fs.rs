// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder of an SFTP server as folder-server's files.
//!
//! The server knows files by path alone, so folder-server's `Paths` numbers
//! them, and `Kept` answers the looks that follow a listing.
//!
//! Owners and modes: SFTP gives the numbers of accounts on the server,
//! which say nothing here, so every file is shown as the person's who has
//! the folder open, with the server's mode. A file that belongs to another
//! account than the one signed in there may still be theirs to write,
//! through a group or for all. Such a file is shown with the owner's bits
//! being the bits of all three, so that the kernel here does not refuse
//! what the server would allow. The server decides in the end.
//!
//! Nothing is logged. An `EIO` is mostly the server's `FAILURE`, whose
//! reason is in the server's own log, and `ENOTCONN` says that the
//! connection is over.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use folder_server::{
    Changes, Errno, FileAttr, FileType, Files, Kept, Listed, Made, Paths, ROOT, Space, TimeOrNow,
    Who,
};

use crate::Client;
use crate::wire::{Attrs, Name, open};

/// The most names of a folder, and the most bytes of them: a server that
/// sends more is not listed to its end.
const LISTED_MAX: usize = 1 << 20;
const LISTED_BYTES_MAX: usize = 64 << 20;

/// The longest name the kernel takes, FUSE's `FUSE_NAME_MAX`.
const NAME_MAX: usize = 1024;

/// An open file.
struct Open {
    node: u64,
    /// The server's name for it.
    handle: Vec<u8>,
}

/// A folder of an SFTP server.
pub struct SftpFs<S> {
    client: Client<S>,
    /// The folder's path on the server, absolute.
    top: PathBuf,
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

/// The `OPEN` flags for open(2)'s `flags`, without what makes a file.
fn open_flags(flags: i32) -> u32 {
    let access = match flags & libc::O_ACCMODE {
        libc::O_WRONLY => open::WRITE,
        libc::O_RDWR => open::READ | open::WRITE,
        _ => open::READ,
    };
    // The server alone knows where the end is when another writes too.
    if flags & libc::O_APPEND != 0 { access | open::APPEND } else { access }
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

/// Whether a name the server sent can be a file's.
fn is_name(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..")
        && name.len() <= NAME_MAX
        && !name.iter().any(|byte| matches!(byte, b'/' | 0))
}

impl<S: Read + Write> SftpFs<S> {
    /// The folder `top` of `client`'s server, a path there that is relative
    /// to the home folder of the account signed in. Its files are shown as
    /// `shown`'s, and what a listing said of them is kept for `keeps`, which
    /// is also how long the kernel may keep it.
    ///
    /// # Errors
    ///
    /// `ENOENT`, `EACCES` or `ENOTDIR` when `top` is no folder that can be
    /// opened, and what the connection fails with.
    pub fn new(
        mut client: Client<S>,
        top: PathBuf,
        shown: Who,
        keeps: Duration,
    ) -> Result<SftpFs<S>, Errno> {
        let asked = top.into_os_string().into_vec();
        let top = client.realpath(if asked.is_empty() { b"." } else { &asked })?;
        if kind(&client.stat(&top)?) != FileType::Directory {
            return Err(libc::ENOTDIR);
        }
        // The protocol does not say who signed in. Their home folder, where
        // relative paths begin, is most likely theirs.
        let signed_in = client.stat(b".").ok().and_then(|home| home.owner).map(|(uid, _)| uid);
        Ok(SftpFs {
            client,
            top: PathBuf::from(OsString::from_vec(top)),
            shown,
            signed_in,
            keeps,
            paths: Paths::new(),
            kept: Kept::new(keeps),
            open: HashMap::new(),
            last_handle: 0,
        })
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
    fn ask(&mut self, node: u64, handle: Option<&[u8]>) -> Result<Attrs, Errno> {
        if let Some(handle) = handle {
            return self.client.fstat(handle);
        }
        let path = self.path(node)?;
        // The folder itself may be reached through a link.
        if node == ROOT { self.client.stat(&path) } else { self.client.lstat(&path) }
    }

    /// Lets go of what a listing said of node `node`.
    fn changed(&mut self, node: u64) {
        if let Some((folder, _)) = self.paths.place(node) {
            self.kept.changed(&folder);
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
        let attrs = self.client.lstat(path)?;
        Ok(self.given(folder, name, &attrs))
    }

    /// `EEXIST` if making `path` failed because something is there: OpenSSH
    /// says no more than `FAILURE` of that.
    fn taken(&mut self, error: Errno, path: &[u8]) -> Errno {
        if error == libc::EIO && self.client.lstat(path).is_ok() { libc::EEXIST } else { error }
    }

    /// The names in the folder at `path` that can be files'.
    fn names(&mut self, path: &[u8]) -> Result<Vec<Name>, Errno> {
        let handle = self.client.opendir(path)?;
        let names = self.read_names(&handle);
        // All that was wanted of it is read, or its error is at hand.
        let _ = self.client.close(&handle);
        names
    }

    fn read_names(&mut self, handle: &[u8]) -> Result<Vec<Name>, Errno> {
        let mut names = Vec::new();
        let (mut count, mut bytes) = (0, 0);
        while let Some(more) = self.client.readdir(handle)? {
            count += more.len();
            bytes += more.iter().map(|name| name.name.len()).sum::<usize>();
            if count > LISTED_MAX || bytes > LISTED_BYTES_MAX {
                return Err(libc::EOVERFLOW);
            }
            names.extend(more.into_iter().filter(|name| is_name(&name.name)));
        }
        Ok(names)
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
        let Ok(there) = self.client.lstat(to) else { return error };
        if !may_replace {
            return libc::EEXIST;
        }
        if kind(&there) != FileType::Directory {
            return error;
        }
        match self.client.lstat(from) {
            Ok(moved) if kind(&moved) != FileType::Directory => libc::EISDIR,
            _ if self.names(to).is_ok_and(|names| !names.is_empty()) => libc::ENOTEMPTY,
            _ => error,
        }
    }

    fn keep_open(&mut self, node: u64, handle: Vec<u8>) -> u64 {
        self.last_handle += 1;
        self.open.insert(self.last_handle, Open { node, handle });
        self.last_handle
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

impl<S: Read + Write + Send> Files for SftpFs<S> {
    fn keeps(&self) -> Duration {
        self.keeps
    }

    fn look_up(&mut self, _: Who, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        let attrs = match self.kept.find(&folder, name) {
            Some(&attrs) => attrs,
            None => {
                let path = self.path_in(folder, name)?;
                self.client.lstat(&path)?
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

    fn set(&mut self, _: Who, node: u64, changes: &Changes) -> Result<FileAttr, Errno> {
        let is_other = |new: Option<u32>, shown| new.is_some_and(|new| new != shown);
        if is_other(changes.uid, self.shown.uid) || is_other(changes.gid, self.shown.gid) {
            return Err(libc::EPERM);
        }
        let handle = changes.handle.and_then(|handle| self.open.get(&handle));
        let handle = handle.map(|open| open.handle.clone());
        let before = self.ask(node, handle.as_deref())?;
        let attrs = Self::new_attrs(changes, &before);
        if attrs != Attrs::default() {
            self.changed(node);
            if let Some(handle) = &handle {
                self.client.fsetstat(handle, attrs)?;
            } else {
                // SETSTAT follows a link, to a file that was not meant.
                if node != ROOT && kind(&before) == FileType::Symlink {
                    return Err(libc::EOPNOTSUPP);
                }
                let path = self.path(node)?;
                self.client.setstat(&path, attrs)?;
            }
        }
        let after = self.ask(node, handle.as_deref())?;
        Ok(self.attr(node, &after))
    }

    fn read_link(&mut self, _: Who, node: u64) -> Result<Vec<u8>, Errno> {
        let path = self.path(node)?;
        let target = self.client.readlink(&path)?;
        if target.contains(&0) {
            return Err(libc::EIO);
        }
        Ok(target)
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
                self.client.mkdir(&path, Attrs { mode: Some(mode), ..Attrs::default() })
            }
            Made::Link(target) => self.client.symlink(target.as_bytes(), &path),
            Made::Fifo | Made::Socket => return Err(libc::EPERM),
        };
        self.kept.changed(&folder);
        done.map_err(|error| self.taken(error, &path))?;
        self.made(folder, name, &path)
    }

    fn remove(&mut self, _: Who, folder: u64, name: &OsStr, is_folder: bool) -> Result<(), Errno> {
        let path = self.path_in(folder, name)?;
        let done = if is_folder { self.client.rmdir(&path) } else { self.client.remove(&path) };
        self.kept.changed(&folder);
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
    /// another makes there in between is replaced.
    fn rename(
        &mut self,
        _: Who,
        from: (u64, &OsStr),
        to: (u64, &OsStr),
        replace: bool,
    ) -> Result<(), Errno> {
        let (source, target) = (self.path_in(from.0, from.1)?, self.path_in(to.0, to.1)?);
        let may_replace = replace && self.client.extensions().posix_rename;
        let done = if may_replace {
            self.client.posix_rename(&source, &target)
        } else {
            self.client.rename(&source, &target)
        };
        self.kept.changed(&from.0);
        self.kept.changed(&to.0);
        done.map_err(|error| self.why_not_renamed(error, &source, &target, may_replace))?;
        self.paths.moved(from, to);
        Ok(())
    }

    fn link(&mut self, _: Who, node: u64, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        if !self.client.extensions().hardlink {
            return Err(libc::EPERM);
        }
        let (source, path) = (self.path(node)?, self.path_in(folder, name)?);
        let done = self.client.hardlink(&source, &path);
        self.kept.changed(&folder);
        done.map_err(|error| self.taken(error, &path))?;
        self.made(folder, name, &path)
    }

    fn open(&mut self, _: Who, node: u64, flags: i32) -> Result<u64, Errno> {
        let path = self.path(node)?;
        let handle = self.client.open(&path, open_flags(flags), Attrs::default())?;
        // `TRUNC` goes only with `CREAT`, which would make a file that
        // another has just removed.
        if flags & libc::O_TRUNC != 0 {
            self.changed(node);
            let empty = Attrs { size: Some(0), ..Attrs::default() };
            if let Err(error) = self.client.fsetstat(&handle, empty) {
                // The error of the change is the one to tell.
                let _ = self.client.close(&handle);
                return Err(error);
            }
        }
        Ok(self.keep_open(node, handle))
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
        let attrs = Attrs { mode: Some(mode), ..Attrs::default() };
        let done = self.client.open(&path, asked, attrs);
        self.kept.changed(&folder);
        let handle =
            done.map_err(|error| if is_exclusive { self.taken(error, &path) } else { error })?;
        let attrs = match self.client.fstat(&handle) {
            Ok(attrs) => attrs,
            Err(error) => {
                // The error of the look is the one to tell.
                let _ = self.client.close(&handle);
                return Err(error);
            }
        };
        let file = self.given(folder, name, &attrs);
        Ok((file, self.keep_open(file.ino, handle)))
    }

    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
        let open = self.open.get(&handle).ok_or(libc::EBADF)?;
        self.client.read(&open.handle, offset, size)
    }

    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, Errno> {
        let length = u32::try_from(data.len()).map_err(|_| libc::EINVAL)?;
        let node = self.open.get(&handle).ok_or(libc::EBADF)?.node;
        self.changed(node);
        let open = self.open.get(&handle).ok_or(libc::EBADF)?;
        self.client.write(&open.handle, offset, data)?;
        Ok(length)
    }

    fn sync(&mut self, handle: u64) -> Result<(), Errno> {
        let open = self.open.get(&handle).ok_or(libc::EBADF)?;
        if !self.client.extensions().fsync {
            return Ok(());
        }
        self.client.fsync(&open.handle)
    }

    fn close(&mut self, handle: u64) -> Result<(), Errno> {
        let open = self.open.remove(&handle).ok_or(libc::EBADF)?;
        self.client.close(&open.handle)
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

    fn space(&mut self, _: Who) -> Result<Space, Errno> {
        if !self.client.extensions().statvfs {
            return Ok(Space::default());
        }
        let path = self.path(ROOT)?;
        let room = self.client.statvfs(&path)?;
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
        for (_, open) in self.open.drain() {
            // Nobody hears of an error. A connection that is over, or ends
            // with this, is asked nothing more.
            let _ = self.client.close(&open.handle);
        }
    }
}
