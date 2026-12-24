// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SFTP's packets, to and from bytes.
//!
//! A packet is its length, its type and what the type has; all but the two
//! that open a connection carry the number of a request after the type.
//! What a server sends is read with every length and count held to what is
//! there, so that any bytes give a value or [`Bad`]. The length itself is
//! the client's to check, which reads it first.

/// The most bytes of a packet a server may send, without its length: the
/// 255 KiB of data that is the most ever asked for, and room around it.
pub const PACKET_MAX: usize = (256 << 10) + 1024;

/// The version of the protocol.
pub(crate) const VERSION: u32 = 3;

/// The codes of a status.
pub mod status {
    /// Done.
    pub const OK: u32 = 0;
    /// There is no more to read.
    pub const EOF: u32 = 1;
    /// The file is not there.
    pub const NO_SUCH_FILE: u32 = 2;
    /// The server does not allow it.
    pub const PERMISSION_DENIED: u32 = 3;
    /// It failed, for a reason the protocol has no code for.
    pub const FAILURE: u32 = 4;
    /// The server has no connection.
    pub const NO_CONNECTION: u32 = 6;
    /// The server lost its connection.
    pub const CONNECTION_LOST: u32 = 7;
    /// The server does not know the request.
    pub const OP_UNSUPPORTED: u32 = 8;
}

/// What an `OPEN` asks for.
pub(crate) mod open {
    pub(crate) const READ: u32 = 0x01;
    pub(crate) const WRITE: u32 = 0x02;
    pub(crate) const APPEND: u32 = 0x04;
    pub(crate) const CREAT: u32 = 0x08;
    pub(crate) const TRUNC: u32 = 0x10;
    pub(crate) const EXCL: u32 = 0x20;
}

/// The types of packets.
pub(crate) mod kind {
    pub(crate) const INIT: u8 = 1;
    pub(crate) const VERSION: u8 = 2;
    pub(crate) const OPEN: u8 = 3;
    pub(crate) const CLOSE: u8 = 4;
    pub(crate) const READ: u8 = 5;
    pub(crate) const WRITE: u8 = 6;
    pub(crate) const LSTAT: u8 = 7;
    pub(crate) const FSTAT: u8 = 8;
    pub(crate) const SETSTAT: u8 = 9;
    pub(crate) const FSETSTAT: u8 = 10;
    pub(crate) const OPENDIR: u8 = 11;
    pub(crate) const READDIR: u8 = 12;
    pub(crate) const REMOVE: u8 = 13;
    pub(crate) const MKDIR: u8 = 14;
    pub(crate) const RMDIR: u8 = 15;
    pub(crate) const REALPATH: u8 = 16;
    pub(crate) const STAT: u8 = 17;
    pub(crate) const RENAME: u8 = 18;
    pub(crate) const READLINK: u8 = 19;
    pub(crate) const SYMLINK: u8 = 20;
    pub(crate) const STATUS: u8 = 101;
    pub(crate) const HANDLE: u8 = 102;
    pub(crate) const DATA: u8 = 103;
    pub(crate) const NAME: u8 = 104;
    pub(crate) const ATTRS: u8 = 105;
    pub(crate) const EXTENDED: u8 = 200;
    pub(crate) const EXTENDED_REPLY: u8 = 201;
}

/// The flags of attributes that say which of them follow.
const SIZE: u32 = 0x01;
const UIDGID: u32 = 0x02;
const PERMISSIONS: u32 = 0x04;
const ACMODTIME: u32 = 0x08;
const EXTENDED: u32 = 0x8000_0000;

/// The most bytes of a handle, as the protocol fixes it.
const HANDLE_MAX: usize = 256;

/// The fewest bytes of a name in a `NAME` packet: two empty strings and
/// the flags of its attributes.
const NAME_MIN: usize = 12;

/// Bytes that are no packet of the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad;

