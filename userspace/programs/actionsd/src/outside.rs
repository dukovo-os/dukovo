// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The world around the [`Broker`]: its clients, the apps, bundled(8), the
//! desktop, the clocks and the processes, in one loop on one thread.
//!
//! Each turn waits until a connection has something or a time comes, reads
//! what there is, tells the broker of it one thing at a time, and does what
//! the broker wants done before it hears the next. Only the start waits for
//! an answer, the desktop's; from then on nothing here waits for anyone.
//!
//! What cannot be done is told to the broker as what came of it: a card
//! that was not shown goes unanswered, and a client whose connection fails
//! has left. The service itself ends when the desktop does, or when it
//! loses bundled(8). It keeps what the person decided as it goes, so
//! windowd(1) starts it again for the next client.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::convert::Infallible;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, SystemTime};

use sysapi::lineage::{self, FileId, Lineage};
use sysapi::poll::{PollFd, poll};

use crate::broker::{Broker, Heard};
use crate::catalog::{Catalog, ReadFile, Source};
use crate::desktop::{Desktop, NOT_SHOWN};
use crate::links::Gone;
use crate::links::app::App;
use crate::links::bundled::{self, Ask, Bundled, FromBundled, Listed, Unreached};
use crate::links::client::{Client, Said};
use crate::naming::Run;
use crate::now::Now;
use crate::report::report;
use crate::state::{Conn, Does, Link};

/// How long the last words for a client that is let go wait for it to read
/// them.
const LAST_WORDS: Duration = Duration::from_secs(10);

/// How often the processes that clients end with are looked at.
const LOOKS_EVERY: Duration = Duration::from_hours(1);

/// How often those are that a client with an open connection ends with:
/// what the person allowed it is to end soon after it, though another
/// process may hold the connection. There are no more than connections.
const LOOKS_AT_OPEN_EVERY: Duration = Duration::from_secs(5);

/// How long after a connection ended they are looked at too: its process
/// ends a moment after it.
const LOOKS_AFTER: Duration = Duration::from_secs(1);

/// How long nobody is let in after a connection could not be, as when the
/// process has no descriptor left.
const RESTS_FOR: Duration = Duration::from_secs(1);

/// Why a run is not asked about while bundled(8) is asked too much else.
const NO_ROOM: &str = "too much is asked of bundled at once: run it again";

/// What the service was started with.
#[derive(Debug)]
pub struct Given {
    /// The socket clients connect to.
    pub clients: UnixListener,
    /// The connection to bundled(8).
    pub bundled: UnixStream,
    /// The desktop.
    pub desktop: Desktop,
    /// The person's languages, the most wanted first.
    pub languages: Vec<String>,
}

/// Why the service ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The desktop did, as when the person signs out.
    Desktop,
    /// It cannot go on, for this reason.
    Failed(String),
}

impl From<String> for Stopped {
    fn from(why: String) -> Stopped {
        Stopped::Failed(why)
    }
}

/// A client's connection.
#[derive(Debug)]
struct Talk {
    client: Client<UnixStream>,
    /// Until when it stays, if it only waits to be written its last words.
    ends: Option<Duration>,
}

/// The service, with the world around it.
pub struct Outside {
    broker: Broker,
    listener: UnixListener,
    bundled: Bundled,
    desktop: Desktop,
    languages: Vec<String>,
    clients: BTreeMap<Conn, Talk>,
    apps: BTreeMap<Link, App<UnixStream>>,
    /// The number given last, to a connection of either kind.
    last: u64,
    /// What the broker is still to hear.
    heard: VecDeque<Heard>,
    /// The processes whose end the broker is to hear of.
    watched: BTreeSet<u64>,
    /// When they are looked at next.
    looks: Duration,
    /// When those of clients with an open connection are.
    looks_at_open: Duration,
    /// Until when nobody is let in.
    rests: Duration,
    kernel: Kernel,
}

/// What the kernel says of processes, which a test says for processes it
/// made up.
#[derive(Clone, Copy, Debug)]
pub struct Kernel {
    /// Who connected to a socket whose lineages are kept.
    pub lineage: fn(&UnixStream) -> io::Result<Lineage>,
    /// The process at the other end of a connection.
    pub peer: fn(&UnixStream) -> io::Result<u64>,
    /// Whether a process ended.
    pub has_ended: fn(u64) -> bool,
}

impl Kernel {
    /// The kernel this runs on.
    pub const HERE: Kernel = Kernel {
        lineage: |stream| lineage::of(stream),
        peer: |stream| lineage::peer(stream),
        has_ended,
    };
}

