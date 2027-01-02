// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! bundled(8): the bundle runtime, which installs bundles, seals them and
//! removes them for whoever asks (ADR 0223), links their commands where
//! the shell finds them, and tells bundle(1) which bundle to run and
//! what it recorded of it (ADR 0225).
//!
//! It answers on `/system/live/bundled/socket`, one request per
//! connection, each on a thread of its own, and tells who asks by the
//! user the kernel gives for the connection, never by what the request
//! says. It keeps what it installed in `/system/state/bundled`
//! (`bundles::registry`), which only it writes.
//!
//! A bundle is unpacked by the confined unpacker (ADR 0222) into a folder
//! bundled makes in the place's folder, checked again here, shown as the
//! install sheet, sealed (each file and folder root's and read-only), and
//! renamed to its ID. Every name in a person's folder is looked up
//! beneath a descriptor of that folder, never through a link, so nothing
//! there leads bundled elsewhere.
//!
//! Each place has a `commands` folder of bundled's, root's, which holds a
//! link by each command its bundles add, to bundle(1): `/applications/
//! commands` and each person's `applications/commands`, both on a
//! session's PATH. bundled makes it again from what it recorded after
//! each install and removal, and at its start.
//!
//! It keeps what each person said of each app's permissions, the grants
//! (ADR 0224, `bundles::grants`), in `/system/state/grants`, and asks them
//! through the trusted prompt: it sends authd(8) the question in the
//! system's own words, which consoled(8) shows on the console the
//! program runs on, where no program can draw or answer it. `bundle
//! grant` goes through the same prompt; taking a permission away needs
//! none, and reaches each run of the app at once, through the `watch`
//! connection its runner keeps.
//!
//! It reads the catalogs (ADR 0383, `bundles::catalogs`) with the TUF
//! client, as root, so that what a catalog vouches for is never a
//! person's word: `bundle search` searches what they list, `bundle
//! install ID` fetches the newest version from them, and a file installed
//! from anywhere else is trusted as a catalog's when a catalog lists its
//! very bytes.
//!
//! A person's own app may run from the folder it is built in, without an
//! install (ADR 1244): `develop` checks and keeps it, and what finds, lists
//! or removes a bundle here asks it first.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use accounts::request::{Choice, Question};
use dkv::develop::{FromFolder, is_developed};
use launchers::permitted::When;
use manifest::bundle::permissions::{self, Tier};
use manifest::bundle::{Manifest, Need, OsVersion, Request as Asked, RunsWith, name_by_id};
use radix_abi::process::LoginKind;
use spark_api::show;

use crate::args::{Arg, Args};
use crate::bundles::catalogs::{self, Catalog, Offer};
use crate::bundles::developed::Developed;
use crate::bundles::feeds;
use crate::bundles::folder::{DEPTH_MAX, Dir, fd_stat, same};
use crate::bundles::grants::{self, Grant, Grants, Said};
use crate::bundles::health::{Verdict, verdict};
use crate::bundles::history::{self, Event, What};
use crate::bundles::minisign::PublicKey;
use crate::bundles::protocol::{
    self, AddOn, Answer, Available, DevelopedIn, Find, Flags, Found, Hit, LINE_MAX, Lines, Listed,
    Request, Shown,
};
use crate::bundles::python_index;
use crate::bundles::registry::{
    self, Installed, Place, Registry, Source, Trust, Withdrawn, base_id,
};
use crate::bundles::services::{self, Record};
use crate::bundles::sheet::{self, Facts};
use crate::bundles::snapshots::Copying;
use crate::bundles::{
    MANIFEST, confine, documents, names, rollover, signed, sizes, snapshots, sums, tonight,
};
use crate::util::{self, Fail};
use crate::{proc, signin, sys};
use sysapi::lineage;
use sysapi::poll::{self, PollFd};
use sysapi::signal;

/// Where bundles for everyone are.
pub const EVERYONE: &str = "/applications";
/// A person's bundles' folder, in their home.
pub const APPLICATIONS: &str = "applications";
/// The folder in a home that each app finds its data in, in the view it
/// has, and that people's apps' data was in before (ADR 1099).
pub const APP_DATA: &str = launchers::trusted::APP_DATA;
/// The folder of a place that holds a link by each command of its
/// bundles, which a session's PATH names.
pub const COMMANDS: &str = "commands";
/// Where each command's link leads: bundle(1), which runs the command of
/// that name (ADR 0225).
pub const LAUNCHER: &str = "/system/commands/bundle";

/// The file in a [`COMMANDS`] folder that lists the commands of the apps
/// whose arguments reach their data, a name a line: nukesh(1) tells
/// actionsd(8) of a line the person typed with one of these, so that they
/// are not asked about it, and of no other app's. It is not there when
/// there are none, and it decides nothing else.
pub const REACHING: &str = ".arguments-reach-data";

/// The folder in a place's applications folder that holds the add-ons
/// of each line, by its full ID (ADR 0388).
pub const ADD_ONS: &str = "add-ons";

/// The system's commands, which no add-on's is linked beside.
const SYSTEM_COMMANDS: &str = "/system/commands";
/// How long a request may take to come.
const REQUEST_TIME: Duration = Duration::from_secs(10);
/// How long the install sheet's question waits for its answer.
const ANSWER_TIME: Duration = Duration::from_mins(10);
/// How long a permission's question waits for the person: authd's own
/// wait, and a little more.
const CHOICE_TIME: Duration = Duration::from_mins(6);
/// The longest app name a question shows.
const NAME_SHOWN: usize = 40;
/// When bundles that update by themselves first do, after bundled
/// starts, and then how often (ADR 0384).
const AUTOMATIC_FIRST: Duration = Duration::from_mins(10);
const AUTOMATIC_EVERY: Duration = Duration::from_hours(24);
/// When bundled first fetches what comes with the system and is not there,
/// after it starts, and then how often until it has it.
const FETCH_FIRST: Duration = Duration::from_mins(2);
const FETCH_EVERY: Duration = Duration::from_hours(1);
/// The most events `bundle history` shows.
const HISTORY_SHOWN: usize = 200;

/// An audit event (ADR 0211): a security event of the log.
macro_rules! audit {
    ($($arg:tt)*) => { println!("<86>bundled: {}", format_args!($($arg)*)) };
}

// After `audit`, which app_data says its moves with.
mod added;
mod adds;
mod app_data;
mod asks;
mod at_use;
mod clear;
mod comes_with;
pub(crate) mod develop;
mod fonts;
mod menus;
mod openers;
mod permitted;
mod programs;
mod questions;
mod runs;
mod serving;
mod web;
mod went_out;

use self::app_data::{Store, Tree};
use self::asks::Asks;
use self::questions::{Questions, Turn};
use self::runs::{Account, Watcher};
use self::serving::Serving;
use self::went_out::Goes;

/// Makes `fd`'s file root's, with `mode`.
fn set_root(fd: impl AsFd, mode: libc::mode_t) -> io::Result<()> {
    std::os::unix::fs::fchown(&fd, Some(0), Some(0))?;
    sysapi::fs::set_mode(fd, mode)
}

/// Seals what is in `dir`: every folder root's and 0555, every file
/// root's and 0444, or 0555 if it may run. Anything but folders and
/// regular files is refused: the unpacker makes nothing else.
fn seal(dir: &Dir, depth: usize) -> Result<(), String> {
    if depth > DEPTH_MAX {
        return Err("its folders go too deep".into());
    }
    for name in dir.names().map_err(|e| format!("listing it: {e}"))? {
        let fd = dir.open_at(&name, false).map_err(|e| format!("{name}: {e}"))?;
        let st = fd_stat(&fd).map_err(|e| format!("{name}: {e}"))?;
        match st.st_mode & libc::S_IFMT {
            libc::S_IFDIR => {
                let inner = Dir::from(fd);
                seal(&inner, depth + 1).map_err(|why| format!("{name}/{why}"))?;
                set_root(&inner, 0o555).map_err(|e| format!("{name}: {e}"))?;
            }
            libc::S_IFREG => {
                // fchown and fchmod need a descriptor open for writing.
                let writable = dir.open_writable(&name).map_err(|e| format!("{name}: {e}"))?;
                let again = fd_stat(&writable).map_err(|e| format!("{name}: {e}"))?;
                if !same(&st, &again) {
                    return Err(format!("{name}: changed as it was sealed"));
                }
                let mode = if st.st_mode & 0o111 != 0 { 0o555 } else { 0o444 };
                set_root(&writable, mode).map_err(|e| format!("{name}: {e}"))?;
            }
            _ => return Err(format!("{name}: neither a file nor a folder")),
        }
    }
    Ok(())
}

/// What bundled shares between its threads.
struct Shared {
    registry: Mutex<Registry>,
    grants: Mutex<Grants>,
    /// The runs of apps that follow what is taken away from them.
    watchers: Mutex<Vec<Watcher>>,
    /// The connections that speak for an account, told when its apps
    /// change.
    accounts: Mutex<Vec<Arc<Account>>>,
    /// The connections that follow a person's launchers (ADR 1203).
    followers: Mutex<Vec<Arc<menus::Follower>>>,
    /// The requests that are answered, and those that wait for it.
    serving: Arc<Serving>,
    /// Held while a catalog's client reads or fetches, one at a time.
    catalogs: Mutex<()>,
    /// Set, and signalled, to have the bundles that update by themselves
    /// do so now, or the requests for tonight looked at.
    wake: (Mutex<Wake>, Condvar),
    /// Held while the requests for tonight are read to be changed and
    /// written.
    tonight: Mutex<()>,
    /// The download of the sheet read last.
    sheet: Kept,
    /// Whether apps' new folders are made by their names (ADR 0930).
    in_force: bool,
    /// Where people's apps' data is (ADR 1099).
    data: Store,
    /// What people chose to open their files (ADR 0760).
    openers: openers::Kept,
    /// The launchers that people's apps added.
    added: added::Added,
    /// The runs that wait for the person's answer before they reach it.
    asks: Asks,
    /// The permissions that people are being asked about (ADR 1451).
    questions: Questions,
    /// The programs of the system that AI clients use (ADR 1266).
    programs: programs::Programs,
    /// The bundles that come with the system (ADR 1407).
    comes_with: comes_with::List,
    /// The window servers that ask people what apps may (ADR 1270).
    links: at_use::Links,
    /// When people last opened and used what.
    uses: at_use::AllUses,
}

/// The one download bundled keeps beyond the install it was fetched for:
/// that of the sheet read last, which stays in its catalog's downloads,
/// for the install that follows to find, until another sheet's replaces it.
#[derive(Default)]
struct Kept(Mutex<Option<PathBuf>>);

impl Kept {
    /// Keeps `file`, the download of the sheet just read, in place of the
    /// one kept before, which goes.
    fn keep(&self, file: &Path) {
        let mut kept = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(before) = kept.replace(file.to_path_buf())
            && before != file
        {
            let _ = fs::remove_file(before);
        }
    }

    /// Forgets the download kept when `file` is it: an install took it and
    /// removed it.
    fn forget(&self, file: &Path) {
        let mut kept = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.as_deref() == Some(file) {
            *kept = None;
        }
    }
}

/// What wakes the thread that updates.
#[derive(Default)]
struct Wake {
    /// A place turned updating by themselves on: do it now.
    updates: bool,
    /// A request for tonight came: look at the requests now.
    tonight: bool,
    /// A catalog or feed withdrew a version bundled did not know of, or
    /// bundled started: act on what applies now (ADR 0593).
    withdrawals: bool,
}

impl Shared {
    /// What bundled shares on a computer with no bundle, for the tests.
    #[cfg(test)]
    fn empty() -> Shared {
        Shared {
            registry: Mutex::new(Registry::default()),
            grants: Mutex::new(Grants::default()),
            watchers: Mutex::new(Vec::new()),
            accounts: Mutex::new(Vec::new()),
            followers: Mutex::new(Vec::new()),
            serving: Arc::default(),
            catalogs: Mutex::new(()),
            wake: (Mutex::new(Wake::default()), Condvar::new()),
            tonight: Mutex::new(()),
            sheet: Kept::default(),
            in_force: true,
            data: Store::new(true),
            asks: Asks::default(),
            questions: Questions::default(),
            programs: programs::Programs::default(),
            openers: openers::Kept::default(),
            added: added::Added::default(),
            comes_with: comes_with::List::default(),
            links: at_use::Links::default(),
            uses: at_use::AllUses::default(),
        }
    }

    /// What `uid` said of the permissions of `app`, and what the system gives
    /// one that comes with it where they said nothing.
    fn said(&self, uid: u32, app: &Installed) -> Vec<Grant> {
        let mut said = self.grants().of(uid, &app.id, &app.key);
        self.comes_with.add_to(&mut said, app);
        said
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn grants(&self) -> MutexGuard<'_, Grants> {
        self.grants.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What `uid` answered for good when they were asked whether `app` may
    /// have `permission`, if it was all of `asked` or none of it: nobody asks
    /// them that again.
    fn answered(
        &self,
        uid: u32,
        app: &Installed,
        permission: &str,
        asked: &[String],
    ) -> Option<Choice> {
        let said = self.said(uid, app);
        let held =
            said.iter().find(|g| g.permission == permission && grants::covers(&g.asked, asked))?;
        if held.said == Said::Never {
            return Some(Choice::Never);
        }
        grants::covers(&held.given, asked).then_some(Choice::Always)
    }

    fn watchers(&self) -> MutexGuard<'_, Vec<Watcher>> {
        self.watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn accounts(&self) -> MutexGuard<'_, Vec<Arc<Account>>> {
        self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn catalogs(&self) -> MutexGuard<'_, ()> {
        self.catalogs.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn tonight(&self) -> MutexGuard<'_, ()> {
        self.tonight.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn state(name: &str) -> String {
    #[cfg(not(test))]
    let folder = registry::STATE;
    // Each test keeps what it writes apart from every other's.
    #[cfg(test)]
    let folder = tests::state_folder();
    format!("{folder}/{name}")
}

/// The file of what user `uid` said of their apps' permissions.
fn grants_file(uid: u32) -> String {
    #[cfg(not(test))]
    let folder = grants::FOLDER;
    #[cfg(test)]
    let folder = tests::state_folder();
    format!("{folder}/{uid}")
}

fn read_state(name: &str) -> io::Result<String> {
    match fs::read_to_string(state(name)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

/// Writes `text` to the file `path`, whole or not at all, with mode
/// `mode`.
fn write_whole(path: &str, text: &str, mode: u32) -> Result<(), String> {
    let new = format!("{path}.new");
    // One left behind would keep its mode.
    let _ = fs::remove_file(&new);
    let file = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&new);
    let written = file.and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    written.and_then(|()| fs::rename(&new, path)).map_err(|e| format!("{path}: {e}"))
}

/// Writes the registry's files, each whole or not at all.
fn save(registry: &Registry) -> Result<(), String> {
    for (name, text) in registry::FILES.iter().zip(registry.texts()) {
        write_whole(&state(name), &text, 0o644)?;
    }
    Ok(())
}

/// Writes user `uid`'s grants, whole or not at all. A person with none
/// has no file, as before their first answer.
fn save_grants(grants: &Grants, uid: u32) -> Result<(), String> {
    let records = grants.0.get(&uid).map_or(&[][..], Vec::as_slice);
    if records.is_empty() {
        let path = grants_file(uid);
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{path}: {e}")),
            _ => Ok(()),
        };
    }
    write_whole(&grants_file(uid), &Grants::text(records), 0o600)
}

/// Forgets what `uid` said of app `id`, in memory and in their file, as the
/// app goes with its data.
fn forget_said(shared: &Shared, uid: u32, id: &str) -> Result<(), String> {
    let mut grants = shared.grants();
    if grants.forget(uid, id) { save_grants(&grants, uid) } else { Ok(()) }
}

/// Forgets every grant held for the account `uid`, in memory and in its
/// file, with the apps it runs from folders and the keys it added for them:
/// root's to ask, as authd does as it removes an account (ADR 1252) and as
/// it erases the guest (ADR 1126), whose next session has another number and
/// is asked again. It asks once, so what cannot be written keeps nothing else
/// of the person's.
fn forget_person(shared: &Shared, asker: u32, uid: u32) -> Result<String, String> {
    if asker != 0 {
        return Err("only authd, which runs as root, has bundled forget an account's grants".into());
    }
    let developed = develop::forget_person(shared, uid);
    let mut grants = shared.grants();
    let forgotten = grants.0.remove(&uid).map_or(0, |records| records.len());
    let saved = save_grants(&grants, uid);
    drop(grants);
    shared.uses.forget_person(uid);
    went_out::forget_person(uid);
    at_use::changed(shared, uid, None);
    developed
        .and(saved)
        .and(shared.openers.forget_person(uid))
        .and(shared.added.forget_person(uid))?;
    audit!("forgot the {forgotten} grants of user {uid}, as authd asked");
    Ok(format!("forgot the {forgotten} grants of user {uid}"))
}

/// Reads every person's grants. A file bundled cannot read is set aside,
/// as `UID.bad`, and its person is asked again.
fn read_grants() -> Result<Grants, Fail> {
    let folder = grants::FOLDER;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .and_then(|()| fs::set_permissions(folder, fs::Permissions::from_mode(0o700)))
        .map_err(|e| util::failed(&folder, e))?;
    let mut grants = Grants::default();
    for entry in fs::read_dir(folder).map_err(|e| util::failed(&folder, e))?.flatten() {
        let name = entry.file_name();
        let Some(uid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let path = format!("{folder}/{uid}");
        let read = fs::read_to_string(&path).map_err(|e| e.to_string());
        match read.and_then(|text| Grants::read(&text)) {
            Ok(records) => {
                grants.0.insert(uid, records);
            }
            Err(why) => {
                eprintln!("bundled: {path}: {why}; set aside as {uid}.bad, and asked again");
                let _ = fs::rename(&path, format!("{folder}/{uid}.bad"));
            }
        }
    }
    Ok(grants)
}

/// Now, in seconds since 1970.
fn now() -> u64 {
    util::now_ns() / 1_000_000_000
}

/// The user at the other end of `stream`, as the kernel gives it.
fn asker(stream: &UnixStream) -> Option<u32> {
    let slot = sys::slot_of(stream.as_raw_fd());
    radix_abi::file::socket_state(&sys::SYS, slot).ok().map(|state| state.user)
}

/// Where the person of the process at the other end of `stream` is
/// asked, if it acts for `uid`: its terminal, as /processes names it,
/// or `none`, and its login session if that is a screen session, whose
/// secure screen asks (ADR 1123); nowhere when it has neither.
fn asked_at(stream: &UnixStream, uid: u32) -> Option<(String, u64)> {
    let slot = sys::slot_of(stream.as_raw_fd());
    let state = radix_abi::file::socket_state(&sys::SYS, slot).ok()?;
    asked_of_process(state.peer, uid)
}

/// Where the person of the process `process` is asked ([`asked_at`]).
fn asked_of_process(process: u64, uid: u32) -> Option<(String, u64)> {
    let process = proc::process(process).ok()?;
    if process.user != uid {
        return None;
    }
    let screen = process.login_kind == Some(LoginKind::Screen);
    let login = if screen { process.login } else { 0 };
    match process.terminal.filter(|t| t != "none") {
        Some(terminal) => Some((terminal, login)),
        None => (login != 0).then(|| ("none".to_string(), login)),
    }
}

/// The account of user `uid`.
pub(crate) fn account(uid: u32) -> Result<accounts::User, String> {
    let text =
        fs::read_to_string(accounts::PASSWD).map_err(|e| format!("{}: {e}", accounts::PASSWD))?;
    accounts::users(&text)
        .entries()
        .find(|u| u.uid == uid)
        .cloned()
        .ok_or_else(|| format!("user {uid} has no account"))
}

/// The folder of `place`, as a path, and the user who must own it.
pub(crate) fn place_folder(place: Place) -> Result<(String, u32), String> {
    match place {
        Place::Everyone => Ok((EVERYONE.into(), 0)),
        Place::User(uid) => {
            let user = account(uid)?;
            Ok((format!("{}/{APPLICATIONS}", user.home.trim_end_matches('/')), uid))
        }
    }
}

/// Opens the folder of `place`, checking that it is a folder of its
/// owner's, not a link.
fn open_place(place: Place) -> Result<(Dir, String), String> {
    let (path, owner) = place_folder(place)?;
    let dir = Dir::open(&path).map_err(|e| format!("{path}: {e}"))?;
    let st = dir.stat().map_err(|e| format!("{path}: {e}"))?;
    if st.st_uid != owner {
        return Err(format!("{path} is not its owner's: bundled installs nothing there"));
    }
    Ok((dir, path))
}

fn whom(place: Place) -> String {
    match place {
        Place::Everyone => "everyone".into(),
        Place::User(uid) => account(uid).map_or_else(|_| format!("user {uid}"), |u| u.name),
    }
}

/// A connection, which answers lines.
struct Connection {
    stream: UnixStream,
    input: BufReader<Timed>,
}

/// The asker's side of a connection, each read of which waits no later
/// than `deadline`: a local socket takes no read timeout here, so poll(2)
/// keeps a client that sends a part of a line, or nothing, from holding
/// a thread.
struct Timed {
    stream: UnixStream,
    deadline: Instant,
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        readable(&self.stream, self.deadline)?;
        self.stream.read(buf)
    }
}

impl Connection {
    fn send(&mut self, answer: &Answer) -> io::Result<()> {
        self.stream.write_all(&answer.bytes())
    }

    /// The next line the asker sends, without its newline.
    fn line(&mut self, time: Duration) -> io::Result<String> {
        self.input.get_mut().deadline = Instant::now() + time;
        let mut line = Vec::new();
        self.input.by_ref().take(LINE_MAX as u64 + 1).read_until(b'\n', &mut line)?;
        if line.pop() != Some(b'\n') {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "no line"));
        }
        String::from_utf8(line).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not text"))
    }
}

/// Waits until `stream` has something to read, or `deadline` passes.
fn readable(stream: &UnixStream, deadline: Instant) -> io::Result<()> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let mut wanted = [PollFd::new(stream.as_fd(), libc::POLLIN)];
        match poll::poll(&mut wanted, Some(left)) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::TimedOut)),
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Whether the asker closed its end of `stream`, its request read: nothing
/// comes after that but an answer bundled asked for.
fn hung_up(stream: &UnixStream) -> bool {
    readable(stream, Instant::now()).is_ok()
}

/// A name nobody else uses for a folder of bundled's in a place.
fn working_name(what: &str) -> Result<String, String> {
    let mut bytes = [0u8; 8];
    File::open(crate::bundles::RANDOM)
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("random bytes: {e}"))?;
    Ok(format!(".{what}-{:016x}", u64::from_le_bytes(bytes)))
}

/// Whether `name` is one of bundled's working folders.
fn is_working(name: &str) -> bool {
    name.starts_with(".installing-")
        || name.starts_with(".removing-")
        || name.starts_with(".swapping-")
}

/// Removes the working folders bundled left in `dir` when it stopped,
/// those that are root's.
fn tidy(dir: &Dir) {
    for name in dir.names().unwrap_or_default().into_iter().filter(|n| is_working(n)) {
        if let Ok(Some(st)) = dir.stat_at(&name)
            && st.st_uid == 0
        {
            let _ = dir.remove_tree(&name, 0);
        }
    }
}

/// How an install goes.
#[derive(Clone, Copy, Default)]
struct How<'a> {
    /// Installs without asking after the sheet.
    yes: bool,
    /// The catalog it was fetched from.
    from: Option<&'a str>,
    /// An update (ADR 0384): no sheet and no question, unless the new
    /// version asks for more than the one it replaces.
    update: bool,
    /// Asked by nobody, as updating by itself is: the sheet goes nowhere,
    /// and a version that asks for more waits.
    automatic: bool,
    /// Fetched from the bundle's own feed (ADR 0390).
    feed: bool,
    /// The update of a bundle with no line to the line of its ID that the
    /// file is (ADR 0917): the line takes its place, and its grants and
    /// its data.
    moves: bool,
    /// Asked for tonight's window (ADR 0565) by this user: nobody is
    /// there, so an update that asks for more waits unless `yes` says the
    /// person accepted it, and the history says who asked.
    tonight: Option<u32>,
    /// Only to see whether it asks for more: unpacked and checked, and then
    /// not installed, which says so as [`tonight::CHECKED`].
    dry: bool,
    /// Only to read its sheet: unpacked and checked as for an install, and
    /// then its sheet and its facts are sent, with the first thing that
    /// would stop the install said beside them, and nothing is installed.
    sheet_only: bool,
    /// Sends the facts too before it asks, as one document, for a program
    /// that shows the sheet its own way. What would stop the install is said
    /// in them, and ends it then.
    facts: bool,
    /// The SHA-256, in hex, of the only file that is installed.
    only: Option<&'a str>,
    /// The file is the asker's, who can write to it all the while.
    handed: bool,
    /// It comes with the system (ADR 1407): a file that no catalog gave is
    /// one that the system lists by its ID and key.
    comes_with: bool,
}

impl How<'_> {
    /// Whether what stops the install is said with the sheet.
    fn says_what_stops(&self) -> bool {
        self.sheet_only || self.facts
    }
}

/// What an update that asks for more says, when nobody is there to ask.
const WAITS: &str = "waits for your yes: it asks for more than ";

/// What an install of a managed person's says when it waits for one of
/// their managers (ADR 1113).
const MANAGER_WAITS: &str = "waits for a manager's yes: ";

/// A bundle a person wants, for [`managed_check`].
struct Wanted<'a> {
    manifest: &'a Manifest,
    key: &'a PublicKey,
    /// Whether it updates a version they have.
    update: bool,
    /// What it asks for: everything for a first install, what is more for
    /// an update.
    asks_for: Vec<String>,
    /// Whether it is to run from its folder (ADR 1244), and not to be
    /// installed: the rule is the same.
    from_folder: bool,
}

/// Asks authd whether the person `uid` may install `wanted` for
/// themselves (ADR 1113). For a managed person whose rule is to ask, and
/// whom no manager allowed it, authd files an ask for their managers, and
/// the install stops with [`MANAGER_WAITS`]; it stops too where their
/// managers allow no installs.
fn managed_check(uid: u32, wanted: &Wanted<'_>) -> Result<(), String> {
    use accounts::request::{self, Answer as Said, INSTALL_FIELD_MAX, InstallCheck};
    // As a sheet shows them: what is longer is cut, as no one reads it.
    let field = |text: String| -> String {
        let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        if text.len() <= INSTALL_FIELD_MAX {
            return text;
        }
        let mut end = INSTALL_FIELD_MAX;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text[..end].to_string()
    };
    let (not, again) = if wanted.from_folder {
        ("not run", "run it again")
    } else {
        ("not installed", "install it again")
    };
    let manifest = wanted.manifest;
    let check = InstallCheck {
        number: uid,
        update: wanted.update,
        id: manifest.full_id(),
        key: wanted.key.encoded(),
        name: field(manifest.name.0.clone()),
        version: manifest.version.0.clone(),
        publisher: field(manifest.publisher.name.0.clone()),
        asks_for: wanted.asks_for.iter().cloned().map(field).collect(),
    };
    let answer = crate::account::ask(&accounts::request::Request::InstallCheck(check))
        .map_err(|fail| format!("{not}: {}", fail.message))?;
    match answer {
        Said::Done(text) if text == request::INSTALL_ALLOWED => Ok(()),
        Said::Done(text) => match request::asked(&text) {
            // Its number is for those who answer: the person reads no ask.
            Some(_) => Err(format!("{MANAGER_WAITS}Sent. Once it is allowed, {again}.")),
            None => Err(format!("{not}: authd said {text}")),
        },
        Said::Refused(why) => Err(format!("{not}: {why}")),
    }
}

/// What an install that the person says no to ends with, and one whose
/// question is left, which is a no too.
const AS_YOU_SAID: &str = "not installed, as you said";
const NO_ANSWER: &str = "not installed: no answer came";

/// Writes to the log why the file that `asker` handed over was not installed:
/// the window that says it may be gone before anyone looks for the cause. A no
/// of the person's is no fault.
fn log_refusal(asker: u32, why: &str) {
    if ![AS_YOU_SAID, NO_ANSWER].contains(&why) {
        let why = why.replace(char::is_control, " ");
        eprintln!("bundled: no app installed for {}: {why}", whom(Place::User(asker)));
    }
}

fn install(
    shared: &Shared,
    talk: Option<&mut Connection>,
    asker: u32,
    archive: &File,
    everyone: bool,
    how: How<'_>,
) -> Result<String, String> {
    if everyone && asker != 0 {
        return Err("installing for everyone is an administrator's: run elevate bundle install \
                    --for-everyone"
            .into());
    }
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let (places, path) = open_place(place)?;
    tidy(&places);
    let working = working_name("installing")?;
    places.make(&working, 0o700).map_err(|e| format!("{path}/{working}: {e}"))?;
    let to = Unpacking { place, places: &places, path: &path, working: &working };
    let result = if how.handed {
        own_copy(&places, archive).and_then(|copy| install_in(shared, talk, asker, &copy, &to, how))
    } else {
        install_in(shared, talk, asker, archive, &to, how)
    };
    if result.is_err() {
        let _ = places.remove_tree(&working, 0);
    }
    result
}

/// Where an install unpacks: the place, its folder, the folder's path, and
/// the working folder's name in it.
struct Unpacking<'a> {
    place: Place,
    places: &'a Dir,
    path: &'a str,
    working: &'a str,
}

/// A copy of `archive` without a name, on the drive that holds `places`.
/// What is unpacked and what is hashed are the same bytes then, whatever
/// is written to the file meanwhile. The two share their data where the
/// drive can do that.
fn own_copy(places: &Dir, archive: &File) -> Result<File, String> {
    let failed = |e: io::Error| format!("the copy of it that is installed: {e}");
    let facts = archive.metadata().map_err(failed)?;
    if !facts.is_file() {
        return Err("a bundle is a file".into());
    }
    let name = working_name("installing")?;
    let mut to = File::from(places.create_new(&name, 0o600).map_err(failed)?);
    let copy = places.open_at(&name, false);
    places.unlink(&name).map_err(failed)?;
    let copy = File::from(copy.map_err(failed)?);
    if sysapi::fs::clone_data(&to, archive).is_err() {
        // What comes out of it needs as much room again. And a file can say
        // that it is longer than any drive.
        let has_room = || {
            let room = places.statvfs().map_err(failed)?;
            Ok::<bool, String>(facts.len() <= room.f_bavail * room.f_frsize / 2)
        };
        // Btrfs gives the room of what was removed back as it next writes.
        if !has_room()? && (places.sync_filesystem().is_err() || !has_room()?) {
            return Err("there is not enough room to install it".into());
        }
        let mut from = archive.try_clone().map_err(failed)?;
        io::Seek::rewind(&mut from).map_err(failed)?;
        io::copy(&mut from.take(facts.len()), &mut to).map_err(failed)?;
    }
    Ok(copy)
}

