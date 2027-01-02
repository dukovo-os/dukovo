// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runs of apps that bundled follows, and what it says of them (ADR
//! 1098).
//!
//! Each run has a connection to bundled for as long as it lasts, on which
//! bundled tells it what ends it: a permission the person takes away (ADR
//! 0224), or a withdrawal of its version (ADR 0593).
//!
//! A run in the sandbox of a person's app is started by authd, which opens
//! its connection as root, says whose app it is, and hands the connection
//! to the app's runner. So whoever holds such a connection is a runner the
//! system made, and bundled takes its word for which process is the app.
//! That is how the service that answers AI clients tells an app from a
//! program that runs an app's file: it asks bundled (`run-of`), on a
//! connection authd opened for the account.
//!
//! On the same connection it asks which apps the account can run (`apps`), and
//! hears `changed` when a bundle of the account's, or of everyone's, is
//! installed, updated or removed.
//!
//! Before the app runs, its runner asks once for the folder of its data,
//! and for those of the other apps whose data the person lets it read
//! (`data`, ADR 1099): the thread that took the connection answers it, and
//! only then is the connection read for the word of which process it is.
//! An app run with arguments that reach its data asks the person first, as
//! does a command of theirs that is lent an app's data ([`lend`]): both
//! wait for the answer in [`asks`](super::asks).
//!
//! What is known is lost when bundled starts again. An app that ran before
//! is then no app to `run-of`, which refuses it, and is one again when it
//! is next started. Nothing is taken from a program's own word instead.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::Scope;
use std::time::{Duration, Instant};

use manifest::bundle::Manifest;
use manifest::bundle::permissions::at_use::{Kind, NAME_MAX};
use sysapi::deadline::Deadline;
use sysapi::net::FDS_MAX;
use sysapi::poll::{self, PollFd};

use super::app_data::{Given, Runs, Tree};
use super::develop::{self, Files};
use super::programs::Unreached;
use super::{
    Shared, account, at_use, bundle_folder, data_name, from_folder, installed_manifest, is_named,
    menus, new_name, openers, readable, runnable, with_manifest,
};
use crate::bundles::catalogs;
use crate::bundles::data_ask::{ASK_MAX, Asker, DataAsk, Reach};
use crate::bundles::folder::Dir;
use crate::bundles::grants::{self, Grant, Said, Step};
use crate::bundles::minisign::PublicKey;
use crate::bundles::protocol::{
    Answer, AppFrom, DATA_LINE_MAX, ENDED_LINE, LINE_MAX, Offering, RUNNER_MAX, Request, RunOf,
    Started, app_socket, data_others, started_process,
};
use crate::bundles::registry::{Installed, Place, Registry};
use crate::{signin, util};

/// The most runs of apps one person's connections follow, of those that
/// authd started and as many again of those it did not: more than one
/// person has open, and few enough that a program that starts apps without
/// end costs bundled little. Any program of theirs opens a `watch`
/// connection, so those are counted apart, and push out no run of authd's.
pub(super) const WATCHERS_MAX: usize = 256;

/// The catalog whose bundles Dukovo checks.
const DUKOVO: &str = "dukovo";

/// How long a `changed` line or an answer waits for a service that takes
/// nothing, which is then let go rather than hold up an install.
const ACCOUNT_WAIT: Duration = Duration::from_secs(2);
/// How long the run of an app from its folder has to end before its next
/// build starts, or before its data goes with it.
const ENDS_WITHIN: Duration = Duration::from_secs(5);

/// A connection that speaks for an account.
pub(super) struct Account {
    uid: u32,
    /// Held for each whole answer, so that no `changed` line falls inside
    /// one. Taken before the registry's lock, never while holding it.
    writer: Mutex<UnixStream>,
}

impl Account {
    fn writer(&self) -> MutexGuard<'_, UnixStream> {
        self.writer.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Writes all of `bytes` on `stream`, with `fds` in the first of them.
pub(super) fn send(stream: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) -> io::Result<()> {
    Deadline::new(stream, ACCOUNT_WAIT)?.send_with_fds(bytes, fds)
}

/// Reads a stream that [`send`] made non-blocking, and waits for what comes.
pub(super) struct Waits(pub(super) UnixStream);

impl Read for Waits {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.0.read(bytes) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    poll::poll(&mut [PollFd::new(self.0.as_fd(), libc::POLLIN)], None)?;
                }
                read => return read,
            }
        }
    }
}

/// A run of an app, by its runner's connection.
pub(super) struct Watcher {
    pub(super) uid: u32,
    pub(super) id: String,
    pub(super) stream: UnixStream,
    /// The permissions that it has until it closes, though the person took them
    /// back.
    keeps: Vec<String>,
    /// What `run-of` says of it, for a run that authd started.
    app: Option<App>,
}

/// The first process of an app that authd started, by what its runner said.
enum First {
    /// Nothing yet.
    Unsaid,
    Runs(u64),
    /// It was waited for: its number may be another's. What it started may
    /// run on.
    Ended,
}

impl First {
    /// Takes note of `line`, which the runner said. Whether it is one that
    /// comes next: each comes once.
    fn hears(&mut self, line: &[u8]) -> bool {
        let next = match self {
            First::Unsaid => started_process(line).map(First::Runs),
            First::Runs(_) => (line == ENDED_LINE.as_bytes()).then_some(First::Ended),
            First::Ended => None,
        };
        next.is_some_and(|next| {
            *self = next;
            true
        })
    }
}

/// An app that authd started.
struct App {
    first: First,
    how: Started,
    key: PublicKey,
    version: String,
    /// Its manifest asks to send urgent notifications (ADR 1205).
    critical: bool,
    /// It may reach the network ([`reaches_network`]).
    network: bool,
    /// Whether it may be given folders in place (ADR 1471).
    in_place: bool,
    /// The number of its maker ([`Registry::maker_for`]).
    maker: u32,
    /// Its name, as a question about it shows it.
    name: String,
    /// What its manifest lets it ask for while it runs (ADR 1270).
    at_use: Vec<Kind>,
    /// What the person said of those for this run alone: whether it may.
    here: Vec<(Kind, bool)>,
    /// Set once the run has its data, or will ask for none: until then the
    /// thread that answers that reads the connection, and nothing else does.
    handed: Arc<AtomicBool>,
}

impl App {
    fn handed(&self) -> bool {
        self.handed.load(Ordering::SeqCst)
    }

    /// Its first process, while it runs.
    fn process(&self) -> Option<u64> {
        if let First::Runs(process) = self.first { Some(process) } else { None }
    }
}

impl Watcher {
    /// Whether the run goes on, after reading what its runner said since. A
    /// runner that has its data says which process the app is and when that
    /// ended, so any other word is the end of its connection.
    fn goes_on(&mut self) -> bool {
        if self.app.as_ref().is_some_and(|app| !app.handed()) {
            return true;
        }
        // To the end, which may have come with its last word.
        while readable(&self.stream, Instant::now()).is_ok() {
            let Some(app) = &mut self.app else { return false };
            let mut said = [0u8; RUNNER_MAX];
            let Ok(read @ 1..) = (&self.stream).read(&mut said) else { return false };
            if !said[..read].split_inclusive(|&b| b == b'\n').all(|line| app.first.hears(line)) {
                return false;
            }
        }
        true
    }
}

/// Keeps a run's `watch` connection. Its writes never wait: a runner that
/// does not read is forgotten rather than hold up every revoke.
pub(super) fn watch(shared: &Shared, uid: u32, id: String, stream: UnixStream) {
    if stream.set_nonblocking(true).is_ok() {
        keep(&mut shared.watchers(), Watcher { uid, id, stream, keeps: Vec::new(), app: None });
    }
}

/// Adds a run to those followed, after forgetting those that ended.
fn keep(watchers: &mut Vec<Watcher>, run: Watcher) {
    watchers.retain_mut(Watcher::goes_on);
    let alike = |w: &Watcher| w.uid == run.uid && w.app.is_some() == run.app.is_some();
    let theirs = watchers.iter().filter(|w| alike(w)).count();
    // Every run is followed (ADR 0593), so past the most, the oldest run
    // of the same app goes first: a build's many runs of one compiler do
    // not leave another app's run unfollowed.
    let oldest = || {
        let same = watchers.iter().position(|w| alike(w) && w.id == run.id);
        same.or_else(|| watchers.iter().position(alike))
    };
    if theirs >= WATCHERS_MAX
        && let Some(oldest) = oldest()
    {
        watchers.remove(oldest);
    }
    watchers.push(run);
}

