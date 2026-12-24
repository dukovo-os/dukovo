// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The requests of SFTP version 3 (draft-ietf-secsh-filexfer-02) that
//! sending an app needs, over any stream that reaches an SFTP server.
//!
//! What a server sends is bounded: a packet by [`PACKET_MAX`], a file by
//! what the caller allows, and each answer by [`ANSWER_TIME`].

use std::fmt;
use std::io::Read;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const INIT: u8 = 1;
const VERSION: u8 = 2;
const OPEN: u8 = 3;
const CLOSE: u8 = 4;
const READ: u8 = 5;
const WRITE: u8 = 6;
const LSTAT: u8 = 7;
const SETSTAT: u8 = 9;
const REMOVE: u8 = 13;
const MKDIR: u8 = 14;
const RMDIR: u8 = 15;
const STAT: u8 = 17;
const RENAME: u8 = 18;
const STATUS: u8 = 101;
const HANDLE: u8 = 102;
const DATA: u8 = 103;
const ATTRS: u8 = 105;
const EXTENDED: u8 = 200;
const EXTENDED_REPLY: u8 = 201;

/// The status codes this client tells apart.
pub const OK: u32 = 0;
/// The end of a file.
pub const END: u32 = 1;
/// The name is not there.
pub const NO_SUCH_FILE: u32 = 2;

/// Open for reading, for writing, and empty or make the file.
const FOR_READING: u32 = 0x1;
const FOR_WRITING: u32 = 0x2 | 0x8 | 0x10;

/// The attributes' flags: a size, an owner, permissions, times and
/// extensions follow.
const HAS_SIZE: u32 = 0x1;
const HAS_OWNER: u32 = 0x2;
const HAS_PERMISSIONS: u32 = 0x4;

/// The longest packet taken: OpenSSH's sftp-server answers at most 256 KiB
/// of data, and its headers are small.
const PACKET_MAX: usize = 256 * 1024 + 1024;
/// How much one request reads or writes, the size every server takes.
const CHUNK: usize = 32 * 1024;
/// How many writes are sent before their answers are waited for: 1 MiB on
/// its way, half of the channel's window.
const IN_FLIGHT: usize = 32;
/// The longest handle, as the protocol allows.
const HANDLE_MAX: usize = 256;
/// The most of a server's words an error repeats.
const SAID_MAX: usize = 200;
/// How long an answer may take.
const ANSWER_TIME: Duration = Duration::from_secs(60);

/// Why a request was not done.
#[derive(Debug)]
pub enum Failure {
    /// The server says no, with its status code and its words.
    Refused { code: u32, said: String },
    /// The connection, or what came over it, is no good.
    Broken(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Refused { code, said } if said.is_empty() => {
                write!(f, "the server refused it (status {code})")
            }
            Failure::Refused { said, .. } => write!(f, "the server says: {said}"),
            Failure::Broken(why) => f.write_str(why),
        }
    }
}

/// What a name is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attributes {
    /// Its size, if the server says.
    pub size: Option<u64>,
    /// Its type and permissions, as `st_mode` has them.
    pub mode: Option<u32>,
}

impl Attributes {
    /// Whether it is a folder.
    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.mode.is_some_and(|mode| mode & 0o170_000 == 0o040_000)
    }
}

/// A connection to an SFTP server.
#[derive(Debug)]
pub struct Sftp<S> {
    stream: S,
    next: u32,
    /// The server renames over a file, as `rename(2)` does.
    renames_over: bool,
    /// The server says how full a file system is.
    says_room: bool,
}

/// A request's fields, in the protocol's forms.
#[derive(Default)]
struct Fields(Vec<u8>);

