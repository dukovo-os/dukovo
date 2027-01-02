// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The web engine of an app that shows web pages (ADR 1405).
//!
//! An app whose manifest uses the interface [`WEB_PAGES`] finds a socket at
//! [`AT`] of its view. What listens there is the web engine of the bundle
//! [`ENGINE`], which runs for this app alone, in a sandbox of its own beside
//! the app's: so the kernel stands between the pages of two apps, and
//! between an app and the pages it shows. The engine's view holds
//!
//! - its own bundle, to read,
//! - the folder `web` of the app's bundle, to read, for the pages the app
//!   brings,
//! - the folder `web` in the app's data folder, to change, for what its
//!   pages keep,
//!
//! and neither the person's files nor the desktop. It has the network that
//! the app was given, and no other.
//!
//! The engine starts when the app first connects, and ends by itself when
//! no page is left for a while. A process of this program's, `bundle
//! run-web`, waits at the socket in between: the runner starts it before the
//! app, gives it the socket and the two folders on a connection that is its
//! standard input, and closes that connection when the app has ended. An
//! engine that still runs is then stopped. It is a process and not a thread
//! of the runner's, as building a view takes slots that no other thread may
//! open anything in (`run::sandbox`).
//!
//! Where to start when an app shows no page: the runner says on the standard
//! error why it offers no engine ("no web pages: ..."), and `bundle run-web`
//! why one did not start or ended. What the engine says itself goes there
//! too.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use manifest::bundle::{Manifest, WEB_PAGES};
use sysapi::fd::Standard;
use sysapi::poll::{self, PollFd};

use super::app_data::{Folder, Folders};
use super::confine::PROGRAM;
use super::folder::Dir;
use super::protocol::Find;
use super::run::{self, Choice, Given, Plan, Sealed, Target};
use crate::args::{Arg, Args};
use crate::bundled;
use crate::util::{Fail, fail, usage};

/// The bundle that has the engine.
const ENGINE: &str = "org.dukovo.web-engine";

/// Where the app's programs find the engine: the folder's path in the view,
/// which only Dukovo's sandbox builds.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const AT: &str = "system/live/web";

/// The socket's name in its folder.
const SOCKET: &str = "engine";

/// The folder of the app's bundle with its pages, and the one of its data
/// folder with what they keep.
const FOLDER: &str = "web";

/// Where the engine finds the app's pages, and where it keeps things.
pub const PAGES: &str = "/pages";
const STORE: &str = "/store";

/// The engine's descriptor of the socket.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub const LISTENS: u32 = 3;

/// The subcommand of the process that waits at the socket.
pub const WORD: &str = "run-web";

/// Faults in this time, this many, are followed by a rest as long.
const FAULTS: usize = 3;
const REST: Duration = Duration::from_secs(60);

/// The app that shows pages, as its runner has it.
pub struct App<'a> {
    pub id: &'a str,
    pub sealed: &'a Sealed,
    pub given: &'a Given,
    /// Its data folder.
    pub data: &'a Folder,
    /// Its `/tmp`, beside which the engine's and the socket's folder go.
    pub tmp: &'a str,
    pub uid: u32,
}

/// An app's way to the engine for one run. Dropping it stops the engine and
/// takes the socket away.
#[derive(Debug)]
pub struct Offered {
    folder: String,
    /// The process that waits at the socket, and the connection whose end
    /// ends it.
    waits: Option<(UnixStream, Child)>,
}

impl Offered {
    /// The folder the sandbox sees at [`AT`].
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn folder(&self) -> &str {
        &self.folder
    }
}

