// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The service as a whole: what comes in, to whom it goes, and what is to
//! be done outside.
//!
//! The program hands the [`Broker`] whatever it [`Heard`], one thing at a
//! time and with the time it is, and then does what [`Broker::does`]
//! gives. The broker has no socket and waits for nothing, so a test plays
//! the desktop, bundled, the apps, the clients and the clock.
//!
//! A connection goes through three stages. It [greets](Greeting) with
//! what it is for. Then it gets a [name](crate::naming), for which
//! bundled(8) may have to be asked who a process is. From then on it
//! speaks MCP through a [`Desk`], or asks the one thing it came for, of the
//! person's own or for a run that reaches an app's data ([`data`]). What it
//! writes before it has a name is not read.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use actions::Greeting;
use actions::boxes::Boxed;
use actions::manage::Reply;
use actions::page::Act;
use consent::App as Shown;
use dukui_actions_protocol::FromApp;
use manifest::bundle::actions::Actions;
use sysapi::lineage::{FileId, Lineage};
use window_protocols::consent::{Answer, Rule};

use crate::call::Calls;
use crate::catalog::prefix::Prefixes;
use crate::catalog::{App, Catalog, ReadFile};
use crate::links::bundled::{Unreached, Waits};
use crate::log::{self, By, Canceler, InApp, Record, What};
use crate::manage;
use crate::naming::{self, Facts, Known, Run, Unnamed};
use crate::now::Now;
use crate::serve::{Desk, Showed, View, Wish};
use crate::state::{Asker, CardNumber, ClientNumber, Conn, Does, Happened, Link, State, Wants};
use crate::store::Store;
use crate::told::Told;
use crate::typed::TypedLines;
use crate::who::{AppKey, Identity, Named};

mod data;
mod page;
mod person;
mod stop;
#[cfg(test)]
mod tests;

/// The most connections at once. A client needs one, and a person has few
/// clients; without a bound a program could fill the service's descriptors
/// and keep every other client out for good and not only while it runs.
const CONNS_MOST: usize = 64;

/// The most connections that come from one process, so that one program
/// does not take all of [`CONNS_MOST`] by itself.
const CONNS_OF_ONE: usize = 16;

/// How many connections past those are kept until they said what they are
/// for, so as to be refused in words of what they speak. One more hears the
/// words of MCP, which most of them speak, and is not kept.
const REFUSED_MOST: usize = 8;

/// What `actions box` hears when no line of the person's started it.
const NOT_TYPED: &str = "this box was not started by a line typed in a terminal window of this \
                         desktop";

/// What a connection past [`CONNS_MOST`] or [`CONNS_OF_ONE`] is told.
const TOO_MANY: &str = "Too many connections to this person's apps are open. Try again when some \
     are closed.";

/// How long a connection may take to say what it is for, and one that is
/// refused to ask something it can be told so in answer to.
const GREETS_WITHIN: Duration = Duration::from_secs(10);

/// What a client of another login session is told.
const REMOTES_ARE_OFF: &str = "Only programs in the desktop session may use this person's apps. \
     The person can change that at their desk with `actions remote on`.";

/// How many processes that asked for the service it finds out about at
/// once: more than the apps a person has open. One more is passed over, and
/// the app asks again.
const WANTING_MOST: usize = 64;

/// How many things that the person took back are told as not on the disk yet:
/// more than anybody takes back while it is full.
const NOT_KEPT_MOST: usize = 100;

/// How often what is old is looked for, in the log and among the grants.
const TIDIES_EVERY: Duration = Duration::from_hours(1);

/// How long after a change of the marks on the apps' state they are
/// written: a client that goes through a list leaves one after another,
/// and all of them are in one file.
const MARKS_SAVED_AFTER: Duration = Duration::from_secs(5);

