// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A share: an SMB session, signed, encrypted if the server can, and the
//! share's tree, with the calls a filesystem makes of it.
//!
//! SMB 3.1.1 signs in by all that was said before, so nobody on the way can
//! have the two sides settle on less than both can do. For the versions
//! before it, the server is asked once more over the signed session.
//!
//! smb2 has a call for each path operation (a listing, a stat, a
//! rename); a filesystem also reads and writes at an offset through a
//! handle it keeps open, cuts a file short and asks where a link leads.
//! Those go out here as SMB2's own CREATE, READ, WRITE, FLUSH, SET_INFO,
//! IOCTL and CLOSE, through the tree's connection, which signs or
//! encrypts them as it does smb2's.
//!
//! Everything runs on a tokio runtime of one thread, which the caller's
//! thread waits on for each call, [`ANSWER_MAX`] at most. A connection
//! that was lost is made again by the next call. A call that may be made
//! twice is made once more when the connection was lost under it.

use std::ffi::OsStr;
use std::fmt;
use std::io;
use std::time::Duration;

use folder_server::{ANSWER_MAX, Known, ListingBound, is_name};
use libc::c_int;
use smb2::client::connection::{
    CLIENT_CAPABILITIES, Connection, NegotiatedParams, ReconnectPolicy,
};
use smb2::msg::close::CloseRequest;
use smb2::msg::create::{
    CreateDisposition, CreateRequest, CreateResponse, ImpersonationLevel, ShareAccess,
};
use smb2::msg::flush::FlushRequest;
use smb2::msg::ioctl::{FSCTL_VALIDATE_NEGOTIATE_INFO, IoctlRequest, IoctlResponse};
use smb2::msg::query_info::{InfoType, QueryInfoRequest, QueryInfoResponse};
use smb2::msg::read::{ReadRequest, ReadResponse, SMB2_CHANNEL_NONE};
use smb2::msg::set_info::SetInfoRequest;
use smb2::msg::write::{WriteRequest, WriteResponse};
use smb2::pack::{FileTime, Guid, Pack, ReadCursor, Unpack, WriteCursor};
use smb2::types::flags::{Capabilities, FileAccessMask, FileAttributes, SecurityMode};
use smb2::types::status::NtStatus;
use smb2::types::{Command, CreditCharge, Dialect, FileId, OplockLevel};
use smb2::{
    ClientConfig, DirectoryEntry, ErrorKind, FileInfo, FileTimes, FsInfo, RenameOptions, ShareInfo,
    SmbClient, Tree,
};
use tokio::runtime::Runtime;
use tokio::time::{Instant, timeout, timeout_at};

/// The bytes that one credit pays for (MS-SMB2 3.1.5.2), and the most one
/// READ or WRITE carries to a server without large ones.
const CREDIT: u32 = 64 * 1024;

/// After this long without an answer, a call that may not be repeated
/// first makes sure that the connection is there.
const STALE_AFTER: Duration = Duration::from_secs(10);

/// How long leaving the share may take.
const LEAVE_WITHIN: Duration = Duration::from_secs(3);

/// SET_INFO's `FileEndOfFileInformation` (MS-FSCC 2.4.14).
const FILE_END_OF_FILE_INFORMATION: u8 = 20;

/// QUERY_INFO's `FileNetworkOpenInformation` (MS-FSCC 2.4.34), and its bytes.
const FILE_NETWORK_OPEN_INFORMATION: u8 = 34;
const NETWORK_OPEN_LENGTH: u32 = 56;

/// STATUS_NOT_SAME_DEVICE, which smb2 does not name: a rename to
/// another volume of the server's.
const NOT_SAME_DEVICE: NtStatus = NtStatus(0xC000_00D4);

/// STATUS_NAME_TOO_LONG.
const NAME_TOO_LONG: NtStatus = NtStatus(0xC000_0106);

/// CREATE's option for anything but a directory.
const FILE_NON_DIRECTORY_FILE: u32 = 0x0000_0040;

/// CREATE's option that opens a link and not what it leads to.
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// The IOCTL that reads a link (MS-FSCC 2.3.29).
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;

/// The most bytes of a reparse point (MS-FSCC 2.1.2).
const REPARSE_MAX: u32 = 16 * 1024;

/// Where and as whom to connect.
pub struct Account {
    /// The server, as `host:port`.
    pub addr: String,
    /// The account's name, empty for a guest.
    pub user: String,
    /// Its password.
    pub password: String,
    /// Its domain or workgroup, which may be empty.
    pub domain: String,
}

