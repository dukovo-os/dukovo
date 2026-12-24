// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! alertd(8): keeps the alerts (ADR 0485).
//!
//! A service or a root script raises an alert on alertd's socket
//! ([`crate::alerts::protocol`]); alertd keeps which alerts are active
//! and what happened to them in `/system/state/alerts`, and tells the
//! owner of each change once: at once as a notification on the screen and
//! in the notice at the next sign-in ([`notify`]), by email and
//! webhooks as alerts.toml(5) says, and to the browsers that subscribed
//! ([`push`], ADR 0566), gathered into one message every 30 seconds and
//! tried again until it gets through ([`deliver`]). alertd
//! also watches Spark, and raises `service:<name>` for a service that has
//! not run as asked for a minute ([`services`]).
//!
//! The files:
//!
//! - [`state`] the rules for the changes, and the files that keep them;
//! - [`settings`] alerts.toml, which alertd reads only when root's alone
//!   can read it, as it holds passwords and tokens;
//! - [`deliver`] batching, retries and the outbox, [`text`] the words
//!   of the messages, [`email`] SMTP submission with TLS, [`webhook`]
//!   ntfy, Matrix, Slack, Discord and JSON, [`push`] Web Push to a
//!   browser, with the machine's key and the browsers' subscriptions;
//! - [`socket`] one thread for each connection, at most 16, and the check
//!   of who asks.
//!
//! One lock holds the state and the outbox. A socket thread applies a
//! change under it, takes copies of the files to write, and writes them
//! after it lets go; no lock is held across the network, a disk write
//! that was already taken, or notifyd. Delivery runs on threads of its
//! own, one for each message being sent, never on a socket thread: a
//! slow mail server holds up nothing a producer waits for.
//!
//! SIGHUP (`service alertd reload`) reads alerts.toml again. After a
//! restart the active alerts and the outbox are as they were, and
//! nothing that went is sent again.

mod deliver;
mod email;
mod notify;
pub(crate) mod push;
mod services;
pub(crate) mod settings;
mod socket;
pub(crate) mod state;
pub(crate) mod text;
pub(crate) mod trouble;
mod webhook;

use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Caught};

use crate::alerts::protocol::{
    Active, Alert, Browser, Change, Channel, Delivery, SOCKET, Severity, Subscribe,
};
use crate::args::Args;
use crate::util::{self, Fail};
use crate::wake::Wake;
use deliver::{Message, Outbox};
use notify::Tell;
use settings::{Settings, Target};
use state::{Snapshot, State, Store};

/// The most connections served at once; another is refused as busy.
const CONNECTIONS_MAX: usize = 16;

/// The longest the sender waits before it looks at the outbox again while
/// a message waits in it. The times in the outbox are the clock's, and
/// the wait is not: a clock that is set forward makes a message due
/// sooner than the wait knew.
const LOOK_AT_LEAST_EVERY: Duration = Duration::from_mins(1);

/// Set by SIGTERM: alertd ends. Set by SIGHUP: alertd reads alerts.toml
/// again.
static STOP: Caught = Caught::new();
static RELOAD: Caught = Caught::new();

/// What the lock holds: the alerts, the messages waiting for the
/// channels, and the channels.
struct Core {
    state: State,
    outbox: Outbox,
    /// alerts.toml's channels, then one for each browser that gets
    /// alerts.
    settings: Settings,
    /// The browsers that get alerts, as `push.json` keeps them.
    subscriptions: Vec<push::Subscription>,
}

impl Core {
    /// Makes the push channels those of the browsers now, after
    /// alerts.toml's, and drops what waits for a channel that is gone;
    /// the lines that say what was dropped.
    fn push_channels(&mut self) -> Vec<String> {
        let channels = &mut self.settings.channels;
        channels.retain(|channel| !matches!(channel.target, Target::Push(_)));
        let private = &self.settings.private;
        channels.extend(self.subscriptions.iter().map(|browser| browser.channel(private)));
        settings::name_uniquely(channels);
        let names: Vec<String> = channels.iter().map(|channel| channel.name.clone()).collect();
        self.outbox.keep_only(&names)
    }
}

/// Everything alertd holds, shared by its threads.
struct Alertd {
    core: Mutex<Core>,
    /// Tells the sender, which waits for the next message to be due, that
    /// the outbox changed.
    outbox_changed: Condvar,
    store: Store,
    /// The state folder, which keeps `push.json`.
    dir: PathBuf,
    /// Held while the browsers change, from reading them to writing
    /// `push.json`: one change at a time, and the file in their order.
    pushes: Mutex<()>,
    /// The machine's name, as the messages say it.
    host: String,
    /// What the thread that tells the screen is to tell.
    tells: SyncSender<Tell>,
    /// How many connections are being served.
    serving: AtomicUsize,
    /// How many connections of those who may not ask are being read, to
    /// be refused.
    refusing: AtomicUsize,
    /// The sources and the words they gave as the kind of an alert that
    /// is none, which the log has said already.
    unknown_kinds: Mutex<HashSet<(String, String)>>,
}

/// The most sources and words alertd remembers saying that a word is no
/// kind of alert, so that a program that gives a new word each time fills
/// neither the log nor the memory.
const UNKNOWN_KINDS_MAX: usize = 64;