impl Drop for Offered {
    fn drop(&mut self) {
        // What the pages keep is written before the app is started again.
        if let Some((connection, mut child)) = self.waits.take() {
            drop(connection);
            let _ = child.wait();
        }
        let _ = std::fs::remove_file(format!("{}/{SOCKET}", self.folder));
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// Whether the app of `manifest` shows web pages.
pub fn wants(manifest: &Manifest) -> bool {
    manifest.uses.iter().any(|used| used.interface.as_ref().is_some_and(|i| i.0 == WEB_PAGES))
}

/// Has an engine wait for `app`, which shows web pages.
///
/// # Errors
///
/// Why there is none: no engine is installed, or a folder of the app's
/// can't be used.
pub fn offer(app: &App<'_>) -> Result<Offered, String> {
    if !matches!(run::locate(&Find::Id(ENGINE.into())), Ok(Target::Bundle(..))) {
        return Err(format!("{ENGINE} is not installed"));
    }
    let store = store(app.data).map_err(|err| format!("what its pages keep: {err}"))?;
    let pages = match app.sealed.folder.open_at(FOLDER, true) {
        Ok(pages) => Some(pages),
        Err(err) if err.kind() == ErrorKind::NotFound => None,
        Err(err) => return Err(format!("the pages in its bundle: {err}")),
    };
    let tmp = format!("{}.web", app.tmp);
    run::own_folder(&tmp, app.uid)?;
    let folder = format!("{tmp}-{}", std::process::id());
    run::own_folder(&folder, app.uid)?;
    // From here on the folder goes with this, however this ends.
    let mut offered = Offered { folder, waits: None };
    let path = format!("{}/{SOCKET}", offered.folder);
    // One left by a run that ended without removing it.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|err| format!("{path}: {err}"))?;
    let failed = |err: io::Error| format!("the engine's runner: {err}");
    let (connection, its) = UnixStream::pair().map_err(failed)?;
    let mut command = Command::new(PROGRAM);
    command.args([WORD, app.id, &tmp]);
    command.args(app.given.outbound.then_some("--outbound"));
    command.args(app.given.local.then_some("--local"));
    // A Ctrl-C in the terminal is the app's to hear, not the engine's.
    command.process_group(0);
    let child = command.stdin(OwnedFd::from(its)).stdout(Stdio::null()).spawn();
    let waits = offered.waits.insert((connection, child.map_err(failed)?));
    let mut fds = vec![listener.as_fd(), store.as_fd()];
    fds.extend(pages.as_ref().map(AsFd::as_fd));
    sysapi::net::send_with_fds(&waits.0, b"x", &fds).map_err(failed)?;
    Ok(offered)
}

/// The folder in the app's `data` for what its pages keep, made if it is not
/// there.
fn store(data: &Folder) -> io::Result<OwnedFd> {
    let data = match &data.handed {
        Some(handed) => Dir::from(handed.try_clone()?),
        None => Dir::open(&data.path)?,
    };
    match data.make(FOLDER, 0o700) {
        Err(err) if err.kind() != ErrorKind::AlreadyExists => Err(err),
        _ => data.open_at(FOLDER, true),
    }
}

/// What the engine's sandbox has beside the engine's own.
pub struct Engine {
    /// The null device, in place of the runner's standard input.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub null: File,
    /// The socket, which goes to its descriptor [`LISTENS`].
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub listener: OwnedFd,
    /// The app's pages, which its view holds at [`PAGES`].
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub pages: Option<OwnedFd>,
    /// The number of the engine that runs, for whoever stops it.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub runs: Arc<Mutex<Option<u64>>>,
}

/// What `bundle run-web` is to do.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    app: String,
    tmp: String,
    outbound: bool,
    local: bool,
}

impl Asked {
    fn read(args: &mut Args) -> Result<Asked, Fail> {
        let (mut asked, mut operands) = (Asked::default(), Vec::new());
        while let Some(arg) = args.next()? {
            match arg {
                Arg::Long(word) if word == "outbound" => asked.outbound = true,
                Arg::Long(word) if word == "local" => asked.local = true,
                Arg::Operand(word) => operands.push(word.to_string_lossy().into_owned()),
                _ => return Err(usage(NOT_BY_HAND.into())),
            }
        }
        let Ok([app, tmp]) = <[String; 2]>::try_from(operands) else {
            return Err(usage(NOT_BY_HAND.into()));
        };
        Ok(Asked { app, tmp, ..asked })
    }
}

const NOT_BY_HAND: &str = "bundle run starts run-web itself, for an app that shows web pages";

/// `bundle run-web`: waits at the socket on the connection that is the
/// standard input, and runs an engine for as long as pages are shown.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let asked = Asked::read(args)?;
    let failed = |err: io::Error| fail(format!("run-web: {err}"));
    let connection = UnixStream::from(sysapi::fd::take_standard(Standard::Input).map_err(failed)?);
    let mut fds = Vec::new();
    let read = sysapi::net::receive_with_fds(&connection, &mut [0; 1], &mut fds, 3);
    // The app's runner has ended already.
    if read.map_err(failed)? == 0 {
        return Ok(0);
    }
    let mut fds = fds.into_iter();
    let (Some(listener), Some(store), pages) = (fds.next(), fds.next(), fds.next()) else {
        return Err(usage(NOT_BY_HAND.into()));
    };
    let null = File::options().read(true).write(true).open("/devices/null").map_err(failed)?;
    let runs = Arc::new(Mutex::new(None));
    let engine = Engine { null, listener, pages, runs: Arc::clone(&runs) };
    std::thread::Builder::new()
        .name("app".into())
        .spawn(move || {
            wait_for(connection.as_fd(), None);
            if let Some(number) = *runs.lock().unwrap_or_else(PoisonError::into_inner) {
                run::sandbox::end(number);
            }
            std::process::exit(0);
        })
        .map_err(failed)?;
    let listener = UnixListener::from(engine.listener.try_clone().map_err(failed)?);
    let mut faults = Faults::default();
    loop {
        wait_for(listener.as_fd(), None);
        let ended = start(&asked, &engine, &store);
        let why = match ended {
            Ok(0) => continue,
            Ok(code) => format!("the web engine ended with status {code}"),
            Err(why) => why,
        };
        eprintln!("bundle: {}: {why}", asked.app);
        // What still waits at the socket would start the next one at once.
        turn_away(&listener);
        if let Some(rest) = faults.rest(Instant::now()) {
            while wait_for(listener.as_fd(), Some(rest)) {
                turn_away(&listener);
            }
        }
    }
}