/// Why a share or a server's list of shares could not be had.
#[derive(Debug)]
pub enum Fault {
    /// This computer could not start what talks to the server.
    Runtime(io::Error),
    /// The server did not sign the account in.
    SignIn {
        /// The server, as `host:port`.
        server: String,
        /// What smb2 says.
        error: smb2::Error,
    },
    /// The share was not connected.
    Connect {
        /// The share's name.
        share: String,
        /// What smb2 says.
        error: smb2::Error,
    },
    /// The share is a DFS namespace.
    Namespace {
        /// The share's name.
        share: String,
    },
    /// The server's shares were not listed.
    Shares {
        /// The server, as `host:port`.
        server: String,
        /// What smb2 says.
        error: smb2::Error,
    },
}

impl Fault {
    /// What kind of error it is, if it is the server's or the network's.
    #[must_use]
    pub fn kind(&self) -> Option<ErrorKind> {
        match self {
            Fault::SignIn { error, .. }
            | Fault::Connect { error, .. }
            | Fault::Shares { error, .. } => Some(error.kind()),
            Fault::Runtime(_) | Fault::Namespace { .. } => None,
        }
    }

    /// Whether the name or the password was not taken, so that another
    /// may be asked for.
    #[must_use]
    pub fn is_refused(&self) -> bool {
        matches!(self.kind(), Some(ErrorKind::AuthRequired | ErrorKind::GuestSessionRefused))
    }

    /// Whether the computer cannot be reached.
    #[must_use]
    pub fn is_lost(&self) -> bool {
        matches!(
            self.kind(),
            Some(
                ErrorKind::ConnectionLost
                    | ErrorKind::SessionExpired
                    | ErrorKind::TimedOut
                    | ErrorKind::Io
            )
        )
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Runtime(error) => write!(f, "no runtime: {error}"),
            Fault::SignIn { server, error } => write!(f, "cannot sign in to {server}: {error}"),
            Fault::Connect { share, error } => {
                write!(f, "cannot connect to the share {share}: {error}")
            }
            Fault::Namespace { share } => {
                write!(f, "{share} is a DFS namespace, which smb does not mount yet")
            }
            Fault::Shares { server, error } => {
                write!(f, "cannot list the shares of {server}: {error}")
            }
        }
    }
}

impl std::error::Error for Fault {}

/// A share, connected.
pub struct Share {
    rt: Runtime,
    client: SmbClient,
    tree: Tree,
    /// The connection's generation that `tree` was connected in.
    generation: u64,
    /// When the server last answered.
    answered: Instant,
    /// The longest a call takes.
    answer_max: Duration,
    /// [`STALE_AFTER`], which tests shorten.
    pub(crate) stale_after: Duration,
}

/// A file that is open on the share.
pub(crate) struct File {
    id: FileId,
    write: bool,
    /// The connection's generation that `id` is of.
    generation: u64,
    /// By what the file is told from another at its path.
    pub(crate) known: Known,
}

/// What the server says of an open file.
#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub(crate) size: u64,
    /// `FILE_ATTRIBUTE_` bits.
    pub(crate) attributes: u32,
    pub(crate) accessed: FileTime,
    pub(crate) modified: FileTime,
    pub(crate) changed: FileTime,
    pub(crate) created: FileTime,
}

impl Look {
    fn of(opened: &CreateResponse) -> Look {
        Look {
            size: opened.end_of_file,
            attributes: opened.file_attributes,
            accessed: opened.last_access_time,
            modified: opened.last_write_time,
            changed: opened.change_time,
            created: opened.creation_time,
        }
    }

    /// Of a `FileNetworkOpenInformation`.
    fn read(info: &[u8]) -> smb2::Result<Look> {
        let mut cursor = ReadCursor::new(info);
        let mut long = || cursor.read_u64_le();
        let [created, accessed, modified, changed] =
            [long()?, long()?, long()?, long()?].map(FileTime);
        // Between the times and the size is the room it takes.
        let (_, size) = (long()?, long()?);
        let attributes = cursor.read_u32_le()?;
        Ok(Look { size, attributes, accessed, modified, changed, created })
    }

    /// By what the file is told from another at its path.
    pub(crate) fn known(&self) -> Known {
        Known::new(Some(self.size), Some(self.modified.0), Some(self.created.0))
    }
}

