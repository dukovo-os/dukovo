// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An administrator's work that a program asks for (ADR 1272): a plan, kept
//! until the person said yes to it on the trusted prompt, done once, and
//! what came of it.
//!
//! Every kind goes the same way. The plan is taken from whoever asks once,
//! and whole; the words of the prompt are made of it, never by its asker;
//! and what is done on the yes is that plan. Of a plan with files, which
//! names what authd itself does not look at, a child holds it meanwhile
//! ([`super::file_service`]). The others, which are short, authd holds
//! itself, and gives them to the child that does them ([`job`]) in a file
//! that nobody can change. What there is to do for them, and its words, is
//! in one place ([`kinds`]).
//!
//! Which program asks, the kernel says, and which may, the launchers in the
//! sealed image do (launchers(5), `administrator`). A program that any other
//! started may ask too, since the prompt shows whole what it asks for.
//!
//! What the person did leads to each question. The program names it, and the
//! window server of the screen session says whether it is so
//! ([`Authd::presses`]), so no program opens a prompt by itself. What an AI
//! client called has no such act, and the prompt names the client.
//!
//! One yes may stand for the changes of a page, for as long as the person is
//! at it: [`lease`].
//!
//! What an AI client began waits once the person stops the clients, and goes
//! on or ends as they say: [`stopped`].

mod job;
mod kinds;
mod lease;
mod stopped;

use std::io::{self, Read, Write as _};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use accounts::request::{Answer, PlanWords, PressAsked, Request};
use accounts::{User, shown};
use file_work::administrator::{Ask, Came, Doing, Kind, Led, Plan, Reply};
use file_work::allow::Refused;
use launchers::System;
use sysapi::memory::MemoryFile;
use sysapi::time::since_start;

use super::file_service::quoted;
use super::helper::{AUTHD, Helper};
use super::yes::NotYet;
use super::{Authd, Client, Files, Peer, Prompting, administrator, people};
use crate::started_by::{self, Is, STARTERS};
use crate::util::{self, Fail};
use crate::{elevate, proc};

pub(super) use job::{OPTION, does};
pub(super) use lease::Lease;
use lease::{Change, Page};

/// The most plans of one person that are done at once.
const JOBS_MAX: usize = 4;

/// The most plans of one person whose end is kept for a window that comes
/// back, and for how long.
const KEPT_MAX: usize = 16;
const KEPT_FOR: Duration = Duration::from_mins(10);

/// How long whoever asked for a plan waits for its end on that connection.
/// The work goes on after it, and [`Ask::Look`] finds it.
const WAITS_FOR: Duration = Duration::from_hours(1);

/// The window server, which alone says what the person did in a window.
const WINDOWD: &str = "/system/commands/windowd";

/// How long the window server has to say it. It answers from memory.
const SAYS_IN: Duration = Duration::from_secs(2);

/// The most bytes that a job says of its end.
const SAID_MAX: u64 = 8 << 10;

/// The child's yes to a plan, before the prompt's words, and its no, before
/// the refusal.
const ASK: &str = "ask ";
const NO: &str = "no ";

/// authd's word that the plan is allowed.
const YES: &[u8] = b"yes\n";

/// A plan that waits for the administrator's yes, on the connection that
/// asks for it.
pub(super) struct Waiting {
    kind: Kind,
    held: Held,
    /// The question, to take up again.
    asked: String,
    /// The screen session it is asked in.
    screen: Option<u64>,
    /// The prompt's words, once they are there.
    words: Option<PlanWords>,
    /// Until when a child has to have said them.
    until: Instant,
    /// The question to the window server that it waits for, by its number,
    /// and until when.
    press: Option<(u64, Instant)>,
    /// The window that the person did it in, once the window server said so.
    window: Option<u64>,
    /// Whether that window closed since, or the session locked, so that no
    /// page of it is unlocked any more.
    is_left: bool,
    /// Whether an AI client's call asks for it.
    by_client: bool,
}

