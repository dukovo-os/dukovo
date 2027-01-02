// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen sessions sessiond knows, and who is in front (ADRs 1120
//! and 1125): a state machine with no system calls, fed what the layer,
//! the links and authd said, and answering what to do.
//!
//! sessiond stands in the graphical console, which consoled lends it,
//! and lends the front in turn to the window server of the session the
//! person works in, once that session is up and unlocked. Every change
//! ends in [`Sessions::settle`], which compares who is in front with who
//! should be, and asks for the one step that brings them closer: lend
//! the front, ask for it back (`give-back WHY`), or take it back
//! (RECALL) once the window server has not returned it within
//! [`GIVE_BACK_WITHIN`]. A session sessiond decided to lock is never
//! lent the front again until authd says the person's password was
//! right for that lock ([`Sessions::unlocked`] checks the lock's
//! generation), and none is lent while the secure key's screen shows.
//! A prompt a program of the session asks for is shown by sessiond,
//! which holds the front for it ([`Sessions::prompt`]) only while that
//! session is the person's, unlocked and in front.

use std::collections::{BTreeMap, BTreeSet};

use display::screen_link::{Launches, Look, Opens, Said, Says, Why};

/// A screen session's number: the login session's, which is its
/// keeper's process number (ADR 1121).
pub type Number = u64;

/// How long a window server has to return the front it was asked for,
/// in nanoseconds, before it is taken back.
pub const GIVE_BACK_WITHIN: u64 = 500_000_000;

/// How long a new session's window server has to say `up`, in
/// nanoseconds, before the session is ended (SES-102).
pub const UP_WITHIN: u64 = 15_000_000_000;

/// How long a session has for a sign-out that nothing may hold, in
/// nanoseconds, before it is ended whatever its window server says. A
/// window server that answers waits for the programs for 5 seconds.
pub const FORCED_WITHIN: u64 = 6_000_000_000;

/// The text consoles a session may ask for.
pub const CONSOLES: std::ops::RangeInclusive<u32> = 1..=6;

/// Where a session's window server is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The session was opened at this time and its window server has
    /// not said `up`.
    Opening(u64),
    /// The window server serves.
    Up,
    /// The window server ended and its keeper starts another; or, after
    /// sessiond started again, the window server has not connected.
    Restarting,
    /// authd was asked to end the session.
    Ending,
}

/// What the person set of locking (windowd.json(5)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Locking {
    /// Seconds without input before the session locks; 0 for never.
    pub lock_after: u32,
    /// Whether closing the lid locks it.
    pub lock_on_lid: bool,
}

impl Default for Locking {
    fn default() -> Locking {
        Locking { lock_after: 300, lock_on_lid: true }
    }
}

/// A screen session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// Its number.
    pub number: Number,
    /// The account's name.
    pub name: String,
    /// Where its window server is.
    pub phase: Phase,
    /// Whether it is locked.
    pub locked: bool,
    /// How many times it was locked: an unlock is for one lock alone.
    pub generation: u64,
    /// What the person set of locking.
    pub locking: Locking,
    /// How the person's desktop looks, once the window server said.
    pub look: Option<Look>,
    /// The inhibits its window server holds.
    pub inhibits: BTreeSet<u32>,
    /// Whether it is signing out, and so waits for `sign-out ready`.
    pub signing_out: bool,
    /// When it is ended, if nothing may hold its sign-out.
    pub ends_at: Option<u64>,
    /// The processes of the terminals authd started in it, the oldest
    /// first, which a window server that starts again is told of.
    pub terminals: Vec<u64>,
    /// The programs of it that were started for a launcher, the terminals
    /// among them, the one started last at the end.
    pub programs: Vec<Program>,
}

/// A program that was started for a launcher, and whose windows are that
/// launcher's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// Its process.
    pub process: u64,
    /// The launcher's ID.
    pub launcher: String,
}

impl Session {
    /// The process `process` was started for `launcher`, whatever a program
    /// of the same number was before.
    fn started(&mut self, process: u64, launcher: &str) {
        self.programs.retain(|program| program.process != process);
        if self.programs.len() == PROGRAMS_MOST {
            self.programs.remove(0);
        }
        self.programs.push(Program { process, launcher: launcher.to_owned() });
    }

    /// Its window server ended, and its keeper starts another, which knows
    /// nothing of a sign-out the first was asked for.
    fn fell(&mut self) {
        self.phase = Phase::Restarting;
        self.signing_out = false;
    }
}

/// Why a session locks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locks {
    /// The person asked: Super+L, Lock on the secure screen, `session
    /// lock`. The window server has [`GIVE_BACK_WITHIN`] to return the
    /// front.
    Asked,
    /// Another person is to sign in or unlock.
    Switch,
    /// Idle, the lid or the machine's most: the front is taken back at
    /// once.
    AtOnce,
}

/// What happened to sessiond's own holder, as the layer said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// sessiond's holder has the front (EVENT_FRONT), and the layer said
    /// nothing of the secure key with it.
    Front,
    /// The front passed to a holder over sessiond's, or to consoled
    /// (EVENT_BACK).
    Back,
    /// consoled took the front back from sessiond and all over it
    /// (EVENT_RECALLED).
    Recalled,
    /// The secure key's raise was passed to sessiond (EVENT_ATTENTION
    /// with a count of 1, after its EVENT_FRONT).
    Raised,
    /// The holder the front was lent to closed (EVENT_BORROWER_ENDED):
    /// its window server ended. An EVENT_FRONT follows unless the raise
    /// is sessiond's.
    BorrowerEnded,
}

/// A step sessiond takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// Lend the front to the session's holder, and say `front`.
    Lend(Number),
    /// Say a line on the session's link.
    Say(Number, Said),
    /// Take the front back from the holder it was lent to (RECALL).
    Recall,
    /// End the secure key's raise (ATTENTION_END).
    AttentionEnd,
    /// Tell authd the session's window server is up (`screen-ready`),
    /// and whether it starts with the system's terminal.
    Ready(Number, bool),
    /// Ask authd to end the session, forced or asked.
    End(Number, bool),
    /// Have consoled show this text console, and give it the front.
    LeaveFor(u32),
    /// Ask authd to start a terminal in the session, as its person
    /// (`screen-terminal`).
    Terminal(Number),
    /// Ask authd to start a terminal in the session that shows the actions
    /// log, or what the AI clients of a name did (`screen-terminal`).
    ActionsLog(Number, Option<String>),
    /// Ask authd to start an app in the session (`screen-app`).
    App {
        /// The session.
        number: Number,
        /// The window server's number for the request.
        serial: u32,
        /// The bundle's ID.
        id: String,
        /// How it opens.
        opens: Opens,
    },
    /// Ask authd to start what a launcher starts in the session: an app's
    /// (`screen-app`), or one of the system's (`screen-program`).
    Launch {
        /// The session.
        number: Number,
        /// The window server's number for the request.
        serial: u32,
        /// The launcher's ID.
        launcher: String,
        /// The ID of the launcher's task, if one was chosen.
        task: Option<String>,
        /// The folder a program of the system's starts in, if one was
        /// chosen.
        folder: Option<String>,
        /// How it starts.
        how: Launches,
        /// The activation token by which its window comes forward, if the
        /// window server gave one.
        activation: Option<String>,
    },
    /// Ask authd to start the command of the person's own that came with a
    /// `run` line (`screen-run`).
    Run {
        /// The session.
        number: Number,
        /// The window server's number for the request.
        serial: u32,
        /// Whether it runs in a terminal.
        terminal: bool,
        /// Whether it runs as the administrator.
        administrator: bool,
        /// The person's own launcher it is of, if it is of one.
        launcher: Option<String>,
        /// As that of [`Do::Launch`].
        activation: Option<String>,
    },
    /// Ask authd to end the program that this process is of, in the session
    /// (`end-program`).
    EndProgram(Number, u64),
    /// Have a paused program of a session's person go on (`go-on-program`).
    GoOnProgram(Number, u64),
    /// Ask authd for what the service that answers AI clients needs in the
    /// session (`screen-ai-service`).
    AiService(Number),
    /// Ask authd for the session's desktop's connection to notifyd
    /// (`screen-notifications`).
    Notifications(Number),
    /// Ask authd what the session's person's managers allow AI clients
    /// (`ai-actions`), for the window server's request of this number:
    /// every client, or, with a name, that one.
    AiActions(Number, u32, String),
    /// File an ask for a manager's yes to the AI client of this name
    /// (`ask-ai-actions`).
    AskManager(Number, String),
}

/// Why nothing is done of what a person asked in a session that is locked
/// or behind another.
const NOT_IN_FRONT: &str = "The session is not in front, or it is locked.";

/// A line of a window server that came out of turn, for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutOfTurn(pub &'static str);