/// What an error of smb2 is as an errno.
pub(crate) fn errno(err: &smb2::Error) -> c_int {
    match err.status() {
        Some(NtStatus::DIRECTORY_NOT_EMPTY) => return libc::ENOTEMPTY,
        Some(NtStatus::OBJECT_NAME_INVALID) => return libc::EINVAL,
        Some(NOT_SAME_DEVICE) => return libc::EXDEV,
        Some(NAME_TOO_LONG) => return libc::ENAMETOOLONG,
        Some(NtStatus::DELETE_PENDING) => return libc::ENOENT,
        Some(NtStatus::CANNOT_DELETE) => return libc::EACCES,
        Some(NtStatus::FILE_CLOSED) => return libc::ESTALE,
        _ => {}
    }
    match err.kind() {
        ErrorKind::NotFound => libc::ENOENT,
        ErrorKind::AlreadyExists => libc::EEXIST,
        ErrorKind::AccessDenied | ErrorKind::AuthRequired => libc::EACCES,
        ErrorKind::SharingViolation => libc::EBUSY,
        ErrorKind::IsADirectory => libc::EISDIR,
        ErrorKind::NotADirectory => libc::ENOTDIR,
        ErrorKind::DiskFull => libc::ENOSPC,
        ErrorKind::ConnectionLost | ErrorKind::SessionExpired => libc::ENOTCONN,
        ErrorKind::TimedOut => libc::ETIMEDOUT,
        ErrorKind::InvalidName => libc::EINVAL,
        ErrorKind::TooLarge => libc::EFBIG,
        _ => libc::EIO,
    }
}

/// Whether the connection, or its session, was lost under a call.
fn is_lost(err: &smb2::Error) -> bool {
    matches!(err.kind(), ErrorKind::ConnectionLost | ErrorKind::SessionExpired)
}

/// A file that is no longer at its path.
fn gone() -> smb2::Error {
    smb2::Error::Protocol { status: NtStatus::FILE_CLOSED, command: Command::Create }
}

/// Waits for `call` until `until` at most.
fn until<T>(
    rt: &Runtime,
    until: Instant,
    call: impl Future<Output = smb2::Result<T>>,
) -> smb2::Result<T> {
    rt.block_on(async { timeout_at(until, call).await }).unwrap_or(Err(smb2::Error::Timeout))
}

/// Waits for one answer, `answer_max` at most.
async fn answer<T>(
    answer_max: Duration,
    call: impl Future<Output = smb2::Result<T>>,
) -> smb2::Result<T> {
    timeout(answer_max, call).await.unwrap_or(Err(smb2::Error::Timeout))
}

/// [`until`] for a call on `conn`, which is dead after one that took too
/// long: what it may still answer is nobody's.
fn within<T>(
    rt: &Runtime,
    conn: &Connection,
    deadline: Instant,
    call: impl Future<Output = smb2::Result<T>>,
) -> smb2::Result<T> {
    let done = until(rt, deadline, call);
    if matches!(done, Err(smb2::Error::Timeout)) {
        conn.mark_dead();
    }
    done
}

/// Signs in to the server `account` names.
fn sign_in(
    account: &Account,
    answer_max: Duration,
    deadline: Instant,
) -> Result<(Runtime, SmbClient), Fault> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(Fault::Runtime)?;
    let config = ClientConfig {
        addr: account.addr.clone(),
        timeout: Duration::from_secs(10),
        response_timeout: Some(answer_max),
        username: account.user.clone(),
        password: account.password.clone(),
        domain: account.domain.clone(),
        // A share that comes back after a server restarts or the network
        // drops is used again, as Linux's cifs does.
        auto_reconnect: true,
        // A path is the share's own: a DFS link is not followed off it.
        dfs_enabled: false,
        encryption: true,
        ..ClientConfig::default()
    };
    let client = until(&rt, deadline, SmbClient::connect(config))
        .map_err(|error| Fault::SignIn { server: account.addr.clone(), error })?;
    client.set_reconnect_policy(ReconnectPolicy {
        max_attempts: 2,
        initial_backoff: Duration::from_millis(500),
        max_backoff: Duration::from_millis(500),
        total_budget: Duration::from_secs(10),
        failure_cooldown: Duration::from_secs(1),
    });
    Ok((rt, client))
}

/// The server's shares of files, by name, without its administrative
/// ones (`C$`, `ADMIN$`), which smb2 leaves out. It takes `within` at most.
///
/// # Errors
///
/// When the sign-in or the listing fails.
pub fn shares(account: &Account, within: Duration) -> Result<Vec<ShareInfo>, Fault> {
    let deadline = Instant::now() + within;
    let (rt, mut client) = sign_in(account, ANSWER_MAX, deadline)?;
    let mut shares = until(&rt, deadline, client.list_shares())
        .map_err(|error| Fault::Shares { server: account.addr.clone(), error })?;
    shares.sort_by_key(|share| share.name.to_lowercase());
    Ok(shares)
}

impl Share {
    /// Signs in and connects to the share `name`, `within` that time.
    ///
    /// # Errors
    ///
    /// When the sign-in or the connection fails, or the share is a DFS
    /// namespace.
    pub fn connect(account: &Account, name: &str, within: Duration) -> Result<Share, Fault> {
        Share::connect_and_wait(account, name, within, ANSWER_MAX)
    }