/// Runs one engine to its end, and gives its exit status.
fn start(asked: &Asked, engine: &Engine, store: &OwnedFd) -> Result<i32, String> {
    let said = |fail: Fail| fail.message;
    let Target::Bundle(found, _) = run::locate(&Find::Id(ENGINE.into())).map_err(said)? else {
        return Err(format!("{ENGINE} is not installed"));
    };
    let sealed = run::open_sealed(&found)?;
    let chosen = run::choose(&sealed.manifest, &Choice::First)?;
    let program = run::open_program(&sealed, &chosen.path)?;
    let uid = sysapi::process::uid();
    let user = bundled::account(uid)?;
    // The app's folders, and none of the person's.
    let handed = store.try_clone().map_err(|err| format!("what the pages keep: {err}"))?;
    let data =
        Folders { own: Folder { path: STORE.into(), handed: Some(handed) }, others: Vec::new() };
    run::own_folder(&asked.tmp, uid)?;
    let given =
        Given { outbound: asked.outbound, local: asked.local, jit: Some(true), ..Given::default() };
    let path = format!("{}/{}", sealed.path, chosen.path);
    let argv: Vec<Vec<u8>> = words(&chosen.arg0, &asked.app, engine.pages.is_some())
        .into_iter()
        .map(String::into_bytes)
        .collect();
    let env = run::environment(&user, STORE, &run::caller_environment());
    let watching = run::watch(&found)?;
    let plan = Plan {
        sealed: &sealed,
        program: &program,
        path: &path,
        argv: &argv,
        env: &env,
        given: &given,
        home: user.home.trim_end_matches('/'),
        laid: &[],
        data: &data,
        tmp: &asked.tmp,
        serial: &[],
        keyring: None,
        shown: None,
        web: None,
        engine: Some(engine),
        run: None,
        developed: None,
    };
    run::sandbox::run(&plan, watching)
}