/// `started`: authd starts app `id` for the account `uid`. Answers on
/// `stream` as to `run`, and follows the run from then on; then waits until
/// its runner asks for the app's data, and gives it, opened through `tree`,
/// the tree as the person sees it. `by` is the process that asked for the
/// run, if one did.
///
/// The run is followed from the moment its grants are read, with nothing
/// between: a permission taken away or a version stopped meanwhile waits
/// for the locks held here, and is then told to this run too.
///
/// `early` is what came on `stream` with authd's line: the runner has the
/// connection from then on, and may say its first line at once.
///
/// # Errors
///
/// When root does not ask, and as `run` fails.
pub(super) fn started(
    shared: &Shared,
    asker: u32,
    (uid, id, how, by): (u32, &str, Started, Option<u64>),
    tree: &Tree,
    (stream, early): (&UnixStream, &[u8]),
) -> Result<(), String> {
    if asker != 0 {
        return Err("only authd, which runs as root, starts apps for people".into());
    }
    // Before the run is followed, so that it starts with what it still may.
    at_use::opened(shared, uid, id, how);
    let run = follow(shared, (uid, id, how), stream)?;
    // Whatever came of it, the connection is read as every other's then:
    // one that ended, or that is ended here, is a run that is over.
    let of = Of { uid, id, key: run.installed.key, by, early };
    let give = |others: &[String]| {
        let given = give(shared, uid, &run.installed, others, tree);
        // The runner has said all that is read here. Once it has its data it
        // may name the app's process and have somebody ask for it at once.
        run.handed.store(true, Ordering::SeqCst);
        given
    };
    if let Err(why) = hand_over(shared, stream, &of, give) {
        ends(shared, stream, why);
    }
    run.handed.store(true, Ordering::SeqCst);
    Ok(())
}

/// Ends a run's connection, and says `why` on it if there is something to
/// say.
fn ends(shared: &Shared, stream: &UnixStream, why: Option<String>) {
    if let Some(why) = why {
        let _held = shared.watchers();
        let _ = send(stream, &Answer::Error(why).bytes(), &[]);
    }
    let _ = stream.shutdown(Shutdown::Both);
}

/// Whose run it is, of which app, and the process that asked for it.
struct Of<'a> {
    uid: u32,
    id: &'a str,
    key: PublicKey,
    by: Option<u64>,
    /// What its runner said already, before what is still to be read.
    early: &'a [u8],
}

/// `lend`: authd starts a runner that gives the data of app `id` to one
/// command of the account `uid`'s, for the process `by`. Waits until the
/// runner said what the command is and the person allowed that, and gives
/// it the folder, opened through `tree`, for what they allowed and no more.
/// `early` is as in [`started`].
///
/// # Errors
///
/// When root does not ask, and for an app that is not installed.
pub(super) fn lend(
    shared: &Shared,
    asker: u32,
    (uid, id, by): (u32, &str, u64),
    tree: &Tree,
    (stream, early): (&UnixStream, &[u8]),
) -> Result<(), String> {
    if asker != 0 {
        return Err("only authd, which runs as root, starts commands for people".into());
    }
    let (key, name) = {
        let registry = shared.lock();
        let key = installed_for(&registry, uid, id)?.key;
        (key, data_name(shared, &registry, uid, id))
    };
    stream.set_nonblocking(true).map_err(|e| format!("{e}"))?;
    let of = Of { uid, id, key, by: Some(by), early };
    if let Err(why) = lend_over(shared, stream, &of, |reach| {
        let folder = shared.data.lend(tree, &account(uid)?, (id, &name), reach)?;
        let does = if *reach == Reach::Change { "read and change" } else { "read" };
        audit!("user {uid} let a command {does} the data of {id}");
        Ok(folder)
    }) {
        ends(shared, stream, why);
    }
    Ok(())
}

/// Reads on `stream` what a command asks, waits for the person's yes, and
/// sends the folder that `lend` then gives.
///
/// # Errors
///
/// As [`hand_over`].
fn lend_over(
    shared: &Shared,
    stream: &UnixStream,
    of: &Of<'_>,
    lend: impl FnOnce(&Reach) -> Result<(String, OwnedFd), String>,
) -> Result<(), Option<String>> {
    let mut lines = Lines::of(stream, of.early)?;
    let ask = DataAsk::read(&lines.next()?).filter(|ask| ask.reach != Reach::Arguments);
    let ask = ask.ok_or_else(|| Some("a command says what it asks for first".to_string()))?;
    let reach = ask.reach.clone();
    allowed(shared, stream, of, ask)?;
    if !data_others(&lines.next()?)?.is_empty() {
        return Err(Some("a command is given the data of one app".into()));
    }
    let (name, folder) = lend(&reach)?;
    let given = Given { notes: Vec::new(), folders: vec![(of.id.into(), name, folder)] };
    give_all(shared, stream, &given)
}

/// Waits until the person allows what the run `of` asks, and says so on
/// `stream`.
fn allowed(
    shared: &Shared,
    stream: &UnixStream,
    of: &Of<'_>,
    ask: DataAsk,
) -> Result<(), Option<String>> {
    let nobody = || Some("no program asked for this run, so you cannot be asked of it".to_string());
    let asker = Asker { id: of.id.into(), key: of.key, by: of.by.ok_or_else(nobody)?, ask };
    // Said while the runs are held, as every line of a run's is.
    let says = |answer: Answer| {
        let _held = shared.watchers();
        send(stream, &answer.bytes(), &[])
    };
    shared.asks.wait(of.uid, asker, stream, |number| says(Answer::Asks(number)))?;
    says(Answer::Ok("allowed".into())).map_err(|_| None)
}

/// The lines a runner says on its connection before it has its data, for as
/// long as each takes.
struct Lines<'a>(BufReader<io::Chain<&'a [u8], Waits>>);

impl<'a> Lines<'a> {
    /// Those of `early`, and then those on `stream`.
    fn of(stream: &UnixStream, early: &'a [u8]) -> Result<Lines<'a>, Option<String>> {
        let stream = Waits(stream.try_clone().map_err(|_| None)?);
        Ok(Lines(BufReader::new(early.chain(stream))))
    }

    /// The next, without its newline.
    ///
    /// # Errors
    ///
    /// What the runner is to be told, or nothing when it went away.
    fn next(&mut self) -> Result<String, Option<String>> {
        const MOST: usize = if ASK_MAX > DATA_LINE_MAX { ASK_MAX } else { DATA_LINE_MAX };
        let mut line = Vec::new();
        self.0.by_ref().take(MOST as u64 + 1).read_until(b'\n', &mut line).map_err(|_| None)?;
        if line.is_empty() {
            return Err(None);
        }
        let line = line.strip_suffix(b"\n").and_then(|line| str::from_utf8(line).ok());
        Ok(line.unwrap_or_default().into())
    }
}

/// A run that asks for its data next.
struct Run {
    installed: Installed,
    handed: Arc<AtomicBool>,
}

/// The app `id` that the account `uid` runs: the one from its person's
/// folder, then its own before everyone's.
fn installed_for<'a>(registry: &'a Registry, uid: u32, id: &str) -> Result<&'a Installed, String> {
    registry.runs(uid, id).ok_or_else(|| format!("{id} is not installed"))
}

/// Answers a run that starts as to `run`, and follows it from then on. An app
/// that runs from a folder has every file of it checked first.
fn follow(
    shared: &Shared,
    (uid, id, how): (u32, &str, Started),
    stream: &UnixStream,
) -> Result<Run, String> {
    // The window server knows of whom the app is before it can ask for a key.
    at_use::makers_changed(shared, Place::User(uid));
    // Before any lock, as reading a person's folder may take long.
    let developed = develop::again(shared, uid, id, Files::Read)?;
    // The locks in the order that stopping a version takes them.
    let mut registry = shared.lock();
    let mut another = false;
    let (installed, found) = match &developed {
        Some((one, _)) => {
            another = develop::starts(&mut registry, one)?;
            (one.app.clone(), from_folder(shared, &registry, one))
        }
        None => {
            let installed = installed_for(&registry, uid, id)?;
            (installed.clone(), runnable(shared, &registry, installed)?)
        }
    };
    let mut answers = Answer::Found(found).bytes();
    let stream = stream.try_clone().map_err(|e| format!("{e}"))?;
    stream.set_nonblocking(true).map_err(|e| format!("{e}"))?;
    let mut watchers = shared.watchers();
    let said = shared.said(uid, &installed);
    for grant in &said {
        answers.extend(Answer::Granted(grant.clone()).bytes());
    }
    answers.extend(Answer::Ok(format!("{id} {}", installed.version)).bytes());
    // A new connection takes far more at once than the longest answer.
    (&stream).write_all(&answers).map_err(|e| format!("{e}"))?;
    let handed = Arc::new(AtomicBool::new(false));
    let manifest = match developed {
        Some((_, manifest)) => manifest,
        None => installed_manifest(&registry, installed.place, id)?,
    };
    let app = App {
        first: First::Unsaid,
        how,
        key: installed.key,
        version: installed.version.clone(),
        critical: manifest.permissions.get("notifications.critical").is_some(),
        network: reaches_network(&manifest, &said),
        in_place: may_have(&manifest, &said, "files.in-place"),
        maker: registry.maker_for(uid, id),
        name: shown_name(&manifest),
        at_use: Kind::ALL
            .into_iter()
            .filter(|kind| manifest.permissions.get(kind.name()).is_some())
            .collect(),
        here: Vec::new(),
        handed: Arc::clone(&handed),
    };
    let run = Watcher { uid, id: id.into(), stream, keeps: Vec::new(), app: Some(app) };
    keep(&mut watchers, run);
    drop((watchers, registry));
    menus::permissions_changed(shared, uid);
    if another {
        // What it offers may be other than the build's before.
        changed(shared, Place::User(uid));
    }
    Ok(Run { installed, handed })
}

