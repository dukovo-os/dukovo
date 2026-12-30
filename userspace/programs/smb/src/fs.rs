// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A share's files as a place of folder-server's ([`Files`]).
//!
//! SMB has no owners and modes as POSIX has: every file is the mounting
//! user's, or the `uid` and `gid` given, with `file_mode` or `dir_mode`,
//! less the write bits when the server marks it read-only, as Linux's cifs
//! shows a share without the POSIX extensions. A chmod that takes the
//! write bits away marks the file read-only, and one that gives them back
//! unmarks it; owners do not change. A link of the server's is a symbolic
//! link, which nothing here walks into, so that whoever removes a folder
//! removes the link and not what it leads to. Symbolic and hard links and
//! device nodes are not made (EPERM).
//!
//! What a listing said of files is kept for a moment (folder-server's
//! [`Kept`]), and what a look at a folder found, so that each file does not
//! ask for all the folders above it again. Files are opened on the server
//! when the kernel opens them, and their handles closed when it releases
//! them.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use folder_server::{
    Changes, Errno, FileAttr, FileType, Files, Kept, Known, Links, Listed, Made, Paths, Said,
    Space, TimeOrNow, Who,
};
use smb2::msg::create::CreateDisposition;
use smb2::pack::FileTime;
use smb2::types::flags::FileAttributes;
use smb2::{DirectoryEntry, FileInfo, FileTimes};

use crate::share::{self, Look, Share};

/// The longest name SMB takes.
const NAME_MAX: u32 = 255;

/// A symbolic link's reparse tag, and a junction's (MS-FSCC 2.1.2.1).
const SYMLINK_TAG: u32 = 0xA000_000C;
const JUNCTION_TAG: u32 = 0xA000_0003;

/// The flag of a symbolic link whose target is relative (MS-FSCC 2.1.2.4).
const SYMLINK_FLAG_RELATIVE: u32 = 1;

/// Who the files are shown as: owner, group and modes.
#[derive(Clone, Copy)]
pub struct Shown {
    /// The owner.
    pub uid: u32,
    /// The group.
    pub gid: u32,
    /// The files' permission bits.
    pub file_mode: u16,
    /// The folders' permission bits.
    pub dir_mode: u16,
}

/// An open file: its node, the share's handle, and what the server said of it
/// as it was opened.
struct Open {
    node: u64,
    file: share::File,
    said: Said<FileAttr>,
}

/// A share's files.
pub struct SmbFs {
    share: Share,
    /// The folder of the share that is the root, "" for its top.
    top: String,
    shown: Shown,
    read_only: bool,
    keeps: Duration,
    paths: Paths,
    /// What each folder's listing said, by the folder's node.
    kept: Kept<u64, FileAttr>,
    files: HashMap<u64, Open>,
    next_handle: u64,
    /// Where links may lead; anywhere if none.
    links: Option<Links>,
}

// `map_err` hands the error over.
#[allow(clippy::needless_pass_by_value)]
fn failed(err: smb2::Error) -> Errno {
    share::errno(&err)
}

/// A time of the share's as a [`SystemTime`].
fn system_time(time: FileTime) -> SystemTime {
    time.to_system_time().unwrap_or(SystemTime::UNIX_EPOCH)
}

/// A time to set, as the share writes it.
fn file_time(time: TimeOrNow) -> FileTime {
    FileTime::from_system_time(match time {
        TimeOrNow::SpecificTime(time) => time,
        TimeOrNow::Now => SystemTime::now(),
    })
}

/// `attributes` marked read-only, or not, as `mode` says, if that changes
/// them.
fn marked(attributes: u32, mode: u32) -> Option<FileAttributes> {
    let mut marked = attributes & !FileAttributes::READONLY;
    if mode & 0o200 == 0 {
        marked |= FileAttributes::READONLY;
    }
    if marked == attributes {
        return None;
    }
    // NORMAL stands alone: with others, it is left out; and none at all,
    // which SET_INFO takes as no change, is it.
    Some(FileAttributes(match marked & !FileAttributes::NORMAL {
        0 => FileAttributes::NORMAL,
        others => others,
    }))
}

/// `count` UTF-16LE bytes of `buffer` from `offset` on, as text without a
/// NUL.
fn utf16(buffer: &[u8], offset: u16, count: u16) -> Option<String> {
    let bytes = buffer.get(usize::from(offset)..)?.get(..usize::from(count))?;
    let (pairs, odd) = bytes.as_chunks::<2>();
    if !odd.is_empty() {
        return None;
    }
    let units: Vec<u16> = pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
    String::from_utf16(&units).ok().filter(|text| !text.is_empty() && !text.contains('\0'))
}

