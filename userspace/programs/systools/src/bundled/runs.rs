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
//! What is known is lost when bundled starts again. An app that ran before
//! is then no app to `run-of`, which refuses it, and is one again when it
//! is next started. Nothing is taken from a program's own word instead.

use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sysapi::deadline::Deadline;
use sysapi::poll::{self, PollFd};

use super::{Shared, bundle_folder, new_name, readable, runnable};
use crate::bundles::catalogs;
use crate::bundles::folder::Dir;
use crate::bundles::minisign::PublicKey;
use crate::bundles::protocol::{
    Answer, LINE_MAX, Offering, Request, RunOf, STARTED_MAX, Started, app_socket, started_process,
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
fn send(stream: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) -> io::Result<()> {
    Deadline::new(stream, ACCOUNT_WAIT)?.send_with_fds(bytes, fds)
}

/// Reads a stream that [`send`] made non-blocking, and waits for what comes.
struct Waits(UnixStream);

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
    /// What `run-of` says of it, for a run that authd started.
    app: Option<App>,
}

/// An app that authd started.
struct App {
    /// Its first process, once its runner said which it is.
    process: Option<u64>,
    how: Started,
    key: PublicKey,
    version: String,
}

impl Watcher {
    /// Whether the run goes on, after reading what its runner said since. A
    /// runner says one thing, which process the app is, so any other word
    /// is the end of its connection.
    fn goes_on(&mut self) -> bool {
        if readable(&self.stream, Instant::now()).is_err() {
            return true;
        }
        let Some(app) = self.app.as_mut().filter(|app| app.process.is_none()) else {
            return false;
        };
        let mut line = [0u8; STARTED_MAX];
        let Ok(read) = (&self.stream).read(&mut line) else { return false };
        app.process = started_process(&line[..read]);
        app.process.is_some()
    }
}

/// Keeps a run's `watch` connection. Its writes never wait: a runner that
/// does not read is forgotten rather than hold up every revoke.
pub(super) fn watch(shared: &Shared, uid: u32, id: String, stream: UnixStream) {
    if stream.set_nonblocking(true).is_ok() {
        keep(&mut shared.watchers(), Watcher { uid, id, stream, app: None });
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
/// `stream` as to `run`, and follows the run from then on.
///
/// The run is followed from the moment its grants are read, with nothing
/// between: a permission taken away or a version stopped meanwhile waits
/// for the locks held here, and is then told to this run too.
///
/// # Errors
///
/// When root does not ask, and as `run` fails.
pub(super) fn started(
    shared: &Shared,
    asker: u32,
    (uid, id, how): (u32, &str, Started),
    stream: &UnixStream,
) -> Result<(), String> {
    if asker != 0 {
        return Err("only authd, which runs as root, starts apps for people".into());
    }
    // The locks in the order that stopping a version takes them.
    let registry = shared.lock();
    let installed = [Place::User(uid), Place::Everyone]
        .iter()
        .find_map(|place| registry.installed(*place, id))
        .ok_or_else(|| format!("{id} is not installed"))?;
    let mut answers = Answer::Found(runnable(shared, &registry, installed)?).bytes();
    let stream = stream.try_clone().map_err(|e| format!("{e}"))?;
    stream.set_nonblocking(true).map_err(|e| format!("{e}"))?;
    let mut watchers = shared.watchers();
    for grant in shared.grants().of(uid, id, &installed.key) {
        answers.extend(Answer::Granted(grant).bytes());
    }
    answers.extend(Answer::Ok(format!("{id} {}", installed.version)).bytes());
    // A new connection takes far more at once than the longest answer.
    (&stream).write_all(&answers).map_err(|e| format!("{e}"))?;
    let app = App { process: None, how, key: installed.key, version: installed.version.clone() };
    keep(&mut watchers, Watcher { uid, id: id.into(), stream, app: Some(app) });
    Ok(())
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
    loop {
        let mut line = Vec::new();
        match input.by_ref().take(LINE_MAX as u64).read_until(b'\n', &mut line) {
            Ok(read) if read > 0 && line.pop() == Some(b'\n') => {}
            _ => break,
        }
        let request = String::from_utf8(line).map_err(|_| "not text".to_string());
        if answer(shared, &account, request.and_then(|line| Request::read(&line))).is_err() {
            break;
        }
    }
    shared.accounts().retain(|other| !Arc::ptr_eq(other, &account));
}

/// Writes the whole answer to one request of an account's connection.
fn answer(shared: &Shared, account: &Account, request: Result<Request, String>) -> io::Result<()> {
    let uid = account.uid;
    let stream = account.writer();
    let mut link = None;
    let bytes = match request {
        Ok(Request::RunOf { process }) => {
            run_of(shared, uid, process).map_or_else(Answer::Error, Answer::Run).bytes()
        }
        Ok(Request::Reach { id }) => match reach(shared, uid, &id) {
            Ok(app) => {
                link = Some(app);
                Answer::Ok(format!("reached {id}")).bytes()
            }
            Err(why) => Answer::Error(why).bytes(),
        },
        Ok(Request::Apps) => {
            let apps = apps(shared, uid).into_iter().map(Answer::App);
            apps.chain([Answer::End]).flat_map(|line| line.bytes()).collect()
        }
        Ok(_) => {
            let why = "a connection for an account asks run-of, reach and apps alone";
            Answer::Error(why.into()).bytes()
        }
        Err(why) => Answer::Error(why).bytes(),
    };
    let link: Vec<BorrowedFd<'_>> = link.iter().map(AsFd::as_fd).collect();
    send(&stream, &bytes, &link)
}

/// Says `changed` to the accounts whose apps a change in `place` is one
/// of: everyone's, or that person's alone, who hears nothing of another's.
/// The caller holds no lock of the registry's.
pub(super) fn changed(shared: &Shared, place: Place) {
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

/// The apps the account `uid` can run. Those without actions are listed
/// too: a client can be a program in one, and its card names the app.
fn apps(shared: &Shared, uid: u32) -> Vec<Offering> {
    let dukovos = is_dukovos(Path::new(catalogs::SETTINGS), Path::new(catalogs::DEFAULTS));
    let registry = shared.lock();
    offering(&registry, uid, dukovos, |installed| {
        let (place, id) = (installed.place, &installed.id);
        let (path, entry) = bundle_folder(&registry, place, id).ok()?;
        Some(format!("{path}/{entry}"))
    })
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
                key: installed.key,
                dukovo: dukovos && bound.is_some_and(|bound| bound.catalog == DUKOVO),
                folder,
            });
        }
    }
    apps
}