/// The engine's command line.
fn words(arg0: &str, app: &str, has_pages: bool) -> Vec<String> {
    let mut words = vec![
        arg0.to_owned(),
        format!("--app={app}"),
        format!("--store={STORE}"),
        format!("--engine-socket={LISTENS}"),
    ];
    if has_pages {
        words.push(format!("--pages={PAGES}"));
    }
    words
}

/// Waits until `fd` has something to read or has closed, or `until` has
/// come. Returns whether it was `fd`.
fn wait_for(fd: BorrowedFd<'_>, until: Option<Instant>) -> bool {
    loop {
        match poll::poll_until(&mut [PollFd::new(fd, libc::POLLIN)], until) {
            Ok(ready) => return ready > 0,
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            // Nothing can be waited for, so nothing is served.
            Err(err) => {
                eprintln!("bundle: {WORD}: {err}");
                std::process::exit(1);
            }
        }
    }
}

/// Closes each connection that waits at `listener`, so that the app hears
/// that there is no engine and does not wait for one.
fn turn_away(listener: &UnixListener) {
    while poll::wait_readable(listener, Duration::ZERO).unwrap_or(false) {
        if listener.accept().is_err() {
            return;
        }
    }
}

/// When the last engines ended by a fault.
#[derive(Debug, Default)]
struct Faults(VecDeque<Instant>);

impl Faults {
    /// Counts one at `now`. Returns until when no engine is started, if
    /// there were too many.
    fn rest(&mut self, now: Instant) -> Option<Instant> {
        self.0.push_back(now);
        self.0.retain(|fault| now.duration_since(*fault) < REST);
        if self.0.len() < FAULTS {
            return None;
        }
        self.0.clear();
        Some(now + REST)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn three_faults_in_a_minute_are_followed_by_a_rest() {
        let (mut faults, start) = (Faults::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(faults.rest(at(0)), None);
        assert_eq!(faults.rest(at(50)), None);
        // The first is more than a minute ago.
        assert_eq!(faults.rest(at(61)), None);
        assert_eq!(faults.rest(at(62)), Some(at(122)));
        assert_eq!(faults.rest(at(123)), None, "they count anew after it");
    }

    #[test]
    fn who_waits_at_the_socket_hears_that_there_is_no_engine() {
        let path = std::env::temp_dir().join(format!("bundle-web-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let mut waits = [(); 2].map(|()| UnixStream::connect(&path).unwrap());
        assert!(wait_for(listener.as_fd(), None));
        turn_away(&listener);
        for stream in &mut waits {
            assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
        }
        assert!(!wait_for(listener.as_fd(), Some(Instant::now())));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_engine_is_told_of_the_app_and_of_pages_that_are_there() {
        let line = words("web-engine", "org.example.course", true).join(" ");
        let same = "web-engine --app=org.example.course --store=/store --engine-socket=3 \
                    --pages=/pages";
        assert_eq!(line, same);
        assert!(!words("web-engine", "org.example.course", false).join(" ").contains("pages"));
    }

    #[test]
    fn the_runner_says_which_app_and_which_network() {
        let read = |words: &[&str]| {
            Asked::read(&mut Args::new("bundle", words.iter().map(Into::into).collect()))
        };
        let asked = read(&["org.example.course", "/app-tmp/course.web", "--outbound"]).unwrap();
        assert_eq!(
            (asked.app.as_str(), asked.tmp.as_str()),
            ("org.example.course", "/app-tmp/course.web")
        );
        assert_eq!((asked.outbound, asked.local), (true, false));
        assert!(read(&["org.example.course"]).is_err());
        assert!(read(&["org.example.course", "/tmp/x", "--else"]).is_err());
    }

    #[test]
    fn what_pages_keep_is_in_the_apps_data() {
        let root = std::env::temp_dir().join(format!("bundle-web-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        let data = Folder { path: root.to_str().unwrap().into(), handed: None };
        store(&data).unwrap();
        assert!(root.join("web").is_dir());
        store(&data).expect("the next run finds it there");
        // An app that puts a link in its place leads the engine nowhere.
        std::fs::remove_dir(root.join("web")).unwrap();
        std::os::unix::fs::symlink("/", root.join("web")).unwrap();
        store(&data).unwrap_err();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