    /// [`Share::connect`], with calls that take `answer_max` at most.
    pub(crate) fn connect_and_wait(
        account: &Account,
        name: &str,
        within: Duration,
        answer_max: Duration,
    ) -> Result<Share, Fault> {
        let deadline = Instant::now() + within;
        let (rt, mut client) = sign_in(account, answer_max, deadline)?;
        let connected = until(&rt, deadline, async {
            let tree = client.connect_share(name).await?;
            agreed(&client, &tree).await?;
            Ok(tree)
        });
        let tree = connected.map_err(|error| Fault::Connect { share: name.to_string(), error })?;
        if tree.is_dfs {
            return Err(Fault::Namespace { share: name.to_string() });
        }
        let generation = client.connection().generation();
        let answered = Instant::now();
        let stale_after = STALE_AFTER;
        Ok(Share { rt, client, tree, generation, answered, answer_max, stale_after })
    }

    /// The version spoken with the server: `SMB 3.1.1`.
    #[must_use]
    pub fn protocol(&self) -> String {
        match self.client.params() {
            Some(params) => params.dialect.to_string(),
            None => "SMB".into(),
        }
    }

    /// Whether all that is sent for this share is encrypted. It is signed in
    /// any case, but for a guest's.
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.client.connection().should_encrypt() || self.tree.encrypt_data
    }

    /// Whether the server took the account for a guest, as one that is named
    /// so: nothing is signed then, and no password was looked at.
    #[must_use]
    pub fn is_guest(&self) -> bool {
        !self.client.session().should_sign
    }

    fn deadline(&self) -> Instant {
        Instant::now() + self.answer_max
    }

    /// The connection, made again if it was lost, with the share's tree
    /// connected on it.
    fn ready(&mut self, deadline: Instant) -> smb2::Result<Connection> {
        let conn = self.client.connection().clone();
        if conn.is_disconnected() {
            within(&self.rt, &conn, deadline, conn.reconnect_if_needed())?;
        }
        if conn.generation() != self.generation {
            let name = self.tree.share_name.clone();
            self.tree = within(&self.rt, &conn, deadline, async {
                let tree = self.client.connect_share(&name).await?;
                agreed(&self.client, &tree).await?;
                Ok(tree)
            })?;
            self.generation = conn.generation();
        }
        Ok(conn)
    }

    /// Makes `call` on the share. It ends by `limit`; a call without one
    /// limits each of its answers itself.
    fn once<T>(
        &mut self,
        limit: Option<Instant>,
        call: &impl AsyncFn(&mut Connection, &Tree) -> smb2::Result<T>,
    ) -> smb2::Result<T> {
        let mut conn = self.ready(limit.unwrap_or_else(|| self.deadline()))?;
        let watched = conn.clone();
        let done = match limit {
            Some(deadline) => within(&self.rt, &watched, deadline, call(&mut conn, &self.tree)),
            None => self.rt.block_on(call(&mut conn, &self.tree)),
        };
        if matches!(done, Ok(_) | Err(smb2::Error::Protocol { .. })) {
            self.answered = Instant::now();
        }
        // A session that expired leaves its connection standing, and so
        // does an answer that did not come.
        if done.as_ref().is_err_and(|err| is_lost(err) || matches!(err, smb2::Error::Timeout)) {
            watched.mark_dead();
        }
        done
    }

    /// [`Share::once`], and once more if the connection was lost: only for
    /// what may be done twice.
    fn twice<T>(
        &mut self,
        limit: Option<Instant>,
        call: &impl AsyncFn(&mut Connection, &Tree) -> smb2::Result<T>,
    ) -> smb2::Result<T> {
        let deadline = limit.unwrap_or_else(|| self.deadline());
        match self.once(limit, call) {
            Err(err) if is_lost(&err) && Instant::now() < deadline => self.once(limit, call),
            done => done,
        }
    }

    /// Makes a call that may not be repeated. Nothing runs between calls,
    /// so nothing noticed a connection that died meanwhile: after a while
    /// without an answer, a stat of the share's top finds that out first.
    fn single<T>(
        &mut self,
        call: &impl AsyncFn(&mut Connection, &Tree) -> smb2::Result<T>,
    ) -> smb2::Result<T> {
        let deadline = self.deadline();
        if self.answered.elapsed() >= self.stale_after {
            self.twice(Some(deadline), &async |conn, tree| tree.stat(conn, "").await)?;
        }
        self.once(Some(deadline), call)
    }

    /// What `path` is.
    ///
    /// # Errors
    ///
    /// When the server has nothing there, refuses or does not answer.
    pub fn stat(&mut self, path: &str) -> smb2::Result<FileInfo> {
        let deadline = self.deadline();
        self.twice(Some(deadline), &async |conn, tree| tree.stat(conn, path).await)
    }

    /// What is in the folder `path`, without `.` and `..`.
    ///
    /// # Errors
    ///
    /// When the server refuses, does not answer, or has no end of names.
    pub fn list(&mut self, path: &str) -> smb2::Result<Vec<DirectoryEntry>> {
        // A large folder is many answers, so the time limit is on each and
        // not on all. It is kept here: smb2 waits several times as long for
        // a server that answered of late.
        let answer_max = self.answer_max;
        self.twice(None, &async |conn, tree| {
            let opened = tree.open_directory_reader(conn.clone(), path);
            let mut reader = answer(answer_max, opened).await?;
            let mut entries = Vec::new();
            let mut said = ListingBound::default();
            while let Some(batch) = answer(answer_max, reader.next_batch()).await? {
                said.add(batch.len(), batch.iter().map(|entry| entry.name.len()).sum())
                    .map_err(|_| smb2::Error::InvalidData { message: "no end of names".into() })?;
                entries.extend(batch.into_iter().filter(|e| is_name(OsStr::new(&e.name))));
            }
            Ok(entries)
        })
    }

    pub(crate) fn make_directory(&mut self, path: &str) -> smb2::Result<()> {
        self.single(&async |conn, tree| tree.create_directory(conn, path).await)
    }

    pub(crate) fn remove_file(&mut self, path: &str) -> smb2::Result<()> {
        self.single(&async |conn, tree| tree.delete_file(conn, path).await)
    }

    pub(crate) fn remove_directory(&mut self, path: &str) -> smb2::Result<()> {
        self.single(&async |conn, tree| tree.delete_directory(conn, path).await)
    }

    /// Removes a link and leaves what it leads to.
    pub(crate) fn remove_link(&mut self, path: &str) -> smb2::Result<()> {
        self.single(&async |conn, tree| tree.delete_link(conn, path).await)
    }

    pub(crate) fn rename(&mut self, from: &str, to: &str, replace: bool) -> smb2::Result<()> {
        let options = RenameOptions::new().replace_if_exists(replace);
        self.single(&async |conn, tree| tree.rename_with(conn, from, to, options).await)
    }

    /// Sets the times and attributes `times` names.
    pub(crate) fn set_times(&mut self, path: &str, times: FileTimes) -> smb2::Result<()> {
        let deadline = self.deadline();
        self.twice(Some(deadline), &async |conn, tree| tree.set_times(conn, path, times).await)
    }

    /// The share's size and free space.
    pub(crate) fn space(&mut self) -> smb2::Result<FsInfo> {
        let deadline = self.deadline();
        self.twice(Some(deadline), &async |conn, tree| tree.fs_info(conn).await)
    }

    /// The reparse point at `path`, which says where a link leads.
    pub(crate) fn reparse_point(&mut self, path: &str) -> smb2::Result<Vec<u8>> {
        let deadline = self.deadline();
        self.twice(Some(deadline), &async |conn, tree| {
            let asked = Create {
                access: FileAccessMask::FILE_READ_ATTRIBUTES | FileAccessMask::SYNCHRONIZE,
                disposition: CreateDisposition::FileOpen,
                options: FILE_OPEN_REPARSE_POINT,
                attributes: FileAttributes::NORMAL,
            };
            let file_id = create(conn, tree, path, asked).await?.file_id;
            let ioctl = IoctlRequest {
                ctl_code: FSCTL_GET_REPARSE_POINT,
                file_id,
                max_input_response: 0,
                max_output_response: REPARSE_MAX,
                flags: 1, // SMB2_0_IOCTL_IS_FSCTL
                input_data: Vec::new(),
            };
            let read = request(conn, tree, Command::Ioctl, &ioctl, CreditCharge(1)).await;
            // The answer is what was asked for, whatever the close says.
            let _ = close(conn, tree, file_id).await;
            Ok(IoctlResponse::unpack(&mut ReadCursor::new(&read?))?.output_data)
        })
    }

    /// Opens the file `path`, to read and to write if `write`, made if
    /// `disposition` says, and marked read-only if made and `read_only`,
    /// as Linux's cifs makes a file whose mode has no write bits: this
    /// handle writes it still. The server says what the file is.
    pub(crate) fn open(
        &mut self,
        path: &str,
        write: bool,
        disposition: CreateDisposition,
        read_only: bool,
    ) -> smb2::Result<(File, Look)> {
        let asked = Create::file(write, disposition, read_only);
        let call = async |conn: &mut Connection, tree: &Tree| create(conn, tree, path, asked).await;
        let opened = if disposition == CreateDisposition::FileOpen {
            let deadline = self.deadline();
            self.twice(Some(deadline), &call)?
        } else {
            self.single(&call)?
        };
        let (id, look) = (opened.file_id, Look::of(&opened));
        Ok((File { id, write, generation: self.generation, known: look.known() }, look))
    }

    /// Makes `call` on `file`. On a new session it is opened again first,
    /// at `path`, if it is still what is there.
    fn on_file<T>(
        &mut self,
        file: &mut File,
        path: Option<&str>,
        call: &impl AsyncFn(&mut Connection, &Tree, FileId) -> smb2::Result<T>,
    ) -> smb2::Result<T> {
        let deadline = self.deadline();
        match self.on_file_once(deadline, file, path, call) {
            Err(err) if is_lost(&err) && Instant::now() < deadline => {
                self.on_file_once(deadline, file, path, call)
            }
            done => done,
        }
    }

    fn on_file_once<T>(
        &mut self,
        deadline: Instant,
        file: &mut File,
        path: Option<&str>,
        call: &impl AsyncFn(&mut Connection, &Tree, FileId) -> smb2::Result<T>,
    ) -> smb2::Result<T> {
        if self.ready(deadline)?.generation() != file.generation {
            let path = path.ok_or_else(gone)?;
            let asked = Create::file(file.write, CreateDisposition::FileOpen, false);
            let opened = self
                .once(Some(deadline), &async |conn, tree| create(conn, tree, path, asked).await);
            let opened = opened.map_err(|err| match err.kind() {
                ErrorKind::NotFound => gone(),
                _ => err,
            })?;
            let id = opened.file_id;
            if file.known.is_again(&Look::of(&opened).known()).is_err() {
                // That another file is there is the error to tell.
                let _ = self.once(Some(deadline), &async |conn, tree| close(conn, tree, id).await);
                return Err(gone());
            }
            (file.id, file.generation) = (id, self.generation);
        }
        let id = file.id;
        self.once(Some(deadline), &async |conn, tree| call(conn, tree, id).await)
    }

    /// What `file` is.
    pub(crate) fn look(&mut self, file: &mut File, path: Option<&str>) -> smb2::Result<Look> {
        self.on_file(file, path, &async |conn, tree, file_id| {
            let query = QueryInfoRequest {
                info_type: InfoType::File,
                file_info_class: FILE_NETWORK_OPEN_INFORMATION,
                output_buffer_length: NETWORK_OPEN_LENGTH,
                additional_information: 0,
                flags: 0,
                file_id,
                input_buffer: vec![],
            };
            let body = request(conn, tree, Command::QueryInfo, &query, CreditCharge(1)).await?;
            Look::read(&QueryInfoResponse::unpack(&mut ReadCursor::new(&body))?.output_buffer)
        })
    }

    /// Reads `len` bytes of `file` at `offset`: fewer only at its end.
    pub(crate) fn read(
        &mut self,
        file: &mut File,
        path: Option<&str>,
        offset: u64,
        len: u32,
    ) -> smb2::Result<Vec<u8>> {
        self.on_file(file, path, &async |conn, tree, id| {
            let mut data = Vec::new();
            while data.len() < len as usize {
                let most = piece(conn, |params| params.max_read_size);
                let want = most.min(len - data.len() as u32);
                let at = offset.saturating_add(data.len() as u64);
                let got = read_piece(conn, tree, id, at, want).await?;
                data.extend_from_slice(&got);
                if got.len() < want as usize {
                    break;
                }
            }
            Ok(data)
        })
    }

    /// Writes `data` to `file` at `offset`: how much of it was written.
    pub(crate) fn write(
        &mut self,
        file: &mut File,
        path: Option<&str>,
        offset: u64,
        data: &[u8],
    ) -> smb2::Result<u32> {
        self.on_file(file, path, &async |conn, tree, id| {
            let mut done = 0;
            while done < data.len() {
                let most = piece(conn, |params| params.max_write_size);
                let rest = &data[done..];
                let part = &rest[..rest.len().min(most as usize)];
                let at = offset.saturating_add(done as u64);
                match write_piece(conn, tree, id, at, part).await {
                    Ok(0) if done == 0 => {
                        let message = "nothing of a write was written".into();
                        return Err(smb2::Error::InvalidData { message });
                    }
                    Ok(0) => break,
                    Ok(n) => done += n,
                    Err(err) if done == 0 => return Err(err),
                    // What is written is told; the next write hears why.
                    Err(_) => break,
                }
            }
            // folder-server writes 1 MiB at most at once.
            Ok(u32::try_from(done).unwrap_or(u32::MAX))
        })
    }

    /// Makes `file` `size` bytes long, cutting it short or adding zeros.
    pub(crate) fn set_size(
        &mut self,
        file: &mut File,
        path: Option<&str>,
        size: u64,
    ) -> smb2::Result<()> {
        self.on_file(file, path, &async |conn, tree, file_id| {
            let set = SetInfoRequest {
                info_type: InfoType::File,
                file_info_class: FILE_END_OF_FILE_INFORMATION,
                additional_information: 0,
                file_id,
                buffer: size.to_le_bytes().to_vec(),
            };
            request(conn, tree, Command::SetInfo, &set, CreditCharge(1)).await.map(drop)
        })
    }

    /// Asks the server to write what it holds of `file` to its disk.
    pub(crate) fn flush(&mut self, file: &mut File, path: Option<&str>) -> smb2::Result<()> {
        self.on_file(file, path, &async |conn, tree, file_id| {
            let flush = FlushRequest { file_id };
            request(conn, tree, Command::Flush, &flush, CreditCharge(1)).await.map(drop)
        })
    }

    /// Closes `file`.
    pub(crate) fn close(&mut self, file: &File) -> smb2::Result<()> {
        let deadline = self.deadline();
        self.close_by(deadline, file)
    }

    fn close_by(&mut self, deadline: Instant, file: &File) -> smb2::Result<()> {
        let conn = self.client.connection().clone();
        // The server let go of it with its session.
        if conn.is_disconnected() || conn.generation() != file.generation {
            return Ok(());
        }
        within(&self.rt, &conn, deadline, close(&conn, &self.tree, file.id))
    }

    /// Closes `files` and leaves the share; the session ends when the
    /// share is dropped, with its connection. A server that is gone holds
    /// this up for a few seconds at most.
    pub(crate) fn leave(&mut self, files: impl IntoIterator<Item = File>) {
        let deadline = Instant::now() + self.answer_max.min(LEAVE_WITHIN);
        for file in files {
            // Nobody is left to tell.
            let _ = self.close_by(deadline, &file);
        }
        let mut conn = self.client.connection().clone();
        if !conn.is_disconnected() && conn.generation() == self.generation {
            let watched = conn.clone();
            let _ = within(&self.rt, &watched, deadline, self.tree.disconnect(&mut conn));
        }
    }

    /// Leaves the share.
    pub fn disconnect(&mut self) {
        self.leave([]);
    }
}