/// The sessions, and the front.
#[derive(Debug, Default)]
pub struct Sessions {
    sessions: BTreeMap<Number, Session>,
    /// Whether consoled lends sessiond the graphical console now.
    stacked: bool,
    /// Whether sessiond's own holder has the front.
    in_front: bool,
    /// Whether the secure key's raise was passed to sessiond, which
    /// shows the secure screen.
    raised: bool,
    /// The session the front is lent to.
    lent: Option<Number>,
    /// Why it was asked to give it back, and when it is taken back if
    /// it has not.
    asked_back: Option<(Why, u64)>,
    /// The session the person works in, which shows when it is up and
    /// unlocked; none at the sign-in.
    chosen: Option<Number>,
    /// The text console a window server asked for, shown once it
    /// returned the front.
    console: Option<u32>,
    /// Whether the screens are off for idle: nothing is lent until the
    /// next input turns them on.
    dark: bool,
    /// The session whose prompt sessiond shows: it is not lent the
    /// front until the prompts are done ([`Sessions::prompt_done`]).
    prompting: Option<Number>,
}

impl Sessions {
    /// Whether consoled lends sessiond the graphical console.
    pub fn stacked(&self) -> bool {
        self.stacked
    }

    /// Whether sessiond's own screens are in front: its holder has the
    /// front, and no session is lent it.
    pub fn shows_own(&self) -> bool {
        self.in_front && (self.lent.is_none() || self.raised)
    }

    /// Whether the secure key's screen shows.
    pub fn raised(&self) -> bool {
        self.raised
    }

    /// The session lent the front, which has it unless sessiond is
    /// raised over it.
    pub fn lent(&self) -> Option<Number> {
        self.lent
    }

    /// The session in front, if one is: lent the front, and not asked to
    /// give it back.
    pub fn front(&self) -> Option<Number> {
        self.lent.filter(|_| self.asked_back.is_none() && !self.raised && self.stacked)
    }

    /// The session whose windows are the person's to hear: the one in
    /// front, and while the screens are off for idle, the one that shows
    /// when they turn on again, since who listens needs no picture.
    pub fn heard(&self) -> Option<Number> {
        if self.dark && self.stacked && !self.raised { self.wanted() } else { self.front() }
    }

    /// The session that is to have the front: the person's, if it is up and
    /// unlocked and no prompt shows in its place.
    fn wanted(&self) -> Option<Number> {
        self.chosen.filter(|&number| self.can_show(number) && self.prompting != Some(number))
    }

    /// Whether session `number` may show. One that signs out may still show
    /// its sheet, which asks the person about work that is not saved.
    fn can_show(&self, number: Number) -> bool {
        self.sessions.get(&number).is_some_and(|s| s.phase == Phase::Up && !s.locked)
    }

    /// The session the person works in.
    pub fn chosen(&self) -> Option<Number> {
        self.chosen
    }

    /// The session of the person at the screen: the one they work in,
    /// from its sign-in to its end, and not while it is locked, when
    /// whoever stands there need not be its person. It stays theirs under
    /// the secure screen, a prompt or a dark screen, while a text console
    /// shows and while its window server starts again.
    pub fn present(&self) -> Option<Number> {
        let session = self.sessions.get(&self.chosen?)?;
        (!session.locked && session.phase != Phase::Ending).then_some(session.number)
    }

    /// The session whose prompt sessiond shows, if it shows one.
    pub fn prompting(&self) -> Option<Number> {
        self.prompting
    }

    /// Whether a prompt of session `number` may show now: the session is
    /// the person's, up, unlocked and in front, or under the secure key's
    /// screen, or its prompts show already.
    pub fn may_prompt(&self, number: Number) -> bool {
        if self.prompting == Some(number) {
            return true;
        }
        let working = self.chosen == Some(number)
            && self.sessions.get(&number).is_some_and(|session| {
                session.phase == Phase::Up && !session.locked && !session.signing_out
            });
        let raised_over = self.raised && self.lent == Some(number);
        working && !self.dark && (self.front() == Some(number) || raised_over)
    }

    /// Session `number` has a prompt to show, at `now`: whether it may
    /// show now ([`Sessions::may_prompt`]), with the steps that bring sessiond in front for it. It
    /// may while the session is the person's, up, unlocked and in front,
    /// or under the secure key's screen, which shows it in place of the
    /// secure screen's choices; then the session is asked for the front
    /// (`give-back prompt`), and is not lent it again until
    /// [`Sessions::prompt_done`]. Otherwise it waits.
    pub fn prompt(&mut self, number: Number, now: u64) -> (bool, Vec<Do>) {
        if self.prompting == Some(number) {
            return (true, Vec::new());
        }
        if !self.may_prompt(number) {
            return (false, Vec::new());
        }
        let raised_over = self.raised && self.lent == Some(number);
        self.prompting = Some(number);
        // The raise holds the front already; else it is asked back.
        let done = if raised_over { Vec::new() } else { self.settle(now) };
        (true, done)
    }

    /// The prompts sessiond showed for a session are done, at `now`: the
    /// session is in front again, as it was.
    pub fn prompt_done(&mut self, now: u64) -> Vec<Do> {
        if self.prompting.take().is_none() {
            return Vec::new();
        }
        self.settle(now)
    }

    /// The session of `number`.
    pub fn get(&self, number: Number) -> Option<&Session> {
        self.sessions.get(&number)
    }

    /// Every session, by number.
    pub fn all(&self) -> impl Iterator<Item = &Session> {
        self.sessions.values()
    }

    /// The session of the account `name`.
    pub fn of_name(&self, name: &str) -> Option<&Session> {
        self.sessions.values().find(|session| session.name == name)
    }

    /// When [`Sessions::tick`] has something to do.
    pub fn due(&self) -> Option<u64> {
        let opening = self.sessions.values().filter_map(|session| match session.phase {
            Phase::Opening(since) => Some(since.saturating_add(UP_WITHIN)),
            Phase::Ending => None,
            Phase::Up | Phase::Restarting => session.ends_at,
        });
        // A loan asked back is taken back when its time is up, but not
        // while the raise is sessiond's, which ends it otherwise.
        let back =
            self.asked_back.filter(|_| self.lent.is_some() && !self.raised).map(|(_, at)| at);
        opening.chain(back).min()
    }

    /// authd opened session `number` for `name`, with a password typed
    /// at the sign-in at `now`: it is the session the person works in,
    /// and shows once its window server is up.
    pub fn opened(&mut self, number: Number, name: &str, now: u64) -> Vec<Do> {
        let session = Session {
            number,
            name: name.to_owned(),
            phase: Phase::Opening(now),
            locked: false,
            generation: 0,
            locking: Locking::default(),
            look: None,
            inhibits: BTreeSet::new(),
            signing_out: false,
            ends_at: None,
            terminals: Vec::new(),
            programs: Vec::new(),
        };
        self.sessions.insert(number, session);
        // Only the session the person works in is unlocked: the one they
        // worked in before locks.
        let mut done = self.lock_chosen_but(number, now);
        self.chosen = Some(number);
        done.extend(self.settle(now));
        done
    }

    /// Locks the session the person works in, if it is not `number`.
    fn lock_chosen_but(&mut self, number: Number, now: u64) -> Vec<Do> {
        match self.chosen.filter(|&chosen| chosen != number) {
            Some(chosen) => self.lock(chosen, Locks::Switch, now),
            None => Vec::new(),
        }
    }

    /// Session `number`, open from before sessiond started, whose window
    /// server connected again (section 4.16 of the design): known, and
    /// locked, since nothing says who sat at it since. `terminals` are
    /// those authd knows it started there. The window server is told of
    /// each there is, as it may have started while sessiond was away.
    pub fn adopted(&mut self, number: Number, name: &str, terminals: &[u64], now: u64) -> Vec<Do> {
        // A window server that connects again hears `locked` first, even
        // of a session that was locked before.
        let was_locked = self.sessions.get(&number).is_some_and(|session| session.locked);
        let session = self.sessions.entry(number).or_insert_with(|| Session {
            number,
            name: name.to_owned(),
            phase: Phase::Up,
            locked: false,
            generation: 0,
            locking: Locking::default(),
            look: None,
            inhibits: BTreeSet::new(),
            signing_out: false,
            ends_at: None,
            terminals: Vec::new(),
            programs: Vec::new(),
        });
        // It said `up` when it connected.
        session.phase = Phase::Up;
        // An authd that started again knows fewer of them than this does.
        for terminal in terminals {
            if !session.terminals.contains(terminal) {
                session.terminals.push(*terminal);
                session.started(*terminal, TERMINAL);
            }
        }
        let mut done = Vec::new();
        if was_locked {
            done.push(Do::Say(number, Said::Locked));
        }
        done.extend(session.terminals.iter().map(|&at| Do::Say(number, Said::Terminal(at))));
        done.extend(self.lock(number, Locks::AtOnce, now));
        done
    }

    /// authd started a terminal in session `number`, as `process`: its
    /// window server is told.
    pub fn terminal(&mut self, number: Number, process: u64) -> Vec<Do> {
        let Some(session) = self.sessions.get_mut(&number) else { return Vec::new() };
        if session.terminals.len() == TERMINALS_MOST {
            session.terminals.remove(0);
        }
        session.terminals.push(process);
        session.started(process, TERMINAL);
        vec![Do::Say(number, Said::Terminal(process))]
    }