/// This moment.
pub fn now() -> Now {
    // A machine whose clock was never set is at the start of 1970.
    let wall = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs();
    Now { tick: Duration::from_nanos(sysapi::time::monotonic_ns()), wall }
}

/// Whether the process `number` ended, by the kernel's `/processes`. One
/// that cannot be read for another reason runs, as far as is known.
fn has_ended(number: u64) -> bool {
    match std::fs::read(format!("/processes/{number}/status")) {
        Ok(status) => status.split(|byte| *byte == b'\n').any(|line| line == b"state: exited"),
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

impl Outside {
    /// The service around `broker`.
    ///
    /// # Errors
    ///
    /// Why it cannot go on.
    pub fn new(broker: Broker, given: Given, kernel: Kernel) -> io::Result<Outside> {
        let Given { clients, bundled, desktop, languages } = given;
        clients.set_nonblocking(true)?;
        bundled.set_nonblocking(true)?;
        let looks = now().tick + LOOKS_EVERY;
        Ok(Outside {
            broker,
            listener: clients,
            bundled: Bundled::new(bundled),
            desktop,
            languages,
            clients: BTreeMap::new(),
            apps: BTreeMap::new(),
            last: 0,
            heard: VecDeque::new(),
            watched: BTreeSet::new(),
            looks,
            looks_at_open: Duration::ZERO,
            rests: Duration::ZERO,
            kernel,
        })
    }

    /// Serves until the desktop or bundled(8) is gone.
    ///
    /// # Errors
    ///
    /// Which of them is, and why.
    pub fn serve(mut self) -> Result<Infallible, Stopped> {
        self.bundled.ask(Ask::Apps).map_err(|gone| lost_bundled(&gone))?;
        loop {
            self.turn().inspect_err(|_| self.broker.ends())?;
        }
    }

    /// Waits until something comes, and takes it in.
    fn turn(&mut self) -> Result<(), Stopped> {
        let ready = self.wait()?;
        if ready.desktop.read {
            let heard = self.desktop.read().map_err(lost_desktop)?;
            if let Some(stream) = self.desktop.handed() {
                self.desktop_came(stream)?;
            }
            self.hear(heard)?;
        }
        if ready.bundled.read {
            for said in self.bundled.read().map_err(|gone| lost_bundled(&gone))? {
                let heard = self.bundled_said(said);
                self.hear([heard])?;
            }
        }
        for (link, _) in ready.apps.into_iter().filter(|(_, ready)| ready.read) {
            self.read_app(link)?;
        }
        for (conn, ready) in ready.clients {
            self.read_client(conn, ready)?;
        }
        if ready.listener {
            self.accept()?;
        }
        self.times()?;
        self.write()
    }

    /// Whom something came from, or who takes more, once anybody does or
    /// the next time comes.
    fn wait(&mut self) -> Result<Ready, Stopped> {
        let now = now().tick;
        // What a client said that it was held before waits for no poll.
        let goes_on = |Talk { client, ends }: &Talk| {
            ends.is_none() && client.has_more() && client.wants_read()
        };
        let until = if self.clients.values().any(goes_on) { now } else { self.next_time() };
        let mut fds = vec![
            PollFd::optional((self.rests <= now).then(|| self.listener.as_fd()), libc::POLLIN),
            PollFd::new(self.bundled.stream().as_fd(), events(true, self.bundled.wants_write())),
            PollFd::new(self.desktop.stream(), events(true, self.desktop.wants_write())),
        ];
        fds.extend(
            self.apps
                .values()
                .map(|app| PollFd::new(app.stream().as_fd(), events(true, app.wants_write()))),
        );
        fds.extend(self.clients.values().map(|Talk { client, .. }| {
            let reads = client.wants_read() && !client.has_more();
            PollFd::new(client.stream().as_fd(), events(reads, client.wants_write()))
        }));
        match poll(&mut fds, Some(until.saturating_sub(now))) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(format!("waiting for clients: {error}").into()),
        }
        let mut came = fds.iter().map(|fd| Came::of(fd.revents()));
        let [listener, bundled, desktop] = [(); 3].map(|()| came.next().unwrap_or_default());
        let apps = self.apps.keys().copied().zip(came.by_ref()).collect();
        let clients = self.clients.iter().zip(came).filter_map(|((conn, talk), mut came)| {
            came.read |= goes_on(talk);
            (came.read || came.over).then_some((*conn, came))
        });
        Ok(Ready { listener: listener.read, bundled, desktop, apps, clients: clients.collect() })
    }

    /// When something is to be done though nothing came.
    fn next_time(&self) -> Duration {
        let ends = self.clients.values().filter_map(|talk| talk.ends);
        let rests = (self.rests > now().tick).then_some(self.rests);
        let is_open = !self.broker.ends_with_clients().is_empty();
        let looks = is_open.then_some(self.looks_at_open);
        ends.chain(rests).chain(looks).fold(self.broker.next_tick().min(self.looks), Duration::min)
    }

    /// Tells the broker all of `heard`, and does what it wants done after
    /// each.
    fn hear(&mut self, heard: impl IntoIterator<Item = Heard>) -> Result<(), Stopped> {
        self.heard.extend(heard);
        while let Some(heard) = self.heard.pop_front() {
            self.broker.hears(heard, now());
            for does in self.broker.does() {
                self.act(does)?;
            }
        }
        Ok(())
    }

    /// Does one thing the broker wants done. What comes of it at once is
    /// heard next.
    fn act(&mut self, does: Does) -> Result<(), Stopped> {
        if self.desktop.does(&does).map_err(lost_desktop)? {
            return Ok(());
        }
        match does {
            Does::Write { conn, line } => {
                if let Some(talk) = self.clients.get_mut(&conn)
                    && talk.client.send(&line).is_err()
                {
                    self.leave(conn);
                }
            }
            Does::Close { conn } => {
                if let Some(talk) = self.clients.get_mut(&conn) {
                    talk.client.hold(true);
                    talk.ends = Some(now().tick + LAST_WORDS);
                }
            }
            Does::Hold { conn, on } => {
                if let Some(talk) = self.clients.get_mut(&conn).filter(|talk| talk.ends.is_none()) {
                    talk.client.hold(on);
                }
            }
            Does::Watch { process } => {
                self.watched.insert(process);
            }
            Does::RunOf { process } => {
                // Each connection waits for one answer at a time, so there
                // is always room. Were there none, the process would be
                // taken for no app's, which gives a client nothing.
                if !self.ask(Ask::RunOf(process))? {
                    self.heard.push_back(Heard::Run { process, run: None });
                }
            }
            Does::Reach { app } => {
                if !self.ask(Ask::Reach(app.clone()))? {
                    let why = "too many apps are being reached".to_owned();
                    let link = Err(Unreached::Gone(why));
                    self.heard.push_back(Heard::Reached { app, link, process: None });
                }
            }
            Does::Asked { run } => {
                if !self.ask(Ask::Asked(run))? {
                    self.heard.push_back(Heard::Asked { run, waits: Err(NO_ROOM.into()) });
                }
            }
            Does::Allow { run } => {
                if !self.ask(Ask::Allow(run))? {
                    self.heard.push_back(Heard::Allowed { run, goes: Err(NO_ROOM.into()) });
                }
            }
            Does::Tell { link, message } => {
                if let Some(app) = self.apps.get_mut(&link)
                    && let Err(gone) = app.send(&message)
                {
                    self.app_left(link, &gone);
                }
            }
            Does::Leave { link } => {
                self.apps.remove(&link);
            }
            Does::Card { card, client, follows, shows } => {
                if let Err(error) = self.desktop.card(card, client, follows, &shows) {
                    report(&format!("a card cannot be shown: {error}"));
                    let answer = NOT_SHOWN;
                    self.heard.push_back(Heard::Answered { card, answer, choice: 0 });
                }
            }
            Does::Loosened { request, client, acts } => {
                if let Err(error) = self.desktop.loosened(request, client, &acts) {
                    report(&format!("the desktop's app cannot do what it would: {error}"));
                    self.heard.push_back(Heard::MayActLoosened { request, serial: None });
                }
            }
            Does::Report { why } => report(&why),
            // The desktop did these.
            Does::Start { .. }
            | Does::Typed { .. }
            | Does::DidPress { .. }
            | Does::AskRule { .. }
            | Does::Withdraw { .. }
            | Does::Client { .. }
            | Does::ClientKey { .. }
            | Does::ClientGone { .. }
            | Does::Acts { .. }
            | Does::Done { .. }
            | Does::Stopped { .. }
            | Does::Left { .. } => {}
        }
        Ok(())
    }

    /// Asks bundled, if there is room for one more question.
    fn ask(&mut self, ask: Ask) -> Result<bool, Stopped> {
        self.bundled.ask(ask).map_err(|gone| lost_bundled(&gone))
    }

    /// The window server handed over `stream`, the connection to the desktop's
    /// own app.
    fn desktop_came(&mut self, stream: UnixStream) -> Result<(), Stopped> {
        if let Err(error) = stream.set_nonblocking(true) {
            report(&format!("the desktop's own app cannot be talked to: {error}"));
            return Ok(());
        }
        let link = Link(self.new_number());
        self.apps.insert(link, App::new(stream));
        self.hear([Heard::DesktopCame { link }])
    }

    /// The connection `conn` is over, which the broker hears.
    fn leave(&mut self, conn: Conn) {
        if self.clients.remove(&conn).is_some() {
            self.looks = self.looks.min(now().tick + LOOKS_AFTER);
            self.heard.push_back(Heard::Left { conn });
        }
    }

    fn app_left(&mut self, link: Link, gone: &Gone) {
        if self.apps.remove(&link).is_some() {
            if *gone != Gone::Ended {
                report(&format!("an app is left: {gone}"));
            }
            self.heard.push_back(Heard::AppGone { link });
        }
    }

    /// Lets everybody in who waits.
    fn accept(&mut self) -> Result<(), Stopped> {
        loop {
            let stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    report(&format!("a client is not let in: {error}"));
                    self.rests = now().tick + RESTS_FOR;
                    return Ok(());
                }
            };
            // The kernel says who it is, or it is nobody.
            let lineage =
                stream.set_nonblocking(true).and_then(|()| (self.kernel.lineage)(&stream));
            match lineage {
                Ok(lineage) => {
                    let conn = Conn(self.new_number());
                    self.clients.insert(conn, Talk { client: Client::new(stream), ends: None });
                    self.hear([Heard::Connected { conn, lineage }])?;
                }
                Err(error) => report(&format!("nobody says who a client is: {error}")),
            }
        }
    }

    fn new_number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Reads from the client `conn`, and tells the broker each thing it
    /// said before the next is looked at, which it may be held before.
    fn read_client(&mut self, conn: Conn, came: Came) -> Result<(), Stopped> {
        let Some(Talk { client, ends }) = self.clients.get_mut(&conn) else { return Ok(()) };
        // Its other end is gone, and nothing more is read of it now.
        let deaf = came.over && !client.wants_read();
        if ends.is_some() || deaf {
            if came.over {
                self.leave(conn);
            }
            return self.hear([]);
        }
        if client.read().is_err() {
            self.leave(conn);
            return self.hear([]);
        }
        while let Some(talk) = self.clients.get_mut(&conn).filter(|talk| talk.ends.is_none()) {
            match talk.client.said() {
                Ok(Some(Said::Greeting(greeting))) => {
                    self.hear([Heard::Greeted { conn, greeting }])?;
                }
                Ok(Some(Said::Line(line))) => self.hear([Heard::Said { conn, line }])?,
                Ok(None) => break,
                Err(_) => {
                    self.leave(conn);
                    self.hear([])?;
                }
            }
        }
        Ok(())
    }

    fn read_app(&mut self, link: Link) -> Result<(), Stopped> {
        let Some(app) = self.apps.get_mut(&link) else { return Ok(()) };
        match app.read() {
            Ok(messages) => self.hear(
                messages.into_iter().map(|message| Heard::App { link, message: Box::new(message) }),
            ),
            Err(gone) => {
                self.app_left(link, &gone);
                self.hear([])
            }
        }
    }

    /// What bundled answered, as the broker hears it.
    fn bundled_said(&mut self, said: FromBundled) -> Heard {
        match said {
            FromBundled::Run { process, run } => {
                let run = run.map(|run| self.run(run));
                Heard::Run { process, run }
            }
            FromBundled::Reached { app, link: Err(why) } => {
                Heard::Reached { app, link: Err(why), process: None }
            }
            FromBundled::Reached { app, link: Ok(stream) } => {
                let process = (self.kernel.peer)(&stream).ok();
                let link = Link(self.new_number());
                self.apps.insert(link, App::new(stream));
                Heard::Reached { app, link: Ok(link), process }
            }
            FromBundled::Asked { run, waits } => Heard::Asked { run, waits },
            FromBundled::Allowed { run, goes } => Heard::Allowed { run, goes },
            FromBundled::Installed(listed) => {
                let sources = listed.into_iter().filter_map(source).collect();
                Heard::Installed(Catalog::read(sources, &self.languages, READ))
            }
        }
    }

    /// The app that runs, with its name and which of its programs are
    /// clients. They are of the version that runs, so one that was updated
    /// since has none until it is started again.
    fn run(&self, run: bundled::Run) -> Run {
        let bundled::Run { app, launched, version } = run;
        let installed = self.broker.catalog().installed(&app);
        let runs = installed.filter(|installed| installed.version == version);
        let files = runs
            .into_iter()
            .flat_map(|app| app.clients.iter().filter_map(|path| file(&app.folder.join(path))));
        Run {
            name: installed.map_or(&app.id, |app| &app.name).clone(),
            launched,
            clients: files.collect(),
            app,
        }
    }

    /// Does what the time has come for.
    fn times(&mut self) -> Result<(), Stopped> {
        let tick = now().tick;
        let looks_at_all = self.looks <= tick;
        if looks_at_all || self.looks_at_open <= tick {
            self.looks_at_open = tick + LOOKS_AT_OPEN_EVERY;
            let open = self.broker.ends_with_clients();
            if looks_at_all {
                self.looks = tick + LOOKS_EVERY;
            }
            let has_ended =
                |one: &u64| (looks_at_all || open.contains(one)) && (self.kernel.has_ended)(*one);
            let ended: Vec<u64> = self.watched.extract_if(.., has_ended).collect();
            self.hear(ended.into_iter().map(|process| Heard::Ended { process }))?;
        }
        let late = |talk: &Talk| talk.ends.is_some_and(|ends| ends <= tick);
        let late: Vec<Conn> =
            self.clients.iter().filter(|(_, talk)| late(talk)).map(|(conn, _)| *conn).collect();
        for conn in late {
            self.leave(conn);
        }
        let ticked = (self.broker.next_tick() <= tick).then_some(Heard::Ticked);
        self.hear(ticked)
    }

    /// Writes to everybody what they take now. A client that took all that
    /// waited for it may be given more at once, so each is written to until
    /// nothing more goes.
    fn write(&mut self) -> Result<(), Stopped> {
        for link in self.apps.keys().copied().collect::<Vec<_>>() {
            let Some(app) = self.apps.get_mut(&link).filter(|app| app.wants_write()) else {
                continue;
            };
            if let Err(gone) = app.write() {
                self.app_left(link, &gone);
            } else if !app.wants_write() {
                self.heard.push_back(Heard::AppTook { link });
            }
        }
        for conn in self.clients.keys().copied().collect::<Vec<_>>() {
            self.write_client(conn)?;
        }
        self.hear([])?;
        self.bundled.write().map_err(|gone| lost_bundled(&gone))?;
        self.desktop.write().map_err(lost_desktop)
    }

    fn write_client(&mut self, conn: Conn) -> Result<(), Stopped> {
        while let Some(talk) = self.clients.get_mut(&conn).filter(|talk| talk.client.wants_write())
        {
            if talk.client.write().is_err() {
                self.leave(conn);
            } else if talk.client.wants_write() {
                break;
            } else if talk.ends.is_none() {
                self.hear([Heard::Written { conn }])?;
            }
        }
        if self
            .clients
            .get(&conn)
            .is_some_and(|talk| talk.ends.is_some() && !talk.client.wants_write())
        {
            self.leave(conn);
        }
        Ok(())
    }
}

