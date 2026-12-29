// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An SFTP server for the tests of this crate and of those that use it
//! (feature `testing`): it serves a folder as OpenSSH's does, and can be told
//! to behave worse.

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, FileTimes, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{
    DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink,
};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use crate::wire::{Attrs, Reader, Writer, kind, open, status};

/// Serves `folder`, the home folder of whoever signed in, on `stream` until
/// it ends.
pub fn serve(folder: &Path, stream: UnixStream) {
    Served::new(folder.to_owned(), Arc::default()).run(stream);
}

/// How the server behaves.
#[derive(Default)]
pub(crate) struct How {
    /// It has none of OpenSSH's extensions.
    pub(crate) is_plain: bool,
    /// Its version of the protocol, if not 3.
    pub(crate) version: Option<u32>,
    /// The most bytes of one of its writes to the stream.
    pub(crate) piece: Option<usize>,
    /// The most bytes one `READ` gives.
    pub(crate) short: Option<usize>,
    /// So many `READ`s or `WRITE`s are taken before they are answered, the
    /// last first.
    pub(crate) batch: usize,
    /// The longest read and write its `limits` say.
    pub(crate) limit: Option<u64>,
    /// Requests of this type get this status and nothing is done.
    pub(crate) refuses: Option<(u8, u32)>,
    /// The next answer is these bytes, with `NUMBER` for the request's.
    pub(crate) garbage: Option<Vec<u8>>,
    /// No answer comes any more.
    pub(crate) is_silent: bool,
    /// The connection ends at the next request, unanswered.
    pub(crate) drops: bool,
    /// The connection ends at every request, and no new one is taken.
    pub(crate) is_gone: bool,
    /// Every file but the home folder is said to be this account's.
    pub(crate) owner: Option<u32>,
    /// Its `RENAME` replaces a file that is there.
    pub(crate) replaces: bool,
    /// Names a listing has besides those that are there.
    pub(crate) more_names: Vec<Vec<u8>>,
}

/// Where the number of the request goes in [`How::garbage`].
pub(crate) const NUMBER: [u8; 4] = [0xaa; 4];

#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) how: How,
    /// The types of the requests, and what a `READ` or `WRITE` asked for.
    pub(crate) asked: Vec<(u8, u64)>,
}

pub(crate) struct Served {
    home: PathBuf,
    shared: Arc<Mutex<Shared>>,
    files: HashMap<Vec<u8>, File>,
    folders: HashMap<Vec<u8>, VecDeque<Vec<u8>>>,
    paths: HashMap<Vec<u8>, PathBuf>,
    last: u32,
}

fn status_of(error: &io::Error) -> u32 {
    match error.raw_os_error() {
        Some(libc::ENOENT | libc::ENOTDIR | libc::ELOOP) => status::NO_SUCH_FILE,
        Some(libc::EPERM | libc::EACCES) => status::PERMISSION_DENIED,
        _ => status::FAILURE,
    }
}

pub(crate) fn status_packet(number: u32, code: u32) -> Vec<u8> {
    Writer::new(kind::STATUS).u32(number).u32(code).string(b"words").string(b"en").finish()
}

fn path(reader: &mut Reader<'_>) -> PathBuf {
    OsString::from_vec(reader.string().unwrap().to_vec()).into()
}

impl Served {
    /// One of the folder `home`, which behaves as `shared` says.
    pub(crate) fn new(home: PathBuf, shared: Arc<Mutex<Shared>>) -> Served {
        let (files, folders, paths) = Default::default();
        Served { home, shared, files, folders, paths, last: 0 }
    }

    pub(crate) fn run(mut self, mut stream: UnixStream) {
        let mut held = Vec::new();
        while let Some(packet) = next_packet(&mut stream) {
            let mut reader = Reader(&packet);
            let asked = reader.u8().unwrap();
            if asked == kind::INIT {
                self.send(&mut stream, &self.version());
                continue;
            }
            let number = reader.u32().unwrap();
            let mut answer = self.answer(asked, number, reader);
            let (is_over, is_silent, batch) = {
                let mut shared = self.shared.lock().unwrap();
                if let Some(mut garbage) = shared.how.garbage.take() {
                    if let Some(at) = garbage.windows(4).position(|bytes| bytes == NUMBER) {
                        garbage[at..at + 4].copy_from_slice(&number.to_be_bytes());
                    }
                    answer = garbage;
                }
                let how = &mut shared.how;
                let drops = std::mem::take(&mut how.drops);
                (drops || how.is_gone, how.is_silent, how.batch)
            };
            if is_over {
                return;
            }
            if is_silent {
                continue;
            }
            if batch > 1 && matches!(asked, kind::READ | kind::WRITE) {
                held.push(answer);
                if held.len() == batch {
                    held.drain(..).rev().for_each(|answer| self.send(&mut stream, &answer));
                }
                continue;
            }
            self.send(&mut stream, &answer);
        }
    }