    /// authd started the process `process` for `launcher` in session
    /// `number`. Its window server, which asked for that, knows it; another
    /// that takes its place asks ([`Says::Launchers`]).
    pub fn launched(&mut self, number: Number, process: u64, launcher: &str) {
        if let Some(session) = self.sessions.get_mut(&number) {
            session.started(process, launcher);
        }
    }

    /// Forgets the programs of session `number` that ended: one stays while
    /// its process `runs`. The number of one that ended is given to another,
    /// which is no launcher's for that.
    pub fn forget_ended(&mut self, number: Number, runs: impl Fn(u64) -> bool) {
        if let Some(session) = self.sessions.get_mut(&number) {
            session.programs.retain(|program| runs(program.process));
        }
    }

    /// What the window server of session `number` said at `now`. A line
    /// out of turn for the session's state changes nothing.
    ///
    /// # Errors
    ///
    /// Why the line is out of turn.
    pub fn said(&mut self, number: Number, says: Says, now: u64) -> Result<Vec<Do>, OutOfTurn> {
        let in_front = self.front() == Some(number);
        let Some(session) = self.sessions.get_mut(&number) else {
            return Err(OutOfTurn("no such session"));
        };
        if session.phase == Phase::Ending && !matches!(says, Says::SignOutReady) {
            return Err(OutOfTurn("the session ends"));
        }
        let mut done = Vec::new();
        match says {
            Says::Up { terminal } => match session.phase {
                Phase::Opening(_) => {
                    session.phase = Phase::Up;
                    done.push(Do::Ready(number, terminal));
                }
                Phase::Restarting => {
                    session.phase = Phase::Up;
                    // The window server started again knows nothing of
                    // the lock, nor of the terminals.
                    if session.locked {
                        done.push(Do::Say(number, Said::Locked));
                    }
                    let known = session.terminals.iter();
                    done.extend(known.map(|&at| Do::Say(number, Said::Terminal(at))));
                }
                Phase::Up | Phase::Ending => return Err(OutOfTurn("up while up")),
            },
            // It has yet to say `up`, and nothing of the front follows. The
            // window server before it may have ended behind another session,
            // where nothing says so.
            Says::Launchers => {
                let known = session.programs.iter().cloned();
                let said = known.map(|Program { process, launcher }| {
                    Do::Say(number, Said::Launcher { process, launcher })
                });
                return Ok(said.chain([Do::Say(number, Said::LaunchersDone)]).collect());
            }
            Says::Look(look) => session.look = Some(look),
            Says::Settings { lock_after, lock_on_lid } => {
                session.locking = Locking { lock_after, lock_on_lid };
            }
            Says::Inhibit { id, .. } => {
                // A window server's inhibits are few; more than many is
                // a fault, and holds nothing more.
                if session.inhibits.len() >= INHIBITS_MOST {
                    return Err(OutOfTurn("too many inhibits"));
                }
                session.inhibits.insert(id);
            }
            Says::Uninhibit(id) => {
                session.inhibits.remove(&id);
            }
            // What the person asks of the session in front, and of no
            // other: a window server behind hears no keys.
            Says::Lock | Says::Switch | Says::Console(_) | Says::Terminal | Says::ActionsLog(_)
                if !in_front =>
            {
                return Err(OutOfTurn("asked while not in front"));
            }
            // In front is unlocked; a lock is taken as asked first.
            Says::Terminal | Says::ActionsLog(_) if session.locked => {
                return Err(OutOfTurn("asked while locked"));
            }
            Says::Terminal => return Ok(vec![Do::Terminal(number)]),
            Says::ActionsLog(client) => return Ok(vec![Do::ActionsLog(number, client)]),
            // An AI client's call may start an app while the person is
            // away; its window server says when a client may act.
            Says::App { serial, id, opens } => {
                return Ok(vec![Do::App { number, serial, id, opens }]);
            }
            // Asked before the window server heard that the session was
            // locked or left, so it is answered and not out of turn.
            Says::Launch { serial, .. } | Says::Run { serial, .. }
                if !in_front || session.locked =>
            {
                let process = Err(NOT_IN_FRONT.to_owned());
                return Ok(vec![Do::Say(number, Said::Started { serial, process })]);
            }
            Says::Launch { serial, launcher, task, folder, how, activation } => {
                let launch = Do::Launch { number, serial, launcher, task, folder, how, activation };
                return Ok(vec![launch]);
            }
            Says::Run { serial, terminal, administrator, launcher, activation } => {
                let run = Do::Run { number, serial, terminal, administrator, launcher, activation };
                return Ok(vec![run]);
            }
            // The person's press on the box over its window, which may have
            // come just before a lock, too.
            Says::EndProgram(process) if !in_front || session.locked => {
                let why = NOT_IN_FRONT.to_owned();
                return Ok(vec![Do::Say(number, Said::NotEnded { process, why })]);
            }
            Says::EndProgram(process) => return Ok(vec![Do::EndProgram(number, process)]),
            Says::GoOnProgram(process) if !in_front || session.locked => {
                let why = NOT_IN_FRONT.to_owned();
                return Ok(vec![Do::Say(number, Said::NotGoneOn { process, why })]);
            }
            Says::GoOnProgram(process) => return Ok(vec![Do::GoOnProgram(number, process)]),
            Says::AiService => return Ok(vec![Do::AiService(number)]),
            // Asked as the desktop starts, which is before it is in front.
            Says::Notifications => return Ok(vec![Do::Notifications(number)]),
            Says::AiActions(serial, client) => {
                return Ok(vec![Do::AiActions(number, serial, client)]);
            }
            Says::AskManager(client) => return Ok(vec![Do::AskManager(number, client)]),
            Says::Lock => return Ok(self.lock(number, Locks::Asked, now)),
            Says::Switch => return Ok(self.switch(now)),
            Says::Console(console) if CONSOLES.contains(&console) => {
                self.console = Some(console);
                self.asked_back = Some((Why::Console, now + GIVE_BACK_WITHIN));
                done.push(Do::Say(number, Said::GiveBack(Why::Console)));
            }
            Says::Console(_) => return Err(OutOfTurn("no such text console")),
            Says::SignOutReady if session.signing_out => {
                session.signing_out = false;
                session.phase = Phase::Ending;
                done.push(Do::End(number, false));
            }
            // The person's Cancel may cross a sign-out that nothing may
            // hold, which goes on.
            Says::SignOutCanceled if session.signing_out => {
                session.signing_out = session.ends_at.is_some();
            }
            // Its sheet asks the person, who takes the time they need.
            Says::SignOutHeld if session.signing_out => {}
            Says::SignOutReady | Says::SignOutHeld | Says::SignOutCanceled => {
                return Err(OutOfTurn("no sign-out was asked"));
            }
            // sessiond's prompts take these, before the session table
            // hears the rest.
            Says::Verify { .. }
            | Says::WhoAsked { .. }
            | Says::Picture
            | Says::Brightness(_)
            | Says::Volume(_)
            | Says::Sleep
            | Says::Reader => {
                return Err(OutOfTurn("not the table's"));
            }
        }
        done.extend(self.settle(now));
        Ok(done)
    }

    /// Locks session `number` for `why` at `now`. A session that is
    /// locked already stays as it is, but for one in front, which is
    /// asked for the front again.
    pub fn lock(&mut self, number: Number, why: Locks, now: u64) -> Vec<Do> {
        let Some(session) = self.sessions.get_mut(&number) else { return Vec::new() };
        let mut done = Vec::new();
        if !session.locked {
            session.locked = true;
            session.generation += 1;
            done.push(Do::Say(number, Said::Locked));
        }
        if self.lent == Some(number) && !self.raised {
            let give_back = match why {
                Locks::Asked => Some(Why::Lock),
                Locks::Switch => Some(Why::Switch),
                Locks::AtOnce => None,
            };
            done.extend(self.take_back(give_back, now));
        }
        done.extend(self.settle(now));
        done
    }

    /// The person asked to switch to another person at `now`: the
    /// session they work in locks, and the tiles show.
    pub fn switch(&mut self, now: u64) -> Vec<Do> {
        let mut done = Vec::new();
        if let Some(chosen) = self.chosen.take() {
            done.extend(self.lock(chosen, Locks::Switch, now));
        }
        done.extend(self.settle(now));
        done
    }

    /// The person chose session `number` at the tiles: its panel shows,
    /// and its password unlocks it.
    pub fn choose(&mut self, number: Option<Number>, now: u64) -> Vec<Do> {
        let mut done = Vec::new();
        if let Some(chosen) = self.chosen.filter(|&chosen| Some(chosen) != number) {
            done.extend(self.lock(chosen, Locks::Switch, now));
        }
        self.chosen = number.filter(|number| self.sessions.contains_key(number));
        done.extend(self.settle(now));
        done
    }

    /// The generation of session `number`'s lock, which an unlock asked
    /// of authd now is for.
    pub fn generation(&self, number: Number) -> Option<u64> {
        self.sessions.get(&number).map(|session| session.generation)
    }

