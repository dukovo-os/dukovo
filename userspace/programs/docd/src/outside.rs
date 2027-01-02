// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The world around the [`Service`]: the programs that ask, the processes
//! that do the work, authd(8), and the disk.
//!
//! One thread tells the service what comes and does what it wants done; it
//! waits for nothing else. What may take its time has a thread of its own
//! and sends what comes of it: each connection two, one that reads and one
//! that writes, and each job likewise. A drive or a computer that does not
//! answer holds up only those who asked for it.
//!
//! The thread at the socket for apps asks which app connected before it
//! passes a connection on, so the service hears of none that it cannot tell
//! apart ([`crate::who`]).

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use file_inside::Workers;
use file_job::files::{Files, reach};
use file_job::system::System;
use file_job::why::why;
use file_work::allow::{self, Refused, Running, Socket, Told};
use file_work::apps;
use file_work::ask::{Answer, Answered, Ask, Asked, Hello, VERSION};
use file_work::plan::{Moment, Person, Seen, Word};
use file_work::served::Folder;
use file_work::wire::Reader;
use file_work::{join, split};
use serde::Deserialize;
use settings_file::{desktop, files};
use sysapi::poll::{PollFd, poll};
use sysapi::{lineage, net};

use crate::authd::{AsRoot, Authd, Line};
use crate::bundled::Bundled;
use crate::checks::Checks;
use crate::desk::Conn;
use crate::documents::{COPIES, Common, RUNS, remove_copies, remove_copy, tidy};
use crate::drafts::Drafts;
use crate::finder::{self, Starts, findd};
use crate::handing::Handing;
use crate::hands::Hands;
use crate::jobs::Order;
use crate::kept::{Changed, Kept, Wrote};
use crate::looks::{self, Looks};
use crate::outbox::Outbox;
use crate::process::{Process, Processes, Start, attend, file_job, thread};
use crate::recent::Recents;
use crate::records::{Loaded, Note, Record, Records};
use crate::report::report;
use crate::saving::Saves;
use crate::service::{Before, Does, Heard, Now, Service};
use crate::sharing::{self, Touched};
use crate::tasks::{Came, Request};
use crate::trash::Trash;
use crate::versions::{self, Versions};
use crate::watches::{Followed, Watches};
use crate::who::{App, Who};

/// Where docd keeps what it writes down, in the person's home.
const STATE: &str = ".local/state/files";
/// What timed(8) says of the clock.
const CLOCK: &str = "/system/live/timed/status";
/// How many connections the programs outside a sandbox have at the most, and
/// how many all apps have. Neither can take what the other needs.
const CONNS_MAX: usize = 256;
/// How many connections one app has at the most.
const APP_CONNS_MAX: usize = 16;
/// How many events wait at the most before those who send them do.
const EVENTS_MAX: usize = 64;
/// How long the last answers wait for a program that is let go.
const LAST_WORDS: Duration = Duration::from_secs(10);
/// How long after the start the Trash is looked through for what is old,
/// when the person is at work and the clock is set.
const FIRST_LOOK: Duration = Duration::from_mins(5);
/// How often it is.
const LOOKS_EVERY: Duration = Duration::from_hours(24);
/// How long docd stays at the end for versions that follow their files. Those
/// of a file on the same drive find it again if it was not enough.
const FOLLOWS_WITHIN: Duration = Duration::from_secs(4);
/// How long authd has to come back before it is asked again.
const ASKS_EVERY: Duration = Duration::from_secs(1);
/// How much later a file may have been changed that is taken for the same:
/// FAT counts two seconds for one.
const SAME_TIME: i64 = 2;

/// What the service is started with.
pub struct Given {
    /// Whose files it serves.
    pub person: Person,
    /// Its folder for what it keeps.
    pub state: PathBuf,
    /// Where the Trash is listed from.
    pub trash: Trash,
    /// Where authd answers.
    pub authd: Authd,
    /// Starts a process for a job.
    pub start: Box<Start>,
    /// What is inside files.
    pub looks: Looks,
    /// Who is at the other end of a connection: the number of the process
    /// and of its account.
    pub peer: fn(&UnixStream) -> io::Result<(u32, u32)>,
    /// How apps are told apart.
    pub apps: Apps,
    /// Who knows the apps, and what each opens.
    pub bundled: Arc<Bundled>,
    /// The system's settings of the desktop and the person's own.
    pub desktop: (PathBuf, PathBuf),
    /// Starts the process that finds files.
    pub finds: Starts,
    /// The earlier versions of the person's files.
    pub versions: Versions,
}