/// Who holds a plan while it waits.
enum Held {
    /// A child that read it, and becomes the job.
    Child(Helper),
    /// authd itself, for the program whose launcher has this ID.
    Here(Plan, String),
    /// authd itself: no plan, but the page whose lease such a program asks
    /// for.
    Page(Page, String),
}

impl Waiting {
    /// A plan of `kind` that `child` looks at until `until`, asked for with
    /// `asked` in the screen session `screen`.
    pub(super) fn looks(
        child: Helper,
        kind: Kind,
        (asked, screen): (&str, Option<u64>),
        until: Instant,
    ) -> Waiting {
        let asked = asked.to_owned();
        let held = Held::Child(child);
        let (words, press, window) = (None, None, None);
        Waiting {
            kind,
            held,
            asked,
            screen,
            words,
            until,
            press,
            window,
            is_left: false,
            by_client: false,
        }
    }

    /// Whether it waits for the lease of a page, and not for a plan to be
    /// done.
    fn is_for_a_page(&self) -> bool {
        matches!(self.held, Held::Page(..))
    }

    /// Until when the window server has to say what the person did, if it was
    /// asked.
    pub(super) fn press_until(&self) -> Option<Instant> {
        self.press.map(|(_, until)| until)
    }

    /// The connection to the child, while it has yet to say something, and
    /// until when it has to.
    pub(super) fn listens(&self) -> Option<(BorrowedFd<'_>, Instant)> {
        match &self.held {
            Held::Child(child) if self.words.is_none() => Some((child.link(), self.until)),
            _ => None,
        }
    }
}

/// The plans that are done, and those that were in the last minutes.
#[derive(Default)]
pub(super) struct Plans {
    jobs: Vec<Job>,
    /// The number of the last question to a window server.
    asked: u64,
}

/// A plan that was allowed.
struct Job {
    /// The person's number, and the ID of the launcher of the program that
    /// asked.
    of: (u32, String),
    person: String,
    plan: Plan,
    process: i32,
    /// The job's end, on which it says what came of it.
    link: UnixStream,
    came: Option<(Came, Instant)>,
    /// The screen session in which an AI client began it, if one did.
    client_in: Option<u64>,
    /// Whether it waits, as the person stopped the clients.
    waits: bool,
}

impl Plans {
    /// How many plans of the person `uid` are done now.
    fn running(&self, uid: u32) -> usize {
        self.jobs.iter().filter(|job| job.of.0 == uid && job.came.is_none()).count()
    }

    /// The plans of the person and program `of`, the oldest first.
    fn of(&self, of: &(u32, String)) -> Vec<Doing> {
        let theirs = self.jobs.iter().filter(|job| job.of == *of);
        let doing = |job: &Job| {
            let came = job.came.as_ref().map(|(came, _)| came.clone());
            Doing { plan: job.plan.clone(), came }
        };
        theirs.map(doing).collect()
    }

    /// Notes that the job `process` ended, if it is one: whose it was and
    /// what came of it.
    fn ended(&mut self, process: i32, now: Instant) -> Option<(&Job, Came)> {
        let at = self.jobs.iter().position(|job| job.process == process && job.came.is_none())?;
        let job = &mut self.jobs[at];
        let came = said(&job.link);
        job.came = Some((came.clone(), now));
        Some((&self.jobs[at], came))
    }

    /// Forgets the ends that nobody comes back for, and all but the last
    /// [`KEPT_MAX`] of each person.
    fn forget(&mut self, now: Instant) {
        self.jobs.retain(|job| {
            job.came.as_ref().is_none_or(|(_, at)| now.saturating_duration_since(*at) < KEPT_FOR)
        });
        let mut at = self.jobs.len();
        let mut counts = std::collections::HashMap::<u32, usize>::new();
        while at > 0 {
            at -= 1;
            let job = &self.jobs[at];
            let count = counts.entry(job.of.0).or_default();
            *count += 1;
            if *count > KEPT_MAX && job.came.is_some() {
                self.jobs.remove(at);
            }
        }
    }
}