/// Who hears of a change besides the history: the channels, from the
/// queue, and the consoles, in a notification.
#[derive(Clone, Copy, Debug)]
struct Reach {
    channels: bool,
    screen: bool,
}

impl Reach {
    const ALL: Reach = Reach { channels: true, screen: true };
    /// A test, which is sent to the channels at once and not queued.
    const SCREEN: Reach = Reach { channels: false, screen: true };
}

/// The time now, in seconds since 1970.
fn now() -> u64 {
    util::now_ns() / 1_000_000_000
}

/// Says `text` in the log at syslog level `level`.
fn log(level: u8, text: &str) {
    eprintln!("<{level}>alertd: {text}");
}

impl Alertd {
    fn new(dir: &Path, core: Core, host: String, tells: SyncSender<Tell>) -> Alertd {
        Alertd {
            core: Mutex::new(core),
            outbox_changed: Condvar::new(),
            store: Store::new(dir),
            dir: dir.to_path_buf(),
            pushes: Mutex::new(()),
            host,
            tells,
            serving: AtomicUsize::new(0),
            refusing: AtomicUsize::new(0),
            unknown_kinds: Mutex::new(HashSet::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Core> {
        // A thread that panicked left the state whole: every rule runs
        // to its end before it can fail.
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wakes the sender if `snapshot` has a changed outbox in it: when
    /// the next message is due may have changed with it.
    fn wake_sender(&self, snapshot: &Snapshot) {
        if snapshot.outbox.is_some() {
            self.outbox_changed.notify_one();
        }
    }

    /// Sends what is due and waits until more may be, again and again:
    /// the sender's thread. With an empty outbox it waits for as long as
    /// it stays empty.
    fn send_when_due(self: &Arc<Self>) {
        loop {
            drop(self.send_due(now()));
            let guard = self.lock();
            let wait = guard
                .outbox
                .next_look()
                .map(|at| Duration::from_secs(at.saturating_sub(now())).min(LOOK_AT_LEAST_EVERY));
            // The outbox was read under the lock the wait gives up, so a
            // change is either in what was read or wakes the wait. A
            // poisoned lock is as `lock` says.
            match wait {
                Some(wait) => drop(self.outbox_changed.wait_timeout(guard, wait)),
                None => drop(self.outbox_changed.wait(guard)),
            }
        }
    }

    /// Applies what `op` does to the state at the time now, queues the
    /// changes for the channels and tells the screen of them as `reach`
    /// says, and saves what changed. The changes, or why `op` refused.
    fn apply(
        &self,
        op: impl FnOnce(&mut State, u64) -> Result<Vec<Change>, String>,
        reach: Reach,
    ) -> Result<Vec<Change>, String> {
        let now = now();
        let mut guard = self.lock();
        let core = &mut *guard;
        let changes = op(&mut core.state, now)?;
        let mut dropped = Vec::new();
        if reach.channels {
            for change in &changes {
                dropped.extend(core.outbox.add(&core.settings.channels, change, now));
            }
        }
        let (active, history) = core.state.take_text();
        let snapshot = Snapshot { active, history, outbox: core.outbox.take_text() };
        let writer = self.store.begin();
        let alerts = (!changes.is_empty()).then(|| core.state.active());
        drop(guard);
        self.wake_sender(&snapshot);
        writer.write(snapshot);
        for line in dropped {
            log(4, &line);
        }
        for line in self.unknown_kind_lines(&changes) {
            log(4, &line);
        }
        if let Some(active) = alerts {
            // A full queue loses nothing that matters: the sign-in notice
            // is written from the next telling.
            let told = if reach.screen { changes.clone() } else { Vec::new() };
            let _ = self.tells.try_send(Tell { changes: told, active });
        }
        Ok(changes)
    }

    /// The lines to say in the log, once for each source and word, that an
    /// alert in `changes` is about a word that is no kind: it is sent to
    /// every channel, as an alert about none is, and never dropped.
    fn unknown_kind_lines(&self, changes: &[Change]) -> Vec<String> {
        let mut lines = Vec::new();
        for change in changes {
            let Some(word) = change.alert.about.as_deref() else { continue };
            if change.alert.kind().is_some() {
                continue;
            }
            let mut said = self.unknown_kinds.lock().unwrap_or_else(PoisonError::into_inner);
            if said.len() < UNKNOWN_KINDS_MAX
                && said.insert((change.source.clone(), word.to_string()))
            {
                lines.push(format!(
                    "alerts from {} name a kind alertd does not know, {word}: sent to every \
                     channel",
                    change.source
                ));
            }
        }
        lines
    }

    /// Raises, or updates, `alert` for `source`.
    fn raise(&self, source: &str, alert: Alert) -> Result<(), String> {
        let apply = |state: &mut State, now| {
            state.raise(source, alert, now).map(|c| c.into_iter().collect())
        };
        self.apply(apply, Reach::ALL).map(drop)
    }

    /// Records `alert` as an event of `source`, which has shown it on the
    /// consoles itself when `shown`.
    fn event(&self, source: &str, alert: Alert, shown: bool) -> Result<(), String> {
        let reach = Reach { channels: true, screen: !shown };
        self.apply(|state, now| Ok(vec![state.event(source, alert, now)]), reach).map(drop)
    }

    /// Clears `source`'s alert `key`.
    fn clear(&self, source: &str, key: &str) -> Result<(), String> {
        let apply =
            |state: &mut State, now| Ok(state.clear(source, key, now).into_iter().collect());
        self.apply(apply, Reach::ALL).map(drop)
    }

    /// Makes `alerts` the whole of `source`'s alerts.
    fn set(&self, source: &str, alerts: Vec<Alert>) -> Result<(), String> {
        self.apply(|state, now| state.set(source, alerts, now), Reach::ALL).map(drop)
    }

    fn active(&self) -> Vec<Active> {
        self.lock().state.active()
    }

    fn history(&self, count: usize) -> Vec<Change> {
        self.lock().state.newest(count).to_vec()
    }

    fn status(&self) -> Vec<Channel> {
        let core = self.lock();
        core.outbox.status(&core.settings.channels)
    }

    /// Sends a test alert from `source` to every channel at once, and
    /// says how each went. The test is in the history and on the screen
    /// too, and is not queued: it is sent here, and not again. How each
    /// went is the channel's newest delivery in `alerts status`.
    fn test(&self, source: &str) -> Vec<Delivery> {
        let alert = Alert::new(
            "test".into(),
            Severity::Warning,
            "Test alert from alertd",
            "If you can read this, alerts reach this channel.",
        );
        let Ok(changes) =
            self.apply(|state, now| Ok(vec![state.test(source, alert, now)]), Reach::SCREEN)
        else {
            return Vec::new();
        };
        let channels = self.lock().settings.channels.clone();
        let Some(change) = changes.first() else { return Vec::new() };
        let deliveries = deliver::test_all(&channels, change, &self.host);
        // Each outcome is the channel's newest, for `alerts status`.
        let mut guard = self.lock();
        let at = now();
        for delivery in &deliveries {
            let result = match (delivery.ok, &delivery.error) {
                (true, _) => Ok(()),
                (false, error) => Err(error.clone().unwrap_or_else(|| "failed".into())),
            };
            guard.outbox.tested(&delivery.channel, result, at);
        }
        let snapshot = Snapshot { outbox: guard.outbox.take_text(), ..Snapshot::default() };
        let writer = self.store.begin();
        drop(guard);
        writer.write(snapshot);
        deliveries
    }

    /// Reads alerts.toml again, and drops the waiting messages of
    /// channels that are not in it any more.
    fn reload(&self) {
        let (settings, problems) = settings::load(&self.host);
        for problem in &problems {
            log(4, problem);
        }
        let count = settings.channels.len();
        let mut guard = self.lock();
        guard.settings = settings;
        let lines = guard.push_channels();
        let snapshot = Snapshot { outbox: guard.outbox.take_text(), ..Snapshot::default() };
        let writer = self.store.begin();
        drop(guard);
        self.wake_sender(&snapshot);
        writer.write(snapshot);
        for line in lines {
            log(4, &line);
        }
        log(6, &format!("read alerts.toml: {count} channels"));
    }

    /// The browsers that get alerts.
    fn push_list(&self) -> Vec<Browser> {
        self.lock().subscriptions.iter().map(push::Subscription::browser).collect()
    }

    /// Keeps the subscription `asked`, of a browser that is to get
    /// alerts, and gives its ID.
    fn push_add(&self, asked: Subscribe) -> Result<String, String> {
        push::key()?;
        let now_ms = util::now_ns() / 1_000_000;
        let (id, line) = self.change_pushes(|browsers, private| {
            let id = push::add(browsers, asked, now_ms, private)?;
            let added = browsers.iter().find(|browser| browser.id == id);
            let line = added.map(|browser| {
                format!(
                    "{} gets alerts from now on, by its push service at {}, for account {}",
                    browser.name,
                    browser.host(),
                    browser.by
                )
            });
            Ok((id, line))
        })?;
        log(6, &line.unwrap_or_default());
        Ok(id)
    }

    /// Makes the kinds of alert the browser `id` is told of `about`, none
    /// for every kind.
    fn push_about(&self, id: &str, about: Option<&[String]>) -> Result<(), String> {
        let (name, told) = self.change_pushes(|browsers, _| {
            let name = push::set_about(browsers, id, about)?;
            let told =
                browsers.iter().find(|browser| browser.id == id).and_then(|b| b.about.clone());
            Ok((name, told))
        })?;
        let told = told.map_or("every kind".to_string(), |words| words.join(", "));
        log(6, &format!("{name} is told of: {told}"));
        Ok(())
    }

    /// Takes away the browser `id`'s subscription.
    fn push_remove(&self, id: &str) -> Result<(), String> {
        let name = self.change_pushes(|browsers, _| {
            let name = browsers.iter().find(|browser| browser.id == id).map(|b| b.name.clone());
            push::remove(browsers, id);
            name.ok_or_else(|| format!("no browser gets alerts as {id}; alerts status lists them"))
        })?;
        log(6, &format!("{name} no longer gets alerts: it was removed"));
        Ok(())
    }

    /// Takes away the subscriptions of `ids`, which their browsers ended
    /// (ALR-104), and records an event for each, which the other channels
    /// are told.
    fn push_ended(&self, ids: &[String]) {
        let ended = self.change_pushes(|browsers, _| {
            let ended: Vec<push::Subscription> =
                browsers.iter().filter(|browser| ids.contains(&browser.id)).cloned().collect();
            browsers.retain(|browser| !ids.contains(&browser.id));
            Ok(ended)
        });
        let ended = match ended {
            Ok(ended) => ended,
            Err(why) => return log(3, &why),
        };
        for browser in ended {
            log(
                4,
                &format!(
                    "{} no longer gets alerts: its browser ended the subscription at {} (ALR-104)",
                    browser.name,
                    browser.host()
                ),
            );
            let alert = Alert::new(
                format!("push-ended:{}", browser.id),
                Severity::Warning,
                &format!("{} no longer gets alerts", browser.name),
                "Its browser ended the subscription, as a browser does when its data is \
                 cleared or alerts are turned off for the console (ALR-104). Turn alerts on \
                 again in that browser, on the console's Alerts page, to get them there.",
            );
            if let Err(why) = self.event(push::SOURCE, alert, false) {
                log(4, &format!("cannot record that {} ended: {why}", browser.name));
            }
        }
    }

    /// Does what `op` does to the browsers, with the networks alerts.toml
    /// lets a push service be on, keeps them in `push.json`, then makes
    /// the channels theirs. Nothing changes when `op` refuses or the
    /// file cannot be written. What `op` gave.
    fn change_pushes<T>(
        &self,
        op: impl FnOnce(&mut Vec<push::Subscription>, &[push::Network]) -> Result<T, String>,
    ) -> Result<T, String> {
        let _one = self.pushes.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut browsers, private) = {
            let core = self.lock();
            (core.subscriptions.clone(), core.settings.private.clone())
        };
        let done = op(&mut browsers, &private)?;
        push::save(&self.dir, &browsers).map_err(|err| {
            format!(
                "cannot keep {}: {}",
                self.dir.join(push::STORE_FILE).display(),
                util::strip_os_error(&err)
            )
        })?;
        let mut guard = self.lock();
        guard.subscriptions = browsers;
        let lines = guard.push_channels();
        let snapshot = Snapshot { outbox: guard.outbox.take_text(), ..Snapshot::default() };
        let writer = self.store.begin();
        drop(guard);
        self.wake_sender(&snapshot);
        writer.write(snapshot);
        for line in lines {
            log(4, &line);
        }
        Ok(done)
    }

    /// Starts a thread for each message that is due at `now`, and gives
    /// their handles. The outbox decides which: one message for a
    /// channel at a time.
    fn send_due(self: &Arc<Self>, now: u64) -> Vec<JoinHandle<()>> {
        let mut guard = self.lock();
        let core = &mut *guard;
        let due = core.outbox.due(now);
        let jobs: Vec<_> = due
            .send
            .into_iter()
            .map(|message| {
                let channel = core.settings.channels.iter().find(|c| c.name == message.channel);
                (message, channel.cloned())
            })
            .collect();
        let snapshot = Snapshot { outbox: core.outbox.take_text(), ..Snapshot::default() };
        let writer = self.store.begin();
        drop(guard);
        writer.write(snapshot);
        for line in due.dropped {
            log(4, &line);
        }
        jobs.into_iter()
            .map(|(message, channel)| {
                let this = Arc::clone(self);
                thread::spawn(move || this.attempt(&message, channel.as_ref()))
            })
            .collect()
    }

    /// Sends `message` to `channel` and says how it went to the outbox.
    fn attempt(&self, message: &Message, channel: Option<&settings::Channel>) {
        let result = match channel {
            Some(channel) => deliver::send(channel, &message.id, &message.changes, &self.host),
            None => Err("the channel is not in alerts.toml any more".into()),
        };
        let mut guard = self.lock();
        let lines = guard.outbox.finish(&message.id, result, now());
        let snapshot = Snapshot { outbox: guard.outbox.take_text(), ..Snapshot::default() };
        let writer = self.store.begin();
        drop(guard);
        self.wake_sender(&snapshot);
        writer.write(snapshot);
        for line in lines {
            log(4, &line);
        }
        let ended = push::take_ended();
        if !ended.is_empty() {
            self.push_ended(&ended);
        }
    }
}

/// alertd(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    if let Some(arg) = args.next()? {
        return Err(args.unknown(&arg));
    }
    let wake = install_signals().map_err(|err| util::failed(&"a pipe", err))?;
    let host = util::hostname();
    let (settings, problems) = settings::load(&host);
    for problem in &problems {
        log(4, problem);
    }
    let dir = Path::new(state::DIR);
    let (state, problems) = State::load(dir);
    for problem in &problems {
        log(3, problem);
    }
    let (outbox, problem) = load_outbox(dir);
    if let Some(problem) = problem {
        log(3, &problem);
    }
    if let Some(why) = push::start(dir) {
        log(3, &format!("no browser can get alerts: {why}"));
    }
    let (subscriptions, problem) = push::load(dir);
    if let Some(problem) = problem {
        log(3, &problem);
    }
    let mut core = Core { state, outbox, settings, subscriptions };
    for line in core.push_channels() {
        log(4, &line);
    }
    let channels = core.settings.channels.len();
    let listener = listen()?;
    let tells = notify::start(&core.state.active());
    let alertd = Arc::new(Alertd::new(dir, core, host, tells));
    start_threads(&alertd);
    log(6, &format!("keeping alerts at {SOCKET}; {channels} channels"));
    let served = serve(&alertd, &listener, &wake);
    let _ = fs::remove_file(SOCKET);
    served.map_err(|err| util::failed(&"alertd", err))?;
    Ok(0)
}

/// The outbox the file holds, and what is wrong with it; a file that is
/// not there is an empty outbox.
fn load_outbox(dir: &Path) -> (Outbox, Option<String>) {
    match fs::read_to_string(dir.join(state::OUTBOX_FILE)) {
        Ok(text) => Outbox::from_text(&text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => (Outbox::default(), None),
        Err(err) => (
            Outbox::default(),
            Some(format!(
                "{}: {}",
                dir.join(state::OUTBOX_FILE).display(),
                util::strip_os_error(&err)
            )),
        ),
    }
}

/// Has SIGTERM and SIGHUP set their flags, and gives what they wake the
/// wait for a connection through.
fn install_signals() -> io::Result<Wake> {
    // A client that goes away must not end alertd: the write to it fails
    // instead.
    let _ = signal::ignore(libc::SIGPIPE);
    let wake = Wake::on_each(&[&STOP, &RELOAD])?;
    for (number, caught) in [(libc::SIGTERM, &STOP), (libc::SIGHUP, &RELOAD)] {
        let _ = signal::catch(number, caught, 0);
    }
    Ok(wake)
}

/// The socket, open to every program: alertd checks who asks, and the
/// 16-connection limit and the 5-second read keep one that is not root
/// from holding it.
fn listen() -> Result<UnixListener, Fail> {
    use std::os::unix::fs::PermissionsExt;
    let dir = Path::new(SOCKET).parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(dir).map_err(|err| util::failed(&dir.display(), err))?;
    let _ = fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET).map_err(|err| util::failed(&SOCKET, err))?;
    let open = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .map_err(|err| util::failed(&path.display(), err))
    };
    open(dir, 0o755)?;
    open(Path::new(SOCKET), 0o666)?;
    listener.set_nonblocking(true).map_err(|err| util::failed(&SOCKET, err))?;
    Ok(listener)
}