/// The SHA-256, in hex, and length of `archive`, read from its start.
fn archive_hash(archive: &File) -> Result<(String, u64), String> {
    let mut file = archive.try_clone().map_err(|e| format!("{e}"))?;
    io::Seek::seek(&mut file, io::SeekFrom::Start(0)).map_err(|e| format!("{e}"))?;
    let mut hasher = sums::Hasher::default();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut length = 0u64;
    loop {
        let n = file.read(&mut buffer).map_err(|e| format!("{e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        length += n as u64;
    }
    Ok((sums::hex(&hasher.finish()), length))
}

/// The rollover links of the checked bundle in `folder`, none if it has
/// no rollover file (ADR 0592).
fn read_rollover(folder: &Dir) -> Result<Vec<rollover::Link>, String> {
    let bytes = match folder.read(rollover::FILE, rollover::FILE_MAX) {
        Ok((bytes, _)) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("its {} file: {e}", rollover::FILE)),
    };
    let text =
        String::from_utf8(bytes).map_err(|_| format!("its {} file is not text", rollover::FILE))?;
    rollover::read(&text).map_err(|why| format!("its {} file: {why}", rollover::FILE))
}

/// What people said of the app of each binding `rebound` moved to `key`:
/// moved with it for a new key its publisher signed, forgotten for an ID
/// a catalog took (ADR 0592). Each move is a security event.
fn rebind_grants(
    shared: &Shared,
    trust: &Trust,
    id: &str,
    rebound: &[registry::Bound],
    key: &PublicKey,
) -> Result<(), String> {
    let mut grants = shared.grants();
    for old in rebound {
        let uid = match old.place {
            Place::User(uid) => Some(uid),
            Place::Everyone => None,
        };
        let changed = match trust {
            Trust::Takes { catalog, .. } => {
                audit!(
                    "{id} taken for {} from key {} by catalog {catalog}, which vouches for its \
                     publisher",
                    whom(old.place),
                    old.key.encoded()
                );
                grants.forget_key(uid, id, &old.key)
            }
            _ => {
                audit!(
                    "{id} moved for {} from key {} to key {}, as the old key signed",
                    whom(old.place),
                    old.key.encoded(),
                    key.encoded()
                );
                grants.move_key(uid, id, &old.key, key)
            }
        };
        for uid in changed {
            save_grants(&grants, uid)?;
        }
        let theirs = |who: u32| uid.is_none_or(|uid| uid == who);
        let kept = shared.openers.change(theirs, uid.is_none(), |choices| match trust {
            Trust::Takes { .. } => choices.forget_key(id, &old.key),
            _ => choices.move_key(id, &old.key, key),
        });
        let kept = match trust {
            Trust::Takes { .. } => kept.and(shared.added.forget_app(uid, id)),
            _ => kept,
        };
        // The app is installed, and opens what it opened once it is chosen
        // again.
        if let Err(why) = kept {
            eprintln!("bundled: what {id} was chosen to open, and what it added: {why}");
        }
    }
    Ok(())
}

/// The catalogs that list a file of `id` with this SHA-256 and length,
/// from the indexes they last gave, while those still vouch for it:
/// `from` first, when it is one.
fn listing(id: &str, sha256: &str, length: u64, from: Option<&str>) -> Vec<String> {
    let (catalogs, _) = read_catalogs();
    let now = tuf::time::now();
    let state = &PathBuf::from(state("catalogs"));
    let mut listed: Vec<String> = catalogs
        .iter()
        .filter(|c| !c.off)
        .filter(|c| {
            catalogs::read_index(state, &c.name)
                .is_some_and(|index| index.current(now) && index.lists(id, sha256, length))
        })
        .map(|c| c.name.clone())
        .collect();
    if let Some(from) = from
        && let Some(at) = listed.iter().position(|name| name == from)
    {
        let name = listed.remove(at);
        listed.insert(0, name);
    }
    listed
}

/// The catalogs whose index vouches for the publisher of `id`, from the
/// indexes they last gave, while those still vouch for it.
fn owners(id: &str) -> Vec<String> {
    let (catalogs, _) = read_catalogs();
    let now = tuf::time::now();
    let state = &PathBuf::from(state("catalogs"));
    catalogs
        .iter()
        .filter(|c| !c.off)
        .filter(|c| {
            catalogs::read_index(state, &c.name)
                .is_some_and(|index| index.current(now) && index.owns(id))
        })
        .map(|c| c.name.clone())
        .collect()
}

/// What stops an install, `why`: it ends the install with an error, but
/// for one that says it with the sheet, which keeps the first and goes on
/// that far.
fn stop(how: &How<'_>, refused: &mut Option<String>, why: String) -> Result<(), String> {
    if !how.says_what_stops() {
        return Err(why);
    }
    refused.get_or_insert(why);
    Ok(())
}

/// Why a bundle of the full ID `id` that needs Dukovo `needed` installs in no
/// place of the release `running`: it is an ID of an app that runs from its
/// developer's folder (ADR 1244), or the release is older ([`needs_newer`]).
fn installs_nowhere(id: &str, needed: OsVersion, running: &str) -> Option<String> {
    let of_a_folder = dkv::develop::check_id(id).err();
    let why = of_a_folder.or_else(|| needs_newer(needed, running))?;
    Some(format!("not installed: {why}"))
}

/// Why a bundle that needs Dukovo `needed` does not run on the release
/// `running`, as uname(2) says it, such as `1.0.0-alpha.1`, which counts as
/// 1.0.0. A release that does not read refuses nothing, as there is nothing
/// to hold the bundle to.
fn needs_newer(needed: OsVersion, running: &str) -> Option<String> {
    let numbers = running.split(['-', '+']).next().unwrap_or_default();
    let mut parts = numbers.split('.').map(str::parse::<u32>);
    let (Some(Ok(major)), Some(Ok(minor))) = (parts.next(), parts.next()) else {
        return None;
    };
    let patch = parts.next().and_then(Result::ok).unwrap_or(0);
    (needed > OsVersion(major, minor, patch))
        .then(|| format!("it needs Dukovo {needed} or newer, and this is {running}"))
}

fn install_in(
    shared: &Shared,
    mut talk: Option<&mut Connection>,
    asker: u32,
    archive: &File,
    to: &Unpacking<'_>,
    how: How<'_>,
) -> Result<String, String> {
    let Unpacking { place, places, path, working } = *to;
    let folder = places.dir_at(working).map_err(|e| format!("{path}/{working}: {e}"))?;
    let made = folder.stat().map_err(|e| format!("{path}/{working}: {e}"))?;
    if made.st_uid != 0 || made.st_mode & 0o7777 != 0o700 {
        return Err(format!("{path}/{working} changed as it was made"));
    }
    let report = confine::unpack_into(archive, &folder)?;
    // Checked again here, as the unpacker read what came from anywhere:
    // the signature, the list and every byte, and nothing else there.
    let unpacked = format!("{path}/{working}");
    let still = |what: &str| -> Result<(), String> {
        match places.stat_at(working) {
            Ok(Some(st)) if same(&st, &made) => Ok(()),
            _ => Err(format!("{unpacked} changed {what}")),
        }
    };
    still("as it was unpacked")?;
    let checked = signed::check_folder(Path::new(&unpacked))?;
    // A move to a new key, which the old key signed (ADR 0592): a file
    // of the checked folder, so its bytes are the signed list's.
    let links = read_rollover(&folder)?;
    still("as it was checked")?;
    // A bundle with a line is a bundle of its own, ID@LINE (ADR 0387).
    let id = checked.manifest.full_id();
    // The bundle this install replaces: a move to a line replaces the one
    // of the same ID with no line.
    let replaced = if how.moves { checked.manifest.id.0.as_str() } else { id.as_str() };
    if checked.key != report.key
        || checked.manifest.id.0 != report.id
        || checked.manifest.version.0 != report.version
    {
        return Err("the unpacker's report is not what it unpacked".into());
    }
    let list = fs::read(Path::new(&unpacked).join(sums::LIST)).map_err(|e| format!("{e}"))?;
    let list = sums::hex(&sums::sha256(&list));
    // The bytes a catalog may vouch for: those of the archive, which
    // the unpacked folder came from and has been checked against.
    let (sha256, length) = archive_hash(archive)?;
    if how.only.is_some_and(|only| only != sha256) {
        return Err("the file is not the one that was looked at: it changed".into());
    }
    let listed = listing(&id, &sha256, length, how.from);
    // The catalogs that vouch for the publisher of the ID (ADR 0592).
    let owners = owners(&id);
    let mut refused = None;
    let running = crate::util::uname().1;
    if let Some(why) = installs_nowhere(&id, checked.manifest.requires_os, &running) {
        stop(&how, &mut refused, why)?;
    }
    if let Some(why) = fonts::refusal(&checked.manifest, place) {
        stop(&how, &mut refused, why)?;
    }
    // A version a catalog or feed withdrew installs nowhere (ADR 0593).
    let withdrawn =
        withdrawn_refusal(&shared.lock(), place, &id, &checked.manifest.version.0, &sha256);
    if let Some(why) = withdrawn {
        stop(&how, &mut refused, why)?;
    }
    let system = if how.comes_with && how.from.is_none() {
        let catalog = shared.comes_with.catalog(&id, &checked.key);
        Some(catalog.ok_or("it is not signed by the key that the system lists for it")?)
    } else {
        None
    };
    let claim = registry::Claim {
        id: &id,
        key: &checked.key,
        listed: &listed,
        owners: &owners,
        links: &links,
        signed_at: checked.signed_at(),
        system,
    };
    if let Some(from) = how.from
        && listed.first().map(String::as_str) != Some(from)
    {
        let why = format!("catalog {from} does not list what was fetched from it");
        stop(&how, &mut refused, why)?;
    }
    let (trust, others, before) = {
        let registry = shared.lock();
        let trust = match registry.trust(place, asker, &claim) {
            // The sheet still says where the file is from.
            Err(why) if how.says_what_stops() => {
                refused.get_or_insert(why);
                how.from.map_or(Trust::Unknown, |from| Trust::Catalog {
                    name: from.into(),
                    since: None,
                })
            }
            trusted => trusted?,
        };
        // An ID taken from another key is a new install: the old
        // publisher's app goes, and nothing of it carries over.
        let before = registry
            .installed(place, replaced)
            .filter(|_| !matches!(trust, Trust::Takes { .. }))
            .map(|i| i.version.clone());
        // The bundle a move replaces adds the same commands, and goes.
        let mut others = commands_in_reach(&registry, place, &id);
        others.retain(|(_, whose)| whose != replaced);
        (trust, others, before)
    };
    for command in &checked.manifest.commands {
        let name = command.name.to_string();
        if Path::new("/system/commands").join(&name).exists() {
            stop(&how, &mut refused, format!("its command {name} is one of the system's"))?;
        }
        if let Some(other) = others.iter().find(|(c, _)| *c == name) {
            let why = format!("its command {name} is one {} already adds", other.1);
            stop(&how, &mut refused, why)?;
        }
    }
    // Services run for everyone, each by a name of its own (ADR 0385).
    if let Err(why) = check_services(&checked.manifest, place) {
        stop(&how, &mut refused, why)?;
    }
    // A program that would run as another system's stops at its first
    // call (ADR 0610): a native bundle built before Dukovo's note, above
    // all, which a newer system runs as Linux.
    let open = |path: &str| File::open(Path::new(&unpacked).join(path));
    let foreign = crate::bundles::foreign_programs(&checked.manifest, open);
    if let Some(why) = foreign.into_iter().next() {
        stop(&how, &mut refused, why)?;
    }
    // The sockets of other bundles it uses (ADR 0477): one it requires
    // and cannot have stops the install, saying why.
    let wanted = socket_uses(&shared.lock(), &checked.manifest, &checked.key);
    if let Some(why) = services::refusal(&wanted) {
        stop(&how, &mut refused, format!("not installed: {why}"))?;
    }
    // What it asks for that the version it replaces did not (ADR 0384).
    // One whose manifest cannot be read is taken to have asked for
    // nothing, so that the sheet is shown.
    let old =
        before.as_ref().and_then(|_| installed_manifest(&shared.lock(), place, replaced).ok());
    let mut more = match &before {
        Some(_) => asks_more(old.as_ref(), &checked.manifest),
        None => Vec::new(),
    };
    // A socket the person must approve, that the version before did not
    // use, is more than it asked for.
    if before.is_some() {
        for w in &wanted {
            let had = old.as_ref().is_some_and(|old| {
                old.uses.iter().any(|u| u.socket.as_ref().is_some_and(|s| s.0 == w.what()))
            });
            if matches!(w.outcome, services::Outcome::Ask(_)) && !had {
                more.push(format!("socket {}", w.what()));
            }
        }
    }
    if waits_for_yes(&how, &more) {
        return Err(format!(
            "{WAITS}{} did: {}",
            before.as_deref().unwrap_or_default(),
            more.join(", ")
        ));
    }
    let flaws = kept_flaws(&trust);
    let facts = Facts {
        manifest: &checked.manifest,
        key: &checked.key,
        trust: &trust,
        place,
        files: checked.files,
        bytes: checked.bytes,
        replaces: before.as_deref().map(|v| (v, more.as_slice())),
        flaws: flaws.as_ref(),
        all_flaws: false,
    };
    if how.sheet_only {
        let Some(talk) = talk else { return Err("a sheet is for somebody to read".into()) };
        let file = OfferedFile {
            catalog: how.from.unwrap_or_default(),
            sha256: &sha256,
            length,
            refusal: refused.as_deref(),
        };
        return send_sheet(shared, talk, asker, &facts, &wanted, &file);
    }
    if let Some(why) = refused {
        let talk = talk.ok_or("a sheet is for somebody to read")?;
        let file =
            OfferedFile { catalog: "", sha256: &sha256, length, refusal: Some(why.as_str()) };
        talk.send(&offered(shared, asker, &facts, &file)?).map_err(|e| format!("{e}"))?;
        return Err(why);
    }
    // A managed person installs what a manager allows (ADR 1113): a first
    // install, or an update that asks for more, is asked of authd, which
    // files an ask for their managers when their rule is to ask. An update
    // that asks for no more is of an app a manager allowed already.
    if let Place::User(uid) = place
        && !how.dry
        && (before.is_none() || !more.is_empty())
    {
        let asks_for =
            if before.is_some() { more.clone() } else { asks_more(None, &checked.manifest) };
        let wanted = Wanted {
            manifest: &checked.manifest,
            key: &checked.key,
            update: before.is_some(),
            asks_for,
            from_folder: false,
        };
        managed_check(uid, &wanted)?;
    }
    if how.dry {
        if more.is_empty() {
            return Err(tonight::CHECKED.into());
        }
        if let Some(talk) = talk.as_deref_mut() {
            let mut text = sheet::write(&facts);
            text.push_str(&services::socket_sheet(&wanted));
            talk.send(&Answer::Sheet(text)).map_err(|e| format!("{e}"))?;
        }
        return Err(format!(
            "not queued: it asks for more than {} did: {}; --yes queues it anyway",
            before.as_deref().unwrap_or_default(),
            more.join(", ")
        ));
    }
    if !how.update || !more.is_empty() || matches!(trust, Trust::Takes { .. }) {
        if let Some(talk) = talk.as_deref_mut() {
            let mut text = sheet::write(&facts);
            text.push_str(&services::socket_sheet(&wanted));
            talk.send(&Answer::Sheet(text)).map_err(|e| format!("{e}"))?;
        }
        if !how.yes {
            let Some(talk) = talk else {
                return Err("not installed: nobody was there to say yes".into());
            };
            if how.facts {
                let file = OfferedFile { catalog: "", sha256: &sha256, length, refusal: None };
                talk.send(&offered(shared, asker, &facts, &file)?).map_err(|e| format!("{e}"))?;
            }
            talk.send(&Answer::Question).map_err(|e| format!("{e}"))?;
            match talk.line(ANSWER_TIME).as_deref() {
                Ok("yes") => {}
                Ok(_) => return Err(AS_YOU_SAID.into()),
                Err(_) => return Err(NO_ANSWER.into()),
            }
        }
    }
    // Taken from another key (ADR 0592): the old publisher's app goes, with
    // its services' accounts, and its data is set aside, before this one's
    // accounts are made, so that none of them is the old app's.
    let aside = match &trust {
        Trust::Takes { .. } => take_over(shared, asker, place, &id, &how)?,
        _ => Vec::new(),
    };
    // Its services' accounts and data folders, before it is in place.
    make_accounts(&checked.manifest)?;
    seal(&folder, 0)?;
    set_root(&folder, 0o555).map_err(|e| format!("{unpacked}: {e}"))?;
    still("as it was sealed")?;
    let version = checked.manifest.version.0.clone();
    let mut registry = shared.lock();
    // Bound since? Another install may have come in between. Withdrawn
    // since? A read of a catalog may have.
    let trust = registry.trust(place, asker, &claim)?;
    if let Some(why) = withdrawn_refusal(&registry, place, &id, &version, &sha256) {
        return Err(why);
    }
    let when = util::now_ns() / 1_000_000_000;
    // Its folders' name, its for good from its first install (ADR 0930).
    registry.name(base_id(&id), when)?;
    let folder = new_name(shared, &registry, &id);
    let at = switch_in(places, path, working, (&id, &folder))?;
    match places.stat_at(&at) {
        Ok(Some(st)) if same(&st, &made) => {}
        _ => return Err(format!("{path}/{at} changed as it was installed")),
    }
    if place == Place::Everyone {
        // What the system finds by its ID's path is found there too.
        if let Err(e) = names::link_by_id(places, &id, &at) {
            eprintln!("bundled: no link at {path}/{id} to {at}: {e}");
        }
    }
    let previous = registry.installed(place, replaced).map(|i| i.version.clone());
    // trust said each binding to another key moves to this one. What the
    // old publisher's feed withdrew is not said of the new one's versions.
    let rebound = match trust {
        Trust::NewKey { old, .. } => {
            registry.same_maker(&id, &old, &checked.key);
            registry.rebind(place, &id, &checked.key, when)
        }
        Trust::Takes { .. } => {
            registry.forget_feed_withdrawals(place, &id);
            registry.rebind(place, &id, &checked.key, when)
        }
        _ => Vec::new(),
    };
    let now_installed =
        Installed { place, id: id.clone(), version: version.clone(), key: checked.key, list, when };
    // The bundle it moves from leaves the registry in the save that
    // records the line, so that no machine has both.
    let moved_from = if how.moves {
        registry.move_to_line(now_installed, trust.catalog()).map(|gone| gone.id)
    } else {
        registry.record(now_installed, trust.catalog());
        None
    };
    save(&registry)?;
    drop(registry);
    runs::changed(shared, place);
    let carried = moved_from
        .as_deref()
        .map_or_default(|from| carry_over(shared, (places, path), place, (from, &id)));
    rebind_grants(shared, &trust, &id, &rebound, &checked.key)?;
    let why = match &trust {
        Trust::Catalog { name, .. } => format!("from catalog {name}"),
        Trust::System { .. } => "which the system lists as coming with it".into(),
        Trust::Developer => "their developer key".into(),
        Trust::Bound { .. } | Trust::BoundForEveryone { .. } => "its key".into(),
        Trust::Unknown => "a key this computer did not know".into(),
        // No install's: `Registry::trust` does not know such keys.
        Trust::Added { from, .. } => format!("the key of {from}, for apps in folders"),
        Trust::NewKey { old, .. } => format!("a new key, which key {} moved it to", old.encoded()),
        Trust::Takes { catalog, old, .. } => format!(
            "from catalog {catalog}, which vouches for its publisher and took it from key {}",
            old.encoded()
        ),
    };
    let asked_by = match how.tonight {
        Some(by) => format!("bundled, as asked by {} for tonight", whom(Place::User(by))),
        None if how.comes_with => "as it comes with the system, bundled".into(),
        None if how.automatic => "updating by itself, bundled".into(),
        None => whom(Place::User(asker)),
    };
    let over = match (&previous, &moved_from) {
        (Some(v), Some(old)) => format!(" in place of {old} {v}"),
        (Some(v), None) => format!(" in place of {v}"),
        (None, _) => String::new(),
    };
    audit!(
        "{asked_by} installed {id} {version} for {}{over}, signed by key {} ({why})",
        whom(place),
        checked.key.encoded()
    );
    let source = match trust.catalog() {
        _ if how.comes_with => "with the system".into(),
        Some(name) => format!("from catalog {name}"),
        None if how.feed => "from its feed".into(),
        None => "from a file".into(),
    };
    let note = if how.tonight.is_some() { "as asked, in the window".into() } else { source };
    let note = match &moved_from {
        Some(old) => format!("moved from {old}, {note}"),
        None => note,
    };
    add_history(&Event {
        when,
        place,
        id: id.clone(),
        what: if previous.is_some() { What::Updated } else { What::Installed },
        from: previous.clone(),
        to: Some(version.clone()),
        by: how.tonight.or_else(|| (!how.automatic).then_some(asker)),
        note,
    });
    let whose = if place == Place::Everyone { "everyone" } else { "you" };
    let linked = make_links(&shared.lock(), place)
        .err()
        .map_or_default(|why| format!("; what it adds is not linked: {why}"));
    let ran = run_services((&checked.manifest, &at), old.as_ref(), &services::reaches(&wanted));
    let aside = if aside.is_empty() {
        String::new()
    } else {
        format!("; the data of the app it replaced is set aside in {}", aside.join(", "))
    };
    let base = linux_base_note(&shared.lock(), &checked.manifest, place);
    let what = match &moved_from {
        Some(old) => moved_said(old, &id, &version),
        None => format!("installed {id} {version}{over}"),
    };
    let installed = format!(
        "{what}, for {whose}{linked}{}{}{aside}{base}{carried}",
        services::skipped(&wanted),
        ran.said
    );
    // A new version of a service bundle proves itself, or the version it
    // replaced comes back, with its data (ADR 0386).
    if let (Some(from), Place::Everyone) = (&previous, place)
        && let Err(why) = health(&checked.manifest, &ran.started)
    {
        audit!("{id} {version} failed its health check: {why}; going back to {from}");
        let note = format!("{version} failed its health check: {why}");
        let back = Back { by: None, note, hold: true, from: Some(&version) };
        return Err(match go_back(shared, place, &id, &back) {
            Ok(back) => format!("{installed}; but {why}, so bundled {back}"),
            Err(e) => format!("{installed}; but {why}, and it could not go back: {e}"),
        });
    }
    // The app's copies running on the screens are told, so that they may
    // offer to restart into the new version.
    if previous.is_some() {
        crate::session::tell_updated(&id, &version);
    }
    Ok(installed)
}

/// What the install of a Linux bundle says when the Linux base its
/// programs run on (ADR 0625) is not installed where they find it: for
/// `place` or for everyone.
fn linux_base_note(registry: &Registry, manifest: &Manifest, place: Place) -> String {
    let base = crate::linux::BASE_ID;
    let found =
        [place, Place::Everyone].into_iter().any(|at| registry.installed(at, base).is_some());
    if manifest.runtime != manifest::bundle::Runtime::Linux || found {
        return String::new();
    }
    format!("; its programs are Linux programs, which need the Linux base: bundle install {base}")
}

/// The file whose sheet is read: the catalog that offered it, its SHA-256
/// in hex and length, and what stops its install, if anything does.
struct OfferedFile<'a> {
    catalog: &'a str,
    sha256: &'a str,
    length: u64,
    refusal: Option<&'a str>,
}

/// Sends the sheet of a file whose facts are `facts`, as an install shows
/// it, with what stops the install said after it, and then the same facts
/// as one JSON document.
fn send_sheet(
    shared: &Shared,
    talk: &mut Connection,
    asker: u32,
    facts: &Facts<'_>,
    wanted: &[services::Wanted],
    file: &OfferedFile<'_>,
) -> Result<String, String> {
    let mut text = sheet::write(facts);
    text.push_str(&services::socket_sheet(wanted));
    if let Some(why) = file.refusal {
        let _ = writeln!(text, "  It would not install: {why}");
    }
    talk.send(&Answer::Sheet(text)).map_err(|e| format!("{e}"))?;
    talk.send(&offered(shared, asker, facts, file)?).map_err(|e| format!("{e}"))?;
    Ok("its sheet".into())
}

/// The facts of a file that `asker` may install, as one JSON document.
fn offered(
    shared: &Shared,
    asker: u32,
    facts: &Facts<'_>,
    file: &OfferedFile<'_>,
) -> Result<Answer, String> {
    // The version the asker has, or else everyone has.
    let installed = {
        let registry = shared.lock();
        let id = facts.manifest.full_id();
        registry
            .installed(Place::User(asker), &id)
            .or_else(|| registry.installed(Place::Everyone, &id))
            .map(|i| i.version.clone())
    };
    let download = sheet::Download {
        catalog: file.catalog,
        sha256: file.sha256,
        bytes: file.length,
        installed: installed.as_deref(),
        refusal: file.refusal,
    };
    let document =
        crate::json::line(&sheet::offer(facts, &download)).map_err(|fail| fail.message)?;
    Ok(Answer::Document(document))
}

/// What each socket of another bundle that `manifest` uses comes to
/// (ADR 0477): the bundles it names, as installed for everyone, and
/// their keys.
fn socket_uses(registry: &Registry, manifest: &Manifest, key: &PublicKey) -> Vec<services::Wanted> {
    if manifest.services.is_empty() {
        return Vec::new();
    }
    services::wanted(manifest, key, |provider| {
        let installed = registry.installed(Place::Everyone, provider)?;
        let other = installed_manifest(registry, Place::Everyone, provider).ok()?;
        Some((other, installed.key))
    })
}

/// Checks that `manifest`'s services may be installed in `place` (ADR
/// 0385): for everyone only, as they run for no one, and each by a name
/// no service of the system's or of another bundle has.
fn check_services(manifest: &Manifest, place: Place) -> Result<(), String> {
    let id = &manifest.id.0;
    if manifest.services.is_empty() {
        return Ok(());
    }
    if place != Place::Everyone {
        return Err(format!(
            "{id} runs services, which run for everyone: an administrator installs it with \
             elevate bundle install --for-everyone"
        ));
    }
    for service in &manifest.services {
        let name = &service.name.0;
        match read_record(name) {
            Some(record) if record.id == *id => {}
            Some(record) => return Err(format!("its service {name} is {}'s", record.id)),
            None if Path::new(&services::file_path(name)).exists() => {
                return Err(format!("its service {name} is one of the system's"));
            }
            None => {}
        }
    }
    Ok(())
}

/// The record of service `name`'s file, if bundled wrote it.
pub(crate) fn read_record(name: &str) -> Option<Record> {
    let path = state(&format!("{}/{name}", services::RECORDS));
    Record::parse(&fs::read_to_string(path).ok()?)
}

/// The services bundled wrote files for, by name, with their records.
fn records() -> Vec<(String, Record)> {
    let Ok(entries) = fs::read_dir(state(services::RECORDS)) else { return Vec::new() };
    let mut all: Vec<(String, Record)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let record = read_record(&name)?;
            Some((name, record))
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// Makes the accounts of `manifest`'s services through authd(8), and
/// their data folders, each its account's alone (ADR 0385), and the
/// folders of `/shared` they only read that are not there (ADR 0491). An
/// account and a folder kept from an earlier install are taken up again.
fn make_accounts(manifest: &Manifest) -> Result<(), String> {
    if manifest.services.is_empty() {
        return Ok(());
    }
    let id = &manifest.id.0;
    make_folder(Path::new(services::DATA), 0o755)?;
    let bundle = format!("{}/{id}", services::DATA);
    match fs::symlink_metadata(&bundle) {
        Ok(st) if st.is_dir() && st.uid() == 0 => {}
        Ok(_) => return Err(format!("{bundle} is in the way: it is not bundled's")),
        Err(_) => make_folder(Path::new(&bundle), 0o755)?,
    }
    for name in services::accounts(manifest) {
        let home = services::data_folder(id, &name);
        let request = accounts::request::Request::Service {
            name: name.clone(),
            whose: id.clone(),
            home: home.clone(),
        };
        let answer = crate::account::ask(&request).map_err(|fail| fail.message)?;
        let number = match answer {
            accounts::request::Answer::Done(word) => word.parse::<u32>().ok(),
            accounts::request::Answer::Refused(why) => {
                return Err(format!("cannot make the account {name}: {why}"));
            }
        };
        let user = number
            .and_then(|uid| account(uid).ok())
            .ok_or_else(|| format!("authd made the account {name}, but it is not there"))?;
        match fs::symlink_metadata(&home) {
            Ok(st) if st.is_dir() && st.uid() == user.uid => continue,
            Ok(_) => return Err(format!("{home} is in the way: it is not {name}'s")),
            Err(_) => {}
        }
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&home)
            .and_then(|()| std::os::unix::fs::chown(&home, Some(user.uid), Some(user.gid)))
            .and_then(|()| fs::set_permissions(&home, fs::Permissions::from_mode(0o700)))
            .map_err(|e| format!("{home}: {e}"))?;
    }
    // The groups of the sockets it offers to its publisher's bundles and
    // to the programs people approve (ADR 0477).
    for group in services::socket_groups(manifest) {
        let request =
            accounts::request::Request::SocketGroup { name: group.clone(), whose: id.clone() };
        match crate::account::ask(&request).map_err(|fail| fail.message)? {
            accounts::request::Answer::Done(_) => {}
            accounts::request::Answer::Refused(why) => {
                return Err(format!("cannot make the group {group}: {why}"));
            }
        }
    }
    // The folders of /shared its services only read, made empty when they
    // are not there, so that each starts before what it reads is put there.
    for folder in services::read_folders(manifest) {
        if fs::symlink_metadata(&folder).is_err() {
            make_folder(Path::new(&folder), 0o755)?;
        }
    }
    Ok(())
}

/// Asks Spark to `verb` service `name`: what went wrong, if anything.
fn tell_spark(verb: &str, name: &str) -> Option<String> {
    tell_spark_line(&format!("{verb} {name}"))
}

/// Sends Spark the request `line`: what went wrong, if anything. An
/// answer that goes on after `ok:`, such as "; Spark keeps its sockets
/// open", is not a fault.
fn tell_spark_line(line: &str) -> Option<String> {
    match crate::power::request(line) {
        Ok(answer) => answer.strip_prefix("error: ").map(|why| why.trim_end().to_string()),
        Err(fail) => Some(fail.message),
    }
}

/// The request that stops `name` for an update: Spark keeps its sockets
/// open while the new version is put in place, so connections wait in
/// the backlog and none is refused (ADR 0477). Removing a bundle asks a
/// plain `stop`, which closes them.
fn stop_for_update(name: &str) -> String {
    format!("stop {name} --keep-sockets")
}

/// Whether a service in `state` has no process running: stopped, off,
/// done, failed, or, for one that starts at its first connection,
/// listening, where Spark holds its sockets and the next connection
/// starts it.
fn is_not_running(state: show::State) -> bool {
    matches!(
        state,
        show::State::Stopped
            | show::State::Disabled
            | show::State::Done
            | show::State::Failed
            | show::State::Listening
    )
}

/// What [`run_services`] did: what to say after the install's message,
/// and the services it started.
struct Ran {
    said: String,
    started: Vec<String>,
}

/// What bundled waits beyond the longest stop timeout of the services it
/// stops, for Spark to end what is left of them and to say so.
const STOP_MARGIN: Duration = Duration::from_secs(10);

/// How long the services whose manifests say `timeouts` have to stop
/// when bundled stops them, before it carries on: the longest of their
/// `stop.timeout`, 5 seconds for one that says none, and
/// [`STOP_MARGIN`], so that a service Spark is still waiting for, inside
/// its own timeout, is not given up on.
fn stop_time(timeouts: impl IntoIterator<Item = Option<u32>>) -> Duration {
    let longest = timeouts
        .into_iter()
        .map(|timeout| timeout.unwrap_or(manifest::service::STOP_TIMEOUT_DEFAULT))
        .max()
        .unwrap_or(manifest::service::STOP_TIMEOUT_DEFAULT);
    Duration::from_secs(u64::from(longest)) + STOP_MARGIN
}

/// How long the services of a new version have to pass their health
/// checks (ADR 0386, 0522).
const HEALTH_TIME: Duration = Duration::from_secs(60);

/// What Spark reports of each of `names`; nothing for one it does not
/// know.
fn service_reports(names: &[String]) -> Vec<show::Service> {
    let Ok(answer) = crate::power::request("show") else { return Vec::new() };
    let Ok(document) = show::parse(&answer) else { return Vec::new() };
    document.services.into_iter().filter(|service| names.contains(&service.name)).collect()
}

/// What Spark says each of `names` is doing; nothing for one it does not
/// know.
fn service_states(names: &[String]) -> Vec<(String, show::State)> {
    service_reports(names).into_iter().map(|service| (service.name, service.state)).collect()
}