/// What a CREATE asks.
#[derive(Clone, Copy)]
struct Create {
    access: u32,
    disposition: CreateDisposition,
    options: u32,
    attributes: u32,
}

impl Create {
    /// What opens a file, to read and to write if `write`.
    fn file(write: bool, disposition: CreateDisposition, read_only: bool) -> Create {
        let mut access = FileAccessMask::FILE_READ_DATA
            | FileAccessMask::FILE_READ_ATTRIBUTES
            | FileAccessMask::SYNCHRONIZE;
        if write {
            access |= FileAccessMask::FILE_WRITE_DATA | FileAccessMask::FILE_WRITE_ATTRIBUTES;
        }
        let attributes = if read_only { FileAttributes::READONLY } else { FileAttributes::NORMAL };
        Create { access, disposition, options: FILE_NON_DIRECTORY_FILE, attributes }
    }
}

/// Sends a request on `tree`: the answer's body, or the error its status
/// makes.
async fn request(
    conn: &Connection,
    tree: &Tree,
    command: Command,
    body: &dyn Pack,
    charge: CreditCharge,
) -> smb2::Result<Vec<u8>> {
    let frame = conn.execute_with_credits(command, body, Some(tree.tree_id), charge).await?;
    if frame.header.status != NtStatus::SUCCESS {
        return Err(smb2::Error::Protocol { status: frame.header.status, command });
    }
    Ok(frame.body)
}