/// What is left of a packet to read.
pub(crate) struct Reader<'a>(pub(crate) &'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], Bad> {
        let (taken, rest) = self.0.split_at_checked(length).ok_or(Bad)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Bad> {
        self.take(N)?.try_into().map_err(|_| Bad)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, Bad> {
        self.array().map(u8::from_be_bytes)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Bad> {
        self.array().map(u32::from_be_bytes)
    }

    pub(crate) fn u64(&mut self) -> Result<u64, Bad> {
        self.array().map(u64::from_be_bytes)
    }

    pub(crate) fn string(&mut self) -> Result<&'a [u8], Bad> {
        let length = self.u32()?;
        self.take(length as usize)
    }

    pub(crate) fn attrs(&mut self) -> Result<Attrs, Bad> {
        let flags = self.u32()?;
        let mut attrs = Attrs::default();
        if flags & SIZE != 0 {
            attrs.size = Some(self.u64()?);
        }
        if flags & UIDGID != 0 {
            attrs.owner = Some((self.u32()?, self.u32()?));
        }
        if flags & PERMISSIONS != 0 {
            attrs.mode = Some(self.u32()?);
        }
        if flags & ACMODTIME != 0 {
            attrs.times = Some((self.u32()?, self.u32()?));
        }
        if flags & EXTENDED != 0 {
            // Each takes bytes, so a count past what is there ends early.
            for _ in 0..self.u32()? {
                self.string()?;
                self.string()?;
            }
        }
        Ok(attrs)
    }
}

/// A packet that is being written.
pub(crate) struct Writer(Vec<u8>);

impl Writer {
    pub(crate) fn new(kind: u8) -> Writer {
        Writer(vec![0, 0, 0, 0, kind])
    }

    pub(crate) fn u32(mut self, value: u32) -> Writer {
        self.0.extend(value.to_be_bytes());
        self
    }

    pub(crate) fn u64(mut self, value: u64) -> Writer {
        self.0.extend(value.to_be_bytes());
        self
    }

    pub(crate) fn string(self, value: &[u8]) -> Writer {
        // What is sent is at most one request's data or a path.
        let mut packet = self.u32(value.len() as u32);
        packet.0.extend_from_slice(value);
        packet
    }

    pub(crate) fn attrs(self, attrs: &Attrs) -> Writer {
        let flags = [
            (attrs.size.is_some(), SIZE),
            (attrs.owner.is_some(), UIDGID),
            (attrs.mode.is_some(), PERMISSIONS),
            (attrs.times.is_some(), ACMODTIME),
        ];
        let flags = flags.iter().filter(|(has, _)| *has).fold(0, |all, (_, flag)| all | flag);
        let mut packet = self.u32(flags);
        if let Some(size) = attrs.size {
            packet = packet.u64(size);
        }
        if let Some((uid, gid)) = attrs.owner {
            packet = packet.u32(uid).u32(gid);
        }
        if let Some(mode) = attrs.mode {
            packet = packet.u32(mode);
        }
        if let Some((accessed, modified)) = attrs.times {
            packet = packet.u32(accessed).u32(modified);
        }
        packet
    }

    /// The bytes to send, the length first.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        let length = (self.0.len() - 4) as u32;
        self.0[..4].copy_from_slice(&length.to_be_bytes());
        self.0
    }
}

/// What a server says of a file. It may leave out any part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attrs {
    /// How long it is.
    pub size: Option<u64>,
    /// The numbers of its user and group on the server.
    pub owner: Option<(u32, u32)>,
    /// Its type and permission bits, as `st_mode`.
    pub mode: Option<u32>,
    /// When it was last read and written, in seconds since 1970.
    pub times: Option<(u32, u32)>,
}

/// A name in an answer, with what the server says of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// The name or path, as the server's bytes.
    pub name: Vec<u8>,
    /// What it is the name of.
    pub attrs: Attrs,
}

