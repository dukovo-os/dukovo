// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One process for the app: the launch that finds it running hands over
//! its request and ends.
//!
//! Two files in a folder of the person's own say which process is the app.
//! `ID.lock` is locked by the app for as long as it lives, whatever it
//! ends by, so there is never a second process at the same stored files.
//! `ID.sock` is the socket it listens on; [`file_name`] says what stands
//! for an ID too long for a socket's path. For an app in a bundle the
//! folder is in the sandbox's own `/tmp`, where no other app reaches it,
//! and in any case the app takes requests only of its own user; the kernel
//! names who asks.
//!
//! The service that AI clients use the app through, actionsd(8), comes to
//! the same socket: bundled(8) brings its connection as root, and that is
//! how the app tells it from a launch. `actions/link.rs` speaks with it. A
//! program of the system has its socket where the person's other programs
//! can put one, so there root only [knocks](Service::Fetched), and the app
//! makes the connection itself, so that bundled sees who it is.
//!
//! A launch tries both in turn until one answers. It gets the lock, and is
//! the app; or it connects, sends its request and waits for the word that
//! the app's UI thread took it, which is the point at which it may end. An
//! app that quits while a launch waits closes the connection without that
//! word: the launch then gets the lock as soon as the app has written what
//! it had to write.
//!
//! When a launch does nothing for half a minute and fails, the process
//! that holds the lock lives and does not turn its loop: look for what
//! blocks its UI thread.

use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use dukui_platform::Waker;
use sysapi::deadline::Deadline;
use sysapi::fs::{Lock, lock};
use sysapi::net::{FDS_MAX, peer_user};

use super::Request;
use crate::log;
use crate::opened::Opened;
use crate::stored::disk::digest;
use crate::{FileRef, Origin};

/// How long a launch waits for the app that runs: longer than an app that
/// quits takes for its last writes.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

/// How long a launch waits between its tries.
const BETWEEN: Duration = Duration::from_millis(20);

/// How long the app waits for a whole request. A launch has all of it
/// before it connects.
const REQUEST_WITHIN: Duration = Duration::from_secs(2);

/// The most bytes a request has, which is more than the kernel lets a
/// command line have.
const REQUEST_MOST: u64 = 4 << 20;

/// The longest ID that names its own files: with the folder's path before
/// it, within the 107 bytes a socket's path may have.
const ID_MOST: usize = 64;

/// Where bundled(8) listens.
const BUNDLED: &str = "/system/live/bundled/socket";

/// What a request begins and ends with. An app that was updated while it
/// ran may be sent another version's, which it leaves unanswered.
const BEGINS: &[u8] = b"dukui launch 1";
const ENDS: &[u8] = b"end";

/// The word that the app took a request.
const TAKEN: u8 = b'1';

/// How long bundled may take to say that it hands on the connection that
/// the app made for the service.
const FETCHED_WITHIN: Duration = Duration::from_secs(5);

/// The longest line in which it does.
const LINE_MOST: usize = 1024;

/// How the service's connection comes to the app.
#[derive(Clone, Debug)]
pub(crate) enum Service {
    /// bundled brings it, as to an app in a bundle: nothing but the app
    /// reaches the socket in its sandbox.
    Brought,
    /// The app makes it, to bundled's socket at this path, each time root
    /// connects: as a program of the system does.
    Fetched(PathBuf),
}

impl Service {
    /// How it comes to an app that is `in_bundle` or not.
    pub(crate) fn of(in_bundle: bool) -> Service {
        if in_bundle { Service::Brought } else { Service::Fetched(BUNDLED.into()) }
    }

    /// The service's connection to the app `id`, for which root made
    /// `connection`.
    pub(super) fn comes(&self, connection: UnixStream, id: &str) -> io::Result<UnixStream> {
        let Service::Fetched(bundled) = self else { return Ok(connection) };
        let stream = UnixStream::connect(bundled)?;
        let mut to_bundled = Deadline::new(&stream, FETCHED_WITHIN)?;
        to_bundled.write_all(format!("takes-calls\t{id}\n").as_bytes())?;
        // A byte at a time: after the line comes what the service says.
        let (mut line, mut byte) = (Vec::new(), [0]);
        while byte != *b"\n" && line.len() < LINE_MOST {
            to_bundled.read_exact(&mut byte)?;
            line.push(byte[0]);
        }
        if line.starts_with(b"ok ") && line.ends_with(b"\n") {
            return Ok(stream);
        }
        let why = String::from_utf8_lossy(&line).trim_end().escape_debug().to_string();
        Err(io::Error::new(ErrorKind::PermissionDenied, why))
    }
}

/// Whether this process is the app.
#[derive(Debug)]
pub(crate) enum Joined {
    /// It is, and serves the launches after it.
    App(Serving),
    /// The app ran already and took the request.
    HandedOver,
}