/// Where the reparse point `data` leads, if it is a symbolic link or a
/// junction (MS-FSCC 2.1.2.4 and 2.1.2.5).
fn link_target(data: &[u8]) -> Option<String> {
    let word = |at: usize| Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let long = |at: usize| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let tag = long(0)?;
    let body = data.get(8..)?.get(..usize::from(word(4)?))?;
    let (substitute, print) = ((word(8)?, word(10)?), (word(12)?, word(14)?));
    let names_at = match tag {
        SYMLINK_TAG => 12,
        JUNCTION_TAG => 8,
        _ => return None,
    };
    let names = body.get(names_at..)?;
    if tag == SYMLINK_TAG && long(16)? & SYMLINK_FLAG_RELATIVE != 0 {
        let target = utf16(names, substitute.0, substitute.1)?;
        return Some(smb2::decode_path(&target));
    }
    utf16(names, print.0, print.1)
}

impl SmbFs {
    /// The files of `share` from its folder `top` ("" for all of it),
    /// shown as `shown` says, which the kernel may keep for `keeps`.
    #[must_use]
    pub fn new(share: Share, top: &str, shown: Shown, read_only: bool, keeps: Duration) -> SmbFs {
        SmbFs {
            share,
            top: top.to_string(),
            shown,
            read_only,
            keeps,
            paths: Paths::new(),
            kept: Kept::new(keeps),
            files: HashMap::new(),
            next_handle: 1,
            links: None,
        }
    }

    /// Has links lead to files of this folder alone, which is seen at
    /// `path`: for whoever does not trust the server with the rest.
    #[must_use]
    pub fn seen_at(self, path: PathBuf) -> SmbFs {
        // An absolute link of a share begins with a drive of the server's.
        SmbFs { links: Some(Links::new(path, None)), ..self }
    }

    /// The share's path of `path`, which is from the root on.
    fn on_share(&self, path: PathBuf) -> Result<String, Errno> {
        let path = path.into_os_string().into_string().map_err(|_| libc::EINVAL)?;
        Ok(match (self.top.as_str(), path.as_str()) {
            ("", _) => path,
            (top, "") => top.to_string(),
            (top, path) => format!("{top}/{path}"),
        })
    }

    fn path(&self, node: u64) -> Result<String, Errno> {
        self.on_share(self.paths.path(node)?)
    }

    fn child(&self, folder: u64, name: &OsStr) -> Result<String, Errno> {
        self.on_share(self.paths.path_in(folder, name)?)
    }

    fn writable(&self) -> Result<(), Errno> {
        if self.read_only { Err(libc::EROFS) } else { Ok(()) }
    }

    /// A file's attributes from what the server says of it, without its
    /// node's number.
    fn shown_as(
        &self,
        is_directory: bool,
        is_link: bool,
        size: u64,
        attributes: u32,
        [accessed, modified, changed, created]: [FileTime; 4],
    ) -> FileAttr {
        let (kind, mut perm) = if is_link {
            (FileType::Symlink, 0o777)
        } else if is_directory {
            (FileType::Directory, self.shown.dir_mode)
        } else {
            (FileType::RegularFile, self.shown.file_mode)
        };
        if kind != FileType::Symlink
            && ((attributes & FileAttributes::READONLY != 0 && !is_directory) || self.read_only)
        {
            perm &= !0o222;
        }
        FileAttr {
            ino: 0,
            size,
            blocks: size.div_ceil(512),
            atime: system_time(accessed),
            mtime: system_time(modified),
            ctime: system_time(changed),
            crtime: system_time(created),
            kind,
            perm,
            nlink: if kind == FileType::Directory { 2 } else { 1 },
            uid: self.shown.uid,
            gid: self.shown.gid,
            rdev: 0,
            blksize: 64 * 1024,
            flags: 0,
        }
    }

    fn of_info(&self, info: &FileInfo) -> FileAttr {
        let times = [info.accessed, info.modified, info.changed, info.created];
        self.shown_as(info.is_directory, info.is_link(), info.size, info.attributes.0, times)
    }