/// The thread that sends what is due, when it is due, and the thread
/// that watches Spark. Both end with the process.
fn start_threads(alertd: &Arc<Alertd>) {
    let sender = Arc::clone(alertd);
    thread::spawn(move || sender.send_when_due());
    let watcher = Arc::clone(alertd);
    thread::spawn(move || watch_services(&watcher));
}

/// Asks Spark what its services do every few seconds and sets the
/// `spark` source's alerts to those that are wrong.
fn watch_services(alertd: &Alertd) {
    let mut watch = services::Watch::default();
    let mut failing = false;
    while !STOP.is_set() {
        let shown = crate::power::request("show")
            .map_err(|why| why.message)
            .and_then(|answer| spark_api::show::parse(&answer));
        match shown {
            Ok(show) => {
                failing = false;
                let alerts = watch.observe(&show);
                if let Err(why) = alertd.set(services::SOURCE, alerts) {
                    log(4, &format!("cannot raise the alerts for services: {why}"));
                }
            }
            // Said once for as long as it keeps failing; what is raised
            // stays.
            Err(why) if !failing => {
                failing = true;
                log(4, &format!("cannot read Spark's services: {why}"));
            }
            Err(_) => {}
        }
        thread::sleep(Duration::from_secs(services::EVERY_SECONDS));
    }
}