/// Something that came from outside.
#[derive(Debug)]
pub enum Heard {
    /// Someone connected.
    Connected {
        /// The connection.
        conn: Conn,
        /// Who, as the kernel says.
        lineage: Lineage,
    },
    /// The first line of a connection, which says what it is for.
    Greeted {
        /// The connection.
        conn: Conn,
        /// What for.
        greeting: Greeting,
    },
    /// A line of a client's.
    Said {
        /// The connection.
        conn: Conn,
        /// The line, without its end.
        line: Vec<u8>,
    },
    /// Everything written to a connection is out.
    Written {
        /// The connection.
        conn: Conn,
    },
    /// A connection ended, or broke its rules.
    Left {
        /// The connection.
        conn: Conn,
    },
    /// A process that was watched ended.
    Ended {
        /// The process.
        process: u64,
    },
    /// Which app a process is the first of, if it is one.
    Run {
        /// The process.
        process: u64,
        /// The app.
        run: Option<Run>,
    },
    /// What the run that waits under this number asks, or why it is asked
    /// about no more.
    Asked {
        /// The run.
        run: u64,
        /// What.
        waits: Result<Box<Waits>, String>,
    },
    /// Whether that run goes on, which the person allowed, or why not.
    Allowed {
        /// The run.
        run: u64,
        /// Whether it does.
        goes: Result<(), String>,
    },
    /// The apps, as they are now.
    Installed(Catalog),
    /// The connection to an app, or why there is none.
    Reached {
        /// The app.
        app: AppKey,
        /// The connection.
        link: Result<Link, Unreached>,
        /// The process at its other end, as the kernel says, whose windows
        /// get the marks of clients that act in them.
        process: Option<u64>,
    },
    /// An app said something.
    App {
        /// Which.
        link: Link,
        /// What.
        message: Box<FromApp>,
    },
    /// An app took all it was told.
    AppTook {
        /// Which.
        link: Link,
    },
    /// The connection to an app ended.
    AppGone {
        /// Which.
        link: Link,
    },
    /// The login session the window server serves, 0 if it does not know.
    Session(u64),
    /// The system started a terminal in it.
    Terminal(u64),
    /// The session was locked, or unlocked.
    Locked(bool),
    /// The person stopped every client at the desktop, or lets them go on.
    Stopped {
        /// The number of this word of the window server's.
        number: u32,
        /// Whether they are stopped.
        stopped: bool,
    },
    /// An app was started, or why not.
    Started {
        /// The number of [`Does::Start`].
        serial: u32,
        /// The process of its runner.
        started: Result<u64, String>,
    },
    /// Whether the person pressed Enter there.
    WasTyped {
        /// The number of [`Does::Typed`].
        serial: u32,
        /// Whether they did.
        typed: bool,
    },
    /// Whether the person pressed that themselves.
    DidPress {
        /// The number of [`Does::DidPress`].
        serial: u32,
        /// Whether they did.
        did: bool,
    },
    /// What the person's managers allow.
    Ruled {
        /// The number of [`Does::AskRule`].
        serial: u32,
        /// What.
        rule: Rule,
    },
    /// The window server hands over the connection to the desktop's own app,
    /// in the place of any before.
    DesktopCame {
        /// The connection.
        link: Link,
    },
    /// The answer to [`Does::Loosened`].
    MayActLoosened {
        /// Its number.
        request: u32,
        /// The serial for the acts, or none if the system does not allow
        /// them.
        serial: Option<NonZeroU32>,
    },
    /// A card shows now.
    Shown(CardNumber),
    /// The yes to a card that has acts, which comes next, is worth this
    /// serial.
    MayAct {
        /// The card.
        card: CardNumber,
        /// The serial.
        serial: NonZeroU32,
    },
    /// The person sent this picture for the call whose yes was worth this
    /// serial: a PNG.
    Picture {
        /// The serial.
        serial: u32,
        /// The file.
        png: Arc<[u8]>,
    },
    /// A card was answered.
    Answered {
        /// The card.
        card: CardNumber,
        /// The answer.
        answer: Answer,
        /// The app the person chose of the card's list.
        choice: u32,
    },
    /// An app asks for an administrator's rights, and the secure screen
    /// asks which client had it.
    WhoAsks {
        /// The number that [`Does::Left`] carries back.
        serial: u32,
        /// The app's ID.
        app: String,
    },
    /// The program of this process asked the window server for the service
    /// to come to it, as an app does that holds work of a client's.
    AppWants {
        /// The process.
        process: u64,
    },
    /// The time [`Broker::next_tick`] gave came.
    Ticked,
}

/// What the service is told once, as it starts.
#[derive(Debug)]
pub struct Here {
    /// The account it answers for.
    pub account: u32,
    /// The account's name.
    pub account_name: String,
    /// The file of `actions` in the sealed image.
    pub actions: FileId,
    /// The file of `bundle` in the sealed image.
    pub bundle: FileId,
    /// The file of `nukesh` in the sealed image.
    pub shell: FileId,
    /// The file of Settings in the sealed image, if it has one.
    pub settings: Option<FileId>,
    /// The file of authd(8), likewise.
    pub authd: Option<FileId>,
    /// The system's terminal, as cards name it.
    pub terminal: Shown,
    /// The commands of the system's apps that an administrator can set
    /// too, each by its app's ID and its own.
    pub managed: Vec<(String, String)>,
    /// The queries of the system's apps for which "Don't ask again" holds in
    /// one conversation alone, named the same way.
    pub in_conversation: Vec<(String, String)>,
    /// Random bytes, which no other run of the service has.
    pub run: [u8; 16],
}

/// A connection.
#[derive(Debug)]
struct Connected {
    lineage: Lineage,
    /// Whether the person typed the line it came from ([`crate::typed`]).
    typed: bool,
    /// Whether it is one too many, and here only to be told so.
    over: bool,
    /// Whether nothing is read from it now.
    held: bool,
    stage: Stage,
}

/// How far a connection is.
#[derive(Debug)]
enum Stage {
    /// It has not said what it is for, and has until then to.
    Greets(Duration),
    /// It waits for its name.
    Unnamed(Greeting),
    /// It hears these words in answer to its first request, which it has
    /// until then to make, so that whoever runs it sees them.
    Refuses(String, Duration),
    /// nukesh waits to hear about a line, under this number.
    Vouches(u32),
    /// It speaks MCP.
    Serves(ClientNumber, Box<Desk>),
    /// It is to ask one thing of the person's own.
    Manages(Named),
    /// It is that of Settings, which runs as this process, and is to ask for
    /// one thing that a page shows or that was pressed there.
    Shows(u64),
    /// Its page is told what it shows, as that changes.
    Follows(Box<page::Follows>),
    /// This was pressed on the page, and waits under this number to hear
    /// whether it was the person.
    Pressed(u32, Box<Act>),
    /// It gets the log, a part whenever the part before is out, which it is
    /// if the next one is due: of each record what this makes of it.
    Reads(log::Reading, bool, person::Tells),
    /// It waits for the person's answer to this card, about clients of
    /// other login sessions.
    Remotes(CardNumber),
    /// It asks for a run that reaches an app's data.
    Data(Box<data::Asking>),
    /// It was told all it is told.
    Over,
}