    /// A listing has no time of access: the time of the last write stands
    /// for it.
    fn of_entry(&self, entry: &DirectoryEntry) -> FileAttr {
        let times = [entry.modified, entry.modified, entry.changed, entry.created];
        self.shown_as(entry.is_directory, entry.is_link(), entry.size, entry.attributes.0, times)
    }

    /// An open file is no link: the server follows one before it opens.
    fn of_look(&self, look: &Look) -> FileAttr {
        let times = [look.accessed, look.modified, look.changed, look.created];
        self.shown_as(false, false, look.size, look.attributes, times)
    }

    fn stat(&mut self, path: &str) -> Result<FileAttr, Errno> {
        let info = self.share.stat(path).map_err(failed)?;
        Ok(self.of_info(&info))
    }

    /// What a listing said of `name` in `folder`, if it is a plain file: a
    /// folder is asked for, as Samba lists a symbolic link to one as a
    /// folder, and a stat tells.
    fn kept_file(&mut self, folder: u64, name: &OsStr) -> Option<FileAttr> {
        self.kept.find(&folder, name).filter(|kept| kept.kind == FileType::RegularFile).copied()
    }

    /// Looks `name` up in `folder`, whose node the kernel is given.
    fn entry(&mut self, folder: u64, name: &OsStr, found: FileAttr) -> FileAttr {
        FileAttr { ino: self.paths.give(folder, name), ..found }
    }

    /// `name` in `folder` changes, and with it the folder's times: a listing
    /// or a look no longer says what they are.
    fn name_changes(&mut self, folder: u64, name: &OsStr) {
        self.kept.changed(|listed| *listed == folder, name);
        if let Some((above, name)) = self.paths.place(folder) {
            self.kept.drop_way(&above, name);
        }
    }

    /// Node `node` changes, as by [`SmbFs::name_changes`].
    fn changes(&mut self, node: u64) {
        let open = self.files.values_mut().filter(|open| open.node == node);
        open.for_each(|open| open.said.forget());
        if let Some((folder, name)) = self.paths.place(node) {
            self.kept.changed(|listed| *listed == folder, name);
        }
    }

    /// Looks at `path`, where node `node` was found, which is open. If that is
    /// another file, or one that somebody else wrote to, it gets a number of
    /// its own, so that the kernel opens it and does not take the open one
    /// for it.
    fn find_again(&mut self, node: u64, path: &str) -> Result<FileAttr, Errno> {
        let info = self.share.stat(path).map_err(failed)?;
        let now = Known::new(Some(info.size), Some(info.modified.0), Some(info.created.0));
        let mut is_other = info.is_directory || info.is_link();
        for open in self.files.values_mut().filter(|open| open.node == node) {
            open.said.forget();
            is_other |= open.file.known.clone().is_again(&now).is_err();
        }
        if is_other && let Some((folder, name)) = self.paths.place(node) {
            let name = name.to_owned();
            self.paths.removed(folder, &name);
        }
        Ok(self.of_info(&info))
    }

    fn keep_open(&mut self, node: u64, file: share::File, said: FileAttr) -> u64 {
        let handle = self.next_handle;
        self.next_handle += 1;
        let said = Said::new(said, self.keeps);
        self.files.insert(handle, Open { node, file, said });
        handle
    }

    /// Notes what happens to node `node` wherever it is open.
    fn note(&mut self, node: u64, happens: impl Fn(&mut Known)) {
        let open = self.files.values_mut().filter(|open| open.node == node);
        open.for_each(|open| happens(&mut open.file.known));
    }

    /// Makes `call` on the open file `handle`, with the path its node has,
    /// by which it is opened again on a new session.
    fn on_file<T>(
        &mut self,
        handle: u64,
        call: impl FnOnce(&mut Share, &mut share::File, Option<&str>) -> smb2::Result<T>,
    ) -> Result<T, Errno> {
        let node = self.files.get(&handle).ok_or(libc::EBADF)?.node;
        let path = self.path(node).ok();
        let open = self.files.get_mut(&handle).ok_or(libc::EBADF)?;
        call(&mut self.share, &mut open.file, path.as_deref()).map_err(failed)
    }

    fn set_size(&mut self, path: &str, handle: Option<u64>, size: u64) -> Result<(), Errno> {
        if let Some(handle) = handle.filter(|handle| self.files.contains_key(handle)) {
            return self.on_file(handle, |share, file, path| share.set_size(file, path, size));
        }
        let (mut file, _) =
            self.share.open(path, true, CreateDisposition::FileOpen, false).map_err(failed)?;
        let set = self.share.set_size(&mut file, Some(path), size);
        // The size is set or not, whatever the close says.
        let _ = self.share.close(&file);
        set.map_err(failed)
    }