    fn send(&self, stream: &mut UnixStream, answer: &[u8]) {
        let piece = self.shared.lock().unwrap().how.piece.unwrap_or(answer.len().max(1));
        for piece in answer.chunks(piece) {
            // A client that left does not want to hear it.
            if stream.write_all(piece).is_err() {
                return;
            }
        }
    }

    fn version(&self) -> Vec<u8> {
        let shared = self.shared.lock().unwrap();
        let mut packet = Writer::new(kind::VERSION).u32(shared.how.version.unwrap_or(3));
        if !shared.how.is_plain {
            let has = [
                ("posix-rename", "1"),
                ("statvfs", "2"),
                ("hardlink", "1"),
                ("fsync", "1"),
                ("limits", "1"),
                ("unknown", "7"),
            ];
            for (name, version) in has {
                let name = format!("{name}@openssh.com");
                packet = packet.string(name.as_bytes()).string(version.as_bytes());
            }
        }
        packet.finish()
    }

    fn answer(&mut self, asked: u8, number: u32, mut reader: Reader<'_>) -> Vec<u8> {
        // What follows the handle and the offset.
        let length = matches!(asked, kind::READ | kind::WRITE).then(|| {
            let mut rest = Reader(reader.0);
            rest.string().unwrap();
            rest.u64().unwrap();
            u64::from(rest.u32().unwrap())
        });
        let refused = {
            let mut shared = self.shared.lock().unwrap();
            shared.asked.push((asked, length.unwrap_or(0)));
            shared.how.refuses.filter(|&(kind, _)| kind == asked)
        };
        if let Some((_, code)) = refused {
            return status_packet(number, code);
        }
        match self.act(asked, number, &mut reader) {
            Ok(Some(answer)) => answer,
            Ok(None) => status_packet(number, status::OK),
            Err(error) => status_packet(number, status_of(&error)),
        }
    }

    fn attrs(&self, file: &fs::Metadata) -> Attrs {
        let home = fs::metadata(&self.home).unwrap().ino() == file.ino();
        let owner = self.shared.lock().unwrap().how.owner.filter(|_| !home);
        Attrs {
            size: Some(file.len()),
            owner: Some((owner.unwrap_or(file.uid()), file.gid())),
            mode: Some(file.mode()),
            times: Some((file.atime() as u32, file.mtime() as u32)),
        }
    }

    fn attrs_packet(&self, number: u32, file: &fs::Metadata) -> Vec<u8> {
        Writer::new(kind::ATTRS).u32(number).attrs(&self.attrs(file)).finish()
    }

    fn handle_packet(&mut self, number: u32) -> (Vec<u8>, Vec<u8>) {
        self.last += 1;
        let handle = self.last.to_be_bytes().to_vec();
        let packet = Writer::new(kind::HANDLE).u32(number).string(&handle).finish();
        (handle, packet)
    }

    fn file(&self, reader: &mut Reader<'_>) -> io::Result<(Vec<u8>, &File)> {
        let handle = reader.string().unwrap().to_vec();
        let file = self.files.get(&handle).ok_or(io::ErrorKind::InvalidInput)?;
        Ok((handle, file))
    }