/// What a job that ended said of it.
fn said(link: &UnixStream) -> Came {
    let mut line = String::new();
    // The job ended, so what it said is there; what it started may hold the
    // other end still, and is not waited for.
    let read = link.set_nonblocking(true).and_then(|()| {
        match link.take(SAID_MAX).read_to_string(&mut line) {
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => Ok(0),
            read => read,
        }
    });
    let came = read.ok().and_then(|_| serde_json::from_str(line.trim_end()).ok());
    came.unwrap_or(Came::Failed { after: 0, why: "what was to do it ended".into() })
}

/// A program that may ask for an administrator's work.
#[derive(Debug, PartialEq, Eq)]
struct Asker {
    /// Its launcher's ID and name.
    id: String,
    name: String,
    /// What it may ask for.
    kinds: Vec<Kind>,
    /// Whether authd started it, and nothing else chose how it runs.
    theirs: bool,
}

/// Which of the system's programs that may ask for an administrator's work
/// asks, by `launchers`, whose files are in the sealed image, and by `is`,
/// what the kernel says of the asker for a program. None for any other.
fn asker(launchers: Vec<System>, is: impl Fn(&str) -> Is) -> Option<Asker> {
    let may = launchers.into_iter().filter(|system| !system.administrator.is_empty());
    let (system, theirs) = may.into_iter().find_map(|system| {
        let is = is(&system.program);
        (is != Is::Another).then_some((system, is == Is::Theirs))
    })?;
    let kinds = system.administrator.iter().filter_map(|word| Kind::asked(word)).collect();
    Some(Asker { id: system.launcher.id, name: system.launcher.name, kinds, theirs })
}

/// Whether the program that asks, `asker`, may have the lease of a page:
/// authd started it, and `process`, which it is, runs where nothing else of
/// its person's can signal it, in the domain `apart` and in a POSIX session of
/// its own (ADR 0526). Whoever started it otherwise chose its environment and
/// its open files, and may stop it and have it go on.
fn may_lease(asker: &Asker, process: &proc::Process, apart: &str) -> bool {
    asker.theirs && process.domain_path == apart && process.session == process.number
}

/// `refused` as authd answers it.
pub(super) fn no(refused: &Refused) -> Answer {
    Answer::Refused(refused.write())
}

/// `reply` as authd answers it.
fn yes(reply: &Reply) -> Answer {
    // Texts and numbers always have a form in JSON.
    Answer::Done(serde_json::to_string(reply).unwrap_or_default())
}

/// The answer to a program whose prompt was closed, or whose session ended
/// while it was open.
pub(super) fn canceled() -> Answer {
    no(&Refused::Canceled)
}

/// The answer when the child that looks at a plan takes too long.
pub(super) fn too_late() -> Answer {
    no(&Refused::Failed("it took too long to look at the files".into()))
}

/// What the log calls work of `kind`.
const fn called(kind: Kind) -> &'static str {
    match kind {
        Kind::Files | Kind::Text => "a job with files",
        Kind::Settings => "a change of settings",
        Kind::Services => "work with a service",
    }
}

/// The serial of the press that has to have led to a plan which `asker` asks
/// for: none for a call of an AI client's, which `words` name then.
///
/// # Errors
///
/// For a client's call where the yes is `silent`, as no prompt shows for the
/// person: nobody but the client would have said it. And for one of which a
/// program tells that authd did not start: whatever did may have it say so,
/// and would open a prompt with nothing that the person did.
fn led_by(
    led: &Led,
    asker: &Asker,
    silent: bool,
    words: &mut PlanWords,
) -> Result<Option<u32>, Refused> {
    match led {
        Led::Press(serial) => Ok(Some(*serial)),
        Led::Client(_) if silent || !asker.theirs => Err(Refused::PersonOnly),
        Led::Client(name) => {
            words.places.insert(0, format!("The AI client {} began it", quoted(name)));
            Ok(None)
        }
    }
}