/// Finds out which app is at the other end of a connection.
pub type Name = dyn Fn(&UnixStream) -> io::Result<Option<App>> + Send + Sync;

/// How the apps that connect are told apart.
pub struct Apps {
    /// Has the kernel keep, from now on, which processes are above the one
    /// that connects to this socket.
    pub keep: fn(&UnixListener) -> io::Result<()>,
    /// Which app is at the other end of a connection, if that can be told.
    pub name: Box<Name>,
}

impl Given {
    /// What docd has that serves the files of `person`, whom it runs as,
    /// with authd at `authd`.
    #[must_use]
    pub fn of(person: Person, authd: &Path) -> Given {
        let home = Path::new(&person.home);
        let state = home.join(STATE);
        let trash = Trash {
            person: person.clone(),
            known: state.join("trash.json"),
            settings: (files::SYSTEM.into(), home.join(files::PERSONAL)),
            clock: CLOCK.into(),
            turn: Arc::default(),
        };
        let desktop = (desktop::SYSTEM.into(), home.join(desktop::PERSONAL));
        let pictures = looks::kept::Kept::new(looks::kept::folder(person.uid));
        let phones = Folder::Phones.socket(person.uid).into();
        let insides = Looks::new(Workers::new(), pictures, trash.settings.clone(), phones);
        let versions = Versions::new(versions::Given::of(
            // The paths of its files have no link on the way.
            Person { home: real(&person.home), ..person.clone() },
            &state,
            CLOCK.into(),
            || now().wall,
        ));
        let authd = Authd::at(authd);
        let bundled = Arc::new(Bundled::of(authd.clone()));
        let knows = bundled.clone();
        let name = move |stream: &UnixStream| {
            let lineage = lineage::of(stream)?;
            let numbers: Vec<u64> = lineage.processes.iter().map(|one| one.number).collect();
            knows.app_of(&numbers)
        };
        Given {
            person,
            state,
            trash,
            authd,
            start: Box::new(file_job),
            looks: insides,
            peer: |stream| {
                let process = u32::try_from(lineage::peer(stream)?).unwrap_or_default();
                Ok((process, net::peer_user(stream)?))
            },
            apps: Apps { keep: lineage::keep, name: Box::new(name) },
            bundled,
            desktop,
            finds: findd,
            versions,
        }
    }
}

/// What comes to the one thread.
enum Event {
    Heard(Heard),
    /// A program said a line, with these descriptors beside it.
    Said {
        conn: Conn,
        asked: Asked,
        beside: Vec<OwnedFd>,
    },
    /// The sockets to serve from now on.
    Serves(Vec<(Socket, UnixListener)>),
    /// A program connected; an app with which one it is.
    Connected(UnixStream, Option<Who>),
    /// An administrator was asked, by the prompt of this number.
    Allowed {
        job: u64,
        prompt: u64,
        allowed: Result<AsRoot, Refused>,
    },
}

/// A program's connection.
struct Program {
    who: Who,
    stream: UnixStream,
    outbox: Arc<Outbox>,
    /// When it is over though not all was read.
    ends: Option<Duration>,
}

/// What is written down.
enum Writes {
    Begin { job: u64, record: Box<Record>, order: Arc<Order> },
    Add { job: u64, note: Note },
    Forget { job: u64 },
    Load { job: u64 },
}

/// The thread that writes down what the apps have, until it is told that docd
/// ends.
type Keeper = (Sender<Changed>, JoinHandle<()>);

/// The service, with the world around it.
pub struct Outside {
    service: Service,
    person: Person,
    trash: Arc<Trash>,
    authd: Authd,
    peer: fn(&UnixStream) -> io::Result<(u32, u32)>,
    apps: Arc<Apps>,
    handing: Handing,
    keeper: Keeper,
    /// The descriptors that came with the line that the service hears now.
    beside: Vec<OwnedFd>,
    finds: Starts,
    events: Receiver<Event>,
    /// For the threads.
    to: SyncSender<Event>,
    /// What the service is still to hear.
    heard: VecDeque<Heard>,
    programs: BTreeMap<Conn, Program>,
    /// Those that say nothing more, whose last answers are being written.
    leaving: Vec<Program>,
    /// The number given last, to a connection or a prompt.
    last: u64,
    /// The sockets that are served, each by the end of a pair that ends the
    /// thread at it.
    serves: Vec<UnixStream>,
    processes: Arc<Processes>,
    insides: Looks,
    /// The files that apps follow.
    watches: Watches,
    /// Where the words of the jobs go that run.
    words: BTreeMap<u64, Sender<Word>>,
    /// The prompts that are open, by their jobs: their numbers, and the
    /// connections that end them.
    prompts: BTreeMap<u64, (u64, UnixStream)>,
    writes: Sender<Writes>,
    writer: JoinHandle<()>,
    running: Sender<Option<Running>>,
    /// Where it goes what can have changed which folders are shared.
    shared: Sender<Touched>,
    /// When the Trash is looked through next.
    looks: Duration,
}