/// `run-of`: the app of `uid`'s whose first process is `process`.
fn run_of(shared: &Shared, uid: u32, process: u64) -> Result<RunOf, String> {
    let mut watchers = shared.watchers();
    watchers.retain_mut(Watcher::goes_on);
    let run = watchers.iter().filter(|w| w.uid == uid).find_map(|w| {
        let app = w.app.as_ref().filter(|app| app.process == Some(process))?;
        Some(RunOf { id: w.id.clone(), key: app.key, how: app.how, version: app.version.clone() })
    });
    run.ok_or_else(|| format!("process {process} is no app that authd started"))
}

/// `reach`: a connection to the socket on which app `id` of `uid`'s takes
/// what other programs hand it, in the app's own `/tmp`, which no other
/// program of theirs enters. No link in it leads the connection out of it.
fn reach(shared: &Shared, uid: u32, id: &str) -> Result<UnixStream, String> {
    let name = new_name(shared, &shared.lock(), id);
    let folder = Dir::open(&format!("{}/{uid}/{name}", signin::APPS_TMP));
    let folder = folder.map_err(|_| format!("{id} has not run since the system started"))?;
    sysapi::net::connect_beneath(&folder, &app_socket(id))
        .map_err(|e| format!("{id} takes nothing now: {}", util::strip_os_error(&e)))
}

#[cfg(test)]
mod tests {
    use std::net::Shutdown;
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Condvar, Mutex};

    use super::super::{Grants, Kept, Registry, Wake, serve};
    use super::*;
    use crate::bundles::minisign::SecretKey;
    use crate::bundles::protocol::started_line;

    fn shared() -> Shared {
        Shared {
            registry: Mutex::new(Registry::default()),
            grants: Mutex::new(Grants::default()),
            watchers: Mutex::new(Vec::new()),
            accounts: Mutex::new(Vec::new()),
            connections: AtomicUsize::new(0),
            catalogs: Mutex::new(()),
            wake: (Mutex::new(Wake::default()), Condvar::new()),
            tonight: Mutex::new(()),
            sheet: Kept::default(),
            in_force: true,
        }
    }

    /// A run of `id` by `uid` as authd starts one, and its runner's end.
    fn run(shared: &Shared, uid: u32, id: &str, how: Started) -> UnixStream {
        let (ours, runner) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        let key = SecretKey::generate(&[7; 40]).unwrap().public();
        let app = App { process: None, how, key, version: "1.2".into() };
        keep(&mut shared.watchers(), Watcher { uid, id: id.into(), stream: ours, app: Some(app) });
        runner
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
        drop(runner);
        assert!(run_of(&shared, 1000, 71).is_err(), "it ended");
        assert!(shared.watchers().is_empty());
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
        let what = (1000, "org.example.mail", Started::Launched);
        assert!(started(&shared, 1000, what, &ours).unwrap_err().contains("only authd"));
        let missing = started(&shared, 0, what, &ours);
        assert_eq!(missing, Err("org.example.mail is not installed".into()));
        assert!(shared.watchers().is_empty());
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
            apps.into_iter().map(|a| (a.id, a.version, a.dukovo)).collect::<Vec<_>>()
        };
        let notes = ("org.example.notes".to_string(), "2.0".to_string(), true);
        let mail = ("org.example.mail".to_string(), "1.0".to_string(), false);
        assert_eq!(said(true), [notes.clone(), mail.clone()]);
        assert_eq!(said(false), [(notes.0, notes.1, false), mail]);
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
    fn a_connection_for_an_account_asks_three_things_alone() {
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