/// Which of `clients` waits for the answer to question `id`, if `process` is
/// the window server that was asked: whoever else knows the number says
/// nothing by it.
fn asked_about(clients: &[Client], id: u64, process: u64) -> Option<usize> {
    let waits = |plan: &Waiting| plan.press.is_some_and(|(asked, _)| asked == id);
    let at = clients.iter().position(|c| c.plan.as_ref().is_some_and(waits))?;
    let screen = clients[at].plan.as_ref()?.screen?;
    let was_asked = |c: &Client| c.presses == Some(screen) && !c.done && c.peer.process == process;
    clients.iter().any(was_asked).then_some(at)
}

impl Authd {
    /// What a program of the system asks for as an administrator's work,
    /// `asked`, with the `password` its prompt got. None while the window
    /// server is asked about it.
    pub(super) fn administrators_work(
        &mut self,
        i: usize,
        files: &Files,
        (asked, password): (&str, Option<&[u8]>),
        peer: Peer,
        now: Instant,
    ) -> Option<(Answer, Instant)> {
        // Nobody else hears more than this, whatever they ask.
        let stream = &self.clients[i].stream;
        let is = |program: &str| {
            started_by::who(stream, peer.user, program, &STARTERS).unwrap_or(Is::Another)
        };
        let Some(asker) = asker(launchers::system(Path::new(launchers::DIR)).0, is) else {
            return Some((no(&Refused::NotAllowed), now));
        };
        if self.clients[i].plan.is_none() {
            let of = (peer.user, asker.id.clone());
            let taken = match Ask::read(asked) {
                Ok(Ask::Look) => return Some((yes(&Reply::Work(self.plans.of(&of))), now)),
                Ok(Ask::Do { plan, led }) => {
                    self.takes_plan(i, files, (asked, plan, &led), &asker, peer, now)
                }
                Ok(Ask::Unlock { page, led }) => {
                    self.takes_page(i, files, (asked, &page, &led), &asker, peer, now)
                }
                Err(refused) => Err(refused),
            };
            if let Err(refused) = taken {
                return Some((no(&refused), now));
            }
        }
        if self.clients[i].plan.as_ref().is_some_and(|plan| plan.press.is_some()) {
            return None;
        }
        // Whether they still are one, however long the prompt was open.
        match administrator(files, peer) {
            Ok(person) => {
                let person = person.clone();
                match self.leased(i, &asker) {
                    Some((words, how)) => {
                        Some(self.allowed(i, (files, &person), &words, &how, peer, now))
                    }
                    None => self.decide(i, files, &person, password, peer, now),
                }
            }
            Err(_) => Some((no(&Refused::NotAdministrator), now)),
        }
    }

    /// Whether the lease of a page lets the plan of client `i`, which `asker`
    /// asks for, be done with no question: its words, and how it is allowed.
    /// The lease goes on from there.
    fn leased(&mut self, i: usize, asker: &Asker) -> Option<(PlanWords, String)> {
        let waiting = self.clients[i].plan.as_ref()?;
        let Held::Here(plan, _) = &waiting.held else { return None };
        let (plan, window, theirs) = (plan.clone(), waiting.window, asker.theirs);
        let words = waiting.words.clone()?;
        let change = Change { plan: &plan, asker: &asker.id, theirs, window };
        let page = lease::used(&mut self.clients, i, &change, since_start())?;
        Some((words, format!("the page {page} is unlocked")))
    }