    /// authd said the password for session `number`'s lock of
    /// `generation` was right, at `now`. Nothing happens if the session
    /// was locked again since, or ends: a late answer never opens a
    /// lock it was not for.
    pub fn unlocked(&mut self, number: Number, generation: u64, now: u64) -> Vec<Do> {
        let Some(session) = self.sessions.get_mut(&number) else { return Vec::new() };
        if session.generation != generation || !session.locked || session.phase == Phase::Ending {
            return Vec::new();
        }
        session.locked = false;
        let mut done = vec![Do::Say(number, Said::Unlocked)];
        done.extend(self.lock_chosen_but(number, now));
        self.chosen = Some(number);
        done.extend(self.settle(now));
        done
    }

    /// Session `number` is to sign out, from `now` on. The window server
    /// says `sign-out ready` when it may end. Nothing holds a `forced`
    /// sign-out: the session ends [`FORCED_WITHIN`] later at the latest.
    pub fn sign_out(&mut self, number: Number, forced: bool, now: u64) -> Vec<Do> {
        let Some(session) = self.sessions.get_mut(&number) else { return Vec::new() };
        if session.phase == Phase::Ending {
            return Vec::new();
        }
        if session.phase != Phase::Up {
            // No window server to ask: it ends as it is.
            session.phase = Phase::Ending;
            return vec![Do::End(number, forced)];
        }
        session.signing_out = true;
        if forced && session.ends_at.is_none() {
            session.ends_at = Some(now.saturating_add(FORCED_WITHIN));
        }
        vec![Do::Say(number, Said::SignOut { forced })]
    }

    /// Session `number` is to end at once, as one does whose window
    /// server never came up, or whose programs are paused and so can save
    /// nothing.
    pub fn end(&mut self, number: Number, now: u64) -> Vec<Do> {
        let Some(session) = self.sessions.get_mut(&number) else { return Vec::new() };
        if session.phase == Phase::Ending {
            return Vec::new();
        }
        session.phase = Phase::Ending;
        let mut done = vec![Do::End(number, true)];
        done.extend(self.settle(now));
        done
    }

    /// Session `number` ended: authd said so, or its link hung up after
    /// its keeper ended. The sign-in shows in its place.
    pub fn ended(&mut self, number: Number, now: u64) -> Vec<Do> {
        if self.sessions.remove(&number).is_none() {
            return Vec::new();
        }
        if self.chosen == Some(number) {
            self.chosen = None;
        }
        if self.lent == Some(number) {
            // The kernel gives the front back when the holder ends; until
            // then it stays lent, and is taken back now.
            self.asked_back = Some((Why::Lock, now));
        }
        self.settle(now)
    }

    /// What the layer said of sessiond's holder at `now`.
    pub fn layer(&mut self, said: Layer, now: u64) -> Vec<Do> {
        let mut done = Vec::new();
        match said {
            // A raised holder is in front already: nothing passed.
            Layer::Front if self.raised => return done,
            Layer::Front => {
                self.stacked = true;
                self.in_front = true;
                if let Some(number) = self.lent.take() {
                    let asked = self.asked_back.take();
                    if asked.is_none()
                        && let Some(session) = self.sessions.get_mut(&number)
                        && session.phase == Phase::Up
                    {
                        // Returned unasked: the window server ended, and
                        // its keeper starts another.
                        session.fell();
                    }
                }
                self.asked_back = None;
                if let Some(console) = self.console.take() {
                    self.stacked = false;
                    self.in_front = false;
                    done.push(Do::LeaveFor(console));
                    return done;
                }
            }
            Layer::Back => {
                self.in_front = false;
                self.raised = false;
            }
            Layer::BorrowerEnded => {
                // The window server's holder closed: the loan is over,
                // and its keeper starts another, which says `up`.
                if let Some(number) = self.lent.take()
                    && self.asked_back.take().is_none()
                    && let Some(session) = self.sessions.get_mut(&number)
                    && session.phase == Phase::Up
                {
                    session.fell();
                }
                self.asked_back = None;
            }
            Layer::Recalled => {
                // consoled took everything back: whoever was lent is
                // over sessiond no more, and is locked, since the secure
                // key was pressed again or sessiond did not answer.
                let lent = self.lent.take();
                (self.stacked, self.in_front, self.raised, self.asked_back) =
                    (false, false, false, None);
                self.console = None;
                if let Some(number) = lent {
                    done.extend(self.lock(number, Locks::AtOnce, now));
                }
                return done;
            }
            Layer::Raised => {
                self.stacked = true;
                self.in_front = true;
                self.raised = true;
            }
        }
        done.extend(self.settle(now));
        done
    }

    /// The screens turn off for idle at `now`, or on again: while they
    /// are off, sessiond holds the front, and the key that turns them on
    /// reaches no session. On again, the session in front before is lent
    /// the front again, unless it was locked meanwhile.
    pub fn set_dark(&mut self, dark: bool, now: u64) -> Vec<Do> {
        self.dark = dark;
        if dark {
            return self.take_back(None, now);
        }
        self.settle(now)
    }

    /// Lending the front to session `number` failed: sessiond is still in
    /// front, and the session is not lent the front again until its
    /// window server says `up` once more.
    pub fn lend_failed(&mut self, number: Number) {
        if self.lent == Some(number) {
            (self.lent, self.asked_back, self.in_front) = (None, None, true);
        }
        if let Some(session) = self.sessions.get_mut(&number)
            && session.phase == Phase::Up
        {
            session.fell();
        }
    }

    /// Whether the screens are off for idle.
    pub fn dark(&self) -> bool {
        self.dark
    }

    /// sessiond gave the screens back to consoled for a text console:
    /// it stands in the graphical console no more until consoled lends
    /// it again.
    pub fn left(&mut self) {
        (self.stacked, self.in_front, self.raised) = (false, false, false);
    }

    /// The secure screen is done at `now`: with `lock` the session lent
    /// the front locks (taken back at once, while the raise stands), and
    /// with `switch` the tiles show; otherwise the session is in front
    /// as it was.
    pub fn secure_done(&mut self, lock: bool, switch: bool) -> Vec<Do> {
        if !self.raised {
            return Vec::new();
        }
        let mut done = Vec::new();
        if let Some(chosen) = self.chosen.filter(|_| lock || switch) {
            if let Some(session) = self.sessions.get_mut(&chosen).filter(|s| !s.locked) {
                session.locked = true;
                session.generation += 1;
                done.push(Do::Say(chosen, Said::Locked));
            }
            if switch {
                self.chosen = None;
            }
        }
        // The raised holder takes the front back before it ends the
        // raise, so that the window server never reads a key between: on
        // a lock or a switch, and from a session that locked or is no
        // longer the person's while the secure screen showed.
        let stays = |sessions: &Sessions, lent: Number| {
            sessions.chosen == Some(lent) && sessions.sessions.get(&lent).is_some_and(|s| !s.locked)
        };
        if let Some(lent) = self.lent
            && (lock || switch || !stays(self, lent))
        {
            done.push(Do::Recall);
            (self.lent, self.asked_back) = (None, None);
        }
        done.push(Do::AttentionEnd);
        self.raised = false;
        // What the layer says next puts sessiond in front or the session
        // over it: until then nothing is lent.
        self.in_front = self.lent.is_none();
        done
    }

    /// Does what is due at `now`: takes the front back from a window
    /// server that did not return it in time, and ends a session whose
    /// window server never came up.
    pub fn tick(&mut self, now: u64) -> Vec<Do> {
        let mut done = Vec::new();
        if self.lent.is_none() {
            self.asked_back = None;
        }
        if let Some((_, at)) = self.asked_back
            && at <= now
            && self.lent.is_some()
            && !self.raised
        {
            done.push(Do::Recall);
            // The layer says EVENT_FRONT, which ends the loan.
            self.asked_back = Some((Why::Lock, u64::MAX));
        }
        let over = self.sessions.values().filter(|s| s.ends_at.is_some_and(|at| at <= now));
        let over: Vec<Number> = over.map(|s| s.number).collect();
        for number in self.late(now).into_iter().map(|(number, _)| number).chain(over) {
            done.extend(self.end(number, now));
        }
        done
    }

    /// The sessions whose window server did not say `up` within
    /// [`UP_WITHIN`] by `now`, and their accounts' names: the next
    /// [`Sessions::tick`] ends them (SES-102).
    pub fn late(&self, now: u64) -> Vec<(Number, String)> {
        self.sessions
            .values()
            .filter(|s| matches!(s.phase, Phase::Opening(since) if since + UP_WITHIN <= now))
            .map(|s| (s.number, s.name.clone()))
            .collect()
    }

    /// Asks the window server lent the front for it back, for `why`, or
    /// takes it back at once with none. Not while the secure key's raise
    /// is sessiond's: the layer takes nothing back through a raised
    /// holder, and the raise's end settles who is in front.
    fn take_back(&mut self, why: Option<Why>, now: u64) -> Vec<Do> {
        if self.raised {
            return Vec::new();
        }
        if self.lent.is_none() || self.asked_back.is_some() {
            return Vec::new();
        }
        let Some(number) = self.lent else { return Vec::new() };
        match why {
            Some(why) => {
                self.asked_back = Some((why, now + GIVE_BACK_WITHIN));
                vec![Do::Say(number, Said::GiveBack(why))]
            }
            None => {
                self.asked_back = Some((Why::Lock, u64::MAX));
                vec![Do::Recall]
            }
        }
    }