/// A request.
#[derive(Clone, Copy)]
pub(crate) enum Request<'a> {
    Open { path: &'a [u8], flags: u32, attrs: Attrs },
    Close(&'a [u8]),
    Read { handle: &'a [u8], offset: u64, length: u32 },
    Write { handle: &'a [u8], offset: u64, data: &'a [u8] },
    Lstat(&'a [u8]),
    Fstat(&'a [u8]),
    Setstat { path: &'a [u8], attrs: Attrs },
    Fsetstat { handle: &'a [u8], attrs: Attrs },
    Opendir(&'a [u8]),
    Readdir(&'a [u8]),
    Remove(&'a [u8]),
    Mkdir { path: &'a [u8], attrs: Attrs },
    Rmdir(&'a [u8]),
    Realpath(&'a [u8]),
    Stat(&'a [u8]),
    Rename { from: &'a [u8], to: &'a [u8] },
    Readlink(&'a [u8]),
    Symlink { target: &'a [u8], link: &'a [u8] },
    PosixRename { from: &'a [u8], to: &'a [u8] },
    Statvfs(&'a [u8]),
    Hardlink { from: &'a [u8], to: &'a [u8] },
    Fsync(&'a [u8]),
    Limits,
}

/// The start of a request of type `kind` with the number `number`.
fn request(kind: u8, number: u32) -> Writer {
    Writer::new(kind).u32(number)
}

/// The start of a request of OpenSSH's extension `name`.
fn extended(number: u32, name: &str) -> Writer {
    request(kind::EXTENDED, number).string(name.as_bytes())
}

impl Request<'_> {
    /// The packet that asks this under `number`.
    pub(crate) fn packet(&self, number: u32) -> Vec<u8> {
        let of = |kind| request(kind, number);
        let packet = match *self {
            Request::Open { path, flags, attrs } => {
                of(kind::OPEN).string(path).u32(flags).attrs(&attrs)
            }
            Request::Close(handle) => of(kind::CLOSE).string(handle),
            Request::Read { handle, offset, length } => {
                of(kind::READ).string(handle).u64(offset).u32(length)
            }
            Request::Write { handle, offset, data } => {
                of(kind::WRITE).string(handle).u64(offset).string(data)
            }
            Request::Lstat(path) => of(kind::LSTAT).string(path),
            Request::Fstat(handle) => of(kind::FSTAT).string(handle),
            Request::Setstat { path, attrs } => of(kind::SETSTAT).string(path).attrs(&attrs),
            Request::Fsetstat { handle, attrs } => of(kind::FSETSTAT).string(handle).attrs(&attrs),
            Request::Opendir(path) => of(kind::OPENDIR).string(path),
            Request::Readdir(handle) => of(kind::READDIR).string(handle),
            Request::Remove(path) => of(kind::REMOVE).string(path),
            Request::Mkdir { path, attrs } => of(kind::MKDIR).string(path).attrs(&attrs),
            Request::Rmdir(path) => of(kind::RMDIR).string(path),
            Request::Realpath(path) => of(kind::REALPATH).string(path),
            Request::Stat(path) => of(kind::STAT).string(path),
            Request::Rename { from, to } => of(kind::RENAME).string(from).string(to),
            Request::Readlink(path) => of(kind::READLINK).string(path),
            // OpenSSH takes the two the other way round from the draft
            // (PROTOCOL, section 4.1).
            Request::Symlink { target, link } => of(kind::SYMLINK).string(target).string(link),
            Request::PosixRename { from, to } => {
                extended(number, "posix-rename@openssh.com").string(from).string(to)
            }
            Request::Statvfs(path) => extended(number, "statvfs@openssh.com").string(path),
            Request::Hardlink { from, to } => {
                extended(number, "hardlink@openssh.com").string(from).string(to)
            }
            Request::Fsync(handle) => extended(number, "fsync@openssh.com").string(handle),
            Request::Limits => extended(number, "limits@openssh.com"),
        };
        packet.finish()
    }
}

/// An answer to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// A code of [`status`].
    Status(u32),
    /// The server's name for an open file or folder.
    Handle(Vec<u8>),
    /// What was read.
    Data(Vec<u8>),
    /// Names, of a folder or of a path.
    Names(Vec<Name>),
    /// What a file is.
    Attrs(Attrs),
    /// The answer to an extension, which says how it is read.
    Extended(Vec<u8>),
}

impl Reply {
    /// The number of the request and the answer to it, of a packet without
    /// its length.
    ///
    /// # Errors
    ///
    /// [`Bad`] for what is no answer.
    pub fn read(packet: &[u8]) -> Result<(u32, Reply), Bad> {
        let mut reader = Reader(packet);
        let kind = reader.u8()?;
        let number = reader.u32()?;
        let reply = match kind {
            // The words that follow the code are for no one here, and
            // some servers leave them out.
            kind::STATUS => Reply::Status(reader.u32()?),
            kind::HANDLE => {
                let handle = reader.string()?;
                if handle.len() > HANDLE_MAX {
                    return Err(Bad);
                }
                Reply::Handle(handle.to_vec())
            }
            kind::DATA => Reply::Data(reader.string()?.to_vec()),
            kind::NAME => Reply::Names(names(&mut reader)?),
            kind::ATTRS => Reply::Attrs(reader.attrs()?),
            kind::EXTENDED_REPLY => Reply::Extended(reader.0.to_vec()),
            _ => return Err(Bad),
        };
        Ok((number, reply))
    }
}

fn names(reader: &mut Reader<'_>) -> Result<Vec<Name>, Bad> {
    let count = reader.u32()? as usize;
    if count > reader.0.len() / NAME_MIN {
        return Err(Bad);
    }
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        let name = reader.string()?.to_vec();
        // The line `ls -l` would print.
        reader.string()?;
        names.push(Name { name, attrs: reader.attrs()? });
    }
    Ok(names)
}

/// The extensions of OpenSSH that a server has, in the versions that are
/// spoken here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extensions {
    /// `posix-rename@openssh.com`: a rename that replaces.
    pub posix_rename: bool,
    /// `statvfs@openssh.com`: how much room there is.
    pub statvfs: bool,
    /// `hardlink@openssh.com`.
    pub hardlink: bool,
    /// `fsync@openssh.com`.
    pub fsync: bool,
    /// `limits@openssh.com`: how long reads and writes may be.
    pub limits: bool,
}

impl Extensions {
    /// The server's version of the protocol and its extensions, of the
    /// packet, without its length, that answers `INIT`.
    ///
    /// # Errors
    ///
    /// [`Bad`] for what is no `VERSION` packet.
    pub fn read(packet: &[u8]) -> Result<(u32, Extensions), Bad> {
        let mut reader = Reader(packet);
        if reader.u8()? != kind::VERSION {
            return Err(Bad);
        }
        let version = reader.u32()?;
        let mut has = Extensions::default();
        while !reader.0.is_empty() {
            match (reader.string()?, reader.string()?) {
                (b"posix-rename@openssh.com", b"1") => has.posix_rename = true,
                (b"statvfs@openssh.com", b"2") => has.statvfs = true,
                (b"hardlink@openssh.com", b"1") => has.hardlink = true,
                (b"fsync@openssh.com", b"1") => has.fsync = true,
                (b"limits@openssh.com", b"1") => has.limits = true,
                _ => {}
            }
        }
        Ok((version, has))
    }
}

/// The room of a filesystem, as `statvfs(3)` says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Statvfs {
    /// The size of the blocks that are counted.
    pub block: u64,
    /// How many there are.
    pub blocks: u64,
    /// How many are free.
    pub free: u64,
    /// The free blocks that the person may use.
    pub available: u64,
    /// How many files it may hold.
    pub files: u64,
    /// How many more it takes.
    pub files_free: u64,
    /// The longest name.
    pub name_max: u64,
}

impl Statvfs {
    /// Reads the answer to `statvfs@openssh.com`.
    ///
    /// # Errors
    ///
    /// [`Bad`] for what is too short.
    pub fn read(answer: &[u8]) -> Result<Statvfs, Bad> {
        let mut reader = Reader(answer);
        let mut fields = [0; 11];
        for field in &mut fields {
            *field = reader.u64()?;
        }
        let [_, block, blocks, free, available, files, files_free, _, _, _, name_max] = fields;
        Ok(Statvfs { block, blocks, free, available, files, files_free, name_max })
    }
}

/// The longest read and write a server takes, 0 where it does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// Of a `READ`.
    pub read: u64,
    /// Of a `WRITE`.
    pub write: u64,
}

impl Limits {
    /// Reads the answer to `limits@openssh.com`.
    ///
    /// # Errors
    ///
    /// [`Bad`] for what is too short.
    pub fn read(answer: &[u8]) -> Result<Limits, Bad> {
        let mut reader = Reader(answer);
        // The longest packet, which the other two stay within.
        reader.u64()?;
        Ok(Limits { read: reader.u64()?, write: reader.u64()? })
    }
}