    /// Keeps the lease that client `i` asks for with `asked`, that of the page
    /// `page`, until there is a yes, or says why nobody is asked for one.
    fn takes_page(
        &mut self,
        i: usize,
        files: &Files,
        (asked, page, led): (&str, &str, &Led),
        asker: &Asker,
        peer: Peer,
        now: Instant,
    ) -> Result<(), Refused> {
        let Ok(person) = administrator(files, peer) else {
            audit!("{}, not an administrator, asked for the page {page}", peer.source());
            return Err(Refused::NotAdministrator);
        };
        let apart = format!("people/{}", people::apart_domain_name(person));
        let process = proc::process(peer.process).map_err(|_| Refused::NotAllowed)?;
        if !asker.kinds.contains(&Kind::Settings) || !may_lease(asker, &process, &apart) {
            eprintln!(
                "authd: process {} has each change asked about: it was not started by the \
                 desktop, or others can signal it",
                peer.process
            );
            return Err(Refused::NotAllowed);
        }
        if self.is_asked(peer.user) {
            return Err(Refused::Busy);
        }
        // A client's call ends in the same program as a press, and has none.
        let Led::Press(serial) = led else { return Err(Refused::PersonOnly) };
        let screen = self.screens.of_login(peer.login, peer.user).ok_or(Refused::NoScreen)?;
        let page = Page::read(Path::new(lease::LISTS), page)?;
        let words = page.words(&asker.name);
        let press = self.asks_about_press(screen, peer, *serial, now)?;
        self.clients[i].plan = Some(Waiting {
            kind: Kind::Settings,
            held: Held::Page(page, asker.id.clone()),
            asked: asked.to_owned(),
            screen: Some(screen),
            words: Some(words),
            until: now,
            press: Some(press),
            window: None,
            is_left: false,
            by_client: false,
        });
        Ok(())
    }

    /// Unlocks the page `page` for client `i`, by the yes of `person`, given
    /// as `how` says: its connection is the lease from now on.
    fn unlocks(
        &mut self,
        i: usize,
        (page, asker, waiting): (Page, String, (Option<u64>, Option<u64>, bool)),
        (person, how): (&User, &str),
        now: Instant,
    ) -> (Answer, Instant) {
        let (screen, window, is_left) = waiting;
        let server = screen.and_then(|screen| lease::server_of(&self.clients, screen));
        let (Some(screen), Some(server), Some(window), false) =
            (screen, server, window.filter(|&window| window != 0), is_left)
        else {
            return (canceled(), now);
        };
        let process = self.clients[i].peer.process;
        let over = since_start() + lease::LASTS;
        let lease = Lease { page, asker, screen, server, window, over };
        let Lease { page, asker, .. } = lease::begin(&mut self.clients, i, lease);
        audit!(
            "{} unlocked the page {} ({how}) for {asker}, process {process}",
            shown(&person.name),
            page.id
        );
        (yes(&Reply::Unlocked), now)
    }

    /// Ends the leases whose time is over, or whose window server is gone.
    pub(super) fn tidy_leases(&mut self) {
        lease::tidy(&mut self.clients, since_start());
    }

    /// `left`: the window server `peer` says that `window` closed, or, with
    /// none, that the session locked: the leases of its pages end.
    pub(super) fn left(&mut self, window: Option<u64>, peer: Peer) -> Answer {
        if lease::left(&mut self.clients, window, peer.process) {
            Answer::Done(String::new())
        } else {
            Answer::Refused("only the window server says that a window closed".into())
        }
    }

    /// Keeps the plan that client `i` asks for with `asked` until there is a
    /// yes, or says why nobody is asked for one.
    fn takes_plan(
        &mut self,
        i: usize,
        files: &Files,
        (asked, plan, led): (&str, Plan, &Led),
        asker: &Asker,
        peer: Peer,
        now: Instant,
    ) -> Result<(), Refused> {
        let kind = plan.kind();
        if !asker.kinds.contains(&kind) {
            return Err(Refused::NotAllowed);
        }
        let Ok(person) = administrator(files, peer) else {
            audit!("{}, not an administrator, asked for {}", peer.source(), called(kind));
            return Err(Refused::NotAdministrator);
        };
        if self.is_asked(peer.user) || self.plans.running(peer.user) >= JOBS_MAX {
            return Err(Refused::Busy);
        }
        let screen = self.screens.of_login(peer.login, peer.user).ok_or(Refused::NoScreen)?;
        let by_client = matches!(led, Led::Client(_));
        if by_client && stopped::are_stopped(&self.clients, screen) {
            return Err(Refused::Canceled);
        }
        let mut words = kinds::look(&plan, &asker.name, kinds::now)?.words;
        let silent = accounts::elevates_without_password(person, &files.groups);
        let press = match led_by(led, asker, silent, &mut words)? {
            Some(serial) => Some(self.asks_about_press(screen, peer, serial, now)?),
            None => None,
        };
        self.clients[i].plan = Some(Waiting {
            kind,
            held: Held::Here(plan, asker.id.clone()),
            asked: asked.to_owned(),
            screen: Some(screen),
            words: Some(words),
            until: now,
            press,
            window: None,
            is_left: false,
            by_client,
        });
        Ok(())
    }