    /// The step that brings who is in front closer to who should be.
    fn settle(&mut self, now: u64) -> Vec<Do> {
        let signing_out = |sessions: &Sessions, number: &Number| {
            sessions.sessions.get(number).is_some_and(|s| s.signing_out)
        };
        // A prompt shows only for the person's session while it works:
        // one that locked, signs out or is no longer theirs has its prompts
        // wait again.
        if let Some(prompting) = self.prompting
            && (self.chosen != Some(prompting)
                || !self.can_show(prompting)
                || signing_out(self, &prompting))
        {
            self.prompting = None;
        }
        if !self.stacked || self.raised || self.dark {
            return Vec::new();
        }
        match (self.lent, self.wanted()) {
            (Some(lent), wanted) if wanted != Some(lent) => {
                let why = match self.sessions.get(&lent) {
                    Some(session) if session.locked => Why::Lock,
                    _ if self.prompting == Some(lent) => Why::Prompt,
                    _ => Why::Switch,
                };
                self.take_back(Some(why), now)
            }
            (None, Some(wanted)) if self.in_front => {
                self.lent = Some(wanted);
                self.in_front = false;
                vec![Do::Lend(wanted), Do::Say(wanted, Said::Front)]
            }
            _ => Vec::new(),
        }
    }
}

/// How many inhibits a window server may hold at once.
const INHIBITS_MOST: usize = 64;

/// How many of its terminals a session remembers, the newest.
const TERMINALS_MOST: usize = 256;

/// How many of the programs started for a launcher a session remembers, the
/// newest: as many as a window server lets connect at a time.
const PROGRAMS_MOST: usize = 256;