/// The service.
pub struct Broker {
    here: Here,
    state: State,
    calls: Calls,
    conns: BTreeMap<Conn, Connected>,
    /// What bundled said of each process that a client came through, for as
    /// long as the process runs.
    runs: BTreeMap<u64, Known>,
    /// The boxes the person started, each by its runner's process, for as
    /// long as that runs.
    boxes: BTreeMap<u64, Boxed>,
    /// The processes bundled was asked about and has not answered for.
    asked: BTreeSet<u64>,
    /// The processes that asked for the service and may be an app's.
    wanting: BTreeSet<u64>,
    typed: TypedLines,
    /// Which apps a client may run with any arguments.
    kept: data::Kept,
    /// The login session the window server serves, once it said.
    session: Option<u64>,
    /// The terminals of the session, those that ended too: cards count
    /// them, and no number of a process comes again.
    terminals: Vec<u64>,
    /// Whether bundled said which apps there are.
    installed: bool,
    store: Store,
    /// Whether the last save of the grants failed, which is said once.
    unsaved: Option<String>,
    /// What the person took back since the disk took it last, in words.
    not_kept: Vec<String>,
    stop: stop::Stop,
    /// When the marks are to be written, if they changed.
    saves_marks: Option<Duration>,
    tidies: Duration,
    /// Reads a file of an app's folder, for its skills.
    open: Box<ReadFile<'static>>,
}

impl Broker {
    /// The service, with what `store` has kept.
    ///
    /// # Errors
    ///
    /// If the log cannot be opened: without it nothing may run.
    pub fn open(
        mut here: Here,
        store: Store,
        open: Box<ReadFile<'static>>,
        now: Now,
    ) -> std::io::Result<Broker> {
        let mut calls = Calls::default();
        calls.knows_managed(std::mem::take(&mut here.managed));
        let (grants, lost_grants) = crate::grants::Grants::open(&store);
        let (marks, lost_marks) = crate::marks::Marks::open(&store);
        calls.knows_marks(marks);
        let mut state = State::new(grants, log::Log::open(&store)?);
        state.clients.run = here.run;
        state.in_conversation = std::mem::take(&mut here.in_conversation).into_iter().collect();
        let (stopped, lost_stopped) = stop::open(&store);
        state.stopped = stopped;
        for what in lost_grants.into_iter().chain(lost_marks).chain(lost_stopped) {
            note(&mut state, By::Service, None, What::Lost { what }, now);
        }
        let mut broker = Broker {
            here,
            state,
            calls,
            conns: BTreeMap::new(),
            runs: BTreeMap::new(),
            boxes: BTreeMap::new(),
            asked: BTreeSet::new(),
            wanting: BTreeSet::new(),
            typed: TypedLines::default(),
            kept: data::Kept::default(),
            session: None,
            terminals: Vec::new(),
            installed: false,
            store,
            unsaved: None,
            not_kept: Vec::new(),
            stop: stop::Stop::default(),
            saves_marks: None,
            tidies: now.tick,
            open,
        };
        broker.says_whether_stopped();
        Ok(broker)
    }

    /// The apps, which the program reads files of.
    pub fn catalog(&self) -> &Catalog {
        &self.state.catalog
    }

    /// What is to be done outside since the last time, in order.
    pub fn does(&mut self) -> Vec<Does> {
        std::mem::take(&mut self.state.does)
    }

    /// When the broker wants to hear [`Heard::Ticked`], by the clock of
    /// [`Now::tick`].
    pub fn next_tick(&self) -> Duration {
        let conns = self.conns.values().filter_map(|connected| match &connected.stage {
            Stage::Greets(until) | Stage::Refuses(_, until) => Some(*until),
            Stage::Serves(_, desk) => desk.next_tick(),
            Stage::Reads(_, true, _) => Some(Duration::ZERO),
            Stage::Follows(follows) => follows.next_tick(),
            _ => None,
        });
        let others = [self.saves_marks, self.state.log.next_tick()].into_iter().flatten();
        conns.chain(self.calls.next_tick()).chain(others).fold(self.tidies, Duration::min)
    }