impl Fields {
    fn word(mut self, value: u32) -> Fields {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    fn long(mut self, value: u64) -> Fields {
        self.0.extend_from_slice(&value.to_be_bytes());
        self
    }

    fn bytes(self, value: &[u8]) -> Fields {
        // No request is longer than CHUNK and a path.
        let length = u32::try_from(value.len()).unwrap_or(u32::MAX);
        let mut fields = self.word(length);
        fields.0.extend_from_slice(value);
        fields
    }

    fn text(self, value: &str) -> Fields {
        self.bytes(value.as_bytes())
    }
}

/// An answer's fields, read in turn.
struct Answer {
    kind: u8,
    body: Vec<u8>,
    at: usize,
}

impl Answer {
    fn take(&mut self, count: usize) -> Result<&[u8], Failure> {
        let end = self.at.checked_add(count).filter(|end| *end <= self.body.len());
        let end = end.ok_or_else(|| Failure::Broken("the server's answer is cut short".into()))?;
        let taken = &self.body[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn word(&mut self) -> Result<u32, Failure> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn long(&mut self) -> Result<u64, Failure> {
        Ok((u64::from(self.word()?) << 32) | u64::from(self.word()?))
    }

    fn bytes(&mut self) -> Result<&[u8], Failure> {
        let length = self.word()? as usize;
        self.take(length)
    }

    fn done(&self) -> bool {
        self.at >= self.body.len()
    }

    /// The failure this answer is, if it is not of `kind`.
    fn expect(mut self, kind: u8) -> Result<Answer, Failure> {
        if self.kind == kind {
            return Ok(self);
        }
        if self.kind != STATUS {
            return Err(Failure::Broken(format!("the server answered with packet {}", self.kind)));
        }
        let code = self.word()?;
        let said = String::from_utf8_lossy(self.bytes().unwrap_or_default());
        let said = said.chars().filter(|c| !c.is_control()).take(SAID_MAX).collect();
        Err(Failure::Refused { code, said })
    }

    /// That the answer is a status that says it is done.
    fn ok(self) -> Result<(), Failure> {
        match self.expect(HANDLE) {
            Err(Failure::Refused { code: OK, .. }) => Ok(()),
            Err(failure) => Err(failure),
            Ok(_) => Err(Failure::Broken("the server answered with a handle".into())),
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> Sftp<S> {
    /// Greets the server at the other end of `stream`.
    ///
    /// # Errors
    ///
    /// If it does not answer as an SFTP server of version 3 does.
    pub async fn start(stream: S) -> Result<Sftp<S>, Failure> {
        let mut sftp = Sftp { stream, next: 0, renames_over: false, says_room: false };
        let version = Fields::default().word(3);
        sftp.write_packet(INIT, &version.0).await?;
        let mut answer = sftp.read_packet().await?;
        if answer.kind != VERSION || answer.word()? != 3 {
            return Err(Failure::Broken("the server does not speak SFTP version 3".into()));
        }
        while !answer.done() {
            let name = answer.bytes()?.to_vec();
            answer.bytes()?;
            sftp.renames_over |= name == b"posix-rename@openssh.com";
            sftp.says_room |= name == b"statvfs@openssh.com";
        }
        Ok(sftp)
    }

    async fn write_packet(&mut self, kind: u8, fields: &[u8]) -> Result<(), Failure> {
        let length = u32::try_from(fields.len() + 1).unwrap_or(u32::MAX);
        let mut packet = Vec::with_capacity(fields.len() + 5);
        packet.extend_from_slice(&length.to_be_bytes());
        packet.push(kind);
        packet.extend_from_slice(fields);
        let sent = async {
            self.stream.write_all(&packet).await?;
            self.stream.flush().await
        };
        match tokio::time::timeout(ANSWER_TIME, sent).await {
            Ok(sent) => sent.map_err(|why| broken(&why)),
            Err(_) => Err(silent()),
        }
    }

    async fn read_packet(&mut self) -> Result<Answer, Failure> {
        let read = async {
            let length = self.stream.read_u32().await.map_err(|why| broken(&why))? as usize;
            if length == 0 || length > PACKET_MAX {
                return Err(Failure::Broken(format!("the server sent a packet of {length} bytes")));
            }
            let mut body = vec![0; length];
            self.stream.read_exact(&mut body).await.map_err(|why| broken(&why))?;
            let kind = body[0];
            Ok(Answer { kind, body, at: 1 })
        };
        tokio::time::timeout(ANSWER_TIME, read).await.unwrap_or_else(|_| Err(silent()))
    }

    /// Sends a request and gives its number.
    async fn send(&mut self, kind: u8, fields: Fields) -> Result<u32, Failure> {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        let mut all = id.to_be_bytes().to_vec();
        all.extend_from_slice(&fields.0);
        self.write_packet(kind, &all).await?;
        Ok(id)
    }

    /// Sends a request and waits for its answer. Nothing else is on its
    /// way.
    async fn ask(&mut self, kind: u8, fields: Fields) -> Result<Answer, Failure> {
        let id = self.send(kind, fields).await?;
        let mut answer = self.read_packet().await?;
        if answer.word()? != id {
            return Err(Failure::Broken("the server answered another request".into()));
        }
        Ok(answer)
    }

    async fn stat_by(&mut self, kind: u8, path: &str) -> Result<Option<Attributes>, Failure> {
        let answer = self.ask(kind, Fields::default().text(path)).await?;
        let mut answer = match answer.expect(ATTRS) {
            Ok(answer) => answer,
            Err(Failure::Refused { code: NO_SUCH_FILE, .. }) => return Ok(None),
            Err(failure) => return Err(failure),
        };
        let flags = answer.word()?;
        let size = if flags & HAS_SIZE == 0 { None } else { Some(answer.long()?) };
        if flags & HAS_OWNER != 0 {
            answer.long()?;
        }
        let mode = if flags & HAS_PERMISSIONS == 0 { None } else { Some(answer.word()?) };
        Ok(Some(Attributes { size, mode }))
    }

    /// What `path` is, or what it leads to if it is a link. None if it is
    /// not there.
    ///
    /// # Errors
    ///
    /// If the server cannot say.
    pub async fn stat(&mut self, path: &str) -> Result<Option<Attributes>, Failure> {
        self.stat_by(STAT, path).await
    }

    /// What the name `path` is, a link as itself. None if it is not there.
    ///
    /// # Errors
    ///
    /// If the server cannot say.
    pub async fn lstat(&mut self, path: &str) -> Result<Option<Attributes>, Failure> {
        self.stat_by(LSTAT, path).await
    }

    /// Makes the folder `path`.
    ///
    /// # Errors
    ///
    /// If it cannot be made, or is there.
    pub async fn mkdir(&mut self, path: &str) -> Result<(), Failure> {
        let fields = Fields::default().text(path).word(0);
        self.ask(MKDIR, fields).await?.ok()
    }

    /// Removes the empty folder `path`.
    ///
    /// # Errors
    ///
    /// If it cannot be removed.
    pub async fn rmdir(&mut self, path: &str) -> Result<(), Failure> {
        self.ask(RMDIR, Fields::default().text(path)).await?.ok()
    }

    /// Removes the file `path`.
    ///
    /// # Errors
    ///
    /// If it cannot be removed.
    pub async fn remove(&mut self, path: &str) -> Result<(), Failure> {
        self.ask(REMOVE, Fields::default().text(path)).await?.ok()
    }

    /// Gives `path` the permissions `mode`.
    ///
    /// # Errors
    ///
    /// If it cannot be done.
    pub async fn set_mode(&mut self, path: &str, mode: u32) -> Result<(), Failure> {
        let fields = Fields::default().text(path).word(HAS_PERMISSIONS).word(mode);
        self.ask(SETSTAT, fields).await?.ok()
    }

    /// Gives the file `from` the name `to`, in place of a file that has it.
    /// A server without OpenSSH's `posix-rename` removes that file first.
    ///
    /// # Errors
    ///
    /// If it cannot be done.
    pub async fn rename_over(&mut self, from: &str, to: &str) -> Result<(), Failure> {
        if self.renames_over {
            let fields = Fields::default().text("posix-rename@openssh.com").text(from).text(to);
            return self.ask(EXTENDED, fields).await?.ok();
        }
        match self.remove(to).await {
            Ok(()) | Err(Failure::Refused { code: NO_SUCH_FILE, .. }) => {}
            Err(failure) => return Err(failure),
        }
        self.ask(RENAME, Fields::default().text(from).text(to)).await?.ok()
    }

    /// How many bytes a person may still write to the file system that
    /// holds `path`, if the server says.
    ///
    /// # Errors
    ///
    /// If the server cannot be asked.
    pub async fn room(&mut self, path: &str) -> Result<Option<u64>, Failure> {
        if !self.says_room {
            return Ok(None);
        }
        let fields = Fields::default().text("statvfs@openssh.com").text(path);
        let mut answer = self.ask(EXTENDED, fields).await?.expect(EXTENDED_REPLY)?;
        // The block size, the fragment size, the blocks, the free ones, and
        // those free to a person.
        answer.long()?;
        let fragment = answer.long()?;
        answer.long()?;
        answer.long()?;
        let free = answer.long()?;
        Ok(Some(fragment.saturating_mul(free)))
    }

    async fn open(&mut self, path: &str, flags: u32) -> Result<Vec<u8>, Failure> {
        let fields = Fields::default().text(path).word(flags).word(0);
        let mut answer = self.ask(OPEN, fields).await?.expect(HANDLE)?;
        let handle = answer.bytes()?;
        if handle.len() > HANDLE_MAX {
            return Err(Failure::Broken("the server's handle is too long".into()));
        }
        Ok(handle.to_vec())
    }

    async fn close(&mut self, handle: &[u8]) -> Result<(), Failure> {
        self.ask(CLOSE, Fields::default().bytes(handle)).await?.ok()
    }

    /// The file `path`, of at most `most` bytes. None if it is larger.
    ///
    /// # Errors
    ///
    /// If it cannot be read.
    pub async fn read_file(&mut self, path: &str, most: u64) -> Result<Option<Vec<u8>>, Failure> {
        let handle = self.open(path, FOR_READING).await?;
        let mut all = Vec::new();
        let whole = loop {
            let want = u32::try_from(CHUNK).unwrap_or(u32::MAX);
            let fields = Fields::default().bytes(&handle).long(all.len() as u64).word(want);
            match self.ask(READ, fields).await?.expect(DATA) {
                Ok(mut answer) => {
                    let data = answer.bytes()?;
                    if data.is_empty() || data.len() > CHUNK {
                        return Err(Failure::Broken(
                            "the server sent data it was not asked".into(),
                        ));
                    }
                    if (all.len() + data.len()) as u64 > most {
                        break false;
                    }
                    all.extend_from_slice(data);
                }
                Err(Failure::Refused { code: END, .. }) => break true,
                Err(failure) => return Err(failure),
            }
        };
        self.close(&handle).await?;
        Ok(whole.then_some(all))
    }

    /// Writes what `from` reads to the file `path`, which it makes or
    /// empties first, and gives how many bytes that were. Writes are sent
    /// without waiting for one another's answers.
    ///
    /// # Errors
    ///
    /// If `from` cannot be read or the file written.
    pub async fn write_file(&mut self, path: &str, from: &mut dyn Read) -> Result<u64, Failure> {
        let handle = self.open(path, FOR_WRITING).await?;
        let mut chunk = vec![0; CHUNK];
        let mut offset = 0;
        let mut waiting = 0;
        loop {
            let count = from
                .read(&mut chunk)
                .map_err(|why| Failure::Broken(format!("reading what to send: {why}")))?;
            if count == 0 {
                break;
            }
            if waiting == IN_FLIGHT {
                self.written().await?;
                waiting -= 1;
            }
            let fields = Fields::default().bytes(&handle).long(offset).bytes(&chunk[..count]);
            self.send(WRITE, fields).await?;
            waiting += 1;
            offset += count as u64;
        }
        for _ in 0..waiting {
            self.written().await?;
        }
        self.close(&handle).await?;
        Ok(offset)
    }

    /// The answer to one of the writes on their way.
    async fn written(&mut self) -> Result<(), Failure> {
        let mut answer = self.read_packet().await?;
        answer.word()?;
        answer.ok()
    }
}

fn broken(why: &std::io::Error) -> Failure {
    Failure::Broken(format!("the connection broke: {why}"))
}

fn silent() -> Failure {
    Failure::Broken(format!("the server has not answered for {} s", ANSWER_TIME.as_secs()))
}