/// The launcher of the system's terminal.
const TERMINAL: &str = "terminal";

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000_000;

    /// Sessions over consoled, with sessiond in front.
    fn standing() -> Sessions {
        let mut sessions = Sessions::default();
        assert_eq!(sessions.layer(Layer::Front, 0), []);
        assert!(sessions.shows_own());
        sessions
    }

    /// `standing`, with ana's session 40 open, up and in front.
    fn ana_in_front() -> Sessions {
        let mut sessions = standing();
        assert_eq!(sessions.opened(40, "ana", S), []);
        assert_eq!(
            sessions.said(40, Says::Up { terminal: false }, 2 * S).unwrap(),
            [Do::Ready(40, false), Do::Lend(40), Do::Say(40, Said::Front)]
        );
        assert_eq!(sessions.layer(Layer::Back, 2 * S), []);
        assert_eq!(sessions.front(), Some(40));
        sessions
    }

    #[test]
    fn a_prompt_takes_the_front_from_its_session_until_it_is_done() {
        let mut sessions = ana_in_front();
        let (shows, done) = sessions.prompt(40, 10 * S);
        assert!(shows);
        assert_eq!(done, [Do::Say(40, Said::GiveBack(Why::Prompt))]);
        assert_eq!(sessions.prompting(), Some(40));
        // Asked again while it shows: nothing more.
        assert_eq!(sessions.prompt(40, 10 * S), (true, Vec::new()));
        // The window server gives the front back: sessiond shows the
        // prompt, and the session is not lent the front.
        assert_eq!(sessions.layer(Layer::Front, 10 * S + 1), []);
        assert!(sessions.shows_own());
        assert_eq!(sessions.get(40).unwrap().phase, Phase::Up);
        assert_eq!(sessions.prompt_done(11 * S), [Do::Lend(40), Do::Say(40, Said::Front)]);
        assert_eq!(sessions.prompting(), None);
        assert_eq!(sessions.prompt_done(12 * S), []);
    }

    #[test]
    fn a_prompt_waits_while_its_session_is_locked_or_not_in_front() {
        let mut sessions = ana_in_front();
        sessions.lock(40, Locks::AtOnce, 10 * S);
        sessions.layer(Layer::Front, 10 * S);
        assert_eq!(sessions.prompt(40, 11 * S), (false, Vec::new()));
        // Another session's prompt never shows over this one.
        let mut sessions = ana_in_front();
        assert_eq!(sessions.prompt(41, 11 * S), (false, Vec::new()));
        // Nor one while the screens are off.
        sessions.set_dark(true, 12 * S);
        sessions.layer(Layer::Front, 12 * S);
        assert_eq!(sessions.prompt(40, 13 * S), (false, Vec::new()));
    }

    #[test]
    fn a_session_that_locks_under_its_prompt_has_it_wait_again() {
        let mut sessions = ana_in_front();
        sessions.prompt(40, 10 * S);
        sessions.layer(Layer::Front, 10 * S + 1);
        sessions.lock(40, Locks::AtOnce, 20 * S);
        assert_eq!(sessions.prompting(), None);
        // Its unlock brings the session back, and the prompt may show
        // again once it is in front.
        let generation = sessions.generation(40).unwrap();
        let done = sessions.unlocked(40, generation, 21 * S);
        assert_eq!(done, [Do::Say(40, Said::Unlocked), Do::Lend(40), Do::Say(40, Said::Front)]);
    }

    #[test]
    fn under_the_secure_key_a_prompt_shows_without_asking_for_the_front() {
        let mut sessions = ana_in_front();
        assert_eq!(sessions.layer(Layer::Raised, 10 * S), []);
        assert_eq!(sessions.prompt(40, 10 * S), (true, Vec::new()));
        // Done, then the raise ends: the session is in front as it was.
        assert_eq!(sessions.prompt_done(11 * S), []);
        assert_eq!(sessions.secure_done(false, false), [Do::AttentionEnd]);
        assert_eq!(sessions.lent(), Some(40));
    }

    #[test]
    fn a_session_is_lent_the_front_once_its_window_server_is_up() {
        let sessions = ana_in_front();
        assert!(!sessions.shows_own());
        assert_eq!(sessions.get(40).unwrap().phase, Phase::Up);
    }

    #[test]
    fn a_lock_asks_for_the_front_back_and_takes_it_after_500_ms() {
        let mut sessions = ana_in_front();
        let done = sessions.said(40, Says::Lock, 10 * S).unwrap();
        assert_eq!(done, [Do::Say(40, Said::Locked), Do::Say(40, Said::GiveBack(Why::Lock))]);
        assert_eq!(sessions.front(), None);
        assert_eq!(sessions.due(), Some(10 * S + GIVE_BACK_WITHIN));
        assert_eq!(sessions.tick(10 * S + GIVE_BACK_WITHIN - 1), []);
        assert_eq!(sessions.tick(10 * S + GIVE_BACK_WITHIN), [Do::Recall]);
        // Asked once: the next ticks do nothing more.
        assert_eq!(sessions.tick(11 * S), []);
        assert_eq!(sessions.layer(Layer::Front, 11 * S), []);
        assert!(sessions.shows_own());
        assert_eq!(sessions.get(40).unwrap().phase, Phase::Up);
    }

    #[test]
    fn a_window_server_that_returns_the_front_in_time_is_not_recalled() {
        let mut sessions = ana_in_front();
        sessions.said(40, Says::Lock, 10 * S).unwrap();
        assert_eq!(sessions.layer(Layer::Front, 10 * S + 1), []);
        assert_eq!(sessions.tick(20 * S), []);
        assert_eq!(sessions.due(), None);
    }

    #[test]
    fn idle_takes_the_front_back_at_once() {
        let mut sessions = ana_in_front();
        let done = sessions.lock(40, Locks::AtOnce, 10 * S);
        assert_eq!(done, [Do::Say(40, Said::Locked), Do::Recall]);
    }

    #[test]
    fn only_the_right_password_for_the_last_lock_unlocks() {
        let mut sessions = ana_in_front();
        sessions.lock(40, Locks::AtOnce, 10 * S);
        sessions.layer(Layer::Front, 10 * S);
        let asked_for = sessions.generation(40).unwrap();
        // The lid closed again while authd checked the password. It was
        // locked already: the generation is the same, and the answer
        // that comes is for it.
        sessions.lock(40, Locks::AtOnce, 11 * S);
        assert_eq!(sessions.generation(40), Some(asked_for));
        let done = sessions.unlocked(40, asked_for, 12 * S);
        assert_eq!(done, [Do::Say(40, Said::Unlocked), Do::Lend(40), Do::Say(40, Said::Front)]);
        // An unlock that arrives after a new lock opens nothing.
        sessions.layer(Layer::Back, 12 * S);
        sessions.lock(40, Locks::AtOnce, 13 * S);
        assert_eq!(sessions.unlocked(40, asked_for, 14 * S), []);
        assert_eq!(sessions.layer(Layer::Front, 20 * S), []);
        assert!(sessions.shows_own());
    }

    #[test]
    fn switching_locks_the_session_in_front_and_shows_the_tiles() {
        let mut sessions = ana_in_front();
        let done = sessions.said(40, Says::Switch, 10 * S).unwrap();
        assert_eq!(done, [Do::Say(40, Said::Locked), Do::Say(40, Said::GiveBack(Why::Switch))]);
        assert_eq!(sessions.chosen(), None);
        sessions.layer(Layer::Front, 10 * S);
        // Ben signs in beside her.
        assert_eq!(sessions.opened(41, "ben", 11 * S), []);
        let done = sessions.said(41, Says::Up { terminal: false }, 12 * S).unwrap();
        assert_eq!(done, [Do::Ready(41, false), Do::Lend(41), Do::Say(41, Said::Front)]);
        sessions.layer(Layer::Back, 12 * S);
        // Ben switches back to ana, whose password unlocks her session.
        sessions.said(41, Says::Switch, 13 * S).unwrap();
        sessions.layer(Layer::Front, 13 * S);
        assert_eq!(sessions.choose(Some(40), 14 * S), []);
        let generation = sessions.generation(40).unwrap();
        let done = sessions.unlocked(40, generation, 15 * S);
        assert_eq!(done, [Do::Say(40, Said::Unlocked), Do::Lend(40), Do::Say(40, Said::Front)]);
        assert!(sessions.get(41).unwrap().locked);
    }

    #[test]
    fn a_borrower_that_ends_in_front_waits_for_its_next_window_server() {
        let mut sessions = ana_in_front();
        // The layer says the borrower ended, then gives sessiond the
        // front: nothing is lent until the keeper's next server is up.
        assert_eq!(sessions.layer(Layer::BorrowerEnded, 10 * S), []);
        assert_eq!(sessions.layer(Layer::Front, 10 * S), []);
        assert_eq!(sessions.get(40).unwrap().phase, Phase::Restarting);
        assert_eq!((sessions.lent(), sessions.due()), (None, None));
        let done = sessions.said(40, Says::Up { terminal: false }, 11 * S).unwrap();
        assert_eq!(done, [Do::Lend(40), Do::Say(40, Said::Front)]);
    }

    #[test]
    fn a_lend_that_fails_leaves_sessiond_in_front() {
        let mut sessions = standing();
        sessions.opened(40, "ana", S);
        sessions.said(40, Says::Up { terminal: false }, 2 * S).unwrap();
        sessions.lend_failed(40);
        assert!(sessions.shows_own());
        assert_eq!(sessions.get(40).unwrap().phase, Phase::Restarting);
        assert_eq!(sessions.due(), None);
    }

    #[test]
    fn a_window_server_that_starts_again_hears_of_the_terminals_there_are() {
        let mut sessions = standing();
        sessions.opened(40, "ana", S);
        let done = sessions.said(40, Says::Up { terminal: true }, 2 * S).unwrap();
        assert_eq!(done[0], Do::Ready(40, true));
        assert_eq!(sessions.terminal(40, 812), [Do::Say(40, Said::Terminal(812))]);
        assert_eq!(sessions.terminal(40, 900), [Do::Say(40, Said::Terminal(900))]);
        assert_eq!(sessions.terminal(41, 901), []);
        sessions.lend_failed(40);
        let done = sessions.said(40, Says::Up { terminal: true }, 3 * S).unwrap();
        let told = [Do::Say(40, Said::Terminal(812)), Do::Say(40, Said::Terminal(900))];
        assert_eq!(done[..2], told);
        assert!(!done.contains(&Do::Ready(40, true)));
        for process in 0..2 * TERMINALS_MOST as u64 {
            sessions.terminal(40, 1000 + process);
        }
        assert_eq!(sessions.get(40).unwrap().terminals.len(), TERMINALS_MOST);
    }

    /// What a window server of session 40 that asks which programs were
    /// started for a launcher hears before it is told that this is all.
    fn launchers(sessions: &mut Sessions) -> Vec<(u64, String)> {
        let mut done = sessions.said(40, Says::Launchers, 5 * S).unwrap();
        assert_eq!(done.pop(), Some(Do::Say(40, Said::LaunchersDone)));
        let told = done.into_iter().map(|done| match done {
            Do::Say(40, Said::Launcher { process, launcher }) => (process, launcher),
            other => panic!("{other:?}"),
        });
        told.collect()
    }

    fn of(programs: &[(u64, &str)]) -> Vec<(u64, String)> {
        programs.iter().map(|&(process, launcher)| (process, launcher.to_owned())).collect()
    }

    #[test]
    fn a_window_server_that_starts_again_hears_before_it_is_up_what_each_program_was_started_for() {
        let mut sessions = ana_in_front();
        assert_eq!(launchers(&mut sessions), []);
        sessions.launched(40, 812, "settings");
        sessions.terminal(40, 813);
        // One of the person's own that runs in a terminal is that launcher's.
        sessions.terminal(40, 814);
        sessions.launched(40, 814, "own/backup");
        sessions.launched(41, 815, "settings");
        let known = of(&[(812, "settings"), (813, "terminal"), (814, "own/backup")]);
        assert_eq!(launchers(&mut sessions), known);
        // It is not up yet, and is lent the front only once it says so.
        sessions.layer(Layer::BorrowerEnded, 3 * S);
        sessions.layer(Layer::Front, 3 * S);
        assert_eq!(launchers(&mut sessions), known);
        let done = sessions.said(40, Says::Up { terminal: false }, 6 * S).unwrap();
        assert!(done.ends_with(&[Do::Lend(40), Do::Say(40, Said::Front)]), "{done:?}");
    }

    #[test]
    fn a_program_that_ended_is_forgotten_and_its_number_is_the_next_one_s() {
        let mut sessions = ana_in_front();
        sessions.launched(40, 812, "settings");
        sessions.launched(40, 813, "help");
        sessions.forget_ended(40, |process| process != 812);
        assert_eq!(launchers(&mut sessions), of(&[(813, "help")]));
        sessions.launched(40, 813, "settings");
        assert_eq!(launchers(&mut sessions), of(&[(813, "settings")]));
        for process in 0..2 * PROGRAMS_MOST as u64 {
            sessions.launched(40, 1000 + process, "settings");
        }
        let known = launchers(&mut sessions);
        assert_eq!(known.len(), PROGRAMS_MOST);
        assert_eq!(known.last().unwrap().0, 999 + 2 * PROGRAMS_MOST as u64);
    }

    #[test]
    fn only_the_session_chosen_stays_unlocked() {
        let mut sessions = ana_in_front();
        // A sign-in that authd answers late, after ana's session came to
        // the front, locks hers: the new session is the one chosen.
        let done = sessions.opened(41, "ben", 10 * S);
        assert_eq!(done, [Do::Say(40, Said::Locked), Do::Say(40, Said::GiveBack(Why::Switch))]);
        assert!(sessions.get(40).unwrap().locked);
        assert_eq!(sessions.chosen(), Some(41));
    }

    #[test]
    fn a_person_is_at_the_screen_from_their_sign_in_until_it_locks_or_ends() {
        let mut sessions = standing();
        assert_eq!(sessions.present(), None);
        sessions.opened(40, "ana", S);
        assert_eq!(sessions.present(), Some(40), "as the session starts");
        let mut sessions = ana_in_front();
        // Under the secure screen, a prompt and dark screens it is hers.
        sessions.layer(Layer::Raised, 3 * S);
        assert_eq!(sessions.present(), Some(40));
        let mut sessions = ana_in_front();
        sessions.set_dark(true, 3 * S);
        assert_eq!(sessions.present(), Some(40));
        sessions.set_dark(false, 4 * S);
        sessions.lock(40, Locks::Asked, 5 * S);
        assert_eq!(sessions.present(), None);
        let generation = sessions.generation(40).unwrap();
        sessions.unlocked(40, generation, 6 * S);
        assert_eq!(sessions.present(), Some(40));
        sessions.end(40, 7 * S);
        assert_eq!(sessions.present(), None);
    }

    #[test]
    fn who_signs_in_after_another_is_the_one_at_the_screen() {
        let mut sessions = ana_in_front();
        sessions.opened(41, "ben", 3 * S);
        assert_eq!(sessions.present(), Some(41));
        sessions.switch(4 * S);
        assert_eq!(sessions.present(), None, "the tiles show");
        // Chosen at the tiles, but the password is not typed yet.
        sessions.choose(Some(40), 5 * S);
        assert_eq!(sessions.present(), None);
        let generation = sessions.generation(40).unwrap();
        sessions.unlocked(40, generation, 6 * S);
        assert_eq!(sessions.present(), Some(40));
    }

    #[test]
    fn a_window_server_behind_or_locked_is_not_heard_asking() {
        let mut sessions = ana_in_front();
        // A terminal is the session in front's, started as its person.
        assert_eq!(sessions.said(40, Says::Terminal, 2 * S), Ok(vec![Do::Terminal(40)]));
        for of in [None, Some("Assistant".to_owned())] {
            let says = Says::ActionsLog(of.clone());
            assert_eq!(sessions.said(40, says, 2 * S), Ok(vec![Do::ActionsLog(40, of)]));
        }
        sessions.opened(41, "ben", 3 * S);
        sessions.said(41, Says::Up { terminal: false }, 4 * S).unwrap();
        let log = Says::ActionsLog(None);
        for says in [Says::Lock, Says::Switch, Says::Console(2), Says::Terminal, log] {
            assert!(sessions.said(41, says, 5 * S).is_err());
        }
        // An AI client's call goes on while the person is elsewhere.
        let app = Says::App { serial: 3, id: "org.dukovo.notes".into(), opens: Opens::Behind };
        let started =
            Do::App { number: 40, serial: 3, id: "org.dukovo.notes".into(), opens: Opens::Behind };
        assert_eq!(sessions.said(40, app, 5 * S), Ok(vec![started]));
        assert_eq!(sessions.said(40, Says::AiService, 5 * S), Ok(vec![Do::AiService(40)]));
        // Its desktop shows what comes meanwhile once the person is back.
        let asks = Ok(vec![Do::Notifications(40)]);
        assert_eq!(sessions.said(40, Says::Notifications, 5 * S), asks);
        let rule = Says::AiActions(4, String::new());
        let asks = Do::AiActions(40, 4, String::new());
        assert_eq!(sessions.said(40, rule, 5 * S), Ok(vec![asks]));
        let rule = Says::AiActions(5, "claw".into());
        let asks = Do::AiActions(40, 5, "claw".into());
        assert_eq!(sessions.said(40, rule, 5 * S), Ok(vec![asks]));
        let ask = Says::AskManager("Desk Helper".into());
        let asks = Do::AskManager(40, "Desk Helper".into());
        assert_eq!(sessions.said(40, ask, 5 * S), Ok(vec![asks]));
        assert!(sessions.said(40, Says::Console(7), 5 * S).is_err());
        assert!(sessions.said(40, Says::Up { terminal: false }, 5 * S).is_err());
        assert!(sessions.said(40, Says::SignOutReady, 5 * S).is_err());
        assert!(sessions.said(99, Says::Up { terminal: false }, 5 * S).is_err());
        sessions.lock(40, Locks::Asked, 6 * S);
        assert!(sessions.said(40, Says::Console(2), 6 * S).is_err());
        assert!(sessions.said(40, Says::Terminal, 6 * S).is_err());
        // What changes nothing of the front is heard from any session.
        assert!(
            sessions.said(41, Says::Settings { lock_after: 60, lock_on_lid: false }, 7 * S).is_ok()
        );
        assert_eq!(sessions.get(41).unwrap().locking.lock_after, 60);
    }

    #[test]
    fn a_launcher_starts_in_the_session_in_front_and_any_other_hears_why_not() {
        let mut sessions = ana_in_front();
        let (launcher, how) = ("logs".to_owned(), Launches::InFront);
        let activation = Some("a1".to_owned());
        let (task, folder) = (Some("boot".to_owned()), Some("/volumes/stick".to_owned()));
        let launch = Says::Launch {
            serial: 2,
            launcher: launcher.clone(),
            task: task.clone(),
            folder: folder.clone(),
            how,
            activation: activation.clone(),
        };
        let number = 40;
        let asks = Do::Launch { number, serial: 2, launcher, task, folder, how, activation };
        assert_eq!(sessions.said(40, launch.clone(), 2 * S), Ok(vec![asks]));
        // So does a command of the person's own.
        let (terminal, administrator) = (false, false);
        let (launcher, activation) = (Some("own/backup".to_owned()), Some("a2".to_owned()));
        let run = Says::Run {
            serial: 2,
            terminal,
            administrator,
            launcher: launcher.clone(),
            activation: activation.clone(),
        };
        let asks = Do::Run { number, serial: 2, terminal, administrator, launcher, activation };
        assert_eq!(sessions.said(40, run.clone(), 2 * S), Ok(vec![asks]));
        let refused = |told: Result<Vec<Do>, OutOfTurn>, of: Number| {
            let told = told.unwrap();
            let [Do::Say(to, Said::Started { serial: 2, process: Err(_) })] = &told[..] else {
                panic!("{told:?}");
            };
            assert_eq!(*to, of);
        };
        sessions.opened(41, "ben", 3 * S);
        sessions.said(41, Says::Up { terminal: false }, 4 * S).unwrap();
        for says in [&launch, &run] {
            refused(sessions.said(41, says.clone(), 5 * S), 41);
        }
        sessions.lock(40, Locks::Asked, 6 * S);
        for says in [launch, run] {
            refused(sessions.said(40, says, 6 * S), 40);
        }
    }

    #[test]
    fn a_program_is_ended_in_the_session_in_front_and_any_other_hears_why_not() {
        let mut sessions = ana_in_front();
        let end = || Says::EndProgram(803);
        assert_eq!(sessions.said(40, end(), 2 * S), Ok(vec![Do::EndProgram(40, 803)]));
        let go_on = sessions.said(40, Says::GoOnProgram(803), 2 * S);
        assert_eq!(go_on, Ok(vec![Do::GoOnProgram(40, 803)]));
        let refused = |number| {
            let said = Said::NotEnded { process: 803, why: NOT_IN_FRONT.to_owned() };
            Ok(vec![Do::Say(number, said)])
        };
        sessions.opened(41, "ben", 3 * S);
        sessions.said(41, Says::Up { terminal: false }, 4 * S).unwrap();
        assert_eq!(sessions.said(41, end(), 5 * S), refused(41));
        sessions.lock(40, Locks::Asked, 6 * S);
        assert_eq!(sessions.said(40, end(), 6 * S), refused(40));
    }

    #[test]
    fn a_text_console_shows_once_the_front_is_returned() {
        let mut sessions = ana_in_front();
        let done = sessions.said(40, Says::Console(2), 10 * S).unwrap();
        assert_eq!(done, [Do::Say(40, Said::GiveBack(Why::Console))]);
        assert_eq!(sessions.layer(Layer::Front, 10 * S), [Do::LeaveFor(2)]);
        assert!(!sessions.stacked());
        // Ctrl+Alt+F7: consoled lends the graphical console again, and
        // the session, still unlocked, is lent the front.
        let done = sessions.layer(Layer::Front, 60 * S);
        assert_eq!(done, [Do::Lend(40), Do::Say(40, Said::Front)]);
    }

    #[test]
    fn a_window_server_that_ends_is_lent_the_front_again_when_it_is_up() {
        let mut sessions = ana_in_front();
        // Its keeper returned the front unasked.
        assert_eq!(sessions.layer(Layer::Front, 10 * S), []);
        assert_eq!(sessions.get(40).unwrap().phase, Phase::Restarting);
        assert!(sessions.shows_own());
        let done = sessions.said(40, Says::Up { terminal: false }, 11 * S).unwrap();
        assert_eq!(done, [Do::Lend(40), Do::Say(40, Said::Front)]);
    }

    #[test]
    fn a_window_server_that_never_comes_up_ends_its_session() {
        let mut sessions = standing();
        sessions.opened(40, "ana", S);
        assert_eq!(sessions.due(), Some(S + UP_WITHIN));
        assert_eq!(sessions.tick(S + UP_WITHIN - 1), []);
        assert_eq!(sessions.tick(S + UP_WITHIN), [Do::End(40, true)]);
        assert_eq!(sessions.tick(S + UP_WITHIN + 1), []);
        assert_eq!(sessions.ended(40, 17 * S), []);
        assert_eq!(sessions.chosen(), None);
    }

    #[test]
    fn the_secure_key_holds_the_session_and_lock_takes_it_back_before_the_raise_ends() {
        let mut sessions = ana_in_front();
        assert_eq!(sessions.layer(Layer::Raised, 10 * S), []);
        assert!(sessions.shows_own() && sessions.raised());
        assert_eq!(sessions.front(), None);
        // Nothing lends or asks while the secure screen shows.
        assert_eq!(sessions.lock(40, Locks::Asked, 10 * S), [Do::Say(40, Said::Locked)]);
        let mut sessions = ana_in_front();
        sessions.layer(Layer::Raised, 10 * S);
        let done = sessions.secure_done(true, false);
        assert_eq!(done, [Do::Say(40, Said::Locked), Do::Recall, Do::AttentionEnd]);
        assert_eq!(sessions.layer(Layer::Front, 11 * S), []);
        assert!(sessions.shows_own());
        assert_eq!(sessions.chosen(), Some(40));
    }

    #[test]
    fn cancel_on_the_secure_screen_leaves_the_session_in_front() {
        let mut sessions = ana_in_front();
        sessions.layer(Layer::Raised, 10 * S);
        assert_eq!(sessions.secure_done(false, false), [Do::AttentionEnd]);
        // The top of the stack has the front again.
        assert_eq!(sessions.layer(Layer::Back, 11 * S), []);
        assert_eq!(sessions.front(), Some(40));
    }

    #[test]
    fn consoled_taking_everything_back_locks_the_session_that_was_lent() {
        let mut sessions = ana_in_front();
        sessions.layer(Layer::Raised, 10 * S);
        sessions.layer(Layer::Back, 10 * S);
        assert_eq!(sessions.layer(Layer::Recalled, 11 * S), [Do::Say(40, Said::Locked)]);
        assert!(!sessions.stacked());
        // Lent the graphical console again, sessiond shows the lock.
        assert_eq!(sessions.layer(Layer::Front, 20 * S), []);
        assert!(sessions.shows_own());
    }

    #[test]
    fn a_session_from_before_a_restart_is_adopted_locked() {
        let mut sessions = standing();
        assert_eq!(sessions.adopted(40, "ana", &[], S), [Do::Say(40, Said::Locked)]);
        // It said `up` as it connected, and says it no more.
        assert!(sessions.said(40, Says::Up { terminal: false }, 2 * S).is_err());
        assert!(sessions.shows_own());
        sessions.choose(Some(40), 3 * S);
        let generation = sessions.generation(40).unwrap();
        let done = sessions.unlocked(40, generation, 4 * S);
        assert_eq!(done, [Do::Say(40, Said::Unlocked), Do::Lend(40), Do::Say(40, Said::Front)]);
    }

    #[test]
    fn an_adopted_session_has_the_terminals_authd_knows() {
        let mut sessions = standing();
        let terminal = |process| Do::Say(40, Said::Terminal(process));
        let done = sessions.adopted(40, "ana", &[812, 900], S);
        assert_eq!(done, [terminal(812), terminal(900), Do::Say(40, Said::Locked)]);
        // One that authd starts from then on is known beside them, and all
        // are told to a window server started again later.
        sessions.terminal(40, 950);
        sessions.lend_failed(40);
        let done = sessions.said(40, Says::Up { terminal: false }, 2 * S).unwrap();
        let launched = of(&[(812, TERMINAL), (900, TERMINAL), (950, TERMINAL)]);
        assert_eq!(launchers(&mut sessions), launched);
        let known = [terminal(812), terminal(900), terminal(950)];
        assert!(known.iter().all(|said| done.contains(said)), "{done:?}");
        // An authd that started again knows none of them, and one that did
        // not names those that are known already.
        for told in [&[][..], &[812, 900, 950]] {
            let done = sessions.adopted(40, "ana", told, 3 * S);
            assert_eq!(done, [&[Do::Say(40, Said::Locked)], &known[..]].concat());
        }
    }

    #[test]
    fn signing_out_waits_for_the_window_server_and_ends_the_session() {
        let mut sessions = ana_in_front();
        assert_eq!(
            sessions.sign_out(40, false, 9 * S),
            [Do::Say(40, Said::SignOut { forced: false })]
        );
        assert_eq!(sessions.said(40, Says::SignOutCanceled, 10 * S).unwrap(), []);
        assert!(sessions.said(40, Says::SignOutReady, 10 * S).is_err());
        sessions.sign_out(40, false, 10 * S);
        let done = sessions.said(40, Says::SignOutReady, 11 * S).unwrap();
        assert_eq!(done[0], Do::End(40, false));
        assert_eq!(done[1], Do::Say(40, Said::GiveBack(Why::Switch)));
        assert!(sessions.said(40, Says::Lock, 11 * S).is_err());
        assert_eq!(sessions.ended(40, 12 * S), []);
        assert_eq!(sessions.all().count(), 0);
    }

    #[test]
    fn a_sign_out_that_nothing_may_hold_ends_the_session_when_its_time_is_over() {
        let forced = [Do::Say(40, Said::SignOut { forced: true })];
        let mut sessions = ana_in_front();
        assert_eq!(sessions.sign_out(40, true, 10 * S), forced);
        assert_eq!(sessions.due(), Some(10 * S + FORCED_WITHIN));
        // A second one takes no longer, and no Cancel ends it.
        assert_eq!(sessions.sign_out(40, true, 12 * S), forced);
        assert_eq!(sessions.said(40, Says::SignOutCanceled, 12 * S).unwrap(), []);
        assert_eq!(sessions.tick(10 * S + FORCED_WITHIN - 1), []);
        assert_eq!(sessions.tick(10 * S + FORCED_WITHIN)[0], Do::End(40, true));
        assert!(!sessions.tick(20 * S).contains(&Do::End(40, true)), "it is ended once");
        // A window server that answers ends it as any sign-out.
        let mut sessions = ana_in_front();
        sessions.sign_out(40, true, 10 * S);
        let done = sessions.said(40, Says::SignOutReady, 11 * S).unwrap();
        assert_eq!(done[0], Do::End(40, false));
        // One that starts again has no time to ask the programs anew.
        let mut sessions = ana_in_front();
        sessions.sign_out(40, true, 10 * S);
        sessions.layer(Layer::BorrowerEnded, 11 * S);
        assert!(sessions.tick(10 * S + FORCED_WITHIN).contains(&Do::End(40, true)));
    }

    #[test]
    fn a_sign_out_s_sheet_keeps_the_front_until_the_person_answered() {
        let mut sessions = ana_in_front();
        sessions.sign_out(40, false, 10 * S);
        assert_eq!(sessions.said(40, Says::SignOutHeld, 10 * S).unwrap(), []);
        assert_eq!(sessions.front(), Some(40));
        assert!(!sessions.may_prompt(40), "no prompt comes over the sheet");
        // It is in front again after a lock, still asking.
        sessions.lock(40, Locks::AtOnce, 11 * S);
        sessions.layer(Layer::Front, 11 * S);
        let generation = sessions.get(40).unwrap().generation;
        let done = sessions.unlocked(40, generation, 12 * S);
        assert!(done.contains(&Do::Lend(40)), "{done:?}");
        sessions.layer(Layer::Back, 12 * S);
        assert_eq!(sessions.said(40, Says::SignOutCanceled, 13 * S).unwrap(), []);
        assert_eq!(sessions.front(), Some(40));
    }

    #[test]
    fn a_window_server_that_starts_again_has_no_sign_out_to_answer() {
        let mut sessions = ana_in_front();
        sessions.sign_out(40, false, 10 * S);
        sessions.said(40, Says::SignOutHeld, 10 * S).unwrap();
        sessions.layer(Layer::BorrowerEnded, 11 * S);
        sessions.layer(Layer::Front, 11 * S);
        sessions.said(40, Says::Up { terminal: false }, 12 * S).unwrap();
        assert!(!sessions.get(40).unwrap().signing_out);
        assert!(sessions.said(40, Says::SignOutReady, 13 * S).is_err());
    }

    #[test]
    fn a_session_that_ends_while_lent_is_taken_back_at_once() {
        let mut sessions = ana_in_front();
        assert_eq!(sessions.ended(40, 10 * S), []);
        assert_eq!(sessions.tick(10 * S), [Do::Recall]);
        sessions.layer(Layer::Front, 10 * S);
        assert!(sessions.shows_own());
    }

    #[test]
    fn screens_off_take_the_front_back_and_on_again_lend_it_unless_locked() {
        let mut sessions = ana_in_front();
        assert_eq!(sessions.set_dark(true, 10 * S), [Do::Recall]);
        sessions.layer(Layer::Front, 10 * S);
        assert!(sessions.shows_own());
        assert_eq!(sessions.set_dark(false, 11 * S), [Do::Lend(40), Do::Say(40, Said::Front)]);
        sessions.layer(Layer::Back, 11 * S);
        sessions.set_dark(true, 12 * S);
        sessions.layer(Layer::Front, 12 * S);
        // The lock time passed while they were off.
        sessions.lock(40, Locks::AtOnce, 13 * S);
        assert_eq!(sessions.set_dark(false, 14 * S), []);
    }

    #[test]
    fn a_session_is_heard_on_while_the_screens_are_off_until_it_locks() {
        let mut sessions = ana_in_front();
        assert_eq!(sessions.heard(), Some(40));
        sessions.set_dark(true, 10 * S);
        assert_eq!(sessions.heard(), Some(40));
        sessions.layer(Layer::Front, 10 * S);
        assert_eq!((sessions.heard(), sessions.shows_own()), (Some(40), true));
        sessions.lock(40, Locks::AtOnce, 11 * S);
        assert_eq!(sessions.heard(), None);
        sessions.set_dark(false, 12 * S);
        assert_eq!((sessions.heard(), sessions.shows_own()), (None, true));
    }

    #[test]
    fn a_session_under_the_secure_screen_or_behind_a_text_console_is_not_heard() {
        let mut sessions = ana_in_front();
        sessions.layer(Layer::Raised, 10 * S);
        assert_eq!(sessions.heard(), None);
        let mut sessions = ana_in_front();
        sessions.layer(Layer::Recalled, 10 * S);
        sessions.set_dark(true, 11 * S);
        assert_eq!(sessions.heard(), None);
    }

    #[test]
    fn inhibits_are_held_until_let_go_and_are_few() {
        let mut sessions = ana_in_front();
        let inhibit = |id| Says::Inhibit { id, words: "video".into() };
        sessions.said(40, inhibit(1), S).unwrap();
        sessions.said(40, Says::Uninhibit(1), S).unwrap();
        assert!(sessions.get(40).unwrap().inhibits.is_empty());
        for id in 0..INHIBITS_MOST as u32 {
            sessions.said(40, inhibit(id), S).unwrap();
        }
        assert!(sessions.said(40, inhibit(999), S).is_err());
    }
}