/// Makes sure that the version and the capabilities agreed on are those that
/// the server chose of what this side offered (MS-SMB2 3.2.5.5).
///
/// # Errors
///
/// When somebody on the way changed them, or the server does not answer.
async fn agreed(client: &SmbClient, tree: &Tree) -> smb2::Result<()> {
    let conn = client.connection();
    let Some(params) = conn.params() else { return Ok(()) };
    // A guest's session has no key by which an answer could be believed.
    if params.dialect == Dialect::Smb3_1_1 || !client.session().should_sign {
        return Ok(());
    }
    let mut asked = WriteCursor::new();
    asked.write_u32_le(CLIENT_CAPABILITIES);
    conn.client_guid().pack(&mut asked);
    asked.write_u16_le(SecurityMode::SIGNING_ENABLED);
    asked.write_u16_le(Dialect::ALL.len() as u16);
    Dialect::ALL.iter().for_each(|&dialect| asked.write_u16_le(dialect.into()));
    let ioctl = IoctlRequest {
        ctl_code: FSCTL_VALIDATE_NEGOTIATE_INFO,
        file_id: FileId { persistent: u64::MAX, volatile: u64::MAX },
        max_input_response: 0,
        max_output_response: 24,
        flags: 1, // SMB2_0_IOCTL_IS_FSCTL
        input_data: asked.into_inner(),
    };
    let body = match request(conn, tree, Command::Ioctl, &ioctl, CreditCharge(1)).await {
        Ok(body) => body,
        // One that does not know the question says so, signed like every
        // answer.
        Err(smb2::Error::Protocol { status, .. }) if status != NtStatus::ACCESS_DENIED => {
            return Ok(());
        }
        Err(err) => return Err(err),
    };
    let answer = IoctlResponse::unpack(&mut ReadCursor::new(&body))?.output_data;
    let mut answer = ReadCursor::new(&answer);
    let (capabilities, guid) = (answer.read_u32_le()?, Guid::unpack(&mut answer)?);
    let (mode, dialect) = (answer.read_u16_le()?, answer.read_u16_le()?);
    let requires_signing = mode & SecurityMode::SIGNING_REQUIRED != 0;
    let is_same = capabilities == params.capabilities.0
        && guid == params.server_guid
        && requires_signing == params.signing_required
        && dialect == u16::from(params.dialect);
    if is_same {
        return Ok(());
    }
    conn.mark_dead();
    let message = "what the server agreed to was changed on the way".into();
    Err(smb2::Error::InvalidData { message })
}