    /// Sets the times that `changes` names, and the read-only mark as its
    /// mode says.
    fn set_marks(&mut self, path: &str, changes: &Changes) -> Result<(), Errno> {
        let mut set = FileTimes::new();
        set.accessed = changes.accessed.map(file_time);
        set.modified = changes.modified.map(file_time);
        if let Some(mode) = changes.mode {
            let info = self.share.stat(path).map_err(failed)?;
            set.attributes = marked(info.attributes.0, mode);
        }
        if set.accessed.is_none() && set.modified.is_none() && set.attributes.is_none() {
            return Ok(());
        }
        self.share.set_times(path, set).map_err(failed)
    }
}

impl Files for SmbFs {
    fn keeps(&self) -> Duration {
        self.keeps
    }

    fn look_up(&mut self, _: Who, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        let path = self.child(folder, name)?;
        // What is open is asked for, however newly it was listed: whoever
        // opens the name from here on may get the file that is open.
        let open = self.paths.at(folder, name);
        let open = open.filter(|node| self.files.values().any(|open| open.node == *node));
        let kept = self.kept_file(folder, name).filter(|_| open.is_none());
        let found = match kept.or_else(|| self.kept.way(&folder, name).copied()) {
            Some(kept) => kept,
            None => {
                let found = match open {
                    Some(node) => self.find_again(node, &path)?,
                    None => self.stat(&path)?,
                };
                if found.kind == FileType::Directory {
                    self.kept.put_way(folder, name, found);
                }
                found
            }
        };
        Ok(self.entry(folder, name, found))
    }

    fn forget(&mut self, node: u64, count: u64) {
        self.paths.forget(node, count);
    }

    fn attributes(&mut self, _: Who, node: u64) -> Result<FileAttr, Errno> {
        let path = self.path(node)?;
        let kept = self
            .paths
            .place(node)
            .and_then(|(folder, name)| self.kept.find(&folder, name))
            .filter(|kept| kept.kind == FileType::RegularFile)
            .copied();
        let found = match kept {
            Some(kept) => kept,
            None => self.stat(&path)?,
        };
        Ok(FileAttr { ino: node, ..found })
    }

    fn look_through(&mut self, who: Who, node: u64, handle: u64) -> Result<FileAttr, Errno> {
        let Some(open) = self.files.get(&handle) else { return self.attributes(who, node) };
        let found = match open.said.get() {
            Some(said) => said,
            None => {
                let look = self.on_file(handle, Share::look)?;
                self.of_look(&look)
            }
        };
        Ok(FileAttr { ino: node, ..found })
    }

    fn set(&mut self, _: Who, node: u64, changes: &Changes) -> Result<FileAttr, Errno> {
        self.writable()?;
        let path = self.path(node)?;
        // SMB keeps no owners: the files stay the ones shown.
        if changes.uid.is_some_and(|uid| uid != self.shown.uid)
            || changes.gid.is_some_and(|gid| gid != self.shown.gid)
        {
            return Err(libc::EPERM);
        }
        self.changes(node);
        if let Some(size) = changes.size {
            self.note(node, |known| known.resizes(size));
            self.set_size(&path, changes.handle, size)?;
        }
        self.set_marks(&path, changes)?;
        let info = self.share.stat(&path).map_err(failed)?;
        let now = Known::new(Some(info.size), Some(info.modified.0), Some(info.created.0));
        self.note(node, |known| known.is_now(&now));
        Ok(FileAttr { ino: node, ..self.of_info(&info) })
    }

    fn read_link(&mut self, _: Who, node: u64) -> Result<Vec<u8>, Errno> {
        let path = self.path(node)?;
        let data = self.share.reparse_point(&path).map_err(failed)?;
        let target = link_target(&data).ok_or(libc::EIO)?.into_bytes();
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
        _mode: u32,
    ) -> Result<FileAttr, Errno> {
        // Files are made by `create`; links, FIFOs and sockets have no
        // place on a share.
        if made != Made::Folder {
            return Err(libc::EPERM);
        }
        self.writable()?;
        let path = self.child(folder, name)?;
        self.name_changes(folder, name);
        self.share.make_directory(&path).map_err(failed)?;
        let found = self.stat(&path)?;
        Ok(self.entry(folder, name, found))
    }