/// Accepts connections until SIGTERM, and reads alerts.toml again on
/// SIGHUP: it waits for a connection or for `wake`, which the signals
/// wake through, for as long as either takes.
fn serve(alertd: &Arc<Alertd>, listener: &UnixListener, wake: &Wake) -> io::Result<()> {
    while !STOP.is_set() {
        if RELOAD.take() {
            alertd.reload();
        }
        let mut fds =
            [PollFd::new(listener.as_fd(), libc::POLLIN), PollFd::new(wake.fd(), libc::POLLIN)];
        let polled = poll::poll(&mut fds, None);
        wake.after(&polled, fds[1].revents());
        if let Err(err) = polled {
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        while let Ok((stream, _)) = listener.accept() {
            socket::accept(alertd, stream);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, sync_channel};

    use crate::alerts::protocol::State as Kind;
    use settings::{Channel as Configured, Filter, Kind as HookKind, Target, Webhook};

    /// A folder of a test's own, which is removed when the test is done.
    pub(super) struct Dir(PathBuf);

    impl std::ops::Deref for Dir {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("alertd-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Dir(dir)
    }

    /// An alertd with the channels `channels`, saving in a folder of its
    /// own, and the receiver of what it tells the screen.
    pub(super) fn fixture(
        name: &str,
        channels: Vec<Configured>,
    ) -> (Arc<Alertd>, Receiver<Tell>, Dir) {
        let dir = scratch(name);
        let (tx, rx) = sync_channel(16);
        let core = Core {
            state: State::default(),
            outbox: Outbox::default(),
            settings: Settings { channels, ..Settings::default() },
            subscriptions: Vec::new(),
        };
        (Arc::new(Alertd::new(&dir, core, "server".into(), tx)), rx, dir)
    }

    pub(super) fn warning(key: &str) -> Alert {
        Alert {
            key: key.into(),
            severity: Severity::Warning,
            title: format!("{key} title"),
            detail: String::new(),
            about: None,
        }
    }

    pub(super) fn json_channel(port: u16) -> Configured {
        Configured {
            name: "json (127.0.0.1)".into(),
            filter: Filter::new(Severity::Warning, true),
            target: Target::Webhook(Webhook {
                kind: HookKind::Json,
                url: format!("http://127.0.0.1:{port}/alerts"),
                token: None,
                room: None,
                place: 1,
            }),
        }
    }

    pub(super) fn browser(name: &str) -> Subscribe {
        Subscribe {
            name: name.into(),
            endpoint: format!("https://fcm.googleapis.com/fcm/send/{name}"),
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"
                .into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
            by: 1000,
            ..Subscribe::default()
        }
    }

    fn waiting(alertd: &Alertd) -> Vec<(String, usize)> {
        alertd.status().into_iter().map(|channel| (channel.channel, channel.waiting)).collect()
    }

    #[test]
    fn a_browser_gets_the_changes_and_one_that_ends_is_taken_away_and_told_to_the_others() {
        let (alertd, _screen, dir) = fixture("push", vec![json_channel(1)]);
        push::start(&dir);
        let id = alertd.push_add(browser("Phone")).unwrap();
        assert_eq!(push::load(&dir).0.len(), 1);
        alertd.raise("backup", warning("backup-late")).unwrap();
        assert_eq!(
            waiting(&alertd),
            [("json (127.0.0.1)".to_string(), 1), ("push to Phone".to_string(), 1)]
        );
        alertd.push_ended(std::slice::from_ref(&id));
        assert_eq!(push::load(&dir), (Vec::new(), None));
        // Its message is dropped with it; the others are told it ended,
        // in the message that gathers the changes of these 30 seconds.
        assert_eq!(waiting(&alertd), [("json (127.0.0.1)".to_string(), 1)]);
        let told = alertd.history(1).pop().unwrap();
        assert_eq!(
            (told.source.as_str(), told.state, told.alert.key, told.alert.title.as_str()),
            ("alertd", Kind::Event, format!("push-ended:{id}"), "Phone no longer gets alerts")
        );
    }

    #[test]
    fn two_browsers_of_one_name_are_two_channels_and_a_reload_keeps_them() {
        let (alertd, _screen, dir) = fixture("push-names", Vec::new());
        push::start(&dir);
        alertd.push_add(browser("Phone")).unwrap();
        let other = Subscribe { endpoint: "https://push.example.net/x".into(), ..browser("Phone") };
        alertd.push_add(other).unwrap();
        let names: Vec<String> = waiting(&alertd).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["push to Phone", "push to Phone 2"]);
        // alerts.toml read again (there is none here) keeps the browsers.
        alertd.reload();
        assert_eq!(waiting(&alertd).len(), 2);
    }

    /// Which channel's message holds which alerts, as the outbox says it.
    fn queued(dir: &Path) -> Vec<(String, Vec<String>)> {
        let text = fs::read_to_string(dir.join(state::OUTBOX_FILE)).unwrap_or_else(|_| "[]".into());
        let messages: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        messages
            .iter()
            .map(|message| {
                let keys = message["changes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|change| change["alert"]["key"].as_str().unwrap().to_string())
                    .collect();
                (message["channel"].as_str().unwrap().to_string(), keys)
            })
            .collect()
    }

    fn about(key: &str, about: Option<&str>) -> Alert {
        Alert { about: about.map(str::to_string), ..warning(key) }
    }

    #[test]
    fn a_channel_is_queued_the_alerts_of_the_kinds_it_is_told_of_and_those_of_none() {
        use crate::alerts::protocol::{About, Kinds};
        let told = |name: &str, kinds: &[About]| {
            let mut channel = json_channel(1);
            channel.name = name.into();
            channel.filter.about = Kinds::of(kinds);
            channel
        };
        let channels = vec![
            told("data", &[About::Data]),
            told("hardware", &[About::Hardware]),
            json_channel(1),
        ];
        let (alertd, _screen, dir) = fixture("kinds", channels);
        alertd.raise("backup", about("backup-late", Some("data"))).unwrap();
        alertd.raise("metricsd", about("temp:cpu", Some("hardware"))).unwrap();
        alertd.raise("updated", about("update-not-verified", None)).unwrap();
        alertd.raise("colours", about("colour", Some("colour"))).unwrap();
        let queue = queued(&dir);
        let keys = |channel: &str| -> Vec<&str> {
            queue
                .iter()
                .filter(|(name, _)| name == channel)
                .flat_map(|(_, keys)| keys.iter().map(String::as_str))
                .collect()
        };
        // An alert about none, and one about a word that is no kind, go to
        // every channel.
        assert_eq!(keys("data"), ["backup-late", "update-not-verified", "colour"]);
        assert_eq!(keys("hardware"), ["temp:cpu", "update-not-verified", "colour"]);
        assert_eq!(keys("json (127.0.0.1)").len(), 4);
    }

    #[test]
    fn a_word_that_is_no_kind_is_said_once_for_each_source_and_never_dropped() {
        let (alertd, _screen, _dir) = fixture("kinds-said", vec![json_channel(1)]);
        let change = |source: &str, word: Option<&str>| Change {
            at: 0,
            source: source.into(),
            state: Kind::Raised,
            alert: about("k", word),
        };
        let said = alertd.unknown_kind_lines(&[
            change("backup", Some("colour")),
            change("backup", Some("colour")),
            change("backup", Some("data")),
            change("backup", None),
            change("metricsd", Some("colour")),
            change("backup", Some("shape")),
        ]);
        assert_eq!(
            said,
            [
                "alerts from backup name a kind alertd does not know, colour: sent to every channel",
                "alerts from metricsd name a kind alertd does not know, colour: sent to every channel",
                "alerts from backup name a kind alertd does not know, shape: sent to every channel",
            ]
        );
        // Said once: the same again is said no more.
        assert!(alertd.unknown_kind_lines(&[change("backup", Some("colour"))]).is_empty());
        // It is sent, all the same.
        alertd.raise("backup", about("k2", Some("colour"))).unwrap();
        assert_eq!(alertd.status()[0].waiting, 1);
    }

    #[test]
    fn a_browsers_kinds_are_kept_changed_and_read_back_as_its_filter() {
        use crate::alerts::protocol::{About, Kinds};
        let (alertd, _screen, dir) = fixture("push-about", Vec::new());
        push::start(&dir);
        let words =
            |words: &[&str]| Some(words.iter().map(ToString::to_string).collect::<Vec<_>>());
        let told = Subscribe { about: words(&["hardware"]), ..browser("Phone") };
        let id = alertd.push_add(told).unwrap();
        let filter = |alertd: &Alertd| alertd.lock().settings.channels[0].filter.about;
        assert_eq!(filter(&alertd), Kinds::of(&[About::Hardware]));
        assert_eq!(alertd.push_list()[0].about, words(&["hardware"]));
        // Another set of kinds, kept in the order of the words, and the file.
        alertd.push_about(&id, words(&["stopped", "data"]).as_deref()).unwrap();
        assert_eq!(filter(&alertd), Kinds::of(&[About::Data, About::Stopped]));
        assert_eq!(push::load(&dir).0[0].about, words(&["data", "stopped"]));
        // All three, an empty list and none are every kind: no key kept.
        for every in [words(&["data", "stopped", "hardware"]), words(&[]), None] {
            alertd.push_about(&id, every.as_deref()).unwrap();
            assert_eq!(filter(&alertd), Kinds::ALL);
            assert_eq!(push::load(&dir).0[0].about, None);
        }
        // A word that is no kind, and a browser there is not, change nothing.
        let refused = alertd.push_about(&id, words(&["data", "colour"]).as_deref()).unwrap_err();
        assert!(refused.contains("about names colour, which is no kind of alert"), "{refused}");
        assert_eq!(push::load(&dir).0[0].about, None);
        let missing = alertd.push_about("0000000000000000", None).unwrap_err();
        assert!(missing.contains("no browser gets alerts as 0000000000000000"), "{missing}");
    }

    #[test]
    fn a_change_is_saved_queued_for_the_channels_and_told_to_the_screen() {
        let (alertd, screen, dir) = fixture("change", vec![json_channel(1)]);
        alertd.raise("backup", warning("backup-late")).unwrap();
        let tell = screen.try_recv().unwrap();
        assert_eq!(tell.changes.len(), 1);
        assert_eq!(tell.active.len(), 1);
        assert_eq!(alertd.status()[0].waiting, 1);
        let (loaded, problems) = State::load(&dir);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(loaded.active().len(), 1);
        assert!(dir.join(state::OUTBOX_FILE).exists());
    }

    #[test]
    fn a_second_raise_of_the_same_alert_tells_and_queues_nothing() {
        let (alertd, screen, _dir) = fixture("again", vec![json_channel(1)]);
        alertd.raise("backup", warning("backup-late")).unwrap();
        screen.try_recv().unwrap();
        alertd.raise("backup", warning("backup-late")).unwrap();
        assert!(screen.try_recv().is_err());
        assert_eq!(alertd.status()[0].waiting, 1);
        assert_eq!(alertd.history(10).len(), 1);
    }

    #[test]
    fn an_event_its_sender_showed_goes_to_the_channels_without_a_notification() {
        let (alertd, screen, _dir) = fixture("shown", vec![json_channel(1)]);
        alertd.event("sysupdate", warning("update-fell-back"), true).unwrap();
        assert!(screen.try_recv().unwrap().changes.is_empty());
        assert_eq!(alertd.status()[0].waiting, 1);
        assert_eq!(alertd.history(10).len(), 1);
        // One its sender did not show is told as any change is.
        alertd.event("dumps", warning("kernel-panic"), false).unwrap();
        assert_eq!(screen.try_recv().unwrap().changes.len(), 1);
        assert_eq!(alertd.history(10).len(), 2);
    }

    #[test]
    fn a_clear_is_told_and_the_alert_is_no_longer_active() {
        let (alertd, screen, _dir) = fixture("clear", Vec::new());
        alertd.raise("backup", warning("k")).unwrap();
        alertd.clear("backup", "k").unwrap();
        screen.try_recv().unwrap();
        let cleared = screen.try_recv().unwrap();
        assert_eq!((cleared.changes[0].state, cleared.active.len()), (Kind::Cleared, 0));
        assert!(alertd.active().is_empty());
        // Clearing what is not active is told to no one.
        alertd.clear("backup", "k").unwrap();
        assert!(screen.try_recv().is_err());
    }

    #[test]
    fn a_refused_change_saves_and_tells_nothing() {
        let (alertd, screen, _dir) = fixture("refused", Vec::new());
        for n in 0..state::SOURCE_MAX {
            alertd.raise("loop", warning(&format!("k{n}"))).unwrap();
            screen.try_recv().unwrap();
        }
        assert!(alertd.raise("loop", warning("one-too-many")).is_err());
        assert!(screen.try_recv().is_err());
        assert!(alertd.raise("other", warning("fine")).is_ok());
    }

    #[test]
    fn a_message_is_sent_when_it_is_due_and_not_sent_again_once_it_went() {
        let (port, server) = crate::alertd::webhook::tests::server("200 OK", "");
        let (alertd, _screen, dir) = fixture("send", vec![json_channel(port)]);
        alertd.raise("backup", warning("backup-late")).unwrap();
        assert!(alertd.send_due(now()).is_empty(), "not before 30 seconds");
        let sending = alertd.send_due(now() + deliver::BATCH_WAIT);
        assert_eq!(sending.len(), 1);
        for handle in sending {
            handle.join().unwrap();
        }
        let got = server.join().unwrap();
        assert!(got.body.contains(r#""key":"backup-late""#), "{}", got.body);
        assert_eq!(alertd.status()[0].waiting, 0);
        assert!(alertd.status()[0].last_ok.is_some());
        assert!(alertd.send_due(now() + 3600).is_empty());
        // What is left on the disk is an empty outbox.
        let text = fs::read_to_string(dir.join(state::OUTBOX_FILE)).unwrap();
        assert_eq!(text, "[]");
    }

    #[test]
    fn a_message_that_fails_stays_in_the_outbox_on_disk_for_the_next_start() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dead = listener.local_addr().unwrap().port();
        drop(listener);
        let (alertd, _screen, dir) = fixture("fail", vec![json_channel(dead)]);
        alertd.raise("backup", warning("backup-late")).unwrap();
        for handle in alertd.send_due(now() + deliver::BATCH_WAIT) {
            handle.join().unwrap();
        }
        let status = alertd.status();
        assert_eq!(status[0].waiting, 1);
        assert_eq!(
            status[0].last_error.as_ref().unwrap().1,
            "cannot reach 127.0.0.1: Connection refused"
        );
        let (restarted, problem) = load_outbox(&dir);
        assert_eq!(problem, None);
        assert_eq!(restarted.status(&[json_channel(dead)])[0].waiting, 1);
    }

    #[test]
    fn a_test_goes_to_the_channels_at_once_and_is_not_queued() {
        let (port, server) = crate::alertd::webhook::tests::server("200 OK", "");
        let (alertd, screen, _dir) = fixture("test", vec![json_channel(port)]);
        let answers = alertd.test("alerts");
        assert_eq!(answers.len(), 1);
        assert!(answers[0].ok, "{answers:?}");
        let got = server.join().unwrap();
        assert!(got.body.contains(r#""state":"test""#), "{}", got.body);
        assert_eq!(alertd.status()[0].waiting, 0);
        assert_eq!(screen.try_recv().unwrap().changes[0].state, Kind::Test);
        assert!(alertd.active().is_empty());
        assert_eq!(alertd.history(5)[0].state, Kind::Test);
    }

    #[test]
    fn a_restart_keeps_the_active_alerts_and_a_producers_next_set_clears_what_went() {
        let (alertd, screen, dir) = fixture("restart", Vec::new());
        alertd.set("diskhealth", vec![warning("smart:a"), warning("smart:b")]).unwrap();
        screen.try_recv().unwrap();
        let (state, problems) = State::load(&dir);
        assert_eq!(problems, Vec::<String>::new());
        let (tx, rx) = sync_channel(16);
        let core = Core {
            state,
            outbox: Outbox::default(),
            settings: Settings::default(),
            subscriptions: Vec::new(),
        };
        let restarted = Alertd::new(&dir, core, "server".into(), tx);
        assert_eq!(restarted.active().len(), 2);
        restarted.set("diskhealth", vec![warning("smart:a"), warning("smart:b")]).unwrap();
        assert!(rx.try_recv().is_err(), "nothing is told twice");
        restarted.set("diskhealth", vec![warning("smart:a")]).unwrap();
        assert_eq!(rx.try_recv().unwrap().changes[0].state, Kind::Cleared);
    }
}