/// Opens `path`, whose characters that SMB2 forbids in names are mapped
/// as macOS maps them (smb2's `encode_path`).
async fn create(
    conn: &Connection,
    tree: &Tree,
    path: &str,
    asked: Create,
) -> smb2::Result<CreateResponse> {
    let create = CreateRequest {
        requested_oplock_level: OplockLevel::None,
        impersonation_level: ImpersonationLevel::Impersonation,
        desired_access: FileAccessMask::new(asked.access),
        file_attributes: asked.attributes,
        share_access: ShareAccess(
            ShareAccess::FILE_SHARE_READ
                | ShareAccess::FILE_SHARE_WRITE
                | ShareAccess::FILE_SHARE_DELETE,
        ),
        create_disposition: asked.disposition,
        create_options: asked.options,
        name: smb2::encode_path(path),
        create_contexts: vec![],
    };
    let body = request(conn, tree, Command::Create, &create, CreditCharge(1)).await?;
    CreateResponse::unpack(&mut ReadCursor::new(&body))
}

async fn close(conn: &Connection, tree: &Tree, file_id: FileId) -> smb2::Result<()> {
    let close = CloseRequest { flags: 0, file_id };
    request(conn, tree, Command::Close, &close, CreditCharge(1)).await.map(drop)
}