/// The name of the app of `manifest` in a question, with the word behind it
/// that tells one that runs from a folder (ADR 1244).
fn shown_name(manifest: &Manifest) -> String {
    let developed = dkv::develop::is_developed(&manifest.id.0);
    let behind = if developed { dkv::develop::DEVELOPING } else { "" };
    let name = &manifest.name.0;
    let end = name.floor_char_boundary(NAME_MAX - behind.len());
    format!("{}{behind}", &name[..end])
}

/// Whether an app that starts may reach the network, so that what it saves
/// may have come from there: its manifest asks for that, and by what the
/// person `said` they did not refuse. One that is asked about as it starts
/// may.
fn reaches_network(manifest: &Manifest, said: &[Grant]) -> bool {
    let network = ["network.outbound", "network.listen", "network.local", "network.raw"];
    network.iter().any(|name| may_have(manifest, said, name))
}

/// Whether an app that starts may have the permission `name`: its manifest
/// asks for it, and by what the person `said` they did not refuse.
fn may_have(manifest: &Manifest, said: &[Grant], name: &str) -> bool {
    let refused = said.iter().any(|one| one.permission == name && one.said == Said::Never);
    manifest.permissions.get(name).is_some() && !refused
}

/// Reads the line on `stream` in which a runner asks for its app's data,
/// for as long as that takes, since the person may be asked of a permission
/// first, and sends it the folders `give` gives it with the other apps it
/// names. A run with arguments that reach the data says them before that
/// line, and has nothing until the person allowed them. That it does is its
/// runner's word, which the system's own files say from the app's sealed
/// manifest.
///
/// # Errors
///
/// What the runner is to be told, or nothing when it went away.
fn hand_over(
    shared: &Shared,
    stream: &UnixStream,
    of: &Of<'_>,
    give: impl FnOnce(&[String]) -> Result<Given, String>,
) -> Result<(), Option<String>> {
    let mut lines = Lines::of(stream, of.early)?;
    let mut line = lines.next()?;
    if let Some(ask) = DataAsk::read(&line) {
        if ask.reach != Reach::Arguments {
            return Err(Some("an app asks of its arguments alone".into()));
        }
        allowed(shared, stream, of, ask)?;
        audit!("user {} let {} run with arguments, which reach its data", of.uid, of.id);
        line = lines.next()?;
    }
    give_all(shared, stream, &give(&data_others(&line)?)?)
}

/// Sends a runner what it is `given`. Each part of the answer is sent whole
/// while the runs are held, so that a permission taken away meanwhile is
/// told between two lines of it.
fn give_all(shared: &Shared, stream: &UnixStream, given: &Given) -> Result<(), Option<String>> {
    for (bytes, fds) in handed_lines(given) {
        let _held = shared.watchers();
        send(stream, &bytes, &fds).map_err(|_| None)?;
    }
    Ok(())
}

/// The folders a run of `installed` by the account `uid` is given: its
/// app's, and those of the apps `others`, each of which its manifest names
/// and the person did not refuse.
fn give(
    shared: &Shared,
    uid: u32,
    installed: &Installed,
    others: &[String],
    tree: &Tree,
) -> Result<Given, String> {
    let id = &installed.id;
    check_others(shared, uid, installed, others)?;
    let (name, others) = {
        let registry = shared.lock();
        let named = |other: &&String| *other != id && is_named(&registry, uid, other);
        let others: Vec<(String, String)> = others
            .iter()
            .filter(named)
            .map(|other| (other.clone(), data_name(shared, &registry, uid, other)))
            .collect();
        (data_name(shared, &registry, uid, id), others)
    };
    let runs = Runs { id, folder: &name, version: &installed.version };
    shared.data.give(tree, &account(uid)?, runs, &others)
}

/// Whether a run of `installed` by the account `uid` may read the data of
/// the apps `others` ([`may_read`]).
fn check_others(
    shared: &Shared,
    uid: u32,
    installed: &Installed,
    others: &[String],
) -> Result<(), String> {
    if others.is_empty() {
        return Ok(());
    }
    let id = &installed.id;
    let (current, manifest) = with_manifest(shared, uid, id)?;
    if current.list != installed.list {
        return Err(format!("{id} was updated or removed as it started: start it again"));
    }
    may_read(id, &manifest, &shared.said(uid, installed), others)
}

/// Whether the app `id` may read the data of the apps `others`: its
/// manifest names each (`files.app-data`), and by what the person `said`
/// they did not refuse. Whether they were asked, and said once, only the
/// runner knows.
fn may_read(
    id: &str,
    manifest: &Manifest,
    said: &[Grant],
    others: &[String],
) -> Result<(), String> {
    const PERMISSION: &str = "files.app-data";
    let request = manifest.permissions.get(PERMISSION);
    let request = request.ok_or_else(|| format!("{id} asks for no other app's data"))?;
    let said = said.iter().find(|grant| grant.permission == PERMISSION);
    let given = match grants::step(id, PERMISSION, request, said)? {
        Step::Give(apps) => apps,
        Step::Ask => grants::words(request),
        Step::Without | Step::AtUse => Vec::new(),
    };
    match others.iter().find(|other| !given.contains(other)) {
        Some(other) => Err(format!("{id} is not given the data of {other}")),
        None => Ok(()),
    }
}

/// What the runner is sent for `given`: the notes, then a line for each
/// folder with its descriptor, no more of them at a time than one message
/// takes, and that this is all.
fn handed_lines(given: &Given) -> Vec<(Vec<u8>, Vec<BorrowedFd<'_>>)> {
    let notes = given.notes.iter().map(|note| Answer::Note(note.clone()));
    let mut lines = vec![(notes.flat_map(|note| note.bytes()).collect(), Vec::new())];
    for some in given.folders.chunks(FDS_MAX) {
        let named = some
            .iter()
            .map(|(id, name, _)| Answer::Folder { id: id.clone(), name: name.clone() }.bytes());
        lines.push((named.flatten().collect(), some.iter().map(|(_, _, fd)| fd.as_fd()).collect()));
    }
    lines.push((Answer::Ok("its data".into()).bytes(), Vec::new()));
    lines
}

/// Answers the lines of a connection that speaks for the account `uid`,
/// until it ends. `first` came with the line that said so: authd hands the
/// connection on as soon as it wrote that, and the service may ask at once.
pub(super) fn serve_account(shared: &Shared, uid: u32, stream: UnixStream, first: Vec<u8>) {
    let writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(e) => {
            eprintln!("bundled: account {uid}'s service for AI clients is let go: {e}");
            return;
        }
    };
    let account = Arc::new(Account { uid, writer: Mutex::new(writer) });
    shared.accounts().push(Arc::clone(&account));
    let mut input = BufReader::new(Cursor::new(first).chain(Waits(stream)));
    std::thread::scope(|scope| {
        loop {
            let mut line = Vec::new();
            match input.by_ref().take(LINE_MAX as u64).read_until(b'\n', &mut line) {
                Ok(read) if read > 0 && line.pop() == Some(b'\n') => {}
                _ => break,
            }
            let request = String::from_utf8(line).map_err(|_| "not text".to_string());
            let request = request.and_then(|line| Request::read(&line));
            if answer(scope, shared, &account, request).is_err() {
                break;
            }
        }
        shared.accounts().retain(|other| !Arc::ptr_eq(other, &account));
    });
}