/// What makes this process the app, for as long as it is kept.
#[derive(Debug)]
pub(crate) struct Serving {
    inbox: Arc<Inbox>,
    socket: PathBuf,
    _lock: File,
}

/// What came to the socket and the UI thread has yet to take, and what
/// wakes it.
#[derive(Debug, Default)]
struct Inbox(Mutex<Came>);

#[derive(Debug, Default)]
struct Came {
    launches: Vec<HandedOver>,
    /// The connection of the service that AI clients use the app through,
    /// the last one it made.
    service: Option<UnixStream>,
    waker: Option<Waker>,
}

/// Whose a connection to the app's socket is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    /// Another launch of the app.
    Launch,
    /// The service's, actionsd(8), which bundled(8) brings as root.
    Service,
}

/// A connection, once it is known whose it is.
enum Heard {
    Launch(Box<HandedOver>),
    Service(UnixStream),
}

/// The request of a launch, which waits for the word that it was taken.
#[derive(Debug)]
pub(crate) struct HandedOver {
    pub(crate) request: Request,
    launch: UnixStream,
}

impl HandedOver {
    /// Lets the launch end: what it asked for is done here.
    pub(crate) fn taken(mut self) -> Request {
        // A launch that was ended meanwhile wants no answer.
        let _ = self.launch.write_all(&[TAKEN]);
        self.request
    }
}

/// A launch that ends when this goes: with the windows it opened, or with
/// the app, however that ends.
#[derive(Debug)]
pub(crate) struct Waiting(#[expect(dead_code, reason = "its end is what tells")] UnixStream);

impl HandedOver {
    /// Tells the launch that its request was taken, and has it wait until
    /// what this gives goes.
    pub(crate) fn taken_and_waits(mut self) -> Waiting {
        let _ = self.launch.write_all(&[TAKEN]);
        Waiting(self.launch)
    }
}

impl Inbox {
    fn locked(&self) -> MutexGuard<'_, Came> {
        // Every change under the lock leaves it whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Serving {
    /// Has `waker` wake the app's loop for each request, those that came
    /// before too.
    pub(crate) fn wake_with(&self, waker: Waker) {
        waker.wake();
        self.inbox.locked().waker = Some(waker);
    }

    /// The requests that came since the last call, in order.
    pub(crate) fn take(&self) -> Vec<HandedOver> {
        std::mem::take(&mut self.inbox.locked().launches)
    }

    /// The service's connection, if it made one since the last call: it
    /// takes the place of any before it.
    pub(crate) fn take_service(&self) -> Option<UnixStream> {
        self.inbox.locked().service.take()
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        // While the lock is held still: the socket is this process's.
        let _ = fs::remove_file(&self.socket);
    }
}

/// The folder of the locks and sockets, made if it is not there; none
/// where the session gives programs no folder for such.
///
/// # Errors
///
/// When it cannot be made, or others than the person may write in it.
pub(crate) fn folder() -> io::Result<Option<PathBuf>> {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        return Ok(None);
    };
    if !runtime.is_absolute() {
        return Ok(None);
    }
    let folder = runtime.join("dukui");
    own_folder(&folder)?;
    Ok(Some(folder))
}

/// Makes `folder`, which only the person may use, or checks that it is
/// that.
pub(super) fn own_folder(folder: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let is = fs::symlink_metadata(folder)?;
    if is.is_dir() && is.uid() == sysapi::process::euid() && is.mode() & 0o022 == 0 {
        return Ok(());
    }
    let why = format!("{} is not a folder that only you can write in", folder.display());
    Err(io::Error::new(ErrorKind::PermissionDenied, why))
}

/// What the lock and the socket of the app `id` are called, before `.lock`
/// and `.sock`: its ID, or for one longer than [`ID_MOST`] bytes the first
/// 32 hexadecimal digits of its SHA-256.
pub(super) fn file_name(id: &str) -> String {
    if id.len() <= ID_MOST {
        return id.to_owned();
    }
    digest(id.as_bytes())[..32].to_owned()
}

/// Makes this process the app `id`, or has the one that is take `request`,
/// whichever comes first within `patience`. The app's files are in
/// `folder`, and AI clients' calls come as `service` says.
///
/// # Errors
///
/// When the lock's file cannot be made, and `TimedOut` when the app that
/// runs does not answer, with what the last try failed with.
pub(crate) fn join(
    folder: &Path,
    id: &str,
    request: &Request,
    service: &Service,
    patience: Duration,
) -> io::Result<Joined> {
    let until = Instant::now() + patience;
    let name = file_name(id);
    let socket = folder.join(format!("{name}.sock"));
    let held = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(folder.join(format!("{name}.lock")))?;
    let mut last = String::from("it takes no request");
    loop {
        match lock(&held, Lock::Exclusive, false) {
            Ok(()) => return serve(socket, held, (id, service)).map(Joined::App),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
        // Nobody listens while the app starts and once it quits, and one
        // that quits takes no request: the next turn tries again.
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            let why = format!("it runs already and does not answer: {last}");
            return Err(io::Error::new(ErrorKind::TimedOut, why));
        }
        match hand_over(&socket, request, left) {
            Ok(true) => return Ok(Joined::HandedOver),
            Ok(false) => {}
            Err(error) => last = error.to_string(),
        }
        thread::sleep(BETWEEN);
    }
}