    /// Asks the window server of the screen session `screen` whether the
    /// person did what has `serial` in a window of `peer`: the number of the
    /// question, and until when it is answered.
    fn asks_about_press(
        &mut self,
        screen: u64,
        peer: Peer,
        serial: u32,
        now: Instant,
    ) -> Result<(u64, Instant), Refused> {
        let server = self.clients.iter_mut().find(|c| c.presses == Some(screen) && !c.done);
        let Some(server) = server else {
            eprintln!("authd: no window server says what the person did in session {screen}");
            return Err(Refused::NoPress);
        };
        self.plans.asked += 1;
        let asked = PressAsked { id: self.plans.asked, process: peer.process, serial };
        server.tell(asked.encode().as_bytes(), now);
        Ok((asked.id, now + SAYS_IN))
    }

    /// `presses`: client `i` is the window server of a screen session, to be
    /// asked what the person did, in place of any it had. Only the one that
    /// the session started is heard.
    pub(super) fn presses(&mut self, i: usize, peer: Peer) -> Answer {
        let stream = &self.clients[i].stream;
        let is = started_by::who(stream, peer.user, WINDOWD, &[WINDOWD]);
        let screen = self.screens.of_login(peer.login, peer.user);
        let (Ok(Is::Theirs), Some(screen)) = (is, screen) else {
            let why = "only the window server of a screen session says what the person did";
            return Answer::Refused(why.into());
        };
        for client in &mut self.clients {
            if client.presses == Some(screen) {
                client.done = true;
            }
            // Its windows had the numbers of the server before.
            if client.lease.as_ref().is_some_and(|lease| lease.screen == screen) {
                lease::end(client, "the window server is another");
            }
        }
        self.clients[i].presses = Some(screen);
        Answer::Done(String::new())
    }

    /// `pressed`: the window server `peer` says whether the person did what
    /// question `id` names, and in which window. The plan that waits for it is
    /// asked about, or refused.
    pub(super) fn pressed(
        &mut self,
        id: u64,
        window: Option<u64>,
        peer: Peer,
        now: Instant,
    ) -> Answer {
        let Some(j) = asked_about(&self.clients, id, peer.process) else {
            return Answer::Refused("nobody asked".into());
        };
        let client = &mut self.clients[j];
        // A page is unlocked in a window, so its press has to be in one.
        let in_one = client.plan.as_ref().is_none_or(|plan| !plan.is_for_a_page());
        if window.is_none() || (window == Some(0) && !in_one) {
            client.answer(&no(&Refused::NoPress), now, now);
        } else if let Some(plan) = &mut client.plan {
            plan.press = None;
            plan.window = window;
            let asked = plan.asked.clone();
            self.run(j, Request::Administrator { asked, password: None }, now);
        }
        Answer::Done(String::new())
    }

    /// Refuses the plans whose window server does not say what the person
    /// did.
    pub(super) fn tidy_presses(&mut self, now: Instant) {
        for client in &mut self.clients {
            let until = client.plan.as_ref().and_then(Waiting::press_until);
            if until.is_some_and(|until| until <= now) {
                eprintln!("authd: the window server did not say what the person did");
                client.answer(&no(&Refused::NoPress), now, now);
            }
        }
    }

    /// Whether the person `uid` is asked about a plan, or one is looked at
    /// to ask them.
    pub(super) fn is_asked(&self, uid: u32) -> bool {
        let theirs = self.clients.iter().filter(|c| c.peer.user == uid && !c.done);
        theirs.into_iter().any(|client| client.plan.is_some())
    }