    fn remove(&mut self, _: Who, folder: u64, name: &OsStr, is_folder: bool) -> Result<(), Errno> {
        self.writable()?;
        let path = self.child(folder, name)?;
        // The kernel says "not a folder" of a link too.
        let is_link = !is_folder
            && self.kept_file(folder, name).is_none()
            && self.share.stat(&path).map_err(failed)?.is_link();
        self.name_changes(folder, name);
        let removed = if is_folder {
            self.share.remove_directory(&path)
        } else if is_link {
            self.share.remove_link(&path)
        } else {
            self.share.remove_file(&path)
        };
        removed.map_err(failed)?;
        self.paths.removed(folder, name);
        Ok(())
    }

    fn rename(
        &mut self,
        _: Who,
        from: (u64, &OsStr),
        to: (u64, &OsStr),
        replace: bool,
    ) -> Result<(), Errno> {
        self.writable()?;
        let (old, new) = (self.child(from.0, from.1)?, self.child(to.0, to.1)?);
        if old == new {
            return Ok(());
        }
        if self.paths.is_within(to.0, from) {
            return Err(libc::EINVAL);
        }
        self.name_changes(from.0, from.1);
        self.name_changes(to.0, to.1);
        self.share.rename(&old, &new, replace).map_err(failed)?;
        self.paths.moved(from, to);
        Ok(())
    }

    fn open(&mut self, _: Who, node: u64, flags: i32) -> Result<u64, Errno> {
        let write = flags & libc::O_ACCMODE != libc::O_RDONLY;
        if write {
            self.writable()?;
        }
        let path = self.path(node)?;
        if let Some((folder, name)) = self.paths.place(node) {
            self.kept.ask_again(|listed| *listed == folder, name);
        }
        let disposition = if flags & libc::O_TRUNC != 0 && write {
            self.changes(node);
            self.note(node, |known| known.resizes(0));
            CreateDisposition::FileOverwrite
        } else {
            CreateDisposition::FileOpen
        };
        let (file, look) = self.share.open(&path, write, disposition, false).map_err(failed)?;
        let said = self.of_look(&look);
        Ok(self.keep_open(node, file, said))
    }