/// The most bytes the next READ or WRITE may carry: what the server takes
/// (`most`), and no more than the credits at hand pay for.
fn piece(conn: &Connection, most: impl FnOnce(&NegotiatedParams) -> u32) -> u32 {
    let Some(params) = conn.params() else { return CREDIT };
    let paid = if params.capabilities.contains(Capabilities::LARGE_MTU) {
        u32::from(conn.credits().max(1)).saturating_mul(CREDIT)
    } else {
        CREDIT
    };
    most(&params).clamp(1, paid)
}

/// One credit for each [`CREDIT`] bytes begun. `len` is a [`piece`], which
/// is at most `u16::MAX` of them.
fn charge(len: u32) -> CreditCharge {
    CreditCharge(u16::try_from(len.div_ceil(CREDIT).max(1)).unwrap_or(u16::MAX))
}

/// One READ: nothing at the file's end.
async fn read_piece(
    conn: &Connection,
    tree: &Tree,
    file_id: FileId,
    offset: u64,
    length: u32,
) -> smb2::Result<Vec<u8>> {
    let read = ReadRequest {
        padding: 0x50,
        flags: 0,
        length,
        offset,
        file_id,
        minimum_count: 0,
        channel: SMB2_CHANNEL_NONE,
        remaining_bytes: 0,
        read_channel_info: vec![],
    };
    match request(conn, tree, Command::Read, &read, charge(length)).await {
        Ok(body) => {
            let mut data = ReadResponse::unpack(&mut ReadCursor::new(&body))?.data;
            data.truncate(length as usize);
            Ok(data)
        }
        Err(err) if err.status() == Some(NtStatus::END_OF_FILE) => Ok(Vec::new()),
        Err(err) => Err(err),
    }
}

/// One WRITE of `data`, a [`piece`]: how much of it was written.
async fn write_piece(
    conn: &Connection,
    tree: &Tree,
    file_id: FileId,
    offset: u64,
    data: &[u8],
) -> smb2::Result<usize> {
    let write = WriteRequest {
        data_offset: 0x70,
        offset,
        file_id,
        channel: 0,
        remaining_bytes: 0,
        write_channel_info_offset: 0,
        write_channel_info_length: 0,
        flags: 0,
        data: data.to_vec(),
    };
    let length = u32::try_from(data.len()).unwrap_or(u32::MAX);
    let body = request(conn, tree, Command::Write, &write, charge(length)).await?;
    let count = WriteResponse::unpack(&mut ReadCursor::new(&body))?.count;
    Ok(data.len().min(count as usize))
}