    /// Reads what the child that looks at client `i`'s plan said: the words
    /// to ask with, or a refusal.
    pub(super) fn plan_said(&mut self, i: usize, now: Instant) {
        let client = &mut self.clients[i];
        let Some(plan) = &mut client.plan else { return };
        let Held::Child(child) = &mut plan.held else { return };
        let answer = match child.hear() {
            Ok(None) => return,
            Ok(Some(said)) => match said.strip_prefix(ASK).map(PlanWords::decode) {
                Some(Some(words)) => {
                    plan.words = Some(words);
                    let asked = plan.asked.clone();
                    self.run(i, Request::Files { asked, password: None }, now);
                    return;
                }
                _ => match said.strip_prefix(NO).map(Refused::read) {
                    Some(refused) => no(&refused),
                    None => no(&Refused::Failed("the check of the plan said nothing".into())),
                },
            },
            Err(why) => no(&Refused::Failed(why)),
        };
        client.answer(&answer, now, now);
    }

    /// Asks `person` for the yes to client `i`'s plan, or, with their
    /// `password`, has it done. None while it has no words yet.
    pub(super) fn decide(
        &mut self,
        i: usize,
        files: &Files,
        person: &User,
        password: Option<&[u8]>,
        peer: Peer,
        now: Instant,
    ) -> Option<(Answer, Instant)> {
        let plan = self.clients[i].plan.as_ref()?;
        let (words, screen) = (plan.words.clone()?, plan.screen);
        // The yes and the person's Stop can come in one turn.
        let is_stopped = |screen| stopped::are_stopped(&self.clients, screen);
        if plan.by_client && screen.is_some_and(is_stopped) {
            return Some((canceled(), now));
        }
        match self.yes_of(i, files, person, password, now) {
            Ok(how) => Some(self.allowed(i, (files, person), &words, how, peer, now)),
            Err(NotYet::Ask { again }) => {
                if let Some(session) = screen {
                    let name = person.name.clone();
                    self.prompting = Some(Prompting::Plan { session, name, again, work: words });
                }
                // Not given while the prompt is open: the request waits.
                Some((no(&Refused::NoScreen), now))
            }
            Err(NotYet::Canceled(at)) => Some((canceled(), at)),
            Err(NotYet::Failed(why, at)) => Some((no(&Refused::Failed(why)), at)),
        }
    }

    /// Has client `i`'s plan done, which `person` allowed as `how` says.
    fn allowed(
        &mut self,
        i: usize,
        (files, person): (&Files, &User),
        words: &PlanWords,
        how: &str,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        // Taken, so that it is done once.
        let Some(plan) = self.clients[i].plan.take() else { return (canceled(), now) };
        let kind = plan.kind;
        let waiting = (plan.screen, plan.window, plan.is_left);
        let client_in = plan.screen.filter(|_| plan.by_client);
        let (process, answer) = match plan.held {
            Held::Page(page, asker) => {
                return self.unlocks(i, (page, asker, waiting), (person, how), now);
            }
            Held::Child(mut child) => {
                if let Err(why) = child.tell(YES) {
                    return (no(&Refused::Failed(why)), now);
                }
                let Some(process) = child.let_go() else { return (canceled(), now) };
                self.file_job_began(process, person);
                (process, (Answer::Done(String::new()), now))
            }
            Held::Here(plan, id) => {
                let begun = starts(&plan, client_in.is_some(), files, person, &words.heading);
                let (process, link) = match begun {
                    Ok(started) => started,
                    Err(why) => {
                        eprintln!("authd: {why}");
                        return (no(&Refused::Failed(why)), now);
                    }
                };
                let (of, person) = ((person.uid, id), person.name.clone());
                let (came, waits) = (None, false);
                self.plans.jobs.push(Job {
                    of,
                    person,
                    plan,
                    process,
                    link,
                    came,
                    client_in,
                    waits,
                });
                self.plans.forget(now);
                self.clients[i].doing = Some(process);
                // For a job that is not done by then.
                let late = Refused::Failed("it is still being done".into());
                (process, (no(&late), now + WAITS_FOR))
            }
        };
        let said = [&words.what[..], &words.places, &words.warnings].concat().join("; ");
        audit!(
            "{} allowed {} ({how}): process {process} does \"{}\" ({said}), for process {}",
            shown(&person.name),
            called(kind),
            words.heading,
            peer.process
        );
        answer
    }