    /// Takes in what came from outside.
    pub fn hears(&mut self, heard: Heard, now: Now) {
        // Neither changes what a page shows by itself.
        let is_quiet = matches!(heard, Heard::Ticked | Heard::Written { .. });
        let (state, calls) = (&mut self.state, &mut self.calls);
        match heard {
            Heard::Connected { conn, lineage } => self.connected(conn, lineage, now),
            Heard::Greeted { conn, greeting } => self.greeted(conn, greeting, now),
            Heard::Said { conn, line } => self.said(conn, &line, now),
            Heard::Written { conn } => self.written(conn),
            Heard::Left { conn } => self.left(conn, now),
            Heard::Ended { process } => self.ended(process, now),
            Heard::Run { process, run } => {
                // One that was not asked about would stay for good.
                if self.asked.remove(&process) {
                    self.runs.insert(process, run.map_or(Known::NoApp, Known::App));
                    self.name_all(now);
                    self.reach_wanting(now);
                }
            }
            Heard::Asked { run, waits } => self.data_asked(run, &waits, now),
            Heard::Allowed { run, goes } => self.data_allowed(run, &goes),
            Heard::Installed(catalog) => self.installed(catalog, now),
            Heard::Reached { app, link, process } => {
                let reached = link.as_ref().ok().copied();
                calls.reached(state, &app, link, now);
                if let (Some(link), Some(process)) = (reached, process) {
                    calls.app_is(link, process);
                }
            }
            Heard::App { link, message } => calls.app(state, link, *message, now),
            Heard::AppTook { link } => calls.app_took(state, link, now),
            Heard::AppGone { link } => calls.app_gone(state, link, now),
            Heard::Session(session) => {
                self.session = Some(session);
                self.name_all(now);
            }
            Heard::Terminal(process) => self.terminals.push(process),
            Heard::Locked(locked) => {
                state.locked = locked;
                if locked {
                    state.grants.locked();
                    calls.locked(state, now);
                }
            }
            Heard::Stopped { number, stopped } => self.stopped_at_desktop(number, stopped, now),
            Heard::Started { serial, started } => calls.started(state, serial, started, now),
            Heard::WasTyped { serial, typed } => self.was_typed(serial, typed, now),
            Heard::DidPress { serial, did } => self.did_press(serial, did, now),
            Heard::Ruled { serial, rule } => calls.rule(state, serial, rule, now),
            Heard::DesktopCame { link } => calls.desktop_came(state, link, now),
            Heard::MayActLoosened { request, serial } => {
                calls.may_act_loosened(state, request, serial, now);
            }
            Heard::Shown(card) => calls.shown(state, card, now),
            Heard::MayAct { card, serial } => calls.may_act(card, serial),
            Heard::Picture { serial, png } => calls.pictured(serial, png),
            Heard::Answered { card, answer, choice } => {
                if !self.remotes_answered(card, answer, now)
                    && !self.data_answered(card, answer, now)
                {
                    self.calls.answered(&mut self.state, card, answer, choice, now);
                }
                // A no for good is kept at once: the service may be ended
                // before the marks are due, and the person would be asked
                // the same again.
                if answer == Answer::Never && self.calls.marks().is_unsaved() {
                    self.save_marks();
                }
            }
            Heard::WhoAsks { serial, app } => self.who_asks(serial, &app, now),
            Heard::AppWants { process } => {
                if self.wanting.len() < WANTING_MOST {
                    self.wanting.insert(process);
                    self.reach_wanting(now);
                }
            }
            Heard::Ticked => self.ticked(now),
        }
        self.settle(now);
        self.turns_pages(is_quiet);
    }

    /// Has the pages that are open looked at again, unless what came `is_quiet`
    /// and no client began or ended anything.
    fn turns_pages(&mut self, is_quiet: bool) {
        let is_of_a_client =
            |does: &Does| matches!(does, Does::Client { .. } | Does::ClientGone { .. });
        if is_quiet && !self.state.does.iter().any(is_of_a_client) {
            return;
        }
        for one in self.conns.values_mut() {
            if let Stage::Follows(follows) = &mut one.stage {
                follows.turns();
            }
        }
    }

    /// Names the client that had the app `app` ask for an administrator's
    /// rights, if one may have. What the person relaxed for that client in
    /// the app ends with it: its next change there is asked about again.
    fn who_asks(&mut self, serial: u32, app: &str, now: Now) {
        let state = &mut self.state;
        let key = state.catalog.apps().map(|app| &app.key).find(|key| key.id == app).cloned();
        let left = key.and_then(|key| {
            let left = self.calls.who_left(state, &key, now)?;
            if let Some(who) = &left.who {
                self.calls.elevated(state, who, &key, now);
            }
            Some(left)
        });
        self.state.does.push(Does::Left { serial, left });
    }

    /// Connects to each app that asked for the service, once it is known
    /// which apps there are and whether the process that asked is one's. A
    /// program that is no app gets nothing.
    fn reach_wanting(&mut self, now: Now) {
        if !self.installed {
            return;
        }
        for process in std::mem::take(&mut self.wanting) {
            match self.runs.get(&process) {
                Some(Known::App(run)) => self.calls.app_wants(&mut self.state, &run.app, now),
                Some(Known::NoApp) => {}
                None => {
                    self.wanting.insert(process);
                    if self.asked.insert(process) {
                        self.state.does.extend([Does::Watch { process }, Does::RunOf { process }]);
                    }
                }
            }
        }
    }

    fn connected(&mut self, conn: Conn, lineage: Lineage, now: Now) {
        let from = |lineage: &Lineage| lineage.processes.get(1).map(|process| process.number);
        let (refused, served): (Vec<&Connected>, _) = self.conns.values().partition(|one| one.over);
        let of_one = served.iter().filter(|one| from(&one.lineage) == from(&lineage));
        let over = served.len() >= CONNS_MOST || of_one.count() >= CONNS_OF_ONE;
        if over && refused.len() >= REFUSED_MOST {
            let line = refusal_of_none(TOO_MANY);
            self.state.does.extend([Does::Write { conn, line }, Does::Close { conn }]);
            return;
        }
        let typed = !over && self.typed.take(&lineage, now.tick);
        let stage = Stage::Greets(now.tick + GREETS_WITHIN);
        self.conns.insert(conn, Connected { lineage, typed, over, held: false, stage });
    }