/// Stops each of `names` and waits, up to `time` ([`stop_time`]), until
/// none runs: what went wrong, if anything.
fn stop_services(names: &[String], time: Duration) -> Option<String> {
    for name in names {
        if let Some(why) = tell_spark_line(&stop_for_update(name))
            && !why.starts_with("no service is called")
        {
            return Some(format!("its service {name} did not stop: {why}"));
        }
    }
    let deadline = Instant::now() + time;
    loop {
        let states = service_states(names);
        let running: Vec<&str> = states
            .iter()
            .filter(|(_, state)| !is_not_running(*state))
            .map(|(name, _)| name.as_str())
            .collect();
        if running.is_empty() {
            return None;
        }
        if Instant::now() >= deadline {
            return Some(format!("{} did not stop in time", running.join(", ")));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Brings the data of the account `account` of a bundle's services, its
/// folder in `data`, to `version`, which is about to run (ADR 0386):
/// what is to be said of it, if anything. bundled copies it as root, and
/// each copy keeps the owners of what it is of.
fn carry_service_data(data: &Path, account: &str, version: &str) -> Result<Option<String>, String> {
    let shown = data.display().to_string();
    let data = fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data)
        .and_then(|()| Dir::open(&shown))
        .map_err(|e| format!("{shown}: {e}"))?;
    let copy = snapshots::copier(&data, account, Copying { owners: true });
    snapshots::carry(&data, account, version, SystemTime::now(), &copy)
}

/// Writes the files of `manifest`'s services, installed for everyone in
/// its folder `at`, in place of those of `old`, the version it replaced,
/// if any (ADR 0385, 0386): takes away the services `old` ran that it
/// does not; stops the others `old` ran, so that the copy of their data
/// is whole; keeps a copy of each account's data as `old` left it, or,
/// going back to a version whose copy is kept, brings that back; writes
/// each file, but beside one an administrator changed, as
/// `NAME.toml.default`; and starts each that is enabled. What went wrong
/// is said after the install's message: the bundle is installed whatever
/// it is.
fn run_services(
    (manifest, at): (&Manifest, &str),
    old: Option<&Manifest>,
    reach: &[services::Reach],
) -> Ran {
    let id = &manifest.id.0;
    let mut said = String::new();
    let mut started = Vec::new();
    for (name, record) in records() {
        if record.id == *id
            && !manifest.services.iter().any(|s| s.name.0 == name)
            && let Some(why) = drop_service(&name)
        {
            let _ = write!(said, "; its old service {name} is not wholly removed: {why}");
        }
    }
    if let Some(old) = old {
        let ran: Vec<String> = old
            .services
            .iter()
            .map(|s| s.name.0.clone())
            .filter(|name| read_record(name).is_some_and(|r| r.id == *id))
            .collect();
        let time = stop_time(
            old.services
                .iter()
                .filter(|s| ran.contains(&s.name.0))
                .map(|s| s.stop.as_ref().and_then(|stop| stop.timeout)),
        );
        if let Some(why) = stop_services(&ran, time) {
            let _ = write!(said, "; {why}");
        }
    }
    let data = Path::new(services::DATA).join(id);
    for account in services::accounts(manifest) {
        match carry_service_data(&data, &account, &manifest.version.0) {
            Ok(None) => {}
            Ok(Some(done)) => {
                let _ = write!(said, "; the data of its account {done}");
            }
            Err(why) => {
                let _ = write!(said, "; the data of its account {account} is as it was: {why}");
            }
        }
    }
    let folder = format!("{EVERYONE}/{at}");
    for service in &manifest.services {
        let name = &service.name.0;
        let path = services::file_path(name);
        let record = read_record(name);
        let current = record.as_ref().and_then(|_| fs::read_to_string(&path).ok());
        // An administrator's enable or disable stays.
        let enabled = current.as_deref().and_then(services::enabled);
        // As does a file an administrator changed: the new one goes
        // beside it, and service check says what differs.
        let changed = matches!((&record, &current), (Some(r), Some(t)) if r.changed(t));
        let default = format!("{path}.default");
        let written =
            services::file_with(manifest, service, &folder, enabled, reach).and_then(|text| {
                let record = Record {
                    id: id.clone(),
                    account: services::account(service),
                    written: services::fingerprint(&text),
                };
                make_folder(Path::new(&state(services::RECORDS)), 0o700)?;
                if changed {
                    write_whole(&default, &text, 0o644)?;
                } else {
                    write_whole(&path, &text, 0o644)?;
                    let _ = fs::remove_file(&default);
                }
                write_whole(
                    &state(&format!("{}/{name}", services::RECORDS)),
                    &record.text(),
                    0o600,
                )?;
                Ok(())
            });
        if let Err(why) = written {
            let _ = write!(said, "; its service {name} cannot run: {why}");
            continue;
        }
        if changed {
            let _ = write!(
                said,
                "; its service {name} keeps the file an administrator changed, and the new one \
                 is {default}: service check {name} says what differs"
            );
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        if services::enabled(&text) != Some(true) {
            let _ = write!(
                said,
                "; its service {name} starts once an administrator enables it: elevate \
                 service {name} enable"
            );
            continue;
        }
        match tell_spark("start", name) {
            None => {
                let _ = write!(said, "; its service {name} runs");
                started.push(name.clone());
            }
            Some(why) => {
                let _ = write!(said, "; its service {name} did not start: {why}");
            }
        }
    }
    Ran { said, started }
}

/// Whether the services of `manifest` that were `started` work, within
/// [`HEALTH_TIME`] for all (ADR 0386, 0522). One whose manifest names a
/// health socket answers on it, in its account's live folder. One with a
/// health command and no socket, which has none to answer on, is running
/// with the last run of its command passed, as Spark reports it. A
/// service with neither is not checked. Why not, if one does not work.
fn health(manifest: &Manifest, started: &[String]) -> Result<(), String> {
    let deadline = Instant::now() + HEALTH_TIME;
    for service in &manifest.services {
        let name = &service.name.0;
        let Some(health) = service.health.as_ref().filter(|_| started.contains(name)) else {
            continue;
        };
        match (&health.socket, &health.command) {
            (Some(check), _) => {
                let folder = services::live_folder(&services::account(service));
                answers_on(name, &format!("{folder}/{check}"), deadline)?;
            }
            (None, Some(_)) => passes_its_check(name, deadline)?,
            (None, None) => {}
        }
    }
    Ok(())
}

/// Waits until service `name` answers on `socket`, up to `deadline`: why
/// not, if it does not.
fn answers_on(name: &str, socket: &str, deadline: Instant) -> Result<(), String> {
    loop {
        if UnixStream::connect(socket).is_ok() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "its service {name} did not answer at {socket} within {} seconds",
                HEALTH_TIME.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Waits until Spark reports service `name` running with its last health
/// check passed, up to `deadline`: why not, if it does not. A service that
/// ended for good does not get the time: it will not pass.
fn passes_its_check(name: &str, deadline: Instant) -> Result<(), String> {
    loop {
        let reports = service_reports(&[name.to_string()]);
        let still = match verdict(reports.first()) {
            Verdict::Works => return Ok(()),
            Verdict::Fails(why) => {
                return Err(format!("its service {name} did not pass its health check: it {why}"));
            }
            Verdict::Waits(why) => why,
        };
        if Instant::now() >= deadline {
            return Err(format!(
                "its service {name} did not pass its health check within {} seconds: it {still}",
                HEALTH_TIME.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Stops service `name` and takes its file and record away: what went
/// wrong, if anything.
fn drop_service(name: &str) -> Option<String> {
    let stopped = tell_spark("stop", name);
    let path = services::file_path(name);
    if let Err(e) = fs::remove_file(&path)
        && e.kind() != io::ErrorKind::NotFound
    {
        return Some(format!("{path}: {e}"));
    }
    let _ = fs::remove_file(state(&format!("{}/{name}", services::RECORDS)));
    // Spark's last good copy of it goes too (ADR 0591).
    if let Err(why) = crate::servicefiles::forget_good(name) {
        return Some(why);
    }
    stopped.filter(|why| !why.starts_with("no service is called"))
}

/// Stops and takes away the services of bundle `id`, installed for
/// everyone, with their accounts and live folders. Their data folder
/// `/shared/services/ID` stays, owned by the retired numbers, for a later
/// install to take up (ADR 0591); `purge` removes it too. What it did,
/// for the removal's message.
fn remove_services(id: &str, purge: bool) -> Result<String, String> {
    let mut accounts: Vec<String> = Vec::new();
    let mut said = String::new();
    for (name, record) in records() {
        if record.id != id {
            continue;
        }
        if let Some(why) = drop_service(&name) {
            let _ = write!(said, "; its service {name} is not wholly removed: {why}");
        }
        if !accounts.contains(&record.account) {
            accounts.push(record.account);
        }
    }
    for name in &accounts {
        let request = accounts::request::Request::Remove { name: name.clone() };
        match crate::account::ask(&request).map_err(|fail| fail.message)? {
            accounts::request::Answer::Done(_) => {}
            accounts::request::Answer::Refused(why) => {
                let _ = write!(said, "; its account {name} is not removed: {why}");
            }
        }
        // Its live folder too, which Spark made the account's: left, it
        // would stay the removed account's, and a later install's account
        // could not write its sockets or its pid file there.
        let live = services::live_folder(name);
        match fs::remove_dir_all(&live) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                let _ = write!(said, "; {live} is not removed: {e}");
            }
        }
    }
    let data = format!("{}/{id}", services::DATA);
    let kept = fs::symlink_metadata(&data).is_ok_and(|st| st.is_dir() && st.uid() == 0);
    if purge {
        if kept {
            fs::remove_dir_all(&data).map_err(|e| format!("{data}: {e}"))?;
        }
        if !accounts.is_empty() {
            let _ = write!(said, ", with its services' accounts and data");
        }
    } else if kept {
        let _ = write!(said, "; its services' data stays in {data}, for --purge to remove");
    }
    Ok(said)
}

/// The name the version a bundle replaced is kept by, beside its folder,
/// `folder`.
fn previous_name(folder: &str) -> String {
    format!(".previous-{folder}")
}

/// Puts the sealed folder `working` in `places` in place of the bundle
/// `id`, whose folder, if it is there, is kept as the version it replaced
/// (ADR 0384), in place of the one kept before. Its folder is the one its
/// ID names where a folder has it, else `folder`, its folder name (ADR
/// 0930), which nothing may have that is not bundled's, as `working` is.
/// Each step is a rename in the one folder, done under the registry's
/// lock, so a run finds the old version or the new, recorded as it is.
/// The name of its folder.
fn switch_in(
    places: &Dir,
    path: &str,
    working: &str,
    (id, folder): (&str, &str),
) -> Result<String, String> {
    let at = names::entry(places, id, folder).map_err(|e| format!("{path}/{id}: {e}"))?;
    let kept = previous_name(&at);
    let mut gone = None;
    let bundleds = places.stat_at(working).map_err(|e| format!("{path}/{working}: {e}"))?;
    let bundleds = bundleds.ok_or_else(|| format!("{path}/{working} is gone"))?.st_uid;
    if let Some(st) = places.stat_at(&at).map_err(|e| format!("{path}/{at}: {e}"))? {
        if st.st_uid != bundleds {
            return Err(format!(
                "{path}/{at} is in the way: it is not bundled's, so move it elsewhere and install \
                 again"
            ));
        }
        match places.stat_at(&kept).map_err(|e| format!("{path}/{kept}: {e}"))? {
            Some(st) if st.st_uid == 0 => {
                let old = working_name("removing")?;
                places.rename(&kept, &old).map_err(|e| format!("{path}/{kept}: {e}"))?;
                gone = Some(old);
            }
            Some(_) => {
                return Err(format!("{path}/{kept} is in the way: it is not bundled's"));
            }
            None => {}
        }
        places.rename(&at, &kept).map_err(|e| format!("{path}/{at}: {e}"))?;
    }
    if let Err(e) = places.rename(working, &at) {
        let _ = places.rename(&kept, &at);
        return Err(format!("{path}/{at}: {e}"));
    }
    if let Some(old) = gone {
        let _ = places.remove_tree(&old, 0);
    }
    Ok(at)
}

/// The permissions `new` asks for that `old` did not, or asks for more
/// of: more folders or apps, or other ports; and a command that runs
/// with the person's access that `old` did not have.
fn asks_more(old: Option<&Manifest>, new: &Manifest) -> Vec<String> {
    let mut more = Vec::new();
    for (name, request) in new.permissions.iter() {
        let wider = match old.and_then(|old| old.permissions.get(name)) {
            None => true,
            Some(was) => {
                !grants::covers(&grants::words(was), &grants::words(request))
                    || request.ports.iter().any(|p| !was.ports.contains(p))
            }
        };
        if wider {
            more.push(name.to_string());
        }
    }
    let yours = |m: &Manifest| -> Vec<String> {
        m.commands
            .iter()
            .filter(|c| c.runs_with == RunsWith::YourAccess)
            .map(|c| c.name.to_string())
            .collect()
    };
    let was = old.map_or_default(yours);
    if yours(new).iter().any(|c| !was.contains(c)) {
        more.push(grants::YOUR_ACCESS.into());
    }
    // A service runs for no one, from boot: one more is more.
    let ran = |name: &str| old.is_some_and(|old| old.services.iter().any(|s| s.name.0 == name));
    if new.services.iter().any(|s| !ran(&s.name.0)) {
        more.push(sheet::SERVICES.into());
    }
    more
}

/// Adds `event` to the history; one that cannot be written is said.
fn add_history(event: &Event) {
    if let Err(e) = history::add(&state(history::HISTORY), event) {
        eprintln!("bundled: the history: {e}");
    }
}

/// The commands of the bundles in reach of `place` but `id`, and whose.
fn commands_in_reach(registry: &Registry, place: Place, id: &str) -> Vec<(String, String)> {
    let mut commands = Vec::new();
    for installed in &registry.installed {
        let reach = installed.place == place || installed.place == Place::Everyone;
        // The lines of an ID may add the same commands (ADR 0387).
        let line_of_it =
            id.contains('@') && installed.id.contains('@') && base_id(&installed.id) == base_id(id);
        if !reach || installed.id == id || line_of_it {
            continue;
        }
        if let Ok(manifest) = installed_manifest(registry, installed.place, &installed.id) {
            for command in &manifest.commands {
                commands.push((command.name.to_string(), installed.id.clone()));
            }
        }
    }
    commands
}

/// The commands of the bundles installed in `place` that `of` is true for
/// by their manifests, and each command
/// of a line a second time as `NAME-LINE`, which runs that line (ADR
/// 0387). A stopped one's stay, to say why it does not run (ADR 0593).
fn commands_of(registry: &Registry, place: Place, of: impl Fn(&Manifest) -> bool) -> Vec<String> {
    let mut commands: Vec<String> = registry
        .installed
        .iter()
        .filter(|i| i.place == place)
        .filter_map(|i| installed_manifest(registry, i.place, &i.id).ok())
        .filter(of)
        .flat_map(|m| {
            let line = m.line.map(|l| l.0);
            m.commands.into_iter().flat_map(move |c| {
                let name = c.name.to_string();
                let lined = line.as_ref().map(|line| format!("{name}-{line}"));
                std::iter::once(name).chain(lined)
            })
        })
        .collect();
    commands.sort();
    commands.dedup();
    commands
}

/// Links what the bundles of `place` add: their commands, and in the place
/// for everyone the fonts they bring. Where one fails the other is
/// linked all the same.
fn make_links(registry: &Registry, place: Place) -> Result<(), String> {
    let commands = link_commands(registry, place);
    let fonts = if place == Place::Everyone { fonts::link(registry) } else { Ok(()) };
    commands.and(fonts)
}

/// Makes the `commands` folder of `place` hold a link to [`LAUNCHER`] by
/// each command of its bundles, the list [`REACHING`], and nothing else:
/// root's, mode 0755, made if it is not there. A `commands` there that is
/// not a folder of root's is not bundled's, and bundled links nothing in it.
fn link_commands(registry: &Registry, place: Place) -> Result<(), String> {
    let (places, path) = open_place(place)?;
    let folder = format!("{path}/{COMMANDS}");
    match places.stat_at(COMMANDS).map_err(|e| format!("{folder}: {e}"))? {
        None => {
            places.make(COMMANDS, 0o755).map_err(|e| format!("{folder}: {e}"))?;
            let made = places.dir_at(COMMANDS).map_err(|e| format!("{folder}: {e}"))?;
            set_root(&made, 0o755).map_err(|e| format!("{folder}: {e}"))?;
        }
        Some(st) if st.st_mode & libc::S_IFMT == libc::S_IFDIR && st.st_uid == 0 => {}
        Some(_) => return Err(format!("{folder} is not bundled's, so it links nothing there")),
    }
    let links = places.dir_at(COMMANDS).map_err(|e| format!("{folder}: {e}"))?;
    let st = links.stat().map_err(|e| format!("{folder}: {e}"))?;
    if st.st_uid != 0 {
        return Err(format!("{folder} changed as it was opened"));
    }
    let reaching = commands_of(registry, place, |manifest| manifest.arguments_reach_data);
    list_reaching(&links, &reaching).map_err(|e| format!("{folder}/{REACHING}: {e}"))?;
    let mut wanted = commands_of(registry, place, |_| true);
    let system = Dir::open(SYSTEM_COMMANDS).and_then(|d| d.names()).unwrap_or_default();
    wanted.extend(
        add_on_commands(registry, place)
            .into_iter()
            .map(|a| a.name)
            .filter(|name| !system.contains(name)),
    );
    wanted.sort();
    wanted.dedup();
    for name in links.names().map_err(|e| format!("{folder}: {e}"))? {
        let target = links.read_link(&name).map_err(|e| format!("{folder}/{name}: {e}"))?;
        let keep =
            wanted.contains(&name) && target.as_ref().is_some_and(|target| target == LAUNCHER);
        if target.is_some() && !keep {
            links.unlink(&name).map_err(|e| format!("{folder}/{name}: {e}"))?;
        }
    }
    for name in &wanted {
        if links.stat_at(name).map_err(|e| format!("{folder}/{name}: {e}"))?.is_none() {
            links.symlink(LAUNCHER, name).map_err(|e| format!("{folder}/{name}: {e}"))?;
        }
    }
    Ok(())
}

/// Has the [`COMMANDS`] folder `links` list `names` in [`REACHING`], whole
/// or as before.
fn list_reaching(links: &Dir, names: &[String]) -> io::Result<()> {
    if names.is_empty() {
        return match links.unlink(REACHING) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        };
    }
    let new = format!("{REACHING}.new");
    // One that a stop left behind is not written on.
    match links.unlink(&new) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = File::from(links.create_new(&new, 0o644)?);
    for name in names {
        writeln!(file, "{name}")?;
    }
    // Whatever mask bundled runs with, a person's shell reads it.
    sysapi::fs::set_mode(&file, 0o644)?;
    file.sync_all()?;
    links.rename(&new, REACHING)
}

/// Whose add-ons `asker`'s are: an administrator's are everyone's (ADR
/// 0388).
fn add_on_place(asker: u32) -> Place {
    if asker == 0 { Place::Everyone } else { Place::User(asker) }
}

/// A line with add-ons (ADR 0388).
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct AddOnLine {
    /// Its full ID.
    id: String,
    /// The folder in its add-ons that holds commands.
    commands: String,
    /// Its programs are Linux programs, and so are its add-ons (ADR 0625).
    linux: bool,
}

/// The lines with add-ons in reach of `place`, by full ID; none of a
/// stopped line (ADR 0593).
fn add_on_lines(registry: &Registry, place: Place) -> Vec<AddOnLine> {
    let mut lines: Vec<AddOnLine> = Vec::new();
    for at in [place, Place::Everyone] {
        for installed in registry.installed.iter().filter(|i| i.place == at && i.id.contains('@')) {
            if lines.iter().any(|line| line.id == installed.id)
                || registry.stopped(at, &installed.id).is_some()
            {
                continue;
            }
            if let Ok(manifest) = installed_manifest(registry, installed.place, &installed.id)
                && let Some(add_ons) = manifest.add_ons
            {
                lines.push(AddOnLine {
                    id: installed.id.clone(),
                    commands: add_ons.commands.0,
                    linux: manifest.runtime == manifest::bundle::Runtime::Linux,
                });
            }
        }
    }
    lines.sort();
    lines
}

/// Opens the folder `inner` of the add-ons of line `id` in `place`, each
/// part its owner's and not a link: it, and its path. The line's own
/// folder is by its ID where a folder has it, else by its folder name
/// `folder` (ADR 0930).
fn add_ons_folder(
    place: Place,
    (id, folder): (&str, &str),
    inner: &str,
) -> Result<(Dir, String), String> {
    let (places, path) = open_place(place)?;
    let owner = place_folder(place)?.1;
    let mut path = format!("{path}/{ADD_ONS}");
    let mut dir = places.dir_at(ADD_ONS).map_err(|e| format!("{path}: {e}"))?;
    let line = names::entry(&dir, id, folder).map_err(|e| format!("{path}: {e}"))?;
    for part in std::iter::once(line.as_str()).chain(inner.split('/')) {
        if dir.stat().map_err(|e| format!("{path}: {e}"))?.st_uid != owner {
            return Err(format!("{path} is not its owner's"));
        }
        path = format!("{path}/{part}");
        dir = dir.dir_at(part).map_err(|e| format!("{path}: {e}"))?;
    }
    if dir.stat().map_err(|e| format!("{path}: {e}"))?.st_uid != owner {
        return Err(format!("{path} is not its owner's"));
    }
    Ok((dir, path))
}

/// The commands of the add-ons of `place` (ADR 0388): each one's name,
/// line and path, by name; of two lines' commands of one name, the line
/// first by full ID. Only names a command may have, and nothing of a
/// folder that is not its owner's.
fn add_on_commands(registry: &Registry, place: Place) -> Vec<AddOnCommand> {
    let mut commands: Vec<AddOnCommand> = Vec::new();
    for line in add_on_lines(registry, place) {
        let folder = registry.folder_of(&line.id);
        let Ok((dir, path)) = add_ons_folder(place, (&line.id, &folder), &line.commands) else {
            continue;
        };
        for name in dir.names().unwrap_or_default() {
            let free = !commands.iter().any(|c| c.name == name);
            if free && manifest::bundle::check_command_name(&name).is_ok() {
                let path = format!("{path}/{name}");
                commands.push(AddOnCommand { name, id: line.id.clone(), path, linux: line.linux });
            }
        }
    }
    commands.sort();
    commands
}

/// A command of a line's add-ons: its name, its line's full ID, its path,
/// and whether the line is a Linux one.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct AddOnCommand {
    name: String,
    id: String,
    path: String,
    linux: bool,
}

/// The add-on command `name` that `asker` runs: their own before
/// everyone's (ADR 0388).
fn add_on(registry: &Registry, asker: u32, name: &str) -> Option<AddOn> {
    let places =
        if asker == 0 { vec![Place::Everyone] } else { vec![Place::User(asker), Place::Everyone] };
    places.into_iter().find_map(|place| {
        add_on_commands(registry, place).into_iter().find(|c| c.name == name).map(|c| AddOn {
            place,
            id: c.id,
            path: c.path,
            linux: c.linux,
        })
    })
}

/// Removes the add-ons of line `id` in `place`, by its ID or its folder
/// name `named` (ADR 0930), with the link its ID names where they moved
/// to its name: where they were, if they were.
fn remove_add_ons(place: Place, (id, named): (&str, &str)) -> Result<Option<String>, String> {
    let (places, path) = open_place(place)?;
    let owner = place_folder(place)?.1;
    let folder = format!("{path}/{ADD_ONS}");
    let Ok(add_ons) = places.dir_at(ADD_ONS) else { return Ok(None) };
    if add_ons.stat().map_err(|e| format!("{folder}: {e}"))?.st_uid != owner {
        return Err(format!("{folder} is not its owner's"));
    }
    let at = names::entry(&add_ons, id, named).map_err(|e| format!("{folder}: {e}"))?;
    if add_ons.read_link(id).is_ok_and(|link| link.is_some()) {
        add_ons.unlink(id).map_err(|e| format!("{folder}/{id}: {e}"))?;
    }
    if add_ons.stat_at(&at).map_err(|e| format!("{folder}/{at}: {e}"))?.is_none() {
        return Ok(None);
    }
    add_ons.remove_tree(&at, 0).map_err(|e| format!("{folder}/{at}: {e}"))?;
    Ok(Some(format!("{folder}/{at}")))
}

/// The lines of the ID that `name` names, installed for `asker` or for
/// everyone: `name` is the ID, or a command one of its lines adds, the
/// asker's own before everyone's (ADR 0387). For a command, only the
/// lines that add it: `python3.12` is the 3.12 line's alone, where
/// `python3` is every line's. `None` when no line is.
fn lines_of(registry: &Registry, asker: u32, name: &str) -> Option<Lines> {
    let places = [Place::User(asker), Place::Everyone];
    let in_reach =
        || registry.installed.iter().filter(|i| places.contains(&i.place) && i.id.contains('@'));
    let adds = |m: &manifest::bundle::Manifest| m.commands.iter().any(|c| c.name == *name);
    let named = |i: &Installed| {
        base_id(&i.id) == name
            || installed_manifest(registry, i.place, &i.id).is_ok_and(|m| adds(&m))
    };
    let first = places
        .iter()
        .find_map(|place| in_reach().filter(|i| i.place == *place).find(|i| named(i)))?;
    let id = base_id(&first.id).to_string();
    let by_command = id != name;
    let mut lines: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for installed in in_reach().filter(|i| base_id(&i.id) == id) {
        let Ok(manifest) = installed_manifest(registry, installed.place, &installed.id) else {
            continue;
        };
        if by_command && !adds(&manifest) {
            continue;
        }
        let Some(line) = manifest.line.map(|l| l.0) else { continue };
        if !lines.contains(&line) {
            lines.push(line);
        }
        for file in manifest.line_files {
            if !files.contains(&file.0) {
                files.push(file.0);
            }
        }
    }
    lines.sort_by(|a, b| catalogs::compare_versions(a, b));
    let default = |place| registry.default_line(place, &id).map(String::from);
    let mine = if asker == 0 { None } else { default(Place::User(asker)) };
    let everyone = default(Place::Everyone);
    Some(Lines { id, lines, files, mine, everyone })
}

/// `bundle default NAME [LINE]`: makes `line` the line of the ID `name`
/// names that runs unless a project asks for another, the asker's or
/// everyone's, or forgets it (ADR 0387).
fn set_default(
    shared: &Shared,
    asker: u32,
    name: &str,
    line: Option<&str>,
    everyone: bool,
) -> Result<String, String> {
    if everyone && asker != 0 {
        return Err("everyone's default line is an administrator's to set: run elevate bundle \
                    default --for-everyone"
            .into());
    }
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let mut registry = shared.lock();
    let lines = lines_of(&registry, asker, name)
        .ok_or_else(|| format!("no line of {name} is installed"))?;
    let id = lines.id;
    if let Some(line) = line {
        let full = format!("{id}@{line}");
        let there = if everyone {
            registry.installed(Place::Everyone, &full).is_some()
        } else {
            lines.lines.iter().any(|l| l == line)
        };
        if !there {
            let whom = if everyone { " for everyone" } else { "" };
            return Err(format!("{full} is not installed{whom}"));
        }
    }
    registry.set_default_line(place, &id, line);
    save(&registry)?;
    drop(registry);
    let whose = if everyone { "everyone's" } else { "your" };
    if everyone {
        audit!("root made {} everyone's default line of {id}", line.unwrap_or("none"));
    }
    Ok(match line {
        Some(line) => format!("{line} is {whose} default line of {id}"),
        None if everyone => format!("{id} has no default line for everyone now"),
        None => format!("{id} has no default line for you now"),
    })
}

/// `request` with each word that names a bundle of the asker's or
/// everyone's turned into its full ID ([`installed_id`]), so that what
/// serves it sees full IDs as before (ADR 0931). The word of `get` and
/// `sheet` is a catalog's, which [`fetch_newest`] finds; that of `run`
/// stays a word unless it names a folder ([`to_run`]).
fn by_full_id(registry: &Registry, asker: u32, request: Request) -> Result<Request, String> {
    let id = |word: String| installed_id(registry, asker, &word);
    let ids = |words: Vec<String>| words.into_iter().map(id).collect::<Result<Vec<_>, _>>();
    Ok(match request {
        Request::Info { id: word, json } => Request::Info { id: id(word)?, json },
        Request::Remove { id: word, everyone, purge } => {
            Request::Remove { id: id(word)?, everyone, purge }
        }
        Request::Grant { id: word, permission, words } => {
            Request::Grant { id: id(word)?, permission, words }
        }
        Request::Revoke { id: word, permission } => Request::Revoke { id: id(word)?, permission },
        Request::Update { ids: words, everyone, check, yes, unasked } => {
            Request::Update { ids: ids(words)?, everyone, check, yes, unasked }
        }
        Request::Rollback { id: word, everyone } => Request::Rollback { id: id(word)?, everyone },
        Request::Forget { id: word, everyone } => Request::Forget { id: id(word)?, everyone },
        Request::Hold { id: word, everyone, on, by, why } => {
            Request::Hold { id: id(word)?, everyone, on, by, why }
        }
        Request::Tonight { ids: words, on, yes, by } => {
            Request::Tonight { ids: ids(words)?, on, yes, by }
        }
        Request::History { id: Some(word) } => Request::History { id: Some(id(word)?) },
        Request::Run { find: Find::Id(word) } => {
            Request::Run { find: to_run(registry, asker, word) }
        }
        request => request,
    })
}

/// The bundles of `asker` and everyone's.
fn in_reach(registry: &Registry, asker: u32) -> impl Iterator<Item = &Installed> {
    registry
        .installed
        .iter()
        .filter(move |i| i.place == Place::User(asker) || i.place == Place::Everyone)
}

/// The app whose folder's name is `word`: one `asker` runs from their folder,
/// else a bundle of theirs or of everyone's.
fn by_folder<'a>(registry: &'a Registry, asker: u32, word: &str) -> Option<&'a Installed> {
    let developed = registry.developing.apps_of(asker).map(|one| &one.app);
    developed.chain(in_reach(registry, asker)).find(|i| registry.folder_of(&i.id) == word)
}

/// The full ID that `word` names, of the bundles of `asker` and
/// everyone's (ADR 0931): itself, when it is one; else that of the bundle
/// whose folder it names; else that of the one bundle that adds it as a
/// command; else an ID bound to a key there whose folder it would name,
/// as one removed with its data kept is.
///
/// # Errors
///
/// When it names none of these, or is a command of more than one.
fn installed_id(registry: &Registry, asker: u32, word: &str) -> Result<String, String> {
    if manifest::bundle::check_full_id(word).is_ok() {
        return Ok(word.into());
    }
    if let Some(app) = by_folder(registry, asker, word) {
        return Ok(app.id.clone());
    }
    let adds = |i: &&Installed| {
        installed_manifest(registry, i.place, &i.id)
            .is_ok_and(|m| m.commands.iter().any(|c| c.name == *word))
    };
    let mut adding: Vec<&str> =
        in_reach(registry, asker).filter(adds).map(|i| i.id.as_str()).collect();
    adding.sort_unstable();
    adding.dedup();
    match adding.as_slice() {
        [id] => return Ok((*id).into()),
        [] => {}
        several => {
            return Err(format!(
                "{word} is a command of {}: name one by its ID",
                several.join(" and ")
            ));
        }
    }
    registry
        .bound
        .iter()
        .filter(|b| b.place == Place::User(asker) || b.place == Place::Everyone)
        .find(|b| registry.folder_of(&b.id) == word)
        .map(|b| b.id.clone())
        .ok_or_else(|| {
            format!("{word}: no bundle of yours or everyone's has that ID, folder or command")
        })
}

/// What `run`'s word finds (ADR 0931): the bundle of an ID, or of the
/// folder it names, else the bundle that adds it as a command, which
/// [`find`] chooses among lines.
fn to_run(registry: &Registry, asker: u32, word: String) -> Find {
    if manifest::bundle::check_full_id(&word).is_ok() {
        return Find::Id(word);
    }
    match by_folder(registry, asker, &word) {
        Some(app) => Find::Id(app.id.clone()),
        None => Find::Command(word),
    }
}

/// The bundle to run that `find` names, the asker's own before
/// everyone's, and what bundled recorded of it; or, when it names an ID
/// or a command that several lines of an ID have, those lines, for the
/// asker to choose from (ADR 0387). An app they run from its folder is
/// found by its ID alone, and never by a command.
fn find(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    find: &Find,
) -> Result<String, String> {
    if let Find::Id(id) = find
        && let Some((one, _)) = develop::again(shared, asker, id, develop::Files::Listed)?
    {
        let found = from_folder(shared, &shared.lock(), &one);
        return send_found(shared, connection, asker, found, &one.app);
    }
    let found = {
        let registry = shared.lock();
        let places = [Place::User(asker), Place::Everyone];
        let first = |matches: &dyn Fn(&Installed) -> bool| {
            places.iter().find_map(|place| {
                registry.installed.iter().filter(|i| i.place == *place).find(|i| matches(i))
            })
        };
        let adds = |i: &Installed, name: &str| {
            installed_manifest(&registry, i.place, &i.id)
                .is_ok_and(|m| m.commands.iter().any(|c| c.name == *name))
        };
        let exact = match find {
            Find::Id(id) => first(&|i| i.id == *id),
            Find::Command(name) => first(&|i| adds(i, name)),
        };
        let name = match find {
            Find::Id(id) => id,
            Find::Command(name) => name,
        };
        let lines = match find {
            Find::Id(id) if exact.is_some() || id.contains('@') => None,
            Find::Command(_) if exact.is_some_and(|i| !i.id.contains('@')) => None,
            _ => lines_of(&registry, asker, name).filter(|l| l.lines.len() > 1),
        };
        if let Some(lines) = lines {
            connection.send(&Answer::Lines(lines)).map_err(|e| format!("{e}"))?;
            return Ok("choose a line".into());
        }
        // An ID with one line installed, or NAME-LINE, a command of a line.
        let one = || match find {
            Find::Id(id) => first(&|i| base_id(&i.id) == id && i.id.contains('@')),
            Find::Command(name) => first(&|i| {
                i.id.split_once('@').is_some_and(|(_, line)| {
                    name.strip_suffix(line)
                        .and_then(|rest| rest.strip_suffix('-'))
                        .is_some_and(|command| adds(i, command))
                })
            }),
        };
        exact.or_else(one).cloned()
    };
    let Some(installed) = found else {
        return Err(match find {
            Find::Id(id) => format!("{id} is not installed"),
            Find::Command(name) => {
                // A command of a line's add-ons (ADR 0388); a link to one
                // that went goes too.
                let registry = shared.lock();
                if let Some(add_on) = add_on(&registry, asker, name) {
                    let id = add_on.id.clone();
                    connection.send(&Answer::AddOn(add_on)).map_err(|e| format!("{e}"))?;
                    return Ok(format!("{name}, an add-on of {id}"));
                }
                let _ = link_commands(&registry, add_on_place(asker));
                format!("no bundle installed adds the command {name}")
            }
        });
    };
    let found = runnable(shared, &shared.lock(), &installed)?;
    send_found(shared, connection, asker, found, &installed)
}

/// Sends `asker` what was `found` of `installed`, and what they said of its
/// permissions.
fn send_found(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    found: Found,
    installed: &Installed,
) -> Result<String, String> {
    connection.send(&Answer::Found(found)).map_err(|e| format!("{e}"))?;
    send_grants(shared, connection, asker, installed)?;
    Ok(format!("{} {}", installed.id, installed.version))
}

/// What a runner needs to know of the bundle `installed`, which may run.
fn runnable(shared: &Shared, registry: &Registry, installed: &Installed) -> Result<Found, String> {
    if let Some(why) = stopped_refusal(registry, installed) {
        return Err(why);
    }
    let (_, folder) = bundle_folder(registry, installed.place, &installed.id)?;
    Ok(Found {
        place: installed.place,
        id: installed.id.clone(),
        key: installed.key,
        list: installed.list.clone(),
        folder,
        name: new_name(shared, registry, &installed.id),
        developed: None,
    })
}

/// What a runner needs to know of the app `one`, whose folder was just
/// checked.
fn from_folder(shared: &Shared, registry: &Registry, one: &Developed) -> Found {
    let app = &one.app;
    Found {
        place: app.place,
        id: app.id.clone(),
        key: app.key,
        list: app.list.clone(),
        folder: registry.folder_of(&app.id),
        name: new_name(shared, registry, &app.id),
        developed: Some(one.path.clone()),
    }
}

/// Answers the folder names of the apps `ids` that are installed for
/// `asker` or for everyone, or were, and have names (ADR 0930): what a run
/// given other apps' data, or reach(1), finds their folders by. It says
/// nothing of another person's apps.
fn folders(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    ids: &[String],
) -> Result<String, String> {
    let registry = shared.lock();
    let mut named = 0;
    for id in ids.iter().filter(|id| is_named(&registry, asker, id)) {
        let name = new_name(shared, &registry, id);
        connection.send(&Answer::Folder { id: id.clone(), name }).map_err(|e| format!("{e}"))?;
        named += 1;
    }
    Ok(format!("{named} folders"))
}

/// Whether the app `id` is installed for the account `uid` or for everyone,
/// or was, or runs from a folder of theirs, and has a name.
fn is_named(registry: &Registry, uid: u32, id: &str) -> bool {
    let places = [Place::User(uid), Place::Everyone];
    let known = registry.developed(uid, id).is_some()
        || places.iter().any(|place| registry.bound(*place, id).is_some());
    known && registry.name_of(base_id(id)).is_some()
}

/// Sends what `asker` said of the permissions of `app`.
fn send_grants(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    app: &Installed,
) -> Result<(), String> {
    for grant in shared.said(asker, app) {
        connection.send(&Answer::Granted(grant)).map_err(|e| format!("{e}"))?;
    }
    Ok(())
}

/// The name the new folders of the full ID `id` take, its data's and its
/// add-ons': its folder name where names are in force, else the ID (ADR
/// 0930).
fn new_name(shared: &Shared, registry: &Registry, id: &str) -> String {
    if shared.in_force { registry.folder_of(id) } else { id.into() }
}

/// The name of the data folder of the app of the full ID `id`, of the
/// account `uid`: its folder name wherever data is out of the homes, else
/// as [`new_name`] gives it.
fn data_name(shared: &Shared, registry: &Registry, uid: u32, id: &str) -> String {
    if shared.data.is_out(uid) { registry.folder_of(id) } else { new_name(shared, registry, id) }
}

/// The folder of the bundle `id` installed in `place`: the path of the
/// place's folder, and the bundle's name in it, which is its ID where a
/// folder has it, else its folder name (ADR 0930).
fn bundle_folder(registry: &Registry, place: Place, id: &str) -> Result<(String, String), String> {
    let (path, _) = place_folder(place)?;
    let entry = names::entry_at(&path, id, &registry.folder_of(id));
    Ok((path, entry))
}

/// The manifest of the bundle `id` installed in `place`.
fn installed_manifest(
    registry: &Registry,
    place: Place,
    id: &str,
) -> Result<manifest::bundle::Manifest, String> {
    let (path, entry) = bundle_folder(registry, place, id)?;
    let bytes = fs::read(format!("{path}/{entry}/{MANIFEST}"))
        .map_err(|e| format!("{path}/{entry}: {e}"))?;
    signed::parse_manifest(&bytes)
}

/// What people call the app `id` that the account `uid` runs, its own
/// before everyone's, for root's programs that read the registry. One that
/// runs from a folder has its name from its ID: the folder is the person's,
/// and root's programs open nothing there for a name.
pub(crate) fn app_name(uid: u32, id: &str) -> Option<String> {
    if is_developed(id) {
        return Some(name_by_id(id, NAME_SHOWN));
    }
    let mut texts: [String; 12] = Default::default();
    for (text, name) in texts.iter_mut().zip(registry::FILES) {
        *text = read_state(name).ok()?;
    }
    let registry = Registry::read(&texts).ok()?;
    [Place::User(uid), Place::Everyone]
        .into_iter()
        .find_map(|place| installed_manifest(&registry, place, id).ok())
        .map(|manifest| manifest.name.0)
}

fn list(shared: &Shared, connection: &mut Connection, asker: u32) -> Result<String, String> {
    let installed: Vec<Installed> = shared
        .lock()
        .installed
        .iter()
        .filter(|i| i.place == Place::Everyone || i.place == Place::User(asker))
        .cloned()
        .collect();
    let state = &PathBuf::from(state("catalogs"));
    let mut lists = std::collections::HashMap::new();
    let mut indexes = std::collections::HashMap::new();
    let events = history::read(&self::state(history::HISTORY));
    let (wanted, window, at) = (read_wanted(), window_now(), now());
    for i in &installed {
        let (name, folder, bound, held, withdrawn) = {
            let registry = shared.lock();
            let name = installed_manifest(&registry, i.place, &i.id)
                .map_or_else(|_| "?".into(), |m| m.name.0);
            let folder = bundle_folder(&registry, i.place, &i.id)
                .map_or_else(|_| registry.folder_of(&i.id), |(_, entry)| entry);
            let bound = registry.catalog_bound(i.place, &i.id).map(|b| b.catalog.clone());
            let withdrawn = withdrawn_by(&registry, i.place, &i.id, &i.version);
            (name, folder, bound, registry.held(i.place, &i.id).map(|h| h.since), withdrawn)
        };
        let (held_by, held_reason) =
            if held.is_some() { hold_facts(&events, i.place, &i.id) } else { (None, None) };
        let flags = bound.clone().map_or(Flags::Unknown, |catalog| {
            let list = lists
                .entry(catalog)
                .or_insert_with_key(|catalog| catalogs::read_flaws(state, catalog));
            catalogs::flags(list.as_ref(), &i.id, &i.version)
        });
        // As the catalog was when bundled last read it: `list` reaches
        // for no network, and `bundle update --check` reads it anew.
        let update = newer_listed(&mut indexes, bound.as_deref(), i);
        let listed = Listed {
            place: i.place,
            id: i.id.clone(),
            folder,
            version: i.version.clone(),
            key: i.key,
            when: i.when,
            name: sheet::shown(&name, 60),
            flags,
            catalog: bound,
            held: held.is_some(),
            held_since: held,
            held_by,
            held_reason,
            update,
            // Only an app of everyone's is asked for tonight.
            tonight: wanted.get(&i.id).filter(|_| i.place == Place::Everyone).map(|want| {
                protocol::Tonight {
                    to: want.to.clone(),
                    asked_ms: want.asked_ms,
                    by: want.by,
                    missed_ms: want.missed_ms,
                    starts_ms: tonight::starts(window, at, &tonight::local_second_of_day) * 1000,
                }
            }),
            withdrawn: withdrawn.map(Box::new),
            developed: None,
        };
        connection.send(&Answer::Listed(listed)).map_err(|e| format!("{e}"))?;
    }
    let developed = develop::listed(shared, asker);
    let count = installed.len() + developed.len();
    for listed in developed {
        connection.send(&Answer::Listed(listed)).map_err(|e| format!("{e}"))?;
    }
    Ok(format!("{count} bundles"))
}

/// The version that the catalog `bound` lists of `installed`, newer than
/// it, by the index bundled read last, each kept in `indexes` once read.
fn newer_listed(
    indexes: &mut std::collections::HashMap<String, Option<catalogs::Index>>,
    bound: Option<&str>,
    installed: &Installed,
) -> Option<String> {
    let index = indexes
        .entry(bound?.into())
        .or_insert_with_key(|catalog| catalogs::read_index(Path::new(&state("catalogs")), catalog));
    let newest = index.as_ref()?.newest(&installed.id)?;
    let newer = catalogs::compare_versions(&newest.version, &installed.version);
    (newer == std::cmp::Ordering::Greater).then(|| newest.version.clone())
}

/// The withdrawal that applies to the installed `version` of `id` in
/// `place` (ADR 0593), and whether it stops the bundle.
fn withdrawn_by(
    registry: &Registry,
    place: Place,
    id: &str,
    version: &str,
) -> Option<protocol::WithdrawnBy> {
    let w = registry.withdrawal(place, id, version)?;
    Some(protocol::WithdrawnBy {
        source: w.source.clone(),
        kind: w.kind,
        since: w.since,
        reason: w.reason.clone(),
        stopped: registry.stopped(place, id).is_some(),
    })
}

/// Who held `id` in `place`, and the reason they gave: what the newest
/// event of a hold or its release says, when that is a hold.
fn hold_facts(events: &[Event], place: Place, id: &str) -> (Option<u32>, Option<String>) {
    let newest = events
        .iter()
        .rev()
        .find(|e| e.place == place && e.id == id && matches!(e.what, What::Held | What::Released));
    match newest {
        Some(e) if e.what == What::Held => (e.by, Some(e.note.clone()).filter(|n| !n.is_empty())),
        _ => (None, None),
    }
}

/// What `bundle info` says of a bundle, wherever it runs from.
struct About {
    installed: Installed,
    trust: Trust,
    /// Its folder's path.
    folder: String,
    manifest: Manifest,
    /// How many files its list has, and the bytes they take.
    files: usize,
    bytes: u64,
    /// Why it does not start, for one that runs from a folder that is not
    /// as it was signed.
    refused: Option<String>,
}

/// What `info` says of the bundle `id` that `asker` runs.
fn about(shared: &Shared, asker: u32, id: &str) -> Result<About, String> {
    if let Some(about) = develop::about(shared, asker, id)? {
        return Ok(about);
    }
    let installed = installed_for(shared, asker, id)?;
    let (trust, folder, manifest) = {
        let registry = shared.lock();
        let trust = match registry.catalog_bound(installed.place, id) {
            Some(b) => Trust::Catalog { name: b.catalog.clone(), since: Some(b.since) },
            None => Trust::Bound {
                since: registry.bound(installed.place, id).map_or(installed.when, |b| b.since),
            },
        };
        let (path, entry) = bundle_folder(&registry, installed.place, id)?;
        let manifest = installed_manifest(&registry, installed.place, id)?;
        (trust, format!("{path}/{entry}"), manifest)
    };
    let list =
        fs::read_to_string(format!("{folder}/{}", sums::LIST)).map_err(|e| format!("{e}"))?;
    let listed = sums::read(&list)?;
    let bytes: u64 = listed
        .iter()
        .filter_map(|e| fs::metadata(format!("{folder}/{}", e.path)).ok())
        .map(|m| m.len())
        .sum();
    let files = listed.len();
    Ok(About { installed, trust, folder, manifest, files, bytes, refused: None })
}

/// `bundle info`: the bundle's sheet, what the asker said of its
/// permissions and where it is; with `json`, those facts as one document.
fn info(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    id: &str,
    json: bool,
) -> Result<String, String> {
    let About { installed, trust, folder, manifest, files, bytes, refused } =
        about(shared, asker, id)?;
    let (name, own_name, from_folder) = {
        let registry = shared.lock();
        let name = match installed.place {
            Place::Everyone => new_name(shared, &registry, id),
            Place::User(uid) => data_name(shared, &registry, uid, id),
        };
        let own_name = data_name(shared, &registry, asker, id);
        (name, own_name, registry.developed(asker, id).is_some())
    };
    let flaws = kept_flaws(&trust);
    let facts = Facts {
        manifest: &manifest,
        key: &installed.key,
        trust: &trust,
        place: installed.place,
        files,
        bytes,
        replaces: None,
        flaws: flaws.as_ref(),
        all_flaws: true,
    };
    let data = match installed.place {
        Place::Everyone => shared.data.of_each(&name),
        Place::User(_) => account(asker).map_or_else(
            |_| format!("{APP_DATA}/{name}"),
            |u| {
                let app_data = shared.data.path(&u);
                format!("{app_data}/{}", names::entry_at(&app_data, id, &name))
            },
        ),
    };
    let (kept, held, withdrawn) = {
        let registry = shared.lock();
        let kept = registry.previous(installed.place, id).map(|p| p.version.clone());
        let withdrawn = withdrawn_by(&registry, installed.place, id, &installed.version);
        (kept, registry.held(installed.place, id).is_some(), withdrawn)
    };
    let data_size = match installed.place {
        Place::Everyone if !manifest.services.is_empty() => data_size_of(&installed.id),
        // No program of theirs sees it, so it is measured as they ask.
        _ if shared.data.is_out(asker) => {
            let own = account(asker).map(|user| shared.data.path(&user));
            let own = own.map(|own| format!("{own}/{}", names::entry_at(&own, id, &own_name)));
            own.ok().and_then(|own| sizes::asked(Path::new(&own), now() * 1000))
        }
        _ => None,
    };
    if json {
        let said = shared.said(asker, &installed);
        let started = started_services(&manifest, installed.place);
        let used_by = used_by(shared, &manifest, installed.place);
        let installation = sheet::Installation {
            installed: installed.when,
            folder: &folder,
            data: &data,
            data_size,
            previous: kept.as_deref(),
            held,
            running: runs::is_running(shared, asker, id),
            withdrawn: withdrawn.clone(),
            started: &started,
            used_by: &used_by,
            developed: from_folder.then(|| DevelopedIn { path: folder.clone(), there: true }),
        };
        let document = crate::json::line(&sheet::details(&facts, &said, &installation))
            .map_err(|fail| fail.message)?;
        connection.send(&Answer::Document(document)).map_err(|e| format!("{e}"))?;
        return Ok("its facts".into());
    }
    connection.send(&Answer::Sheet(sheet::write(&facts))).map_err(|e| format!("{e}"))?;
    send_grants(shared, connection, asker, &installed)?;
    if let Some(withdrawn) = &withdrawn {
        connection.send(&Answer::Note(withdrawn.line(id))).map_err(|e| format!("{e}"))?;
    }
    if let Some(why) = refused {
        let note = format!("it does not start as its folder is: {why}");
        connection.send(&Answer::Note(note)).map_err(|e| format!("{e}"))?;
    }
    let when =
        util::time_text(i64::try_from(installed.when).unwrap_or(0), "%Y-%m-%d %H:%M UTC", true);
    let size = data_size.map_or_default(|d| {
        let at = util::time_text(
            i64::try_from(d.measured_ms / 1000).unwrap_or(0),
            "%Y-%m-%d %H:%M",
            true,
        );
        let least = if d.complete { "" } else { "at least " };
        format!(
            "; its data size: {least}{} in {} files, measured {at}",
            sheet::size(d.bytes),
            d.files
        )
    });
    let kept = kept.map_or_default(|v| format!("; it can go back to {v}"));
    let held = if held { "; held at its version" } else { "" };
    let since = if from_folder { "developing; last ran on" } else { "installed on" };
    Ok(format!("{since} {when}; in {folder}; its data: {data}{size}{kept}{held}"))
}

/// The names of `manifest`'s services that Spark starts at each boot: the
/// ones whose service files, which only a bundle installed for everyone
/// has, say they are enabled.
fn started_services(manifest: &Manifest, place: Place) -> Vec<String> {
    if place != Place::Everyone {
        return Vec::new();
    }
    manifest
        .services
        .iter()
        .filter(|service| {
            fs::read_to_string(services::file_path(&service.name.0))
                .ok()
                .and_then(|text| services::enabled(&text))
                .unwrap_or(false)
        })
        .map(|service| service.name.0.clone())
        .collect()
}

/// The bundles installed in `place` whose manifests use what `manifest`
/// provides: those the manifest of which cannot be read are left out.
fn used_by(shared: &Shared, manifest: &Manifest, place: Place) -> Vec<sheet::Dependent> {
    if manifest.provides.is_empty() {
        return Vec::new();
    }
    let registry = shared.lock();
    let others: Vec<Manifest> = registry
        .installed
        .iter()
        .filter(|installed| installed.place == place)
        .filter_map(|installed| installed_manifest(&registry, place, &installed.id).ok())
        .collect();
    sheet::dependents(manifest, &others)
}

/// Removes the folder of the bundle `id` from `places`, the folder at
/// `path`, which is by its ID or its folder name `folder` (ADR 0930), with
/// the version it replaced, which is kept beside it, and the link its ID
/// names where its folder moved to its name.
fn remove_folders(places: &Dir, path: &str, (id, folder): (&str, &str)) -> Result<(), String> {
    let at = names::entry(places, id, folder).map_err(|e| format!("{path}/{id}: {e}"))?;
    if places.stat_at(&at).map_err(|e| format!("{path}/{at}: {e}"))?.is_some() {
        let old = working_name("removing")?;
        places.rename(&at, &old).map_err(|e| format!("{path}/{at}: {e}"))?;
        places.remove_tree(&old, 0).map_err(|e| format!("{path}/{old}: {e}"))?;
    }
    if places.read_link(id).is_ok_and(|link| link.is_some()) {
        places.unlink(id).map_err(|e| format!("{path}/{id}: {e}"))?;
    }
    let kept = previous_name(&at);
    if let Ok(Some(st)) = places.stat_at(&kept)
        && st.st_uid == 0
    {
        let old = working_name("removing")?;
        if places.rename(&kept, &old).is_ok() {
            let _ = places.remove_tree(&old, 0);
        }
    }
    Ok(())
}

fn remove(
    shared: &Shared,
    asker: u32,
    id: &str,
    everyone: bool,
    purge: bool,
) -> Result<String, String> {
    if everyone && asker != 0 {
        return Err("removing for everyone is an administrator's: run elevate bundle remove \
                    --for-everyone"
            .into());
    }
    if !everyone && let Some(removed) = develop::remove(shared, asker, id)? {
        return Ok(removed);
    }
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let mut registry = shared.lock();
    let Some(installed) = registry.installed(place, id).cloned() else {
        if !everyone && registry.installed(Place::Everyone, id).is_some() {
            return Err(format!(
                "{id} is installed for everyone: an administrator removes it with elevate bundle \
                 remove --for-everyone {id}"
            ));
        }
        return Err(format!("{id} is not installed"));
    };
    if everyone && shared.comes_with.stays(id, &installed.key) {
        return Err(format!("{id} is a part of Dukovo that other apps need: it is not removed"));
    }
    let (places, path) = open_place(place)?;
    // Its services stop before their program goes (ADR 0385).
    let services =
        if place == Place::Everyone { remove_services(id, purge)? } else { String::new() };
    let named = registry.folder_of(id);
    remove_folders(&places, &path, (id, &named))?;
    registry.forget(place, id);
    save(&registry)?;
    let _ = make_links(&registry, place);
    drop(registry);
    runs::changed(shared, place);
    if purge {
        // What they said of it goes with its data, and with its services'
        // data what root said of it, which is the machine's answer. What
        // other people keep of it stays, and so does what they said.
        let whose = if let Place::User(uid) = place { uid } else { 0 };
        forget_said(shared, whose, id)?;
    }
    let mut data = String::new();
    let mut purged = false;
    if purge && let Place::User(uid) = place {
        let user = account(uid)?;
        let gone = shared.data.purge(&user, (id, &named))?;
        if !gone.is_empty() {
            data = format!(", and its data in {}", gone.join(" and "));
        }
        purged = true;
        clear_tmp(uid, &named);
        shared.uses.forget(uid, id);
        shared.openers.change(|who| who == uid, false, |choices| choices.forget(id))?;
        shared.added.forget_app(Some(uid), id)?;
    }
    audit!(
        "{} removed {id} {} for {}{data}",
        whom(Place::User(asker)),
        installed.version,
        whom(place)
    );
    add_history(&Event {
        when: now(),
        place,
        id: id.into(),
        what: What::Removed,
        from: Some(installed.version.clone()),
        to: None,
        by: Some(asker),
        note: if purged { "with its data".into() } else { String::new() },
    });
    // Its add-ons are its data: what each person added to the line (ADR
    // 0388).
    let mut add_ons = String::new();
    if purge && id.contains('@') {
        match remove_add_ons(place, (id, &named)) {
            Ok(Some(folder)) => add_ons = format!(", and its add-ons in {folder}"),
            Ok(None) => {}
            Err(why) => add_ons = format!("; its add-ons stay: {why}"),
        }
    }
    let and = if purged { ", and its data" } else { "" };
    Ok(format!("removed {id} {}{and}{add_ons}{services}", installed.version))
}

/// Removes the `/tmp` of its own that the app of the folder name `folder` has
/// for `uid`, which nothing of theirs but the app reaches.
fn clear_tmp(uid: u32, folder: &str) {
    // There may be none, and what stays goes as the machine starts.
    if let Ok(tmps) = Dir::open(&format!("{}/{uid}", signin::APPS_TMP)) {
        let _ = tmps.remove_tree(folder, 0);
    }
}

/// The folder, in a folder of data, that holds what an app's old
/// publisher left behind when a catalog took its ID (ADR 0592).
const SET_ASIDE: &str = ".set-aside";
/// How many names `ID-DAY`, `ID-DAY-2`, … are tried before giving up.
const SET_ASIDE_NAMES: u32 = 1000;

/// Makes the folder `name` beneath `parent`, which must not be there, as
/// `parent`'s owner's and 0700: bundled runs as root, and what it sets
/// aside stays its person's.
fn make_private(parent: &Dir, name: &str) -> io::Result<Dir> {
    parent.make(name, 0o700)?;
    let dir = parent.dir_at(name)?;
    give_away(&dir, &parent.stat()?).map_err(|e| io::Error::other(format!("{name}: {e}")))?;
    Ok(dir)
}

/// Gives `dir`, a folder bundled just made in the one `parent` is of, to
/// that one's owner alone. In a person's home a program of theirs may have
/// put another's folder at its name since: only an empty one of bundled's
/// own is given away.
fn give_away(dir: &Dir, parent: &libc::stat) -> io::Result<()> {
    if dir.stat()?.st_uid != sysapi::process::euid() || !dir.entries()?.is_empty() {
        return Err(io::Error::other("changed as it was made"));
    }
    std::os::unix::fs::fchown(dir, Some(parent.st_uid), Some(parent.st_gid))?;
    // The mask may have taken bits off the mode made.
    sysapi::fs::set_mode(dir, 0o700)
}

/// The folder `name` beneath `parent`, made if it is not there, and never
/// through a link.
fn private_folder(parent: &Dir, name: &str) -> io::Result<Dir> {
    match make_private(parent, name) {
        Ok(dir) => Ok(dir),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => parent.dir_at(name),
        Err(e) => Err(e),
    }
}

/// `base` for the first try at a name, then `base-2`, `base-3`, ….
fn numbered(base: &str, number: u32) -> String {
    if number == 1 { base.to_string() } else { format!("{base}-{number}") }
}

/// What is set aside of the folder `folder` at `when` is called: the
/// folder's name and the day.
fn aside_name(folder: &str, when: u64) -> String {
    let day = util::time_text(i64::try_from(when).unwrap_or(i64::MAX), "%Y-%m-%d", true);
    format!("{folder}-{day}")
}

/// Makes the folder `base`, or `base-2`, … in `aside`, a folder of what was
/// set aside: its name, and the folder.
fn new_aside(aside: &Dir, base: &str) -> io::Result<(String, Dir)> {
    let mut number = 1;
    loop {
        let name = numbered(base, number);
        match make_private(aside, &name) {
            Ok(folder) => return Ok((name, folder)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && number < SET_ASIDE_NAMES => {
                number += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Moves the data and the version copies of `id` in `app_data`, which is
/// `owner`'s, each by its ID or its folder name `folder` (ADR 0930), to a
/// new folder `base`, or `base-2`, … in its `.set-aside`: the data as
/// `data`, the copies as `snapshots`. The folder's name, or none if the
/// person has nothing of `id`.
fn set_aside_app_data(
    app_data: &Dir,
    owner: u32,
    (id, folder): (&str, &str),
    base: &str,
) -> io::Result<Option<String>> {
    // Copies in a folder that is not the person's are not theirs to keep.
    let copies = app_data
        .dir_at(crate::bundles::snapshots::SNAPSHOTS)
        .ok()
        .filter(|copies| copies.stat().is_ok_and(|st| st.st_uid == owner));
    let data_at = names::entry(app_data, id, folder)?;
    let has_data = app_data.stat_at(&data_at)?.is_some();
    let copies_at = match &copies {
        Some(copies) => Some(names::entry(copies, id, folder)?),
        None => None,
    };
    let has_copies = match (&copies, &copies_at) {
        (Some(copies), Some(at)) => copies.stat_at(at)?.is_some(),
        _ => false,
    };
    if !has_data && !has_copies {
        return Ok(None);
    }
    let (name, aside_folder) = new_aside(&private_folder(app_data, SET_ASIDE)?, base)?;
    if has_data {
        app_data.move_to(&data_at, &aside_folder, "data")?;
    }
    if let (Some(copies), Some(at)) = (copies.filter(|_| has_copies), copies_at) {
        copies.move_to(&at, &aside_folder, "snapshots")?;
    }
    Ok(Some(name))
}

/// Sets `id`'s data of `user`'s aside, by its ID or its folder name, as
/// [`set_aside_app_data`] does: the folder it went to, as a path, if they
/// had any.
fn set_aside_of(
    store: &Store,
    user: &accounts::User,
    named: (&str, &str),
    base: &str,
) -> Result<Option<String>, String> {
    let moved = store.with(user, named, |place| {
        let name = set_aside_app_data(&place.dir, place.owner, named, base)
            .map_err(|e| format!("{}/{}: {e}", place.path, named.1))?;
        Ok(name.map(|name| format!("{}/{SET_ASIDE}/{name}", place.path)))
    })?;
    Ok(moved.flatten())
}

/// Opens the `app-data` folder in the home of `user`, and gives its path;
/// none if the person has none, or if it is not theirs, which is not for
/// bundled to move things in.
fn open_app_data(user: &accounts::User) -> Result<Option<(Dir, String)>, String> {
    let folder = format!("{}/{APP_DATA}", user.home.trim_end_matches('/'));
    let app_data = match Dir::open(&folder) {
        Ok(dir) => dir,
        Err(e)
            if e.kind() == io::ErrorKind::NotFound
                || matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(format!("{folder}: {e}")),
    };
    let theirs = app_data.stat().is_ok_and(|st| st.st_uid == user.uid);
    Ok(theirs.then_some((app_data, folder)))
}

/// Sets the data folder of the services of `id` aside, in `data`, as
/// `base`, or `base-2`, … in its `.set-aside`: the folder it went to, if
/// it had one.
fn set_aside_service_data(data: &Dir, id: &str, base: &str) -> io::Result<Option<String>> {
    if data.stat_at(id)?.is_none() {
        return Ok(None);
    }
    let aside = private_folder(data, SET_ASIDE)?;
    for number in 1..=SET_ASIDE_NAMES {
        let name = numbered(base, number);
        if aside.stat_at(&name)?.is_none() {
            data.move_to(id, &aside, &name)?;
            return Ok(Some(name));
        }
    }
    Err(io::Error::other(format!("{base}: {SET_ASIDE_NAMES} names are taken")))
}

/// Sets aside what the old publisher's app `id` left in `place`, when a
/// catalog takes its ID (ADR 0592): for a person, its data in the folder
/// of their apps' data in `store` and the copies of it, each by its ID or
/// its folder name `folder` (ADR 0930), moved to `.set-aside/FOLDER-DAY/`
/// there as `data` and `snapshots`; for everyone, the same for each person,
/// and the services'
/// `/shared/services/ID`, moved to `/shared/services/.set-aside/ID-DAY`.
/// `DAY` is the date of `when`, and a name already there gets `-2`, `-3`.
/// Everything is renamed beneath descriptors of its folders, never through
/// a path or a link, and nothing is deleted. The folders it moved data to.
///
/// # Errors
///
/// A folder it cannot open or a rename that fails stops it; what it moved
/// before stays where it went.
fn set_aside(
    store: &Store,
    place: Place,
    (id, folder): (&str, &str),
    when: u64,
) -> Result<Vec<String>, String> {
    let base = aside_name(folder, when);
    let mut moved = Vec::new();
    match place {
        Place::User(uid) => {
            moved.extend(set_aside_of(store, &account(uid)?, (id, folder), &base)?);
        }
        Place::Everyone => {
            let text = fs::read_to_string(accounts::PASSWD)
                .map_err(|e| format!("{}: {e}", accounts::PASSWD))?;
            for user in accounts::users(&text).entries() {
                moved.extend(set_aside_of(store, user, (id, folder), &base)?);
            }
            let data = match Dir::open(services::DATA) {
                Ok(dir) => Some(dir),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("{}: {e}", services::DATA)),
            };
            if let Some(data) = data
                && let Some(name) = set_aside_service_data(&data, id, &aside_name(id, when))
                    .map_err(|e| format!("{}/{id}: {e}", services::DATA))?
            {
                moved.push(format!("{}/{SET_ASIDE}/{name}", services::DATA));
            }
        }
    }
    Ok(moved)
}

/// Clears the way for a catalog that takes `id` from another key in
/// `place` (ADR 0592): removes each bundle of its base ID installed
/// there, with its services' accounts, keeping its data, then sets aside
/// that data and any data an earlier removal kept under the ID. Only a
/// person's own install takes an ID over, never an update by itself or
/// one asked for tonight. The folders the data went to.
fn take_over(
    shared: &Shared,
    asker: u32,
    place: Place,
    id: &str,
    how: &How<'_>,
) -> Result<Vec<String>, String> {
    if how.automatic || how.tonight.is_some() {
        return Err(format!(
            "{id} is bound to another publisher's key here: taking it over needs a person's \
             yes, through bundle install"
        ));
    }
    let mut ids: Vec<String> = shared
        .lock()
        .installed
        .iter()
        .filter(|i| i.place == place && base_id(&i.id) == base_id(id))
        .map(|i| i.id.clone())
        .collect();
    for old in &ids {
        remove(shared, asker, old, place == Place::Everyone, false)?;
    }
    if !ids.iter().any(|old| old == id) {
        ids.push(id.into());
    }
    let when = now();
    let mut aside = Vec::new();
    for old in &ids {
        let folder = shared.lock().folder_of(old);
        aside.extend(set_aside(&shared.data, place, (old, &folder), when)?);
    }
    Ok(aside)
}

/// What bundled says of the bundle `id`, with no line, that moved to the
/// line of the full ID `full`, now at `version` (ADR 0917).
fn moved_said(id: &str, full: &str, version: &str) -> String {
    let line = full.strip_prefix(id).and_then(|rest| rest.strip_prefix('@')).unwrap_or(full);
    format!("{id} moved to its line {line} ({full} {version})")
}

/// Whether a person, user `uid`, has a bundle that places `kept` hold: one
/// of their own, or one everyone has.
fn still_has(kept: &[Place], uid: u32) -> bool {
    kept.iter().any(|at| *at == Place::Everyone || *at == Place::User(uid))
}

/// Finishes the move of the bundle `old`, with no line, to the line `new`
/// in `place` (ADR 0917), which the registry has recorded: takes the old
/// folders away, which are in `places`, the folder at `path`, and gives
/// what people said of it and their data of it to `new`, which names them
/// now. A person who has another bundle `old` keeps both, since they are
/// that bundle's too. What could not be done is said after the install's
/// message, since the line is installed whatever it is.
fn carry_over(
    shared: &Shared,
    (places, path): (&Dir, &str),
    place: Place,
    (old, new): (&str, &str),
) -> String {
    let (kept, old_folder, new_folder) = {
        let registry = shared.lock();
        let kept: Vec<Place> =
            registry.installed.iter().filter(|i| i.id == old).map(|i| i.place).collect();
        (kept, registry.folder_of(old), new_name(shared, &registry, new))
    };
    let mut said = String::new();
    if let Err(why) = remove_folders(places, path, (old, &old_folder)) {
        let _ = write!(said, "; its old folder is not removed: {why}");
    }
    if let Err(why) = move_grants(shared, place, &kept, (old, new)) {
        let _ = write!(said, "; its grants are not moved to {new}: {why}");
    }
    match move_data(shared, place, &kept, ((old, &old_folder), (new, &new_folder))) {
        Ok(stays) if stays.is_empty() => {}
        Ok(stays) => {
            let _ = write!(
                said,
                "; its data stays in {}, as {new} has data there already",
                stays.join(", ")
            );
        }
        Err(why) => {
            let _ = write!(said, "; its data is not moved to {new}: {why}");
        }
    }
    said
}

/// Gives what the people of `place` said of the app `old` to its line,
/// `new`, but not the people `kept` says still have `old`.
fn move_grants(
    shared: &Shared,
    place: Place,
    kept: &[Place],
    (old, new): (&str, &str),
) -> Result<(), String> {
    let mut grants = shared.grants();
    let people: Vec<u32> = match place {
        Place::User(uid) => vec![uid],
        Place::Everyone => grants.0.keys().copied().collect(),
    };
    for uid in people.into_iter().filter(|uid| !still_has(kept, *uid)) {
        if grants.move_app(uid, old, new) {
            save_grants(&grants, uid)?;
        }
    }
    drop(grants);
    let everyone = place == Place::Everyone;
    let moves = |uid| (everyone || place == Place::User(uid)) && !still_has(kept, uid);
    shared.openers.change(moves, everyone, |choices| choices.move_app(old, new))
}

/// Moves the data and the version copies of the app `old` to those of its
/// line `new`, each a full ID and its folder name (ADR 0930): the
/// person's own for a person's place, everyone's for everyone's, but not
/// those of the people `kept` says still have `old`. The paths of the
/// data that stays where it is, because `new` has data there already.
fn move_data(
    shared: &Shared,
    place: Place,
    kept: &[Place],
    (old, new): ((&str, &str), (&str, &str)),
) -> Result<Vec<String>, String> {
    let people = match place {
        Place::User(uid) => vec![account(uid)?],
        Place::Everyone => {
            let text = fs::read_to_string(accounts::PASSWD)
                .map_err(|e| format!("{}: {e}", accounts::PASSWD))?;
            accounts::users(&text).entries().cloned().collect()
        }
    };
    let mut stays = Vec::new();
    for user in people.iter().filter(|user| !still_has(kept, user.uid)) {
        let name = data_name(shared, &shared.lock(), user.uid, new.0);
        let left = shared.data.with(user, old, |place| {
            let new = (new.0, name.as_str());
            let left = rename_app_data(&place.dir, place.owner, (old, new))
                .map_err(|e| format!("{}/{}: {e}", place.path, old.1))?;
            Ok(left.map(|left| format!("{}/{left}", place.path)))
        })?;
        stays.extend(left.flatten());
    }
    Ok(stays)
}

/// Renames the data and the version copies of the app `old` in `app_data`,
/// a folder of `owner`'s, to those of `new`, the full ID of its line: each
/// is found by its full ID, else its folder name, and `new`'s take the
/// folder name given (ADR 0930). What `new` has in a folder already is
/// not written over: what `old` has there stays, and the answer is the
/// name of the data that stays, if it does.
fn rename_app_data(
    app_data: &Dir,
    owner: u32,
    ((old, old_folder), (new, new_folder)): ((&str, &str), (&str, &str)),
) -> io::Result<Option<String>> {
    // Copies in a folder that is not the person's are not theirs to move.
    let copies = app_data
        .dir_at(crate::bundles::snapshots::SNAPSHOTS)
        .ok()
        .filter(|copies| copies.stat().is_ok_and(|st| st.st_uid == owner));
    let mut stays = None;
    for folder in std::iter::once(app_data).chain(copies.as_ref()) {
        let from = names::entry(folder, old, old_folder)?;
        if folder.stat_at(&from)?.is_none() {
            continue;
        }
        if folder.stat_at(&names::entry(folder, new, new_folder)?)?.is_some() {
            stays.get_or_insert(from);
            continue;
        }
        folder.rename(&from, new_folder)?;
    }
    Ok(stays)
}

/// The bundle `id` that `asker` runs: the one from their folder, then their
/// own before everyone's.
fn installed_for(shared: &Shared, asker: u32, id: &str) -> Result<Installed, String> {
    installed_in(&shared.lock(), asker, id)
}

/// [`installed_for`], for a caller that holds the registry.
fn installed_in(registry: &Registry, asker: u32, id: &str) -> Result<Installed, String> {
    registry.runs(asker, id).cloned().ok_or_else(|| format!("{id} is not installed"))
}

/// The bundle `id` that `asker` runs ([`installed_for`]) and its manifest:
/// one that runs from a folder as that is now.
fn with_manifest(shared: &Shared, asker: u32, id: &str) -> Result<(Installed, Manifest), String> {
    if let Some(app) = develop::with_manifest(shared, asker, id)? {
        return Ok(app);
    }
    // Under one lock: an update between the two would put the words of one
    // version beside the signed list of another.
    let registry = shared.lock();
    let installed = installed_in(&registry, asker, id)?;
    let manifest = installed_manifest(&registry, installed.place, id)?;
    Ok((installed, manifest))
}

/// What `manifest` asks of `permission`: as it names it; for
/// runs-with-your-access, also as its commands that run with your access
/// ask for it.
fn asked_of(manifest: &Manifest, permission: &str) -> Option<Asked> {
    let named = manifest.permissions.iter().find(|(name, _)| *name == permission);
    if let Some((_, request)) = named {
        return Some(request.clone());
    }
    let yours = manifest.commands.iter().any(|c| c.runs_with == RunsWith::YourAccess);
    (permission == grants::YOUR_ACCESS && yours).then(|| Asked {
        need: Need::Required,
        why: None,
        folders: Vec::new(),
        ports: Vec::new(),
        apps: Vec::new(),
    })
}

/// Where `at` ([`asked_at`]) asks, for the audit log: the screen
/// session, whose secure screen asks, or the terminal.
fn place(at: &(String, u64)) -> String {
    match at {
        (_, 0) => at.0.clone(),
        (_, login) => format!("screen session {login}"),
    }
}

/// Asks `name`, at `at` ([`asked_at`]), the question `text`, through
/// authd(8) and the console's trusted prompt or the secure screen: what
/// they chose ([`Choice::word`]), [`accounts::request::CANCELLED`] or
/// [`accounts::request::ELSEWHERE`].
fn ask_person(
    at: &(String, u64),
    name: &str,
    question: Question,
    text: &str,
) -> Result<String, String> {
    let stream = UnixStream::connect(accounts::SOCKET).map_err(|e| {
        format!("cannot reach authd at {}: {}", accounts::SOCKET, util::strip_os_error(&e))
    })?;
    let request = accounts::request::Request::Choose {
        terminal: at.0.clone(),
        login: at.1,
        name: name.into(),
        question,
        text: text.into(),
    };
    (&stream)
        .write_all(&request.encode())
        .and_then(|()| stream.shutdown(Shutdown::Write))
        .map_err(|e| format!("cannot ask authd: {e}"))?;
    let mut input = BufReader::new(Timed { stream, deadline: Instant::now() + CHOICE_TIME });
    let mut line = String::new();
    input
        .by_ref()
        .take(LINE_MAX as u64)
        .read_line(&mut line)
        .map_err(|e| format!("authd did not answer: {e}"))?;
    match accounts::request::Answer::decode(&line) {
        accounts::request::Answer::Done(word) => Ok(word),
        accounts::request::Answer::Refused(why) => Err(why),
    }
}

/// Keeps what `uid` said of app `id`, signed by `key`, writes it, and tells
/// the window server that asks for the app. The caller holds no lock.
fn record(shared: &Shared, uid: u32, id: &str, key: PublicKey, grant: Grant) -> Result<(), String> {
    let mut grants = shared.grants();
    grants.set(uid, id, key, grant)?;
    let saved = save_grants(&grants, uid);
    drop(grants);
    at_use::changed(shared, uid, Some(id));
    saved
}

/// The words of a grant, for the audit log.
fn shown_words(words: &[String]) -> String {
    if words.is_empty() { String::new() } else { format!(" ({})", words.join(", ")) }
}

/// The question an app's permission is asked with: a question's words
/// begin with the app's name and ID, as the manifest says them, with the
/// word behind the name of one that runs from a folder (ADR 1244).
fn named(manifest: &Manifest) -> String {
    let mark = FromFolder::of(&manifest.id.0).map_or("", FromFolder::mark);
    format!("{}{mark} ({})", sheet::shown(&manifest.name.0, NAME_SHOWN), manifest.id)
}

/// `ask`: asks the person whether app `id` may have `permission`, as its
/// manifest asks for it, the first time it runs wanting it (ADR 0224).
fn ask(
    shared: &Shared,
    connection: &Connection,
    asker: u32,
    id: &str,
    permission: &str,
    list: &str,
) -> Result<String, String> {
    let (installed, manifest) = with_manifest(shared, asker, id)?;
    if installed.list != list {
        return Err(format!("{id} changed as it started: run it again"));
    }
    let found = permissions::find(permission).ok_or("no such permission")?;
    let request = asked_of(&manifest, permission)
        .ok_or_else(|| format!("{id} does not ask for {permission}"))?;
    if !matches!(found.tier, Tier::FirstUse | Tier::Warning) {
        return Err(format!("{permission} is not asked: it is given {}", found.tier.words()));
    }
    grants::givable(found).map_err(|why| format!("{permission}, {why}"))?;
    let asked = grants::words(&request);
    // Another run may have asked meanwhile: what it was answered holds,
    // if it was all of this or none of it.
    let before = shared.said(asker, &installed);
    let held =
        before.iter().find(|g| g.permission == permission && grants::covers(&g.asked, &asked));
    match held {
        Some(g) if g.said == Said::Never => return Ok(Choice::Never.word().into()),
        Some(g) if grants::covers(&g.given, &asked) => return Ok(Choice::Always.word().into()),
        _ => {}
    }
    let Some(at) = asked_at(&connection.stream, asker) else {
        return Ok(accounts::request::ELSEWHERE.into());
    };
    let terminal = place(&at);
    // From here it waits for the person, and for the runs they are asked
    // about before it.
    let _aside = shared.serving.aside(asker);
    let question = questions::Question {
        uid: asker,
        id: id.into(),
        permission: permission.into(),
        place: terminal.clone(),
    };
    let Turn::Asks(asking) = shared.questions.turn(question) else {
        return Ok(accounts::request::CANCELLED.into());
    };
    if let Some(choice) = shared.answered(asker, &installed, permission, &asked) {
        return Ok(choice.word().into());
    }
    if hung_up(&connection.stream) {
        // It was ended as it waited: nobody is asked for it.
        return Ok(accounts::request::CANCELLED.into());
    }
    let user = account(asker)?;
    let question =
        if found.tier == Tier::Warning { Question::Warning } else { Question::Permission };
    let text =
        format!("{} asks to: {}", named(&manifest), grants::phrase(found, Some(&request), &asked));
    let text = develop::with_folder(&shared.lock(), &user, id, permission, text);
    let word = ask_person(&at, &user.name, question, &text)?;
    let Some(choice) = Choice::from_word(&word) else {
        if word == accounts::request::CANCELLED {
            asking.closed();
        }
        return Ok(word);
    };
    let words = shown_words(&asked);
    let said = match choice {
        Choice::Once => {
            audit!("{} allowed {id} {permission}{words} once, on {terminal}", user.name);
            return Ok(word);
        }
        Choice::Always | Choice::Never if !develop::is_kept(id, permission) => {
            audit!("{} said {word} of {permission}{words} for this run of {id}", user.name);
            return Ok(word);
        }
        Choice::Always => Said::Allow,
        Choice::Never => Said::Never,
    };
    let given = if said == Said::Allow { asked.clone() } else { Vec::new() };
    let grant = Grant { permission: permission.into(), said, since: now(), given, asked };
    record(shared, asker, id, installed.key, grant)?;
    let how = if said == Said::Allow { "allowed" } else { "did not allow" };
    audit!("{} {how} {id} {permission}{words}, from now on, on {terminal}", user.name);
    Ok(word)
}

/// `bundle grant`: gives app `id` `permission`, with `words` or as it
/// asks for it, once the person says yes at the trusted prompt, so that
/// no program can give itself anything by running bundle.
fn grant(
    shared: &Shared,
    connection: &Connection,
    asker: u32,
    id: &str,
    permission: &str,
    words: Vec<String>,
) -> Result<String, String> {
    let (installed, manifest) = with_manifest(shared, asker, id)?;
    let found = permissions::find(permission).ok_or("no such permission")?;
    grants::givable(found).map_err(|why| format!("{permission}, {why}"))?;
    if !develop::is_kept(id, permission) {
        return Err(format!(
            "{permission} is asked as {id} runs: an app that runs from a folder is not given it \
             for good"
        ));
    }
    let request = asked_of(&manifest, permission)
        .ok_or_else(|| format!("{id} does not ask for {permission}: there is nothing to give"))?;
    let asked = grants::words(&request);
    if !grants::covers(&asked, &words) {
        return Err(format!(
            "{id} asks for no more than {}: give that, or less",
            if asked.is_empty() { "the permission".into() } else { asked.join(" ") }
        ));
    }
    let mut given = if words.is_empty() { asked.clone() } else { words };
    given.sort();
    given.dedup();
    let folders: Vec<&str> =
        given.iter().filter_map(|w| w.split_once('=')).map(|(name, _)| name).collect();
    if let Some(twice) = folders.iter().enumerate().find(|(i, f)| folders[..*i].contains(f)) {
        return Err(format!("{} is named twice: give it to read, or to read and change", twice.1));
    }
    let elsewhere = || {
        format!(
            "bundle grant asks you on a console or the secure screen, where no program can \
             answer for you, and it was run from neither. {}",
            grants::how_to_allow(&sheet::shown(&manifest.name.0, NAME_SHOWN), id, permission)
        )
    };
    let at = asked_at(&connection.stream, asker).ok_or_else(elsewhere)?;
    let terminal = place(&at);
    let user = account(asker)?;
    let text =
        format!("Give {}: {}", named(&manifest), grants::phrase(found, Some(&request), &given));
    let word = ask_person(&at, &user.name, Question::Grant, &text)?;
    match Choice::from_word(&word) {
        Some(Choice::Always) => {}
        Some(_) => return Err("not given: you said no".into()),
        None if word == accounts::request::CANCELLED => {
            return Err("not given: you closed the question".into());
        }
        None => return Err(elsewhere()),
    }
    if at_use::may_ask_again(shared, asker, id, permission)? {
        audit!("{} lets {id} ask for {permission} again, on {terminal}", user.name);
        return Ok(format!("{id} may ask for {permission} again: it is not given for good"));
    }
    let shown = shown_words(&given);
    let grant =
        Grant { permission: permission.into(), said: Said::Allow, since: now(), given, asked };
    record(shared, asker, id, installed.key, grant)?;
    audit!("{} gave {id} {permission}{shown}, on {terminal}", user.name);
    Ok(format!("gave {id} {permission}{shown}"))
}

/// `bundle revoke`, and Settings: takes `permission` away from app `id`, from
/// now on. Each run of it that watches is told at once, which ends it, or with
/// [`When::AsItCloses`] has it until it closes. Taking away needs no prompt.
fn take_away(
    shared: &Shared,
    asker: u32,
    id: &str,
    permission: &str,
    when: When,
) -> Result<String, String> {
    let found = permissions::find(permission).ok_or("no such permission")?;
    let (installed, asked) = match with_manifest(shared, asker, id) {
        Ok((installed, manifest)) => {
            let request = asked_of(&manifest, permission)
                .ok_or_else(|| format!("{id} does not ask for {permission}"))?;
            (installed, grants::words(&request))
        }
        // An app whose folder changed since it started keeps nothing by that.
        Err(why) => given_before(shared, asker, id, permission).ok_or(why)?,
    };
    if found.tier == Tier::Admin {
        return Err(format!("{permission} is an administrator's, and no app has it yet"));
    }
    let grant = Grant {
        permission: permission.into(),
        said: Said::Never,
        since: now(),
        given: Vec::new(),
        asked,
    };
    let before = shared.grants().of(asker, id, &installed.key);
    let refused = before.iter().any(|g| g.permission == permission && g.said == Said::Never);
    // First, so that no run has it for the moment between the two.
    at_use::end_here(shared, asker, id, permission);
    record(shared, asker, id, installed.key, grant)?;
    let user = account(asker).map_or_else(|_| format!("user {asker}"), |u| u.name);
    audit!("{user} took {permission} away from {id}");
    if found.tier == Tier::AtUse {
        // It goes on without it, and its runner has nothing to do with that.
        return Ok(format!("took {permission} away from {id}"));
    }
    if when == When::AsItCloses {
        // One that runs since an earlier no has nothing to keep.
        let runs = !refused && runs::keep_until_closed(shared, asker, id, permission) > 0;
        at_use::changed(shared, asker, Some(id));
        let running = if runs { "; it runs, and has it until it closes" } else { "" };
        return Ok(format!("took {permission} away from {id}{running}"));
    }
    let told = tell_watchers(shared, asker, id, permission);
    let running = if told > 0 { format!("; {told} running told at once") } else { String::new() };
    Ok(format!("took {permission} away from {id}{running}"))
}

/// The app `id` that `uid` runs from a folder, as it last ran, and what it
/// asked of `permission` when they answered for it.
fn given_before(
    shared: &Shared,
    uid: u32,
    id: &str,
    permission: &str,
) -> Option<(Installed, Vec<String>)> {
    let app = shared.lock().developed(uid, id)?.app.clone();
    let said = shared.grants().of(uid, id, &app.key);
    said.into_iter().find(|grant| grant.permission == permission).map(|grant| (app, grant.asked))
}

/// Tells each run of app `id` of user `uid` that watches that `permission`
/// was taken away; how many were told.
fn tell_watchers(shared: &Shared, uid: u32, id: &str, permission: &str) -> usize {
    let line = Answer::Revoked(permission.into()).bytes();
    let mut told = 0;
    shared.watchers().retain(|w| {
        if w.uid != uid || w.id != id {
            return true;
        }
        let sent = (&w.stream).write_all(&line).is_ok();
        told += usize::from(sent);
        sent
    });
    told
}

/// The catalogs set, and why each that is left out is.
fn read_catalogs() -> (Vec<Catalog>, Vec<String>) {
    #[cfg(not(test))]
    let settings = catalogs::SETTINGS;
    #[cfg(test)]
    let settings = state("catalogs-set");
    catalogs::read_all(Path::new(&settings), Path::new(catalogs::DEFAULTS))
}

/// A catalog that could not be read, and why.
struct Unread {
    catalog: String,
    why: String,
}

impl Unread {
    /// What is said of it on a line of text.
    fn note(&self) -> String {
        format!("catalog {} could not be read: {}", self.catalog, self.why)
    }
}

/// The catalogs read anew, and each other, which could not be.
type Opened = (Vec<(Catalog, catalogs::Open)>, Vec<Unread>);

/// Reads every catalog that is on anew, or `only`: each one read, and why
/// each other could not be. What each withdraws is kept
/// ([`learn_withdrawals`]).
fn open_catalogs(shared: &Shared, only: Option<&str>, goes: Goes) -> Result<Opened, String> {
    let (all, _) = read_catalogs();
    let chosen: Vec<Catalog> = match only {
        Some(name) => {
            let catalog = all.into_iter().find(|c| c.name == name).ok_or_else(|| {
                format!("there is no catalog {name}: `bundle catalog` lists them")
            })?;
            if catalog.off {
                return Err(format!("catalog {name} is off"));
            }
            vec![catalog]
        }
        None => all.into_iter().filter(|c| !c.off).collect(),
    };
    if chosen.is_empty() {
        return Err("no catalog is set: `bundle catalog add` adds one".into());
    }
    let mut open = Vec::new();
    let mut failed = Vec::new();
    for catalog in chosen {
        match went_out::catalog(&catalog, goes) {
            Ok(read) => {
                learn_withdrawals(
                    shared,
                    &Source::Catalog(catalog.name.clone()),
                    &read.index,
                    None,
                );
                open.push((catalog, read));
            }
            Err(why) => failed.push(Unread { catalog: catalog.name, why }),
        }
    }
    // What a read lists says which updates wait.
    menus::changed(shared, Place::Everyone);
    Ok((open, failed))
}

/// Keeps for good what `index`, just read from `source`, withdraws that
/// bundled did not know of (ADR 0593), says each in the log, and has the
/// updater act on it at once ([`act_on_withdrawals`]). A feed withdraws
/// only versions of `own`, the ID of the bundle whose feed it is, and its
/// lines; the caller holds no lock of the registry.
fn learn_withdrawals(shared: &Shared, source: &Source, index: &catalogs::Index, own: Option<&str>) {
    let said: Vec<Withdrawn> = index
        .entries
        .iter()
        .filter(|e| own.is_none_or(|own| base_id(&e.id) == base_id(own)))
        .filter_map(|e| {
            let w = e.withdrawn.as_ref()?;
            Some(Withdrawn {
                source: source.clone(),
                id: e.id.clone(),
                version: e.version.clone(),
                sha256: e.sha256.clone(),
                kind: w.kind,
                since: w.since,
                reason: w.reason.clone(),
            })
        })
        .collect();
    if said.is_empty() {
        return;
    }
    let mut registry = shared.lock();
    let new: Vec<Withdrawn> = said.into_iter().filter(|w| registry.withdraw(w.clone())).collect();
    if new.is_empty() {
        return;
    }
    // Kept in memory even if it cannot be written now: the next write
    // carries it, and the next read says it again.
    if let Err(why) = save(&registry) {
        eprintln!("bundled: the withdrawals {} said are not written: {why}", source.words());
    }
    drop(registry);
    // A version that is stopped offers nothing, in whosever place it is.
    runs::changed(shared, Place::Everyone);
    for w in &new {
        audit!(
            "{} withdrew {} {} as {}: {}",
            w.source.words(),
            w.id,
            w.version,
            w.kind.word(),
            w.reason
        );
    }
    let (flags, signal) = &shared.wake;
    flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).withdrawals = true;
    signal.notify_all();
}

/// `bundle search WORD...`: what the catalogs list, read anew; a catalog
/// that cannot be read is searched as it last was, and said.
fn search(
    shared: &Shared,
    connection: &mut Connection,
    words: &[String],
) -> Result<String, String> {
    let _reading = shared.catalogs();
    let (open, failed) = open_catalogs(shared, None, Goes::Asked)?;
    let state = &PathBuf::from(state("catalogs"));
    let (all, _) = read_catalogs();
    let mut notes: Vec<String> = failed.iter().map(Unread::note).collect();
    let mut found = 0;
    for catalog in all.iter().filter(|c| !c.off) {
        let index = match open.iter().find(|(c, _)| c.name == catalog.name) {
            Some((_, read)) => Some(read.index.clone()),
            None => catalogs::read_index(state, &catalog.name).inspect(|index| {
                let day = util::time_text(index.read, "%Y-%m-%d", true);
                notes.push(format!("catalog {} as it was on {day}", catalog.name));
            }),
        };
        let flaws = catalogs::read_flaws(state, &catalog.name);
        for entry in index.iter().flat_map(|index| index.search(words)) {
            let hit = Hit {
                catalog: catalog.name.clone(),
                id: entry.id.clone(),
                version: entry.version.clone(),
                name: entry.name.clone(),
                flags: catalogs::flags(flaws.as_ref(), &entry.id, &entry.version),
            };
            connection.send(&Answer::Hit(hit)).map_err(|e| format!("{e}"))?;
            found += 1;
        }
    }
    let mut said = format!("{found} found");
    for note in notes {
        said += &format!("; {note}");
    }
    Ok(said)
}

/// Why no catalog could be read, as one line that ends in the ID of the
/// error it is.
fn none_read(failed: &[Unread]) -> String {
    let notes: Vec<String> = failed.iter().map(Unread::note).collect();
    format!("{} (APP-103)", notes.join("; "))
}

/// [`open_catalogs`], with an ID at the end of each refusal: one for no
/// catalog set to be read, and one for the catalog asked for that is not
/// there or is off.
fn open_for_asker(shared: &Shared, only: Option<&str>) -> Result<Opened, String> {
    open_catalogs(shared, only, Goes::Asked)
        .map_err(|why| format!("{why} ({})", if only.is_some() { "APP-101" } else { "APP-103" }))
}

/// The catalogs of `failed`, as the document of a search says them.
fn unread_pairs(failed: Vec<Unread>) -> Vec<(String, String)> {
    failed.into_iter().map(|u| (u.catalog, u.why)).collect()
}

/// `bundle search --json`: what the catalogs that could be read list,
/// read anew, of every bundle whose ID or name holds every word, or of
/// every bundle with none; the catalogs that could not be, with why, are
/// not searched as they last were: their bundles could not be fetched.
/// The document is sent whatever came of it, and when no catalog could be
/// read it is empty but for them, and an error ending in APP-103 follows.
fn search_json(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    words: &[String],
) -> Result<String, String> {
    let (hits, unread, refusal) = {
        let _reading = shared.catalogs();
        match open_for_asker(shared, None) {
            Err(why) => (Vec::new(), Vec::new(), Some(why)),
            Ok((open, failed)) if open.is_empty() => {
                let why = none_read(&failed);
                (Vec::new(), unread_pairs(failed), Some(why))
            }
            Ok((open, failed)) => {
                let state = &PathBuf::from(state("catalogs"));
                let mut hits = Vec::new();
                for (catalog, read) in &open {
                    let flaws = catalogs::read_flaws(state, &catalog.name);
                    for entry in read.index.search(words) {
                        hits.push(Hit {
                            catalog: catalog.name.clone(),
                            id: entry.id.clone(),
                            version: entry.version.clone(),
                            name: entry.name.clone(),
                            flags: catalogs::flags(flaws.as_ref(), &entry.id, &entry.version),
                        });
                    }
                }
                (hits, unread_pairs(failed), None)
            }
        }
    };
    // What the asker has installed of each, or else what everyone has.
    let hits: Vec<(Hit, Option<String>)> = {
        let registry = shared.lock();
        hits.into_iter()
            .map(|hit| {
                let installed = registry
                    .installed(Place::User(asker), &hit.id)
                    .or_else(|| registry.installed(Place::Everyone, &hit.id))
                    .map(|i| i.version.clone());
                (hit, installed)
            })
            .collect()
    };
    let found = hits.len();
    let document =
        crate::json::line(&documents::Search::of(hits, unread)).map_err(|fail| fail.message)?;
    connection.send(&Answer::Document(document)).map_err(|e| format!("{e}"))?;
    refusal.map_or_else(|| Ok(format!("{found} found")), Err)
}

/// A file fetched from a catalog.
struct Fetched {
    /// The catalog that lists it.
    catalog: String,
    /// Where it is, in that catalog's downloads.
    file: PathBuf,
}

/// Fetches the newest version of `word` that `catalog`, or the first
/// catalog that lists it, lists; or, when its ID came from a catalog
/// already here, that catalog's. `word` is a full ID, or a word that the
/// catalogs read find ([`catalog_id`]). The catalogs are read anew first,
/// and the file is checked against its length and SHA-256 as it comes.
/// What cannot be done ends in the ID of its error: APP-101 when no
/// catalog lists it and APP-103 when none could be read.
fn fetch_newest(
    shared: &Shared,
    asker: u32,
    word: &str,
    catalog: Option<&str>,
    everyone: bool,
    sha256: Option<&str>,
) -> Result<Fetched, String> {
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let bound_of = |id: &str| {
        let registry = shared.lock();
        let own = if everyone { None } else { registry.catalog_bound(place, id) };
        own.or_else(|| registry.catalog_bound(Place::Everyone, id)).map(|b| b.catalog.clone())
    };
    let only_for = |id: &str| -> Result<Option<String>, String> {
        let bound = bound_of(id);
        if let (Some(bound), Some(asked)) = (&bound, catalog)
            && bound != asked
        {
            return Err(format!(
                "{id} comes from catalog {bound}, since its first install from it"
            ));
        }
        Ok(catalog.map(String::from).or(bound))
    };
    // A full ID reads only the catalog it is bound to; a word, every one,
    // to find the ID first.
    let known = manifest::bundle::check_full_id(word).is_ok();
    let first = if known { only_for(word)? } else { catalog.map(String::from) };
    let _reading = shared.catalogs();
    let (mut open, failed) = open_for_asker(shared, first.as_deref())?;
    if open.is_empty() {
        return Err(none_read(&failed));
    }
    let (id, only) = if known {
        (word.to_string(), first)
    } else {
        let indexes: Vec<(&str, &catalogs::Index)> =
            open.iter().map(|(catalog, read)| (catalog.name.as_str(), &read.index)).collect();
        let id = catalog_id(&indexes, &failed, word)?;
        let only = only_for(&id)?;
        (id, only)
    };
    let mut chosen = None;
    for (catalog, read) in &mut open {
        if only.as_deref().is_some_and(|only| catalog.name != only) {
            continue;
        }
        if let Some(entry) = read.index.newest(&id).cloned() {
            chosen = Some((catalog.name.clone(), read, entry));
            break;
        }
    }
    let Some((name, read, entry)) = chosen else {
        let mut why = match &only {
            Some(only) => format!("catalog {only} does not list {id}"),
            None => format!("no catalog lists {id}"),
        };
        for note in failed.iter().map(Unread::note) {
            why += &format!("; {note}");
        }
        return Err(why + " (APP-101)");
    };
    if let Some(why) = another_file(&name, &id, &entry, sha256) {
        return Err(why);
    }
    Ok(Fetched { catalog: name, file: read.fetch(&entry)? })
}

/// The ID that `word` names in the catalogs read, each a name and its
/// index (ADR 0931): of the bundles whose short name, or one of whose
/// commands, it is. One line's full ID when it names one line; the ID,
/// whose newest line installs, when it names several lines of it. The
/// catalogs of `failed` are said when it names none.
///
/// # Errors
///
/// When it names no bundle there (APP-101), or the bundles of several IDs,
/// which are said, to choose one by its ID.
fn catalog_id(
    indexes: &[(&str, &catalogs::Index)],
    failed: &[Unread],
    word: &str,
) -> Result<String, String> {
    let hits: Vec<(&str, &catalogs::Entry)> = indexes
        .iter()
        .flat_map(|(catalog, index)| {
            index.matching(word).into_iter().map(|entry| (*catalog, entry))
        })
        .collect();
    let mut ids: Vec<&str> = hits.iter().map(|(_, entry)| base_id(&entry.id)).collect();
    ids.sort_unstable();
    ids.dedup();
    match ids.as_slice() {
        [] => {
            let mut why = format!("no bundle in your catalogs is called {word}");
            for note in failed.iter().map(Unread::note) {
                why += &format!("; {note}");
            }
            Err(why + " (APP-101)")
        }
        [id] => {
            let mut full: Vec<&str> = hits.iter().map(|(_, entry)| entry.id.as_str()).collect();
            full.sort_unstable();
            full.dedup();
            Ok(match full.as_slice() {
                [one] => (*one).to_string(),
                _ => (*id).to_string(),
            })
        }
        several => {
            let named: Vec<String> = several
                .iter()
                .map(|id| {
                    let mut from: Vec<&str> = hits
                        .iter()
                        .filter(|(_, entry)| base_id(&entry.id) == *id)
                        .map(|(catalog, _)| *catalog)
                        .collect();
                    from.dedup();
                    format!("{id} (catalog {})", from.join(", "))
                })
                .collect();
            Err(format!(
                "{} bundles in your catalogs are called {word}: {}; install one by its ID",
                several.len(),
                named.join(", ")
            ))
        }
    }
}

/// Why `entry`, the file `catalog` lists for `id` now, is not the one whose
/// SHA-256 `wanted` names, ending in APP-102; none when it is, or none was
/// named. It is said before the file is fetched.
fn another_file(
    catalog: &str,
    id: &str,
    entry: &catalogs::Entry,
    wanted: Option<&str>,
) -> Option<String> {
    let wanted = wanted.filter(|wanted| !wanted.eq_ignore_ascii_case(&entry.sha256))?;
    Some(format!(
        "catalog {catalog} now lists {id} {}, a file whose SHA-256 is not {wanted}: read its \
         sheet again (APP-102)",
        entry.version
    ))
}

/// `bundle install ID`: the newest version of `id` that `catalog`, or the
/// first catalog that lists it, lists; or, when `id` came from a catalog
/// already here, that catalog's. Fetched by the client, checked against
/// its targets, then installed as a file is; with `sha256`, only if that
/// is the file's.
fn get(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    id: &str,
    catalog: Option<&str>,
    (everyone, yes): (bool, bool),
    sha256: Option<&str>,
) -> Result<String, String> {
    let fetched = fetch_newest(shared, asker, id, catalog, everyone, sha256)?;
    let archive = File::open(&fetched.file).map_err(|e| format!("{}: {e}", fetched.file.display()));
    let result = archive.and_then(|archive| {
        let how = How { yes, from: Some(&fetched.catalog), ..How::default() };
        install(shared, Some(connection), asker, &archive, everyone, how)
    });
    let _ = fs::remove_file(&fetched.file);
    shared.sheet.forget(&fetched.file);
    result
}

/// `bundle sheet ID`: fetches the newest version of `id` as an install
/// does, checks it as an install does, and sends its sheet and facts; it
/// installs nothing and leaves nothing unpacked. The file stays in its
/// catalog's downloads, named by its SHA-256, for the install that
/// follows, which finds it there; the file of the sheet read before goes.
/// The sheet is that of an install for everyone, the one that can run
/// services; it is unpacked in the asker's own folder.
fn sheet_of(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    id: &str,
    from: Option<&str>,
) -> Result<String, String> {
    let fetched = fetch_newest(shared, asker, id, from, false, None)?;
    shared.sheet.keep(&fetched.file);
    let archive =
        File::open(&fetched.file).map_err(|e| format!("{}: {e}", fetched.file.display()))?;
    let (places, path) = open_place(Place::User(asker))?;
    let working = working_name("installing")?;
    places.make(&working, 0o700).map_err(|e| format!("{path}/{working}: {e}"))?;
    let to = Unpacking { place: Place::Everyone, places: &places, path: &path, working: &working };
    let how = How { from: Some(&fetched.catalog), sheet_only: true, ..How::default() };
    let result = install_in(shared, Some(connection), asker, &archive, &to, how);
    let _ = places.remove_tree(&working, 0);
    result
}

/// A bundle whose catalog, or own feed, lists a newer version.
struct Pending {
    installed: Installed,
    /// Its catalog, or none for its own feed (ADR 0390).
    catalog: Option<String>,
    newest: String,
    /// The full ID of the line it moves to, for a bundle with no line whose
    /// catalog lists lines of its ID (ADR 0917).
    moves_to: Option<String>,
    /// Why the catalog says the newer version was built again, if it did.
    rebuild_reason: Option<String>,
    /// What is new in it, if its publisher said.
    news: Option<String>,
    held: bool,
    /// Why it waits for this machine's wave, in the lines to say, or none
    /// when it is taken now (ADR 0544).
    waits: Option<Vec<String>>,
    /// The newer version, fetched and checked by the client.
    file: Option<std::path::PathBuf>,
}

impl Pending {
    /// What a held bundle says of what waits: the version it would update
    /// to, or the line it would move to, and how to let it.
    fn held_note(&self) -> String {
        let id = &self.installed.id;
        let waits = match &self.moves_to {
            Some(line) => format!("{line} {}", self.newest),
            None => self.newest.clone(),
        };
        format!(
            "{id} is held at {}, so {waits} waits: `bundle unhold {id}` lets it update",
            self.installed.version
        )
    }
}

/// Why the update of `installed` to `entry`, the newest version `catalog`
/// lists, waits for this machine's wave, in the lines to say, or none
/// when it is taken now (ADR 0544): when the catalog signs no rollout of
/// it, the wave open reaches this machine, or it ends a known flaw of the
/// version that runs. A rollout that cannot be read holds it back, with
/// why, unless it is a fix.
fn waits_for_wave(
    read: &mut catalogs::Open,
    catalog: &str,
    installed: &Installed,
    entry: &catalogs::Entry,
) -> Option<Vec<String>> {
    let rollout = match read.rollout(entry) {
        Ok(None) => return None,
        Ok(Some(rollout)) => Ok(rollout),
        Err(why) => Err(why),
    };
    let flaws = catalogs::read_flaws(Path::new(&state("catalogs")), catalog);
    let fixes = catalogs::fixes_a_flaw(
        flaws.as_ref(),
        (&installed.id, &installed.version),
        (&entry.id, &entry.version),
    );
    match rollout {
        Ok(rollout) => {
            let canary = crate::sysupdate::online::Settings::load().is_ok_and(|s| s.canary);
            let number = crate::sysupdate::online::wave_number();
            catalogs::waiting(&installed.id, &entry.version, Some(&rollout), number, canary, fixes)
        }
        Err(why) => (!fixes).then(|| {
            vec![
                format!("{} {}: its rollout cannot be read: {why}", installed.id, entry.version),
                format!("`bundle update {}` takes it now", installed.id),
            ]
        }),
    }
}

/// What a waiting update says, a line each: the first as it is, the
/// others set in.
fn wave_lines(lines: &[String]) -> impl Iterator<Item = String> + '_ {
    lines
        .iter()
        .enumerate()
        .map(|(n, line)| if n == 0 { line.clone() } else { format!("  {line}") })
}

/// The list of known flaws kept of the catalog a bundle is trusted as
/// coming from, if it is one's (ADR 0389).
fn kept_flaws(trust: &Trust) -> Option<dkv::flaws::List> {
    catalogs::read_flaws(Path::new(&state("catalogs")), trust.catalog()?)
}

/// The most flaws a history event names.
const FLAWS_NAMED: usize = 5;

/// The daily check of installed bundles (ADR 0389): reads anew each
/// catalog that installed bundles come from, which fetches its list of
/// known flaws, then tells the history and the log of each installed
/// version that list knows flaws of, once for each change. Where nothing
/// `goes_out` by itself, the lists that were read before are gone by. Gives
/// the names of the catalogs it read.
fn check_flaws(shared: &Shared, goes_out: bool) -> Vec<String> {
    let installed: Vec<(Installed, String)> = {
        let registry = shared.lock();
        registry
            .installed
            .iter()
            .filter_map(|i| {
                let bound = registry.catalog_bound(i.place, &i.id)?;
                Some((i.clone(), bound.catalog.clone()))
            })
            .collect()
    };
    let mut names: Vec<&str> = installed.iter().map(|(_, c)| c.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let (all, _) = read_catalogs();
    let kept = &PathBuf::from(state("catalogs"));
    let history = history::read(&state(history::HISTORY));
    // What the next sign-in says (ADR 0504); kept as it was when a
    // catalog could not be read, since its bundles' flaws are not known.
    let mut lines = Vec::new();
    let mut read_all = true;
    let mut read_names = Vec::new();
    for name in names {
        let Some(catalog) = all.iter().find(|c| c.name == name && !c.off) else { continue };
        if goes_out {
            let read = {
                let _reading = shared.catalogs();
                went_out::catalog(catalog, Goes::ByItself)
            };
            match read {
                Ok(read) => {
                    read_names.push(name.to_string());
                    learn_withdrawals(shared, &Source::Catalog(name.into()), &read.index, None);
                }
                Err(why) => {
                    eprintln!("bundled: the daily check could not read catalog {name}: {why}");
                    read_all = false;
                    continue;
                }
            }
        }
        let Some(list) = catalogs::read_flaws(kept, name) else { continue };
        for (i, _) in installed.iter().filter(|(_, c)| c == name) {
            let found: Vec<_> = list.of(&i.id, &i.version).collect();
            if found.is_empty() {
                continue;
            }
            let mut note: Vec<String> = found
                .iter()
                .take(FLAWS_NAMED)
                .map(|f| format!("{} ({}) in {}", f.id, f.severity.word(), f.component))
                .collect();
            if found.len() > FLAWS_NAMED {
                note.push(format!("and {} more", found.len() - FLAWS_NAMED));
            }
            let note = note.join(", ");
            lines.push(format!(
                "bundled: {} {} for {} has known flaws: {note}",
                i.id,
                i.version,
                whom(i.place)
            ));
            let said = history
                .iter()
                .rev()
                .find(|e| {
                    e.what == What::Flawed
                        && e.place == i.place
                        && e.id == i.id
                        && e.from.as_deref() == Some(i.version.as_str())
                })
                .is_some_and(|e| e.note == note);
            if said {
                continue;
            }
            eprintln!(
                "bundled: {} {} for {} has known flaws: {note}",
                i.id,
                i.version,
                whom(i.place)
            );
            add_history(&Event {
                when: now(),
                place: i.place,
                id: i.id.clone(),
                what: What::Flawed,
                from: Some(i.version.clone()),
                to: None,
                by: None,
                note,
            });
        }
    }
    if read_all && crate::sign_in_notices::put("bundled", &lines) {
        let body = format!(
            "{}\nbundle update installs a fixed version once its catalog has one",
            lines.join("\n")
        );
        let _ = crate::notifyd::send(
            "bundled",
            "Installed apps have known flaws",
            &body,
            crate::notifyd::Urgency::Normal,
        );
    }
    menus::changed(shared, Place::Everyone);
    read_names
}

/// The daily read of each catalog whose index of Python packages pip is
/// offered, and that [`check_flaws`] did not read, `read` (ADR 0916): a
/// read keeps the metadata the index was written from new, and the index
/// is offered only while that metadata is good.
fn refresh_python_indexes(shared: &Shared, read: &[String]) {
    let (all, _) = read_catalogs();
    for name in catalogs::indexed(Path::new(python_index::PUBLIC)) {
        if read.contains(&name) {
            continue;
        }
        let Some(catalog) = all.iter().find(|c| c.name == name && !c.off) else { continue };
        let _reading = shared.catalogs();
        if let Err(why) = went_out::catalog(catalog, Goes::ByItself) {
            eprintln!("bundled: the daily read of catalog {name}, for its Python packages: {why}");
        }
    }
}

/// Takes away each index of Python packages whose metadata has expired, read
/// that day or not.
fn drop_expired_python_indexes(shared: &Shared) {
    {
        let _reading = shared.catalogs();
        catalogs::drop_expired(
            Path::new(&state("catalogs")),
            Path::new(python_index::PUBLIC),
            tuf::time::now(),
        );
    }
    menus::changed(shared, Place::Everyone);
}

/// The daily read of the feed of each installed bundle from no catalog
/// that names one (ADR 0390), for what it withdraws (ADR 0593).
fn read_feeds(shared: &Shared) {
    let from_feeds: Vec<Installed> = {
        let registry = shared.lock();
        let installed = registry.installed.iter();
        installed.filter(|i| registry.catalog_bound(i.place, &i.id).is_none()).cloned().collect()
    };
    for installed in from_feeds {
        let read = {
            let _reading = shared.catalogs();
            read_feed(shared, &installed, Goes::ByItself)
        };
        if let Err(why) = read {
            eprintln!("bundled: the daily check, for {}: {why}", whom(installed.place));
        }
    }
}

/// Why a file of `id` at `version`, whose SHA-256 is `sha256`, may not
/// install in `place`: a catalog or feed withdrew that version of it, or
/// that file (ADR 0593).
fn withdrawn_refusal(
    registry: &Registry,
    place: Place,
    id: &str,
    version: &str,
    sha256: &str,
) -> Option<String> {
    let w = registry
        .withdrawal(place, id, version)
        .or_else(|| registry.withdrawn_file(place, id, sha256))?;
    let day = util::time_text(i64::try_from(w.since).unwrap_or(i64::MAX), "%Y-%m-%d", true);
    Some(format!("{id} {} was withdrawn by {} on {day}: {}", w.version, w.source.words(), w.reason))
}

/// Why `installed` may not run: a catalog or feed withdrew its version
/// as malicious, which stopped it (ADR 0593).
fn stopped_refusal(registry: &Registry, installed: &Installed) -> Option<String> {
    let w = registry.stopped(installed.place, &installed.id)?;
    Some(format!(
        "{} {} was stopped by {}: {}; remove it, or `bundle update {}` takes a fixed version",
        installed.id,
        installed.version,
        w.source.words(),
        w.reason,
        installed.id
    ))
}

/// Acts on each withdrawal that applies to an installed version (ADR
/// 0593). A malicious version is stopped ([`stop_withdrawn`]). Then
/// bundled goes back from a withdrawn version to the one kept beside it,
/// with that one's data, if it is not withdrawn too, and does not hold
/// it there. With nothing good kept, a broken version keeps running and
/// a malicious one stays stopped, and where the place updates by itself
/// the next good version is taken at once. Each withdrawal of an
/// installed version is told once, in the history; the sign-in notice
/// says those that stay ([`tell_of_withdrawals`]).
fn act_on_withdrawals(shared: &Shared) {
    let hit: Vec<(Installed, Withdrawn)> = {
        let registry = shared.lock();
        let applies = |i: &Installed| registry.withdrawal(i.place, &i.id, &i.version).cloned();
        registry.installed.iter().filter_map(|i| Some((i.clone(), applies(i)?))).collect()
    };
    let history = history::read(&state(history::HISTORY));
    let mut updates: Vec<(Place, String)> = Vec::new();
    for (Installed { place, id, version, .. }, w) in hit {
        // An install or removal may have come in between.
        if shared.lock().installed(place, &id).is_none_or(|i| i.version != version) {
            continue;
        }
        let mut note = format!("{}, by {}: {}", w.kind.word(), w.source.words(), w.reason);
        if w.kind == catalogs::Kind::Malicious {
            match stop_withdrawn(shared, place, &id, &version, &w) {
                Ok(_) => {
                    menus::changed(shared, place);
                    note.push_str("; it is stopped");
                }
                Err(why) => {
                    eprintln!("bundled: {id} {version} for {} is not stopped: {why}", whom(place));
                    let _ = write!(note, "; it could not be stopped: {why}");
                }
            }
        }
        // Told once for each version and kind.
        let said = history.iter().any(|e| {
            e.what == What::Withdrawn
                && e.place == place
                && e.id == id
                && e.from.as_deref() == Some(version.as_str())
                && e.note.starts_with(w.kind.word())
        });
        if !said {
            add_history(&Event {
                when: now(),
                place,
                id: id.clone(),
                what: What::Withdrawn,
                from: Some(version.clone()),
                to: None,
                by: None,
                note,
            });
        }
        let good_kept = {
            let registry = shared.lock();
            let kept = registry.previous(place, &id);
            kept.is_some_and(|then| registry.withdrawal(place, &id, &then.version).is_none())
        };
        let mut back = false;
        if good_kept {
            let note = format!("{version} was withdrawn by {}: {}", w.source.words(), w.reason);
            let how = Back { by: None, note, hold: false, from: Some(&version) };
            match go_back(shared, place, &id, &how) {
                Ok(_) => back = true,
                Err(why) => eprintln!(
                    "bundled: {id} {version} for {} could not go back from its withdrawn \
                     version: {why}",
                    whom(place)
                ),
            }
        }
        if !back && shared.lock().automatic(place).is_some() && went_out::by_itself() {
            updates.push((place, id));
        }
    }
    let mut places: Vec<Place> = updates.iter().map(|(place, _)| *place).collect();
    places.sort();
    places.dedup();
    for place in places {
        let ids: Vec<String> =
            updates.iter().filter(|(at, _)| *at == place).map(|(_, id)| id.clone()).collect();
        update_place(shared, place, &ids);
    }
    tell_of_withdrawals(shared);
}

/// Stops version `version` of bundle `id` in `place`, which `w` withdrew
/// as malicious (ADR 0593), if it is still the one installed: its folder
/// is made root's alone, so that no run of it can start; its services are
/// dropped, their accounts and data kept; and each of its runs is told to
/// end. Its commands stay, and say why it does not run ([`find`]). It
/// stays installed, stopped, until it is removed or a good version takes
/// its place. It is done under the registry's lock, so that a version an
/// install puts in its place meanwhile is not the one stopped. Whether it
/// changed anything.
fn stop_withdrawn(
    shared: &Shared,
    place: Place,
    id: &str,
    version: &str,
    w: &Withdrawn,
) -> Result<bool, String> {
    let registry = shared.lock();
    if registry.installed(place, id).is_none_or(|i| i.version != version) {
        return Ok(false);
    }
    let (places, path) = open_place(place)?;
    let at = names::entry(&places, id, &registry.folder_of(id))
        .map_err(|e| format!("{path}/{id}: {e}"))?;
    let folder = places.dir_at(&at).map_err(|e| format!("{path}/{at}: {e}"))?;
    let st = folder.stat().map_err(|e| format!("{path}/{at}: {e}"))?;
    if st.st_uid != 0 {
        return Err(format!("{path}/{at} is not bundled's"));
    }
    let mut changed = false;
    if st.st_mode & 0o7777 != 0o500 {
        set_root(&folder, 0o500).map_err(|e| format!("{path}/{at}: {e}"))?;
        changed = true;
    }
    let mut said = String::new();
    // Its services, which run for everyone (ADR 0385).
    if place == Place::Everyone {
        for (name, record) in records() {
            if record.id != id {
                continue;
            }
            changed = true;
            if let Some(why) = drop_service(&name) {
                let _ = write!(said, "; its service {name} is not wholly stopped: {why}");
            }
        }
    }
    // Those who run an install of their own of it, not everyone's.
    let own: Vec<u32> = registry
        .installed
        .iter()
        .filter(|i| i.id == id)
        .filter_map(|i| match i.place {
            Place::User(uid) => Some(uid),
            Place::Everyone => None,
        })
        .collect();
    drop(registry);
    let why = format!("{} withdrew {version}: {}", w.source.words(), w.reason);
    let told = tell_stopped(shared, place, id, &own, &why);
    if changed || told > 0 {
        audit!(
            "bundled stopped {id} {version} for {}, which {} withdrew as malicious: {}; {told} \
             running told to end{said}",
            whom(place),
            w.source.words(),
            w.reason
        );
    }
    Ok(changed || told > 0)
}

/// Tells each run of bundle `id` of `place` that it was stopped, `why`,
/// on its `watch` connection, and forgets it: of everyone's, each run but
/// those of the people in `own`, who run an install of their own. How
/// many were told.
fn tell_stopped(shared: &Shared, place: Place, id: &str, own: &[u32], why: &str) -> usize {
    let line = Answer::Withdrawn(why.into()).bytes();
    let mut told = 0;
    shared.watchers().retain(|w| {
        let theirs = match place {
            Place::Everyone => !own.contains(&w.uid),
            Place::User(uid) => w.uid == uid,
        };
        if w.id != id || !theirs {
            return true;
        }
        told += usize::from((&w.stream).write_all(&line).is_ok());
        false
    });
    told
}

/// The sign-in notice of the installed versions a withdrawal applies to.
const WITHDRAWN_NOTICE: &str = "bundled-withdrawn";

/// Puts each installed version a withdrawal applies to on the sign-in
/// screens (ADR 0504), and tells notifyd when that changed: at once, of
/// a stopped one.
fn tell_of_withdrawals(shared: &Shared) {
    let (lines, stopped) = {
        let registry = shared.lock();
        let mut lines = Vec::new();
        let mut stopped = false;
        for i in &registry.installed {
            let Some(w) = registry.withdrawal(i.place, &i.id, &i.version) else { continue };
            let left = match w.kind {
                catalogs::Kind::Malicious => {
                    stopped = true;
                    "it is stopped: remove it, or"
                }
                catalogs::Kind::Broken => "it runs until",
            };
            lines.push(format!(
                "bundled: {} {} for {} was withdrawn by {}: {}; {left} `bundle update {}` takes \
                 a fixed version",
                i.id,
                i.version,
                whom(i.place),
                w.source.words(),
                w.reason,
                i.id
            ));
        }
        (lines, stopped)
    };
    if crate::sign_in_notices::put(WITHDRAWN_NOTICE, &lines) {
        let urgency = if stopped {
            crate::notifyd::Urgency::Critical
        } else {
            crate::notifyd::Urgency::Normal
        };
        let _ = crate::notifyd::send(
            "bundled",
            "A version of an installed app was withdrawn",
            &lines.join("\n"),
            urgency,
        );
    }
}

/// Whether the bundle `id` installed in `place` with no line may move to a
/// line: one that runs services stays as it is, since a bundle with a line
/// runs none yet (ADR 0917), and so does one whose manifest cannot be read.
fn may_move(registry: &Registry, place: Place, id: &str) -> bool {
    installed_manifest(registry, place, id).is_ok_and(|manifest| manifest.services.is_empty())
}

/// The bundles of `place`, or those of `ids`, whose catalogs list a newer
/// version, or, for one with no line, lines of its ID (ADR 0387), each
/// fetched when `fetch` and it is neither held nor waiting for its wave;
/// what could not be read; and how many are up to date. The caller holds
/// the catalogs. A catalog's rollout (ADR 0544) holds back
/// the update of a bundle not named in `ids`: one that is named is taken
/// at once, as a version named to `sysupdate stage` is.
fn find_updates(
    shared: &Shared,
    place: Place,
    ids: &[String],
    fetch: bool,
    goes: Goes,
) -> Result<(Vec<Pending>, Vec<String>, usize), String> {
    let mut notes = Vec::new();
    let candidates: Vec<(Installed, Option<String>, bool)> = {
        let registry = shared.lock();
        let mut all = Vec::new();
        for id in ids {
            if registry.installed(place, id).is_none() {
                return Err(format!("{id} is not installed for {}", whose_word(place)));
            }
        }
        for installed in registry.installed.iter().filter(|i| i.place == place) {
            if !ids.is_empty() && !ids.contains(&installed.id) {
                continue;
            }
            let catalog = registry.catalog_bound(place, &installed.id).map(|b| b.catalog.clone());
            let held = registry.held(place, &installed.id).is_some();
            all.push((installed.clone(), catalog, held));
        }
        all
    };
    let mut names: Vec<&str> = candidates.iter().filter_map(|(_, c, _)| c.as_deref()).collect();
    names.sort_unstable();
    names.dedup();
    let mut open = Vec::new();
    for name in names {
        match open_catalogs(shared, Some(name), goes) {
            Ok((read, failed)) => {
                open.extend(read);
                notes.extend(failed.iter().map(Unread::note));
            }
            Err(why) => notes.push(why),
        }
    }
    let mut pending = Vec::new();
    let mut current = 0;
    let named = !ids.is_empty();
    for (installed, catalog, held) in candidates {
        let Some(catalog) = catalog else {
            let asked = ids.contains(&installed.id);
            match from_feed(shared, &installed, held, fetch, asked, goes) {
                Ok(Feeding::Newer(p)) => pending.push(*p),
                Ok(Feeding::Current) => current += 1,
                Ok(Feeding::None) => {}
                Err(why) => notes.push(why),
            }
            continue;
        };
        let Some((_, read)) = open.iter_mut().find(|(c, _)| c.name == catalog) else { continue };
        let (entry, moves_to) = match read.index.offer(&installed.id, &installed.version) {
            Some(Offer::Newer(entry)) => (entry, None),
            Some(Offer::Line(entry)) if may_move(&shared.lock(), place, &installed.id) => {
                let line = entry.id.clone();
                (entry, Some(line))
            }
            _ => {
                current += 1;
                continue;
            }
        };
        // A withdrawn version is left at once, ahead of the waves (ADR
        // 0593).
        let withdrawn =
            shared.lock().withdrawal(place, &installed.id, &installed.version).is_some();
        let waits = if held || named || withdrawn {
            None
        } else {
            waits_for_wave(read, &catalog, &installed, &entry)
        };
        let file = if fetch && !held && waits.is_none() {
            match read.fetch(&entry) {
                Ok(file) => Some(file),
                Err(why) => {
                    notes.push(format!("{} {}: {why}", installed.id, entry.version));
                    None
                }
            }
        } else {
            None
        };
        let catalog = Some(catalog);
        pending.push(Pending {
            installed,
            catalog,
            newest: entry.version,
            moves_to,
            rebuild_reason: entry.rebuild_reason,
            news: entry.news,
            held,
            waits,
            file,
        });
    }
    Ok((pending, notes, current))
}

/// What a bundle from no catalog's own feed says.
enum Feeding {
    /// It names no feed.
    None,
    /// Its feed lists no newer version.
    Current,
    /// Its feed lists this one.
    Newer(Box<Pending>),
}

/// Reads anew the feed of `installed`, from no catalog, if its manifest
/// names one (ADR 0390), and keeps what it withdraws of the bundle's own
/// ID (ADR 0593). The caller holds the catalogs.
fn read_feed(
    shared: &Shared,
    installed: &Installed,
    goes: Goes,
) -> Result<Option<catalogs::Open>, String> {
    let (place, id) = (installed.place, &installed.id);
    let manifest = installed_manifest(&shared.lock(), place, id)?;
    let Some(update) = &manifest.update else { return Ok(None) };
    let open = went_out::feed((place, id), &update.feed.0, &update.key.0, goes)
        .map_err(|why| format!("{id}: its feed: {why}"))?;
    learn_withdrawals(shared, &Source::Feed(place), &open.index, Some(id));
    Ok(Some(open))
}

/// What `installed`, from no catalog, has from its own feed (ADR 0390):
/// a newer version, fetched when `fetch` and it is not held. That it
/// names no feed is said only when it was `asked` for.
fn from_feed(
    shared: &Shared,
    installed: &Installed,
    held: bool,
    fetch: bool,
    asked: bool,
    goes: Goes,
) -> Result<Feeding, String> {
    let id = &installed.id;
    let Some(mut open) = read_feed(shared, installed, goes)? else {
        return if asked {
            Err(format!("{id} came from a file and names no feed, so nothing updates it"))
        } else {
            Ok(Feeding::None)
        };
    };
    let Some(entry) = open.index.newest(id).cloned().filter(|e| {
        catalogs::compare_versions(&e.version, &installed.version) == std::cmp::Ordering::Greater
    }) else {
        return Ok(Feeding::Current);
    };
    let file = if fetch && !held {
        Some(open.fetch(&entry).map_err(|why| format!("{id} {}: {why}", entry.version))?)
    } else {
        None
    };
    Ok(Feeding::Newer(Box::new(Pending {
        installed: installed.clone(),
        catalog: None,
        newest: entry.version,
        moves_to: None,
        rebuild_reason: entry.rebuild_reason,
        news: entry.news,
        held,
        waits: None,
        file,
    })))
}

/// Whose bundles a place holds, as words.
fn whose_word(place: Place) -> &'static str {
    match place {
        Place::Everyone => "everyone",
        Place::User(_) => "you",
    }
}

/// `bundle update`: updates the asker's bundles or everyone's, each from
/// the catalog it came from, to the newest version that catalog lists
/// (ADR 0384). One that asks for more than the version it replaces shows
/// its sheet and asks; a held one is left as it is.
fn update(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    ids: &[String],
    everyone: bool,
    (check, yes): (bool, bool),
    goes: Goes,
) -> Result<String, String> {
    if everyone && asker != 0 && !check {
        return Err("updating for everyone is an administrator's: run elevate bundle update \
                    --for-everyone"
            .into());
    }
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let (pending, notes, current) = {
        let _reading = shared.catalogs();
        find_updates(shared, place, ids, !check, goes)?
    };
    let mut said = String::new();
    let waiting = pending.iter().filter(|p| p.waits.is_some()).count();
    // What waits for its wave is neither to update nor up to date.
    let waits =
        if waiting == 0 { String::new() } else { format!(", {waiting} waiting for their wave") };
    if check {
        let events = history::read(&state(history::HISTORY));
        for p in &pending {
            if let Some(lines) = &p.waits {
                for line in wave_lines(lines) {
                    connection.send(&Answer::Note(line)).map_err(|e| format!("{e}"))?;
                }
                continue;
            }
            // A move to a line is told in words: its row would say the
            // version it already is.
            if let Some(line) = &p.moves_to {
                let note = if p.held {
                    p.held_note()
                } else {
                    format!("{} would move to its line: {line} {}", p.installed.id, p.newest)
                };
                connection.send(&Answer::Note(note)).map_err(|e| format!("{e}"))?;
                continue;
            }
            let held_reason =
                if p.held { hold_facts(&events, place, &p.installed.id).1 } else { None };
            let available = Available {
                place,
                id: p.installed.id.clone(),
                from: p.installed.version.clone(),
                to: p.newest.clone(),
                catalog: p.catalog.clone(),
                held: p.held,
                held_reason,
                rebuild_reason: p.rebuild_reason.clone(),
                news: p.news.clone(),
            };
            connection.send(&Answer::Available(available)).map_err(|e| format!("{e}"))?;
        }
        if let Some(since) = shared.lock().automatic(place) {
            let day = util::time_text(i64::try_from(since).unwrap_or(0), "%Y-%m-%d", true);
            let whose = if everyone { "Everyone's" } else { "Your" };
            let note = format!("{whose} bundles update by themselves, daily, since {day}");
            connection.send(&Answer::Note(note)).map_err(|e| format!("{e}"))?;
        }
        said += &format!("{} to update, {current} up to date{waits}", pending.len() - waiting);
    } else {
        let (mut updated, mut left) = (0, 0);
        for p in pending {
            let id = &p.installed.id;
            if p.held {
                connection.send(&Answer::Note(p.held_note())).map_err(|e| format!("{e}"))?;
                left += 1;
                continue;
            }
            if let Some(lines) = &p.waits {
                for line in wave_lines(lines) {
                    connection.send(&Answer::Note(line)).map_err(|e| format!("{e}"))?;
                }
                continue;
            }
            let Some(file) = p.file else {
                left += 1;
                continue;
            };
            let how = How {
                yes,
                from: p.catalog.as_deref(),
                update: true,
                automatic: false,
                feed: p.catalog.is_none(),
                moves: p.moves_to.is_some(),
                ..How::default()
            };
            let result = File::open(&file)
                .map_err(|e| format!("{}: {e}", file.display()))
                .and_then(|archive| {
                    install(shared, Some(&mut *connection), asker, &archive, everyone, how)
                });
            let _ = fs::remove_file(&file);
            let note = match result {
                Ok(what) => {
                    updated += 1;
                    what
                }
                Err(why) => {
                    left += 1;
                    format!("{id} {}: {why}", p.newest)
                }
            };
            connection.send(&Answer::Note(note)).map_err(|e| format!("{e}"))?;
        }
        said += &format!("{updated} updated, {left} not, {current} up to date{waits}");
    }
    for note in notes {
        said += &format!("; {note}");
    }
    Ok(said)
}

/// Updates the bundles of each place that updates by itself (ADR 0384),
/// as [`update_place`] does.
fn update_by_themselves(shared: &Shared) {
    let places: Vec<Place> = shared.lock().automatic.iter().map(|(place, _)| *place).collect();
    for place in places {
        update_place(shared, place, &[]);
    }
}

/// Updates the bundles of `place`, a place that updates by itself, or
/// those of `ids` there, whatever their waves say: as `bundle update`
/// does, but one that asks for more than the version it replaces waits
/// for a person's yes, and a held one is left alone.
///
/// The caller made sure that bundled goes out by itself
/// ([`went_out::by_itself`]).
fn update_place(shared: &Shared, place: Place, ids: &[String]) {
    let found = {
        let _reading = shared.catalogs();
        find_updates(shared, place, ids, true, Goes::ByItself)
    };
    let (pending, notes, _) = match found {
        Ok(found) => found,
        Err(why) => {
            eprintln!("bundled: updating the bundles of {} by themselves: {why}", whom(place));
            return;
        }
    };
    for note in notes {
        eprintln!("bundled: updating by themselves: {note}");
    }
    for p in pending.into_iter().filter(|p| !p.held) {
        if let Some(lines) = &p.waits {
            // Taken the day its wave opens; said each day it waits.
            eprintln!(
                "bundled: {} for {} waits: {}",
                p.installed.id,
                whom(place),
                lines.join("; ")
            );
            continue;
        }
        let Some(file) = p.file else { continue };
        let (asker, everyone) = match place {
            Place::Everyone => (0, true),
            Place::User(uid) => (uid, false),
        };
        let how = How {
            yes: true,
            from: p.catalog.as_deref(),
            update: true,
            automatic: true,
            feed: p.catalog.is_none(),
            moves: p.moves_to.is_some(),
            ..How::default()
        };
        let result = File::open(&file)
            .map_err(|e| format!("{}: {e}", file.display()))
            .and_then(|archive| install(shared, None, asker, &archive, everyone, how));
        let _ = fs::remove_file(&file);
        let id = &p.installed.id;
        let (from, to) = (&p.installed.version, &p.newest);
        let source = p
            .catalog
            .as_ref()
            .map_or_else(|| "from its feed".to_string(), |c| format!("from catalog {c}"));
        match result {
            Ok(_) => match &p.moves_to {
                Some(line) => eprintln!(
                    "bundled: {} for {} by itself, {source}",
                    moved_said(id, line, to),
                    whom(place)
                ),
                None => eprintln!(
                    "bundled: updated {id} {from} to {to} for {} by itself, {source}",
                    whom(place)
                ),
            },
            Err(why) => {
                let waits = why.starts_with(WAITS) || why.starts_with(MANAGER_WAITS);
                eprintln!("bundled: {id} {to} for {}: {why}", whom(place));
                // Said once for each version, not each day.
                let said = history::read(&state(history::HISTORY)).iter().any(|e| {
                    e.what == What::Waiting
                        && e.place == place
                        && e.id == *id
                        && e.to.as_deref() == Some(to.as_str())
                });
                if !said || !waits {
                    add_history(&Event {
                        when: now(),
                        place,
                        id: id.clone(),
                        what: if waits { What::Waiting } else { What::Failed },
                        from: Some(from.clone()),
                        to: Some(to.clone()),
                        by: None,
                        note: why,
                    });
                }
            }
        }
    }
}

/// The data folders of each app installed for everyone that runs
/// services, and the IDs of all the apps installed for everyone.
fn data_requests(shared: &Shared) -> (Vec<sizes::Request>, Vec<String>) {
    let registry = shared.lock();
    let ids: Vec<String> = registry
        .installed
        .iter()
        .filter(|i| i.place == Place::Everyone)
        .map(|i| i.id.clone())
        .collect();
    let requests = ids
        .iter()
        .filter_map(|id| {
            let manifest = installed_manifest(&registry, Place::Everyone, id).ok()?;
            let folders: Vec<String> = services::accounts(&manifest)
                .iter()
                .map(|account| services::data_folder(&manifest.id.0, account))
                .collect();
            (!folders.is_empty()).then(|| sizes::Request { id: id.clone(), folders })
        })
        .collect();
    (requests, ids)
}

/// Measures what the data of the services of each app installed for
/// everyone takes, in a process of its own at idle priority, and keeps it
/// in `sizes.json`. A person's data is walked as they ask of an app of
/// theirs ([`sizes::asked`]).
fn measure_data(shared: &Shared) {
    let (requests, installed) = data_requests(shared);
    let lines = if requests.is_empty() {
        Vec::new()
    } else {
        match sizes::measure(sizes::PROGRAM, &requests, sizes::KILL_AFTER) {
            Ok(lines) => lines,
            Err(why) => {
                eprintln!("bundled: measuring what the apps' data takes: {why}");
                return;
            }
        }
    };
    for line in &lines {
        if let sizes::Line::Error(why) = line {
            eprintln!("bundled: measuring what the apps' data takes: {why}");
        }
    }
    let mut kept = sizes::Sizes::read(&read_state(sizes::FILE).unwrap_or_default());
    if kept.apply(&lines, &installed, now() * 1000)
        && let Err(why) = write_whole(&state(sizes::FILE), &kept.text(), 0o600)
    {
        eprintln!("bundled: what the apps' data takes is not kept: {why}");
    }
}

/// What the last walk found of the data of the services of app `id`, if it
/// is installed for everyone and the walk reached it.
fn data_size_of(id: &str) -> Option<sizes::DataSize> {
    sizes::Sizes::read(&read_state(sizes::FILE).unwrap_or_default()).data_size(id)
}

/// Does the work of a day ([`daily`]) some minutes after bundled starts, then
/// daily, and at once when a place turns updating by themselves on. While an
/// update waits for tonight, it wakes too for the start of the window, and at
/// least each hour, which is when a request is looked at ([`tonight_tick`]).
/// It acts on withdrawals ([`act_on_withdrawals`]) as bundled starts, at once
/// when a read of a catalog or feed learns a new one, and daily.
fn updater(shared: &Shared) {
    let mut next = Instant::now() + AUTOMATIC_FIRST;
    // What came with the installation, before anything else: people may be
    // about to sign in.
    let mut fetch_at = comes_with::install_due(shared, false).then(|| Instant::now() + FETCH_FIRST);
    loop {
        let window_at = waiting_nap().map(|nap| Instant::now() + nap);
        let mut is_daily = false;
        let mut withdrawals = false;
        {
            let (flags, signal) = &shared.wake;
            let mut wake = flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            loop {
                if wake.withdrawals {
                    wake.withdrawals = false;
                    withdrawals = true;
                    break;
                }
                if wake.updates {
                    wake.updates = false;
                    is_daily = true;
                    break;
                }
                if wake.tonight {
                    wake.tonight = false;
                    break;
                }
                let at = Instant::now();
                if at >= next {
                    is_daily = true;
                    break;
                }
                if window_at.is_some_and(|due| at >= due) || fetch_at.is_some_and(|due| at >= due) {
                    break;
                }
                let until = [window_at, fetch_at].into_iter().flatten().fold(next, Instant::min);
                wake = signal
                    .wait_timeout(wake, until - at)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            }
        }
        if withdrawals {
            act_on_withdrawals(shared);
            continue;
        }
        if fetch_at.is_some_and(|due| Instant::now() >= due) {
            fetch_at = comes_with::install_due(shared, true).then(|| Instant::now() + FETCH_EVERY);
        }
        if is_daily {
            next = Instant::now() + AUTOMATIC_EVERY;
            daily(shared, went_out::by_itself());
        }
        tonight_tick(shared);
    }
}

/// The work of a day. What goes to the internet is done only where bundled
/// `goes_out` by itself: the reads of the catalogs and feeds, for flaws and
/// what was withdrawn, and the updates of the places that turned them on
/// ([`update_by_themselves`]). The rest goes by what is here.
fn daily(shared: &Shared, goes_out: bool) {
    let read = check_flaws(shared, goes_out);
    if goes_out {
        refresh_python_indexes(shared, &read);
        read_feeds(shared);
    }
    drop_expired_python_indexes(shared);
    // Again what failed before, and what was just read.
    act_on_withdrawals(shared);
    if goes_out && !shared.lock().automatic.is_empty() {
        update_by_themselves(shared);
    }
    at_use::note_open(shared);
    measure_data(shared);
}

/// The requests for tonight, as bundled last kept them.
fn read_wanted() -> tonight::Wanted {
    tonight::Wanted::read(&read_state(tonight::FILE).unwrap_or_default())
}

/// Keeps `wanted` as the requests for tonight.
fn save_wanted(wanted: &tonight::Wanted) -> Result<(), String> {
    write_whole(&state(tonight::FILE), &wanted.text(), tonight::MODE)
}

/// The window apps install in, by the restart time updates.toml(5) has
/// now, read at each plan so that a time changed is seen at the next wake.
fn window_now() -> tonight::Window {
    let settings = crate::sysupdate::online::Settings::load().ok();
    tonight::Window::of(settings.as_ref().and_then(|settings| settings.restart.as_deref()))
}

/// How long the updater sleeps for a request that waits, none when there
/// is none.
fn waiting_nap() -> Option<Duration> {
    let waiting = !read_wanted().wanted.is_empty();
    waiting.then(|| tonight::nap(window_now(), now(), &tonight::local_second_of_day))
}

/// Has the requests for tonight looked at again at the next wake.
fn wake_tonight(shared: &Shared) {
    let (flags, signal) = &shared.wake;
    flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tonight = true;
    signal.notify_all();
}

/// Installs the updates asked for tonight when this wake falls in the
/// window with time left, one at a time, each as `update_by_themselves`
/// installs one, and notes the requests whose window passed without them:
/// the machine was off, or bundled not running, and they go on to the next
/// window. None starts outside the window, since an app's service
/// restarting in the day is what the person put off.
fn tonight_tick(shared: &Shared) {
    let window = window_now();
    let plan = {
        let _writing = shared.tonight();
        let mut wanted = read_wanted();
        if wanted.wanted.is_empty() {
            return;
        }
        let plan = tonight::plan(&wanted, window, now(), &tonight::local_second_of_day);
        for (id, ms) in &plan.missed {
            wanted.missed(id, *ms);
        }
        if !plan.missed.is_empty()
            && let Err(why) = save_wanted(&wanted)
        {
            eprintln!("bundled: the requests for tonight are not kept: {why}");
        }
        plan
    };
    for id in plan.install {
        // An install before this one may have taken the window's time.
        if !window.may_start(tonight::local_second_of_day(now())) {
            break;
        }
        let want = {
            let _reading = shared.tonight();
            read_wanted().get(&id).cloned()
        };
        let Some(want) = want else { continue };
        install_tonight(shared, &want);
        // Done, failed, held or waiting for a yes: each is told in the
        // history, and the request has had its turn.
        let _writing = shared.tonight();
        let mut wanted = read_wanted();
        if wanted.cancel(&id)
            && let Err(why) = save_wanted(&wanted)
        {
            eprintln!("bundled: the requests for tonight are not kept: {why}");
        }
    }
}

/// Installs the newest version of the app of `want`, as asked, with the
/// history's `by` the one who asked: the app is held and left alone, asks
/// for more than the version before and the person did not say yes, or is
/// done, or failed, which the history says too.
fn install_tonight(shared: &Shared, want: &tonight::Want) {
    let id = &want.id;
    let found = {
        let _reading = shared.catalogs();
        find_updates(shared, Place::Everyone, std::slice::from_ref(id), true, Goes::Asked)
    };
    let (pending, notes, _) = match found {
        Ok(found) => found,
        Err(why) => {
            // The app was removed since.
            eprintln!("bundled: installing {id} tonight, as asked: {why}");
            return;
        }
    };
    for note in notes {
        eprintln!("bundled: installing {id} tonight: {note}");
    }
    let Some(p) = pending.into_iter().find(|p| p.installed.id == *id) else {
        // Nothing newer than what is installed: updated by hand since.
        return;
    };
    let (from, to) = (p.installed.version.clone(), p.newest.clone());
    let told = |what: What, note: String| Event {
        when: now(),
        place: Place::Everyone,
        id: id.clone(),
        what,
        from: Some(from.clone()),
        to: Some(to.clone()),
        by: Some(want.by),
        note,
    };
    if p.held {
        add_history(&told(
            What::Failed,
            format!(
                "held at {from}: not updated tonight, as asked; `bundle unhold {id}` lets it update"
            ),
        ));
        return;
    }
    let Some(file) = p.file else {
        add_history(&told(What::Failed, "its file could not be fetched".into()));
        return;
    };
    let how = How {
        // What the person said yes to was the version asked for.
        yes: want.yes && want.to == to,
        from: p.catalog.as_deref(),
        update: true,
        automatic: false,
        feed: p.catalog.is_none(),
        moves: p.moves_to.is_some(),
        tonight: Some(want.by),
        dry: false,
        sheet_only: false,
        facts: false,
        only: None,
        handed: false,
        comes_with: false,
    };
    let result = File::open(&file)
        .map_err(|e| format!("{}: {e}", file.display()))
        .and_then(|archive| install(shared, None, 0, &archive, true, how));
    let _ = fs::remove_file(&file);
    match result {
        Ok(_) => match &p.moves_to {
            Some(line) => eprintln!(
                "bundled: {} for everyone, in the window, as asked",
                moved_said(id, line, &to)
            ),
            None => eprintln!(
                "bundled: updated {id} {from} to {to} for everyone, in the window, as asked"
            ),
        },
        Err(why) => {
            let waits = why.starts_with(WAITS);
            eprintln!("bundled: {id} {to} for everyone, as asked tonight: {why}");
            // Said once for each version, not each night.
            let said = history::read(&state(history::HISTORY)).iter().any(|e| {
                e.what == What::Waiting
                    && e.place == Place::Everyone
                    && e.id == *id
                    && e.to.as_deref() == Some(to.as_str())
            });
            if !said || !waits {
                add_history(&told(if waits { What::Waiting } else { What::Failed }, why));
            }
        }
    }
}

/// `bundle update --for-everyone --not-tonight`: takes `ids` off the
/// requests for tonight.
fn take_off_tonight(shared: &Shared, ids: &[String]) -> Result<String, String> {
    if ids.is_empty() {
        return Err("--not-tonight names the apps to take off tonight's window".into());
    }
    let _writing = shared.tonight();
    let mut wanted = read_wanted();
    let said: Vec<String> = ids
        .iter()
        .map(|id| {
            if wanted.cancel(id) {
                format!("{id} no longer installs tonight")
            } else {
                format!("{id} was not to install tonight")
            }
        })
        .collect();
    save_wanted(&wanted)?;
    Ok(said.join("; "))
}

/// `bundle update --for-everyone --tonight`: asks that the updates of
/// `ids`, or of every app that has one, are installed in tonight's window
/// and not now. An update that asks for more than the version it replaces
/// is answered with what it asks for, and queued only with a yes; one
/// that is held is left. When apps are named and one cannot be queued,
/// none is. `by` is the user who asked.
fn tonight_ask(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    ids: &[String],
    (on, yes, by): (bool, bool, u32),
) -> Result<String, String> {
    if asker != 0 {
        return Err("installing tonight is an administrator's: run elevate bundle update \
                    --for-everyone --tonight"
            .into());
    }
    if !on {
        return take_off_tonight(shared, ids);
    }
    let window = window_now().words();
    let (pending, notes, _) = {
        let _reading = shared.catalogs();
        // Without a yes, the new versions are fetched to see what they ask for.
        find_updates(shared, Place::Everyone, ids, !yes, Goes::Asked)?
    };
    let with_update: Vec<String> = pending.iter().map(|p| p.installed.id.clone()).collect();
    let asked_ms = now() * 1000;
    let mut wants = Vec::new();
    let mut left = Vec::new();
    for p in pending {
        let id = p.installed.id.clone();
        if p.held {
            left.push(p.held_note());
            continue;
        }
        if let Some(lines) = &p.waits {
            left.extend(wave_lines(lines));
            continue;
        }
        if !yes {
            let Some(file) = &p.file else {
                left.push(format!("{id} {}: its file could not be fetched", p.newest));
                continue;
            };
            let how = How {
                yes: false,
                from: p.catalog.as_deref(),
                update: true,
                automatic: false,
                feed: p.catalog.is_none(),
                moves: p.moves_to.is_some(),
                tonight: Some(by),
                dry: true,
                sheet_only: false,
                facts: false,
                only: None,
                handed: false,
                comes_with: false,
            };
            let result = File::open(file).map_err(|e| format!("{}: {e}", file.display())).and_then(
                |archive| install(shared, Some(&mut *connection), 0, &archive, true, how),
            );
            let _ = fs::remove_file(file);
            match result {
                Err(why) if why == tonight::CHECKED => {}
                Err(why) => {
                    left.push(format!("{id} {}: {why}", p.newest));
                    continue;
                }
                Ok(_) => {}
            }
        }
        wants.push(tonight::Want { id, to: p.newest, yes, by, asked_ms, missed_ms: None });
    }
    for id in ids {
        if !with_update.contains(id) {
            left.push(format!("{id} has no update to install tonight"));
        }
    }
    if !ids.is_empty() && !left.is_empty() {
        return Err(left.join("; "));
    }
    for note in notes.into_iter().chain(left) {
        connection.send(&Answer::Note(note)).map_err(|e| format!("{e}"))?;
    }
    if wants.is_empty() {
        return Ok("nothing is left to install tonight".into());
    }
    {
        let _writing = shared.tonight();
        let mut wanted = read_wanted();
        for want in &wants {
            wanted.ask(want.clone());
        }
        save_wanted(&wanted)?;
    }
    wake_tonight(shared);
    for want in &wants {
        audit!(
            "{} asked that {} {} be installed in tonight's window",
            whom(Place::User(by)),
            want.id,
            want.to
        );
    }
    Ok(match wants.as_slice() {
        [one] => format!("{} installs tonight, {window}", one.id),
        many => format!("{} apps install tonight, {window}", many.len()),
    })
}

/// Whether an update that asks for `more` than the version it replaces
/// waits for a person's yes instead of being installed: one that updates
/// by itself always does, and one asked for tonight unless the person said
/// yes to what it asks for. An update only checked for tonight is looked
/// at in the sheet's words, not held.
fn waits_for_yes(how: &How<'_>, more: &[String]) -> bool {
    !more.is_empty() && !how.dry && (how.automatic || (how.tonight.is_some() && !how.yes))
}

/// `bundle update --automatic on|off`: whether the asker's bundles, or
/// everyone's, update by themselves.
fn automatic(shared: &Shared, asker: u32, everyone: bool, on: bool) -> Result<String, String> {
    if everyone && asker != 0 {
        return Err("this is an administrator's: run elevate bundle update --for-everyone \
                    --automatic"
            .into());
    }
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let whose = if everyone { "Everyone's bundles" } else { "Your bundles" };
    let mut registry = shared.lock();
    if !registry.set_automatic(place, on, now()) {
        return Ok(format!(
            "{whose} {} by themselves already",
            if on { "update" } else { "do not update" }
        ));
    }
    save(&registry)?;
    drop(registry);
    audit!(
        "{} turned updating by themselves {} for the bundles of {}",
        whom(Place::User(asker)),
        if on { "on" } else { "off" },
        whom(place)
    );
    if on {
        let (flags, signal) = &shared.wake;
        flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).updates = true;
        signal.notify_all();
        if !went_out::by_itself() {
            return Ok(format!(
                "{whose} update by themselves once check = \"off\" is gone from updates.toml(5), \
                 which keeps Dukovo from looking for updates by itself: update set --check notify"
            ));
        }
        Ok(format!(
            "{whose} update by themselves from now on, daily, from their catalogs; one that asks \
             for more waits for your yes"
        ))
    } else {
        Ok(format!("{whose} update only when you say, from now on"))
    }
}

/// `bundle rollback`: goes back to the version the bundle replaced, which
/// is then the one kept, so that doing it again goes forward (ADR 0384).
fn rollback(shared: &Shared, asker: u32, id: &str, everyone: bool) -> Result<String, String> {
    if everyone && asker != 0 {
        return Err(format!(
            "going back for everyone is an administrator's: run elevate bundle rollback \
             --for-everyone {id}"
        ));
    }
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let back = Back { by: Some(asker), note: String::new(), hold: true, from: None };
    go_back(shared, place, id, &back)
}

/// `bundle forget`: forgets the publisher's key and the catalog the ID
/// `id` is bound to, for everyone (an administrator's) or the asker, when
/// no bundle of it is installed there (ADR 0925). What its old publisher's
/// app kept there is set aside, as when a catalog takes an ID (ADR 0592),
/// and what people allowed that key is forgotten, so an app of another
/// key never starts with them. The next install binds the ID anew, after
/// the sheet's warning of a key this computer does not know.
fn forget(shared: &Shared, asker: u32, id: &str, everyone: bool) -> Result<String, String> {
    let id = base_id(id);
    if everyone && asker != 0 {
        return Err(format!(
            "forgetting a key for everyone is an administrator's: run elevate bundle forget \
             --for-everyone {id}"
        ));
    }
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let flag = if everyone { " --for-everyone" } else { "" };
    let registry = shared.lock();
    if registry.installed.iter().any(|i| i.place == place && base_id(&i.id) == id) {
        return Err(format!(
            "{id} is installed for {}: remove it first, with bundle remove{flag} {id}",
            whose_word(place)
        ));
    }
    let (Some(key), catalog) =
        (registry.bound(place, id).cloned(), registry.catalog_bound(place, id).cloned())
    else {
        return Ok(format!("{id} is bound to no key for {}", whose_word(place)));
    };
    let folder = registry.folder_of(id);
    drop(registry);
    let when = now();
    // Set aside before the binding goes, so that a failure leaves both.
    let aside = set_aside(&shared.data, place, (id, &folder), when)?;
    let mut registry = shared.lock();
    registry.unbind(place, id);
    save(&registry)?;
    drop(registry);
    let mut grants = shared.grants();
    let uid = match place {
        Place::User(uid) => Some(uid),
        Place::Everyone => None,
    };
    for uid in grants.forget_key(uid, id, &key.key) {
        save_grants(&grants, uid)?;
    }
    drop(grants);
    let theirs = |who: u32| uid.is_none_or(|uid| uid == who);
    shared.openers.change(theirs, uid.is_none(), |choices| choices.forget_key(id, &key.key))?;
    shared.added.forget_app(uid, id)?;
    let since = util::time_text(i64::try_from(key.since).unwrap_or(i64::MAX), "%Y-%m-%d", true);
    let from = catalog.map_or_else(String::new, |c| format!(" and catalog {}", c.catalog));
    audit!("{id} unbound for {} from key {}{from}", whom(place), key.key.encoded());
    add_history(&Event {
        when,
        place,
        id: id.into(),
        what: What::Forgotten,
        from: None,
        to: None,
        by: Some(asker),
        note: format!("key {}{from}, bound since {since}", key.key.encoded()),
    });
    let kept = if aside.is_empty() {
        String::new()
    } else {
        format!("; what it kept is set aside in {}", aside.join(", "))
    };
    Ok(format!(
        "forgot key {}{from} of {id} for {}, bound since {since}: the next install of {id} binds \
         it anew{kept}",
        key.key.encoded(),
        whose_word(place)
    ))
}

/// Why and how bundled goes back to the version a bundle replaced.
struct Back<'a> {
    /// Who asked, or none for bundled itself.
    by: Option<u32>,
    /// Why, for the history, when bundled itself goes back.
    note: String,
    /// Whether to hold the bundle at that version.
    hold: bool,
    /// The version to go back from, when it must still be that one.
    from: Option<&'a str>,
}

/// Goes back to the version of bundle `id` in `place` that the one there
/// replaced, and holds it there if `back` says: for the person who
/// asked, or by bundled itself when a new version failed its health
/// check or was withdrawn, which its note says, in the history. A
/// version a catalog or feed withdrew is never gone back to (ADR 0593).
fn go_back(shared: &Shared, place: Place, id: &str, back: &Back<'_>) -> Result<String, String> {
    let Back { by, ref note, hold, from: only } = *back;
    let mut registry = shared.lock();
    let Some(current) = registry.installed(place, id).cloned() else {
        return Err(format!("{id} is not installed for {}", whose_word(place)));
    };
    if let Some(only) = only
        && current.version != only
    {
        return Err(format!("{id} is {} now, not {only}", current.version));
    }
    let Some(then) = registry.previous(place, id).cloned() else {
        return Err(format!("{id} {} replaced no version that is kept", current.version));
    };
    if let Some(w) = registry.withdrawal(place, id, &then.version) {
        return Err(format!(
            "{id} {} was withdrawn by {}: {}; it is not gone back to",
            then.version,
            w.source.words(),
            w.reason
        ));
    }
    let (places, path) = open_place(place)?;
    let at = names::entry(&places, id, &registry.folder_of(id))
        .map_err(|e| format!("{path}/{id}: {e}"))?;
    let kept = previous_name(&at);
    let folder = format!("{path}/{kept}");
    // The kept folder: bundled's, sealed, and the very one recorded.
    match places.stat_at(&kept).map_err(|e| format!("{folder}: {e}"))? {
        Some(st)
            if st.st_uid == 0
                && st.st_mode & libc::S_IFMT == libc::S_IFDIR
                && st.st_mode & 0o7777 == 0o555 => {}
        _ => return Err(format!("{folder} is not the sealed version bundled kept")),
    }
    let checked = signed::check_folder(Path::new(&folder))?;
    let list = fs::read(format!("{folder}/{}", sums::LIST)).map_err(|e| format!("{e}"))?;
    let list = sums::hex(&sums::sha256(&list));
    if checked.key != then.key || list != then.list || checked.manifest.version.0 != then.version {
        return Err(format!("{folder} is not the version recorded"));
    }
    let others = commands_in_reach(&registry, place, id);
    for command in &checked.manifest.commands {
        let name = command.name.to_string();
        if let Some(other) = others.iter().find(|(c, _)| *c == name) {
            return Err(format!("its command {name} is one {} adds now", other.1));
        }
    }
    // The version it goes back from, whose services it replaces.
    let from = installed_manifest(&registry, place, id).ok();
    let swapping = working_name("swapping")?;
    places.rename(&at, &swapping).map_err(|e| format!("{path}/{at}: {e}"))?;
    if let Err(e) = places.rename(&kept, &at) {
        let _ = places.rename(&swapping, &at);
        return Err(format!("{folder}: {e}"));
    }
    places.rename(&swapping, &kept).map_err(|e| format!("{path}/{swapping}: {e}"))?;
    registry.roll_back(place, id);
    // Held, so that no update, by itself or not, undoes it unasked.
    let held = hold && registry.set_held(place, id, true, now());
    save(&registry)?;
    let linked = make_links(&registry, place)
        .err()
        .map_or_default(|why| format!("; what it adds is not linked: {why}"));
    // A rollback goes forward again, to a version not withdrawn.
    let forward = match registry.withdrawal(place, id, &current.version) {
        Some(_) => String::new(),
        None => format!("; `bundle rollback {id}` goes forward again"),
    };
    drop(registry);
    runs::changed(shared, place);
    let who = by.map_or_else(|| "bundled".into(), |asker| whom(Place::User(asker)));
    audit!(
        "{who} went back to {id} {} for {}, from {}",
        then.version,
        whom(place),
        current.version
    );
    add_history(&Event {
        when: now(),
        place,
        id: id.into(),
        what: What::RolledBack,
        from: Some(current.version.clone()),
        to: Some(then.version.clone()),
        by,
        note: note.clone(),
    });
    let held =
        if held { format!("; it is held there until `bundle unhold {id}`") } else { String::new() };
    let (data, ran) = if place == Place::Everyone && !checked.manifest.services.is_empty() {
        let wanted = socket_uses(&shared.lock(), &checked.manifest, &checked.key);
        let reach = services::reaches(&wanted);
        ("", run_services((&checked.manifest, &at), from.as_ref(), &reach).said)
    } else {
        ("; its data comes back at its next run", String::new())
    };
    Ok(format!(
        "went back to {id} {}, from {}{data}{held}{forward}{linked}{ran}",
        then.version, current.version
    ))
}

/// Who a hold is told as: the person root says it runs for, as the web
/// console's elevated `bundle hold` does, and anyone else as themselves.
fn holder(asker: u32, by: u32) -> u32 {
    if asker == 0 { by } else { asker }
}

/// `bundle hold` and `bundle unhold`: whether updates leave the bundle as
/// it is.
fn hold(
    shared: &Shared,
    (asker, by): (u32, u32),
    id: &str,
    everyone: bool,
    on: bool,
    why: Option<&str>,
) -> Result<String, String> {
    let by = holder(asker, by);
    if everyone && asker != 0 {
        return Err("holding everyone's bundles is an administrator's: run it with elevate and \
                    --for-everyone"
            .into());
    }
    let place = if everyone { Place::Everyone } else { Place::User(asker) };
    let mut registry = shared.lock();
    let Some(installed) = registry.installed(place, id).cloned() else {
        return Err(format!("{id} is not installed for {}", whose_word(place)));
    };
    if !registry.set_held(place, id, on, now()) {
        return Ok(format!("{id} is {} already", if on { "held" } else { "not held" }));
    }
    save(&registry)?;
    drop(registry);
    add_history(&Event {
        when: now(),
        place,
        id: id.into(),
        what: if on { What::Held } else { What::Released },
        from: Some(installed.version.clone()),
        to: None,
        by: Some(by),
        // Why a hold is asked for is its event's note; a release says none.
        note: why.filter(|_| on).unwrap_or_default().into(),
    });
    Ok(if on {
        let kept = why.map_or_default(|why| format!("{}{why}", protocol::REASON_KEPT));
        format!(
            "held {id} at {}: updates leave it as it is until `bundle unhold {id}`{kept}",
            installed.version
        )
    } else {
        format!("{id} updates again")
    })
}

/// `bundle history`: what bundled did to the asker's bundles and
/// everyone's, or to `id`, the newest last; root sees everyone's.
fn history_of(connection: &mut Connection, asker: u32, id: Option<&str>) -> Result<String, String> {
    let events: Vec<Event> = history::read(&state(history::HISTORY))
        .into_iter()
        .filter(|e| asker == 0 || e.place == Place::Everyone || e.place == Place::User(asker))
        .filter(|e| id.is_none_or(|id| e.id == id))
        .collect();
    let shown = &events[events.len().saturating_sub(HISTORY_SHOWN)..];
    for event in shown {
        connection.send(&Answer::Event(event.clone())).map_err(|e| format!("{e}"))?;
    }
    Ok(format!("{} of {} events", shown.len(), events.len()))
}

/// `bundle catalog`: each catalog, and what bundled last read of it.
fn list_catalogs(connection: &mut Connection) -> Result<String, String> {
    let (all, errors) = read_catalogs();
    let state = &PathBuf::from(state("catalogs"));
    for catalog in &all {
        let index = catalogs::read_index(state, &catalog.name);
        let shown = Shown {
            name: catalog.name.clone(),
            url: catalog.url.clone(),
            off: catalog.off,
            default: catalog.default,
            bundles: index.as_ref().map_or(0, |i| i.entries.len()),
            read: index.as_ref().map(|i| i.read),
            expires: index.as_ref().map(|i| i.expires),
        };
        connection.send(&Answer::Catalog(shown)).map_err(|e| format!("{e}"))?;
    }
    let mut said = format!("{} catalogs", all.len());
    for why in errors {
        said += &format!("; left out: {why}");
    }
    Ok(said)
}

/// Makes `path`, a folder, root's with `mode`.
fn make_folder(path: &Path, mode: u32) -> Result<(), String> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(mode)
        .create(path)
        .and_then(|()| fs::set_permissions(path, fs::Permissions::from_mode(mode)))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// `bundle catalog add NAME URL ROOT`: an administrator's. The root must
/// be a root signed by its own keys, and the catalog must read with it
/// before it is kept.
fn catalog_add(
    shared: &Shared,
    asker: u32,
    name: &str,
    url: &str,
    root: &File,
) -> Result<String, String> {
    if asker != 0 {
        return Err("adding a catalog is an administrator's: run elevate bundle catalog add".into());
    }
    let mut bytes = Vec::new();
    root.take(512 * 1024 + 1).read_to_end(&mut bytes).map_err(|e| format!("its root: {e}"))?;
    if bytes.len() > 512 * 1024 {
        return Err("its root is larger than a root may be".into());
    }
    catalogs::check_root(&bytes).map_err(|why| format!("its root: {why}"))?;
    let dir = Path::new(catalogs::SETTINGS).join(name);
    let (all, _) = read_catalogs();
    if let Some(there) = all.iter().find(|c| c.name == name)
        && !there.off
    {
        return Err(format!("there is a catalog {name} already"));
    }
    let catalog = Catalog {
        name: name.into(),
        url: url.into(),
        root: bytes.clone(),
        off: false,
        default: false,
    };
    let _reading = shared.catalogs();
    let state = &PathBuf::from(state("catalogs"));
    let public = Path::new(python_index::PUBLIC);
    let read = catalogs::open(&catalog, state, public).map_err(|why| {
        catalogs::forget(state, public, name);
        format!("{url} does not read as a catalog with that root: {why}")
    })?;
    make_folder(Path::new(catalogs::SETTINGS), 0o755)?;
    make_folder(&dir, 0o755)?;
    write_whole(&dir.join(catalogs::URL_FILE).display().to_string(), &format!("{url}\n"), 0o644)?;
    let root_path = dir.join(catalogs::ROOT_FILE);
    let written = String::from_utf8(bytes).map_err(|_| "its root is not text".to_string())?;
    write_whole(&root_path.display().to_string(), &written, 0o644)?;
    let _ = fs::remove_file(dir.join(catalogs::OFF_FILE));
    // A root of another's in Dukovo's name changes whose apps Dukovo checked.
    runs::changed(shared, Place::Everyone);
    learn_withdrawals(shared, &Source::Catalog(name.into()), &read.index, None);
    let count = read.index.entries.len();
    let lists = format!("{count} bundle{}", if count == 1 { "" } else { "s" });
    audit!("root added catalog {name}, at {url}, which lists {lists}");
    Ok(format!("added catalog {name}, which lists {lists}"))
}

/// `bundle catalog remove NAME`: an administrator's. One the system comes
/// with is turned off, so that Spark does not bring it back; any other
/// is removed. Bundles installed from it stay, bound to it.
fn catalog_remove(shared: &Shared, asker: u32, name: &str) -> Result<String, String> {
    if asker != 0 {
        return Err(
            "removing a catalog is an administrator's: run elevate bundle catalog remove".into()
        );
    }
    let (all, _) = read_catalogs();
    let catalog =
        all.iter().find(|c| c.name == name).ok_or_else(|| format!("there is no catalog {name}"))?;
    let dir = Path::new(catalogs::SETTINGS).join(name);
    let _reading = shared.catalogs();
    if catalog.default {
        write_whole(&dir.join(catalogs::OFF_FILE).display().to_string(), "", 0o644)?;
    } else {
        fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    catalogs::forget(Path::new(&state("catalogs")), Path::new(python_index::PUBLIC), name);
    menus::changed(shared, Place::Everyone);
    audit!("root removed catalog {name}");
    Ok(if catalog.default {
        format!("turned catalog {name} off; `bundle catalog add` with its root turns it on again")
    } else {
        format!("removed catalog {name}")
    })
}

/// A connection that goes on once its request is answered.
enum Lasts {
    /// It hears of a person's launchers.
    Menus(menus::Following),
    /// It is a page of an app in Settings, which hears of what the app is.
    Page(adds::Page),
    /// It is the page of the permissions in Settings.
    Permitted(permitted::Page),
    /// It is a window server's link for permissions, with what it said after
    /// its first line.
    Permissions(Arc<at_use::Link>, UnixStream, Vec<u8>),
}

/// Answers the request that comes on `stream` from a program of the account
/// `asker`. A connection that follows the launchers is handed back, to be
/// run once it is not counted among the requests.
fn serve(shared: &Shared, stream: UnixStream, asker: u32) -> Option<Lasts> {
    let deadline = Instant::now() + REQUEST_TIME;
    let mut fds = Vec::new();
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 512];
    while !bytes.contains(&b'\n') && bytes.len() <= LINE_MAX {
        if readable(&stream, deadline).is_err() {
            return None;
        }
        match signin::receive(&stream, &mut buffer, &mut fds) {
            Ok(0) | Err(_) => return None,
            Ok(n) => bytes.extend_from_slice(&buffer[..n]),
        }
    }
    let end = bytes.iter().position(|&b| b == b'\n')?;
    let rest = bytes.split_off(end + 1);
    bytes.pop();
    let Ok(input) = stream.try_clone() else { return None };
    let input = Timed { stream: input, deadline };
    let mut connection = Connection { stream, input: BufReader::new(input) };
    let request = String::from_utf8(bytes).map_err(|_| "not text".to_string());
    let request = request.and_then(|line| Request::read(&line));
    let goes_on = matches!(
        request,
        Ok(Request::Account { .. }
            | Request::Started { .. }
            | Request::Lend { .. }
            | Request::Permissions)
    );
    if !rest.is_empty() && !goes_on {
        // Nothing comes after a request but an answer to a question, or
        // what the service of an account asks on its connection, or what
        // the runner that authd gives its connection to says.
        let _ = connection.send(&Answer::Error("one request at a time".into()));
        return None;
    }
    let request = request.and_then(|request| by_full_id(&shared.lock(), asker, request));
    let result = match request {
        Err(why) => Err(why),
        Ok(Request::Install { everyone, yes, facts, sha256 }) => match fds.pop() {
            Some(fd) if fds.is_empty() => {
                let only = sha256.as_deref();
                let how = How { yes, facts, only, handed: true, ..How::default() };
                let file = File::from(fd);
                let done = install(shared, Some(&mut connection), asker, &file, everyone, how);
                if let Err(why) = &done {
                    log_refusal(asker, why);
                }
                done
            }
            _ => Err("an install request comes with its archive, and nothing else".into()),
        },
        Ok(Request::CatalogAdd { name, url }) => match fds.pop() {
            Some(fd) if fds.is_empty() => catalog_add(shared, asker, &name, &url, &File::from(fd)),
            _ => Err("adding a catalog comes with its root, and nothing else".into()),
        },
        Ok(Request::Develop { path, what, fresh }) => match fds.pop() {
            Some(fd) if fds.is_empty() => {
                let ask = develop::Ask { path: &path, what, fresh };
                develop::develop(shared, &mut connection, asker, &ask, &File::from(fd))
            }
            _ => Err("running an app from a folder comes with the folder, and nothing else".into()),
        },
        Ok(Request::LauncherAdd { id, name, summary }) => match fds.pop() {
            Some(fd) if fds.is_empty() => {
                added::add(shared, asker, &id, (&name, &summary), &File::from(fd))
            }
            _ => Err("adding a launcher comes with its picture, and nothing else".into()),
        },
        Ok(Request::Started { id, uid, how, by }) => {
            let stream = (&connection.stream, &rest[..]);
            let run = |tree| runs::started(shared, asker, (uid, &id, how, by), &tree, stream);
            match the_tree(&mut fds).and_then(run) {
                Ok(()) => return None,
                Err(why) => Err(why),
            }
        }
        Ok(Request::Lend { id, uid, by }) => {
            let stream = (&connection.stream, &rest[..]);
            let run = |tree| runs::lend(shared, asker, (uid, &id, by), &tree, stream);
            match the_tree(&mut fds).and_then(run) {
                Ok(()) => return None,
                Err(why) => Err(why),
            }
        }
        Ok(_) if !fds.is_empty() => Err("this request comes with no file".into()),
        Ok(Request::DevelopKeys) => develop::keys(shared, &mut connection, asker),
        Ok(Request::DevelopKeyAdd { key, from }) => {
            develop::add_key(shared, &connection, asker, key, &from)
        }
        Ok(Request::DevelopKeyRemove { key }) => develop::remove_key(shared, asker, &key),
        Ok(Request::DevelopAllow { on }) => develop::allow(shared, asker, on),
        Ok(Request::Get { id, catalog, everyone, yes, sha256 }) => {
            let ask = (everyone, yes);
            get(shared, &mut connection, asker, &id, catalog.as_deref(), ask, sha256.as_deref())
        }
        Ok(Request::Sheet { id, from }) => {
            sheet_of(shared, &mut connection, asker, &id, from.as_deref())
        }
        Ok(Request::Search { words, json: false }) => search(shared, &mut connection, &words),
        Ok(Request::Search { words, json: true }) => {
            search_json(shared, &mut connection, asker, &words)
        }
        Ok(Request::Catalogs) => list_catalogs(&mut connection),
        Ok(Request::CatalogRemove { name }) => catalog_remove(shared, asker, &name),
        Ok(Request::Update { ids, everyone, check, yes, unasked }) => {
            // Only the system's own service does so.
            let goes = if unasked && asker == 0 { Goes::ByItself } else { Goes::Asked };
            update(shared, &mut connection, asker, &ids, everyone, (check, yes), goes)
        }
        Ok(Request::Rollback { id, everyone }) => rollback(shared, asker, &id, everyone),
        Ok(Request::Forget { id, everyone }) => forget(shared, asker, &id, everyone),
        Ok(Request::Hold { id, everyone, on, by, why }) => {
            hold(shared, (asker, by), &id, everyone, on, why.as_deref())
        }
        Ok(Request::Tonight { ids, on, yes, by }) => {
            tonight_ask(shared, &mut connection, asker, &ids, (on, yes, by))
        }
        Ok(Request::Automatic { everyone, on }) => automatic(shared, asker, everyone, on),
        Ok(Request::AutomaticForEveryone) => {
            let on = shared.lock().automatic(Place::Everyone).is_some();
            Ok(if on { "on" } else { "off" }.into())
        }
        Ok(Request::History { id }) => history_of(&mut connection, asker, id.as_deref()),
        Ok(Request::Lines { name }) => match lines_of(&shared.lock(), asker, &name) {
            Some(lines) => connection
                .send(&Answer::Lines(lines))
                .map_err(|e| format!("{e}"))
                .map(|()| format!("the lines of {name}")),
            None => Err(format!("no line of {name} is installed")),
        },
        Ok(Request::Default { name, line, everyone }) => {
            set_default(shared, asker, &name, line.as_deref(), everyone)
        }
        Ok(Request::List) => list(shared, &mut connection, asker),
        Ok(Request::Info { id, json }) => info(shared, &mut connection, asker, &id, json),
        Ok(Request::Remove { id, everyone, purge }) => remove(shared, asker, &id, everyone, purge),
        Ok(Request::Run { find: what }) => find(shared, &mut connection, asker, &what),
        Ok(Request::AddOns) => link_commands(&shared.lock(), add_on_place(asker))
            .map(|()| format!("linked the commands of {}'s add-ons", whom(add_on_place(asker)))),
        Ok(Request::Folders { ids }) => folders(shared, &mut connection, asker, &ids),
        Ok(Request::ForgetPerson { uid }) => forget_person(shared, asker, uid),
        Ok(Request::Ask { id, permission, list }) => {
            ask(shared, &connection, asker, &id, &permission, &list)
        }
        Ok(Request::Grant { id, permission, words }) => {
            grant(shared, &connection, asker, &id, &permission, words)
        }
        Ok(Request::PermissionWords { uid, id, permission }) => {
            web::words(shared, &mut connection, asker, (uid, &id, &permission))
        }
        Ok(Request::PermissionGive { uid, id, permission, list }) => {
            web::give(shared, &connection, asker, (uid, &id, &permission), &list)
        }
        Ok(Request::Revoke { id, permission }) => {
            take_away(shared, asker, &id, &permission, When::Now)
        }
        Ok(Request::Watch { id }) => {
            let installed = installed_for(shared, asker, &id);
            // A run of a stopped version that got this far ends too.
            let stopped = installed.as_ref().ok().and_then(|i| stopped_refusal(&shared.lock(), i));
            if let Some(why) = stopped {
                let _ = connection.send(&Answer::Withdrawn(why));
            } else if installed.is_ok()
                && connection.send(&Answer::Ok(format!("watching {id}"))).is_ok()
            {
                runs::watch(shared, asker, id, connection.stream);
            }
            return None;
        }
        Ok(Request::Launchers { uid, follow: true }) => {
            match menus::follow(shared, asker, uid, &connection.stream) {
                Ok(following) => return Some(Lasts::Menus(following)),
                Err(why) => Err(why),
            }
        }
        Ok(Request::Launchers { uid, follow: false }) => {
            match menus::list(shared, asker, uid, &connection.stream) {
                Ok(()) => return None,
                Err(why) => Err(why),
            }
        }
        Ok(Request::Permissions) => match at_use::open(shared, asker, &connection.stream) {
            Ok(link) => return Some(Lasts::Permissions(link, connection.stream, rest)),
            Err(why) => Err(why),
        },
        Ok(Request::LauncherIcon { id, file }) => {
            let sent = menus::icon(shared, asker, &id, &file)
                .and_then(|icon| menus::send_icon(&connection.stream, &id, icon));
            match sent {
                Ok(()) => return None,
                Err(why) => Err(why),
            }
        }
        Ok(Request::LauncherRemove { id }) => added::remove(shared, asker, &id),
        Ok(Request::LauncherTold { id }) => added::told(shared, asker, &id),
        Ok(Request::Openers { of, at }) => match openers::list(shared, asker, of.as_ref(), at) {
            Ok(lines) => {
                let _ = connection.stream.write_all(&lines);
                return None;
            }
            Err(why) => Err(why),
        },
        Ok(Request::FileLines { languages }) => {
            let _ = connection.stream.write_all(&openers::lines(shared, asker, &languages));
            return None;
        }
        Ok(Request::Choose { kinds, launcher, everyone }) => {
            let what = (kinds.as_slice(), launcher.as_deref());
            openers::choose(shared, &connection.stream, asker, what, everyone)
        }
        Ok(Request::Home { uid }) if asker == 0 => {
            // authd waits for no answer.
            bring_home(shared, uid);
            return None;
        }
        Ok(Request::Home { .. }) => {
            Err("only authd, which runs as root, says that a home is there".into())
        }
        Ok(Request::TakesCalls { id }) => {
            match shared.programs.takes_calls(&connection.stream, asker, &id) {
                Ok(()) => return None,
                Err(why) => Err(why),
            }
        }
        Ok(Request::Account { uid }) if asker == 0 => {
            runs::serve_account(shared, uid, connection.stream, rest);
            return None;
        }
        Ok(
            Request::Account { .. }
            | Request::RunOf { .. }
            | Request::Reach { .. }
            | Request::Apps
            | Request::Wish { .. }
            | Request::Asked { .. }
            | Request::Allow { .. },
        ) => Err("only authd, which runs as root, asks for an account's apps".into()),
        Ok(Request::Adds { id }) => adds::list(shared, &mut connection, asker, id.as_deref()),
        Ok(Request::AddsFollowed { id }) => {
            match adds::follow(shared, &connection.stream, asker, id) {
                Ok(page) => return Some(Lasts::Page(page)),
                Err(why) => Err(why),
            }
        }
        Ok(Request::SetSetting { id, model, key, value }) => {
            adds::set(shared, &connection.stream, asker, (&id, &model, &key, &value))
        }
        Ok(Request::PressButton(pressed)) => {
            adds::press(shared, &connection.stream, asker, &pressed)
        }
        Ok(Request::Permitted { follow: true }) => {
            match permitted::follow(shared, &connection.stream, asker) {
                Ok(page) => return Some(Lasts::Permitted(page)),
                Err(why) => Err(why),
            }
        }
        Ok(Request::Permitted { follow: false }) => {
            let listed = permitted::list(shared, &connection.stream, asker);
            listed.and_then(|all| {
                connection.send(&all).map_err(|e| format!("{e}"))?;
                Ok("what the apps may do".into())
            })
        }
        Ok(Request::ClearData(asked)) => clear::clear(shared, &connection.stream, asker, &asked),
        Ok(Request::GivePermission(give)) => {
            permitted::give(shared, &connection.stream, asker, &give)
        }
        Ok(Request::TakePermission(take)) => {
            permitted::take(shared, &connection.stream, asker, &take)
        }
        Ok(Request::TakeBackIdle { on, serial }) => {
            permitted::idle(shared, &connection.stream, asker, (on, serial))
        }
        Ok(Request::DeveloperKey { key }) => {
            let mut registry = shared.lock();
            let done = format!("kept your developer key {}", key.encoded());
            // `bundle develop` says it each time.
            if registry.developer_key(asker) == Some(key) {
                Ok(done)
            } else {
                registry.set_developer_key(asker, key);
                save(&registry).map(|()| done)
            }
        }
    };
    let answer = match result {
        Ok(what) => Answer::Ok(what),
        Err(why) => Answer::Error(why),
    };
    let _ = connection.send(&answer);
    None
}

/// The tree that comes with a run, the one descriptor of `fds`.
fn the_tree(fds: &mut Vec<OwnedFd>) -> Result<Tree, String> {
    match fds.pop() {
        Some(tree) if fds.is_empty() => Ok(Tree::from(tree)),
        _ => Err("a run comes with the tree as its person sees it, and nothing else".into()),
    }
}

/// Moves the folders named by full IDs to their names (ADR 0930), as
/// bundled starts where names are in force, before it answers anything:
/// in each place, the bundles installed there, each with a link by its ID
/// and the version kept beside it, and the add-ons of the lines, with
/// links; then each person's apps' data and its copies, without, as an
/// app's view holds its data at its own path and sees nothing else of
/// `app-data`. Each move is in the audit log. A folder whose name
/// something else has stays where it is, which the log says, and the next
/// start tries again.
fn move_to_names(registry: &Registry) {
    let mut places: Vec<Place> = registry.installed.iter().map(|i| i.place).collect();
    places.push(Place::Everyone);
    places.sort();
    places.dedup();
    for place in places {
        if let Err(why) = move_place_to_names(registry, place) {
            eprintln!("bundled: the folders of {} stay as they are: {why}", whom(place));
        }
    }
    let text = match fs::read_to_string(accounts::PASSWD) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("bundled: people's apps' data stays as it is: {}: {e}", accounts::PASSWD);
            return;
        }
    };
    for user in accounts::users(&text).entries() {
        if let Err(why) = move_home_to_names(registry, user) {
            eprintln!("bundled: the apps' data of {} stays as it is: {why}", user.name);
        }
    }
}

/// Says what a move in the folder at `path` did ([`move_to_names`]).
fn tell_moved(path: &str, moved: &[names::Moved]) {
    for one in moved {
        match one {
            names::Moved::To { from, to } => audit!("moved {path}/{from} to {path}/{to}"),
            names::Moved::Left { from, to } => {
                eprintln!("bundled: left {path}/{from} as it is: {path}/{to} is there");
            }
        }
    }
}

/// Moves the bundles of `place` and the add-ons of their lines to their
/// names ([`move_to_names`]). A bundle with services is moved as an update
/// moves it: its services stop first, and are written again with its new
/// folder, and started.
fn move_place_to_names(registry: &Registry, place: Place) -> Result<(), String> {
    let (places, path) = open_place(place)?;
    for installed in registry.installed.iter().filter(|i| i.place == place) {
        let (id, folder) = (installed.id.clone(), registry.folder_of(&installed.id));
        let moves = names::entry(&places, &id, &folder).is_ok_and(|at| at == id && at != folder)
            && places.stat_at(&folder).is_ok_and(|st| st.is_none());
        let services = installed_manifest(registry, place, &id)
            .ok()
            .filter(|m| place == Place::Everyone && moves && !m.services.is_empty());
        if let Some(manifest) = &services {
            let running: Vec<String> = manifest
                .services
                .iter()
                .map(|s| s.name.0.clone())
                .filter(|name| read_record(name).is_some_and(|r| r.id == id))
                .collect();
            let time = stop_time(manifest.services.iter().map(|s| s.stop.as_ref()?.timeout));
            if let Some(why) = stop_services(&running, time) {
                eprintln!("bundled: left {path}/{id} as it is: {why}");
                continue;
            }
        }
        let moved = names::move_place(&places, &[(id.clone(), folder.clone())])
            .map_err(|e| format!("{path}/{id}: {e}"));
        if let Some(manifest) = &services {
            // Started again whatever came of the move, from where it is.
            let at = names::entry(&places, &id, &folder).unwrap_or(id);
            let reach = services::reaches(&socket_uses(registry, manifest, &installed.key));
            let ran = run_services((manifest, &at), None, &reach);
            eprintln!("bundled: the services of {path}/{at}{}", ran.said);
        }
        tell_moved(&path, &moved?);
    }
    let owner = place_folder(place)?.1;
    let Ok(add_ons) = places.dir_at(ADD_ONS) else { return Ok(()) };
    if add_ons.stat().map_err(|e| format!("{path}/{ADD_ONS}: {e}"))?.st_uid != owner {
        return Err(format!("{path}/{ADD_ONS} is not its owner's"));
    }
    let folder_of = |id: &str| registry.name_of(base_id(id)).map(|name| names::folder(name, id));
    let moved = names::move_entries(&add_ons, folder_of, true)
        .map_err(|e| format!("{path}/{ADD_ONS}: {e}"))?;
    tell_moved(&format!("{path}/{ADD_ONS}"), &moved);
    Ok(())
}

/// Moves the apps' data of `user`, and its copies, to their names
/// ([`move_to_names`]): in their own `app-data`, never through a link.
fn move_home_to_names(registry: &Registry, user: &accounts::User) -> Result<(), String> {
    let Some((app_data, path)) = open_app_data(user)? else { return Ok(()) };
    let folder_of = |id: &str| registry.name_of(base_id(id)).map(|name| names::folder(name, id));
    let moved =
        names::move_entries(&app_data, folder_of, false).map_err(|e| format!("{path}: {e}"))?;
    tell_moved(&path, &moved);
    let copies = app_data
        .dir_at(snapshots::SNAPSHOTS)
        .ok()
        .filter(|copies| copies.stat().is_ok_and(|st| st.st_uid == user.uid));
    if let Some(copies) = copies {
        let path = format!("{path}/{}", snapshots::SNAPSHOTS);
        let moved =
            names::move_entries(&copies, folder_of, false).map_err(|e| format!("{path}: {e}"))?;
        tell_moved(&path, &moved);
    }
    Ok(())
}

/// Moves the apps' data in the home of the account `uid` out of it (ADR
/// 1099): as its person signs in, when a home that was away is there.
fn bring_home(shared: &Shared, uid: u32) {
    let apps = app_data::Names::of(&shared.lock());
    match account(uid) {
        Ok(user) => shared.data.bring_all(&user, &apps),
        Err(why) => eprintln!("bundled: the apps' data of user {uid} is not looked for: {why}"),
    }
}

/// Moves the apps' data in every home that is there out of it (ADR 1099),
/// as bundled starts.
fn bring_homes(shared: &Shared) {
    let text = match fs::read_to_string(accounts::PASSWD) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("bundled: people's apps' data stays as it is: {}: {e}", accounts::PASSWD);
            return;
        }
    };
    let apps = app_data::Names::of(&shared.lock());
    for user in accounts::users(&text).entries() {
        shared.data.bring_all(user, &apps);
    }
}