    /// Whether the child `process`, which ended, did a plan: it is noted,
    /// and whoever still waits for it is answered.
    pub(super) fn plan_ended(&mut self, process: i32, now: Instant) -> bool {
        let Some((job, came)) = self.plans.ended(process, now) else { return false };
        let what = called(job.plan.kind());
        let person = shown(&job.person);
        let waited_in = job.client_in.filter(|_| job.waits);
        match &came {
            Came::Done => audit!("{person}'s {}, process {process}, is done", bare(what)),
            Came::Failed { after, why } => audit!(
                "{person}'s {}, process {process}, failed after {after} of its parts: {}",
                bare(what),
                shown(why)
            ),
        }
        let answer = yes(&Reply::Came(came));
        for client in self.clients.iter_mut().filter(|client| client.doing == Some(process)) {
            client.answer(&answer, now, now);
        }
        // It did its last part though it was told to wait.
        if let Some(screen) = waited_in {
            self.says_what_waits(screen, self.plans.waiting(screen), now);
        }
        self.plans.forget(now);
        true
    }
}

/// `what` without its article.
fn bare(what: &str) -> &str {
    what.strip_prefix("a ").unwrap_or(what)
}

/// Starts the child that does `plan`, which `person` allowed, with what an
/// administrator's command has: its number, and the connection on which it
/// says what came of it. `shown` is the question they said yes to. One that an
/// AI client began (`by_client`) ends with authd.
///
/// It is in no resource domain of the person's: a full one would end it
/// between two parts.
fn starts(
    plan: &Plan,
    by_client: bool,
    files: &Files,
    person: &User,
    shown: &str,
) -> Result<(i32, UnixStream), String> {
    let failed = |err: io::Error| util::strip_os_error(&err);
    let text = serde_json::to_vec(plan).map_err(|err| err.to_string())?;
    let sealed = MemoryFile::sealed_with([&text[..]]).map_err(failed)?;
    let (link, childs) = UnixStream::pair().map_err(failed)?;
    let log = io::stderr().as_fd().try_clone_to_owned().map_err(failed)?;
    let fds = [sealed, OwnedFd::from(childs), log];
    let run = elevate::Plan {
        program: AUTHD.as_bytes().to_vec(),
        argv: job::argv(by_client),
        directory: b"/".to_vec(),
        shown: shown.to_owned(),
    };
    let root = elevate::root_account(files.users.entries().cloned());
    let env = elevate::environment(&root, person, "", &[], shown);
    let process = elevate::start(&fds, &run, &env, None, 0)?;
    Ok((i32::try_from(process).map_err(|err| err.to_string())?, link))
}

/// Says on `link` the words to ask with that a child of authd's `looked` up,
/// and waits for the yes: what is to be done then, or none when it is not
/// allowed.
pub(super) fn ask<T>(
    link: &mut UnixStream,
    looked: Result<(T, PlanWords), Refused>,
) -> Result<Option<T>, Fail> {
    let failed = |err| util::failed(&"the connection", err);
    let (what, words) = match looked {
        Ok(looked) => looked,
        Err(refused) => {
            link.write_all(format!("{NO}{}\n", refused.write()).as_bytes()).map_err(failed)?;
            return Ok(None);
        }
    };
    link.write_all(format!("{ASK}{}\n", words.encode()).as_bytes()).map_err(failed)?;
    let mut yes = Vec::new();
    link.take(YES.len() as u64).read_to_end(&mut yes).map_err(failed)?;
    Ok((yes == YES).then_some(what))
}

#[cfg(test)]
mod tests;