/// Reads files of apps' folders.
const READ: &ReadFile<'static> = &crate::catalog::read_file;

/// What the descriptors had.
#[derive(Debug)]
struct Ready {
    listener: bool,
    bundled: Came,
    desktop: Came,
    apps: Vec<(Link, Came)>,
    clients: Vec<(Conn, Came)>,
}

/// What one descriptor had.
#[derive(Clone, Copy, Debug, Default)]
struct Came {
    /// Something to read, its end too.
    read: bool,
    /// The other side is gone, or the connection failed.
    over: bool,
}

impl Came {
    fn of(revents: i16) -> Came {
        let over = revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0;
        Came { read: over || revents & libc::POLLIN != 0, over }
    }
}

fn events(reads: bool, writes: bool) -> i16 {
    let reads = if reads { libc::POLLIN } else { 0 };
    reads | if writes { libc::POLLOUT } else { 0 }
}

/// Why the service ends without `who`.
fn lost_bundled(gone: &Gone) -> Stopped {
    Stopped::Failed(format!("bundled is gone: {gone}"))
}

fn lost_desktop(gone: Gone) -> Stopped {
    match gone {
        Gone::Ended => Stopped::Desktop,
        gone => Stopped::Failed(format!("the desktop is gone: {gone}")),
    }
}

/// The app `listed`, for the catalog to read. None for a folder whose path
/// is no text, which no bundle has.
fn source(listed: Listed) -> Option<Source> {
    let Listed { key, version, from, folder } = listed;
    let folder = folder.into_os_string().into_string().ok()?;
    Some(Source { id: key.id, version, key: key.key, from, folder })
}

fn file(path: &Path) -> Option<FileId> {
    std::fs::metadata(path).ok().map(|metadata| FileId::of(&metadata))
}

#[cfg(test)]
mod tests;