    fn create(
        &mut self,
        _: Who,
        folder: u64,
        name: &OsStr,
        mode: u32,
        flags: i32,
    ) -> Result<(FileAttr, u64), Errno> {
        self.writable()?;
        let path = self.child(folder, name)?;
        let disposition = if flags & libc::O_EXCL != 0 {
            CreateDisposition::FileCreate
        } else if flags & libc::O_TRUNC != 0 {
            CreateDisposition::FileOverwriteIf
        } else {
            CreateDisposition::FileOpenIf
        };
        // Made without write bits, as `install -m 444` makes one: the
        // server marks it read-only.
        let read_only = mode & 0o222 == 0;
        self.name_changes(folder, name);
        let (file, _) = self.share.open(&path, true, disposition, read_only).map_err(failed)?;
        let found = match self.stat(&path) {
            Ok(found) => found,
            Err(err) => {
                // The stat's error is the one to tell.
                let _ = self.share.close(&file);
                return Err(err);
            }
        };
        let made = self.entry(folder, name, found);
        Ok((made, self.keep_open(made.ino, file, found)))
    }

    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
        self.files.get_mut(&handle).ok_or(libc::EBADF)?.said.forget();
        self.on_file(handle, |share, file, path| share.read(file, path, offset, size))
    }

    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, Errno> {
        let node = self.files.get(&handle).ok_or(libc::EBADF)?.node;
        let end = offset.checked_add(data.len() as u64).ok_or(libc::EFBIG)?;
        self.changes(node);
        self.note(node, |known| known.writes(end));
        let written =
            self.on_file(handle, |share, file, path| share.write(file, path, offset, data))?;
        self.note(node, |known| known.wrote(offset + u64::from(written)));
        Ok(written)
    }

    fn sync(&mut self, handle: u64) -> Result<(), Errno> {
        self.on_file(handle, Share::flush)?;
        let node = self.files.get(&handle).ok_or(libc::EBADF)?.node;
        self.note(node, Known::is_saved);
        self.files.get_mut(&handle).ok_or(libc::EBADF)?.file.known.is_whole()
    }

    fn close(&mut self, handle: u64) -> Result<(), Errno> {
        let open = self.files.remove(&handle).ok_or(libc::EBADF)?;
        self.share.close(&open.file).map_err(failed)
    }

    fn list(&mut self, _: Who, node: u64) -> Result<Vec<Listed>, Errno> {
        let path = self.path(node)?;
        let entries = self.share.list(&path).map_err(failed)?;
        let mut listed = Vec::with_capacity(entries.len());
        let mut files = HashMap::with_capacity(entries.len());
        for entry in entries {
            let found = self.of_entry(&entry);
            let name = OsString::from(entry.name);
            listed.push(Listed { name: name.clone(), kind: found.kind });
            files.insert(name, found);
        }
        self.kept.put(node, files);
        Ok(listed)
    }

    fn space(&mut self, _: Who, _: u64) -> Result<Space, Errno> {
        let info = self.share.space().map_err(failed)?;
        let block = info.bytes_per_sector.saturating_mul(info.sectors_per_unit).max(512);
        let free = info.free_bytes / u64::from(block);
        Ok(Space {
            block,
            blocks: info.total_bytes / u64::from(block),
            free,
            available: free,
            files: 0,
            files_free: 0,
            name_max: NAME_MAX,
        })
    }

    fn end(&mut self) {
        self.share.leave(self.files.drain().map(|(_, open)| open.file));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reparse point of `tag` whose names are `substitute` and `print`,
    /// with `flags` before them if it is a symbolic link.
    fn reparse(tag: u32, flags: Option<u32>, substitute: &str, print: &str) -> Vec<u8> {
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
        let (substitute, print) = (wide(substitute), wide(print));
        let (first, second) = (substitute.len() as u16, print.len() as u16);
        let mut body = [0, first, first, second].map(u16::to_le_bytes).concat();
        body.extend(flags.map(u32::to_le_bytes).into_iter().flatten());
        body.extend([substitute, print].concat());
        let mut data = tag.to_le_bytes().to_vec();
        data.extend((body.len() as u16).to_le_bytes());
        data.extend([0; 2]);
        data.extend(body);
        data
    }

    #[test]
    fn a_link_leads_where_its_reparse_point_says() {
        let relative = reparse(SYMLINK_TAG, Some(1), "..\\music\\a", "not this");
        assert_eq!(link_target(&relative).as_deref(), Some("../music/a"));
        let absolute = reparse(SYMLINK_TAG, Some(0), "\\??\\C:\\music", "C:\\music");
        assert_eq!(link_target(&absolute).as_deref(), Some("C:\\music"));
        let junction = reparse(JUNCTION_TAG, None, "\\??\\D:\\tv", "D:\\tv");
        assert_eq!(link_target(&junction).as_deref(), Some("D:\\tv"));
    }

    #[test]
    fn a_broken_reparse_point_leads_nowhere() {
        let good = reparse(SYMLINK_TAG, Some(1), "a", "a");
        for end in 0..good.len() {
            assert_eq!(link_target(&good[..end]), None, "cut at {end}");
        }
        for at in [8, 10] {
            let mut far = good.clone();
            far[at..at + 2].copy_from_slice(&u16::MAX.to_le_bytes());
            assert_eq!(link_target(&far), None, "a name past the end");
        }
        let mut odd = good.clone();
        odd[10] = 1;
        assert_eq!(link_target(&odd), None);
        assert_eq!(link_target(&reparse(0x8000_0013, None, "a", "a")), None, "another tag");
        assert_eq!(link_target(&reparse(JUNCTION_TAG, None, "a", "")), None);
        assert_eq!(link_target(&reparse(SYMLINK_TAG, Some(1), "a\0b", "")), None);
        let mut lone = good;
        let at = lone.len() - 4;
        lone[at..at + 2].copy_from_slice(&0xD800_u16.to_le_bytes());
        assert_eq!(link_target(&lone), None, "half of a surrogate pair");
    }

    #[test]
    fn a_chmod_marks_and_unmarks_read_only() {
        let (normal, read_only) = (FileAttributes::NORMAL, FileAttributes::READONLY);
        assert_eq!(marked(normal, 0o444), Some(FileAttributes(read_only)));
        assert_eq!(marked(read_only, 0o644), Some(FileAttributes(normal)));
        assert_eq!(marked(normal, 0o755), None);
        assert_eq!(marked(read_only, 0o555), None);
    }
}