/// Writes the whole answer to one request of an account's connection.
/// What the person is to be asked goes on in `scope`.
fn answer<'scope>(
    scope: &'scope Scope<'scope, '_>,
    shared: &'scope Shared,
    account: &Account,
    request: Result<Request, String>,
) -> io::Result<()> {
    let uid = account.uid;
    if let Ok(Request::Wish { process }) = request {
        let wish =
            run_of(shared, uid, process).and_then(|run| openers::wish(shared, uid, process, &run));
        let answer = match wish {
            // The person takes their time, and nothing here waits for them.
            Ok(Some(wish)) => {
                scope.spawn(move || wish.ask(shared));
                Answer::Ok("the person is asked".into())
            }
            Ok(None) => Answer::Ok("it opens all it can already".into()),
            Err(why) => Answer::Error(why),
        };
        return send(&account.writer(), &answer.bytes(), &[]);
    }
    if let Ok(Request::Reach { id }) = request {
        // Before the writer is held: a program of the system may take a
        // while, and what changed is told meanwhile.
        let (answer, link) = match reach(shared, uid, &id) {
            Ok(link) => (Answer::Ok(format!("reached {id}")), Some(link)),
            Err(Unreached::Gone(why)) => (Answer::Error(why), None),
            Err(Unreached::Refused(why)) => (Answer::Refused(why), None),
        };
        let link: Vec<BorrowedFd<'_>> = link.iter().map(AsFd::as_fd).collect();
        return send(&account.writer(), &answer.bytes(), &link);
    }
    let stream = account.writer();
    let bytes = match request {
        Ok(Request::RunOf { process }) => {
            run_of(shared, uid, process).map_or_else(Answer::Error, Answer::Run).bytes()
        }
        Ok(Request::Apps) => {
            let apps = apps(shared, uid).into_iter().map(Answer::App);
            apps.chain([Answer::End]).flat_map(|line| line.bytes()).collect()
        }
        Ok(Request::Openers { of, at }) => openers::list(shared, uid, of.as_ref(), at)
            .unwrap_or_else(|why| Answer::Error(why).bytes()),
        Ok(Request::Asked { number }) => {
            let asked = shared.asks.asked(uid, number);
            asked.map_or_else(|why| Answer::Error(why).bytes(), |asker| asker.line().into_bytes())
        }
        Ok(Request::Allow { number }) => {
            let allowed = shared.asks.allow(uid, number);
            allowed.map_or_else(Answer::Error, |_| Answer::Ok("allowed".into())).bytes()
        }
        Ok(_) => {
            let why = "a connection for an account asks of its apps and their runs alone";
            Answer::Error(why.into()).bytes()
        }
        Err(why) => Answer::Error(why).bytes(),
    };
    send(&stream, &bytes, &[])
}