    fn left(&mut self, conn: Conn, now: Now) {
        match self.conns.remove(&conn).map(|connected| connected.stage) {
            Some(Stage::Remotes(card)) => self.state.does.push(Does::Withdraw { card }),
            Some(Stage::Data(asking)) => self.data_left(&asking, now),
            _ => {}
        }
        self.calls.left(&mut self.state, conn, now);
    }

    fn greeted(&mut self, conn: Conn, greeting: Greeting, now: Now) {
        let Some(connected) = self.conns.get_mut(&conn) else { return };
        if !matches!(connected.stage, Stage::Greets(_)) {
            return;
        }
        if connected.over {
            if let Greeting::Typed(_) = greeting {
                return self.vouched(conn, false);
            }
            connected.stage = Stage::Unnamed(greeting);
            return self.refuse(conn, TOO_MANY, now);
        }
        if let Greeting::Typed(process) = greeting {
            let serial = self.state.new_serial();
            let sealed = (self.here.shell, &self.terminals[..]);
            let asks = self.typed.says(&connected.lineage, process, sealed, serial);
            let Some(entered) = asks else { return self.vouched(conn, false) };
            connected.stage = Stage::Vouches(serial);
            self.state.does.push(Does::Typed {
                serial,
                process: entered.terminal,
                terminal: entered.pseudo_terminal,
            });
            return;
        }
        let asks_for_data = matches!(greeting, Greeting::Data(_));
        connected.stage = Stage::Unnamed(greeting);
        if asks_for_data && let Err(why) = self.is_from_bundle(conn, now) {
            return self.refuse(conn, why, now);
        }
        self.name_one(conn, now);
    }

    /// Answers nukesh, which lets the line run in either case.
    fn vouched(&mut self, conn: Conn, typed: bool) {
        let line = if typed { "typed" } else { "not typed" };
        self.ends_with(conn, line.into());
    }

    fn was_typed(&mut self, serial: u32, typed: bool, now: Now) {
        self.typed.answered(serial, typed, now.tick);
        let waits = |one: &Connected| matches!(one.stage, Stage::Vouches(asked) if asked == serial);
        let conn = self.conns.iter().find(|(_, one)| waits(one)).map(|(conn, _)| *conn);
        if let Some(conn) = conn {
            self.vouched(conn, typed);
        }
    }

    /// Writes the last line of a connection, and ends it.
    fn ends_with(&mut self, conn: Conn, line: String) {
        if let Some(connected) = self.conns.get_mut(&conn) {
            connected.stage = Stage::Over;
            self.state.does.extend([Does::Write { conn, line }, Does::Close { conn }]);
        }
    }

    fn name_all(&mut self, now: Now) {
        let waits = |one: &Connected| matches!(one.stage, Stage::Unnamed(_));
        let waiting: Vec<Conn> =
            self.conns.iter().filter(|(_, one)| waits(one)).map(|(conn, _)| *conn).collect();
        for conn in waiting {
            self.name_one(conn, now);
        }
    }

    /// Names the client of `conn` if all that takes is known, and else asks
    /// for the next of it.
    fn name_one(&mut self, conn: Conn, now: Now) {
        // Before the first, every client would be a remote one, and before
        // the second none would have a tool.
        let (Some(session), true) = (self.session, self.installed) else { return };
        let Some(connected) = self.conns.get_mut(&conn) else { return };
        let Stage::Unnamed(greeting) = &connected.stage else { return };
        let run = match greeting {
            Greeting::Data(run) => Some(*run),
            _ => None,
        };
        let facts = Facts {
            command: if run.is_some() { self.here.bundle } else { self.here.actions },
            shell: self.here.shell,
            account: self.here.account,
            account_name: &self.here.account_name,
            session,
            terminals: &self.terminals,
            terminal: &self.here.terminal,
            runs: &self.runs,
            plugin: match greeting {
                Greeting::Plugin(name) => Some(name),
                _ => None,
            },
            typed: connected.typed,
            manage: *greeting == Greeting::Manage,
            settings: self.here.settings,
            authd: self.here.authd,
            boxes: &self.boxes,
        };
        if *greeting == Greeting::Manage && naming::is_settings(&connected.lineage, &facts) {
            let settings = connected.lineage.processes.get(1).map(|process| process.number);
            connected.stage = settings.map_or(Stage::Over, Stage::Shows);
            return;
        }
        match naming::name(&connected.lineage, &facts) {
            Err(Unnamed::Ask(process)) => {
                if self.asked.insert(process) {
                    self.state.does.extend([Does::Watch { process }, Does::RunOf { process }]);
                }
            }
            Err(Unnamed::Refused(why)) => self.refuse(conn, &why.to_string(), now),
            Ok(named) if let Some(run) = run => self.asks_for_data(conn, named, run),
            Ok(named) if let Greeting::Box(boxed) = greeting => {
                let boxed = Boxed::clone(boxed);
                self.starts_box(conn, &named, boxed);
            }
            Ok(named) if !named.local && !self.state.grants.remotes_allowed() => {
                self.refuse(conn, REMOTES_ARE_OFF, now);
            }
            Ok(named) => {
                connected.stage = if *greeting == Greeting::Manage {
                    Stage::Manages(named)
                } else {
                    if let Some(process) = named.identity.ends_with() {
                        self.state.does.push(Does::Watch { process });
                    }
                    let prefixes = self.state.prefixes(&named);
                    let client = self.state.clients.number(named, prefixes);
                    Stage::Serves(client, Box::default())
                };
            }
        }
    }