/// This moment.
#[must_use]
pub fn now() -> Now {
    // A machine whose clock was never set is at the start of 1970.
    let wall = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default();
    let seconds = i64::try_from(wall.as_secs()).unwrap_or(i64::MAX);
    Now {
        tick: Duration::from_nanos(sysapi::time::monotonic_ns()),
        wall: Moment(seconds, wall.subsec_nanos()),
    }
}

impl Outside {
    /// The service as `given`, with the jobs it finds cut off.
    ///
    /// # Errors
    ///
    /// Why it cannot go on.
    pub fn new(given: Given) -> io::Result<Outside> {
        let Given {
            person,
            state,
            trash,
            authd,
            start,
            looks: insides,
            peer,
            apps,
            bundled,
            desktop,
            finds,
            versions,
        } = given;
        let (to, events) = mpsc::sync_channel(EVENTS_MAX);
        let (records, before) = match opened(&state.join("jobs")) {
            Ok((records, before)) => (Some(records), before),
            Err(why) => {
                report(&format!("{}: {why}: no job goes on after a crash", state.display()));
                (None, Before::default())
            }
        };
        let (writes, writing) = mpsc::channel();
        let writer = thread("records", {
            let to = to.clone();
            move || write_down(records.as_ref(), &writing, &to)
        })?;
        let (running, runs) = mpsc::channel();
        thread("running", {
            let authd = authd.clone();
            move || say_running(&authd, &runs)
        })?;
        let (shared, touched) = mpsc::channel();
        thread("shared", {
            let (authd, me) = (authd.clone(), person.uid);
            move || sharing::say(&authd, me, &touched)
        })?;
        let (common, keeper) = common(&person, &state, desktop, &to)?;
        let watches = Watches::new(common.clone(), {
            let to = to.clone();
            move |(conn, id)| send(&to, Heard::Listed { conn, id })
        })?;
        let marks = u32::from_ne_bytes(sysapi::random::bytes()?);
        let now = now();
        let saves = Saves::new(authd.clone(), &common.home);
        let handing = Handing { common, bundled, versions, saves, checks: Checks::default() };
        let common = handing.common.clone();
        Ok(Outside {
            service: Service::new(person.clone(), before, common, marks, now),
            person,
            trash: Arc::new(trash),
            authd,
            peer,
            apps: Arc::new(apps),
            handing,
            keeper,
            beside: Vec::new(),
            finds,
            events,
            to,
            heard: VecDeque::new(),
            programs: BTreeMap::new(),
            leaving: Vec::new(),
            last: 0,
            serves: Vec::new(),
            processes: Arc::new(Processes::new(start)),
            insides,
            watches,
            words: BTreeMap::new(),
            prompts: BTreeMap::new(),
            writes,
            writer,
            running,
            shared,
            looks: now.tick + FIRST_LOOK,
        })
    }

    /// Serves until the person's last session ends.
    ///
    /// # Errors
    ///
    /// Why authd has no sockets for it.
    pub fn serve(mut self) -> io::Result<()> {
        let mut authd = self.authd.connect()?;
        let listeners = authd.serve()?;
        self.listen(listeners)?;
        let (at, to) = (self.authd.clone(), self.to.clone());
        thread("authd", move || attend_authd(&at, authd, &to))?;
        let processes = self.processes.clone();
        thread("spare", move || processes.keep_one())?;
        while self.turn() {}
        if !self.handing.versions.rest(FOLLOWS_WITHIN) {
            report("some versions do not know yet where their files went");
        }
        // Whatever is still to be written down is.
        let Outside { writes, writer, keeper: (changed, keeper), events, .. } = self;
        // What they say is not heard any more, and does not hold them up.
        drop((writes, events));
        let _ = changed.send(Changed::End);
        let _ = writer.join();
        let _ = keeper.join();
        Ok(())
    }