/// Has the app `id` take `request`, whose windows this launch waits for.
/// This process is never the app: it would end with the last of its windows,
/// whichever that is. So where the app does not run, `start` starts it as a
/// process of its own.
///
/// # Errors
///
/// What [`join`] and `start` fail with.
pub(crate) fn join_and_wait(
    folder: &Path,
    id: &str,
    request: &Request,
    patience: Duration,
    start: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let until = Instant::now() + patience;
    let name = file_name(id);
    let socket = folder.join(format!("{name}.sock"));
    let held = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(folder.join(format!("{name}.lock")))?;
    let runs = match lock(&held, Lock::Exclusive, false) {
        Ok(()) => false,
        Err(error) if error.kind() == ErrorKind::WouldBlock => true,
        Err(error) => return Err(error),
    };
    // With the file goes the lock, which is the app's to have.
    drop(held);
    if !runs {
        start()?;
    }
    let mut last = String::from("it takes no request");
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            let why = format!("the app does not answer: {last}");
            return Err(io::Error::new(ErrorKind::TimedOut, why));
        }
        match hand_over(&socket, request, left) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(error) => last = error.to_string(),
        }
        thread::sleep(BETWEEN);
    }
}

/// Sends `request` to the app that listens at `socket`, and waits up to
/// `patience` for the word that it was taken, and for its windows to close
/// if it [waits](Request::waits). Returns whether it was taken.
fn hand_over(socket: &Path, request: &Request, patience: Duration) -> io::Result<bool> {
    let stream = UnixStream::connect(socket)?;
    let mut to_app = Deadline::new(&stream, patience)?;
    let handles: Vec<_> = request.opened.files.iter().map(handle_for_app).collect();
    let (bytes, sent) = written(request, &handles);
    let descriptors: Vec<BorrowedFd<'_>> = sent.iter().map(|file| file.as_fd()).collect();
    to_app.send_with_fds(&bytes, &descriptors)?;
    stream.shutdown(Shutdown::Write)?;
    let mut word = [0];
    to_app.read_exact(&mut word)?;
    if word == [TAKEN] && request.waits {
        // The person takes as long as they like. The app says nothing more:
        // the connection ends.
        stream.set_nonblocking(false)?;
        while (&stream).read(&mut word).or_else(again)? > 0 {}
        return Ok(true);
    }
    Ok(word == [TAKEN])
}

/// The handle of `file` that the app reads it by, if this launch has one to
/// give. One of a file that docd serves is of this run's own `/documents`,
/// which ends with the run; the app finds the file at the same path in its
/// own.
fn handle_for_app(file: &FileRef) -> Option<Arc<File>> {
    file.handle().filter(|_| file.served_by().is_none())
}

/// A read that a signal ended is made again; one that the app's end broke
/// is at the end.
fn again(error: io::Error) -> io::Result<usize> {
    match error.kind() {
        ErrorKind::Interrupted => Ok(1),
        ErrorKind::ConnectionReset => Ok(0),
        _ => Err(error),
    }
}

/// `request` as it goes to the app: fields that end in a zero byte, which
/// no path or address holds, each beginning with the letter of what it
/// is. The files that are open, as many as a message takes, go with it as
/// descriptors, so that the app reads what this launch could read.
fn written<'a>(request: &Request, handles: &'a [Option<Arc<File>>]) -> (Vec<u8>, Vec<&'a File>) {
    let mut bytes = Vec::new();
    let mut sent = Vec::new();
    let mut field = |kind: &[u8], value: &[u8]| {
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(value);
        bytes.push(0);
    };
    field(b"", BEGINS);
    if let Some(token) = &request.token {
        field(b"T", token.as_bytes());
    }
    // The app asks docd itself what the number says.
    if let Some(sent) = &request.sent {
        field(b"S", sent.as_bytes());
    }
    for (file, handle) in request.opened.files.iter().zip(handles) {
        let kind = match handle.as_deref().filter(|_| sent.len() < FDS_MAX) {
            Some(handle) => {
                sent.push(handle);
                b"H"
            }
            None => b"F",
        };
        field(kind, file.path().as_os_str().as_bytes());
    }
    for link in &request.opened.links {
        field(b"L", link.as_str().as_bytes());
    }
    if request.quiet {
        field(b"Q", b"");
    }
    if let Some(line) = request.line {
        field(b"N", line.to_string().as_bytes());
    }
    if request.waits {
        field(b"W", b"");
    }
    field(b"", ENDS);
    (bytes, sent)
}