    /// What a request asks: its answer, none for `OK`.
    fn act(
        &mut self,
        asked: u8,
        number: u32,
        reader: &mut Reader<'_>,
    ) -> io::Result<Option<Vec<u8>>> {
        let at_home = |home: &Path, path: PathBuf| home.join(path);
        let answer = match asked {
            kind::REALPATH => {
                let asked = at_home(&self.home, path(reader));
                let real = fs::canonicalize(&asked).unwrap_or(asked);
                Some(names_packet(number, &[(real.into_os_string().into_vec(), Attrs::default())]))
            }
            kind::STAT => {
                Some(self.attrs_packet(number, &fs::metadata(at_home(&self.home, path(reader)))?))
            }
            kind::LSTAT => Some(self.attrs_packet(number, &fs::symlink_metadata(path(reader))?)),
            kind::FSTAT => {
                let file = self.file(reader)?.1.metadata()?;
                Some(self.attrs_packet(number, &file))
            }
            kind::OPEN => Some(self.open(number, reader)?),
            kind::CLOSE => {
                let handle = reader.string().unwrap();
                let was_open =
                    self.files.remove(handle).is_some() | self.folders.remove(handle).is_some();
                if !was_open {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                None
            }
            kind::READ => Some(self.read(number, reader)?),
            kind::WRITE => {
                let file = self.file(reader)?.1;
                let offset = reader.u64().unwrap();
                file.write_all_at(reader.string().unwrap(), offset)?;
                None
            }
            kind::SETSTAT => {
                let path = path(reader);
                let attrs = reader.attrs().unwrap();
                let writes = attrs.size.is_some();
                set(&OpenOptions::new().read(true).write(writes).open(path)?, &attrs)?;
                None
            }
            kind::FSETSTAT => {
                let file = self.file(reader)?.1;
                set(file, &reader.attrs().unwrap())?;
                None
            }
            kind::OPENDIR => Some(self.opendir(number, reader)?),
            kind::READDIR => Some(self.readdir(number, reader)?),
            kind::REMOVE => fs::remove_file(path(reader)).map(|()| None)?,
            kind::RMDIR => fs::remove_dir(path(reader)).map(|()| None)?,
            kind::MKDIR => {
                let path = path(reader);
                let mode = reader.attrs().unwrap().mode.unwrap();
                fs::DirBuilder::new().mode(mode).create(path)?;
                None
            }
            kind::RENAME => {
                let (from, to) = (path(reader), path(reader));
                if fs::symlink_metadata(&from)?.is_dir() {
                    if fs::symlink_metadata(&to).is_ok() {
                        return Err(io::ErrorKind::AlreadyExists.into());
                    }
                    fs::rename(from, to)?;
                } else if self.shared.lock().unwrap().how.replaces {
                    fs::rename(from, to)?;
                } else {
                    fs::hard_link(&from, to)?;
                    fs::remove_file(from)?;
                }
                None
            }
            kind::READLINK => {
                let target = fs::read_link(path(reader))?.into_os_string().into_vec();
                Some(names_packet(number, &[(target, Attrs::default())]))
            }
            kind::SYMLINK => {
                // OpenSSH's order: the target first.
                let target = path(reader);
                symlink(target, path(reader))?;
                None
            }
            kind::EXTENDED => self.extension(number, reader)?,
            other => panic!("no request of type {other}"),
        };
        Ok(answer)
    }

    fn open(&mut self, number: u32, reader: &mut Reader<'_>) -> io::Result<Vec<u8>> {
        let path = path(reader);
        let flags = reader.u32().unwrap();
        let mode = reader.attrs().unwrap().mode.unwrap_or(0o666);
        let makes = flags & open::CREAT != 0;
        assert!(flags & (open::TRUNC | open::EXCL) == 0 || makes, "only with CREAT");
        let mut options = OpenOptions::new();
        options.read(flags & open::READ != 0).write(flags & open::WRITE != 0).mode(mode);
        let mut custom = if makes { libc::O_CREAT } else { 0 };
        for (flag, its) in [(open::EXCL, libc::O_EXCL), (open::TRUNC, libc::O_TRUNC)] {
            if flags & flag != 0 {
                custom |= its;
            }
        }
        let file = options.custom_flags(custom).open(path)?;
        let (handle, packet) = self.handle_packet(number);
        self.files.insert(handle, file);
        Ok(packet)
    }

    fn read(&mut self, number: u32, reader: &mut Reader<'_>) -> io::Result<Vec<u8>> {
        let short = self.shared.lock().unwrap().how.short;
        let file = self.file(reader)?.1;
        let offset = reader.u64().unwrap();
        let asked = reader.u32().unwrap() as usize;
        let mut data = vec![0; short.map_or(asked, |short| asked.min(short))];
        let mut got = 0;
        while got < data.len() {
            match file.read_at(&mut data[got..], offset + got as u64)? {
                0 => break,
                more => got += more,
            }
        }
        Ok(if got == 0 {
            status_packet(number, status::EOF)
        } else {
            Writer::new(kind::DATA).u32(number).string(&data[..got]).finish()
        })
    }

    fn opendir(&mut self, number: u32, reader: &mut Reader<'_>) -> io::Result<Vec<u8>> {
        let path = path(reader);
        let mut names = vec![b".".to_vec(), b"..".to_vec()];
        for entry in fs::read_dir(&path)? {
            names.push(entry?.file_name().into_vec());
        }
        names.extend(self.shared.lock().unwrap().how.more_names.clone());
        let (handle, packet) = self.handle_packet(number);
        self.folders.insert(handle.clone(), names.into());
        self.paths.insert(handle, path);
        Ok(packet)
    }

    fn readdir(&mut self, number: u32, reader: &mut Reader<'_>) -> io::Result<Vec<u8>> {
        let handle = reader.string().unwrap();
        let left = self.folders.get_mut(handle).ok_or(io::ErrorKind::InvalidInput)?;
        // A few at a time, so that a listing takes several answers.
        let some: Vec<Vec<u8>> = left.drain(..left.len().min(3)).collect();
        if some.is_empty() {
            return Ok(status_packet(number, status::EOF));
        }
        let folder = &self.paths[handle];
        let names: Vec<(Vec<u8>, Attrs)> = some
            .into_iter()
            .map(|name| {
                let file = fs::symlink_metadata(folder.join(OsStr::from_bytes(&name)));
                let attrs = file.map_or(Attrs::default(), |file| self.attrs(&file));
                (name, attrs)
            })
            .collect();
        Ok(names_packet(number, &names))
    }

    fn extension(&mut self, number: u32, reader: &mut Reader<'_>) -> io::Result<Option<Vec<u8>>> {
        let reply = Writer::new(kind::EXTENDED_REPLY).u32(number);
        Ok(match reader.string().unwrap() {
            b"posix-rename@openssh.com" => {
                let from = path(reader);
                fs::rename(from, path(reader))?;
                None
            }
            b"hardlink@openssh.com" => {
                let from = path(reader);
                fs::hard_link(from, path(reader))?;
                None
            }
            b"fsync@openssh.com" => {
                self.file(reader)?.1.sync_all()?;
                None
            }
            b"statvfs@openssh.com" => {
                let fields = [4096, 512, 100, 60, 50, 30, 20, 20, 1, 0, 255];
                Some(fields.into_iter().fold(reply, Writer::u64).finish())
            }
            b"limits@openssh.com" => {
                let limit = self.shared.lock().unwrap().how.limit.unwrap_or(261_120);
                Some(reply.u64(262_144).u64(limit).u64(limit).u64(0).finish())
            }
            other => panic!("no extension {}", String::from_utf8_lossy(other)),
        })
    }
}

fn next_packet(stream: &mut UnixStream) -> Option<Vec<u8>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).ok()?;
    let mut packet = vec![0; u32::from_be_bytes(length) as usize];
    stream.read_exact(&mut packet).ok()?;
    Some(packet)
}

pub(crate) fn names_packet(number: u32, names: &[(Vec<u8>, Attrs)]) -> Vec<u8> {
    let start = Writer::new(kind::NAME).u32(number).u32(names.len() as u32);
    let packet = names.iter().fold(start, |packet, (name, attrs)| {
        packet.string(name).string(b"-rw-r--r-- a line of ls").attrs(attrs)
    });
    packet.finish()
}

fn set(file: &File, attrs: &Attrs) -> io::Result<()> {
    if let Some(size) = attrs.size {
        file.set_len(size)?;
    }
    if let Some(mode) = attrs.mode {
        file.set_permissions(Permissions::from_mode(mode))?;
    }
    if let Some((accessed, modified)) = attrs.times {
        let time = |seconds: u32| UNIX_EPOCH + Duration::from_secs(seconds.into());
        let times = FileTimes::new().set_accessed(time(accessed)).set_modified(time(modified));
        file.set_times(times)?;
    }
    Ok(())
}