    /// Knows the process that connected as the runner of `boxed`, if the
    /// person typed the line. A program that starts a box by itself could
    /// call it by the name of one that has grants.
    fn starts_box(&mut self, conn: Conn, named: &Named, boxed: Boxed) {
        let Some(connected) = self.conns.get(&conn) else { return };
        let typed = matches!(named.identity, Identity::Typed { .. });
        let line = match connected.lineage.processes.first() {
            Some(runner) if typed => {
                let process = runner.number;
                self.boxes.insert(process, boxed);
                self.state.does.push(Does::Watch { process });
                actions::BOX_KNOWN
            }
            _ => NOT_TYPED,
        };
        self.ends_with(conn, line.into());
    }

    /// Refuses a connection in these words.
    fn refuse(&mut self, conn: Conn, why: &str, now: Now) {
        let Some(connected) = self.conns.get_mut(&conn) else { return };
        if matches!(connected.stage, Stage::Unnamed(Greeting::Manage | Greeting::Data(_))) {
            self.ends_with(conn, manage::line(&Reply::Error { why: why.into() }));
        } else if matches!(connected.stage, Stage::Unnamed(Greeting::Box(_))) {
            self.ends_with(conn, why.into());
        } else {
            connected.stage = Stage::Refuses(why.into(), now.tick + GREETS_WITHIN);
        }
    }

    fn said(&mut self, conn: Conn, line: &[u8], now: Now) {
        let Some(connected) = self.conns.get_mut(&conn) else { return };
        match &mut connected.stage {
            // Its desk does not hear it either, so nothing is answered by
            // what the service itself knows.
            Stage::Serves(..) if self.state.stopped => {
                if let Some(line) = refusal(line, &Told::StoppedByThePerson.to_string()) {
                    self.state.does.push(Does::Write { conn, line });
                }
            }
            Stage::Serves(client, desk) => {
                let client = *client;
                let view = View {
                    state: &self.state,
                    client,
                    running: &self.calls,
                    open: &*self.open,
                    now,
                };
                let wishes = desk.said(&view, line);
                self.wishes(conn, client, wishes, now);
            }
            Stage::Refuses(why, _) => {
                if let Some(refusal) = refusal(line, why) {
                    self.ends_with(conn, refusal);
                }
            }
            Stage::Manages(named) => {
                let named = named.clone();
                self.managed(conn, &named, line, now);
            }
            Stage::Shows(process) => {
                let process = *process;
                self.shows(conn, process, line, now);
            }
            // The program reads no line of a connection in these.
            Stage::Greets(_)
            | Stage::Unnamed(_)
            | Stage::Vouches(_)
            | Stage::Reads(..)
            | Stage::Follows(_)
            | Stage::Pressed(..)
            | Stage::Remotes(_)
            | Stage::Data(_)
            | Stage::Over => {}
        }
    }

    fn wishes(&mut self, conn: Conn, client: ClientNumber, wishes: Vec<Wish>, now: Now) {
        for wish in wishes {
            match wish {
                Wish::Wants(number, wants) => {
                    let asker = Asker { conn, number };
                    let call = matches!(wants, Wants::Call(_));
                    self.calls.wants(&mut self.state, asker, client, wants, now);
                    // A call that waits is a task for a client that takes
                    // them.
                    if call && self.calls.waits(asker) {
                        self.with_desk(conn, now, |desk, view| desk.waits(view, number));
                    }
                }
                Wish::Showed(showed) => self.showed(client, showed, now),
            }
        }
    }

    /// A client was given names of an app's that it did not call for.
    fn showed(&mut self, client: ClientNumber, showed: Showed, now: Now) {
        let state = &mut self.state;
        let Some(client) = state.clients.get(client) else { return };
        let Some(app) = state.catalog.app(&showed.app) else { return };
        let identity = &client.named.identity;
        state.grants.read(identity, app, now);
        for (kind, id) in &showed.ids {
            state.carried.handed(identity, &app.key, kind, id);
        }
        let by = state.by(&client.named);
        let app = InApp { key: app.key.clone(), name: app.name.clone() };
        note(state, by, Some(app), What::Read { what: showed.what }, now);
    }

    /// Hands on what one part has for another until none has anything, and
    /// gives out what there is for clients. What happened goes first: a
    /// client that may use an app from now on is told so in words that take
    /// the names it now has for the app's actions.
    fn settle(&mut self, now: Now) {
        loop {
            for happened in std::mem::take(&mut self.state.happened) {
                self.happened(&happened, now);
            }
            if let Some((asker, came)) = self.calls.next() {
                self.with_desk(asker.conn, now, |desk, view| desk.came(view, asker.number, came));
            } else if self.state.happened.is_empty() {
                break;
            }
        }
        for (conn, connected) in &mut self.conns {
            let conn = *conn;
            let holds = match &mut connected.stage {
                Stage::Serves(_, desk) => {
                    while let Some(line) = desk.next_line() {
                        self.state.does.push(Does::Write { conn, line });
                    }
                    desk.is_busy()
                }
                Stage::Greets(_) | Stage::Refuses(..) | Stage::Manages(_) | Stage::Shows(_) => {
                    false
                }
                _ => true,
            };
            if holds != connected.held {
                connected.held = holds;
                self.state.does.push(Does::Hold { conn, on: holds });
            }
        }
        self.save_grants();
        self.keeps_stopped();
        if self.saves_marks.is_none() && self.calls.marks().is_unsaved() {
            self.saves_marks = Some(now.tick + MARKS_SAVED_AFTER);
        }
    }