/// The request that `bytes`, which came with `descriptors`, are; none when
/// they are not a whole one.
fn read(bytes: &[u8], descriptors: Vec<OwnedFd>) -> Option<Request> {
    let mut fields = bytes.strip_suffix(&[0])?.split(|byte| *byte == 0);
    if fields.next()? != BEGINS || fields.next_back()? != ENDS {
        return None;
    }
    let mut descriptors = descriptors.into_iter();
    let mut request = Request { by: Origin::Person, ..Request::default() };
    let Opened { files, links, .. } = &mut request.opened;
    for field in fields {
        let (kind, value) = field.split_first()?;
        let path = || PathBuf::from(OsString::from_vec(value.to_vec()));
        let text = || std::str::from_utf8(value).ok();
        match kind {
            b'T' => request.token = Some(text()?.to_owned()),
            b'S' => request.sent = Some(text()?.to_owned()),
            b'H' => files.push(FileRef::passed(path(), File::from(descriptors.next()?))),
            b'F' => files.push(FileRef::chosen(path())),
            b'L' if file_work::links::arriving(text()?).is_some() => {
                links.push(text()?.parse().ok()?);
            }
            b'Q' if value.is_empty() => request.quiet = true,
            b'N' => request.line = Some(text()?.parse().ok()?),
            b'W' if value.is_empty() => request.waits = true,
            _ => return None,
        }
    }
    Some(request)
}

/// Listens at `socket` for the launches after this one and for the service
/// of the app `id`, with the app's lock `held`.
fn serve(socket: PathBuf, held: File, (id, service): (&str, &Service)) -> io::Result<Serving> {
    // What an app that ended without tidying up left there.
    match fs::remove_file(&socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(&socket)?;
    let inbox = Arc::new(Inbox::default());
    let to = Arc::clone(&inbox);
    let (id, service) = (id.to_owned(), service.clone());
    // The thread ends with the process: it owns nothing that must close.
    thread::Builder::new().name("launches".into()).spawn(move || {
        for launch in listener.incoming() {
            match launch.and_then(|stream| received(stream, &id, &service)) {
                Ok(heard) => {
                    let mut came = to.locked();
                    match heard {
                        Heard::Launch(handed) => came.launches.push(*handed),
                        Heard::Service(stream) => came.service = Some(stream),
                    }
                    if let Some(waker) = &came.waker {
                        waker.wake();
                    }
                }
                Err(error) => {
                    log::info(format_args!("who came to the app was not heard: {error}"));
                    // Out of descriptors, the next would fail at once too.
                    thread::sleep(BETWEEN);
                }
            }
        }
    })?;
    Ok(Serving { inbox, socket, _lock: held })
}

/// Whose the connection of a program of user `from` is to the app, which
/// `own` runs: the person's own programs launch it, and the system's one
/// that reaches it brings the service. None when it is neither's.
pub(super) fn who(from: u32, own: u32) -> Option<Whose> {
    if from == own {
        return Some(Whose::Launch);
    }
    (from == 0).then_some(Whose::Service)
}

/// Finds out whose `stream` is to the app `id`, and reads the request of a
/// launch, or has the service's connection come as `service` says.
fn received(stream: UnixStream, id: &str, service: &Service) -> io::Result<Heard> {
    match who(peer_user(&stream)?, sysapi::process::euid()) {
        #[cfg(feature = "measure")]
        Some(Whose::Launch) if crate::measure::called_by_own() => Ok(Heard::Service(stream)),
        Some(Whose::Launch) => request_of(stream).map(|handed| Heard::Launch(Box::new(handed))),
        Some(Whose::Service) => service.comes(stream, id).map(Heard::Service),
        None => Err(io::Error::new(ErrorKind::InvalidData, "another user's program sent it")),
    }
}

/// Reads the request of `launch`.
fn request_of(launch: UnixStream) -> io::Result<HandedOver> {
    let mut from_launch = Deadline::new(&launch, REQUEST_WITHIN)?;
    let (mut bytes, mut descriptors) = (vec![0; 64 << 10], Vec::new());
    let came = from_launch.receive_with_fds(&mut bytes, &mut descriptors, FDS_MAX)?;
    bytes.truncate(came);
    from_launch.take(REQUEST_MOST).read_to_end(&mut bytes)?;
    match read(&bytes, descriptors) {
        Some(request) => Ok(HandedOver { request: request.told(), launch }),
        None => {
            let why = "it is not one this version knows";
            Err(io::Error::new(ErrorKind::InvalidData, why))
        }
    }
}