/// Forgets the bundles whose folders went while bundled was not running.
fn notice(registry: &mut Registry) -> bool {
    let gone: Vec<(Place, String)> = registry
        .installed
        .iter()
        .filter(|i| {
            bundle_folder(registry, i.place, &i.id).is_ok_and(|(path, at)| {
                fs::symlink_metadata(format!("{path}/{at}"))
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            })
        })
        .map(|i| (i.place, i.id.clone()))
        .collect();
    for (place, id) in &gone {
        if let Some(i) = registry.forget(*place, id) {
            audit!("forgot {id} {} of {}: its folder is gone", i.version, whom(*place));
        }
    }
    // A kept version whose folder is gone, or is not bundled's, cannot be
    // gone back to.
    let lost: Vec<(Place, String)> = registry
        .previous
        .iter()
        .filter(|p| {
            bundle_folder(registry, p.place, &p.id).is_ok_and(|(path, at)| {
                fs::symlink_metadata(format!("{path}/{}", previous_name(&at)))
                    .map_or(true, |m| std::os::unix::fs::MetadataExt::uid(&m) != 0)
            })
        })
        .map(|p| (p.place, p.id.clone()))
        .collect();
    for (place, id) in &lost {
        registry.forget_previous(*place, id);
    }
    !gone.is_empty() || !lost.is_empty()
}

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    match args.subcommand() {
        // The walk of the apps' data, which bundled starts as a process of
        // its own (`bundles::sizes`).
        Some(mode) if mode == sizes::MODE => {
            let words: Vec<String> =
                args.rest().iter().map(|word| word.to_string_lossy().into_owned()).collect();
            return Ok(sizes::child(&words));
        }
        Some(other) => return Err(args.unknown(&Arg::Operand(other))),
        None => {}
    }
    if let Some(arg) = args.next()? {
        return Err(args.unknown(&arg));
    }
    // A client that goes away must not end bundled.
    let _ = signal::ignore(libc::SIGPIPE);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(registry::STATE)
        .map_err(|e| util::failed(&registry::STATE, e))?;
    let mut texts: [String; 12] = Default::default();
    for (text, name) in texts.iter_mut().zip(registry::FILES) {
        *text = read_state(name).map_err(|e| util::failed(&state(name), e))?;
    }
    let mut registry = Registry::read(&texts).map_err(util::fail)?;
    registry.developing = develop::read_kept();
    let noticed = notice(&mut registry);
    // What a release before names installed has none yet (ADR 0930).
    let named = registry.names.len();
    for why in registry.name_all(now()) {
        eprintln!("bundled: an ID has no name for its folders: {why}");
    }
    if noticed || registry.names.len() != named {
        save(&registry).map_err(util::fail)?;
    }
    let in_force = names::in_force(names::MARK);
    if in_force {
        move_to_names(&registry);
    }
    let grants = read_grants()?;
    let openers = openers::Kept::read()?;
    let added = added::Added::read()?;
    if let Ok(dir) = Dir::open(EVERYONE) {
        tidy(&dir);
    }
    catalogs::tidy(Path::new(&state("catalogs")));
    feeds::tidy(Path::new(&state("feeds")));
    let (known, errors) = read_catalogs();
    for why in errors {
        eprintln!("bundled: a catalog is left out: {why}");
    }
    // The links, from what it recorded: for everyone, and for each person
    // with a bundle.
    let mut places: Vec<Place> = registry.installed.iter().map(|i| i.place).collect();
    places.push(Place::Everyone);
    places.sort();
    places.dedup();
    for place in places {
        if let Err(why) = make_links(&registry, place) {
            eprintln!("bundled: the commands and fonts of {}: {why}", whom(place));
        }
    }
    let socket = protocol::SOCKET;
    let folder = Path::new(socket).parent().unwrap_or(Path::new("/"));
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(folder)
        .map_err(|e| util::failed(&folder.display(), e))?;
    // Before its socket goes, which an earlier start left.
    let out_of_homes =
        app_data::out_of_homes(Path::new(socket), || names::in_force(app_data::MARK));
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket).map_err(|e| util::failed(&socket, e))?;
    // Who started each client, by which a choice of the person's own is
    // told from a program's, and a program of the system from one that says
    // it is.
    if let Err(e) = lineage::keep(&listener) {
        eprintln!(
            "bundled: every choice of an app is asked about, and no AI client can use a program \
             of the system: {}",
            util::strip_os_error(&e)
        );
    }
    if let Err(why) = at_use::make_folder() {
        eprintln!("bundled: when apps are used is not kept: {why}");
    }
    // Anyone may ask: it tells who asks by the connection.
    fs::set_permissions(socket, fs::Permissions::from_mode(0o666))
        .map_err(|e| util::failed(&socket, e))?;
    let on: Vec<&str> = known.iter().filter(|c| !c.off).map(|c| c.name.as_str()).collect();
    // pip is offered the Python packages of the catalogs that are on alone
    // (ADR 0916).
    python_index::tidy(Path::new(python_index::PUBLIC), &on);
    // Nor any index whose metadata expired while bundled was not running.
    catalogs::drop_expired(
        Path::new(&state("catalogs")),
        Path::new(python_index::PUBLIC),
        tuf::time::now(),
    );
    if !on.is_empty() {
        eprintln!("bundled: installs from the catalogs {}", on.join(", "));
    }
    eprintln!("bundled: {} bundles installed; answering at {socket}", registry.installed.len());
    let shared = Arc::new(Shared {
        registry: Mutex::new(registry),
        grants: Mutex::new(grants),
        watchers: Mutex::new(Vec::new()),
        accounts: Mutex::new(Vec::new()),
        followers: Mutex::new(Vec::new()),
        serving: Arc::default(),
        catalogs: Mutex::new(()),
        // What a withdrawal stops or leaves is acted on as it starts.
        wake: (Mutex::new(Wake { withdrawals: true, ..Wake::default() }), Condvar::new()),
        tonight: Mutex::new(()),
        sheet: Kept::default(),
        in_force,
        data: Store::new(out_of_homes),
        asks: Asks::default(),
        questions: Questions::default(),
        programs: programs::Programs::default(),
        openers,
        added,
        comes_with: comes_with::List::read(),
        links: at_use::Links::default(),
        uses: at_use::AllUses::default(),
    });
    // Beside the answers: a home on a disk of its own may take long, and an
    // app that starts meanwhile has its own data moved first.
    let bringing = Arc::clone(&shared);
    let brought = std::thread::Builder::new().name("homes".into()).spawn(move || {
        bring_homes(&bringing);
    });
    if brought.is_err() {
        eprintln!("bundled: cannot start the thread that moves the apps' data out of the homes");
    }
    let updating = Arc::clone(&shared);
    if std::thread::Builder::new().name("updater".into()).spawn(move || updater(&updating)).is_err()
    {
        eprintln!("bundled: cannot start the thread that updates bundles by themselves");
    }
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let Some(asker) = asker(&stream) else { continue };
        let busy = |mut stream: UnixStream| {
            let _ = stream.write_all(&Answer::Error("bundled is busy: try again".into()).bytes());
        };
        let Some(mut admitted) = shared.serving.admit(asker) else {
            busy(stream);
            continue;
        };
        let answering = Arc::clone(&shared);
        let started = std::thread::Builder::new().name("answer".into()).spawn(move || {
            if !admitted.turn() {
                return busy(stream);
            }
            let lasts = serve(&answering, stream, asker);
            drop(admitted);
            // It lasts as long as its reader, so it is no request that is
            // answered, and has a bound of its own.
            match lasts {
                Some(Lasts::Menus(following)) => following.run(&answering),
                Some(Lasts::Page(page)) => page.run(&answering),
                Some(Lasts::Permitted(page)) => page.run(&answering),
                Some(Lasts::Permissions(link, stream, said)) => link.run(&answering, stream, said),
                None => {}
            }
        });
        if started.is_err() {
            eprintln!("bundled: cannot start a thread for a connection");
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    /// The folder a test's state is in, made when it first keeps any, and
    /// gone with the test's thread.
    pub(super) fn state_folder() -> String {
        struct Folder(std::path::PathBuf);
        impl Drop for Folder {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        thread_local! {
            static FOLDER: Folder = {
                let thread = format!("{:?}", std::thread::current().id());
                let thread: String = thread.chars().filter(char::is_ascii_digit).collect();
                let name = format!("bundled-state-{}-{thread}", std::process::id());
                let folder = std::env::temp_dir().join(name);
                let _ = std::fs::remove_dir_all(&folder);
                std::fs::create_dir(&folder).unwrap();
                Folder(folder)
            };
        }
        FOLDER.with(|folder| folder.0.display().to_string())
    }

    use super::runs::WATCHERS_MAX;
    use super::*;

    #[test]
    fn a_file_other_than_the_one_named_is_said_before_it_is_fetched() {
        let entry = catalogs::Entry {
            path: "bundles/org.nginx.nginx-1.30.6.dkv".into(),
            sha256: "ab".repeat(32),
            length: 3_100_000,
            id: "org.nginx.nginx".into(),
            version: "1.30.6".into(),
            name: "nginx".into(),
            owner: false,
            withdrawn: None,
            rebuild_reason: None,
            news: None,
            commands: Vec::new(),
        };
        let said = |wanted: Option<&str>| another_file("dukovo", &entry.id, &entry, wanted);
        // None named, the same in either case: it goes on.
        assert_eq!(said(None), None);
        assert_eq!(said(Some(&"ab".repeat(32))), None);
        assert_eq!(said(Some(&"AB".repeat(32))), None);
        let other = "cd".repeat(32);
        let why = said(Some(&other)).unwrap();
        assert!(why.starts_with("catalog dukovo now lists org.nginx.nginx 1.30.6, "), "{why}");
        assert!(why.contains(&other) && why.ends_with("(APP-102)"), "{why}");
    }

    #[test]
    fn only_the_download_of_the_sheet_read_last_is_kept() {
        let folder = std::env::temp_dir().join(format!("bundled-kept-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let (first, second) = (folder.join("a.dkv"), folder.join("b.dkv"));
        fs::write(&first, "a").unwrap();
        fs::write(&second, "b").unwrap();
        let kept = Kept::default();
        kept.keep(&first);
        kept.keep(&first);
        assert!(first.exists(), "a sheet read again keeps its file");
        kept.keep(&second);
        assert!(!first.exists() && second.exists(), "another sheet's file replaces it");
        // An install that took the file forgets it, so that a later sheet
        // does not remove what another install fetched by the same name.
        kept.forget(&second);
        fs::write(&first, "a").unwrap();
        kept.keep(&first);
        assert!(second.exists() && first.exists());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_bundle_that_needs_a_newer_release_does_not_install() {
        let needs = OsVersion(1, 1, 0);
        let said = needs_newer(needs, "1.0.0-alpha.1").unwrap();
        assert!(said.contains("needs Dukovo 1.1 or newer"), "{said}");
        for running in ["1.1.0", "1.1.0-beta.2", "2.0", "unknown", ""] {
            assert_eq!(needs_newer(needs, running), None, "{running}");
        }
        assert!(needs_newer(OsVersion(1, 1, 1), "1.1.0").is_some());
        let why = installs_nowhere("org.example.notes", needs, "1.0.0").unwrap();
        assert!(why.starts_with("not installed: it needs Dukovo 1.1"), "{why}");
        assert_eq!(installs_nowhere("org.example.notes", needs, "1.1.0"), None);
    }

    #[test]
    fn an_id_of_an_app_that_runs_from_a_folder_does_not_install() {
        for id in ["org.example.notes.dev", "org.example.notes.dev@3"] {
            let why = installs_nowhere(id, OsVersion(1, 0, 0), "1.0.0").unwrap();
            assert!(why.starts_with("not installed: ") && why.contains(".dev"), "{why}");
        }
    }

    #[test]
    fn an_update_stops_a_service_keeping_its_sockets() {
        assert_eq!(stop_for_update("nginx"), "stop nginx --keep-sockets");
    }

    #[test]
    fn a_service_waiting_for_a_connection_is_not_running() {
        assert!(is_not_running(show::State::Listening));
        assert!(is_not_running(show::State::Stopped));
        assert!(!is_not_running(show::State::Waiting));
    }

    #[test]
    fn services_without_a_stop_have_the_time_they_had() {
        assert_eq!(stop_time([None, None]), Duration::from_secs(15));
        assert_eq!(stop_time([]), Duration::from_secs(15));
    }

    #[test]
    fn a_service_that_takes_long_to_stop_is_waited_for() {
        assert_eq!(stop_time([Some(300)]), Duration::from_secs(310));
    }

    #[test]
    fn a_hold_is_told_as_the_person_root_runs_for_and_anyone_else_as_themselves() {
        assert_eq!(holder(0, 1001), 1001);
        assert_eq!(holder(0, 0), 0);
        assert_eq!(holder(1000, 0), 1000, "only root says whom it holds for");
        assert_eq!(holder(1000, 1001), 1000);
    }

    fn hold_event(place: Place, id: &str, what: What, by: Option<u32>, note: &str) -> Event {
        Event {
            when: 1_793_000_000,
            place,
            id: id.into(),
            what,
            from: Some("1.0.0".into()),
            to: None,
            by,
            note: note.into(),
        }
    }

    #[test]
    fn who_held_a_bundle_and_why_is_what_the_newest_event_of_its_hold_says() {
        let id = "org.example.notes";
        let (everyone, mine) = (Place::Everyone, Place::User(1000));
        let events = [
            hold_event(everyone, id, What::Held, Some(0), "first reason"),
            hold_event(mine, id, What::Held, Some(1000), "mine"),
            hold_event(everyone, "org.example.tea", What::Held, Some(0), "another app"),
            hold_event(everyone, id, What::Updated, None, "from catalog dukovo"),
            hold_event(everyone, id, What::Released, Some(0), ""),
            hold_event(everyone, id, What::Held, Some(0), "app tests use this version"),
            hold_event(everyone, id, What::Failed, None, "a failure after it"),
        ];
        // The newest hold is the one asked for, and what came after it says nothing of it.
        assert_eq!(
            hold_facts(&events, everyone, id),
            (Some(0), Some("app tests use this version".into()))
        );
        // One place's hold is not another's.
        assert_eq!(hold_facts(&events, mine, id), (Some(1000), Some("mine".into())));
        // A release ends it, and a hold with no reason has none.
        assert_eq!(hold_facts(&events[..5], everyone, id), (None, None));
        let unsaid = [hold_event(everyone, id, What::Held, Some(0), "")];
        assert_eq!(hold_facts(&unsaid, everyone, id), (Some(0), None));
        // No event in the history, which keeps the newest thousand.
        assert_eq!(hold_facts(&[], everyone, id), (None, None));
    }

    #[test]
    fn the_longest_of_the_services_decides() {
        assert_eq!(stop_time([Some(30), None, Some(300), Some(2)]), Duration::from_secs(310));
        assert_eq!(stop_time([Some(2), None]), Duration::from_secs(15));
    }

    #[test]
    fn an_update_that_asks_for_more_waits_for_a_yes_unless_a_person_gave_it_for_tonight() {
        let more = vec!["network".to_string()];
        let nothing: Vec<String> = Vec::new();
        let by_itself = How { yes: true, update: true, automatic: true, ..How::default() };
        let asked = How { update: true, ..How::default() };
        let night = How { update: true, tonight: Some(1000), ..How::default() };
        let night_yes = How { yes: true, ..night };
        let checked = How { dry: true, ..night };
        // Updating by itself waits for more, even with its own yes.
        assert!(waits_for_yes(&by_itself, &more));
        // A person at a terminal is shown the sheet instead.
        assert!(!waits_for_yes(&asked, &more));
        // Asked for tonight, it waits unless the person accepted what it asks for.
        assert!(waits_for_yes(&night, &more));
        assert!(!waits_for_yes(&night_yes, &more));
        // One that asks for nothing more is installed whichever way.
        for how in [by_itself, asked, night, night_yes, checked] {
            assert!(!waits_for_yes(&how, &nothing));
        }
        // Looking at what it asks for, to queue it, is not waiting.
        assert!(!waits_for_yes(&checked, &more));
    }

    /// A folder of a test with a folder in it for each of `folders`, which
    /// holds a file `version` with the text given.
    fn places(name: &str, folders: &[(&str, &str)]) -> (std::path::PathBuf, Dir) {
        let path = std::env::temp_dir().join(format!("bundled-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        for (folder, version) in folders {
            fs::create_dir_all(path.join(folder)).unwrap();
            fs::write(path.join(folder).join("version"), version).unwrap();
        }
        let dir = Dir::open(path.to_str().unwrap()).unwrap();
        (path, dir)
    }

    #[test]
    fn what_is_written_to_a_file_while_it_is_installed_is_not_in_its_copy() {
        let (path, dir) = places("copy", &[]);
        let file = path.join("app.dkv");
        fs::write(&file, "as it was looked at").unwrap();
        let mut archive = File::open(&file).unwrap();
        // The place in the file is shared with whoever sent the descriptor.
        archive.read_exact(&mut [0; 3]).unwrap();
        let copy = own_copy(&dir, &archive).unwrap();
        let was = archive_hash(&archive).unwrap();
        fs::write(&file, "another").unwrap();
        assert_eq!(archive_hash(&copy).unwrap(), was);
        assert_ne!(archive_hash(&archive).unwrap(), was);
        assert_eq!(dir.names().unwrap(), ["app.dkv"], "the copy has no name");
        // One that says it is longer than the drive has room for is shared
        // or refused, and never written out.
        File::options().write(true).open(&file).unwrap().set_len(1 << 43).unwrap();
        if let Err(why) = own_copy(&dir, &archive) {
            assert!(why.contains("room"), "{why}");
        }
        assert!(own_copy(&dir, &File::open(&path).unwrap()).unwrap_err().contains("is a file"));
        fs::remove_dir_all(path).unwrap();
    }

    /// A home's `app-data` in a folder of a test, with the data and the
    /// version copies of `id`.
    fn app_data_with(name: &str, id: &str) -> (std::path::PathBuf, Dir) {
        let path = std::env::temp_dir().join(format!("bundled-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join(id)).unwrap();
        fs::write(path.join(id).join("notes"), "mine").unwrap();
        fs::create_dir_all(path.join(".snapshots").join(id).join("1.0.0")).unwrap();
        fs::write(path.join(".snapshots").join(id).join("1.0.0").join("notes"), "older").unwrap();
        let dir = Dir::open(path.to_str().unwrap()).unwrap();
        (path, dir)
    }

    /// A bundle, by its ID and its folder name.
    const NOTES: (&str, &str) = ("org.example.notes", "notes");

    #[test]
    fn a_folder_that_came_in_place_of_the_one_made_is_not_given_away() {
        let (path, dir) = app_data_with("give-away", "org.example.notes");
        let owner = dir.stat().unwrap();
        let why = give_away(&dir.dir_at("org.example.notes").unwrap(), &owner).unwrap_err();
        assert_eq!(why.to_string(), "changed as it was made");
        dir.make("empty", 0o755).unwrap();
        give_away(&dir.dir_at("empty").unwrap(), &owner).unwrap();
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn a_persons_data_and_copies_are_set_aside_in_a_private_folder_not_deleted() {
        // By its folder name; by its ID is as before names (the tests
        // below).
        let id = NOTES.1;
        let (path, dir) = app_data_with("aside", id);
        let owner = dir.stat().unwrap().st_uid;
        let base = format!("{id}-2026-11-20");
        let name = set_aside_app_data(&dir, owner, NOTES, &base).unwrap();
        assert_eq!(name.as_deref(), Some(base.as_str()));
        let folder = path.join(SET_ASIDE).join(&base);
        assert_eq!(fs::read_to_string(folder.join("data/notes")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(folder.join("snapshots/1.0.0/notes")).unwrap(), "older");
        assert!(!path.join(id).exists());
        assert!(!path.join(".snapshots").join(id).exists());
        for made in [path.join(SET_ASIDE), folder] {
            let st = fs::metadata(made).unwrap();
            assert_eq!(st.mode() & 0o7777, 0o700);
            assert_eq!(st.uid(), owner);
        }
        // Nothing of the ID is left to set aside, so nothing is made.
        assert_eq!(set_aside_app_data(&dir, owner, NOTES, &base).unwrap(), None);
        assert!(!path.join(SET_ASIDE).join(format!("{base}-2")).exists());
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn a_name_already_in_the_set_aside_folder_gets_a_number() {
        let id = "org.example.notes";
        let (path, dir) = app_data_with("aside-twice", id);
        let owner = dir.stat().unwrap().st_uid;
        let base = format!("{id}-2026-11-20");
        set_aside_app_data(&dir, owner, NOTES, &base).unwrap();
        for (number, kept) in [(2, "second"), (3, "third")] {
            fs::create_dir_all(path.join(id)).unwrap();
            fs::write(path.join(id).join("notes"), kept).unwrap();
            let name = set_aside_app_data(&dir, owner, NOTES, &base).unwrap();
            assert_eq!(name, Some(format!("{base}-{number}")));
            let folder = path.join(SET_ASIDE).join(format!("{base}-{number}"));
            assert_eq!(fs::read_to_string(folder.join("data/notes")).unwrap(), kept);
            assert!(!folder.join("snapshots").exists());
        }
        assert_eq!(
            fs::read_to_string(path.join(SET_ASIDE).join(&base).join("data/notes")).unwrap(),
            "mine"
        );
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn a_link_where_the_set_aside_folder_belongs_is_not_followed() {
        let id = "org.example.notes";
        let (path, dir) = app_data_with("aside-link", id);
        let owner = dir.stat().unwrap().st_uid;
        let elsewhere = path.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, path.join(SET_ASIDE)).unwrap();
        assert!(set_aside_app_data(&dir, owner, NOTES, "org.example.notes-2026-11-20").is_err());
        assert!(path.join(id).join("notes").exists());
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn the_services_data_folder_is_set_aside_beside_its_siblings() {
        let id = "org.example.notes";
        let (path, dir) = places("aside-services", &[(id, "data")]);
        let base = format!("{id}-2026-11-20");
        let first = set_aside_service_data(&dir, id, &base).unwrap();
        assert_eq!(first.as_deref(), Some(base.as_str()));
        assert_eq!(version_in(&path.join(SET_ASIDE), &base).as_deref(), Some("data"));
        assert!(!path.join(id).exists());
        assert_eq!(fs::metadata(path.join(SET_ASIDE)).unwrap().mode() & 0o7777, 0o700);
        assert_eq!(set_aside_service_data(&dir, id, &base).unwrap(), None);
        fs::create_dir_all(path.join(id)).unwrap();
        let second = set_aside_service_data(&dir, id, &base).unwrap();
        assert_eq!(second, Some(format!("{base}-2")));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn a_withdrawn_version_is_refused_and_a_stopped_one_cannot_run() {
        use crate::bundles::catalogs::Kind;
        let id = "org.example.notes";
        let key = crate::bundles::minisign::SecretKey::generate(&[7; 40]).unwrap().public();
        let installed = Installed {
            place: Place::Everyone,
            id: id.into(),
            version: "1.0.0".into(),
            key,
            list: "ab".repeat(32),
            when: 1,
        };
        let mut registry = Registry::default();
        registry.record(installed.clone(), Some("dukovo"));
        let line = |kind, version: &str, sha: char| Withdrawn {
            source: Source::Catalog("dukovo".into()),
            id: id.into(),
            version: version.into(),
            sha256: sha.to_string().repeat(64),
            kind,
            since: 1_795_000_000,
            reason: "it loses notes".into(),
        };
        assert_eq!(
            withdrawn_refusal(&registry, Place::Everyone, id, "1.0.0", &"a".repeat(64)),
            None
        );
        assert_eq!(stopped_refusal(&registry, &installed), None);
        registry.withdraw(line(Kind::Broken, "1.0.0", 'a'));
        let said = "org.example.notes 1.0.0 was withdrawn by catalog dukovo on 2026-11-18: it loses \
                    notes";
        // By its version where the catalog speaks for it, by its bytes
        // wherever it is offered.
        let refused = |place, version, sha: char| {
            withdrawn_refusal(&registry, place, id, version, &sha.to_string().repeat(64))
        };
        assert_eq!(refused(Place::User(1000), "1.0.0", 'z').as_deref(), Some(said));
        assert_eq!(refused(Place::User(1000), "2.0.0", 'a').as_deref(), Some(said));
        assert_eq!(refused(Place::User(1000), "2.0.0", 'z'), None);
        // Broken runs; malicious is stopped.
        assert_eq!(stopped_refusal(&registry, &installed), None);
        registry.withdraw(line(Kind::Malicious, "1.0.0", 'a'));
        assert_eq!(
            stopped_refusal(&registry, &installed).as_deref(),
            Some(
                "org.example.notes 1.0.0 was stopped by catalog dukovo: it loses notes; remove \
                 it, or `bundle update org.example.notes` takes a fixed version"
            )
        );
    }

    #[test]
    fn the_commands_whose_arguments_reach_data_are_listed_for_every_shell() {
        use std::os::unix::fs::PermissionsExt;
        let top = std::env::temp_dir().join(format!("reaching-{}", std::process::id()));
        fs::create_dir_all(&top).unwrap();
        let links = Dir::open(top.to_str().unwrap()).unwrap();
        let list = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(ToString::to_string).collect();
            list_reaching(&links, &names).unwrap();
            fs::read_to_string(top.join(REACHING)).ok()
        };
        assert_eq!(list(&[]), None);
        // One that a stop left behind is in nobody's way.
        fs::write(top.join(format!("{REACHING}.new")), "old").unwrap();
        assert_eq!(list(&["mail", "notes-2"]).as_deref(), Some("mail\nnotes-2\n"));
        let mode = fs::metadata(top.join(REACHING)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644);
        assert_eq!(list(&["mail"]).as_deref(), Some("mail\n"));
        assert_eq!(list(&[]), None);
        assert_eq!(fs::read_dir(&top).unwrap().count(), 0);
        fs::remove_dir_all(&top).unwrap();
    }

    /// A catalog's entry of `id` at `version`, with `commands`.
    fn listed(id: &str, version: &str, commands: &[&str]) -> catalogs::Entry {
        catalogs::Entry {
            path: format!("bundles/{id}-{version}.dkv"),
            sha256: "ab".repeat(32),
            length: 1,
            id: id.into(),
            version: version.into(),
            name: id.into(),
            owner: false,
            withdrawn: None,
            rebuild_reason: None,
            news: None,
            commands: commands.iter().map(|c| (*c).into()).collect(),
        }
    }

    #[test]
    fn a_word_finds_the_one_id_of_the_catalogs_that_it_names() {
        let index = |entries| catalogs::Index { read: 1, expires: 2, version: 1, entries };
        let dukovo = index(vec![
            listed("io.github.burntsushi.ripgrep", "15.2.0", &["rg"]),
            listed("org.nodejs.node@22", "22.12.0", &["node", "npm"]),
            listed("org.nodejs.node@24", "24.1.0", &["node", "npm"]),
            listed("org.example.notes", "1.0.0", &["notes"]),
        ]);
        let other = index(vec![
            listed("com.example.notes", "2.0.0", &[]),
            listed("io.github.burntsushi.ripgrep", "15.1.0", &["rg"]),
        ]);
        let both = [("dukovo", &dukovo), ("other", &other)];
        let id = |word: &str| catalog_id(&both, &[], word);
        // By short name or command, in either catalog; one line by its
        // folder's word, and the ID when it names several lines.
        assert_eq!(id("ripgrep").unwrap(), "io.github.burntsushi.ripgrep");
        assert_eq!(id("rg").unwrap(), "io.github.burntsushi.ripgrep");
        assert_eq!(id("node@22").unwrap(), "org.nodejs.node@22");
        assert_eq!(id("node").unwrap(), "org.nodejs.node");
        assert_eq!(id("npm").unwrap(), "org.nodejs.node");
        // Two IDs: both said, and none chosen.
        assert_eq!(
            id("notes").unwrap_err(),
            "2 bundles in your catalogs are called notes: com.example.notes (catalog other), \
             org.example.notes (catalog dukovo); install one by its ID"
        );
        let unread = Unread { catalog: "far".into(), why: "it did not answer".into() };
        let none = catalog_id(&both, &[unread], "zzz").unwrap_err();
        assert!(none.starts_with("no bundle in your catalogs is called zzz; "), "{none}");
        assert!(none.ends_with(" (APP-101)"), "{none}");
    }

    #[test]
    fn a_word_names_an_installed_bundle_by_its_folder_or_a_binding() {
        let key = crate::bundles::minisign::SecretKey::generate(&[7; 40]).unwrap().public();
        let mut registry = Registry::default();
        // Installed in this order, which names them so.
        let mut install = |place, id: &str, when| {
            let installed = Installed {
                place,
                id: id.into(),
                version: "1.0.0".into(),
                key,
                list: "ab".repeat(32),
                when,
            };
            registry.record(installed, None);
        };
        install(Place::User(1000), "org.example.notes", 1);
        install(Place::Everyone, "com.example.notes", 2);
        install(Place::User(1001), "net.example.notes", 3);
        install(Place::Everyone, "org.nodejs.node@24", 4);
        install(Place::User(1000), "org.example.jot", 5);
        assert!(registry.name_all(6).is_empty());
        registry.forget(Place::User(1000), "org.example.notes");
        let id = |word: &str| installed_id(&registry, 1000, word);
        // A full ID is itself, installed or not.
        assert_eq!(id("org.example.other").unwrap(), "org.example.other");
        // Everyone's by its folder, a line's with its line.
        assert_eq!(id("notes-2").unwrap(), "com.example.notes");
        assert_eq!(id("node@24").unwrap(), "org.nodejs.node@24");
        assert_eq!(id("jot").unwrap(), "org.example.jot");
        // Removed, still bound here: by the folder it had.
        assert_eq!(id("notes").unwrap(), "org.example.notes");
        // Another person's is not in reach.
        assert_eq!(
            id("notes-3").unwrap_err(),
            "notes-3: no bundle of yours or everyone's has that ID, folder or command"
        );
        // run takes a folder's bundle by its ID, and any other word as a
        // command.
        assert_eq!(to_run(&registry, 1000, "notes-2".into()), Find::Id("com.example.notes".into()));
        assert_eq!(to_run(&registry, 1000, "rg".into()), Find::Command("rg".into()));
        assert_eq!(
            to_run(&registry, 1000, "org.example.jot".into()),
            Find::Id("org.example.jot".into())
        );
        // Each word of a request is turned into its ID.
        let request = Request::Update {
            ids: vec!["notes-2".into(), "jot".into()],
            everyone: false,
            check: true,
            yes: false,
            unasked: false,
        };
        assert_eq!(
            by_full_id(&registry, 1000, request).unwrap(),
            Request::Update {
                ids: vec!["com.example.notes".into(), "org.example.jot".into()],
                everyone: false,
                check: true,
                yes: false,
                unasked: false,
            }
        );
        let info = Request::Info { id: "notes-3".into(), json: false };
        assert!(by_full_id(&registry, 1000, info).is_err());
        let ask = Request::Watch { id: "org.example.jot".into() };
        assert_eq!(by_full_id(&registry, 1000, ask.clone()).unwrap(), ask);
    }

    fn version_in(path: &Path, folder: &str) -> Option<String> {
        fs::read_to_string(path.join(folder).join("version")).ok()
    }

    #[test]
    fn a_switch_leaves_the_old_version_alone_or_the_new_one_in_place_and_the_old_beside_it() {
        let id = "org.example.notes";
        let (path, dir) = places("switch", &[(id, "1.0.0"), (".installing-1", "1.1.0")]);
        let shown = path.to_str().unwrap();
        // The folder to switch in is not there: the old stays where it was
        // and nothing of it is kept beside it.
        assert!(switch_in(&dir, shown, ".installing-none", (id, "notes")).is_err());
        assert_eq!(version_in(&path, id).as_deref(), Some("1.0.0"));
        assert_eq!(version_in(&path, &previous_name(id)), None);
        assert!(path.join(".installing-1").exists());
        // The new one in place, and the old kept as the version it replaced:
        // by its ID, where a folder has it from before names (ADR 0930).
        let at = switch_in(&dir, shown, ".installing-1", (id, "notes")).unwrap();
        assert_eq!(at, id);
        assert_eq!(version_in(&path, id).as_deref(), Some("1.1.0"));
        assert_eq!(version_in(&path, &previous_name(id)).as_deref(), Some("1.0.0"));
        assert!(!path.join(".installing-1").exists());
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn a_new_bundle_takes_its_folder_name() {
        let (path, dir) = places("switch-named", &[(".installing-1", "1.0.0")]);
        let shown = path.to_str().unwrap();
        assert_eq!(switch_in(&dir, shown, ".installing-1", NOTES).unwrap(), "notes");
        assert_eq!(version_in(&path, "notes").as_deref(), Some("1.0.0"));
        fs::create_dir_all(path.join(".installing-2")).unwrap();
        fs::write(path.join(".installing-2/version"), "1.1.0").unwrap();
        assert_eq!(switch_in(&dir, shown, ".installing-2", NOTES).unwrap(), "notes");
        assert_eq!(version_in(&path, "notes").as_deref(), Some("1.1.0"));
        assert_eq!(version_in(&path, ".previous-notes").as_deref(), Some("1.0.0"));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn a_move_to_a_line_says_the_line_and_the_full_id_in_one_line() {
        assert_eq!(
            moved_said("org.python.python", "org.python.python@3.15", "3.15.2"),
            "org.python.python moved to its line 3.15 (org.python.python@3.15 3.15.2)"
        );
    }

    #[test]
    fn a_person_keeps_what_they_have_of_a_bundle_that_is_still_theirs() {
        let kept = [Place::User(1000)];
        assert!(still_has(&kept, 1000));
        assert!(!still_has(&kept, 1001));
        // A bundle for everyone is every person's.
        assert!(still_has(&[Place::Everyone, Place::User(1000)], 1001));
        assert!(!still_has(&[], 1000));
    }

    /// The bundle with no line of Python, and its line 3.15, each by its
    /// full ID and its folder name.
    const PYTHON: (&str, &str) = ("org.python.python", "python");
    const PYTHON_LINE: (&str, &str) = ("org.python.python@3.15", "python@3.15");

    #[test]
    fn the_data_and_its_copies_of_the_bundle_with_no_line_are_the_lines_after_a_move() {
        // By its ID, from before names, or by its name.
        for (test, at) in [("move-data", PYTHON.0), ("move-data-named", PYTHON.1)] {
            let (path, dir) = app_data_with(test, at);
            let owner = dir.stat().unwrap().st_uid;
            assert_eq!(rename_app_data(&dir, owner, (PYTHON, PYTHON_LINE)).unwrap(), None);
            let new = PYTHON_LINE.1;
            assert_eq!(fs::read_to_string(path.join(new).join("notes")).unwrap(), "mine");
            let copy = path.join(".snapshots").join(new).join("1.0.0").join("notes");
            assert_eq!(fs::read_to_string(copy).unwrap(), "older");
            assert!(!path.join(at).exists());
            assert!(!path.join(".snapshots").join(at).exists());
            // Nothing of the old one is left to move.
            assert_eq!(rename_app_data(&dir, owner, (PYTHON, PYTHON_LINE)).unwrap(), None);
            let _ = fs::remove_dir_all(path);
        }
    }

    #[test]
    fn data_the_line_has_already_is_not_written_over_and_the_old_stays() {
        let (old, new) = (PYTHON.0, PYTHON_LINE.0);
        let (path, dir) = app_data_with("move-data-taken", old);
        let owner = dir.stat().unwrap().st_uid;
        // The line's, by its full ID, from before names.
        fs::create_dir_all(path.join(new)).unwrap();
        fs::write(path.join(new).join("notes"), "the line's").unwrap();
        // The copies are free, so they move; the data stays, and it is said.
        let stays = rename_app_data(&dir, owner, (PYTHON, PYTHON_LINE)).unwrap();
        assert_eq!(stays.as_deref(), Some(old));
        assert_eq!(fs::read_to_string(path.join(new).join("notes")).unwrap(), "the line's");
        assert_eq!(fs::read_to_string(path.join(old).join("notes")).unwrap(), "mine");
        assert!(path.join(".snapshots").join(PYTHON_LINE.1).join("1.0.0").exists());
        assert!(!path.join(".snapshots").join(old).exists());
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn copies_in_a_folder_that_is_not_the_persons_are_left_where_they_are() {
        let old = PYTHON.0;
        let (path, dir) = app_data_with("move-data-other", old);
        let owner = dir.stat().unwrap().st_uid;
        // Another owner's: not theirs to move.
        let other = owner.wrapping_add(1);
        assert_eq!(rename_app_data(&dir, other, (PYTHON, PYTHON_LINE)).unwrap(), None);
        assert!(path.join(PYTHON_LINE.1).exists());
        assert!(path.join(".snapshots").join(old).exists());
        assert!(!path.join(".snapshots").join(PYTHON_LINE.1).exists());
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn removing_the_folders_of_a_bundle_leaves_the_others_beside_it() {
        let old = "org.python.python";
        let (path, dir) =
            places("remove", &[(old, "3.15.2"), ("org.python.python@3.15", "3.15.2")]);
        let shown = path.to_str().unwrap();
        remove_folders(&dir, shown, PYTHON).unwrap();
        assert!(!path.join(old).exists());
        assert_eq!(version_in(&path, "org.python.python@3.15").as_deref(), Some("3.15.2"));
        // One that is not there is as removed.
        remove_folders(&dir, shown, PYTHON).unwrap();
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn removing_a_bundle_moved_to_its_name_removes_its_link_too() {
        let (path, dir) = places("remove-named", &[("notes", "1.1.0"), (".previous-notes", "1.0")]);
        std::os::unix::fs::symlink("notes", path.join(NOTES.0)).unwrap();
        remove_folders(&dir, path.to_str().unwrap(), NOTES).unwrap();
        assert!(fs::symlink_metadata(path.join(NOTES.0)).is_err());
        assert!(!path.join("notes").exists());
        // The copy before it goes only when it is root's, as an installed
        // one is: a test that does not run as root sees it stay.
        let not_roots = dir.stat().unwrap().st_uid != 0;
        assert_eq!(path.join(".previous-notes").exists(), not_roots);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn past_the_most_runs_the_oldest_of_the_same_app_is_forgotten_first() {
        let shared = Shared::empty();
        // The runner's ends, kept open: a run whose end closed has ended.
        let mut runners = Vec::new();
        let mut follow = |id: &str| {
            let (ours, theirs) = UnixStream::pair().unwrap();
            runs::watch(&shared, 1000, id.into(), ours);
            runners.push(theirs);
        };
        follow("org.example.mail");
        for _ in 1..WATCHERS_MAX {
            follow("org.example.cc");
        }
        follow("org.example.cc");
        let followed: Vec<String> = shared.watchers().iter().map(|w| w.id.clone()).collect();
        assert_eq!(followed.len(), WATCHERS_MAX);
        assert_eq!(followed[0], "org.example.mail", "a build's runs leave another app's run");
        // With no other run of the same app, the person's oldest goes.
        let mut only = Vec::new();
        for _ in 0..WATCHERS_MAX {
            let (ours, theirs) = UnixStream::pair().unwrap();
            runs::watch(&shared, 1001, "org.example.cc".into(), ours);
            only.push(theirs);
        }
        let (ours, _theirs) = UnixStream::pair().unwrap();
        runs::watch(&shared, 1001, "org.example.mail".into(), ours);
        let theirs: Vec<String> =
            shared.watchers().iter().filter(|w| w.uid == 1001).map(|w| w.id.clone()).collect();
        assert_eq!(theirs.len(), WATCHERS_MAX);
        assert_eq!(theirs.last().map(String::as_str), Some("org.example.mail"));
        drop((runners, only));
    }

    #[test]
    fn a_run_that_ended_as_it_waited_has_hung_up() {
        let (ours, runner) = UnixStream::pair().unwrap();
        assert!(!hung_up(&ours));
        drop(runner);
        assert!(hung_up(&ours));
    }

    #[test]
    fn an_app_gone_with_its_data_leaves_nothing_that_was_said_of_it() {
        let shared = Shared::empty();
        let said = |id: &str| grants::Record {
            id: id.into(),
            key: PublicKey { id: dkv::minisign::KeyId([5; 8]), key: [5; 32] },
            grant: Grant {
                permission: "runs-with-your-access".into(),
                said: Said::Allow,
                since: 1,
                given: Vec::new(),
                asked: Vec::new(),
            },
        };
        for uid in [0, 1000] {
            let both = vec![said("org.example.notes"), said("org.example.mail")];
            shared.grants().0.insert(uid, both);
        }
        forget_said(&shared, 0, "org.example.notes").unwrap();
        let left = |uid: u32| -> Vec<String> {
            shared.grants().0[&uid].iter().map(|r| r.id.clone()).collect()
        };
        assert_eq!(left(0), ["org.example.mail"]);
        assert_eq!(left(1000), ["org.example.notes", "org.example.mail"]);
        let kept = fs::read_to_string(grants_file(0)).unwrap();
        assert!(kept.contains("org.example.mail") && !kept.contains("org.example.notes"));
    }

    #[test]
    fn only_root_has_an_accounts_grants_forgotten() {
        let shared = Shared::empty();
        shared.grants().0.insert(59_001, Vec::new());
        let refused = forget_person(&shared, 59_001, 59_001);
        assert_eq!(
            refused,
            Err("only authd, which runs as root, has bundled forget an account's grants".into())
        );
        assert!(shared.grants().0.contains_key(&59_001), "a refusal forgets nothing");
    }
}