/// Says `changed` to the accounts whose apps a change in `place` is one
/// of: everyone's, or that person's alone, who hears nothing of another's.
/// The caller holds no lock of the registry's.
pub(super) fn changed(shared: &Shared, place: Place) {
    menus::changed(shared, place);
    at_use::makers_changed(shared, place);
    let told: Vec<Arc<Account>> = shared
        .accounts()
        .iter()
        .filter(|account| place == Place::Everyone || place == Place::User(account.uid))
        .cloned()
        .collect();
    for account in told {
        let stream = account.writer();
        if send(&stream, &Answer::Changed.bytes(), &[]).is_err() {
            // Part of a line may have gone, so nothing more can be said.
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// Whether the catalog set as Dukovo's starts from the root the system
/// came with: an administrator may have added another of that name, whose
/// bundles Dukovo has not checked.
fn is_dukovos(settings: &Path, defaults: &Path) -> bool {
    let root = |folder: &Path| std::fs::read(folder.join(DUKOVO).join(catalogs::ROOT_FILE)).ok();
    root(defaults).is_some_and(|shipped| root(settings) == Some(shipped))
}

/// The programs of the system that AI clients use, and the apps the account
/// `uid` can run, those from its person's folders first. Those without
/// actions are listed too: a client can be a program in one, and its card
/// names the app. A bundle that has the ID of a program of the system is not
/// listed: a call to it would reach that.
fn apps(shared: &Shared, uid: u32) -> Vec<Offering> {
    let dukovos = is_dukovos(Path::new(catalogs::SETTINGS), Path::new(catalogs::DEFAULTS));
    let mut apps = develop::offered(shared, uid);
    let registry = shared.lock();
    let installed = offering(&registry, uid, dukovos, |installed| {
        let (place, id) = (installed.place, &installed.id);
        let (path, entry) = bundle_folder(&registry, place, id).ok()?;
        Some(format!("{path}/{entry}"))
    });
    // On a test machine, one may run under the ID of its release.
    apps.extend(installed.into_iter().filter(|one| registry.developed(uid, &one.id).is_none()));
    apps.retain(|app| !shared.programs.has(&app.id));
    shared.programs.offerings().chain(apps).collect()
}

/// The apps of `registry` that the account `uid` can run: their own of an
/// ID before everyone's, as `run` chooses. `folder_of` gives the folder of
/// one, and nothing for one that cannot be found.
fn offering(
    registry: &Registry,
    uid: u32,
    dukovos: bool,
    folder_of: impl Fn(&Installed) -> Option<String>,
) -> Vec<Offering> {
    let mut seen = BTreeSet::new();
    let mut apps = Vec::new();
    for place in [Place::User(uid), Place::Everyone] {
        for installed in registry.installed.iter().filter(|i| i.place == place) {
            let id = &installed.id;
            if !seen.insert(id) || registry.stopped(place, id).is_some() {
                continue;
            }
            // A home's path holds the person's name, which must not make a
            // line or a word of its own.
            let Some(folder) = folder_of(installed).filter(|f| !f.contains(char::is_control))
            else {
                continue;
            };
            let bound = registry.catalog_bound(place, id);
            apps.push(Offering {
                id: id.clone(),
                version: installed.version.clone(),
                from: if dukovos && bound.is_some_and(|bound| bound.catalog == DUKOVO) {
                    AppFrom::Dukovo(installed.key)
                } else {
                    AppFrom::Other(installed.key)
                },
                folder,
            });
        }
    }
    apps
}

/// Whether an app of the bundle `id` that `uid` started runs now.
pub(super) fn is_running(shared: &Shared, uid: u32, id: &str) -> bool {
    let mut watchers = shared.watchers();
    watchers.retain_mut(Watcher::goes_on);
    watchers.iter().any(|w| w.uid == uid && w.id == id)
}

/// The apps that people opened and have open still, by the person's number.
pub(super) fn opened(shared: &Shared) -> BTreeMap<u32, BTreeSet<String>> {
    let mut watchers = shared.watchers();
    watchers.retain_mut(Watcher::goes_on);
    let is_opened = |app: &App| app.how == Started::Launched;
    let mut open: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    for run in watchers.iter().filter(|w| w.app.as_ref().is_some_and(is_opened)) {
        open.entry(run.uid).or_default().insert(run.id.clone());
    }
    open
}

/// The first process of each app that authd started and that runs, whoever
/// runs it.
pub(super) fn app_processes(shared: &Shared) -> Vec<u64> {
    let mut watchers = shared.watchers();
    watchers.retain_mut(Watcher::goes_on);
    watchers.iter().filter_map(|w| w.app.as_ref()?.process()).collect()
}

/// Ends the runs of `uid`'s apps from folders that `key` signed, and says
/// `why`: how many were told.
pub(super) fn end_signed_by(shared: &Shared, uid: u32, key: &PublicKey, why: &str) -> usize {
    end_from_folders(shared, uid, |_, app| app.key == *key, why).len()
}

/// Ends what runs of `uid`'s app `id` from its folder, and says `why`, and
/// waits until it has ended. The caller holds no lock. A command that runs
/// with the person's access goes on, as bundled follows none.
///
/// # Errors
///
/// When it does not end in time.
pub(super) fn end_from_folder(
    shared: &Shared,
    uid: u32,
    id: &str,
    why: &str,
) -> Result<(), String> {
    let told = end_from_folders(shared, uid, |of, _| of == id, why);
    all_gone(id, &told, "run this again")
}

/// Ends every run of `uid`'s app `id` that bundled follows, and says `why`, and
/// waits until each has ended. One that does not is followed on: it is told what
/// the person takes back later. The caller holds no lock of bundled's lists.
///
/// # Errors
///
/// When one does not end in time.
pub(super) fn end(shared: &Shared, uid: u32, id: &str, why: &str) -> Result<(), String> {
    let line = Answer::Withdrawn(why.into()).bytes();
    let mut runs: Vec<Watcher> =
        shared.watchers().extract_if(.., |w| w.uid == uid && w.id == id).collect();
    for run in &runs {
        // One that cannot be told may run all the same: its end alone counts.
        let _ = (&run.stream).write_all(&line);
    }
    let until = Instant::now() + ENDS_WITHIN;
    runs.retain(|run| !has_gone(&run.stream, until));
    if runs.is_empty() {
        return Ok(());
    }
    shared.watchers().extend(runs);
    Err(still_runs(id, "try again"))
}

/// Waits for the runners of `id` at the other ends of `told` to go.
fn all_gone(id: &str, told: &[UnixStream], then: &str) -> Result<(), String> {
    let until = Instant::now() + ENDS_WITHIN;
    if told.iter().all(|runner| has_gone(runner, until)) {
        return Ok(());
    }
    Err(still_runs(id, then))
}

fn still_runs(id: &str, then: &str) -> String {
    format!("{id} still runs, and does not end: end it, and {then}")
}

/// Waits for the runner at the other end of `stream` to go, up to `until`:
/// whether it did.
fn has_gone(mut stream: &UnixStream, until: Instant) -> bool {
    let mut said = [0u8; RUNNER_MAX];
    while readable(stream, until).is_ok() {
        // What it says of a process that starts is of no use any more.
        if !stream.read(&mut said).is_ok_and(|read| read > 0) {
            return true;
        }
    }
    false
}

/// Has the runs of `uid`'s apps from folders end that `which` chooses by
/// their ID, and says `why`: the connections of the runners that were told.
fn end_from_folders(
    shared: &Shared,
    uid: u32,
    which: impl Fn(&str, &App) -> bool,
    why: &str,
) -> Vec<UnixStream> {
    // On a test machine, one may run under the ID of its release.
    let released: Vec<String> = {
        let registry = shared.lock();
        registry.developing.apps_of(uid).map(|one| one.app.id.clone()).collect()
    };
    let from_folder = |id: &str| dkv::develop::is_developed(id) || released.iter().any(|r| r == id);
    let line = Answer::Withdrawn(why.into()).bytes();
    let mut watchers = shared.watchers();
    let chosen = watchers.extract_if(.., |w| {
        let chosen = w.app.as_ref().is_some_and(|app| which(&w.id, app));
        w.uid == uid && chosen && from_folder(&w.id)
    });
    let told = chosen.filter(|w| (&w.stream).write_all(&line).is_ok());
    told.map(|w| w.stream).collect()
}

/// `run-of`: the app of `uid`'s whose first process is `process`.
pub(super) fn run_of(shared: &Shared, uid: u32, process: u64) -> Result<RunOf, String> {
    // Before the runs are locked: it reads them too.
    let git_settings = held(shared, uid, process)
        .is_some_and(|held| at_use::stands_for(shared, uid, &held, Kind::GitSettings).gives());
    let mut watchers = shared.watchers();
    watchers.retain_mut(Watcher::goes_on);
    let run = watchers.iter().filter(|w| w.uid == uid).find_map(|w| {
        let app = w.app.as_ref().filter(|app| app.process() == Some(process))?;
        let (id, version) = (w.id.clone(), app.version.clone());
        let App { key, how, critical, network, in_place, maker, .. } = *app;
        Some(RunOf { id, key, how, version, critical, network, git_settings, in_place, maker })
    });
    run.ok_or_else(|| format!("process {process} is no app that authd started"))
}

/// A run of an app, as far as what it may while it runs goes (ADR 1270).
pub(super) struct Held {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) key: PublicKey,
    /// What its manifest lets it ask for.
    pub(super) asks: Vec<Kind>,
    /// What the person said for this run alone.
    pub(super) here: Vec<(Kind, bool)>,
}

/// The run of `uid`'s whose app's first process is `process`, if authd
/// started one.
pub(super) fn held(shared: &Shared, uid: u32, process: u64) -> Option<Held> {
    let mut watchers = shared.watchers();
    watchers.retain_mut(Watcher::goes_on);
    watchers.iter().filter(|w| w.uid == uid).find_map(|w| {
        let app = w.app.as_ref().filter(|app| app.process() == Some(process))?;
        Some(Held {
            id: w.id.clone(),
            name: app.name.clone(),
            key: app.key,
            asks: app.at_use.clone(),
            here: app.here.clone(),
        })
    })
}

/// Keeps what the person `said` for the run of `uid`'s whose first process
/// is `process`, for as long as it goes on.
pub(super) fn say_here(shared: &Shared, uid: u32, process: u64, said: (Kind, bool)) {
    let mut watchers = shared.watchers();
    let apps = watchers.iter_mut().filter(|w| w.uid == uid).filter_map(|w| w.app.as_mut());
    for app in apps.filter(|app| app.process() == Some(process)) {
        app.here.retain(|(kind, _)| *kind != said.0);
        app.here.push(said);
    }
}

/// A run of an app, as far as Settings is told of it.
pub(super) struct Running {
    pub(super) id: String,
    /// What the person said for this run alone.
    pub(super) here: Vec<(Kind, bool)>,
    /// The permissions that it has until it closes.
    pub(super) keeps: Vec<String>,
}

/// The runs of `uid`'s apps.
pub(super) fn running(shared: &Shared, uid: u32) -> Vec<Running> {
    let mut watchers = shared.watchers();
    watchers.retain_mut(Watcher::goes_on);
    let theirs = watchers.iter().filter(|w| w.uid == uid);
    let run = |w: &Watcher| Running {
        id: w.id.clone(),
        here: w.app.as_ref().map_or_default(|app| app.here.clone()),
        keeps: w.keeps.clone(),
    };
    theirs.map(run).collect()
}

/// Notes that the runs of `uid`'s app `id` have `permission` until they close:
/// how many there are.
pub(super) fn keep_until_closed(shared: &Shared, uid: u32, id: &str, permission: &str) -> usize {
    let mut watchers = shared.watchers();
    watchers.retain_mut(Watcher::goes_on);
    let mut count = 0;
    for run in watchers.iter_mut().filter(|w| w.uid == uid && w.id == id) {
        if !run.keeps.iter().any(|kept| kept == permission) {
            run.keeps.push(permission.to_owned());
        }
        count += 1;
    }
    count
}

/// Notes that the person gave `uid`'s app `id` `permission` again.
pub(super) fn keep_no_more(shared: &Shared, uid: u32, id: &str, permission: &str) {
    for run in shared.watchers().iter_mut().filter(|w| w.uid == uid && w.id == id) {
        run.keeps.retain(|kept| kept != permission);
    }
}

/// Forgets of what the person said for the runs of `uid`'s apps alone what
/// `which` chooses, by the app's ID.
pub(super) fn forget_here(shared: &Shared, uid: u32, which: impl Fn(&str, (Kind, bool)) -> bool) {
    for watcher in shared.watchers().iter_mut().filter(|w| w.uid == uid) {
        if let Some(app) = &mut watcher.app {
            app.here.retain(|said| !which(&watcher.id, *said));
        }
    }
}

/// `reach`: a connection to the program `id` of the system, as
/// [`Programs::reach`] makes one, or to the socket on which app `id` of
/// `uid`'s takes what other programs hand it, in the app's own `/tmp`, which
/// no other program of theirs enters. No link in it leads the connection out
/// of it.
///
/// [`Programs::reach`]: super::programs::Programs::reach
fn reach(shared: &Shared, uid: u32, id: &str) -> Result<UnixStream, Unreached> {
    if shared.programs.has(id) {
        return shared.programs.reach(uid, id);
    }
    let name = new_name(shared, &shared.lock(), id);
    let folder = Dir::open(&format!("{}/{uid}/{name}", signin::APPS_TMP));
    let folder = folder
        .map_err(|_| Unreached::Gone(format!("{id} has not run since the system started")))?;
    sysapi::net::connect_beneath(&folder, &app_socket(id)).map_err(|e| {
        Unreached::Gone(format!("{id} takes nothing now: {}", util::strip_os_error(&e)))
    })
}

#[cfg(test)]
pub(super) mod tests {
    use std::net::Shutdown;
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::MetadataExt;

    use super::super::serve;
    use super::*;
    use crate::bundles::app_data::{self, Wanted};
    use crate::bundles::developed::testing::{self, App as Folder, key, own_uid};
    use crate::bundles::grants::Said;
    use crate::bundles::minisign::SecretKey;
    use crate::bundles::protocol::{Found, started_line};

    fn shared() -> Shared {
        Shared::empty()
    }

    /// A run of `id` by `uid` as authd starts one, which has its data, and
    /// its runner's end.
    pub(in crate::bundled) fn run(shared: &Shared, uid: u32, id: &str, how: Started) -> UnixStream {
        run_that_asks(shared, uid, id, how, &[])
    }

    /// As [`run`], of an app whose manifest lets it ask for `at_use`.
    pub(in crate::bundled) fn run_that_asks(
        shared: &Shared,
        uid: u32,
        id: &str,
        how: Started,
        at_use: &[Kind],
    ) -> UnixStream {
        let (ours, runner) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        let key = SecretKey::generate(&[7; 40]).unwrap().public();
        let handed = Arc::new(AtomicBool::new(true));
        let app = App {
            first: First::Unsaid,
            how,
            key,
            version: "1.2".into(),
            critical: false,
            network: false,
            in_place: false,
            name: "Meeting".into(),
            at_use: at_use.to_vec(),
            maker: 0,
            here: Vec::new(),
            handed,
        };
        let run = Watcher { uid, id: id.into(), stream: ours, keeps: Vec::new(), app: Some(app) };
        keep(&mut shared.watchers(), run);
        runner
    }

    /// A run of the app `id` that the process 310 of the account 1000 asked
    /// for.
    fn of(id: &str) -> Of<'_> {
        let key = SecretKey::generate(&[7; 40]).unwrap().public();
        Of { uid: 1000, id, key, by: Some(310), early: &[] }
    }

    /// Whether the app of a folder whose manifest has `asks` in it may send
    /// critical notifications while it runs.
    fn critical_from_a_folder(asks: &str) -> bool {
        let shared = shared();
        shared.lock().set_developer_key(own_uid(), key(1).public());
        let folder = Folder::with("critical", &key(1), &testing::manifest(asks));
        let app = develop::tests::runs_from(&shared, &folder).unwrap();
        let (ours, mut runner) = UnixStream::pair().unwrap();
        let run = follow(&shared, (own_uid(), &app.id, Started::Launched), &ours).unwrap();
        run.handed.store(true, Ordering::SeqCst);
        runner.write_all(started_line(71).as_bytes()).unwrap();
        run_of(&shared, own_uid(), 71).unwrap().critical
    }

    #[test]
    fn an_app_that_runs_from_a_folder_sends_critical_notifications_if_its_manifest_asks_to() {
        let asks = ",\n  \"permissions\": { \"notifications.critical\": { \"need\": \
                    \"optional\", \"why\": \"Wakes you.\" } }";
        assert!(critical_from_a_folder(asks));
        assert!(!critical_from_a_folder(""));
    }

    #[test]
    fn a_process_is_an_app_by_its_runners_word_and_while_it_runs() {
        let shared = shared();
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Launched);
        assert!(run_of(&shared, 1000, 71).is_err(), "its runner has not said yet");
        runner.write_all(started_line(71).as_bytes()).unwrap();
        let said = run_of(&shared, 1000, 71).unwrap();
        assert_eq!((said.id.as_str(), said.how), ("org.example.mail", Started::Launched));
        assert_eq!(said.version, "1.2");
        assert!(run_of(&shared, 1000, 72).is_err(), "another process of theirs");
        assert!(run_of(&shared, 1001, 71).is_err(), "another account asks");
        assert!(run_of(&shared, 1000, 71).is_ok(), "asked again");
        assert!(is_running(&shared, 1000, "org.example.mail"));
        assert!(!is_running(&shared, 1000, "org.example.mai"), "another app");
        assert!(!is_running(&shared, 1001, "org.example.mail"), "another account's");
        drop(runner);
        assert!(!is_running(&shared, 1000, "org.example.mail"), "it ended");
        assert!(run_of(&shared, 1000, 71).is_err(), "it ended");
        assert!(shared.watchers().is_empty());
    }

    #[test]
    fn an_app_that_ended_gives_its_number_back_and_what_it_left_running_is_followed() {
        let shared = shared();
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Launched);
        // Both words may be there before anybody asks.
        runner.write_all(started_line(71).as_bytes()).unwrap();
        runner.write_all(ENDED_LINE.as_bytes()).unwrap();
        assert!(run_of(&shared, 1000, 71).is_err(), "another process may have the number");
        assert!(app_processes(&shared).is_empty());
        assert!(is_running(&shared, 1000, "org.example.mail"), "what it left runs");
        end_from_folders(&shared, 1000, |_, _| true, "gone");
        assert!(is_running(&shared, 1000, "org.example.mail"), "it is from no folder");
        drop(runner);
        assert!(!is_running(&shared, 1000, "org.example.mail"), "that ended too");
        // The end comes with the word, and each word once and in its order.
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Launched);
        runner.write_all(started_line(72).as_bytes()).unwrap();
        runner.write_all(ENDED_LINE.as_bytes()).unwrap();
        drop(runner);
        assert!(!is_running(&shared, 1000, "org.example.mail"));
        let again = started_line(73);
        for words in [
            vec![ENDED_LINE],
            vec![&again, &again],
            vec![&again, ENDED_LINE, ENDED_LINE],
            vec![&again, ENDED_LINE, &again],
        ] {
            let mut runner = run(&shared, 1000, "org.example.mail", Started::Launched);
            runner.write_all(words.concat().as_bytes()).unwrap();
            assert!(!is_running(&shared, 1000, "org.example.mail"), "{words:?}");
        }
    }

    #[test]
    fn a_key_that_goes_ends_the_apps_from_folders_that_it_signed_and_no_others() {
        let shared = shared();
        let started = |uid, id: &str| run(&shared, uid, id, Started::Launched);
        let ended = started(1000, "org.example.notes.dev");
        let others = [started(1000, "org.example.notes"), started(1001, "org.example.notes.dev")];
        let key = of("org.example.notes.dev").key;
        let another = SecretKey::generate(&[8; 40]).unwrap().public();
        assert_eq!(end_signed_by(&shared, 1000, &another, "gone"), 0);
        assert_eq!(end_signed_by(&shared, 1000, &key, "the key is gone"), 1);
        let mut said = String::new();
        BufReader::new(ended).read_line(&mut said).unwrap();
        assert_eq!(said.as_bytes(), Answer::Withdrawn("the key is gone".into()).bytes());
        assert_eq!(shared.watchers().len(), others.len());
    }

    #[test]
    fn the_next_build_of_an_app_waits_until_the_one_before_has_ended() {
        const NOTES: &str = "org.example.notes.dev";
        let shared = shared();
        assert_eq!(
            end_from_folder(&shared, 1000, NOTES, "its next build starts"),
            Ok(()),
            "none runs"
        );
        let mut runs = run(&shared, 1000, NOTES, Started::Launched);
        let _others = [(1000, "org.example.list.dev"), (1001, NOTES), (1000, "org.example.notes")]
            .map(|(uid, id)| run(&shared, uid, id, Started::Launched));
        std::thread::scope(|scope| {
            let waits =
                scope.spawn(|| end_from_folder(&shared, 1000, NOTES, "its next build starts"));
            let mut said = String::new();
            BufReader::new(&runs).read_line(&mut said).unwrap();
            assert_eq!(said.as_bytes(), Answer::Withdrawn("its next build starts".into()).bytes());
            assert!(!waits.is_finished(), "its runner is there");
            runs.write_all(started_line(71).as_bytes()).unwrap();
            drop(runs);
            assert_eq!(waits.join().unwrap(), Ok(()));
        });
        assert_eq!(shared.watchers().len(), 3);
        let (runner, _app) = UnixStream::pair().unwrap();
        assert!(!has_gone(&runner, Instant::now()), "it goes on");
    }

    /// Files of a test, each open and named by what it holds.
    fn folders(count: usize) -> Vec<(String, String, OwnedFd)> {
        let one = |number: usize| {
            let file = std::fs::File::from(sysapi::fd::pipe().unwrap().0);
            (format!("org.example.app{number}"), format!("app{number}"), file.into())
        };
        (0..count).map(one).collect()
    }

    fn inode(fd: &OwnedFd) -> u64 {
        std::fs::File::from(fd.try_clone().unwrap()).metadata().unwrap().ino()
    }

    #[test]
    fn a_run_has_its_folders_in_their_order_and_then_says_which_process_it_is() {
        let shared = shared();
        let runner = run(&shared, 1000, "org.example.app0", Started::Launched);
        let (ours, handed) = {
            let watchers = shared.watchers();
            let app = watchers[0].app.as_ref().unwrap();
            app.handed.store(false, Ordering::SeqCst);
            (watchers[0].stream.try_clone().unwrap(), Arc::clone(&app.handed))
        };
        // More than one message takes.
        let given = Given { notes: vec!["went back".into()], folders: folders(FDS_MAX + 3) };
        let sent: Vec<u64> = given.folders.iter().map(|(_, _, fd)| inode(fd)).collect();
        let found = Found {
            place: Place::Everyone,
            id: "org.example.app0".into(),
            key: SecretKey::generate(&[7; 40]).unwrap().public(),
            list: "ab".repeat(32),
            folder: "app0".into(),
            name: "app0".into(),
            developed: None,
        };
        let wanted: Vec<String> = (1..FDS_MAX + 3).map(|n| format!("org.example.app{n}")).collect();
        let may = crate::bundles::run::Given { app_data: wanted.clone(), ..Default::default() };
        let mut input = BufReader::new(runner);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let give = |others: &[String]| {
                    assert_eq!(others, wanted);
                    Ok(given)
                };
                hand_over(&shared, &ours, &of("org.example.app0"), give).unwrap();
                // Told at once after: the runner leaves it to be read.
                send(&ours, &Answer::Revoked("display".into()).bytes(), &[]).unwrap();
                handed.store(true, Ordering::SeqCst);
            });
            let home = "/users/alice";
            let wanted = Wanted { found: &found, version: "1.0", given: &may, home };
            let had = app_data::ask(&mut input, wanted).unwrap();
            assert_eq!(had.own.path, "/users/alice/app-data/app0");
            assert_eq!(had.others[17].path, "/users/alice/app-data/app18");
            let all = std::iter::once(&had.own).chain(&had.others);
            let had: Vec<u64> = all.map(|f| inode(f.handed.as_ref().unwrap())).collect();
            assert_eq!(had, sent);
        });
        assert_eq!(Answer::read(&mut input).unwrap(), Some(Answer::Revoked("display".into())));
        input.get_ref().write_all(started_line(71).as_bytes()).unwrap();
        assert!(run_of(&shared, 1000, 71).is_ok());
    }

    /// What a runner asks that runs `program` so.
    fn asks(reach: Reach, program: &str) -> DataAsk {
        DataAsk::new(reach, "/users/alice".as_ref(), program.as_ref(), &["-l"]).unwrap()
    }

    /// The service's answer to `request`, on the connection for `uid`.
    fn service(shared: &Shared, uid: u32, request: &Request) -> String {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (&theirs).write_all(request.line().as_bytes()).unwrap();
        theirs.shutdown(Shutdown::Write).unwrap();
        serve_account(shared, uid, ours, Vec::new());
        let mut said = String::new();
        (&theirs).read_to_string(&mut said).unwrap();
        said
    }

    #[test]
    fn a_command_has_the_folder_once_the_person_allowed_what_it_said() {
        for reach in [Reach::Read, Reach::Change, Reach::Snapshot("daily".into())] {
            let shared = shared();
            let (ours, runner) = UnixStream::pair().unwrap();
            ours.set_nonblocking(true).unwrap();
            let (_, _, folder) = folders(1).remove(0);
            let given = inode(&folder);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let give = |allowed: &Reach| {
                        assert_eq!(*allowed, reach, "what it is opened for");
                        Ok(("mail".to_string(), folder))
                    };
                    lend_over(&shared, &ours, &of("org.example.mail"), give).unwrap();
                });
                let mut input = BufReader::new(runner.try_clone().unwrap());
                let ask = asks(reach.clone(), "ls");
                crate::bundles::data_ask::allowed(&runner, &mut input, &ask, |number| {
                    // The service hears the runner's words, not the asker's.
                    let wants = service(&shared, 1000, &Request::Asked { number });
                    let word = reach.word();
                    assert!(
                        wants.starts_with("wants\torg.example.mail\t")
                            && wants.ends_with(&format!("\t310\t{word}\t/users/alice\tls\t-l\n")),
                        "{wants}"
                    );
                    let allow = Request::Allow { number };
                    assert!(service(&shared, 1001, &allow).starts_with("error "), "another's");
                    assert_eq!(service(&shared, 1000, &allow), "ok allowed\n");
                    assert!(service(&shared, 1000, &allow).starts_with("error "), "twice");
                })
                .unwrap();
                let (name, fd) = app_data::lent(&mut input).unwrap();
                assert_eq!((name.as_str(), inode(&fd)), ("mail", given));
            });
        }
    }

    #[test]
    fn a_command_that_nobody_allowed_has_nothing() {
        let nothing = |_: &Reach| panic!("nothing is given");
        let shared = shared();
        let mail = of("org.example.mail");
        // It asks for the folder at once, or for what an app asks.
        for said in ["data\n".to_string(), asks(Reach::Arguments, "mail").line()] {
            let (ours, runner) = UnixStream::pair().unwrap();
            (&runner).write_all(said.as_bytes()).unwrap();
            let refused = lend_over(&shared, &ours, &mail, nothing).unwrap_err();
            assert!(refused.is_some_and(|why| why.contains("asks for first")));
        }
        // It asks for it before the answer, or goes.
        for then in ["data\n", ""] {
            let (ours, runner) = UnixStream::pair().unwrap();
            (&runner).write_all(asks(Reach::Read, "ls").line().as_bytes()).unwrap();
            let told = std::thread::spawn(move || {
                let mut input = BufReader::new(runner.try_clone().unwrap());
                assert!(matches!(Answer::read(&mut input), Ok(Some(Answer::Asks(_)))));
                (&runner).write_all(then.as_bytes()).unwrap();
            });
            assert_eq!(lend_over(&shared, &ours, &mail, nothing), Err(None));
            told.join().unwrap();
        }
    }

    #[test]
    fn an_app_whose_arguments_reach_its_data_waits_for_the_yes() {
        let shared = shared();
        let (ours, runner) = UnixStream::pair().unwrap();
        let given = Given { notes: Vec::new(), folders: folders(1) };
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let give = |_: &[String]| Ok(given);
                hand_over(&shared, &ours, &of("org.example.app0"), give).unwrap();
            });
            let mut input = BufReader::new(runner.try_clone().unwrap());
            let ask = asks(Reach::Arguments, "notes");
            crate::bundles::data_ask::allowed(&runner, &mut input, &ask, |number| {
                assert_eq!(service(&shared, 1000, &Request::Allow { number }), "ok allowed\n");
            })
            .unwrap();
            assert_eq!(app_data::lent(&mut input).unwrap().0, "app0");
        });
        // An app asks for no other's data so, and a run nobody asked for is
        // asked of by nobody.
        let nothing = |_: &[String]| panic!("nothing is given");
        let nobody = Of { by: None, ..of("org.example.mail") };
        for (of, reach) in [(of("org.example.mail"), Reach::Change), (nobody, Reach::Arguments)] {
            let (ours, runner) = UnixStream::pair().unwrap();
            (&runner).write_all(asks(reach, "notes").line().as_bytes()).unwrap();
            assert!(hand_over(&shared, &ours, &of, nothing).unwrap_err().is_some());
        }
    }

    #[test]
    fn a_run_that_was_not_given_its_data_is_read_by_no_other() {
        let shared = shared();
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Asked);
        let handed = Arc::clone(&shared.watchers()[0].app.as_ref().unwrap().handed);
        handed.store(false, Ordering::SeqCst);
        runner.write_all(started_line(71).as_bytes()).unwrap();
        assert!(run_of(&shared, 1000, 71).is_err(), "it says so before it has its data");
        assert_eq!(shared.watchers().len(), 1, "it is followed meanwhile");
        // It asks first, and is over when it asks for anything else.
        let ours = shared.watchers()[0].stream.try_clone().unwrap();
        let mail = of("org.example.mail");
        let refused = hand_over(&shared, &ours, &mail, |_| panic!("nothing is given"));
        assert!(refused.unwrap_err().is_some_and(|why| why.contains("asks for its data first")));
        drop(runner);
        let gone = hand_over(&shared, &ours, &mail, |_| panic!("nothing is given"));
        assert_eq!(gone, Err(None));
    }

    #[test]
    fn a_run_reads_the_data_of_the_apps_its_manifest_names_and_nobody_refused() {
        let id = "org.example.notes";
        let text = manifest::bundle::template(id, "Notes", "Example", "MIT").replace(
            "\"permissions\": {}",
            "\"permissions\": {\"files.app-data\": \
             {\"need\": \"optional\", \"apps\": [\"org.example.mail\"]}}",
        );
        let manifest = manifest::bundle::from_json(&text).unwrap();
        let said = |said| Grant {
            permission: "files.app-data".into(),
            said,
            since: 1,
            given: vec!["org.example.mail".into()],
            asked: vec!["org.example.mail".into()],
        };
        let mail = ["org.example.mail".to_string()];
        assert_eq!(may_read(id, &manifest, &[said(Said::Allow)], &mail), Ok(()));
        // The person said once, of which only the runner knows.
        assert_eq!(may_read(id, &manifest, &[], &mail), Ok(()));
        assert!(may_read(id, &manifest, &[said(Said::Never)], &mail).is_err());
        let other = ["org.example.keys".to_string()];
        assert!(may_read(id, &manifest, &[said(Said::Allow)], &other).is_err());
        let text = manifest::bundle::template(id, "Notes", "Example", "MIT");
        let none = manifest::bundle::from_json(&text).unwrap();
        assert!(may_read(id, &none, &[], &mail).unwrap_err().contains("asks for no other"));
    }

    #[test]
    fn a_run_comes_with_the_tree_its_person_sees() {
        let shared = shared();
        let (ours, theirs) = UnixStream::pair().unwrap();
        let line = Request::Lend { id: "org.example.mail".into(), uid: 1000, by: 310 };
        (&theirs).write_all(line.line().as_bytes()).unwrap();
        serve(&shared, ours, 0);
        let answer = Answer::read(&mut BufReader::new(theirs)).unwrap();
        assert!(
            matches!(&answer, Some(Answer::Error(why)) if why.contains("the tree")),
            "{answer:?}"
        );
        assert!(shared.watchers().is_empty());
    }

    #[test]
    fn what_a_runner_says_at_once_after_authd_s_line_is_read() {
        let shared = shared();
        let ask = asks(Reach::Read, "notes").line();
        let (ours, theirs) = UnixStream::pair().unwrap();
        let line = Request::Lend { id: "org.example.mail".into(), uid: 1000, by: 310 }.line();
        (&theirs).write_all(format!("{line}{ask}").as_bytes()).unwrap();
        serve(&shared, ours, 0);
        let answer = Answer::read(&mut BufReader::new(theirs)).unwrap();
        assert!(
            matches!(&answer, Some(Answer::Error(why)) if why.contains("the tree")),
            "{answer:?}"
        );

        // What it asks may come in parts.
        let (first, rest) = ask.split_at(5);
        let nobody = Of { by: None, early: first.as_bytes(), ..of("org.example.mail") };
        let (ours, runner) = UnixStream::pair().unwrap();
        (&runner).write_all(rest.as_bytes()).unwrap();
        let refused = lend_over(&shared, &ours, &nobody, |_| panic!("nothing is given"));
        assert!(refused.unwrap_err().is_some_and(|why| why.contains("no program asked")));
    }

    #[test]
    fn only_authd_says_that_a_home_is_there() {
        let shared = shared();
        let (ours, theirs) = UnixStream::pair().unwrap();
        (&theirs).write_all(Request::Home { uid: 1000 }.line().as_bytes()).unwrap();
        serve(&shared, ours, 1000);
        let answer = Answer::read(&mut BufReader::new(theirs)).unwrap();
        assert!(matches!(&answer, Some(Answer::Error(why)) if why.contains("only authd")));
    }

    #[test]
    fn a_runner_says_one_thing_once() {
        let shared = shared();
        // Not a process, and a second word after the first.
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Asked);
        runner.write_all(b"started\tsoon\n").unwrap();
        assert!(run_of(&shared, 1000, 71).is_err());
        assert!(shared.watchers().is_empty());
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Asked);
        runner.write_all(started_line(71).as_bytes()).unwrap();
        assert!(run_of(&shared, 1000, 71).is_ok());
        runner.write_all(started_line(72).as_bytes()).unwrap();
        assert!(run_of(&shared, 1000, 72).is_err());
        assert!(run_of(&shared, 1000, 71).is_err());
    }

    #[test]
    fn a_plain_watch_names_no_app() {
        let shared = shared();
        let (ours, mut runner) = UnixStream::pair().unwrap();
        watch(&shared, 1000, "org.example.mail".into(), ours);
        runner.write_all(started_line(71).as_bytes()).unwrap();
        assert!(run_of(&shared, 1000, 71).is_err(), "a program of the person's says so itself");
    }

    #[test]
    fn plain_watches_push_out_no_app_that_authd_started() {
        let shared = shared();
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Asked);
        runner.write_all(started_line(71).as_bytes()).unwrap();
        let mut watches = Vec::new();
        for _ in 0..=WATCHERS_MAX {
            let (ours, theirs) = UnixStream::pair().unwrap();
            watch(&shared, 1000, "org.example.mail".into(), ours);
            watches.push(theirs);
        }
        assert!(run_of(&shared, 1000, 71).is_ok());
        // The watches are as many as they may be, and the runs beside them.
        assert_eq!(shared.watchers().len(), WATCHERS_MAX + 1);
        let more = |_| run(&shared, 1000, "org.example.notes", Started::Asked);
        let runners: Vec<UnixStream> = (0..WATCHERS_MAX).map(more).collect();
        assert_eq!(shared.watchers().len(), 2 * WATCHERS_MAX);
        assert!(run_of(&shared, 1000, 71).is_ok(), "the oldest of the same app went");
        drop(runners);
    }

    #[test]
    fn what_came_with_an_account_s_line_is_answered_first() {
        let shared = shared();
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Asked);
        runner.write_all(started_line(71).as_bytes()).unwrap();
        let (ours, theirs) = UnixStream::pair().unwrap();
        (&theirs).write_all(b"account\t1000\nrun-of\t71\nrun-of\t72\n").unwrap();
        theirs.shutdown(Shutdown::Write).unwrap();
        serve(&shared, ours, 0);
        let mut input = BufReader::new(theirs);
        let mut next = || Answer::read(&mut input).unwrap();
        assert!(matches!(next(), Some(Answer::Run(run)) if run.id == "org.example.mail"));
        assert!(matches!(next(), Some(Answer::Error(why)) if why.contains("72")));
        assert_eq!(next(), None);
        // Whoever asks as another account, and any other request, is refused.
        for (sent, asker, why) in [
            ("account\t1000\nrun-of\t71\n", 1000, "only authd"),
            ("run-of\t71\nrun-of\t71\n", 0, "one request at a time"),
        ] {
            let (ours, theirs) = UnixStream::pair().unwrap();
            (&theirs).write_all(sent.as_bytes()).unwrap();
            serve(&shared, ours, asker);
            let answer = Answer::read(&mut BufReader::new(theirs)).unwrap();
            assert!(matches!(&answer, Some(Answer::Error(said)) if said.contains(why)), "{sent}");
        }
    }

    #[test]
    fn only_root_starts_apps_and_only_those_installed() {
        let shared = shared();
        let (ours, _runner) = UnixStream::pair().unwrap();
        let what = (1000, "org.example.mail", Started::Launched, None);
        let tree = Tree::from(OwnedFd::from(Dir::open("/").unwrap()));
        assert!(
            started(&shared, 1000, what, &tree, (&ours, &[])).unwrap_err().contains("only authd")
        );
        let missing = started(&shared, 0, what, &tree, (&ours, &[]));
        assert_eq!(missing, Err("org.example.mail is not installed".into()));
        assert!(shared.watchers().is_empty());
        // Nor does anyone else have a command given an app's data.
        let what = (1000, "org.example.mail", 310);
        assert!(lend(&shared, 1000, what, &tree, (&ours, &[])).unwrap_err().contains("only authd"));
        let missing = lend(&shared, 0, what, &tree, (&ours, &[]));
        assert_eq!(missing, Err("org.example.mail is not installed".into()));
    }

    #[test]
    fn an_account_hears_of_its_own_changes_and_everyones() {
        let shared = shared();
        let (ours, theirs) = UnixStream::pair().unwrap();
        let account = Account { uid: 1000, writer: Mutex::new(ours) };
        shared.accounts().push(Arc::new(account));
        changed(&shared, Place::User(1001));
        changed(&shared, Place::User(1000));
        changed(&shared, Place::Everyone);
        shared.accounts().clear();
        let mut heard = String::new();
        BufReader::new(theirs).read_to_string(&mut heard).unwrap();
        assert_eq!(heard, "changed\nchanged\n");
    }

    #[test]
    fn apps_are_those_the_account_runs_and_dukovos_by_the_registry_alone() {
        let key = SecretKey::generate(&[7; 40]).unwrap().public();
        let mut registry = Registry::default();
        let mut install = |place, id: &str, version: &str, catalog| {
            let installed = Installed {
                place,
                id: id.into(),
                version: version.into(),
                key,
                list: "ab".repeat(32),
                when: 1,
            };
            registry.record(installed, catalog);
        };
        install(Place::Everyone, "org.example.notes", "1.0", None);
        install(Place::User(1000), "org.example.notes", "2.0", Some("dukovo"));
        install(Place::Everyone, "org.example.mail", "1.0", Some("other"));
        install(Place::Everyone, "org.example.plain", "1.0", None);
        install(Place::User(1001), "org.example.theirs", "1.0", None);
        let folder = |i: &Installed| {
            (i.id != "org.example.plain").then(|| format!("/applications/{}", i.id))
        };
        let said = |dukovos| {
            let apps = offering(&registry, 1000, dukovos, folder);
            let is_dukovos = |app: &Offering| matches!(app.from, AppFrom::Dukovo(_));
            apps.into_iter().map(|a| (is_dukovos(&a), a.id, a.version)).collect::<Vec<_>>()
        };
        let notes = (true, "org.example.notes".to_string(), "2.0".to_string());
        let mail = (false, "org.example.mail".to_string(), "1.0".to_string());
        assert_eq!(said(true), [notes.clone(), mail.clone()]);
        assert_eq!(said(false), [(false, notes.1, notes.2), mail]);
    }

    #[test]
    fn a_catalog_of_dukovos_name_with_another_root_is_not_dukovos() {
        let base = std::env::temp_dir().join(format!("bundled-dukovo-{}", std::process::id()));
        let (settings, defaults) = (base.join("settings"), base.join("defaults"));
        for folder in [&settings, &defaults] {
            std::fs::create_dir_all(folder.join(DUKOVO)).unwrap();
        }
        assert!(!is_dukovos(&settings, &defaults), "no root at all");
        std::fs::write(defaults.join("dukovo/root.json"), "first").unwrap();
        std::fs::write(settings.join("dukovo/root.json"), "first").unwrap();
        assert!(is_dukovos(&settings, &defaults));
        std::fs::write(settings.join("dukovo/root.json"), "another").unwrap();
        assert!(!is_dukovos(&settings, &defaults));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_connection_for_an_account_is_waited_on_between_its_requests() {
        let shared = shared();
        let (ours, theirs) = UnixStream::pair().unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| serve_account(&shared, 1000, ours, Vec::new()));
            let mut input = BufReader::new(theirs.try_clone().unwrap());
            for _ in 0..3 {
                (&theirs).write_all(b"run-of\t71\n").unwrap();
                assert!(matches!(Answer::read(&mut input), Ok(Some(Answer::Error(_)))));
            }
            theirs.shutdown(Shutdown::Write).unwrap();
        });
        assert!(shared.accounts().is_empty());
    }

    #[test]
    fn a_connection_for_an_account_asks_of_its_apps_alone() {
        let shared = shared();
        let mut runner = run(&shared, 1000, "org.example.mail", Started::Asked);
        runner.write_all(started_line(71).as_bytes()).unwrap();
        let (ours, theirs) = UnixStream::pair().unwrap();
        (&theirs).write_all(b"run-of\t71\nrun-of\t72\nlist\nreach\torg.example.mail\n").unwrap();
        theirs.shutdown(Shutdown::Write).unwrap();
        serve_account(&shared, 1000, ours, Vec::new());
        let mut input = BufReader::new(theirs);
        let mut next = || Answer::read(&mut input).unwrap();
        assert!(matches!(next(), Some(Answer::Run(run)) if run.id == "org.example.mail"));
        assert!(matches!(next(), Some(Answer::Error(_))), "no app");
        assert!(matches!(next(), Some(Answer::Error(why)) if why.contains("alone")));
        assert!(matches!(next(), Some(Answer::Error(_))), "nothing listens");
        assert_eq!(next(), None);
    }
}