    /// Waits until something comes, and takes it in. False once it is over.
    fn turn(&mut self) -> bool {
        let ends = self.programs.values().chain(&self.leaving).filter_map(|program| program.ends);
        let next = ends.chain(self.service.next_tick()).fold(self.looks, Duration::min);
        match self.events.recv_timeout(next.saturating_sub(now().tick)) {
            Ok(event) => self.take(event),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        }
        let tick = now().tick;
        let all = self.programs.values().chain(&self.leaving);
        for program in all.filter(|program| program.ends.is_some_and(|ends| ends <= tick)) {
            program.end();
        }
        self.leaving.retain(|program| !program.outbox.is_closed());
        if self.looks <= tick {
            self.looks = tick + LOOKS_EVERY;
            self.look_for_old();
            let copies = self.handing.common.hands.let_go_of_old();
            if !copies.is_empty() {
                self.act(Does::DropCopies(copies));
            }
            self.insides.sweep();
            self.look_at_versions();
        }
        if self.service.next_tick().is_some_and(|next| next <= tick) {
            self.heard.push_back(Heard::Ticked);
        }
        while let Some(heard) = self.heard.pop_front() {
            for does in self.service.hears(heard, now()) {
                if does == Does::End {
                    return false;
                }
                self.act(does);
            }
        }
        // What nothing was done with is closed.
        self.beside.clear();
        true
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Heard(heard) => {
                if let Heard::Left { conn } = heard
                    && let Some(mut program) = self.programs.remove(&conn)
                {
                    // It may have said all it had to and still read: what it
                    // was answered is written first.
                    if program.finish() {
                        self.leaving.push(program);
                    }
                    self.insides.left(conn);
                    self.watches.left(conn);
                }
                if let Heard::Over { job } = heard {
                    self.words.remove(&job);
                }
                self.heard.push_back(heard);
            }
            Event::Said { conn, asked, beside } => {
                self.beside = beside;
                self.heard.push_back(Heard::Said { conn, asked });
            }
            Event::Serves(listeners) => {
                if let Err(why) = self.listen(listeners) {
                    report(&format!("the sockets cannot be served: {why}"));
                }
            }
            Event::Connected(stream, app) => {
                if let Err(why) = self.connected(stream, app) {
                    report(&format!("a program cannot connect: {why}"));
                }
            }
            Event::Allowed { job, prompt, allowed } => {
                // One that was closed meanwhile is nobody's, and so is its
                // job, which hears nobody and ends.
                if self.prompts.get(&job).is_none_or(|(current, _)| *current != prompt) {
                    return;
                }
                self.prompts.remove(&job);
                let allowed = allowed.map(|AsRoot { reports, words }| {
                    let (words, reports) = (Box::new(words), Box::new(reports));
                    let (sender, hears) = self.words_to(job);
                    attend(Process { words, reports, child: None }, sender, hears);
                });
                self.heard.push_back(Heard::Allowed { job, allowed });
            }
        }
    }

    /// The words that a job is told from now on, and who hears its reports.
    fn words_to(
        &mut self,
        job: u64,
    ) -> (Receiver<Word>, impl Fn(Option<file_work::said::Report>) + Clone + Send + 'static) {
        let (sender, words) = mpsc::channel();
        self.words.insert(job, sender);
        let to = self.to.clone();
        let hears = move |report| {
            let heard = match report {
                Some(report) => Heard::Report { job, report },
                None => Heard::Over { job },
            };
            send(&to, heard);
        };
        (words, hears)
    }

    // Programs.

    fn listen(&mut self, listeners: Vec<(Socket, UnixListener)>) -> io::Result<()> {
        let mut serves = Vec::new();
        for (socket, listener) in listeners {
            let (here, there) = UnixStream::pair()?;
            let (to, apps, finds) = (self.to.clone(), self.apps.clone(), self.finds);
            thread("socket", move || match socket {
                Socket::Files => accept(&listener, &there, &to, |_| None),
                Socket::Apps => {
                    if let Err(why) = (apps.keep)(&listener) {
                        report(&format!("no app can be told from another: {why}"));
                    }
                    accept(&listener, &there, &to, |stream| Some(named(&apps, stream)));
                }
                Socket::Find => {
                    if let Err(why) = finder::keep(&listener, &there, finds) {
                        report(&format!("files are found without an index: {why}"));
                    }
                }
            })?;
            serves.push(here);
        }
        // The threads at the ones before end as their other ends close.
        self.serves = serves;
        Ok(())
    }

    /// Takes in a program that connected: `app` says which app it is, if it
    /// came by the socket for apps.
    fn connected(&mut self, stream: UnixStream, app: Option<Who>) -> io::Result<()> {
        let (program, account) = (self.peer)(&stream)?;
        let who = app.unwrap_or(Who::Person(program));
        if account != self.person.uid || !self.has_room(&who) {
            return Ok(());
        }
        self.last += 1;
        let conn = Conn(self.last);
        let outbox = Arc::new(Outbox::default());
        let (from, to) = (stream.try_clone()?, stream.try_clone()?);
        // It is in the list first, so that whatever its threads say finds
        // it there.
        let program = Program { who: who.clone(), stream, outbox: outbox.clone(), ends: None };
        self.programs.insert(conn, program);
        self.heard.push_back(Heard::Connected { conn, who });
        let sends = self.to.clone();
        let threads = thread("answers", move || {
            outbox.write_to(&to);
            // Whoever is told no more says no more either.
            let _ = to.shutdown(Shutdown::Both);
        })
        .and_then(|_| thread("program", move || hear(conn, &from, &sends)));
        threads.map(|_| ()).inspect_err(|_| {
            self.programs.remove(&conn).inspect(Program::end);
            self.heard.push_back(Heard::Left { conn });
        })
    }

    /// Whether one more connection of `who` is taken.
    fn has_room(&self, who: &Who) -> bool {
        let count = |is: &dyn Fn(&Who) -> bool| {
            let all = self.programs.values().chain(&self.leaving);
            all.filter(|program| is(&program.who)).count()
        };
        let is_person = |who: &Who| matches!(who, Who::Person(_));
        let app = |who: &Who| who.app().map(|app| app.key.clone());
        let is_same = |other: &Who| !is_person(other) && app(other) == app(who);
        count(&|other| is_person(other) == is_person(who)) < CONNS_MAX
            && (is_person(who) || count(&is_same) < APP_CONNS_MAX)
    }

    // What the service wants done.

    fn act(&mut self, does: Does) {
        match does {
            Does::Greet { conn } => self.put(conn, &Hello { version: VERSION }),
            Does::Answer { conn, id, answer } => self.put(conn, &Answered { id, answer }),
            Does::Close { conn } => {
                self.programs.get_mut(&conn).map(Program::finish);
            }
            Does::Real { conn, id, folder } => self.aside(move |to| {
                let folder = real(&folder);
                send(to, Heard::Real { conn, id, folder });
            }),
            Does::List { conn, id } => {
                let Some(program) = self.programs.get(&conn) else { return };
                let (outbox, trash) = (program.outbox.clone(), self.trash.clone());
                self.aside(move |to| {
                    let listed = trash.list(&System, now().wall.0, |rows| {
                        outbox.put_in_turn(&Answered { id, answer: Answer::Trashed(rows) });
                    });
                    if let Err(why) = listed {
                        report(&format!("since when files are in the Trash is not kept: {why}"));
                    }
                    send(to, Heard::Listed { conn, id });
                });
            }
            Does::Task { conn, id, task } => {
                let Some(program) = self.programs.get(&conn) else { return };
                let (who, outbox) = (program.who.clone(), program.outbox.clone());
                let beside = std::mem::take(&mut self.beside);
                let (handing, request) =
                    (self.handing.clone(), Request { who, id, beside, outbox });
                self.aside(move |to| {
                    let heard = match handing.does(task, request) {
                        Some(came) => Heard::Came { conn, id, came },
                        None => Heard::Listed { conn, id },
                    };
                    send(to, heard);
                });
            }
            Does::Documents { conn, id, process, before } => {
                let Some(program) = self.programs.get(&conn) else { return };
                let (who, outbox) = (program.who.clone(), program.outbox.clone());
                let beside = std::mem::take(&mut self.beside);
                let (handing, request) =
                    (self.handing.clone(), Request { who, id, beside, outbox });
                self.aside(move |to| {
                    let serves = handing.serves(process, before, request);
                    send(to, Heard::Listed { conn, id });
                    if let Some(serves) = serves {
                        serves();
                    }
                });
            }
            Does::DropCopies(places) => {
                self.aside(move |_| places.iter().for_each(|place| remove_copy(place)));
            }
            Does::Inside { conn, id, ask } => {
                let Some(program) = self.programs.get(&conn) else { return };
                let (outbox, to) = (program.outbox.clone(), self.to.clone());
                self.insides.ask((conn, id), ask, move |told| {
                    // The names in an archive come in many lines, each once
                    // the program has read some of those before it. Nobody
                    // else is to wait for that.
                    let is_long = told.len() > 1;
                    let is_over = outbox.clone();
                    let tell = move || {
                        told.into_iter().all(|(answer, beside)| {
                            let said = Answered { id, answer: Answer::Inside(answer) };
                            if is_long {
                                outbox.put_in_turn_with(&said, beside)
                            } else {
                                outbox.put_with(&said, beside)
                            }
                        });
                        send(&to, Heard::Listed { conn, id });
                    };
                    if !is_long {
                        tell();
                    } else if let Err(why) = thread("told", tell) {
                        report(&format!("there is no thread: {why}"));
                        // It would wait for the answer for ever.
                        is_over.close();
                    }
                });
            }
            Does::Watch { conn, id, file, place } => {
                let Some(program) = self.programs.get(&conn) else { return };
                let Some(app) = program.who.app().map(|app| app.key.clone()) else { return };
                let followed = Followed { app, file, place, outbox: program.outbox.clone() };
                let follow = self.watches.follow((conn, id), followed);
                self.aside(move |to| {
                    if !follow() {
                        send(to, Heard::Listed { conn, id });
                    }
                });
            }
            Does::Unwanted { conn, id } => {
                self.insides.drop((conn, id));
                self.watches.drop((conn, id));
            }
            Does::Start { job, order } => {
                let (words, hears) = self.words_to(job);
                self.processes.run(order, words, hears);
            }
            Does::Allow { job, program, order } => {
                if let Err(why) = self.allow(job, program, order) {
                    let allowed = Err(Refused::Failed(why.to_string()));
                    self.heard.push_back(Heard::Allowed { job, allowed });
                }
            }
            Does::Cancel { job } => {
                if let Some((_, stream)) = self.prompts.remove(&job) {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
            Does::Tell { job, word } => {
                // A job that ended hears nothing any more.
                let _ = self.words.get(&job).map(|words| words.send(word));
            }
            Does::Record { job, record, order } => self.write(Writes::Begin { job, record, order }),
            Does::Note { job, note } => self.write(Writes::Add { job, note }),
            Does::Forget { job } => self.write(Writes::Forget { job }),
            Does::Load { job } => self.write(Writes::Load { job }),
            Does::Renew(files) => self.aside(move |to| {
                let files = files.into_iter().filter_map(renewed).collect();
                send(to, Heard::Renewed(files));
            }),
            Does::Follow(follow) => self.handing.versions.follow(follow),
            Does::Running(running) => {
                let _ = self.running.send(running);
            }
            Does::Shared(touched) => {
                let _ = self.shared.send(touched);
            }
            // The loop ends with it.
            Does::End => {}
        }
    }

    fn put(&self, conn: Conn, said: &impl serde::Serialize) {
        if let Some(program) = self.programs.get(&conn)
            && !program.outbox.put(said)
        {
            // Its other thread notices, and says that it left.
            program.end();
        }
    }

    fn write(&self, writes: Writes) {
        let _ = self.writes.send(writes);
    }

    /// Does `work` on a thread of its own, which says what comes of it.
    fn aside(&self, work: impl FnOnce(&SyncSender<Event>) + Send + 'static) {
        let to = self.to.clone();
        if let Err(why) = thread("aside", move || work(&to)) {
            // Whoever waits for it asks again, or closes.
            report(&format!("there is no thread: {why}"));
        }
    }

    fn allow(&mut self, job: u64, program: u32, order: Arc<Order>) -> io::Result<()> {
        let line = self.authd.connect()?;
        let to_end = line.to_end()?;
        self.last += 1;
        let prompt = self.last;
        let to = self.to.clone();
        thread("prompt", move || {
            let allowed = line.allow(program, &order);
            let _ = to.send(Event::Allowed { job, prompt, allowed });
        })?;
        self.prompts.insert(job, (prompt, to_end));
        Ok(())
    }

    fn look_for_old(&self) {
        let trash = self.trash.clone();
        self.aside(move |to| match trash.old(&System, now().wall.0) {
            Ok(old) => send(to, Heard::Old(old)),
            Err(why) => report(&format!("what is old in the Trash stays there: {why}")),
        });
    }
}

impl Outside {
    /// Has the versions looked through that are too old, or an app's that is
    /// gone.
    fn look_at_versions(&self) {
        let Handing { bundled, versions, .. } = self.handing.clone();
        self.aside(move |_| {
            let apps = bundled.apps();
            if let Err(why) = &apps {
                report(&format!("which apps there are is not known: {why}"));
            }
            versions.look(apps.ok().as_ref());
        });
    }
}

impl Program {
    /// Ends it once the answers that wait are written, or when that takes too
    /// long. Says whether any do.
    fn finish(&mut self) -> bool {
        let waits = self.outbox.finish();
        if waits {
            self.ends.get_or_insert(now().tick + LAST_WORDS);
        } else {
            self.end();
        }
        waits
    }

    fn end(&self) {
        self.outbox.close();
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn send(to: &SyncSender<Event>, heard: Heard) {
    // It is not taken when docd ends, and then nobody waits for it.
    let _ = to.send(Event::Heard(heard));
}

/// Which app connected by `stream`.
fn named(apps: &Apps, stream: &UnixStream) -> Who {
    match (apps.name)(stream) {
        Ok(Some(app)) => Who::App(Arc::new(app)),
        Ok(None) => Who::Unknown,
        Err(why) => {
            report(&format!("an app cannot be told from others: {why}"));
            Who::Unknown
        }
    }
}

/// Takes the connections to `listener`, until `until` closes, and passes
/// each on with what `name` says of it.
fn accept(
    listener: &UnixListener,
    until: &UnixStream,
    to: &SyncSender<Event>,
    name: impl Fn(&UnixStream) -> Option<Who>,
) {
    loop {
        let mut fds =
            [PollFd::new(listener.as_fd(), libc::POLLIN), PollFd::new(until.as_fd(), libc::POLLIN)];
        match poll(&mut fds, None) {
            Err(why) if why.kind() == io::ErrorKind::Interrupted => continue,
            Err(why) => return report(&format!("nobody can connect any more: {why}")),
            Ok(_) if fds[1].revents() != 0 => return,
            Ok(_) => {}
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let app = name(&stream);
                if to.send(Event::Connected(stream, app)).is_err() {
                    return;
                }
            }
            Err(why) => {
                // As when there are no more descriptors: some are given back
                // soon.
                report(&format!("a program cannot connect: {why}"));
                std::thread::sleep(ASKS_EVERY);
            }
        }
    }
}

/// The part of a line that says which request it is about, whatever else
/// is in it.
#[derive(Deserialize)]
struct Numbered {
    id: u32,
}

/// Passes on what a program says, until it leaves.
fn hear(conn: Conn, from: &UnixStream, to: &SyncSender<Event>) {
    let mut reader = Reader::default();
    if let Err(why) = hear_from(conn, from, &mut reader, to)
        && why.kind() == io::ErrorKind::InvalidData
    {
        // Where the next line begins nobody knows, or whose a descriptor is.
        send(to, Heard::Nonsense { conn, id: 0 });
    }
    send(to, Heard::Left { conn });
}

fn hear_from(
    conn: Conn,
    from: &UnixStream,
    reader: &mut Reader,
    to: &SyncSender<Event>,
) -> io::Result<()> {
    let mut greeted = false;
    loop {
        while let Some(line) = reader.line()? {
            let nonsense = |line: &[u8]| {
                let id = serde_json::from_slice(line).map_or(0, |Numbered { id }| id);
                Event::Heard(Heard::Nonsense { conn, id })
            };
            let event = if !greeted {
                match serde_json::from_slice(line) {
                    Ok(hello) => {
                        greeted = true;
                        Event::Heard(Heard::Greeted { conn, hello })
                    }
                    Err(_) => nonsense(line),
                }
            } else {
                match serde_json::from_slice::<Asked>(line) {
                    Ok(asked) => {
                        let count = match &asked.ask {
                            Ask::App(ask) => ask.beside(),
                            Ask::Manage(ask) => ask.beside(),
                            _ => 0,
                        };
                        Event::Said { conn, asked, beside: reader.beside(count)? }
                    }
                    Err(_) => nonsense(line),
                }
            };
            if to.send(event).is_err() {
                return Ok(());
            }
        }
        if !reader.receive(from)? {
            return Ok(());
        }
    }
}

/// Waits for what authd tells, and asks it for the sockets again when it was
/// started again.
fn attend_authd(at: &Authd, mut line: Line, to: &SyncSender<Event>) {
    loop {
        match line.told() {
            Some(Told::End) => return send(to, Heard::End),
            None => line = served_again(at, to),
        }
    }
}

fn served_again(at: &Authd, to: &SyncSender<Event>) -> Line {
    loop {
        std::thread::sleep(ASKS_EVERY);
        let served = at.connect().and_then(|mut line| {
            let listeners = line.serve()?;
            Ok((line, listeners))
        });
        if let Ok((line, listeners)) = served {
            let _ = to.send(Event::Serves(listeners));
            return line;
        }
    }
}

/// Tells authd what runs, each time that is something else.
fn say_running(authd: &Authd, runs: &Receiver<Option<Running>>) {
    while let Ok(mut running) = runs.recv() {
        // Only how it is now counts.
        while let Ok(newer) = runs.try_recv() {
            running = newer;
        }
        let said = authd.connect().and_then(|line| line.say(&allow::Asked::Running(running)));
        if let Err(why) = said {
            report(&format!("a sign-out does not know what runs: {why}"));
        }
    }
}

/// What apps have, as it was written down in `state`, and who writes it down
/// from now on.
fn common(
    person: &Person,
    state: &Path,
    desktop: (PathBuf, PathBuf),
    to: &SyncSender<Event>,
) -> io::Result<(Common, Keeper)> {
    let kept = Kept::at(state.to_owned());
    let (changed, changes) = mpsc::channel();
    let hands = Hands::new(kept.hands(), changed.clone());
    let recents = Recents::new(kept.recent(), desktop, changed.clone());
    let drafts = Drafts::new(kept.drafts(), changed.clone());
    let common = Common {
        hands: hands.clone(),
        recents: recents.clone(),
        drafts: drafts.clone(),
        home: real(&person.home),
        state: real(state.to_str().ok_or(io::ErrorKind::InvalidInput)?),
        now: || now().wall,
    };
    // What the runs before left. An app that outlived them still has its
    // copies.
    thread("tidy", tidy(&state.join(RUNS)))?;
    remove_copies(&state.join(COPIES), &hands.copies());
    let to = to.clone();
    let keeper = thread("kept", move || {
        kept.write_down(&hands, &drafts, &recents, &changes, |wrote| {
            let heard = match wrote {
                Wrote::Recent => Heard::Used,
                Wrote::TakenBack { asker: (conn, id), done } => {
                    let done = done.map_err(|error| apps::Refused::Failed(why(&error)));
                    Heard::Came { conn, id, came: Came::TakenBack(done) }
                }
            };
            send(&to, heard);
        });
    })?;
    Ok((common, (changed, keeper)))
}

fn opened(folder: &Path) -> io::Result<(Records, Before)> {
    let records = Records::open(folder)?;
    let before = Before { cut_off: records.all()?, last: records.last()? };
    Ok((records, before))
}

/// Writes down what comes, and reads back what is asked for.
fn write_down(records: Option<&Records>, writes: &Receiver<Writes>, to: &SyncSender<Event>) {
    while let Ok(write) = writes.recv() {
        let Some(records) = records else {
            match write {
                Writes::Begin { job, .. } => send(to, Heard::Recorded { job, written: false }),
                Writes::Load { job } => send(to, Heard::Loaded { job, loaded: None }),
                Writes::Add { .. } | Writes::Forget { .. } => {}
            }
            continue;
        };
        let written = match write {
            Writes::Begin { job, record, order } => {
                let begun = records.begin(job, &record, &order);
                send(to, Heard::Recorded { job, written: begun.is_ok() });
                begun
            }
            // One that could not be begun was said already.
            Writes::Add { job, note } => match records.add(job, &note) {
                Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(()),
                added => added,
            },
            Writes::Forget { job } => {
                records.forget(job);
                Ok(())
            }
            Writes::Load { job } => {
                let loaded: io::Result<Loaded> = records.load(job);
                let read =
                    loaded.as_ref().map(|_| ()).map_err(|why| io::Error::other(why.to_string()));
                send(to, Heard::Loaded { job, loaded: loaded.ok().map(Box::new) });
                read
            }
        };
        if let Err(why) = written {
            report(&format!("the record of a job: {why}"));
        }
    }
}

/// The path of `folder` without a link on the way, as far as the person may
/// look.
pub(crate) fn real(folder: &str) -> String {
    let mut beneath: Vec<&str> = Vec::new();
    let mut at = folder;
    loop {
        if let Ok(real) = System.real(at) {
            return beneath.iter().rev().fold(real, |folder, name| join(&folder, name));
        }
        let Some((above, name)) = split(at) else { return folder.to_owned() };
        beneath.push(name);
        at = above;
    }
}

/// The file at `path` as it is now, if it is `then` in all but its number.
fn renewed((path, then): (String, Seen)) -> Option<(String, Seen, Seen)> {
    let (folder, name) = split(&path)?;
    let folder = reach(&System, folder).ok()?;
    let now = System.facts(&folder, name).ok()??.seen;
    let is_near = (now.modified.0 - then.modified.0).abs() <= SAME_TIME;
    let same = now.folder == then.folder && (now.folder || now.size == then.size && is_near);
    (same && now != then).then_some((path, then, now))
}

#[cfg(test)]
mod tests;