    /// The service ends: writes what is not written yet.
    pub fn ends(&mut self) {
        self.save_grants();
        self.save_marks();
        self.settles_log();
    }

    /// Has the log hold all that happened, as somebody reads it or the
    /// service ends.
    fn settles_log(&mut self) {
        let settled = self.state.log.settle();
        reports(&mut self.state, settled);
    }

    /// Does `work` with the desk of `conn`, if it has one, and what it wants
    /// then.
    fn with_desk(
        &mut self,
        conn: Conn,
        now: Now,
        work: impl FnOnce(&mut Desk, &View<'_>) -> Vec<Wish>,
    ) {
        let Some(connected) = self.conns.get_mut(&conn) else { return };
        let Stage::Serves(client, desk) = &mut connected.stage else { return };
        let client = *client;
        let view =
            View { state: &self.state, client, running: &self.calls, open: &*self.open, now };
        let wishes = work(desk, &view);
        self.wishes(conn, client, wishes, now);
    }

    fn happened(&mut self, happened: &Happened, now: Now) {
        let of = match happened {
            Happened::Apps(client) => {
                let state = &mut self.state;
                let prefixes =
                    state.clients.get(*client).map(|client| state.prefixes(&client.named));
                if let (Some(client), Some(prefixes)) = (state.clients.get_mut(*client), prefixes) {
                    client.prefixes = prefixes;
                }
                Some(*client)
            }
            Happened::Open(_) => None,
        };
        for conn in self.serving(of) {
            self.with_desk(conn, now, |desk, view| desk.changed(view, happened));
        }
    }

    /// The connections that speak MCP, all or those of one client.
    fn serving(&self, of: Option<ClientNumber>) -> Vec<Conn> {
        let is = |one: &Connected| match one.stage {
            Stage::Serves(client, _) => of.is_none_or(|of| of == client),
            _ => false,
        };
        self.conns.iter().filter(|(_, one)| is(one)).map(|(conn, _)| *conn).collect()
    }

    /// Saves what the person decided, if it changed. A failure is said once
    /// and tried again each time: until it works, what they decided holds
    /// only until the service ends.
    fn save_grants(&mut self) {
        match self.state.grants.save(&self.store) {
            Ok(()) => (self.unsaved, self.not_kept) = (None, Vec::new()),
            Err(error) => {
                let why = format!("what the person decided cannot be saved: {error}");
                if self.unsaved.replace(error.to_string()).is_none() {
                    self.state.does.push(Does::Report { why });
                }
            }
        }
    }

    /// Saves at once that the person took back `what`, each in words: a
    /// client has all of it again after the next start until it is saved, so
    /// the list and the page say it for as long.
    ///
    /// # Errors
    ///
    /// Why the disk did not take it, in words for the person.
    fn keeps_taken(&mut self, what: impl IntoIterator<Item = String>) -> Result<(), String> {
        self.save_grants();
        let Some(why) = &self.unsaved else { return Ok(()) };
        for one in what {
            if !self.not_kept.contains(&one) && self.not_kept.len() < NOT_KEPT_MOST {
                self.not_kept.push(one);
            }
        }
        Err(format!(
            "this holds, but only until the desktop starts again, as it cannot be kept on the \
             disk: {why}. The disk is tried again"
        ))
    }

    fn save_marks(&mut self) {
        self.saves_marks = None;
        if let Err(error) = self.calls.marks().save(&self.store) {
            let why = format!("the marks on the apps' state cannot be saved: {error}");
            self.state.does.push(Does::Report { why });
        }
    }

    fn ended(&mut self, process: u64, now: Now) {
        self.runs.remove(&process);
        self.boxes.remove(&process);
        self.asked.remove(&process);
        self.wanting.remove(&process);
        let is = |named: &Named| named.identity.ends_with() == Some(process);
        let clients = self.state.clients.iter();
        let gone: Vec<ClientNumber> =
            clients.filter(|(_, client)| is(&client.named)).map(|(number, _)| number).collect();
        for client in gone {
            self.drop_client(client, Canceler::Client, now);
        }
        self.state.grants.ended(process);
        self.state.carried.ended(process);
        self.state.pace.get_mut().ended(process);
        self.data_ended(process, now);
        // One that a connection waits to hear about is asked about no more,
        // so its name is found, or refused, without the answer.
        self.name_all(now);
    }

    /// The processes that clients with an open connection end with. A
    /// connection may outlive its client's process, in one that holds its
    /// other end, and what the person allowed that client does not.
    pub fn ends_with_clients(&self) -> BTreeSet<u64> {
        let process = |one: &Connected| match &one.stage {
            Stage::Serves(client, _) => {
                self.state.clients.get(*client).and_then(|client| client.named.identity.ends_with())
            }
            Stage::Data(asking) => Some(asking.client()),
            _ => None,
        };
        self.conns.values().filter_map(process).collect()
    }

    /// Ends everything of a client that ended, or that the person, `by`,
    /// lets be here no more.
    fn drop_client(&mut self, client: ClientNumber, by: Canceler, now: Now) {
        self.calls.taken_back(&mut self.state, client, None, by, now);
        for conn in self.serving(Some(client)) {
            self.conns.remove(&conn);
            self.calls.left(&mut self.state, conn, now);
            self.state.does.push(Does::Close { conn });
        }
        self.state.clients.forget(client);
    }

    fn installed(&mut self, catalog: Catalog, now: Now) {
        let state = &mut self.state;
        let granted = |state: &State| -> Vec<(ClientNumber, Vec<AppKey>)> {
            let clients = state.clients.iter();
            clients.map(|(number, client)| (number, state.grants.granted(&client.named))).collect()
        };
        let had = granted(state);
        let before = std::mem::replace(&mut state.catalog, catalog);
        // Some may have been removed while the service did not run.
        for app in state.grants.apps() {
            if !state.catalog.is_installed(&app) {
                state.grants.removed(&app);
                state.carried.removed(&app);
                state.pace.get_mut().removed(&app);
            }
        }
        self.kept.only(|app| state.catalog.is_installed(app));
        for why in state.catalog.problems() {
            state.does.push(Does::Report { why: why.clone() });
        }
        self.calls.apps_changed(state, now);
        // Of an app that a client was not given it hears nothing: not that
        // it is there, and not that it changed.
        for ((number, had), (_, has)) in had.iter().zip(granted(state)) {
            let Some(client) = state.clients.get(*number) else { continue };
            let prefixes = state.prefixes(&client.named);
            if part(&before, had, &client.prefixes) != part(&state.catalog, &has, &prefixes) {
                state.happened.push(Happened::Apps(*number));
            }
        }
        self.installed = true;
        self.name_all(now);
        self.reach_wanting(now);
    }

    fn ticked(&mut self, now: Now) {
        let late = |one: &Connected| match one.stage {
            Stage::Greets(until) | Stage::Refuses(_, until) => until <= now.tick,
            _ => false,
        };
        let late: Vec<Conn> =
            self.conns.iter().filter(|(_, one)| late(one)).map(|(conn, _)| *conn).collect();
        for conn in late {
            self.conns.remove(&conn);
            self.state.does.push(Does::Close { conn });
        }
        self.read_on();
        let written = self.state.log.tick(now);
        reports(&mut self.state, written);
        self.calls.tick(&mut self.state, now);
        self.tells_pages(now);
        for conn in self.serving(None) {
            self.with_desk(conn, now, Desk::tick);
        }
        if self.saves_marks.is_some_and(|at| at <= now.tick) {
            self.save_marks();
        }
        if self.tidies <= now.tick {
            self.tidies = now.tick + TIDIES_EVERY;
            let calls = &self.calls;
            if let Err(error) = self.state.log.tidy(now, &|record| calls.is_marked(record)) {
                let why = format!("old days of the log cannot be let go: {error}");
                self.state.does.push(Does::Report { why });
            }
        }
    }
}

/// The line that answers the request in `line` with `why` it is refused, or
/// nothing if it is no request.
fn refusal(line: &[u8], why: &str) -> Option<String> {
    let request: serde_json::Value = serde_json::from_slice(line).ok()?;
    let id = request.get("id").filter(|id| id.is_string() || id.is_number())?;
    // The code of a server's own that says nothing more.
    let error = serde_json::json!({ "code": -32000, "message": why });
    Some(serde_json::json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string())
}

/// `why` a connection is refused that asked nothing yet, in the words of
/// MCP: an error that names no request, as no revision's schema lets an ID
/// be null.
fn refusal_of_none(why: &str) -> String {
    let error = serde_json::json!({ "code": -32000, "message": why });
    serde_json::json!({ "jsonrpc": "2.0", "error": error }).to_string()
}

/// What a client has of an app: the app, its name, its version and folder,
/// what it offers, and what the names of its tools start with.
type Part<'a> = (&'a AppKey, &'a str, (&'a str, &'a Path), &'a Actions, Option<&'a str>);

/// What a client has of the apps in `catalog`, those `granted` to it.
fn part<'a>(catalog: &'a Catalog, granted: &[AppKey], prefixes: &'a Prefixes) -> Vec<Part<'a>> {
    let apps = granted.iter().filter_map(|key| catalog.app(key));
    let part = |app: &'a App| {
        let version = (app.version.as_str(), app.folder.as_path());
        (&app.key, app.name.as_str(), version, &app.actions, prefixes.prefix(&app.key))
    };
    apps.map(part).collect()
}

/// Writes a record that no call waits for. One that cannot be written is
/// counted by the log, which says so in its next.
fn note(state: &mut State, by: By, app: Option<InApp>, what: What, now: Now) {
    let written = state.log.write(Record { at: now.wall, by, app, what });
    reports(state, written);
}

/// The same of what changed nothing and that nobody was asked about, which is
/// only counted where there is too much of it.
fn note_quiet(state: &mut State, by: By, app: Option<InApp>, what: What, now: Now) {
    let written = state.log.write_quiet(Record { at: now.wall, by, app, what }, now);
    reports(state, written);
}

/// Says in the system's log why the log of clients was not `written`, if it
/// was not.
fn reports(state: &mut State, written: io::Result<()>) {
    if let Err(error) = written {
        state.does.push(Does::Report { why: format!("the log cannot be written: {error}") });
    }
}
