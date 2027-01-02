// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! authd(8): Dukovo's accounts (ADR 0218).
//!
//! authd alone changes the account files (`accounts`): the names in
//! `/system/settings/passwd` and `group`, which everyone reads, and the
//! Argon2id hashes of the passwords in `/system/state/authd/passwords`,
//! which no other program's view holds. Programs ask it over
//! `/system/live/authd/socket` (`accounts::request`): whether a password
//! is right, to change one, and to make an account, with its group and
//! its home. It tells who asks by the user the kernel gives for the
//! connection (`socket_state`, SO_PEERCRED), never by what the request
//! says. Each change, and each wrong password, is a security event in
//! the audit log (ADR 0211).
//!
//! Guessing is slowed down, never locked out: after a wrong password, the
//! next try at that account from the same user waits, 2 seconds after
//! each of the first three and twice as long after each one more, up to a
//! minute, and the answer to the wrong one comes only then. A right one
//! clears it. Hashes are made one at a time, so a burst of tries cannot
//! take more memory than one hash's 64 MiB.
//!
//! authd answers on one thread: each connection sends one request and
//! has [`REQUEST_TIME`] to send it, and gets one answer.
//!
//! It also runs commands as an administrator for elevate(8) (ADR 0219):
//! for an administrator, after their password unless their terminal
//! pane typed it in the last 15 minutes, it starts the command as its
//! own child with the admin set (`elevate::start`), passes it the
//! signals elevate sends, and tells elevate when it stops and ends.
//!
//! The password for elevate, in a pane on one of the consoles, is asked
//! by consoled (ADR 0251), drawn where no program can draw and typed
//! where no program reads: consoled's `prompts` connection stays open,
//! authd writes it an `ask` line for each password it wants, and holds
//! the elevate request, with its descriptors, until consoled's
//! `prompted` answer, or for at most [`PROMPT_TIME`]. A password or a
//! question for the person of a screen session, asked by a program in
//! it, goes to sessiond's `prompts screen` connection instead, which
//! asks it on the secure screen (ADR 1123); while sessiond is away it
//! waits for it, for at most [`PROMPT_TIME`].
//!
//! It keeps the sharing passwords too (ADR 0228): the NT hash of each,
//! in `/system/state/authd/sharing`, which only root reads. smbd(8)
//! asks it to check a Windows PC's NTLMv2 sign-in to the shares
//! (`accounts::ntlm`), and on a right one authd starts smbd's worker as
//! that person, with the PC's connection, as it starts a session; a
//! wrong one waits as a wrong password at a console does, counted for
//! the PC's address.
//!
//! sshd(8) asks it whether a key may sign someone in over SSH, and to
//! start each SSH session, whose key's signature authd checks itself
//! (ADR 0347). Once sshd_config(5) lets passwords sign in (ADR 0348),
//! sshd asks it to check one, counted for the client's address as a PC's
//! are, and a right one is answered with a ticket that starts that
//! person's sessions for that connection's process alone, so that sshd
//! keeps no password. A connection's forwarding is the person's too: the
//! forwarder that makes its connections, `sshd --forward`, starts as an
//! SSH session does, with the network a session has (ADR 0349).
//!
//! It keeps each person's keyring (ADR 0393, [`keyring`]): their secrets,
//! sealed in a file under a key made from their password, which it opens
//! when they sign in with the password and holds open, in its memory
//! alone, while one of their sessions runs.
//!
//! It keeps the security keys and smart cards that stand in for a person's
//! password at the computer itself (ADR 0990, [`security_keys`]), and asks
//! keysd(8) for their proofs.
//!
//! It keeps the guest too, when root turns it on (ADR 1126, [`guest`]):
//! an account that signs in at the sign-in screen alone, without a
//! password, with a number of its own for each session, whose every
//! trace authd erases at its sign-out and each time it starts.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use accounts::hash::{self, Cost};
use accounts::lifecycle::{Day, Expiry, LifecycleChange};
use accounts::managed::Place as Where;
use accounts::ntlm::{self, Refusal};
use accounts::request::{
    self, Answer, DriveLock, Kind, Mode, PlanWords, Prompt, Prompted, Question, REQUEST_MAX, Relay,
    Request, SSH_TICKET_LENGTH, SshProof, SshRun,
};
use accounts::rescue;
use accounts::security_keys::KeyUse;
use accounts::signins::{self, Event, Latest, Place, Record, Seat};
use accounts::{DISABLED, Group, Password, Table, User, shown};
use display::screen_link::is_activation;
use file_work::allow;
use launchers::run::Command;
use radix_abi::names;
use sysapi::poll::{PollFd, poll};
use sysapi::signal::{self, Caught};

use crate::args::{Arg, Args};
use crate::elevate::{self, Plan};
use crate::util::{self, Fail};
use crate::{proc, sessions, signin, sshkeys, sys};

use self::lifecycle::Lifecycle;
use self::managed::Managed;
use self::security_keys::Proof;

/// How long a connection has to send its request.
const REQUEST_TIME: Duration = Duration::from_secs(10);

/// The most connections at a time.
const CLIENTS_MAX: usize = 160;

/// The most requests at once from one process, and from one that runs as
/// root, as admind does, which asks for many people.
const CLIENTS_PER_PROCESS: usize = 4;
const CLIENTS_PER_ROOT_PROCESS: usize = 32;

/// The most SSH sessions at once.
const SSH_SESSIONS_MAX: usize = 32;

/// The consoles consoled opens at most, whose sign-ins each hold a
/// connection.
const CONSOLES_MAX: usize = 12;

/// The connections that stay open to be told things: consoled's and
/// sessiond's `prompts`, sessiond's `screen-events`, and the `presses` of
/// each screen session's window server.
const TOLD_MAX: usize = 3 + screens::SCREENS_MAX;

/// The connections that wait for the end of what they started, or to be
/// told something, when each kind has as many as it may: 127. The web
/// console's terminals and follows hold none, and a question asked of a
/// person is one of its program's requests at once. An elevate at a
/// terminal and a help session hold one too, and have no bound of their own.
const HELD_MAX: usize = request::CONSOLE_ELEVATED_MAX
    + request::CONSOLE_RUNS_MAX
    + SSH_SESSIONS_MAX
    + request::JOBS_MAX
    + CONSOLES_MAX
    + TOLD_MAX;

// What is held leaves places for 32 requests at least, so that no one keeps
// the others from signing in by what they run.
const _: () = assert!(CLIENTS_MAX >= HELD_MAX + 32);

// A connection has at most itself and the descriptors a request comes with
// open here, of the 1,024 that a service may have: 224 are left for the
// rest.
const _: () = assert!(CLIENTS_MAX * (1 + signin::DESCRIPTORS_MAX) <= 1024 - 224);

/// What a wrong password costs the next try, after the first
/// [`FREE_TRIES`]: twice as long each time, up to [`LONGEST_WAIT`].
const WAIT: Duration = Duration::from_secs(2);
const FREE_TRIES: u32 = 3;
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// A record of wrong passwords this old is forgotten.
const FORGET: Duration = Duration::from_mins(15);

/// How long a password asked on a console may take to be typed, as sudo's
/// `passwd_timeout`.
const PROMPT_TIME: Duration = Duration::from_mins(5);

/// The process at the other end of a connection, as the kernel gives it
/// (`socket_peer`): made at connect time, so a process that execs another
/// program afterwards is still reported as it was then.
#[derive(Clone, Copy, Debug)]
struct Peer {
    process: u64,
    user: u32,
    /// Its login session (ADR 1121), 0 for none.
    login: u64,
}

impl Peer {
    fn of(stream: &UnixStream) -> Peer {
        let slot = sys::slot_of(stream.as_raw_fd());
        match radix_abi::file::socket_peer(&sys::SYS, slot) {
            Ok(peer) => Peer { process: peer.process, user: peer.user, login: peer.login },
            // Nobody: no number of a user anyone has.
            Err(_) => Peer { process: 0, user: u32::MAX, login: 0 },
        }
    }

    /// Whether it acts for root: from 13b.6, an administrator inside
    /// elevate.
    fn is_root(self) -> bool {
        self.user == 0
    }

    /// Where its tries come from, for slowing them down.
    fn source(self) -> String {
        format!("user {}", self.user)
    }
}

/// What a refused password check refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Checked {
    /// The name or the password is wrong.
    Wrong,
    /// The password is right, but the account is disabled or ended.
    Closed,
    /// The check could not be made.
    Failed,
}

/// The wrong passwords given for an account from one source.
struct Wrong {
    count: u32,
    /// When the next try is checked.
    next: Instant,
}

/// How long the try after the `count`th wrong one in a row waits.
fn wait_after(count: u32) -> Duration {
    let doublings = count.saturating_sub(FREE_TRIES).min(10);
    (WAIT * (1 << doublings)).min(LONGEST_WAIT)
}

/// A connection.
struct Client {
    stream: UnixStream,
    peer: Peer,
    request: Vec<u8>,
    /// Whether its request has come whole, or will not be read.
    ended: bool,
    /// Until when it may send; then until when its answer may wait to be
    /// read.
    deadline: Instant,
    /// A request that waits for its turn, and when that is.
    waiting: Option<(Request, Instant)>,
    /// Its answer, and when to send it.
    answer: Option<(Vec<u8>, Instant)>,
    /// The descriptors sent with its request: a session's terminal, or
    /// an elevated command's three and its pipe.
    descriptors: Vec<OwnedFd>,
    /// The first process of the session started for it, or the elevated
    /// command, whose end it waits for.
    session: Option<i32>,
    /// The pipe elevate passes signals on through, while its command
    /// runs, and what came of a line not whole yet.
    relay: Option<(OwnedFd, Vec<u8>)>,
    /// Which `prompts` connection it is, if it is one.
    prompter: Option<Prompter>,
    /// Its request, while the password for it is asked on a console.
    asked: Option<Asked>,
    /// The command it had started, until it is known whether it does.
    starting: Option<screens::Starting>,
    /// The help session it started, while it runs: its connection stays
    /// open for the session's events (ADR 0540).
    help: Option<String>,
    /// The descriptors sent with its answer.
    answer_fds: Vec<OwnedFd>,
    /// Whether it is sessiond's connection for the screen sessions'
    /// events (ADR 1120).
    screen_events: bool,
    /// The screen session whose window server it is the connection of, to be
    /// asked about what the person did (ADR 1272).
    presses: Option<u64>,
    /// Whether the person stopped the AI clients of that session, as this
    /// window server last said (ADR 1271).
    clients_stopped: bool,
    /// The lease of a page, which lives as long as this connection (ADR
    /// 1272).
    lease: Option<plans::Lease>,
    /// The administrator's work it asks for, while its plan is looked at
    /// and the administrator asked (ADR 1222, ADR 1272).
    plan: Option<plans::Waiting>,
    /// The locked drive it wants opened, while a key for it is asked for
    /// and tried (ADR 1223).
    unlocking: Option<drives::Unlocking>,
    /// The security key that is asked for it (ADR 0990).
    proving: Option<security_keys::Proving>,
    /// The child that does what it asked for: with a drive, whose child
    /// answers it itself, or as an administrator's work.
    doing: Option<i32>,
    /// The drive that its trusted prompt was about.
    shown: Option<file_work::drives::Drive>,
    /// The wrong passwords and keys that were typed on its trusted prompt.
    wrong: yes::Tries,
    done: bool,
}

/// The programs that ask for passwords and answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prompter {
    /// consoled, on the consoles (ADR 0251).
    Console,
    /// sessiond, on the screen sessions' secure screen (ADR 1123).
    Screen,
}

/// A request held while its password, or its answer, is asked.
struct Asked {
    /// The prompt's number.
    id: u64,
    request: Request,
    /// When it is given up.
    until: Instant,
    /// Its line.
    prompt: Prompt,
    /// Whether a security key or card answers it as well as the password.
    by_key: bool,
    /// Whether the prompter it is for has its line: a secure screen's is
    /// told again to a sessiond that starts after it was asked.
    told: bool,
}

impl Asked {
    /// The prompter it is for, and the screen session it is asked in.
    fn on(&self) -> (Prompter, Option<u64>) {
        match self.prompt {
            Prompt::ScreenAsk { session, .. }
            | Prompt::ScreenPlan { session, .. }
            | Prompt::ScreenDrive { session, .. }
            | Prompt::ScreenChoose { session, .. } => (Prompter::Screen, Some(session)),
            Prompt::Ask { .. }
            | Prompt::Choose { .. }
            | Prompt::Key { .. }
            | Prompt::Done { .. } => (Prompter::Console, None),
        }
    }

    /// The lines that ask it.
    fn lines(&self) -> String {
        let key = self.by_key.then(|| Prompt::Key { id: self.id }.encode());
        key.unwrap_or_default() + &self.prompt.encode()
    }
}

/// Where a prompt is asked: on the console of a terminal, as /processes
/// names it, or on the secure screen of a screen session, for its
/// person.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asking {
    Console(String),
    Screen(u64),
}

/// What to ask for the request being run: a password, with where, whose
/// it is, what names the program that asks and what it runs; a password
/// for an administrator's work, in a screen session, with its words and
/// whether the one before was wrong (ADR 1222, ADR 1272); in the same way the key of a locked
/// drive, with what it takes, whether it can be kept, its name and a line
/// about it (ADR 1223); or one of bundled's questions about an app's
/// permission (ADR 0224).
enum Prompting {
    Password {
        at: Asking,
        name: String,
        behind: screens::Behind,
        shown: String,
    },
    Plan {
        session: u64,
        name: String,
        again: bool,
        work: PlanWords,
    },
    Drive {
        session: u64,
        name: String,
        again: bool,
        lock: DriveLock,
        keeps: bool,
        drive: String,
        about: String,
    },
    Choose {
        at: Asking,
        name: String,
        question: Question,
        text: String,
    },
}

/// A terminal pane, as elevate unlocks it: a session's terminal, by the
/// user who asks, the session, and when its leader started, so that a
/// later session that gets the same numbers is another pane.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Pane {
    user: u32,
    terminal: String,
    session: u64,
    leader_started_ns: u64,
}

impl Pane {
    /// The pane of the process at the other end of a connection: its
    /// session's terminal, if it has one, and acts for the user the
    /// connection gives.
    fn of(peer: Peer) -> Option<Pane> {
        let process = proc::process(peer.process).ok()?;
        let terminal = process.terminal.filter(|t| t != "none")?;
        if process.user != peer.user {
            return None;
        }
        let leader = proc::process(process.session).ok()?;
        Some(Pane {
            user: peer.user,
            terminal,
            session: process.session,
            leader_started_ns: leader.started_ns,
        })
    }
}

/// authd's state.
struct Authd {
    listener: UnixListener,
    clients: Vec<Client>,
    wrong: HashMap<(String, String), Wrong>,
    /// The names capability Spark gave it, to start sessions with.
    names: Option<u32>,
    /// The sessions it started that run, by their first process, and
    /// the elevated commands.
    sessions: HashMap<i32, Session>,
    /// The panes elevate is unlocked in, and until when.
    unlocked: HashMap<Pane, Instant>,
    /// The number of the next password prompt on a console.
    next_prompt: u64,
    /// Set while running a request whose password is to be asked on a
    /// console.
    prompting: Option<Prompting>,
    /// The pipe's read end that SIGCHLD wakes it with.
    children: File,
    /// The tickets given for passwords over SSH, by their bytes.
    tickets: HashMap<Vec<u8>, Ticket>,
    /// The keyrings open now, by their owners' numbers.
    keyrings: HashMap<u32, keyring::Keyring>,
    /// The web console's sign-ins under way and sessions (ADR 0514).
    console: console::State,
    /// The counts of failed sign-ins from the network, and the addresses
    /// blocked for them (ADR 0479).
    blocking: blocking::Blocking,
    /// The help sessions that run (ADR 0540).
    helps: Vec<help::Help>,
    /// The domains of the people with sessions (ADR 0630).
    people: people::People,
    /// The time of the managed people with sessions (ADR 1112).
    times: managing::Times,
    /// The notifications of the managed people's asks (ADR 1111).
    family: family::Family,
    /// The ends of the accounts of the people signed in (ADR 1115).
    ends: lifecycle::Ends,
    /// The screen sessions (ADR 1120).
    screens: screens::Screens,
    /// Whether a person could sign in, which it tries as it starts (ADR
    /// 1363).
    sign_in_check: sign_in_check::Check,
    /// The guest's erasing and its eraser (ADR 1126).
    guest: guest::Guest,
    /// The file services of the people with sessions (ADR 1220).
    file_services: file_service::FileServices,
    /// The folders that people share with each other.
    shares: shared::Shares,
    /// The folders that a program serves in each person's view.
    served: served::ServedFolders,
    /// The SSH agents of the people with sessions (ADR 0987).
    ssh_agents: ssh_agents::SshAgents,
    /// What is being done with drives (ADR 1223).
    drive_jobs: drives::Jobs,
    /// The administrator's work that is done, and that was (ADR 1272).
    plans: plans::Plans,
    /// The work for the desktop under way (ADR 1209).
    desktop: desktop::Desktop,
    /// The people's security keys, and the tickets for their proofs (ADR
    /// 0990).
    security_keys: security_keys::SecurityKeys,
}

/// What a ticket for a password over SSH holds (ADR 0348).
struct Ticket {
    /// Whose password it was, and their number, whose keyring it opened.
    name: String,
    number: u32,
    /// The connection, as SSH_CONNECTION says it, and sshd's process
    /// serving it, which alone may use the ticket.
    connection: String,
    process: u64,
    /// When it was given.
    given: Instant,
}

/// The most tickets kept: one for each connection sshd keeps open, and
/// room for those whose end sshd could not say. The oldest goes first.
const TICKETS_MAX: usize = 128;

/// Set by SIGTERM: authd ends.
static STOP: Caught = Caught::new();

/// SIGCHLD, which wakes authd's loop through a pipe.
static CHILDREN: Caught = Caught::new();

/// What an elevated command's session names as its terminal when it was
/// elevated outside a terminal pane.
const NO_TERMINAL: &str = "no terminal";

/// The elevated command whose own terminal `terminal` is, and its
/// session, when it was elevated in a pane: elevate gives the command a
/// pseudo-terminal of its own (ADR 0219), which no console shows, so a
/// question for it is asked in the pane it was elevated in (ADR 0493).
/// `terminal_of` gives a process's controlling terminal while it acts
/// for root.
fn elevated_by<'a>(
    sessions: &'a HashMap<i32, Session>,
    terminal: &str,
    terminal_of: impl Fn(u64) -> Option<String>,
) -> Option<(i32, &'a Session)> {
    if terminal.is_empty() || terminal == "none" {
        return None;
    }
    sessions
        .iter()
        .filter(|(_, session)| session.elevated && session.terminal != NO_TERMINAL)
        .find(|&(&process, _)| {
            u64::try_from(process)
                .ok()
                .and_then(&terminal_of)
                .is_some_and(|theirs| theirs == terminal)
        })
        .map(|(&process, session)| (process, session))
}

/// A session authd started, or an elevated command: whose it is, and on
/// what terminal, for the audit log and the sign-in records.
struct Session {
    name: String,
    terminal: String,
    /// Where it signed in from: a PC's address for a share session.
    from: String,
    /// The account's number and its own group, whose sign-in records
    /// the session's go in.
    number: u32,
    group: u32,
    /// Whether it is an elevated command.
    elevated: bool,
    /// Whether it signed in over SSH (ADR 0347).
    remote: bool,
    /// Whether its sign-in is in the records, for last(1): all but an
    /// SSH command's without a terminal, as on Linux.
    recorded: bool,
    /// For what authd runs as a person that is no sign-in, what the log
    /// calls it: a job, for timerd (ADR 0478), as `crontab alice` or `at
    /// 12`; or a command of the web console's (ADR 1150), by its words.
    job: Option<String>,
}

/// How long a connection whose session runs may wait: as long as it
/// runs.
const SESSION_TIME: Duration = Duration::from_hours(100 * 365 * 24);

/// A security event, for the audit log: Spark passes a line of a
/// service's that starts with `<86>` on as one (ADR 0211).
macro_rules! audit {
    ($($arg:tt)*) => { println!("<86>authd: {}", format_args!($($arg)*)) };
}

// dukovo-check(8) reads blocking.toml(5) with the code authd does.
mod ai_store;
mod asks;
pub(crate) mod blocking;
pub(crate) mod console;
mod desktop;
mod drives;
mod ending;
mod everyone;
mod family;
mod file_service;
mod groups;
mod guest;
mod help;
mod helper;
mod jobs;
mod keyring;
pub(crate) mod lifecycle;
mod managed;
pub(crate) mod managing;
mod on_demand;
mod password_policy;
mod people;
mod pictures;
mod plans;
pub(crate) mod proofs;
mod rescue_mode;
pub(crate) mod run_notes;
mod runs;
mod screens;
mod security_keys;
mod served;
mod shared;
mod sign_in_check;
mod ssh_agents;
mod yes;

/// Whether the first sign-in since authd started was noted.
static SIGNED_IN: AtomicBool = AtomicBool::new(false);

/// Notes the time of the first sign-in at a console in the record of
/// this start, for startup(8) (ADR 0474).
fn note_first_sign_in() {
    if SIGNED_IN.swap(true, Ordering::Relaxed) {
        return;
    }
    let ms = util::monotonic_ns() / 1_000_000;
    if let Err(err) = crate::sysupdate::starts::note_sign_in(ms) {
        eprintln!("authd: cannot note the time of the first sign-in: {err}");
    }
}

/// The text of the account file at `path`, or none if there is none.
fn read_text(path: &str) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

/// The three account files, as they are now: read again for each
/// request, so that an edit by hand counts at once.
struct Files {
    users: Table<User>,
    groups: Table<Group>,
    passwords: Table<Password>,
    /// The sharing passwords' NT hashes (ADR 0228), read as the
    /// passwords are.
    sharing: Table<Password>,
    /// The accounts' end dates and marks (ADR 1115).
    lifecycle: Lifecycle,
}

impl Files {
    fn read() -> Result<Files, String> {
        // In Rescue, the installed system's, in the root Rescue mounted
        // (ADR 0540).
        let read = |path: &str| {
            let path = rescue::installed(path).to_string_lossy().into_owned();
            read_text(&path).map_err(|e| format!("cannot read {path}: {e}"))
        };
        Ok(Files {
            users: accounts::users(&read(accounts::PASSWD)?),
            groups: accounts::groups(&read(accounts::GROUP)?),
            passwords: accounts::passwords(&read(accounts::PASSWORDS)?),
            sharing: accounts::passwords(&read(accounts::SHARING)?),
            lifecycle: Lifecycle::parse(&read(lifecycle::LIFECYCLE)?),
        })
    }

    /// The NT hash of `name`'s sharing password, if they set one.
    fn sharing_hash(&self, name: &str) -> Option<[u8; ntlm::KEY]> {
        let line = self.sharing.entries().find(|p| p.name == name)?;
        ntlm::unhex(&line.hash)?.try_into().ok()
    }

    /// The account a Windows PC's sign-in names: `typed` as it is, or in
    /// any case, as Windows takes names, when only one account is so
    /// named. Never the guest's, which reaches no shares (ADR 1126): a
    /// sign-in to it is as one to no account.
    fn share_account(&self, typed: &str) -> Option<&User> {
        let named = match self.user(typed) {
            Some(user) => Some(user),
            None => {
                let mut alike = self.users.entries().filter(|u| u.name.eq_ignore_ascii_case(typed));
                let user = alike.next();
                user.filter(|_| alike.next().is_none())
            }
        };
        named.filter(|user| !self.is_guest(user))
    }

    fn user(&self, name: &str) -> Option<&User> {
        self.users.entries().find(|u| u.name == name)
    }

    /// The hash of `name`'s password, without the mark of a disabled
    /// account: `None` for an account with no line in the passwords file,
    /// which no password opens.
    fn hash(&self, name: &str) -> Option<&str> {
        self.passwords.entries().find(|p| p.name == name).map(Password::own_hash)
    }

    /// Whether `name`'s account is disabled (ADR 0220).
    fn disabled(&self, name: &str) -> bool {
        self.passwords.entries().any(|p| p.name == name && p.is_disabled())
    }

    /// The last day of `user`'s account, if it has ended (ADR 1115).
    fn ended(&self, user: &User) -> Option<Day> {
        let day = self.lifecycle.expires(user.uid)?;
        lifecycle::ended(Some(day), lifecycle::wall_now(), &lifecycle::zone())
    }

    /// The line `user` is told as they sign in, when their account ends
    /// within a week (ADR 1115).
    fn end_line(&self, user: &User) -> Option<String> {
        let day = self.lifecycle.expires(user.uid)?;
        lifecycle::end_line(Some(day), lifecycle::wall_now(), &lifecycle::zone())
    }
}

/// Writes `text` to the file at `path` with `mode`, owned by root: to a
/// new file beside it first, made to last, then put in its place, so that
/// the file is whole whatever happens.
fn replace(path: &str, text: &str, mode: u32) -> Result<(), String> {
    let new = format!("{path}.new");
    let written = (|| {
        let mut file =
            OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(&new)?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, path)
    })();
    written.map_err(|err| {
        let _ = fs::remove_file(&new);
        format!("cannot write {path}: {}", util::strip_os_error(&err))
    })
}

/// 16 bytes for a salt.
fn salt() -> Result<[u8; hash::SALT], String> {
    let mut salt = [0u8; hash::SALT];
    File::open("/devices/urandom")
        .and_then(|mut random| random.read_exact(&mut salt))
        .map_err(|err| format!("cannot read /devices/urandom: {err}"))?;
    Ok(salt)
}

/// The hash of `password`, for the passwords file: empty for an empty
/// password, which then opens the account with nothing typed, as Linux's
/// `passwd -d` leaves it.
fn hash_of(password: &[u8]) -> Result<String, String> {
    if password.is_empty() {
        return Ok(String::new());
    }
    hash::hash(password, &salt()?, Cost::DEFAULT)
}

/// Whether `password` is `name`'s: an error for an account authd cannot
/// check, whose line is missing or unreadable.
fn password_is(files: &Files, name: &str, password: &[u8]) -> Result<bool, String> {
    let locked = || {
        format!(
            "{name}'s password cannot be checked: its line in {} is missing or broken",
            accounts::PASSWORDS
        )
    };
    match files.hash(name) {
        None => Err(locked()),
        Some("") => Ok(password.is_empty()),
        Some(phc) => hash::verify(password, phc).map_err(|_| locked()),
    }
}

/// Gives the directory at `path`, root's, to `user` with `mode`; a link
/// there is not followed.
fn give(path: &Path, user: &User, mode: u32) -> io::Result<()> {
    std::os::unix::fs::lchown(path, Some(user.uid), Some(user.gid))?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Puts apart what apps keep at `place` for the number `uid`, whose
/// account is made with a home that was not there: a system installed
/// again over the homes it found knows no removed number, and may give one
/// whose apps' data is another person's still. It stays root's alone, as
/// `.before-UID`, for the administrator to see to.
fn part_app_data(place: &Path, uid: u32) -> io::Result<()> {
    let from = place.join(uid.to_string());
    if !from.try_exists()? {
        return Ok(());
    }
    let named = |tail: String| place.join(format!(".before-{uid}{tail}"));
    let mut to = named(String::new());
    let mut tries = 1;
    while to.try_exists()? {
        tries += 1;
        to = named(format!("-{tries}"));
    }
    fs::rename(&from, &to)?;
    eprintln!(
        "authd: {} was there before the account numbered {uid} was made: it is {} now",
        from.display(),
        to.display()
    );
    Ok(())
}

/// Makes `user`'s home and its folders: the home only the user may
/// enter, the folders as a new file's. A home already there is left as it
/// is.
///
/// The folders are made and given while the home is still root's 0700,
/// and the home is given last, so that the user, who may be running
/// already, can put nothing in authd's way: no link where a folder is
/// to be.
fn make_home(user: &User) -> Result<String, String> {
    let home = Path::new(&user.home);
    let failed =
        |err: io::Error| format!("cannot make {}: {}", home.display(), util::strip_os_error(&err));
    match fs::DirBuilder::new().mode(0o700).create(home) {
        // A removed account's, kept, is still the removed account's
        // (ADR 0220): the administrator decides.
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            let owner = fs::symlink_metadata(home).map_or(user.uid, |m| m.uid());
            return Ok(if owner == user.uid {
                "; its home was there already, and is as it was".into()
            } else {
                let apps = format!("{}/{owner}", accounts::APP_DATA);
                let apps = if Path::new(&apps).exists() {
                    format!("; what its apps kept is in {apps}")
                } else {
                    String::new()
                };
                format!(
                    "; its home was there already, and is user {owner}'s: `elevate chown -R \
                     {}: {}` gives it to {}{apps}",
                    user.name,
                    home.display(),
                    user.name
                )
            });
        }
        other => other.map_err(failed)?,
    }
    for folder in accounts::HOME_FOLDERS {
        let path = home.join(folder);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .and_then(|()| give(&path, user, 0o755))
            .map_err(failed)?;
    }
    give(home, user, 0o700).map_err(failed)?;
    Ok(String::new())
}

/// The home of sessiond's account: its state folder, where it keeps
/// what the accessibility menu has on (sessiond(8)).
const SESSION_HOME: &str = "/system/state/sessiond";

/// Makes the account sessiond runs as, [`accounts::SESSION`], when it is
/// missing: a service's account that no password opens, whose home is
/// sessiond's state folder, made too and the account's alone. The screen
/// requests are that account's to ask (ADR 1120). The account is the
/// member of the [`accounts::DISPLAY`] group, made too, whose number the
/// kernel gives the display's and the input layer's control files, which
/// sessiond opens as the account. Returns the account's number when it
/// was made now.
fn make_session_account() -> Result<Option<u32>, String> {
    let Files { mut users, mut groups, mut passwords, .. } = Files::read()?;
    let existing = users.entries().find(|u| u.name == accounts::SESSION).cloned();
    let (user, new) = match existing {
        Some(user) => (user, false),
        None => {
            let retired = read_text(accounts::RETIRED)
                .map_err(|err| format!("cannot read {}: {err}", accounts::RETIRED))?;
            let user = accounts::add_service(
                &mut users,
                &mut groups,
                accounts::SESSION,
                "The graphical sign-in",
                SESSION_HOME,
                &accounts::retired(&retired),
                None,
            )?;
            // Disabled: no password opens it, ever.
            passwords.retain_entries(|p| p.name != accounts::SESSION);
            let mut password = Password { name: accounts::SESSION.into(), hash: String::new() };
            password.set_disabled(true);
            passwords.push(password);
            (user, true)
        }
    };
    if user.home != SESSION_HOME || !user.is_service() {
        return Err(format!(
            "there is an account {} that is not sessiond's: sessiond cannot start",
            accounts::SESSION
        ));
    }
    let joined = join_display(&mut groups)?;
    if new {
        replace(accounts::PASSWORDS, &passwords.text(), 0o600)
            .and_then(|()| replace(accounts::GROUP, &groups.text(), 0o644))
            .and_then(|()| replace(accounts::PASSWD, &users.text(), 0o644))?;
    } else if joined {
        replace(accounts::GROUP, &groups.text(), 0o644)?;
    }
    let home = Path::new(SESSION_HOME);
    let failed =
        |err: io::Error| format!("cannot make {}: {}", home.display(), util::strip_os_error(&err));
    match fs::DirBuilder::new().mode(0o700).create(home) {
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        other => other.and_then(|()| give(home, &user, 0o700)).map_err(failed)?,
    }
    Ok(new.then_some(user.uid))
}

/// Puts sessiond's account in the [`accounts::DISPLAY`] group, made if
/// there is none. A group of that name with another number is another's,
/// which the account is not put in. Returns whether `groups` changed.
fn join_display(groups: &mut Table<Group>) -> Result<bool, String> {
    if let Some(group) = groups.entries().find(|g| g.name == accounts::DISPLAY) {
        if group.gid != accounts::DISPLAY_GROUP {
            return Err(format!(
                "the group {} has the number {}, not {}: sessiond cannot open the display",
                accounts::DISPLAY,
                group.gid,
                accounts::DISPLAY_GROUP
            ));
        }
        if group.members.iter().any(|m| m == accounts::SESSION) {
            return Ok(false);
        }
    }
    accounts::set_display(groups, accounts::SESSION, true).map(|()| true)
}

impl Authd {
    /// authd with nobody signed in and nothing asked.
    fn new(
        listener: UnixListener,
        names: Option<u32>,
        children: File,
        security_keys: security_keys::SecurityKeys,
    ) -> Authd {
        Authd {
            listener,
            clients: Vec::new(),
            wrong: HashMap::new(),
            names,
            sessions: HashMap::new(),
            unlocked: HashMap::new(),
            next_prompt: 1,
            prompting: None,
            children,
            tickets: HashMap::new(),
            keyrings: HashMap::new(),
            console: console::State::default(),
            blocking: blocking::Blocking::default(),
            helps: Vec::new(),
            people: people::People::default(),
            times: managing::Times::default(),
            family: family::Family::default(),
            ends: lifecycle::Ends::default(),
            screens: screens::Screens::default(),
            sign_in_check: sign_in_check::Check::none(),
            guest: guest::Guest::default(),
            file_services: file_service::FileServices::default(),
            shares: shared::Shares::default(),
            served: served::ServedFolders::default(),
            ssh_agents: ssh_agents::SshAgents::default(),
            drive_jobs: drives::Jobs::default(),
            plans: plans::Plans::default(),
            desktop: desktop::Desktop::default(),
            security_keys,
        }
    }

    fn accept(&mut self, now: Instant) {
        while self.clients.len() < CLIENTS_MAX {
            let stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            let peer = Peer::of(&stream);
            let held = self
                .clients
                .iter()
                .filter(|c| c.peer.process == peer.process && c.is_one_at_once())
                .count();
            let most = if peer.is_root() { CLIENTS_PER_ROOT_PROCESS } else { CLIENTS_PER_PROCESS };
            let mut client = Client::new(stream, peer, now);
            if held >= most {
                let why = format!("more than {most} requests at once from one program");
                client.ended = true;
                client.answer(&Answer::Refused(why), now, now);
            }
            self.clients.push(client);
        }
    }

    /// Reads what client `i` sent; once it has shut its side, answers.
    /// One whose request came, and that hangs up, has gone, and is
    /// answered no more.
    fn read(&mut self, i: usize, now: Instant) {
        let mut buffer = [0u8; 1024];
        loop {
            let client = &mut self.clients[i];
            if client.ended {
                client.done = true;
                return;
            }
            match signin::receive(&client.stream, &mut buffer, &mut client.descriptors) {
                Ok(0) => {
                    client.ended = true;
                    let mut bytes = std::mem::take(&mut client.request);
                    let decoded = Request::decode(&bytes);
                    accounts::wipe(&mut bytes);
                    match decoded {
                        Ok(request) => self.take(i, request, now),
                        Err(why) => self.clients[i].answer(&Answer::Refused(why), now, now),
                    }
                    return;
                }
                Ok(n) => {
                    client.request.extend_from_slice(&buffer[..n]);
                    if client.request.len() > REQUEST_MAX {
                        accounts::wipe(&mut client.request);
                        client.ended = true;
                        let why = "a request longer than authd reads".to_string();
                        client.answer(&Answer::Refused(why), now, now);
                        return;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return,
                Err(_) => {
                    client.done = true;
                    return;
                }
            }
        }
    }

    /// Takes client `i`'s request: now, or when the wrong passwords given
    /// before for the account it checks let it.
    fn take(&mut self, i: usize, request: Request, now: Instant) {
        let peer = self.clients[i].peer;
        let checks = match &request {
            Request::Check { name, .. }
            | Request::Session { name, .. }
            | Request::ScreenSession { name, .. } => Some((name.clone(), peer.source())),
            Request::ScreenUnlock { number, .. } => {
                self.screens.name_of(*number).map(|name| (name.to_string(), peer.source()))
            }
            Request::Passwd { name, .. }
            | Request::SharePassword { name, .. }
            | Request::SecurityKeyAdd { name, .. }
                if !peer.is_root() =>
            {
                Some((name.clone(), peer.source()))
            }
            Request::Elevate { password: Some(_), .. }
            | Request::Unlock { password: Some(_), .. }
            | Request::Rules { password: Some(_), .. }
            | Request::Asks { password: Some(_), .. }
            | Request::AnswerAsk { password: Some(_), .. }
            | Request::Administrator { password: Some(_), .. }
            | Request::Files { password: Some(_), .. }
            | Request::Drives { typed: Some(Prompted::Password(_)), .. }
            | Request::KeyringUnlock { .. } => Some((util::user_name(peer.user), peer.source())),
            // A PC's tries are counted for its address, whatever smbd's
            // connection says, and an SSH client's for its own.
            Request::ShareSignIn { from, authenticate, .. } => {
                ntlm::user_of(authenticate).map(|typed| (typed.to_lowercase(), share_source(from)))
            }
            Request::SshPassword { connection, name, .. } => {
                ssh_from(connection).map(|from| (name.clone(), ssh_source(from)))
            }
            Request::SshHelp { connection, proof: request::HelpProof::Code(_) } => {
                ssh_from(connection).map(|from| (request::HELP_NAME.to_string(), ssh_source(from)))
            }
            // The web console's, for its browser's address, or the
            // person's own requests that carry their password.
            Request::Console(asked) => self.console.turn(asked, peer, &util::user_name(peer.user)),
            _ => None,
        };
        let turn = checks
            .and_then(|key| self.wrong.get(&key))
            .map(|wrong| wrong.next)
            .filter(|&next| next > now);
        match turn {
            // It may wait longer than a connection's time to send: its
            // answer is due then.
            Some(at) => {
                let client = &mut self.clients[i];
                client.waiting = Some((request, at));
                client.deadline = client.deadline.max(at + REQUEST_TIME);
            }
            None => self.run(i, request, now),
        }
    }

    /// Carries out client `i`'s request.
    fn run(&mut self, i: usize, mut request: Request, now: Instant) {
        let peer = self.clients[i].peer;
        let files = Files::read();
        if let Ok(files) = &files {
            self.check_blocking_settings(files);
        }
        // Inside a help screen, nothing asks for a password; in Rescue,
        // authd answers only SSH's sign-ins (ADR 0540).
        let in_help = match &files {
            Ok(files) if rescue::is_rescue() => rescue_mode::refuses(&request, files),
            _ => self.help_refuses(&request, peer),
        };
        let refused = in_help.or_else(|| guest::refused(&request, files.as_ref().ok()?, peer));
        let (answer, at) = match (files, refused) {
            (Err(why), _) | (Ok(_), Some(why)) => (Answer::Refused(why), now),
            (Ok(files), None) => match &request {
                Request::Check { name, password } => self.check(&files, name, password, peer, now),
                Request::Passwd { name, current, new } => {
                    self.passwd(&files, name, current, new, peer, now)
                }
                Request::Add { name, full_name, kind, password, lifecycle } => {
                    let made = Made { name, full_name, kind, password, lifecycle: *lifecycle };
                    (add(files, &made, peer), now)
                }
                Request::NeedsOwner => {
                    let needs = if needs_owner(&files) { "yes" } else { "no" };
                    (Answer::Done(needs.into()), now)
                }
                Request::Owner { name, full_name, password } => {
                    if !peer.is_root() {
                        let why =
                            "only a sign-in program, which runs as root, makes the owner's account";
                        (Answer::Refused(why.into()), now)
                    } else if !needs_owner(&files) {
                        let why = "this computer has an account to sign in with already";
                        (Answer::Refused(why.into()), now)
                    } else {
                        let kind = &Kind::Administrator;
                        let lifecycle = LifecycleChange::default();
                        let made = Made { name, full_name, kind, password, lifecycle };
                        (add(files, &made, peer), now)
                    }
                }
                Request::Reset { name, password } => {
                    (self.reset(&files, name, password, peer), now)
                }
                Request::Disable { name } => (self.disable(&files, name, peer), now),
                Request::Enable { name } => (enable(&files, name, peer), now),
                Request::StepsOf { name } => (console::steps_of(&files, name, peer), now),
                Request::StepsReset { name } => (self.steps_reset(&files, name, peer), now),
                Request::TokenRemoveOf { name, token } => {
                    (console::token_remove_of(&files, name, token, peer), now)
                }
                Request::SecurityKeys { name } => (self.security_keys_of(&files, name, peer), now),
                Request::SecurityKeyAdd { name, password, kind, label, uses, pin, card_key } => {
                    let add = security_keys::KeyAdd { kind: *kind, label, uses, pin, card_key };
                    self.security_key_add(i, &files, name, password, &add, peer, now)
                }
                Request::SecurityKeyRemove { name, number } => {
                    (self.security_key_remove(&files, name, *number, peer), now)
                }
                Request::KeyProof { name, purpose, pin } => {
                    self.key_proof(i, &files, name, *purpose, pin, peer, now)
                }
                Request::EndSession { name, session, kill } => {
                    (self.end_session(&files, name, *session, *kill, peer), now)
                }
                Request::Remove { name } => (self.remove(files, name, peer), now),
                Request::Service { name, whose, home } => {
                    (add_service(files, name, whose, home, peer), now)
                }
                Request::SocketGroup { name, whose } => {
                    (add_socket_group(files, name, whose, peer), now)
                }
                Request::Rename { name, new } => (self.rename(files, name, new, peer), now),
                Request::GroupAdd { name, members } => {
                    (groups::add(files, name, members, peer), now)
                }
                Request::GroupRemove { name } => (groups::remove(files, name, peer), now),
                Request::GroupRename { name, new } => (groups::rename(files, name, new, peer), now),
                Request::GroupMembers { name, change } => {
                    (groups::members(files, name, change, peer), now)
                }
                Request::Set {
                    name,
                    full_name,
                    admin,
                    without_password,
                    console,
                    jobs_signed_out,
                    managers,
                    lifecycle,
                } => {
                    let change = Change {
                        full_name: full_name.as_deref(),
                        admin: *admin,
                        without_password: *without_password,
                        console: *console,
                        jobs_signed_out: *jobs_signed_out,
                        managers: managers.as_deref(),
                        lifecycle: *lifecycle,
                    };
                    (self.set(files, name, &change, peer), now)
                }
                Request::Lifecycle { name } => (lifecycle_of(&files, name, peer), now),
                Request::PasswordPolicy { policy } => (password_policy::set(*policy, peer), now),
                Request::Tiles => (self.tiles(&files, peer), now),
                Request::ScreenSession { name, password } => {
                    self.screen_session(i, &files, name, password, peer, now)
                }
                Request::ScreenNewPassword { ticket, new } => {
                    self.screen_new_password(i, &files, ticket, new, peer, now)
                }
                Request::ScreenReady { number, terminal } => {
                    (self.screen_ready(&files, *number, *terminal, peer), now)
                }
                Request::ScreenTerminal { number, shows } => {
                    (self.screen_terminal(&files, *number, shows, peer), now)
                }
                Request::ScreenApp { activation: Some(token), .. }
                | Request::ScreenProgram { activation: Some(token), .. }
                | Request::ScreenRun { activation: Some(token), .. }
                    if !is_activation(token) =>
                {
                    (screens::failed("what is to bring its window forward is no token"), now)
                }
                Request::ScreenApp { number, id, opens, launched, activation } => {
                    let launcher = (&**id, launched.as_ref());
                    let opens = (*opens, activation.as_deref());
                    (self.screen_app(&files, *number, launcher, opens, peer), now)
                }
                Request::ScreenProgram { number, name, task, folder, whom, activation } => {
                    let launcher = (&**name, task.as_deref(), folder.as_deref());
                    let start = (*whom, activation.as_deref());
                    (self.screen_program(&files, *number, launcher, start, peer), now)
                }
                Request::ScreenRun {
                    number,
                    terminal,
                    administrator,
                    folder,
                    words,
                    activation,
                    ..
                } => {
                    let command = Command { folder: folder.clone(), words: words.clone() };
                    let how = signin::Ran {
                        terminal: *terminal || *administrator,
                        administrator: *administrator,
                        activation: activation.as_deref(),
                    };
                    (self.screen_run(i, &files, *number, &command, how, peer, now), now)
                }
                Request::ScreenAiService { number } => {
                    (self.screen_ai_service(i, &files, *number, peer), now)
                }
                Request::ScreenNotifications { number } => {
                    (self.screen_notifications(i, &files, *number, peer), now)
                }
                Request::RunApp { id, display } => {
                    (self.run_app(i, &files, id, display, peer), now)
                }
                Request::RunData { id } => (self.run_data(i, &files, id, peer), now),
                Request::AppDesktop => (self.app_desktop(i, peer), now),
                Request::AppAgain => (self.app_again(i, &files, peer), now),
                Request::ScreenUnlock { number, password } => {
                    self.screen_unlock(&files, *number, password, peer, now)
                }
                Request::EndScreenSession { number, forced } => {
                    (self.end_screen_session(&files, *number, *forced, peer), now)
                }
                Request::EndProgram { number, process } => {
                    (self.end_program(&files, *number, *process, peer), now)
                }
                Request::GoOnProgram { number, process } => {
                    (self.go_on_program(&files, *number, *process, peer), now)
                }
                Request::ScreenEvents => (self.screen_events(i, &files, peer), now),
                Request::ScreenSessions { numbers } => {
                    (self.screen_sessions(&files, numbers, peer), now)
                }
                Request::PowerMode { profile } => self.power_mode(i, &files, profile, peer, now),
                Request::EjectVolume { name, account } => {
                    self.eject_volume(i, &files, name, account, peer, now)
                }
                Request::SessionOf { login } => (self.session_of(&files, *login, peer), now),
                Request::Guest { on, now: forced } => {
                    (self.guest_request(files, *on, *forced, peer), now)
                }
                Request::SetPicture { name, remove } => {
                    (self.set_picture(i, &files, name, *remove, peer), now)
                }
                Request::AskTimeFor { name, password, minutes } => {
                    self.ask_time_for(&files, name, password, *minutes, peer, now)
                }
                Request::ScreenStart { name, auto, command } => {
                    self.screen_start(i, &files, name, *auto, command, peer, now)
                }
                Request::Session { name, password, term, command, console } => {
                    let at_terminal = signin::At { term, console: *console };
                    let (answer, at) = self.session(
                        i,
                        &files,
                        name,
                        password,
                        at_terminal,
                        command.as_deref(),
                        peer,
                        now,
                    );
                    // A wrong password is in the audit log already; any
                    // other refusal says why a console could not sign in.
                    if let Answer::Refused(why) = &answer
                        && at == now
                    {
                        eprintln!("authd: no session for {}: {why}", shown(name));
                    }
                    (answer, at)
                }
                Request::Elevate {
                    mode,
                    password,
                    ask,
                    term,
                    directory,
                    display,
                    language,
                    command,
                } => {
                    let mode = *mode;
                    let asked = Elevation { mode, term, directory, display, language, command };
                    self.elevate(i, &files, &asked, password.as_deref(), *ask, peer, now)
                }
                Request::Unlock { password, ask } => {
                    self.unlock(&files, password.as_deref(), *ask, peer, now)
                }
                Request::Forget => {
                    if let Some(pane) = Pane::of(peer) {
                        self.unlocked.remove(&pane);
                    }
                    (Answer::Done(String::new()), now)
                }
                Request::Prompts { screen } => {
                    let kind = if *screen { Prompter::Screen } else { Prompter::Console };
                    (self.prompts(i, &files, kind, peer), now)
                }
                Request::Choose { terminal, login, name, question, text } => {
                    let at = (terminal.as_str(), *login);
                    self.choose(&files, peer, at, name, *question, text, now)
                }
                Request::SharePassword { name, current, new } => {
                    self.share_password(&files, name, current, new.as_deref(), peer, now)
                }
                Request::ShareSignIn { from, negotiate, challenge, authenticate } => {
                    let messages = [negotiate.as_slice(), challenge, authenticate];
                    self.share_sign_in(i, &files, from, messages, peer, now)
                }
                Request::NfsWorker { uid } => self.nfs_worker(i, &files, *uid, peer, now),
                Request::SshKey { name, key } => (ssh_key(&files, name, key, peer), now),
                Request::SshPassword { connection, name, password } => {
                    self.ssh_password(&files, connection, name, password, peer, now)
                }
                Request::SshSession { connection, name, proof, term, run, language } => {
                    let asked = SshAsked { connection, name, proof, term, run, language };
                    (self.ssh_session(i, &files, &asked, peer), now)
                }
                Request::SshEnded { ticket } => (self.ssh_ended(ticket, peer), now),
                Request::KeyringSet { .. }
                | Request::KeyringGet { .. }
                | Request::KeyringList
                | Request::KeyringItems
                | Request::KeyringItem { .. }
                | Request::KeyringItemSet { .. }
                | Request::KeyringRemove { .. }
                | Request::KeyringUnlock { .. }
                | Request::KeyringLock => self.keyring(&files, &request, peer, now),
                Request::SshAgentServes { process } => (self.ssh_agent_serves(*process), now),
                Request::Console(asked) => self.console(i, &files, asked, peer, now),
                Request::KerberosTickets { uid } => {
                    (self.kerberos_tickets(&files, *uid, peer), now)
                }
                Request::Job { owner, label, folder, command, environment } => {
                    let asked = jobs::JobAsked { owner, label, folder, command, environment };
                    (self.job(i, &files, &asked, peer), now)
                }
                Request::KeepRunning => (jobs::keep_running(&files, None, peer), now),
                Request::SetKeepRunning { chosen } => {
                    (jobs::keep_running(&files, Some(*chosen), peer), now)
                }
                Request::SshFailed { connection, name } => {
                    (self.ssh_failed(&files, connection, name, peer), now)
                }
                Request::Blocked => (self.blocked_list(&files, peer), now),
                Request::Unblock { address } => (self.unblock(&files, address, peer), now),
                Request::NeverBlock { network, remove } => {
                    (self.never_block(&files, network, *remove, peer), now)
                }
                Request::HelpStart { minutes, key, open_ssh, term, password } => self.help_start(
                    i,
                    &files,
                    *minutes,
                    key.as_deref(),
                    *open_ssh,
                    term,
                    password,
                    peer,
                    now,
                ),
                Request::HelpEnd => (self.help_end(peer, now), now),
                Request::HelpLog { id } => (help::help_log(&files, id.as_deref(), peer), now),
                Request::HelpAllowElevate { password } => {
                    self.help_allow_elevate(&files, password, peer, now)
                }
                Request::SshHelpKey { key } => (self.ssh_help_key(key, peer), now),
                Request::SshHelp { connection, proof } => {
                    self.ssh_help(i, &files, connection, proof, peer, now)
                }
                Request::SshHelpEnded { id } => (self.ssh_help_ended(id, peer, now), now),
                Request::EndShares => {
                    if peer.is_root() {
                        let ended = self.end_shares(None);
                        audit!(
                            "ended the share sessions, {ended}, for process {} (user {})",
                            peer.process,
                            peer.user
                        );
                        (Answer::Done(ended.to_string()), now)
                    } else {
                        let why = "only an administrator, inside elevate, ends the share sessions";
                        (Answer::Refused(why.into()), now)
                    }
                }
                Request::Rules { name, change, password, ask } => {
                    self.rules(&files, name, change.as_ref(), password.as_deref(), *ask, peer, now)
                }
                Request::AskTime { minutes } => {
                    self.family.look_again();
                    (managing::ask_time(&files, *minutes, peer), now)
                }
                Request::InstallCheck(check) => {
                    self.family.look_again();
                    (managing::install_check(&files, check, peer), now)
                }
                Request::Asks { password, ask } => {
                    self.asks(&files, password.as_deref(), *ask, peer, now)
                }
                Request::AiActions { number, client } => {
                    (managing::ai_actions(*number, client, peer), now)
                }
                Request::AskAiActions { number, client } => {
                    self.family.look_again();
                    (managing::ask_ai_actions(&files, *number, client, peer), now)
                }
                Request::AnswerAsk { id, yes, password, ask } => {
                    self.answer_ask(&files, *id, *yes, password.as_deref(), *ask, peer, now)
                }
                Request::Administrator { asked, password } => {
                    let work = (asked.as_str(), password.as_deref());
                    match self.administrators_work(i, &files, work, peer, now) {
                        Some(answer) => answer,
                        // The window server is asked about it first.
                        None => return,
                    }
                }
                Request::Presses => (self.presses(i, peer), now),
                Request::Pressed { id, window } => (self.pressed(*id, *window, peer, now), now),
                Request::Left { window } => (self.left(*window, peer), now),
                Request::ClientsWork(work) => (self.clients_work(*work, peer, now), now),
                Request::Files { asked, password } => {
                    match self.files(i, &files, asked, password.as_deref(), peer, now) {
                        Some(answer) => answer,
                        // Its plan is looked at first.
                        None => return,
                    }
                }
                Request::Drives { asked, typed } => {
                    match self.drives(i, &files, asked, typed.as_ref(), peer, now) {
                        Some(answer) => answer,
                        // The drive is looked at, or a key is tried.
                        None => return,
                    }
                }
                Request::Prompted { id, typed } => {
                    let from = self
                        .clients
                        .iter()
                        .filter(|c| !c.done && c.peer.process == peer.process)
                        .find_map(|c| c.prompter);
                    let allowed = match from {
                        Some(Prompter::Console) => peer.is_root(),
                        Some(Prompter::Screen) => screens::is_sessiond(&files, peer),
                        None => false,
                    };
                    if let Some(from) = from.filter(|_| allowed) {
                        self.prompted(*id, typed, from, peer, now);
                        (Answer::Done(String::new()), now)
                    } else {
                        let why = "only the program that asks for passwords on the consoles or the \
                                   secure screen answers them";
                        (Answer::Refused(why.into()), now)
                    }
                }
            },
        };
        // A password or an answer to ask: the request waits for it.
        if let Some(prompting) = self.prompting.take() {
            // Not with one that was wrong.
            request.wipe();
            self.ask(i, request, prompting, now);
            return;
        }
        request.wipe();
        // A command that starts: its asker is answered once it has.
        if let Some(starting) = &self.clients[i].starting {
            self.clients[i].deadline = starting.until() + REQUEST_TIME;
            return;
        }
        // A security key: its asker is answered once somebody touched it.
        if let Some(proving) = &self.clients[i].proving {
            self.clients[i].deadline = proving.until() + REQUEST_TIME;
            return;
        }
        self.clients[i].answer(&answer, at, now);
    }

    /// A `prompts` connection, client `i`'s, of `kind`: consoled's,
    /// which runs as root, or sessiond's, as the account `session`. A
    /// later one takes over from an earlier one of its kind: the
    /// consoles' prompts are then asked by elevate, and the secure
    /// screen's are told to the new one.
    fn prompts(&mut self, i: usize, files: &Files, kind: Prompter, peer: Peer) -> Answer {
        let (allowed, why, place) = match kind {
            Prompter::Console => (
                peer.is_root(),
                "only consoled, which runs as root, asks for passwords on the consoles",
                "on the consoles",
            ),
            Prompter::Screen => (
                screens::is_sessiond(files, peer),
                "only sessiond, as the account session, asks for passwords on the secure screen",
                "on the secure screen",
            ),
        };
        if !allowed {
            return Answer::Refused(why.into());
        }
        for (j, client) in self.clients.iter_mut().enumerate() {
            if client.prompter == Some(kind) && j != i {
                client.done = true;
            }
        }
        self.clients[i].prompter = Some(kind);
        for client in &mut self.clients {
            if let Some(asked) = &mut client.asked
                && asked.on().0 == kind
            {
                asked.told = false;
            }
        }
        eprintln!("authd: process {} asks for passwords {place}", peer.process);
        Answer::Done(String::new())
    }

    /// A question of bundled's about an app's permission (ADR 0224), for
    /// `name`, asked by a program at `at`, its terminal and its login
    /// session: root's to ask, as bundled runs as root. It waits for
    /// the answer ([`Authd::prompting`]). One from a screen session is
    /// asked on its secure screen (ADR 1123), of its person; one from a
    /// terminal on the consoles, and with nothing to ask there it is
    /// answered `elsewhere` at once. A question for root on the terminal,
    /// or in the screen session, of a command elevated there is asked of
    /// the person who elevated it (ADR 0493).
    #[allow(clippy::too_many_arguments)]
    fn choose(
        &mut self,
        files: &Files,
        peer: Peer,
        at: (&str, u64),
        name: &str,
        question: Question,
        text: &str,
        now: Instant,
    ) -> (Answer, Instant) {
        if !peer.is_root() {
            let why = "only bundled, which runs as root, asks about apps' permissions";
            return (Answer::Refused(why.into()), now);
        }
        let (terminal, login) = at;
        let root = elevate::root_account(files.users.entries().cloned());
        if let Some(session) = self.screens.open_number(login) {
            let person = self.screens.name_of(session).unwrap_or_default().to_string();
            let text = if name == root.name {
                audit!(
                    "{person} is asked on the secure screen of session {session} for root's \
                     command elevated there: {text}"
                );
                format!("As root, through elevate: {text}")
            } else if name == person {
                text.to_string()
            } else {
                // No one else's question is asked on this person's screen.
                return (Answer::Done(request::ELSEWHERE.into()), now);
            };
            let at = Asking::Screen(session);
            self.prompting = Some(Prompting::Choose { at, name: person, question, text });
            return (Answer::Done(String::new()), now);
        }
        // `none`, as /processes says of a program with no terminal.
        if terminal == "none" || !self.has_prompter(Prompter::Console) {
            return (Answer::Done(request::ELSEWHERE.into()), now);
        }
        let elevated = (name == root.name)
            .then(|| {
                elevated_by(&self.sessions, terminal, |process| {
                    proc::process(process).ok().filter(|p| p.user == 0).and_then(|p| p.terminal)
                })
            })
            .flatten();
        let prompting = match elevated {
            Some((process, session)) => {
                audit!(
                    "{} is asked on {} for root's command on {terminal}, elevated process \
                     {process}'s: {text}",
                    session.name,
                    session.terminal
                );
                Prompting::Choose {
                    at: Asking::Console(session.terminal.clone()),
                    name: session.name.clone(),
                    question,
                    text: format!("As root, through elevate: {text}"),
                }
            }
            None => Prompting::Choose {
                at: Asking::Console(terminal.into()),
                name: name.into(),
                question,
                text: text.into(),
            },
        };
        self.prompting = Some(prompting);
        (Answer::Done(String::new()), now)
    }

    /// Where to ask the person of `peer`, acting for `user`, for their
    /// password: on the secure screen of their screen session, if `peer`
    /// runs in one, which waits for sessiond if it is away; else on the
    /// console of `pane`'s terminal, if a program asks there.
    fn password_at(&self, user: &User, pane: Option<&Pane>, peer: Peer) -> Option<Asking> {
        if let Some(session) = self.screens.of_login(peer.login, user.uid) {
            return Some(Asking::Screen(session));
        }
        let pane = pane?;
        self.has_prompter(Prompter::Console).then(|| Asking::Console(pane.terminal.clone()))
    }

    /// Whether a program of `kind` asks for passwords.
    fn has_prompter(&self, kind: Prompter) -> bool {
        self.clients.iter().any(|c| c.prompter == Some(kind) && !c.done)
    }

    /// Has `lines` go to the program of `kind` that asks for passwords;
    /// whether there is one.
    fn tell_prompter(&mut self, kind: Prompter, lines: &str, now: Instant) -> bool {
        match self.clients.iter_mut().find(|c| c.prompter == Some(kind) && !c.done) {
            Some(prompter) => {
                prompter.tell(lines.as_bytes(), now);
                true
            }
            None => false,
        }
    }

    /// Holds client `i`'s `request` while what `prompting` asks for is
    /// asked.
    fn ask(&mut self, i: usize, request: Request, prompting: Prompting, now: Instant) {
        let id = self.next_prompt;
        self.next_prompt += 1;
        let by_key = match &prompting {
            Prompting::Password { name, .. } | Prompting::Plan { name, .. } => {
                self.elevates_by_key(name)
            }
            _ => false,
        };
        let prompt = match prompting {
            Prompting::Password { at: Asking::Console(terminal), name, shown, .. } => {
                Prompt::Ask { id, terminal, name, shown }
            }
            Prompting::Password { at: Asking::Screen(session), name, behind, shown } => {
                let screens::Behind { asker, app, bundle } = behind;
                Prompt::ScreenAsk { id, session, name, asker, app, bundle, shown }
            }
            Prompting::Plan { session, name, again, work } => {
                Prompt::ScreenPlan { id, session, name, again, work }
            }
            Prompting::Drive { session, name, again, lock, keeps, drive, about } => {
                Prompt::ScreenDrive { id, session, name, again, lock, keeps, drive, about }
            }
            Prompting::Choose { at: Asking::Console(terminal), name, question, text } => {
                Prompt::Choose { id, terminal, name, question, text }
            }
            Prompting::Choose { at: Asking::Screen(session), name, question, text } => {
                Prompt::ScreenChoose { id, session, name, question, text }
            }
        };
        let until = now + PROMPT_TIME;
        let mut asked = Asked { id, request, until, prompt, by_key, told: false };
        asked.told = self.tell_prompter(asked.on().0, &asked.lines(), now);
        let client = &mut self.clients[i];
        client.asked = Some(asked);
        client.deadline = until + REQUEST_TIME;
    }

    /// What `from`, the program `prompter`, answered for prompt `id`: the
    /// request that waits for it is taken with it as its password, or
    /// answered. An answer for a prompt the other prompter asks is not
    /// taken.
    fn prompted(
        &mut self,
        id: u64,
        typed: &Prompted,
        from: Prompter,
        prompter: Peer,
        now: Instant,
    ) {
        let Some(j) = self.clients.iter().position(|c| {
            c.asked.as_ref().is_some_and(|a| a.id == id && a.told && a.on().0 == from)
        }) else {
            return;
        };
        let Some(Asked { mut request, .. }) = self.clients[j].asked.take() else { return };
        if let Prompted::Password(typed) = typed {
            self.hand_over_ticket(typed, prompter, self.clients[j].peer);
        }
        let client = &mut self.clients[j];
        let choosing = matches!(request, Request::Choose { .. });
        let answer = match (typed, choosing) {
            (Prompted::Password(typed), false) => {
                if let Request::Elevate { password, ask, .. }
                | Request::Unlock { password, ask }
                | Request::Rules { password, ask, .. }
                | Request::Asks { password, ask }
                | Request::AnswerAsk { password, ask, .. } = &mut request
                {
                    *password = Some(typed.clone());
                    *ask = false;
                }
                match &mut request {
                    Request::Administrator { password, .. } | Request::Files { password, .. } => {
                        *password = Some(typed.clone());
                    }
                    Request::Drives { typed: held, .. } => {
                        *held = Some(Prompted::Password(typed.clone()));
                    }
                    _ => {}
                }
                client.deadline = now + REQUEST_TIME;
                self.take(j, request, now);
                return;
            }
            (Prompted::DriveKey { key, keep }, false)
                if matches!(request, Request::Drives { .. }) =>
            {
                if let Request::Drives { typed: held, .. } = &mut request {
                    *held = Some(Prompted::DriveKey { key: key.clone(), keep: *keep });
                }
                client.deadline = now + REQUEST_TIME;
                self.take(j, request, now);
                return;
            }
            (_, false) if let Some(canceled) = canceled(&request) => canceled,
            (Prompted::Cancelled, false) => Answer::Refused("no password was typed".into()),
            (Prompted::Elsewhere, false) => Answer::Done(request::NEEDS_PASSWORD.into()),
            (Prompted::Chose(choice), true) => Answer::Done(choice.word().into()),
            (Prompted::Cancelled, true) => Answer::Done(request::CANCELLED.into()),
            (Prompted::Elsewhere, true) => Answer::Done(request::ELSEWHERE.into()),
            (Prompted::Password(_) | Prompted::DriveKey { .. }, true)
            | (Prompted::Chose(_) | Prompted::DriveKey { .. }, false) => {
                Answer::Refused("the prompt answered another kind of question".into())
            }
        };
        client.answer(&answer, now, now);
    }

    /// Tells the secure screen's prompter the prompts it has not had,
    /// gives up the prompts whose time is up, and tells the prompters of
    /// those whose asker or screen session went. With consoled gone,
    /// elevate asks for the consoles' itself; with sessiond gone, the
    /// secure screen's wait for it until their time is up, and then
    /// their askers ask for themselves.
    fn tidy_prompts(&mut self, now: Instant) {
        let console = self.has_prompter(Prompter::Console);
        let screen = self.has_prompter(Prompter::Screen);
        let mut gone = Vec::new();
        let mut untold = Vec::new();
        for client in &mut self.clients {
            let Some(asked) = &mut client.asked else { continue };
            let (from, session) = asked.on();
            let choosing = matches!(asked.request, Request::Choose { .. });
            let canceled = canceled(&asked.request);
            let elsewhere = if choosing { request::ELSEWHERE } else { request::NEEDS_PASSWORD };
            let open = session.is_none_or(|n| self.screens.open_number(n).is_some());
            if client.done {
                gone.push((from, asked.id));
                client.asked = None;
            } else if !open {
                // Its screen session ended: nobody is left to answer it.
                gone.push((from, asked.id));
                client.asked = None;
                let answer = if let Some(canceled) = canceled {
                    canceled
                } else if choosing {
                    Answer::Done(request::CANCELLED.into())
                } else {
                    Answer::Refused("the session it was asked in ended".into())
                };
                client.answer(&answer, now, now);
            } else if from == Prompter::Console && !console {
                client.asked = None;
                client.answer(&Answer::Done(elsewhere.into()), now, now);
            } else if asked.until <= now {
                gone.push((from, asked.id));
                client.asked = None;
                let answer = if let Some(canceled) = canceled {
                    canceled
                } else if from == Prompter::Screen && !screen {
                    Answer::Done(elsewhere.into())
                } else if choosing {
                    Answer::Done(request::CANCELLED.into())
                } else {
                    let minutes = PROMPT_TIME.as_secs() / 60;
                    Answer::Refused(format!("no password was typed in {minutes} minutes"))
                };
                client.answer(&answer, now, now);
            } else if from == Prompter::Screen && screen && !asked.told {
                asked.told = true;
                untold.push(asked.lines());
            }
        }
        for lines in untold {
            self.tell_prompter(Prompter::Screen, &lines, now);
        }
        for (from, id) in gone {
            self.tell_prompter(from, &Prompt::Done { id }.encode(), now);
        }
    }

    /// Checks `password` against `name`'s, from `peer`: a wrong one, or
    /// an account there is not, is answered only when the next try may
    /// be made, and the same way, so that neither tells which it was.
    fn check_password(
        &mut self,
        files: &Files,
        name: &str,
        password: &[u8],
        peer: Peer,
        now: Instant,
    ) -> Result<(), (Answer, Instant)> {
        self.check_password_from(files, name, password, peer.source(), peer, now)
    }

    /// Checks `password` as [`Authd::check_password`] does, with the
    /// wrong ones counted for `source`.
    fn check_password_from(
        &mut self,
        files: &Files,
        name: &str,
        password: &[u8],
        source: String,
        peer: Peer,
        now: Instant,
    ) -> Result<(), (Answer, Instant)> {
        self.check_password_why(files, name, password, source, peer, now)
            .map_err(|(answer, at, _)| (answer, at))
    }

    /// Checks `password` as [`Authd::check_password_from`] does, and says
    /// what a refusal refused, for the screens' words (ADR 1120).
    fn check_password_why(
        &mut self,
        files: &Files,
        name: &str,
        password: &[u8],
        source: String,
        peer: Peer,
        now: Instant,
    ) -> Result<(), (Answer, Instant, Checked)> {
        let right = match files.user(name) {
            // The hash is made all the same, so that the time taken does
            // not say whether the account is there.
            None => {
                let _ = hash::verify(password, DECOY);
                Ok(false)
            }
            Some(_) => password_is(files, name, password),
        };
        self.judge(files, name, right, source, peer, now)
    }

    /// What comes of it that what `name` showed was `right`, a password or
    /// a security key's proof, from `source`.
    fn judge(
        &mut self,
        files: &Files,
        name: &str,
        right: Result<bool, String>,
        source: String,
        peer: Peer,
        now: Instant,
    ) -> Result<(), (Answer, Instant, Checked)> {
        let key = (name.to_string(), source);
        let ended = files.user(name).and_then(|user| files.ended(user));
        match (right, ended) {
            // Said only to someone who knows the password, as Linux's
            // login tells of an expired account.
            (Ok(true), _) if files.disabled(name) => {
                self.wrong.remove(&key);
                audit!(
                    "refused {} to process {} (user {}): the account is disabled",
                    shown(name),
                    peer.process,
                    peer.user
                );
                Err((Answer::Refused(disabled_words(name)), now, Checked::Closed))
            }
            (Ok(true), Some(day)) => {
                self.wrong.remove(&key);
                audit!(
                    "refused {} to process {} (user {}): the account ended after {day}",
                    shown(name),
                    peer.process,
                    peer.user
                );
                let why = lifecycle::ended_words(&shown(name), day);
                Err((Answer::Refused(why), now, Checked::Closed))
            }
            (Ok(true), None) => {
                self.wrong.remove(&key);
                Ok(())
            }
            (Ok(false), _) => {
                let (count, next) = self.count_wrong(key, now);
                audit!(
                    "a wrong password for {}, from process {} (user {}); {} in a row",
                    shown(name),
                    peer.process,
                    peer.user,
                    count
                );
                Err((Answer::Refused(request::WRONG_PASSWORD.into()), next, Checked::Wrong))
            }
            (Err(why), _) => Err((Answer::Refused(why), now, Checked::Failed)),
        }
    }

    /// Counts a wrong password or PIN for the account and source `key`: how
    /// many there were in a row, and when the next try is checked.
    fn count_wrong(&mut self, key: (String, String), now: Instant) -> (u32, Instant) {
        let wrong = self.wrong.entry(key).or_insert(Wrong { count: 0, next: now });
        wrong.count += 1;
        wrong.next = now + wait_after(wrong.count);
        (wrong.count, wrong.next)
    }

    /// Starts `name`'s session on the terminal client `i` sent, which is
    /// as `at` says, if `password` is theirs: root's to ask, as sign-in
    /// programs run as root. It runs `command` with the shell's `-c` when
    /// there is one, and the shell as a login shell otherwise. The client
    /// then waits for the session's end.
    #[allow(clippy::too_many_arguments)]
    fn session(
        &mut self,
        i: usize,
        files: &Files,
        name: &str,
        password: &[u8],
        at: signin::At<'_>,
        command: Option<&str>,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let mut descriptors = std::mem::take(&mut self.clients[i].descriptors);
        if !peer.is_root() {
            let why = "only a sign-in program, which runs as root, starts sessions";
            return (Answer::Refused(why.into()), now);
        }
        let terminal = (descriptors.len() == 1).then(|| descriptors.remove(0));
        let Some(terminal) = terminal.filter(IsTerminal::is_terminal) else {
            return (Answer::Refused("a session request comes with its terminal".into()), now);
        };
        let Some(names) = self.names else {
            let why = "authd holds no names capability to start sessions with: its service file \
                       needs `names = true`";
            return (Answer::Refused(why.into()), now);
        };
        let tty = signin::terminal_name(&terminal);
        let checked = self.check_proof(files, name, password, KeyUse::SignIn, peer, now);
        let proof = checked.as_ref().map_or(Proof::Password, |proof| *proof);
        if let Err(refused) = checked {
            // A wrong password at a sign-in is recorded for lastb(1), and
            // for the person whose account it was, who is told at their
            // next sign-in (ADR 0254).
            if matches!(&refused.0, Answer::Refused(why) if why == request::WRONG_PASSWORD) {
                let failed =
                    Event::Failed { name: shown(name), terminal: tty.clone(), from: String::new() };
                match files.user(name) {
                    Some(user) => record(&signins::of(user.uid), user.gid, 0o640, failed),
                    None => record(signins::UNKNOWN, 0, 0o600, failed),
                }
            }
            return refused;
        }
        // A right password is an account's.
        let Some(user) = files.user(name) else {
            return (Answer::Refused(format!("there is no account {}", shown(name))), now);
        };
        // A managed person signs in at this machine in their hours only
        // (ADR 1112), which only one who knows the password learns.
        if let Err(why) = managing::may_sign_in(user, Where::Screen) {
            return (Answer::Refused(why), now);
        }
        // Open before the session's first program runs, which may need it.
        self.open_keyring_at_sign_in(files, user, proof.opens_keyring(password));
        self.open_for_session(user);
        runs::tell_home(user.uid);
        let groups =
            accounts::other_groups(user, &files.groups, radix_abi::names::GROUPS_MAX as usize);
        // Their last sign-in and the wrong passwords typed for them
        // since, then what happened while they were away, come first, on
        // the terminal, before the session's programs write to it.
        let records = read_text(&signins::of(user.uid)).unwrap_or_default();
        let mut lines = latest_lines(&signins::latest(&signins::parse(&records)), name, |time| {
            util::local_time(time, WHEN)
        });
        let notices = Notices::read();
        let theirs = notices.of(name);
        lines.extend(theirs.iter().cloned());
        let missed = jobs::missed_at_sign_in(user);
        lines.extend(missed.iter().map(|(line, _)| line.clone()));
        lines.extend(managing::hours_line(user));
        lines.extend(files.end_line(user));
        lines.extend(self.locked_keyring_line(user, proof));
        if !lines.is_empty()
            && let Ok(copy) = terminal.try_clone()
        {
            let text = format!("\n{}\n\n", lines.join("\n"));
            let _ = File::from(copy).write_all(text.as_bytes());
        }
        let domain = self.people.of(user);
        let change_password = files.lifecycle.must_change(user.uid);
        let first = signin::First { command: command.map(str::as_bytes), change_password };
        match signin::start(names, user, &groups, &terminal, at, first, domain) {
            Ok(process) => {
                let changes =
                    if change_password { ", which asks for a new password first" } else { "" };
                audit!(
                    "{name} signed in on {tty}: session process {process}{changes}, for process {} \
                     (user {})",
                    peer.process,
                    peer.user
                );
                if !theirs.is_empty()
                    && let Err(why) = notices.without(name).write()
                {
                    eprintln!("authd: {why}");
                }
                if let Some((_, told)) = missed
                    && let Err(why) = told.write()
                {
                    eprintln!("authd: {why}");
                }
                note_first_sign_in();
                let process = process as i32;
                let seat = Seat {
                    name: name.into(),
                    terminal: tty.clone(),
                    from: String::new(),
                    session: process as u32,
                    via: String::new(),
                };
                record(&signins::of(user.uid), user.gid, 0o640, Event::In(seat));
                let session = Session {
                    name: name.into(),
                    terminal: tty,
                    from: String::new(),
                    number: user.uid,
                    group: user.gid,
                    elevated: false,
                    remote: false,
                    recorded: true,
                    job: None,
                };
                self.sessions.insert(process, session);
                self.clients[i].session = Some(process);
                (Answer::Done(process.to_string()), now)
            }
            Err(why) => (Answer::Refused(why), now),
        }
    }

    /// Takes in the sessions that ended, and tells the connections that
    /// wait for them.
    fn reap(&mut self, now: Instant) {
        let mut drained = [0u8; 64];
        while (&self.children).read(&mut drained).is_ok_and(|n| n > 0) {}
        while let Some((process, ended)) = sysapi::process::reap_or_stopped() {
            let status = ended.into_raw();
            // A command stopped, as Ctrl+Z stops it: the elevate that waits
            // for it stops too, and asks for it to go on when it does.
            if let Some(stopped) = ended.stopped_signal() {
                if self.sessions.get(&process).is_some_and(Session::is_held_command) {
                    let line = request::stopped(stopped);
                    for client in self.clients.iter_mut().filter(|c| c.session == Some(process)) {
                        client.tell(line.as_bytes(), now);
                    }
                }
                continue;
            }
            if self.help_shell_ended(process, now) || self.eraser_ended(process, ended) {
                continue;
            }
            if self.screen_process_ended(process, ended)
                || self.file_service_ended(process, ended, now)
                || self.server_ended(process, ended, now)
                || self.ssh_agent_ended(process, ended, now)
                || self.plan_ended(process, now)
                || self.drive_job_ended(process, now)
                || self.tune_ended(process, ended)
                || self.sign_in_check_ended(process, ended, now)
            {
                continue;
            }
            run_notes::forget(Path::new(run_notes::FOLDER), u64::from(process.unsigned_abs()));
            self.console.shell_ended(process);
            self.console.follow_ended(process);
            self.permission_ended(process);
            if let Some(session) = self.sessions.remove(&process) {
                if session.is_console_worker() {
                    self.console.worker_ended(process);
                }
                if let Some(label) = &session.job {
                    audit!(
                        "{}'s {} {}, process {process}, ended with status {status:#x}",
                        session.name,
                        if session.is_timer_job() { "job" } else { "command" },
                        shown(label)
                    );
                } else if session.elevated {
                    audit!(
                        "{}'s elevated process {process} on {} ended with status {status:#x}",
                        session.name,
                        session.terminal
                    );
                } else {
                    audit!(
                        "{} signed out on {}: session process {process} ended with status \
                         {status:#x}",
                        session.name,
                        session.terminal
                    );
                    if session.recorded {
                        // How the person came is the `in` line's, which
                        // this one pairs with by the session's number.
                        let seat = Seat {
                            name: session.name.clone(),
                            terminal: session.terminal.clone(),
                            from: session.from.clone(),
                            session: process as u32,
                            via: String::new(),
                        };
                        let out = Event::Out(seat);
                        record(&signins::of(session.number), session.group, 0o640, out);
                    }
                }
            }
            for client in &mut self.clients {
                if client.session == Some(process) {
                    client.session = None;
                    client.relay = None;
                    client.tell(request::ended(status).as_bytes(), now);
                    client.deadline = now + REQUEST_TIME;
                }
            }
            self.close_idle_keyrings();
        }
        self.people.let_go();
        // A person's runtime folder goes with their last session and their
        // last process (ADR 1120).
        let signed_in: HashSet<u32> = self
            .sessions
            .values()
            .filter(|session| !session.elevated)
            .map(|session| session.number)
            .chain(self.screens.people())
            .collect();
        signin::remove_runtime_folders(|number| signed_in.contains(&number));
    }

    /// Checks the password of an elevate or unlock request from `peer`,
    /// `user`, in `pane`: none is needed in a pane unlocked, from root, or
    /// from a member of the elevate-without-password group; otherwise one
    /// must come, and be `user`'s. Whether one was typed, or
    /// the answer to give: `ok password` when one is needed and none came.
    /// When `ask` lets it, the secure screen of the asker's screen
    /// session, or the pane's console if a program asks for passwords on
    /// the consoles, is to ask for it instead ([`Authd::password_at`],
    /// [`Authd::prompting`]).
    #[allow(clippy::too_many_arguments)]
    fn authorize(
        &mut self,
        files: &Files,
        user: &User,
        pane: Option<&Pane>,
        password: Option<&[u8]>,
        ask: bool,
        peer: Peer,
        now: Instant,
    ) -> Result<Option<Proof>, (Answer, Instant)> {
        let open = pane.and_then(|p| self.unlocked.get(p)).is_some_and(|&until| until > now);
        // An administrator of the elevate-without-password group, as a
        // cloud machine's account is, is asked for none (ADR 0328).
        if open || peer.is_root() || accounts::elevates_without_password(user, &files.groups) {
            return Ok(None);
        }
        let Some(password) = password else {
            if ask && let Some(at) = self.password_at(user, pane, peer) {
                let behind = match at {
                    Asking::Screen(session) => self.screens.asker_of(peer.process, session),
                    Asking::Console(_) => screens::Behind::default(),
                };
                let (name, shown) = (user.name.clone(), String::new());
                self.prompting = Some(Prompting::Password { at, name, behind, shown });
            }
            return Err((Answer::Done(request::NEEDS_PASSWORD.into()), now));
        };
        self.check_proof(files, &user.name, password, KeyUse::Elevate, peer, now).map(Some)
    }

    /// Runs `asked` as an administrator for `peer`, client `i`, with the
    /// descriptors it sent: an administrator's to ask, with their
    /// password unless their pane is unlocked. The client then waits for
    /// the command's end, and passes signals on through its pipe.
    #[allow(clippy::too_many_arguments)]
    fn elevate(
        &mut self,
        i: usize,
        files: &Files,
        asked: &Elevation<'_>,
        password: Option<&[u8]>,
        ask: bool,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let mut descriptors = std::mem::take(&mut self.clients[i].descriptors);
        let pane = Pane::of(peer);
        let terminal = pane.as_ref().map_or_else(|| NO_TERMINAL.into(), |p| p.terminal.clone());
        let user = match administrator(files, peer) {
            Ok(user) => user.clone(),
            Err(why) => {
                audit!(
                    "{}, not an administrator, asked to elevate on {terminal}: {}, for process {}",
                    util::user_name(peer.user),
                    elevate::shown_command(asked.command),
                    peer.process
                );
                return (Answer::Refused(why), now);
            }
        };
        let root = elevate::root_account(files.users.entries().cloned());
        let plan: Plan = match elevate::plan(asked.mode, asked.command, asked.directory, &root) {
            Ok(plan) => plan,
            Err(why) => return (Answer::Refused(why), now),
        };
        if descriptors.len() != 4 {
            let why = "an elevate request comes with the command's three descriptors and a pipe";
            return (Answer::Refused(why.into()), now);
        }
        // From a help screen whose owner allows it, with no password; its
        // command runs in the screen's domain, which the session's end
        // stops (ADR 0540).
        let help_domain = match self.help_domain(peer) {
            Ok(domain) => domain,
            Err(why) => return (Answer::Refused(why), now),
        };
        let in_help = help_domain.is_some();
        let authorized = if in_help {
            Ok(None)
        } else {
            self.authorize(files, &user, pane.as_ref(), password, ask, peer, now)
        };
        let typed = match authorized {
            Ok(typed) => typed,
            Err(answer) => {
                // Asked on a console: the request keeps its descriptors
                // until the password comes.
                if let Some(Prompting::Password { shown, .. }) = &mut self.prompting {
                    shown.clone_from(&plan.shown);
                    self.clients[i].descriptors = descriptors;
                }
                return answer;
            }
        };
        let relay = descriptors.pop();
        let mut env = elevate::environment(&root, &user, asked.term, asked.language, &plan.shown);
        // A help screen is a console's: its commands show no windows. One
        // asked for in a screen session shows in that session, whatever
        // socket the asker named (ADR 1120).
        let display = match self.screens.open_number(peer.login) {
            Some(number) => Some(format!("WAYLAND_DISPLAY={}", signin::wayland_display(number))),
            None => elevate::display(asked.display, peer.user),
        };
        env.extend(display.filter(|_| !in_help));
        // Anywhere else, in the asker's own domain, as their sessions run
        // (ADR 0946).
        let domain = help_domain.or_else(|| self.people.of(&user));
        let process = match elevate::start(&descriptors, &plan, &env, domain, peer.login) {
            Ok(process) => process as i32,
            Err(why) => return (Answer::Refused(why), now),
        };
        if let Some(pane) = pane
            && !in_help
        {
            self.unlocked.insert(pane, now + elevate::UNLOCKED_FOR);
        }
        let how = match typed {
            None if in_help => "allowed in a help session",
            Some(proof) => proof.words(),
            None if accounts::elevates_without_password(&user, &files.groups) => {
                "no password needed"
            }
            None => "unlocked",
        };
        audit!(
            "{} elevated on {terminal} ({how}): process {process} runs {}, for process {}",
            user.name,
            plan.shown,
            peer.process
        );
        let session = Session {
            name: user.name,
            terminal,
            from: String::new(),
            number: user.uid,
            group: user.gid,
            elevated: true,
            remote: false,
            recorded: false,
            job: None,
        };
        self.sessions.insert(process, session);
        self.hold(i, process, relay);
        (Answer::Done(process.to_string()), now)
    }

    /// Keeps client `i`'s connection while the command `process` runs
    /// ([`Session::is_held_command`]), passing on the signals its pipe,
    /// `relay`, asks for.
    fn hold(&mut self, i: usize, process: i32, relay: Option<OwnedFd>) {
        let client = &mut self.clients[i];
        client.session = Some(process);
        client.relay = relay.map(|fd| {
            let _ = sysapi::fd::set_nonblocking(&fd, true);
            (fd, Vec::new())
        });
    }

    /// Unlocks elevate in `peer`'s pane for 15 minutes, or 15 more.
    fn unlock(
        &mut self,
        files: &Files,
        password: Option<&[u8]>,
        ask: bool,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let user = match administrator(files, peer) {
            Ok(user) => user.clone(),
            Err(why) => return (Answer::Refused(why), now),
        };
        let Some(pane) = Pane::of(peer) else {
            let why = "elevate unlocks a terminal pane, and this program has no terminal";
            return (Answer::Refused(why.into()), now);
        };
        match self.authorize(files, &user, Some(&pane), password, ask, peer, now) {
            Ok(typed) => {
                if typed.is_some() {
                    audit!(
                        "{} unlocked elevate on {} for 15 minutes, for process {}",
                        user.name,
                        pane.terminal,
                        peer.process
                    );
                }
                self.unlocked.insert(pane, now + elevate::UNLOCKED_FOR);
                (Answer::Done(String::new()), now)
            }
            Err(answer) => answer,
        }
    }

    /// Reads what elevate wrote to client `i`'s pipe, and passes on the
    /// signals it asks for to the command and those it started, its
    /// process group. The pipe's end is elevate's end: the command is
    /// then hung up.
    fn relay(&mut self, i: usize) {
        let client = &mut self.clients[i];
        let Some(process) = client.session else { return };
        let Some((fd, pending)) = &mut client.relay else { return };
        let mut buffer = [0u8; 256];
        let mut gone = false;
        loop {
            match sysapi::fd::read(&*fd, &mut buffer) {
                Ok(0) => gone = true,
                Ok(n) => {
                    pending.extend_from_slice(&buffer[..n]);
                    // Nothing elevate writes is this long without a newline.
                    if pending.len() > 1024 {
                        pending.clear();
                    }
                    continue;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => gone = true,
            }
            break;
        }
        while let Some(end) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            match Relay::decode(&String::from_utf8_lossy(&line[..end])) {
                Some(Relay::Signal(signal)) => signal_command(process, signal),
                Some(Relay::Continue) => signal_command(process, libc::SIGCONT),
                None => {}
            }
        }
        if gone {
            client.relay = None;
            signal_command(process, libc::SIGHUP);
        }
    }

    /// Hangs up the commands whose asker, elevate or admind, went away
    /// before they ended, as a closed terminal would.
    fn hang_up_orphans(&self) {
        for client in self.clients.iter().filter(|c| c.done) {
            if let Some(process) = client.session
                && self.sessions.get(&process).is_some_and(Session::is_held_command)
            {
                signal_command(process, libc::SIGHUP);
            }
        }
    }

    fn check(
        &mut self,
        files: &Files,
        name: &str,
        password: &[u8],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        // A program checks only the password of the user it runs for, as
        // a screen lock does; sign-in, which checks anyone's, runs as
        // root, and so may sessiond, which draws the system's screens
        // (ADR 1120). The answer is the same whether the account is there.
        let anyone = peer.is_root() || screens::is_sessiond(files, peer);
        if !anyone && files.user(name).is_none_or(|u| u.uid != peer.user) {
            let why = "a program checks only the password of the user it runs for";
            return (Answer::Refused(why.into()), now);
        }
        match self.check_proof(files, name, password, KeyUse::SignIn, peer, now) {
            Ok(_) => (Answer::Done(String::new()), now),
            Err(refused) => refused,
        }
    }

    /// Sets `name`'s sharing password to `new`, or clears it (ADR 0228):
    /// their own to change, after the password they sign in with, or
    /// root's. Clearing it ends their share sessions.
    #[allow(clippy::too_many_arguments)]
    fn share_password(
        &mut self,
        files: &Files,
        name: &str,
        current: &[u8],
        new: Option<&[u8]>,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let refused = |why: String| (Answer::Refused(why), now);
        if !peer.is_root() {
            if files.user(name).is_none_or(|u| u.uid != peer.user) {
                return refused(
                    "you change only your own sharing password: an administrator changes \
                     another's inside elevate"
                        .into(),
                );
            }
            if let Err(refusal) = self.check_password(files, name, current, peer, now) {
                return refusal;
            }
        }
        let Some(user) = files.user(name) else {
            return refused(format!("there is no account {}", shown(name)));
        };
        if !user.is_person() {
            return refused(format!(
                "{} is not a person's account: only people sign in to the shares",
                shown(name)
            ));
        }
        let mut sharing = files.sharing.clone();
        let had = sharing.entries().any(|p| p.name == name);
        match new {
            Some([]) => {
                return refused(format!(
                    "a sharing password cannot be empty: with none, anyone on the network could \
                     sign in as {name}. To stop sharing as {name}, clear it with share password \
                     --clear"
                ));
            }
            Some(password) => {
                let Some(hash) = ntlm::nt_hash(password) else {
                    return refused(
                        "a sharing password is text, UTF-8, as Windows sends it".into(),
                    );
                };
                let hash = ntlm::hex(&hash);
                if had {
                    for line in sharing.entries_mut().filter(|p| p.name == name) {
                        line.hash.clone_from(&hash);
                    }
                } else {
                    sharing.push(Password { name: name.into(), hash });
                }
            }
            None if !had => return (Answer::Done(format!("{name} had no sharing password")), now),
            None => sharing.retain_entries(|p| p.name != name),
        }
        if let Err(why) = replace(accounts::SHARING, &sharing.text(), 0o600) {
            return refused(why);
        }
        let ended = if new.is_none() { self.end_shares(Some(user.uid)) } else { 0 };
        audit!(
            "{} {name}'s sharing password, for process {} (user {}){}",
            if new.is_some() { "set" } else { "cleared" },
            peer.process,
            peer.user,
            if ended > 0 { format!("; {ended} share sessions ended") } else { String::new() }
        );
        (Answer::Done(String::new()), now)
    }

    /// Checks a Windows PC's sign-in to the shares, `messages`, NTLM's
    /// NEGOTIATE, CHALLENGE and AUTHENTICATE, from `from` (ADR 0228):
    /// smbd's to ask, which runs as root. On a right sharing password,
    /// starts smbd's worker as the person, with the descriptors client
    /// `i` sent, and answers with their name and the session key.
    fn share_sign_in(
        &mut self,
        i: usize,
        files: &Files,
        from: &str,
        messages: [&[u8]; 3],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let refused = |why: &str| (Answer::Refused(why.into()), now);
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        if !peer.is_root() {
            return refused("only smbd, which runs as root, signs PCs in to the shares");
        }
        let Ok([session, connection, log]) = <[OwnedFd; 3]>::try_from(descriptors) else {
            return refused(
                "a share sign-in comes with three descriptors: the session's pipe, the \
                 connection and the log",
            );
        };
        let Some(names) = self.names else {
            return refused(
                "authd holds no names capability to start share sessions with: its service file \
                 needs `names = true`",
            );
        };
        if let Some(why) = self.blocked_why(from) {
            return refused(&why);
        }
        let [negotiate, challenge, authenticate] = messages;
        let typed = match ntlm::Authenticate::parse(authenticate) {
            Ok(message) => message.user,
            Err(why) => return refused(&why.to_string()),
        };
        let key = (typed.to_lowercase(), share_source(from));
        let user = files.share_account(&typed).filter(|u| u.is_person()).cloned();
        let hash = user.as_ref().and_then(|u| files.sharing_hash(&u.name));
        let checked = match hash {
            Some(hash) => ntlm::check(&hash, negotiate, challenge, authenticate),
            // The same work, so that the time taken does not say whether
            // the account is there, or has a sharing password.
            None => {
                let _ = ntlm::check(&[0; ntlm::KEY], negotiate, challenge, authenticate);
                Err(Refusal::Wrong)
            }
        };
        let session_key = match checked {
            Ok(session_key) => session_key,
            Err(Refusal::Wrong) => {
                let wrong = self.wrong.entry(key).or_insert(Wrong { count: 0, next: now });
                wrong.count += 1;
                wrong.next = now + wait_after(wrong.count);
                audit!(
                    "a wrong sharing password for {}, from {}; {} in a row",
                    shown(&typed),
                    shown(from),
                    wrong.count
                );
                let failed = Event::Failed {
                    name: shown(&typed),
                    terminal: SHARE_TERMINAL.into(),
                    from: shown(from),
                };
                let next = wrong.next;
                match &user {
                    Some(user) => record(&signins::of(user.uid), user.gid, 0o640, failed),
                    None => record(signins::UNKNOWN, 0, 0o600, failed),
                }
                self.sign_in_failed(files, from, blocking::Failed::SharePassword, Some(&typed));
                return (Answer::Refused(request::WRONG_PASSWORD.into()), next);
            }
            Err(why) => {
                audit!("refused a share sign-in as {} from {}: {why}", shown(&typed), shown(from));
                return refused(&why.to_string());
            }
        };
        self.wrong.remove(&key);
        self.sign_in_right(from);
        // A right password is an account's.
        let Some(user) = user else {
            return refused(request::WRONG_PASSWORD);
        };
        if files.disabled(&user.name) {
            audit!(
                "refused {} a share sign-in from {}: the account is disabled",
                user.name,
                shown(from)
            );
            return refused(&format!("the account {} is disabled", user.name));
        }
        if let Some(day) = files.ended(&user) {
            audit!(
                "refused {} a share sign-in from {}: the account ended after {day}",
                user.name,
                shown(from)
            );
            return refused(&lifecycle::ended_words(&user.name, day));
        }
        if let Err(why) = managing::may_sign_in(&user, Where::Shares) {
            audit!("refused {} a share sign-in from {}: {why}", user.name, shown(from));
            return refused(&why);
        }
        let groups =
            accounts::other_groups(&user, &files.groups, radix_abi::names::GROUPS_MAX as usize);
        let domain = self.people.of(&user);
        match signin::start_share(names, &user, &groups, [&session, &connection, &log], domain) {
            Ok(process) => {
                audit!(
                    "{} signed in to the shares from {}: share session process {process}",
                    user.name,
                    shown(from)
                );
                let seat = Seat {
                    name: user.name.clone(),
                    terminal: SHARE_TERMINAL.into(),
                    from: shown(from),
                    session: process as u32,
                    via: String::new(),
                };
                record(&signins::of(user.uid), user.gid, 0o640, Event::In(seat));
                let session = Session {
                    name: user.name.clone(),
                    terminal: SHARE_TERMINAL.into(),
                    from: shown(from),
                    number: user.uid,
                    group: user.gid,
                    elevated: false,
                    remote: false,
                    recorded: true,
                    job: None,
                };
                self.sessions.insert(process as i32, session);
                (Answer::Done(format!("{} {}", user.name, ntlm::hex(&session_key))), now)
            }
            Err(why) => (Answer::Refused(why), now),
        }
    }

    /// Signs a person in over SSH and starts their session (ADR 0347),
    /// for sshd: once the signature of what the client signed is the
    /// key's, and the person's authorized keys name the key. Client `i`
    /// then waits for the session's end, as a console's sign-in does.
    fn ssh_session(&mut self, i: usize, files: &Files, asked: &SshAsked, peer: Peer) -> Answer {
        let refused = |why: String| Answer::Refused(why);
        let mut descriptors = std::mem::take(&mut self.clients[i].descriptors);
        if !peer.is_root() {
            return refused("only sshd, which runs as root, signs people in over SSH".into());
        }
        let Some(names) = self.names else {
            return refused(
                "authd holds no names capability to start sessions with: its service file needs \
                 `names = true`"
                    .into(),
            );
        };
        let Some(from) = ssh_from(asked.connection) else {
            return refused("an SSH sign-in names its connection as SSH_CONNECTION does".into());
        };
        let running = self.sessions.values().filter(|s| s.remote).count();
        if running >= SSH_SESSIONS_MAX {
            return refused(format!("there are {SSH_SESSIONS_MAX} SSH sessions at once already"));
        }
        let terminal = (descriptors.len() == 1).then(|| descriptors.remove(0));
        let terminal = terminal.filter(IsTerminal::is_terminal);
        let pipes = <[OwnedFd; 3]>::try_from(descriptors).ok();
        let io = match (&terminal, &pipes) {
            (Some(tty), _) => signin::SshIo::Terminal(tty),
            (None, Some([input, output, error])) => signin::SshIo::Pipes([input, output, error]),
            (None, None) => {
                return refused(
                    "an SSH session comes with its terminal, or with three descriptors".into(),
                );
            }
        };
        // How they signed in first: sshd's word is not taken (ADRs 0347
        // and 0348).
        let (user, with) = match asked.proof {
            SshProof::Key { signed, signature } => {
                let request = match sshkeys::verify(signed, signature) {
                    Ok(request) if request.user == asked.name => request,
                    Ok(_) => {
                        return refused("the signed sign-in request names another account".into());
                    }
                    Err(why) => {
                        audit!(
                            "refused an SSH sign-in as {} from {from}: {why}",
                            shown(asked.name)
                        );
                        return refused(why.into());
                    }
                };
                let with = format!("key {}", sshkeys::fingerprint(request.key));
                match ssh_person(files, asked.name, request.key) {
                    Ok(user) => (user, with),
                    Err(why) => {
                        audit!(
                            "refused an SSH sign-in as {} from {from} with {with}: {why}",
                            shown(asked.name)
                        );
                        return refused(why);
                    }
                }
            }
            SshProof::Ticket(ticket) => {
                let given = self.tickets.get(ticket.as_slice()).is_some_and(|given| {
                    given.process == peer.process
                        && given.name == asked.name
                        && given.connection == asked.connection
                });
                if !given {
                    audit!(
                        "refused an SSH session as {} from {from}: a password's ticket authd did \
                         not give that connection, for process {}",
                        shown(asked.name),
                        peer.process
                    );
                    return refused("authd gave this connection no such ticket".into());
                }
                match ssh_password_person(files, asked.name) {
                    Ok(user) => (user, "a password".to_string()),
                    Err(why) => {
                        audit!(
                            "refused an SSH session as {} from {from} with a password: {why}",
                            shown(asked.name)
                        );
                        return refused(why);
                    }
                }
            }
        };
        // In Rescue, an administrator's session is Rescue's menu, as root,
        // on a terminal (ADR 0540).
        if rescue::is_rescue() {
            let Some(tty) = terminal.as_ref().filter(|_| matches!(asked.run, SshRun::Shell)) else {
                return refused(
                    "in Rescue, SSH gives Rescue's menu alone, on a terminal: no command, SFTP or \
                     forwarding"
                        .into(),
                );
            };
            let process = match rescue_mode::start_menu(user, tty, asked.connection, asked.term) {
                Ok(process) => process as i32,
                Err(why) => return refused(why),
            };
            let tty = signin::terminal_name(tty);
            audit!(
                "{} signed in to Rescue over SSH from {from} with {with}: its menu on {tty}, \
                 session process {process}",
                user.name
            );
            let session = Session {
                name: user.name.clone(),
                terminal: tty,
                from: shown(from),
                number: user.uid,
                group: user.gid,
                elevated: false,
                remote: true,
                recorded: false,
                job: None,
            };
            self.sessions.insert(process, session);
            self.clients[i].session = Some(process);
            return Answer::Done(process.to_string());
        }
        let (command, what): (Option<&[u8]>, &str) = match asked.run {
            SshRun::Shell => (None, "a shell"),
            SshRun::Command(command) => (Some(command), "a command"),
            SshRun::Sftp => (Some(SFTP_SERVER.as_bytes()), "SFTP"),
            SshRun::Forward => (None, "forwarding"),
        };
        let forwarder = match (asked.run, &io) {
            (SshRun::Forward, signin::SshIo::Pipes(pipes)) => Some(*pipes),
            (SshRun::Forward, signin::SshIo::Terminal(_)) => {
                return refused("a connection's forwarder runs on pipes, not a terminal".into());
            }
            _ => None,
        };
        let shell = command.is_none() && forwarder.is_none();
        // A new password is asked for on a terminal alone (ADR 1115).
        let change_password = files.lifecycle.must_change(user.uid);
        if change_password && terminal.is_none() {
            audit!(
                "refused {} {what} over SSH from {from} with {with}: the password must be \
                 changed first, which needs a terminal",
                user.name
            );
            return refused(lifecycle::change_first_words(&user.name));
        }
        self.open_for_session(user);
        runs::tell_home(user.uid);
        let groups =
            accounts::other_groups(user, &files.groups, radix_abi::names::GROUPS_MAX as usize);
        let language: Vec<String> =
            asked.language.iter().filter(|l| request::ssh_language(l)).cloned().collect();
        let (tty, term) = match &terminal {
            Some(tty) => (signin::terminal_name(tty), Some(signin::terminal_type(asked.term))),
            None => (SSH_TERMINAL.to_string(), None),
        };
        let tty_path = terminal.is_some().then(|| format!("/dev/{tty}"));
        let mut env =
            signin::ssh_environment(user, term, tty_path.as_deref(), asked.connection, &language);
        // A client that forwards its agent is offered that one.
        if let Some(agent) = signin::forwarded_agent(user, asked.language) {
            env.retain(|setting| !setting.starts_with("SSH_AUTH_SOCK="));
            env.push(agent.clone());
        }
        // On a terminal, a shell's session first shows the last sign-in,
        // the wrong passwords since, and what happened while they were
        // away, as a console's does.
        let notices = Notices::read();
        let theirs = if shell { notices.of(&user.name) } else { Vec::new() };
        let missed = if shell { jobs::missed_at_sign_in(user) } else { None };
        if let Some(tty) = terminal.as_ref().filter(|_| shell) {
            let mut lines = theirs.clone();
            lines.extend(missed.iter().map(|(line, _)| line.clone()));
            lines.extend(files.end_line(user));
            greet(tty, user, &lines);
        }
        let domain = self.people.of(user);
        let started = match forwarder {
            Some(pipes) => signin::start_forwarder(names, user, &groups, pipes, env, domain),
            None => {
                let first = signin::First { command, change_password };
                signin::start_ssh(names, user, &groups, &io, env, first, domain)
            }
        };
        let process = match started {
            Ok(process) => process as i32,
            Err(why) => return refused(why),
        };
        audit!(
            "{} signed in over SSH from {from} with {with}: {what} on {tty}, session process \
             {process}",
            user.name
        );
        if !theirs.is_empty()
            && let Err(why) = notices.without(&user.name).write()
        {
            eprintln!("authd: {why}");
        }
        if let Some((_, told)) = missed
            && let Err(why) = told.write()
        {
            eprintln!("authd: {why}");
        }
        let recorded = terminal.is_some();
        if recorded {
            let seat = Seat {
                name: user.name.clone(),
                terminal: tty.clone(),
                from: shown(from),
                session: process as u32,
                via: "ssh".into(),
            };
            record(&signins::of(user.uid), user.gid, 0o640, Event::In(seat));
        }
        let session = Session {
            name: user.name.clone(),
            terminal: tty,
            from: shown(from),
            number: user.uid,
            group: user.gid,
            elevated: false,
            remote: true,
            recorded,
            job: None,
        };
        self.sessions.insert(process, session);
        self.clients[i].session = Some(process);
        Answer::Done(process.to_string())
    }

    /// Checks `name`'s `password` for an SSH client at `connection`, for
    /// sshd (ADR 0348), as a console's: a wrong one is answered when the
    /// next try may be made, counted for the client's address, and
    /// recorded for lastb(1). A right one, of a person's account that is
    /// not disabled, is answered with a ticket that starts their sessions
    /// for this connection's process alone, until it says the connection
    /// ended.
    fn ssh_password(
        &mut self,
        files: &Files,
        connection: &str,
        name: &str,
        password: &[u8],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let refused = |why: String| (Answer::Refused(why), now);
        if !peer.is_root() {
            return refused("only sshd, which runs as root, checks passwords over SSH".into());
        }
        let Some(from) = ssh_from(connection) else {
            return refused("an SSH sign-in names its connection as SSH_CONNECTION does".into());
        };
        // As OpenSSH's PermitEmptyPasswords no: an account whose password
        // is empty signs in at the console alone.
        if password.is_empty() {
            return refused("an empty password signs no one in over SSH".into());
        }
        if let Some(why) = self.blocked_why(from) {
            return refused(why);
        }
        if let Err((answer, at)) =
            self.check_password_from(files, name, password, ssh_source(from), peer, now)
        {
            if matches!(&answer, Answer::Refused(why) if why == request::WRONG_PASSWORD) {
                let failed = Event::Failed {
                    name: shown(name),
                    terminal: SSH_TERMINAL.into(),
                    from: shown(from),
                };
                match files.user(name) {
                    Some(user) => record(&signins::of(user.uid), user.gid, 0o640, failed),
                    None => record(signins::UNKNOWN, 0, 0o600, failed),
                }
                self.sign_in_failed(files, from, blocking::Failed::SshPassword, Some(name));
            }
            return (answer, at);
        }
        self.sign_in_right(from);
        let user = match ssh_password_person(files, name) {
            Ok(user) => user,
            Err(why) => {
                audit!(
                    "refused an SSH sign-in as {} from {from} with a password: {why}",
                    shown(name)
                );
                return refused(why);
            }
        };
        let mut ticket = vec![0; SSH_TICKET_LENGTH];
        if let Err(err) =
            File::open("/devices/urandom").and_then(|mut random| random.read_exact(&mut ticket))
        {
            return refused(format!("cannot read /devices/urandom: {err}"));
        }
        let oldest = (self.tickets.len() >= TICKETS_MAX)
            .then(|| self.tickets.iter().min_by_key(|(_, given)| given.given))
            .flatten()
            .map(|(oldest, _)| oldest.clone());
        if let Some(gone) = oldest.and_then(|oldest| self.tickets.remove(&oldest)) {
            eprintln!(
                "authd: {TICKETS_MAX} tickets for SSH passwords are kept: {}'s, from {}, the \
                 oldest, goes",
                gone.name, gone.connection
            );
        }
        let answer = request::hex(&ticket);
        self.open_keyring_at_sign_in(files, user, password);
        let given = Ticket {
            name: user.name.clone(),
            number: user.uid,
            connection: connection.into(),
            process: peer.process,
            given: now,
        };
        self.tickets.insert(ticket, given);
        (Answer::Done(answer), now)
    }

    /// sshd's connection whose process was given `ticket` ended: the
    /// ticket goes.
    fn ssh_ended(&mut self, ticket: &[u8], peer: Peer) -> Answer {
        match self.tickets.get(ticket) {
            Some(given) if peer.is_root() && given.process == peer.process => {
                self.tickets.remove(ticket);
                self.close_idle_keyrings();
                Answer::Done(String::new())
            }
            _ => Answer::Refused("authd gave this process no such ticket".into()),
        }
    }

    /// Starts an NFS worker for nfsd (ADR 0343): as the person numbered
    /// `uid`, or as no one for root, for a number with no person's
    /// account and for a disabled one, in a view of the folders of the
    /// shares NFS serves. NFS's AUTH_SYS takes a client at its word for
    /// who calls: the shares name the networks it may call from.
    fn nfs_worker(
        &mut self,
        i: usize,
        files: &Files,
        uid: u32,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let refused = |why: &str| (Answer::Refused(why.into()), now);
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        if !peer.is_root() {
            return refused("only nfsd, which runs as root, starts NFS workers");
        }
        let Ok([requests, answers, log]) = <[OwnedFd; 3]>::try_from(descriptors) else {
            return refused(
                "an NFS worker comes with three descriptors: its pipe from nfsd, its pipe to \
                 nfsd and the log",
            );
        };
        let Some(names) = self.names else {
            return refused(
                "authd holds no names capability to start NFS workers with: its service file \
                 needs `names = true`",
            );
        };
        let person = files
            .users
            .entries()
            .find(|u| {
                u.uid == uid
                    && u.is_person()
                    && !files.disabled(&u.name)
                    && files.ended(u).is_none()
            })
            .cloned();
        let (user, groups) = match person {
            Some(user) => {
                let groups = accounts::other_groups(
                    &user,
                    &files.groups,
                    radix_abi::names::GROUPS_MAX as usize,
                );
                (user, groups)
            }
            None => (signin::nobody(), Vec::new()),
        };
        let shares = nfs_shares();
        match signin::start_nfs(names, &user, &groups, [&requests, &answers, &log], &shares) {
            Ok(process) => {
                audit!(
                    "started an NFS worker as {} for number {uid}, with {} shares: process {process}",
                    user.name,
                    shares.len()
                );
                (Answer::Done(user.name), now)
            }
            Err(why) => (Answer::Refused(why), now),
        }
    }

    /// Ends the share sessions, or those of the account numbered `only`:
    /// how many were asked to end.
    fn end_shares(&mut self, only: Option<u32>) -> u32 {
        let mut ended = 0;
        for (&process, session) in &self.sessions {
            if session.terminal == SHARE_TERMINAL && only.is_none_or(|n| n == session.number) {
                signal_command(process, libc::SIGTERM);
                ended += 1;
            }
        }
        ended
    }

    /// Sets administrator `name`'s password to `password` from the
    /// startup-trouble menu (ADR 0253): root's to ask, only while the
    /// kernel was started for startup trouble. It is a security event, and
    /// every administrator, and `name`, is told at their next sign-in.
    fn reset(&mut self, files: &Files, name: &str, password: &[u8], peer: Peer) -> Answer {
        if !peer.is_root() {
            let why = "only the startup-trouble menu, which runs as root, resets a password";
            return Answer::Refused(why.into());
        }
        if !util::kernel_flag(STARTUP_TROUBLE) {
            let why = "a password is reset only from the startup-trouble menu: start the \
                       computer from its menu's startup-trouble entry";
            return Answer::Refused(why.into());
        }
        let Some(user) = files.user(name) else {
            return Answer::Refused(format!("there is no account {}", shown(name)));
        };
        // No built-in account has a password, root included, nor gets one.
        if !user.is_person() {
            return Answer::Refused(format!(
                "{name} is not a person's account and has no password"
            ));
        }
        if !accounts::is_admin(user, &files.groups) {
            return Answer::Refused(format!(
                "{name} is not an administrator: an administrator resets that password with \
                 elevate passwd {name}"
            ));
        }
        if let Some(why) = password_policy::recovery_refusal(name, password) {
            return Answer::Refused(why);
        }
        // The owner gets back in: a disabled account is enabled too, and
        // one that ended no longer ends (ADR 1115).
        if let Err(why) = set_password(files, name, password, true) {
            return Answer::Refused(why);
        }
        let had_end = files.lifecycle.expires(user.uid).is_some();
        let mut lifecycle = files.lifecycle.clone();
        lifecycle.set_expires(user.uid, None);
        lifecycle.set_change_password(user.uid, false);
        lifecycle.set_password_changed(user.uid, lifecycle::wall_now());
        if let Err(why) = lifecycle.write() {
            eprintln!("authd: {why}");
        }
        self.ends.look_again();
        let emptied = self.reseal_keyring(user, None, password);
        // The new password opens the account at once.
        self.wrong.retain(|(account, _), _| account != name);
        let empty = if password.is_empty() { ", to an empty one" } else { "" };
        let mut also = Vec::new();
        if files.disabled(name) {
            also.push("the account enabled");
        }
        if had_end {
            also.push("its end date taken away");
        }
        let also =
            if also.is_empty() { String::new() } else { format!(", and {},", also.join(" and ")) };
        audit!(
            "the password of {name} was reset{empty}{also} from the startup-trouble menu, by \
             process {} (user {})",
            peer.process,
            peer.user
        );
        let when = util::local_time(util::now_ns() as i64 / 1_000_000_000, "%a %b %e %H:%M %Y");
        let mut notices = Notices::read();
        let admins =
            files.users.entries().filter(|u| u.is_person() && accounts::is_admin(u, &files.groups));
        for admin in admins {
            let notice = if admin.name == name {
                let keyring = match &emptied {
                    Some(_) => " Your keyring was emptied, since only your old password opened it.",
                    None => "",
                };
                format!("Your password was reset from the startup-trouble menu on {when}.{keyring}")
            } else {
                format!("The password of {name} was reset from the startup-trouble menu on {when}.")
            };
            notices.add(&admin.name, &notice);
        }
        if let Err(why) = notices.write() {
            eprintln!("authd: {why}");
        }
        Answer::Done(String::new())
    }

    /// Changes `name`'s password to `new`: a user's own, given the one it
    /// has now, or anyone's, for root.
    fn passwd(
        &mut self,
        files: &Files,
        name: &str,
        current: &[u8],
        new: &[u8],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let Some(user) = files.user(name) else {
            return (Answer::Refused(format!("there is no account {}", shown(name))), now);
        };
        if !peer.is_root() {
            // sessiond asks for the person at the screen, with their
            // password now, as they would themselves (ADR 1120).
            if peer.user != user.uid && !screens::is_sessiond(files, peer) {
                let why = "only its owner, or an administrator inside elevate, changes a password";
                return (Answer::Refused(why.into()), now);
            }
            if let Err(refused) = self.check_password(files, name, current, peer, now) {
                return refused;
            }
        }
        // A person's own change takes away the mark to change it (ADR
        // 1115), and only a new password does.
        let own = !peer.is_root();
        let marked = files.lifecycle.must_change(user.uid);
        if own && marked && new == current {
            let why = "that is the password it has now: the new one is another";
            return (Answer::Refused(why.into()), now);
        }
        if let Some(why) = password_policy::refusal(name, new) {
            return (Answer::Refused(why), now);
        }
        if let Err(why) = password_changed(files, user, new, own) {
            return (Answer::Refused(why), now);
        }
        let empty = if new.is_empty() { ", to an empty one" } else { "" };
        let unmarked = if own && marked { ", as its next sign-in asked" } else { "" };
        audit!(
            "the password of {name} was changed{empty}{unmarked}, by process {} (user {})",
            peer.process,
            peer.user
        );
        // Root gives no current password: the keyring opens only if it is
        // open now.
        let current = (!peer.is_root()).then_some(current);
        let said = self.reseal_keyring(user, current, new).unwrap_or_default();
        (Answer::Done(said), now)
    }
}

/// How many times [`Authd::end`] asks the kernel to end an account's
/// processes before it gives up: each time ends those that a process it
/// ended the time before made as it ended.
const END_PASSES: u32 = 100;

impl Authd {
    /// Ends everything that acts for `user` (ADR 0220): the elevated
    /// commands authd started for it, elevate unlocked in its panes, and
    /// every process the kernel has act for it, its sessions with them,
    /// while every capability made for it fails from then on. How many of
    /// its processes the kernel ended.
    fn end(&mut self, user: &User) -> Result<u32, String> {
        let Some(names) = self.names else {
            return Err("authd holds no names capability to end the account's processes with: \
                        its service file needs `names = true`"
                .into());
        };
        self.unlocked.retain(|pane, _| pane.user != user.uid);
        self.screens.ending_all_of(user.uid);
        for (&process, _) in self.sessions.iter().filter(|(_, s)| s.elevated && s.name == user.name)
        {
            signal_command(process, libc::SIGKILL);
        }
        let mut ended = 0u32;
        for _ in 0..END_PASSES {
            let now = names::end(&sys::SYS, names, user.uid)
                .map_err(|status| {
                    format!("the kernel did not end its processes: {}", sys::status_name(status.0))
                })?
                .ended;
            ended = ended.saturating_add(now);
            if now == 0 {
                return Ok(ended);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(format!("its processes made more as fast as {ended} of them ended"))
    }

    /// Hangs up, or with `kill` kills, the processes of `name`'s session at
    /// the machine that process `leader` leads, for `user end` (ADR 0562).
    /// The session is one authd started for the account, at a terminal or
    /// over SSH: its processes are below authd, and the kernel lets a
    /// process signal only its own session's and those below it, so no
    /// other process, root's neither, can end them. Only the session's
    /// processes that act for the account are signalled. The person is told
    /// at their next sign-in that the session was hung up. Answers how many
    /// processes the signal was sent to.
    fn end_session(
        &self,
        files: &Files,
        name: &str,
        leader: u64,
        kill: bool,
        peer: Peer,
    ) -> Answer {
        let user = match person(files, name, peer, "ends another account's session") {
            Ok(user) => user.clone(),
            Err(why) => return Answer::Refused(why),
        };
        if !started_for(&self.sessions, name, leader) {
            return Answer::Refused(format!(
                "{} has no session {leader} that authd started; `user show {}` lists their \
                 sessions (ACC-104)",
                shown(name),
                shown(name)
            ));
        }
        let processes = match proc::processes() {
            Ok(processes) => processes,
            Err(why) => return Answer::Refused(format!("cannot list the processes: {why}")),
        };
        let signal = if kill { libc::SIGKILL } else { libc::SIGHUP };
        let mut sent = 0u32;
        for process in
            processes.iter().filter(|p| p.session == leader && p.user == user.uid && !p.zombie())
        {
            let Ok(number) = libc::pid_t::try_from(process.number) else { continue };
            // A process of a session authd started, which is below it.
            if sysapi::process::kill(number, signal).is_ok() {
                sent += 1;
            }
        }
        // Who asked: the administrator whose elevated command this is.
        let by = self
            .sessions
            .get(&i32::try_from(peer.process).unwrap_or(-1))
            .filter(|session| session.elevated)
            .map_or_else(|| "An administrator".to_string(), |session| shown(&session.name));
        let what = if kill { "killed what was left of" } else { "hung up" };
        audit!(
            "{by} {what} the session {leader} of {name}: {sent} processes, for process {} (user \
             {})",
            peer.process,
            peer.user
        );
        if !kill {
            console::tell_next_sign_in(
                name,
                &format!(
                    "{by} ended your session at the machine on {}.",
                    util::local_time(console::unix_now(), "%a %b %e %H:%M %Y")
                ),
            );
        }
        Answer::Done(sent.to_string())
    }

    /// Disables `name`'s account (ADR 0220): nothing signs in to it, and
    /// what acts for it ends.
    fn disable(&mut self, files: &Files, name: &str, peer: Peer) -> Answer {
        let user = match person(files, name, peer, "disables accounts") {
            Ok(user) => user.clone(),
            Err(why) => return Answer::Refused(why),
        };
        if let Err(why) = leaves_an_administrator(files, name) {
            return Answer::Refused(why);
        }
        if let Err(why) = mark_disabled(files, name, true) {
            return Answer::Refused(why);
        }
        match self.end(&user) {
            Ok(ended) => {
                audit!(
                    "disabled the account {name} ({}), for process {} (user {}); {ended} of its \
                     processes ended",
                    user.uid,
                    peer.process,
                    peer.user
                );
                Answer::Done(ended.to_string())
            }
            Err(why) => {
                audit!("disabled the account {name} ({}), but {why}", user.uid);
                Answer::Refused(format!("{name} is disabled, but {why}"))
            }
        }
    }

    /// Removes `name`'s account: disables it, ends what acts for it,
    /// retires its number and takes its lines out of the account files.
    /// Its home is left to the asker.
    fn remove(&mut self, files: Files, name: &str, peer: Peer) -> Answer {
        // A service's account goes as a person's does (ADR 0385).
        let found = match files.user(name) {
            Some(user) if user.is_service() && peer.is_root() => Ok(user),
            _ => person(&files, name, peer, "removes accounts"),
        };
        let user = match found {
            Ok(user) => user.clone(),
            Err(why) => return Answer::Refused(why),
        };
        if let Err(why) = leaves_an_administrator(&files, name) {
            return Answer::Refused(why);
        }
        match Managed::read() {
            Ok(managed) => {
                if let Err(why) = managing::leaves_unmanaged(&files, &managed, &user) {
                    return Answer::Refused(why);
                }
            }
            Err(why) => return Answer::Refused(why),
        }
        // Nothing signs in to it from now on, whatever fails later.
        if let Err(why) = mark_disabled(&files, name, true) {
            return Answer::Refused(why);
        }
        let ended = match self.end(&user) {
            Ok(ended) => ended,
            Err(why) => {
                audit!("disabled the account {name} ({}) to remove it, but {why}", user.uid);
                return Answer::Refused(format!("{name} is disabled but not removed: {why}"));
            }
        };
        let Files { mut users, mut groups, mut passwords, mut sharing, mut lifecycle } = files;
        // The group of the sockets its service offered, whose number is
        // retired with the account's (ADR 0477).
        let socket_group =
            accounts::socket_group_of(&user, &groups).map(|g| (g.gid, g.name.clone()));
        if let Err(why) = accounts::remove(&mut users, &mut groups, name) {
            return Answer::Refused(why);
        }
        passwords.retain_entries(|p| p.name != name);
        let shared = sharing.entries().any(|p| p.name == name);
        sharing.retain_entries(|p| p.name != name);
        // Its number first, so that it is never given again, then the
        // user, whose line going removes the account, and the rest.
        let day = util::local_time(util::now_ns() as i64 / 1_000_000_000, "%Y-%m-%d");
        let removed = retire(user.uid, &user.name, &day)
            .and_then(|()| match &socket_group {
                Some((number, group)) => retire(*number, group, &day),
                None => Ok(()),
            })
            .and_then(|()| replace(accounts::PASSWD, &users.text(), 0o644))
            .and_then(|()| replace(accounts::GROUP, &groups.text(), 0o644))
            .and_then(|()| replace(accounts::PASSWORDS, &passwords.text(), 0o600))
            .and_then(|()| {
                if shared { replace(accounts::SHARING, &sharing.text(), 0o600) } else { Ok(()) }
            });
        if let Err(why) = removed {
            return Answer::Refused(format!("{name} is disabled but not wholly removed: {why}"));
        }
        let notices = Notices::read();
        if !notices.of(name).is_empty()
            && let Err(why) = notices.without(name).write()
        {
            eprintln!("authd: {why}");
        }
        let kept = jobs::Jobs::read();
        if kept.of(user.uid) != jobs::Kept::default()
            && let Err(why) = kept.without(user.uid).write()
        {
            eprintln!("authd: {why}");
        }
        self.forget_managed(user.uid);
        if lifecycle.forget(user.uid)
            && let Err(why) = lifecycle.write()
        {
            eprintln!("authd: {why}");
        }
        self.wrong.retain(|(account, _), _| account != name);
        self.remove_keyring(&user);
        if let Err(why) = self.security_keys.forget(user.uid) {
            eprintln!("authd: {why}");
        }
        // The number may come back to another person: the picture does not.
        pictures::forget(user.uid);
        // What it said of apps' permissions, the apps it ran from folders and
        // the keys it added for them (ADR 1252).
        guest::forget_grants(user.uid);
        guest::forget_notifications(user.uid);
        self.forget_shared(&users, user.uid);
        console::removed(name);
        self.console.account_gone(name);
        // Its own /tmp goes with it (ADR 0255), and its apps', what it
        // allowed AI clients, and the index of its files; its sign-in
        // records stay, root's to read. What its apps keep (ADR 1099) goes
        // as its home does, by `user remove`.
        for place in [signin::TMP, signin::APPS_TMP, ai_store::FOLDER, allow::STATE] {
            let folder = format!("{place}/{}", user.uid);
            if let Err(err) = fs::remove_dir_all(&folder)
                && err.kind() != io::ErrorKind::NotFound
            {
                eprintln!("authd: cannot remove {folder}: {}", util::strip_os_error(&err));
            }
        }
        audit!(
            "removed the account {name} ({}), for process {} (user {}); {ended} of its processes \
             ended, and its number is retired",
            user.uid,
            peer.process,
            peer.user
        );
        Answer::Done(user.home)
    }

    /// Renames `name`'s account to `new`, with its own group and its home
    /// in `/users`, while nothing acts for it.
    fn rename(&mut self, files: Files, name: &str, new: &str, peer: Peer) -> Answer {
        let user = match person(&files, name, peer, "renames accounts") {
            Ok(user) => user.clone(),
            Err(why) => return Answer::Refused(why),
        };
        // Its processes would go on with the old name and home.
        let running = match proc::processes() {
            Ok(all) => all.iter().filter(|p| p.user == user.uid && !p.zombie()).count(),
            Err(err) => return Answer::Refused(format!("cannot read /processes: {err}")),
        };
        if running > 0 {
            let processes =
                if running == 1 { "a process".to_string() } else { format!("{running} processes") };
            return Answer::Refused(format!(
                "{name} is running {processes}: rename the account once {name} has signed out, \
                 and what runs for them has ended"
            ));
        }
        let Files { mut users, mut groups, mut passwords, mut sharing, .. } = files;
        let (before, after) = match accounts::rename(&mut users, &mut groups, name, new) {
            Ok(both) => both,
            Err(why) => return Answer::Refused(why),
        };
        for line in passwords.entries_mut().filter(|p| p.name == name) {
            line.name = new.into();
        }
        let shared = sharing.entries().any(|p| p.name == name);
        for line in sharing.entries_mut().filter(|p| p.name == name) {
            line.name = new.into();
        }
        // Its home moves first, then the files say where it is.
        let moves = before.home != after.home && Path::new(&before.home).exists();
        if moves {
            if Path::new(&after.home).exists() {
                return Answer::Refused(format!("{} is there already", after.home));
            }
            if let Err(err) = fs::rename(&before.home, &after.home) {
                let err = util::strip_os_error(&err);
                return Answer::Refused(format!(
                    "cannot move {} to {}: {err}",
                    before.home, after.home
                ));
            }
        }
        let written = replace(accounts::PASSWORDS, &passwords.text(), 0o600)
            .and_then(|()| {
                if shared { replace(accounts::SHARING, &sharing.text(), 0o600) } else { Ok(()) }
            })
            .and_then(|()| replace(accounts::GROUP, &groups.text(), 0o644))
            .and_then(|()| replace(accounts::PASSWD, &users.text(), 0o644));
        if let Err(why) = written {
            if moves {
                let _ = fs::rename(&after.home, &before.home);
            }
            return Answer::Refused(why);
        }
        let notices = Notices::read();
        if !notices.of(name).is_empty()
            && let Err(why) = notices.renamed(name, new).write()
        {
            eprintln!("authd: {why}");
        }
        // Its passkeys and app go with it; its API tokens, which name the
        // account, end.
        if let Err(why) = console::renamed(name, new) {
            eprintln!("authd: {why}");
        }
        self.console.account_gone(name);
        self.wrong.retain(|(account, _), _| account != name);
        audit!(
            "renamed the account {name} ({}) to {new}, its home {}, for process {} (user {})",
            user.uid,
            after.home,
            peer.process,
            peer.user
        );
        Answer::Done(format!("renamed {name} to {new}, home {}", after.home))
    }

    /// Changes `name`'s full name, whether it is an administrator, whether
    /// it elevates without a password, whether it signs in to the web
    /// console, whether its jobs may run while it is signed out, its
    /// managers, its end date, or whether it asks for a new password at its
    /// next sign-in.
    fn set(&mut self, files: Files, name: &str, change: &Change<'_>, peer: Peer) -> Answer {
        let Change {
            full_name,
            admin,
            without_password,
            console,
            jobs_signed_out,
            managers,
            lifecycle: ends,
        } = *change;
        let Some(user) = files.user(name).cloned() else {
            return Answer::Refused(format!("there is no account {}", shown(name)));
        };
        // Anyone changes their own full name, as chfn(1) lets them.
        let own = peer.user == user.uid
            && admin.is_none()
            && without_password.is_none()
            && console.is_none()
            && jobs_signed_out.is_none()
            && managers.is_none()
            && ends.is_empty();
        if !peer.is_root() && !own {
            let why = "only an administrator, inside elevate, changes an account's settings; \
                       anyone changes their own full name";
            return Answer::Refused(why.into());
        }
        if !user.is_person() {
            return Answer::Refused(format!("{name} is not a person's account"));
        }
        // An administrator with an end date does not last, and one that
        // does must be left.
        let ending = matches!(ends.expires, Some(Expiry::After(_)));
        if (admin == Some(false) || ending)
            && let Err(why) = leaves_an_administrator(&files, name)
        {
            return Answer::Refused(why);
        }
        let mut managed = match Managed::read() {
            Ok(managed) => managed,
            Err(why) => return Answer::Refused(why),
        };
        let was_managed = managed.rules(user.uid).is_some();
        let managers_named = managers.unwrap_or_default();
        let managers = match managers {
            Some(named) => match managing::check_managers(&files, &managed, name, named) {
                Ok(numbers) => Some(numbers),
                Err(why) => return Answer::Refused(why),
            },
            None => None,
        };
        let will_be_managed = managers.as_ref().map_or(was_managed, |numbers| !numbers.is_empty());
        let will_be_admin = admin.unwrap_or_else(|| accounts::is_admin(&user, &files.groups));
        if will_be_managed && will_be_admin {
            return Answer::Refused(format!(
                "{name} would be an administrator and managed: a managed account is a Standard \
                 one, so take away one or the other first (ACC-106)"
            ));
        }
        if will_be_managed && console == Some(true) {
            return Answer::Refused(format!(
                "{name} is managed, and a managed account does not sign in to the web console \
                 (ACC-106)"
            ));
        }
        let Files { mut users, mut groups, mut lifecycle, .. } = files;
        let mut changed = Vec::new();
        if let Some(numbers) = &managers {
            managed.set_managers(user.uid, numbers);
            if let Err(why) = managed.write() {
                return Answer::Refused(why);
            }
            match managers_named {
                [] if was_managed => changed.push("a Standard account, managed by no one".into()),
                [] => {}
                named => changed.push(format!("managed by {}", named.join(", "))),
            }
            if will_be_managed && accounts::may_use_console(&user, &groups) {
                if let Err(why) = accounts::set_console(&mut groups, name, false) {
                    return Answer::Refused(why);
                }
                changed.push("not in the console group".into());
            }
        }
        if let Some(full_name) = full_name {
            if let Err(why) = accounts::check_full_name(full_name) {
                return Answer::Refused(why);
            }
            for line in users.entries_mut().filter(|u| u.name == name) {
                line.full_name = full_name.into();
            }
            changed.push(format!("full name {full_name:?}"));
        }
        if let Some(admin) = admin {
            if let Err(why) = accounts::set_admin(&mut groups, name, admin) {
                return Answer::Refused(why);
            }
            if accounts::is_admin(&user, &groups) != admin {
                return Answer::Refused(format!(
                    "{name}'s own group is the {} group",
                    accounts::ADMINS
                ));
            }
            changed.push(if admin { "an administrator" } else { "not an administrator" }.into());
        }
        if let Some(without) = without_password {
            if let Err(why) = accounts::set_without_password(&mut groups, name, without) {
                return Answer::Refused(why);
            }
            changed.push(
                if without { "elevates without a password" } else { "elevates with its password" }
                    .into(),
            );
        }
        if let Some(console) = console {
            if let Err(why) = accounts::set_console(&mut groups, name, console) {
                return Answer::Refused(why);
            }
            changed.push(
                if console { "signs in to the web console" } else { "not in the console group" }
                    .into(),
            );
        }
        let written = replace(accounts::GROUP, &groups.text(), 0o644)
            .and_then(|()| replace(accounts::PASSWD, &users.text(), 0o644));
        if let Err(why) = written {
            return Answer::Refused(why);
        }
        let (mut new_end, mut facts) = (false, false);
        // A last day that is past ends the account at once, as disabling
        // it does; one to come ends it then (ADR 1115).
        let mut ended_now = None;
        if let Some(expires) = ends.expires {
            new_end = lifecycle.set_expires(user.uid, expires.day());
            facts |= new_end;
            let now = lifecycle::wall_now();
            ended_now = lifecycle::ended(expires.day(), now, &lifecycle::zone());
            changed.push(match expires {
                Expiry::Never => "never ends".to_string(),
                Expiry::After(day) if ended_now.is_some() => format!("ended after {day}"),
                Expiry::After(day) => format!("ends after {day}"),
            });
        }
        if let Some(change) = ends.change_password {
            facts |= lifecycle.set_change_password(user.uid, change);
            changed.push(
                if change {
                    "asks for a new password at its next sign-in"
                } else {
                    "does not ask for a new password"
                }
                .into(),
            );
        }
        if facts && let Err(why) = lifecycle.write() {
            return Answer::Refused(why);
        }
        if new_end {
            self.ends.look_again();
        }
        if let Some(day) = ended_now {
            self.end_console_sessions(name, &format!("the account ended: its last day was {day}"));
            match self.end(&user) {
                Ok(ended) => changed.push(format!("{ended} of its processes ended")),
                Err(why) => return Answer::Refused(format!("{name} has ended, but {why}")),
            }
        }
        if let Some(allowed) = jobs_signed_out {
            let mut kept = jobs::Jobs::read();
            kept.change(user.uid, |kept| kept.barred = !allowed);
            if let Err(why) = kept.write() {
                return Answer::Refused(why);
            }
            changed.push(
                if allowed {
                    "its jobs may run while it is signed out"
                } else {
                    "its jobs never run while it is signed out"
                }
                .into(),
            );
        }
        // Someone no longer managed has no ask waiting, and is let go on
        // if their hours paused them.
        if was_managed && !will_be_managed {
            self.lapse_asks(user.uid);
        }
        if managers.is_some() {
            self.times.look_again();
            self.write_shared_for(&user);
        }
        // Someone who is no longer an administrator keeps nothing of the
        // admin set.
        if admin == Some(false) {
            self.unlocked.retain(|pane, _| pane.user != user.uid);
            for (&process, _) in self.sessions.iter().filter(|(_, s)| s.elevated && s.name == name)
            {
                signal_command(process, libc::SIGKILL);
            }
        }
        // Someone who may no longer sign in to the web console is signed
        // out of it.
        if !accounts::may_use_console(&user, &groups) {
            self.end_console_sessions(&user.name, "the account may no longer use it");
        }
        let changed = changed.join(", ");
        audit!(
            "changed the account {name} ({}): {changed}, for process {} (user {})",
            user.uid,
            peer.process,
            peer.user
        );
        Answer::Done(changed)
    }
}

/// The shares NFS serves, those of shares.toml(5) that name networks.
fn nfs_shares() -> Vec<manifest::shares::Share> {
    let Ok(text) = fs::read_to_string(manifest::shares::PATH) else { return Vec::new() };
    let Ok(all) = manifest::shares::from_toml(&text) else { return Vec::new() };
    all.shares.into_iter().filter(|share| !share.nfs.is_empty()).collect()
}

/// The terminal a share session's records name (ADR 0228), as Samba's
/// do: `last` shows a PC's sign-ins to the shares on it.
const SHARE_TERMINAL: &str = "smb";

/// Where a PC's tries at a sharing password come from, for slowing them
/// down: its address.
fn share_source(from: &str) -> String {
    format!("smb {from}")
}

/// Refuses a change that would leave no lasting administrator: account
/// `name` disabled, removed, given an end date or no longer one when it is
/// the only account in the administrators' group that is enabled and has
/// no end date (ADR 1115). Rescue and recovery need one, at a terminal as
/// from the web console (ACC-102).
fn leaves_an_administrator(files: &Files, name: &str) -> Result<(), String> {
    let counts = |user: &User| {
        user.is_person()
            && accounts::is_admin(user, &files.groups)
            && !files.disabled(&user.name)
            && files.lifecycle.expires(user.uid).is_none()
    };
    let Some(user) = files.user(name) else { return Ok(()) };
    if !counts(user) || files.users.entries().any(|other| other.name != name && counts(other)) {
        return Ok(());
    }
    Err(format!(
        "that would leave no administrator: {name} is the only one whose account is enabled and \
         has no end date, and Rescue and recovery need one; make another account an \
         administrator first (ACC-102)"
    ))
}

/// The account of a person `name`, for a request that changes it: root's
/// to ask, from an administrator inside elevate, which `what` says.
fn person<'a>(files: &'a Files, name: &str, peer: Peer, what: &str) -> Result<&'a User, String> {
    if !peer.is_root() {
        return Err(format!("only an administrator, inside elevate, {what}"));
    }
    let user = files.user(name).ok_or_else(|| format!("there is no account {}", shown(name)))?;
    if !user.is_person() {
        return Err(format!("{} is not a person's account", shown(name)));
    }
    Ok(user)
}

/// The end date of `name`'s account, its mark and when its password was
/// last set (ADR 1115): root's to ask, and the account's own.
fn lifecycle_of(files: &Files, name: &str, peer: Peer) -> Answer {
    let user = files.user(name);
    if !peer.is_root() && user.is_none_or(|user| user.uid != peer.user) {
        let why = "only an administrator, inside elevate, or the account itself reads its end \
                   date";
        return Answer::Refused(why.into());
    }
    match user {
        Some(user) => Answer::Done(files.lifecycle.of(user.uid).text()),
        None => Answer::Refused(format!("there is no account {}", shown(name))),
    }
}

/// Whether process `leader` leads a session that authd started for
/// `name`, at a terminal or over SSH, which `user end` may end: not an
/// elevated command, which acts as root.
fn started_for(sessions: &HashMap<i32, Session>, name: &str, leader: u64) -> bool {
    i32::try_from(leader)
        .ok()
        .and_then(|process| sessions.get(&process))
        .is_some_and(|session| session.name == name && !session.elevated)
}

/// An SSH session's request, as sshd sent it (ADR 0347).
struct SshAsked<'a> {
    connection: &'a str,
    name: &'a str,
    proof: &'a SshProof,
    term: &'a str,
    run: &'a SshRun,
    language: &'a [String],
}

/// OpenSSH's sftp-server, which an SFTP session runs (ADR 0348): scp
/// uses it too.
const SFTP_SERVER: &str = "/system/libraries/ssh/sftp-server";

/// Where an SSH client's tries at a password come from, for slowing them
/// down: its address, `from`.
fn ssh_source(from: &str) -> String {
    format!("ssh {from}")
}

/// The person `name`, if their password may sign them in over SSH once it
/// is right (ADR 0348): theirs is a person's account, and not disabled.
fn ssh_password_person<'a>(files: &'a Files, name: &str) -> Result<&'a User, String> {
    let Some(user) = files.user(name).filter(|u| u.is_person()) else {
        return Err(format!("there is no person's account {}", shown(name)));
    };
    if files.disabled(name) {
        return Err(format!("the account {name} is disabled"));
    }
    if let Some(day) = files.ended(user) {
        return Err(lifecycle::ended_words(name, day));
    }
    managing::may_sign_in(user, Where::Ssh)?;
    Ok(user)
}

/// The terminal an SSH session without one is recorded on.
const SSH_TERMINAL: &str = "ssh";

/// The client's address in `connection`, SSH_CONNECTION's four words:
/// its address and port, then this machine's.
fn ssh_from(connection: &str) -> Option<&str> {
    let words: Vec<&str> = connection.split(' ').collect();
    let fine = |word: &&str| {
        !word.is_empty() && word.len() <= 64 && word.bytes().all(|b| b.is_ascii_graphic())
    };
    (words.len() == 4 && words.iter().all(fine)).then_some(words[0])
}

/// The person `name`, if `key` may sign them in over SSH (ADR 0347):
/// theirs is a person's account, not disabled, the key is of a kind
/// authd checks, and their `~/.ssh/authorized_keys` names it.
fn ssh_person<'a>(files: &'a Files, name: &str, key: &[u8]) -> Result<&'a User, String> {
    let Some(user) = files.user(name).filter(|u| u.is_person()) else {
        return Err(format!("there is no person's account {}", shown(name)));
    };
    if files.disabled(name) {
        return Err(format!("the account {name} is disabled"));
    }
    if let Some(day) = files.ended(user) {
        return Err(lifecycle::ended_words(name, day));
    }
    managing::may_sign_in(user, Where::Ssh)?;
    let kind = sshkeys::algorithm_of(key).unwrap_or_default();
    if !sshkeys::ALGORITHMS.contains(&kind) {
        return Err(format!("authd does not check {} keys", shown(kind)));
    }
    let Some(text) = sshkeys::read_authorized(user)? else {
        return Err(format!("{name} has no ~/.ssh/authorized_keys"));
    };
    let skipped = |line: usize| {
        eprintln!(
            "authd: line {line} of {name}'s ~/.ssh/authorized_keys has options, which authd does \
             not carry out yet: its key does not sign in"
        );
    };
    if !sshkeys::names(&text, key, skipped) {
        return Err(format!("{name}'s authorized keys do not name it"));
    }
    Ok(user)
}

/// Whether `key` may sign `name` in over SSH, for sshd, before the client
/// signs with it: sshd's, which runs as root, to ask.
fn ssh_key(files: &Files, name: &str, key: &[u8], peer: Peer) -> Answer {
    if !peer.is_root() {
        let why = "only sshd, which runs as root, asks which keys sign in over SSH";
        return Answer::Refused(why.into());
    }
    match ssh_person(files, name, key) {
        Ok(_) => Answer::Done(String::new()),
        Err(why) => Answer::Refused(why),
    }
}

/// Enables `name`'s account again, with the password it had.
fn enable(files: &Files, name: &str, peer: Peer) -> Answer {
    if let Err(why) = person(files, name, peer, "enables accounts") {
        return Answer::Refused(why);
    }
    if !files.disabled(name) {
        return Answer::Done(format!("{name} was not disabled"));
    }
    if let Err(why) = mark_disabled(files, name, false) {
        return Answer::Refused(why);
    }
    audit!("enabled the account {name}, for process {} (user {})", peer.process, peer.user);
    // Its end is another matter, said rather than undone.
    match files.user(name).and_then(|user| files.ended(user)) {
        Some(day) => Answer::Done(format!(
            "{name} is enabled, but its account ended after {day}: elevate user set --expires \
             DATE {name} gives it a new end date"
        )),
        None => Answer::Done(String::new()),
    }
}

/// Marks `name`'s account disabled, or not, in the passwords file. One
/// with no line, which no password opens, gets `!*`, Linux's for an
/// account locked with no password, so that enabling it opens it to no
/// password still.
fn mark_disabled(files: &Files, name: &str, disabled: bool) -> Result<(), String> {
    if files.disabled(name) == disabled {
        return Ok(());
    }
    let mut passwords = files.passwords.clone();
    if let Some(line) = passwords.entries_mut().find(|p| p.name == name) {
        line.set_disabled(disabled);
    } else {
        passwords.push(Password { name: name.into(), hash: format!("{DISABLED}*") });
    }
    replace(accounts::PASSWORDS, &passwords.text(), 0o600)
}

/// Adds `number`, of the account or group `name`, removed on `day`, to
/// the retired ones, which no account or group gets again.
fn retire(number: u32, name: &str, day: &str) -> Result<(), String> {
    let failed = |err: io::Error| {
        format!("cannot write {}: {}", accounts::RETIRED, util::strip_os_error(&err))
    };
    let mut file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(accounts::RETIRED)
        .map_err(failed)?;
    file.write_all(accounts::retired_line(number, name, day).as_bytes()).map_err(failed)?;
    file.sync_all().map_err(failed)
}

/// What someone who gave the right password for the disabled account
/// `name` is told.
fn disabled_words(name: &str) -> String {
    let name = shown(name);
    format!(
        "the account {name} is disabled: an administrator enables it with elevate user enable {name}"
    )
}

/// Puts the hash of `password` in `name`'s line of the passwords file. A
/// disabled account stays disabled, unless `enable`.
/// Gives `user` the password `new` as a change of password: when it is
/// its person's own (`own`), the mark to change it goes (ADR 1115), and
/// the time of the change is recorded either way.
fn password_changed(files: &Files, user: &User, new: &[u8], own: bool) -> Result<(), String> {
    set_password(files, &user.name, new, false)?;
    let mut lifecycle = files.lifecycle.clone();
    let mut facts = lifecycle.set_password_changed(user.uid, lifecycle::wall_now());
    facts |= own && lifecycle.set_change_password(user.uid, false);
    if facts && let Err(why) = lifecycle.write() {
        eprintln!("authd: {why}");
    }
    Ok(())
}

fn set_password(files: &Files, name: &str, password: &[u8], enable: bool) -> Result<(), String> {
    let hash = hash_of(password)?;
    let mut passwords = files.passwords.clone();
    if let Some(line) = passwords.entries_mut().find(|p| p.name == name) {
        let disabled = line.is_disabled() && !enable;
        line.hash = hash;
        line.set_disabled(disabled);
    } else {
        passwords.push(Password { name: name.into(), hash });
    }
    replace(accounts::PASSWORDS, &passwords.text(), 0o600)
}

/// The kernel flag of the startup-trouble menu's boot entry
/// (dukovo-boot(7)).
pub const STARTUP_TROUBLE: &str = "startup-trouble";

/// Where the notices for people's next sign-in are kept.
const NOTICES: &str = "/system/state/authd/notices";

/// What each person is told at their next sign-in: a line `NAME<tab>TEXT`
/// each, in authd's own directory.
#[derive(Debug, Default, PartialEq, Eq)]
struct Notices(Vec<(String, String)>);

impl Notices {
    /// Those kept; none if there is no file, or it cannot be read.
    fn read() -> Notices {
        Notices::parse(&read_text(NOTICES).unwrap_or_default())
    }

    fn parse(text: &str) -> Notices {
        Notices(
            text.lines()
                .filter_map(|line| line.split_once('\t'))
                .map(|(name, text)| (name.to_string(), text.to_string()))
                .collect(),
        )
    }

    fn text(&self) -> String {
        self.0.iter().fold(String::new(), |mut all, (name, text)| {
            let _ = writeln!(all, "{name}\t{text}");
            all
        })
    }

    /// Adds one for `name`, kept to one line.
    fn add(&mut self, name: &str, text: &str) {
        let text = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        self.0.push((name.to_string(), text));
    }

    /// Counts one more address blocked in `name`'s notice of blocks
    /// (ADR 0479), adding it if they have none.
    fn count_block(&mut self, name: &str) {
        for (whose, text) in &mut self.0 {
            if whose == name
                && let Some(count) = blocking::notice_count(text)
            {
                *text = blocking::notice(count.saturating_add(1));
                return;
            }
        }
        self.add(name, &blocking::notice(1));
    }

    /// `name`'s, oldest first.
    fn of(&self, name: &str) -> Vec<String> {
        self.0.iter().filter(|(n, _)| n == name).map(|(_, text)| text.clone()).collect()
    }

    /// All but `name`'s.
    fn without(&self, name: &str) -> Notices {
        Notices(self.0.iter().filter(|(n, _)| n != name).cloned().collect())
    }

    /// The same, `name`'s now `new`'s.
    fn renamed(&self, name: &str, new: &str) -> Notices {
        let rename = |n: &String| if n == name { new.to_string() } else { n.clone() };
        Notices(self.0.iter().map(|(n, text)| (rename(n), text.clone())).collect())
    }

    fn write(&self) -> Result<(), String> {
        replace(NOTICES, &self.text(), 0o600)
    }
}

/// How a sign-in record's time reads on a terminal: `Sat Oct 31 12:40
/// 2026`.
const WHEN: &str = "%a %b %e %H:%M %Y";

/// Writes on the terminal `tty`, where `user`'s shell is to start, what a
/// console's sign-in shows first: their last sign-in, the wrong passwords
/// since, and `notices`, those kept for them.
fn greet(tty: &OwnedFd, user: &User, notices: &[String]) {
    let records = read_text(&signins::of(user.uid)).unwrap_or_default();
    let mut lines = latest_lines(&signins::latest(&signins::parse(&records)), &user.name, |time| {
        util::local_time(time, WHEN)
    });
    lines.extend(notices.iter().cloned());
    if !lines.is_empty()
        && let Ok(copy) = tty.try_clone()
    {
        let text = format!("\n{}\n\n", lines.join("\n"));
        let _ = File::from(copy).write_all(text.as_bytes());
    }
}

/// Adds a record of `event`, now, to the sign-in records' file at `path`
/// (ADR 0254): root's and `group`'s, with `mode`, made if it is not
/// there, and trimmed once it grew past [`signins::FILE_MAX`]. A record
/// that cannot be written is said on authd's standard error, and the
/// sign-in goes on.
fn record(path: &str, group: u32, mode: u32, event: Event) {
    let record = Record { time: (util::now_ns() / 1_000_000_000) as i64, event };
    if let Err(err) = append(path, group, mode, &record.line()) {
        eprintln!("authd: cannot write {path}: {}", util::strip_os_error(&err));
    }
}

fn append(path: &str, group: u32, mode: u32, line: &str) -> io::Result<()> {
    let own = |file: &File| -> io::Result<()> {
        let meta = file.metadata()?;
        if meta.uid() != 0 || meta.gid() != group {
            std::os::unix::fs::fchown(file, Some(0), Some(group))?;
        }
        if meta.mode() & 0o7777 != mode {
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    };
    let mut file = OpenOptions::new().append(true).create(true).mode(mode).open(path)?;
    own(&file)?;
    file.write_all(line.as_bytes())?;
    if file.metadata()?.len() <= signins::FILE_MAX {
        return Ok(());
    }
    let kept = signins::trimmed(&read_text(path)?);
    let new = format!("{path}.new");
    let written = (|| {
        let mut file =
            OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(&new)?;
        own(&file)?;
        file.write_all(kept.as_bytes())?;
        fs::rename(&new, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

/// `terminal`, and where from if not at the computer itself.
fn place_text(place: &Place, when: &impl Fn(i64) -> String) -> String {
    let from = if place.from.is_empty() { String::new() } else { format!(" from {}", place.from) };
    format!("{} on {}{from}", when(place.time), place.terminal)
}

/// What `name` reads as they sign in, from their `latest` records: their
/// last sign-in, and the wrong passwords typed for them since, as Linux's
/// login says them; nothing at the first, unless wrong ones came before.
fn latest_lines(latest: &Latest, name: &str, when: impl Fn(i64) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(sign_in) = &latest.sign_in {
        lines.push(format!("Last sign-in: {}", place_text(sign_in, &when)));
    }
    if let Some(last) = &latest.last_failed {
        let count = match latest.failed {
            1 => "1 wrong password was".to_string(),
            n => format!("{n} wrong passwords were"),
        };
        let since = if latest.sign_in.is_some() { "Since then" } else { "Before this sign-in" };
        lines.push(format!(
            "{since}, {count} typed for {}, the last on {}.",
            shown(name),
            place_text(last, &when)
        ));
    }
    lines
}

/// What an `elevate` request asks to run.
struct Elevation<'a> {
    mode: Mode,
    term: &'a str,
    directory: &'a [u8],
    /// The socket of the desktop the asker is in; empty for none.
    display: &'a [u8],
    language: &'a [String],
    command: &'a [Vec<u8>],
}

/// What `user set` changes of an account: each setting it names.
#[derive(Clone, Copy)]
struct Change<'a> {
    full_name: Option<&'a str>,
    admin: Option<bool>,
    without_password: Option<bool>,
    console: Option<bool>,
    jobs_signed_out: Option<bool>,
    /// The account's managers: none makes it a Standard account (ADR 1110).
    managers: Option<&'a [String]>,
    /// Its end date, and its mark to change its password (ADR 1115).
    lifecycle: LifecycleChange,
}

/// What `user add` makes: an account, as [`add`] makes it.
struct Made<'a> {
    name: &'a str,
    full_name: &'a str,
    kind: &'a Kind,
    password: &'a [u8],
    lifecycle: LifecycleChange,
}

/// The account of `peer`, if it is an administrator's, or why not.
fn administrator(files: &Files, peer: Peer) -> Result<&User, String> {
    let user = files
        .users
        .entries()
        .find(|u| u.uid == peer.user)
        .ok_or_else(|| format!("user {} has no account", peer.user))?;
    if !accounts::is_admin(user, &files.groups) {
        return Err(format!(
            "{} is not an administrator: only members of the {} group may elevate",
            user.name,
            accounts::ADMINS
        ));
    }
    Ok(user)
}

/// Sends `signal` to the command `process` and those it started, its
/// process group, as a terminal does; to it alone if it left its group.
fn signal_command(process: i32, signal: libc::c_int) {
    if sysapi::process::kill(-process, signal).is_err() {
        let _ = sysapi::process::kill(process, signal);
    }
}

/// A hash of nothing anyone types, at the cost of every password's,
/// checked for a name with no account: `"\0no account"` with a salt of
/// sixteen 0x5a bytes, at `Cost::DEFAULT`, which a test checks.
const DECOY: &str = "$argon2id$v=19$m=65536,t=3,p=4$WlpaWlpaWlpaWlpaWlpaWg$TyqYhTrIdMW7XU4wCjpoNu3vkL+MZnQHSLWCDwvtyOE";

/// Makes the account `made` names: its user, its own group of the same
/// number, its password's hash, its home, and its end date and mark (ADR
/// 1115); in the administrators' group if it is an administrator's. Root's
/// to ask (from 13b.6, an administrator inside elevate).
fn add(files: Files, made: &Made<'_>, peer: Peer) -> Answer {
    let Made { name, full_name, kind, password, lifecycle: change } = *made;
    if !peer.is_root() {
        return Answer::Refused("only an administrator, inside elevate, makes accounts".into());
    }
    if let Some(why) = password_policy::refusal(name, password) {
        return Answer::Refused(why);
    }
    let mut managed = match Managed::read() {
        Ok(managed) => managed,
        Err(why) => return Answer::Refused(why),
    };
    let managers = match kind {
        Kind::Managed(named) if named.is_empty() => {
            return Answer::Refused("a managed account has a manager at least (ACC-107)".into());
        }
        Kind::Managed(named) => match managing::check_managers(&files, &managed, name, named) {
            Ok(numbers) => numbers,
            Err(why) => return Answer::Refused(why),
        },
        Kind::Administrator | Kind::Standard => Vec::new(),
    };
    let admin = *kind == Kind::Administrator;
    let Files { mut users, mut groups, mut passwords, mut lifecycle, .. } = files;
    let retired = match read_text(accounts::RETIRED) {
        Ok(text) => accounts::retired(&text),
        Err(err) => return Answer::Refused(format!("cannot read {}: {err}", accounts::RETIRED)),
    };
    let user = match accounts::add(&mut users, &mut groups, name, full_name, admin, &retired) {
        Ok(user) => user,
        Err(why) => return Answer::Refused(why),
    };
    let number = user.uid;
    // A line left from an account of that name before goes.
    passwords.retain_entries(|p| p.name != name);
    // Lines of a number before it was this account's go too: the rules
    // and its end first, then the hash and the group, the user last. An
    // account is there once its user is, and a failure before leaves none.
    let before = managed.text();
    managed.forget(number);
    managed.set_managers(number, &managers);
    let rules_written = managed.text() != before;
    let mut facts = lifecycle.forget(number);
    facts |= lifecycle.set_expires(number, change.expires.and_then(Expiry::day));
    facts |= lifecycle.set_change_password(number, change.change_password == Some(true));
    facts |= lifecycle.set_password_changed(number, lifecycle::wall_now());
    let mut user_written = false;
    // A home that is there already, and is of this number, was theirs
    // before the system was installed again, and so is its apps' data.
    let returns = fs::symlink_metadata(&user.home).is_ok_and(|home| home.uid() == number);
    let parted = if returns {
        Ok(())
    } else {
        part_app_data(Path::new(accounts::APP_DATA), number)
            .map_err(|err| format!("{}: {}", accounts::APP_DATA, util::strip_os_error(&err)))
    };
    let made = parted
        .and_then(|()| if rules_written { managed.write() } else { Ok(()) })
        .and_then(|()| if facts { lifecycle.write() } else { Ok(()) })
        .and_then(|()| hash_of(password))
        .and_then(|hash| {
            passwords.push(Password { name: name.into(), hash });
            replace(accounts::PASSWORDS, &passwords.text(), 0o600)
        })
        .and_then(|()| replace(accounts::GROUP, &groups.text(), 0o644))
        .and_then(|()| replace(accounts::PASSWD, &users.text(), 0o644))
        .and_then(|()| {
            user_written = true;
            make_home(&user)
        });
    match made {
        Ok(home_note) => {
            let kind = match kind {
                Kind::Administrator => "an administrator's".to_string(),
                Kind::Standard => "a Standard account".to_string(),
                Kind::Managed(named) => {
                    format!("a managed account, managed by {}", named.join(", "))
                }
            };
            let mut ends = String::new();
            if let Some(day) = change.expires.and_then(Expiry::day) {
                ends = format!(", which ends after {day}");
            }
            if change.change_password == Some(true) {
                ends.push_str(", which asks for a new password at its first sign-in");
            }
            audit!(
                "made the account {name} ({number}), {kind}{ends}, for process {} (user {})",
                peer.process,
                peer.user
            );
            Answer::Done(format!("made {name}, number {number}, home {}{home_note}", user.home))
        }
        Err(why) => {
            // An account not made is managed by no one, and has no end.
            if rules_written && !user_written {
                managed.forget(number);
                if let Err(again) = managed.write() {
                    eprintln!("authd: {again}");
                }
            }
            if facts
                && !user_written
                && lifecycle.forget(number)
                && let Err(again) = lifecycle.write()
            {
                eprintln!("authd: {again}");
            }
            Answer::Refused(why)
        }
    }
}

/// Makes the account of a bundle's service (ADR 0385), as bundled(8)
/// asks as it installs the bundle: no password signs in to it, and its
/// home is the service's data folder, which bundled makes.
fn add_service(files: Files, name: &str, whose: &str, home: &str, peer: Peer) -> Answer {
    if !peer.is_root() {
        return Answer::Refused("only bundled, as root, makes a service's account".into());
    }
    if !home.starts_with("/shared/services/") || home.contains("/../") || home.ends_with("/..") {
        return Answer::Refused(format!("{} is not a service's data folder", shown(home)));
    }
    let Files { mut users, mut groups, mut passwords, .. } = files;
    let retired_text = match read_text(accounts::RETIRED) {
        Ok(text) => text,
        Err(err) => return Answer::Refused(format!("cannot read {}: {err}", accounts::RETIRED)),
    };
    let retired = accounts::retired(&retired_text);
    // A removed account of this name whose data folder is still its own
    // comes back to its number, and to its data (ADR 0591). Only bundled,
    // as root, makes the folder of a bundle in /shared/services, and an
    // account makes folders only in its own data folder, so the folder
    // `home` that a number retired under this name owns is that account's.
    let returning = fs::symlink_metadata(home)
        .ok()
        .filter(fs::Metadata::is_dir)
        .map(|st| st.uid())
        .filter(|uid| accounts::retired_as(&retired_text, name).contains(uid));
    let had = users.entries().any(|u| u.name == name);
    let full_name = accounts::service_full_name(whose);
    let made =
        accounts::add_service(&mut users, &mut groups, name, &full_name, home, &retired, returning);
    let user = match made {
        Ok(user) => user,
        Err(why) => return Answer::Refused(why),
    };
    let number = user.uid;
    if had {
        return Answer::Done(number.to_string());
    }
    let again = if returning == Some(number) { ", with the number it had before" } else { "" };
    // Disabled: no password opens it, ever.
    passwords.retain_entries(|p| p.name != name);
    let mut password = Password { name: name.into(), hash: String::new() };
    password.set_disabled(true);
    passwords.push(password);
    let made = replace(accounts::PASSWORDS, &passwords.text(), 0o600)
        .and_then(|()| replace(accounts::GROUP, &groups.text(), 0o644))
        .and_then(|()| replace(accounts::PASSWD, &users.text(), 0o644));
    match made {
        Ok(()) => {
            audit!(
                "made the account {name} ({number}) of a service of {whose}{again}, for process \
                 {} (user {})",
                peer.process,
                peer.user
            );
            Answer::Done(number.to_string())
        }
        Err(why) => Answer::Refused(why),
    }
}

/// Makes the group of a socket that bundle `whose` offers to others (ADR
/// 0477), as bundled(8) asks as it installs the bundle: no members, and
/// a number as a service's account has.
fn add_socket_group(files: Files, name: &str, whose: &str, peer: Peer) -> Answer {
    if !peer.is_root() {
        return Answer::Refused("only bundled, as root, makes a socket's group".into());
    }
    let Files { users, mut groups, .. } = files;
    let retired = match read_text(accounts::RETIRED) {
        Ok(text) => accounts::retired(&text),
        Err(err) => return Answer::Refused(format!("cannot read {}: {err}", accounts::RETIRED)),
    };
    let had = groups.entries().any(|g| g.name == name);
    let number = match accounts::add_socket_group(&users, &mut groups, name, whose, &retired) {
        Ok(number) => number,
        Err(why) => return Answer::Refused(why),
    };
    if had {
        return Answer::Done(number.to_string());
    }
    match replace(accounts::GROUP, &groups.text(), 0o644) {
        Ok(()) => {
            audit!(
                "made the group {name} ({number}) of a socket of {whose}, for process {} \
                 (user {})",
                peer.process,
                peer.user
            );
            Answer::Done(number.to_string())
        }
        Err(why) => Answer::Refused(why),
    }
}

/// What a program gets for `request` when the person closed its prompt, or
/// let it pass: none where words say it.
fn canceled(request: &Request) -> Option<Answer> {
    match request {
        Request::Administrator { .. } | Request::Files { .. } => Some(plans::canceled()),
        Request::Drives { .. } => Some(drives::canceled()),
        _ => None,
    }
}

impl Client {
    /// A connection just taken, from `peer`, that has sent nothing yet.
    fn new(stream: UnixStream, peer: Peer, now: Instant) -> Client {
        Client {
            stream,
            peer,
            request: Vec::new(),
            ended: false,
            deadline: now + REQUEST_TIME,
            waiting: None,
            answer: None,
            descriptors: Vec::new(),
            session: None,
            relay: None,
            prompter: None,
            asked: None,
            starting: None,
            help: None,
            answer_fds: Vec::new(),
            screen_events: false,
            presses: None,
            clients_stopped: false,
            lease: None,
            plan: None,
            unlocking: None,
            proving: None,
            doing: None,
            shown: None,
            wrong: yes::Tries::default(),
            done: false,
        }
    }

    /// Whether it counts as one of its program's requests at once. One
    /// that waits for the end of what it started does not: timerd keeps
    /// one open for each job that runs. One that waits for a command to
    /// start does not either, as sessiond asks for an unlock meanwhile, and
    /// [`screens::Starting`] has a bound of its own. Nor do the connections a
    /// program keeps open to be told things, of which it has one of
    /// each: consoled's and sessiond's `prompts`, sessiond's
    /// `screen-events`, a window server's `presses`, and the lease of the page
    /// that is unlocked in Settings.
    fn is_one_at_once(&self) -> bool {
        self.session.is_none()
            && self.starting.is_none()
            && self.prompter.is_none()
            && !self.screen_events
            && self.presses.is_none()
            && self.lease.is_none()
    }

    /// Has it get `line` after what it is to get already, as soon as it
    /// can.
    fn tell(&mut self, line: &[u8], now: Instant) {
        match &mut self.answer {
            Some((bytes, _)) => bytes.extend_from_slice(line),
            None => self.answer = Some((line.to_vec(), now)),
        }
    }

    /// The connection to the helper that has yet to say something for it,
    /// and until when it has to.
    fn helper(&self) -> Option<(BorrowedFd<'_>, Instant)> {
        let plan = self.plan.as_ref().and_then(plans::Waiting::listens);
        plan.or_else(|| self.unlocking.as_ref().and_then(drives::Unlocking::listens))
    }

    /// The same, and what to poll it for. keysd is a service rather than a
    /// helper, and may take a request in parts.
    fn waits_for(&self) -> Option<(BorrowedFd<'_>, i16, Instant)> {
        let helper = self.helper().map(|(fd, until)| (fd, libc::POLLIN, until));
        helper.or_else(|| self.proving.as_ref().map(security_keys::Proving::waits))
    }

    /// Has it get `answer` at `at`, then close. An administrator's work that was
    /// not allowed by then is not done, and a drive not opened stays locked.
    fn answer(&mut self, answer: &Answer, at: Instant, now: Instant) {
        self.waiting = None;
        self.plan = None;
        self.unlocking = None;
        self.proving = None;
        self.answer = Some((answer.encode().into_bytes(), at));
        self.deadline = at.max(now) + REQUEST_TIME;
    }

    /// Sends its answer if it is time; then it is done.
    fn send(&mut self, now: Instant) {
        let Some((bytes, at)) = &mut self.answer else { return };
        if *at > now {
            return;
        }
        let mut sent = true;
        // Descriptors go with the first bytes of the answer, which is
        // short enough to go whole.
        if !self.answer_fds.is_empty() {
            let fds: Vec<_> = self.answer_fds.iter().map(AsFd::as_fd).collect();
            match sysapi::net::send_with_fds(&self.stream, bytes, &fds) {
                Ok(()) => bytes.clear(),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return,
                Err(_) => sent = false,
            }
            self.answer_fds.clear();
        }
        while sent && !bytes.is_empty() {
            match self.stream.write(bytes) {
                Ok(0) => {
                    sent = false;
                    break;
                }
                Ok(n) => {
                    bytes.drain(..n);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return,
                Err(_) => {
                    sent = false;
                    break;
                }
            }
        }
        self.answer = None;
        // One whose session runs waits for its end, consoled's prompts
        // connection for the next prompt, help-session's and sessiond's for
        // their sessions' events, a window server's for the next question, and
        // a lease for its end; the rest are done.
        let held = self.session.is_some() || self.prompter.is_some() || self.help.is_some();
        let kept = self.screen_events || self.presses.is_some() || self.lease.is_some();
        if sent && (held || kept) {
            self.deadline = now + SESSION_TIME;
        } else {
            self.done = true;
        }
    }
}

impl Authd {
    fn run_loop(&mut self) -> io::Result<()> {
        loop {
            if STOP.is_set() {
                return Ok(());
            }
            let now = Instant::now();
            // Requests whose turn came, and answers due.
            for i in 0..self.clients.len() {
                let due = self.clients[i].waiting.as_ref().is_some_and(|(_, at)| *at <= now);
                if due && let Some((request, _)) = self.clients[i].waiting.take() {
                    self.run(i, request, now);
                }
            }
            let now = Instant::now();
            self.look_at_starts(now);
            for client in &mut self.clients {
                client.send(now);
            }
            self.help_tick(now);
            self.wrong.retain(|_, wrong| now.saturating_duration_since(wrong.next) < FORGET);
            self.unlocked.retain(|_, until| *until > now);
            self.screens.forget_held(now);
            self.look_at_ending_screens(now);
            self.console.tidy(now);
            self.end_admin_shells(now);
            self.end_follows(now);
            for client in &mut self.clients {
                if client.deadline <= now {
                    client.done = true;
                }
            }
            self.hang_up_orphans();
            self.end_orphaned_helps(now);
            self.tidy_helpers(now);
            self.tidy_presses(now);
            self.tidy_leases();
            self.end_unasked_work();
            self.tidy_prompts(now);
            self.clients.retain(|c| !c.done);
            let time_next = self.keep_time(now);
            let family_next = self.keep_family(now);
            let ends_next = self.keep_ends(now);
            let guest_next = self.keep_guest(now);
            let files_next = self.keep_file_services(now);
            let served_next = self.keep_served_folders(now);
            let agents_next = self.keep_ssh_agents(now);
            let check_next = self.keep_sign_in_check(now);
            let listening = self.clients.len() < CLIENTS_MAX;
            let mut fds = vec![
                PollFd::optional(listening.then(|| self.listener.as_fd()), libc::POLLIN),
                PollFd::new(self.children.as_fd(), libc::POLLIN),
            ];
            // A client whose request came is not polled to read, as its
            // end is always there to read; it is still told hung up.
            for client in &self.clients {
                let due = client.answer.as_ref().is_some_and(|(_, at)| *at <= now);
                let read = if client.ended { 0 } else { libc::POLLIN };
                fds.push(PollFd::new(
                    client.stream.as_fd(),
                    read | if due { libc::POLLOUT } else { 0 },
                ));
            }
            // Then the pipes of those who asked for the commands that run.
            let relays: Vec<usize> =
                (0..self.clients.len()).filter(|&i| self.clients[i].relay.is_some()).collect();
            for &i in &relays {
                let fd = self.clients[i].relay.as_ref().map(|(fd, _)| fd.as_fd());
                fds.push(PollFd::optional(fd, libc::POLLIN));
            }
            // Then the helpers and keysd, and the sockets of the file services that
            // are not started.
            let helpers: Vec<usize> = (0..self.clients.len())
                .filter(|&i| self.clients[i].waits_for().is_some())
                .collect();
            for &i in &helpers {
                let (fd, events) = match self.clients[i].waits_for() {
                    Some((fd, events, _)) => (Some(fd), events),
                    None => (None, 0),
                };
                fds.push(PollFd::optional(fd, events));
            }
            let waiting = self.file_services.waiting(now);
            let services: Vec<u32> = waiting.iter().map(|(uid, _)| *uid).collect();
            for (_, listener) in waiting {
                fds.push(PollFd::new(listener.as_fd(), libc::POLLIN));
            }
            // Then the served folders that have no server.
            let waiting = self.served.waiting(now);
            let folders: Vec<_> = waiting.iter().map(|&(which, waits, _)| (which, waits)).collect();
            fds.extend(waiting.into_iter().map(|(_, _, fd)| PollFd::new(fd, libc::POLLIN)));
            // Then the sockets of the SSH agents that are not started.
            let waiting = self.ssh_agents.waiting();
            let agents: Vec<u32> = waiting.iter().map(|(uid, _)| *uid).collect();
            for (_, listener) in waiting {
                fds.push(PollFd::new(listener.as_fd(), libc::POLLIN));
            }
            // Then what tells of phones, and of who is at the screen.
            let wakes = self.served.phones.wakes();
            fds.extend(wakes.map(|fd| PollFd::optional(fd, libc::POLLIN)));
            // Then the pipes of the commands that start, which the loop looks
            // at as it comes round.
            for starting in self.clients.iter().filter_map(|c| c.starting.as_ref()) {
                fds.push(PollFd::new(starting.said(), libc::POLLIN));
            }
            fds.push(PollFd::optional(self.family.wakes(), libc::POLLIN));
            let next = self
                .clients
                .iter()
                .flat_map(|c| {
                    [
                        Some(c.deadline),
                        c.waiting.as_ref().map(|w| w.1),
                        c.answer.as_ref().map(|a| a.1),
                        c.asked.as_ref().map(|a| a.until),
                        c.waits_for().map(|(_, _, until)| until),
                        c.plan.as_ref().and_then(plans::Waiting::press_until),
                        c.lease.as_ref().map(plans::Lease::until),
                        c.starting.as_ref().map(screens::Starting::until),
                    ]
                })
                .flatten()
                .chain(self.helps.iter().map(help::Help::next))
                .chain(self.console.next_check(now))
                .chain(time_next)
                .chain(family_next)
                .chain(ends_next)
                .chain(guest_next)
                .chain(files_next)
                .chain(served_next)
                .chain(agents_next)
                .chain(check_next)
                .chain(self.screens.held_until())
                .chain(self.screens.ending_look())
                .min();
            let timeout = next.map(|at| {
                at.saturating_duration_since(now).min(Duration::from_secs(60))
                    + Duration::from_millis(1)
            });
            match poll(&mut fds, timeout) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
            let revents: Vec<i16> = fds.iter().map(PollFd::revents).collect();
            drop(fds);
            let now = Instant::now();
            if revents[1] != 0 {
                self.reap(now);
            }
            let count = self.clients.len();
            for (i, &events) in revents[2..2 + count].iter().enumerate() {
                if events & libc::POLLOUT != 0 {
                    self.clients[i].send(now);
                }
                if events & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                    self.read(i, now);
                }
            }
            let mut rest = revents[2 + count..].iter();
            for (&i, &events) in relays.iter().zip(rest.by_ref()) {
                if events != 0 {
                    self.relay(i);
                }
            }
            for (&i, &events) in helpers.iter().zip(rest.by_ref()) {
                if events != 0 {
                    self.helper_said(i, now);
                }
            }
            for (&uid, &events) in services.iter().zip(rest.by_ref()) {
                if events != 0 {
                    self.start_file_service(uid, now);
                }
            }
            for (&(which, waits), &events) in folders.iter().zip(rest.by_ref()) {
                if events != 0 {
                    self.served_folder_asked(which, waits, now);
                }
            }
            for (&uid, &events) in agents.iter().zip(rest.by_ref()) {
                if events != 0 {
                    self.start_ssh_agent(uid, now);
                }
            }
            if rest.take(2).any(|&events| events != 0) {
                self.served.phones.look(now);
            }
            if revents.last().is_some_and(|&events| events != 0) {
                self.take_pressed(now);
            }
            if revents[0] != 0 {
                self.accept(now);
            }
        }
    }
}

impl Authd {
    /// Reads what the helper for client `i` said.
    fn helper_said(&mut self, i: usize, now: Instant) {
        if self.clients[i].proving.is_some() {
            self.key_said(i, now);
        } else if self.clients[i].plan.is_some() {
            self.plan_said(i, now);
        } else {
            self.drive_said(i, now);
        }
    }

    /// Gives up the helpers that take too long.
    fn tidy_helpers(&mut self, now: Instant) {
        for client in &mut self.clients {
            if client.waits_for().is_none_or(|(_, _, until)| until > now) {
                continue;
            }
            let answer = match (&client.proving, &client.plan) {
                (Some(proving), _) => proving.too_late(),
                (None, Some(_)) => plans::too_late(),
                (None, None) => drives::too_late(),
            };
            client.answer(&answer, now, now);
        }
    }
}

/// Has SIGCHLD write to a pipe, whose read end it returns, so that the
/// loop wakes when a session's first process or an elevated command ends
/// or stops.
fn watch_children() -> io::Result<File> {
    let (read, write) = sysapi::fd::pipe()?;
    // Neither end waits: the loop drains what is there, and the handler
    // does not wait for room, as a full pipe wakes the loop already.
    sysapi::fd::set_nonblocking(&read, true)?;
    sysapi::fd::set_nonblocking(&write, true)?;
    CHILDREN.wake_through(write)?;
    // A stopped child wakes it too: an elevated command's elevate is told.
    signal::catch(libc::SIGCHLD, &CHILDREN, libc::SA_RESTART)?;
    Ok(File::from(read))
}

/// Whether no account can be signed in to: no person's account, and
/// root's password locked, as on a machine that was never set up. Then
/// sign-in makes the owner's account first. The guest is no one's.
fn needs_owner(files: &Files) -> bool {
    let person = files.users.entries().any(|user| user.is_person() && !files.is_guest(user));
    let root_signs_in = !files.disabled("root")
        && files.hash("root").is_some_and(|phc| phc.is_empty() || hash::readable(phc));
    !person && !root_signs_in
}

/// Records the computer's start in the sign-in records once in each
/// start, and notes the record's time in [`signins::THIS_BOOT`], which
/// tells last(1) the start that runs and authd, started again, that it
/// has recorded it: the time now less the time since the start moves as
/// a time service sets the clock, and the note does not.
fn record_boot() {
    if signins::this_boot().is_some() {
        return;
    }
    let boot = sessions::boot_seconds();
    let system = signins::parse(&read_text(signins::SYSTEM).unwrap_or_default());
    // A record within a second of the start with no note is one an authd
    // that wrote no note made.
    let time = match signins::last_boot(&system).filter(|last| (last - boot).abs() <= 1) {
        Some(last) => last,
        None => {
            let release = util::uname().1;
            let started = Record { time: boot, event: Event::Boot { release } };
            if let Err(err) = append(signins::SYSTEM, 0, 0o644, &started.line()) {
                eprintln!(
                    "authd: cannot write {}: {}",
                    signins::SYSTEM,
                    util::strip_os_error(&err)
                );
                return;
            }
            boot
        }
    };
    let noted = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(signins::THIS_BOOT)
        .and_then(|mut file| file.write_all(format!("{time}\n").as_bytes()));
    if let Err(err) = noted {
        eprintln!("authd: cannot write {}: {}", signins::THIS_BOOT, util::strip_os_error(&err));
    }
}

/// Makes `path`, a directory, with `mode` if it is not there, and gives
/// it that mode if it is.
fn own_dir(path: &str, mode: u32) -> Result<(), Fail> {
    match fs::DirBuilder::new().recursive(true).mode(mode).create(path) {
        Ok(()) => {}
        Err(err) => return Err(util::failed(&path, err)),
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| util::failed(&path, e))
}

/// authd(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    match args.next()? {
        // The child that deletes the guest's last home (ADR 1126).
        Some(Arg::Long(name)) if name == "erase" => return guest::erase(args),
        // The child that looks at the plan of a job with files and becomes
        // the job (ADR 1222).
        Some(Arg::Long(name)) if name == file_service::CHECK_OPTION => {
            return file_service::check_and_run(args);
        }
        // The child that writes one file (ADR 1351).
        Some(Arg::Long(name)) if name == file_service::WRITE_OPTION => {
            return file_service::check_and_write(args);
        }
        // The child that does a plan of an administrator's (ADR 1272).
        Some(Arg::Long(name)) if name == plans::OPTION => return plans::does(args),
        // The child that reads a locked drive and tries the keys for it
        // (ADR 1223).
        Some(Arg::Long(name)) if name == drives::UNLOCK_OPTION => return drives::unlock(args),
        // The child that does one thing with a drive.
        Some(Arg::Long(name)) if name == drives::DO_OPTION => return drives::does(args),
        Some(arg) => return Err(args.unknown(&arg)),
        None => {}
    }
    // A client that goes away must not end authd: the write to it fails
    // instead.
    signal::ignore(libc::SIGPIPE).map_err(|e| util::failed(&"its signals", e))?;
    // Without SA_RESTART, so that SIGTERM ends the loop's wait.
    signal::catch(libc::SIGTERM, &STOP, 0).map_err(|e| util::failed(&"its signals", e))?;
    // Its own files, which only it reads; the hashes are root's 0600 in
    // there too.
    own_dir(accounts::STATE, 0o700)?;
    // The sign-in records (ADR 0254), which no one but root lists.
    own_dir(signins::DIR, 0o711)?;
    own_dir(keyring::FOLDER, 0o700)?;
    own_dir(security_keys::FOLDER, 0o700)?;
    own_dir(console::FOLDER, 0o700)?;
    own_dir(console::clients::FOLDER, 0o700)?;
    // The screen sessions' sockets, each in a folder of root's (ADR 1120).
    own_dir(signin::SCREENS, 0o755)?;
    own_dir(signin::SSH_AGENTS, 0o755)?;
    // Which app each runner on a desktop is of (ADR 1098): authd is
    // asked by those that run on from before it started again.
    own_dir(run_notes::FOLDER, 0o700)?;
    run_notes::prune(Path::new(run_notes::FOLDER), |process| match proc::process(process) {
        Ok(found) => !found.zombie(),
        Err(err) => err.kind() != io::ErrorKind::NotFound,
    });
    // The accounts' pictures, which sessiond(8) and the web console read:
    // made before they start, as a service's view goes without a folder of
    // /system/state that is not there yet.
    own_dir(accounts::PICTURES, 0o755)?;
    let dir = Path::new(accounts::SOCKET).parent().unwrap_or(Path::new("/"));
    own_dir(&dir.to_string_lossy(), 0o755)?;
    own_dir(file_service::FOLDER, 0o755)?;
    // Each account goes through it to its own folder there.
    own_dir(allow::STATE, 0o711)?;
    record_boot();
    let _ = fs::remove_file(accounts::SOCKET);
    let listener =
        UnixListener::bind(accounts::SOCKET).map_err(|e| util::failed(&accounts::SOCKET, e))?;
    // Anyone may ask: it tells who asks by the connection.
    fs::set_permissions(accounts::SOCKET, fs::Permissions::from_mode(0o666))
        .map_err(|e| util::failed(&accounts::SOCKET, e))?;
    listener.set_nonblocking(true).map_err(|e| util::failed(&accounts::SOCKET, e))?;
    // By it authd knows the programs that may ask for more than others.
    sysapi::lineage::keep(&listener).map_err(|e| util::failed(&accounts::SOCKET, e))?;
    // sessiond starts as its own account, which authd makes the first
    // time (sessiond(8)); not in Rescue, which runs no sign-in screen.
    if !rescue::is_rescue() {
        match make_session_account() {
            Ok(Some(number)) => {
                audit!("made the account {} ({number}) of sessiond", accounts::SESSION);
            }
            Ok(None) => {}
            Err(why) => eprintln!("authd: sessiond's account {}: {why}", accounts::SESSION),
        }
        if let Err(why) = everyone::make() {
            eprintln!("authd: the folder for everyone: {why}");
        }
    }
    // An account with no home gets one: one `ob image --user` made, as
    // every file in an image is root's, or one whose home went. Not in
    // Rescue, whose accounts are the installed system's (ADR 0540), nor
    // the guest, whose fresh home its erasing makes.
    let people: Vec<User> = Files::read().map_or_default(|files| {
        let person = |user: &&User| user.is_person() && !files.is_guest(user);
        files.users.entries().filter(person).cloned().collect()
    });
    if rescue::is_rescue() {
        eprintln!(
            "authd: Rescue: answering SSH's sign-ins alone, by the accounts of the root at {}",
            rescue::ROOT
        );
    }
    let homeless = |u: &&User| !rescue::is_rescue() && fs::symlink_metadata(&u.home).is_err();
    for user in people.iter().filter(homeless) {
        match make_home(user) {
            Ok(_) => eprintln!("authd: made the home {} of {}", user.home, user.name),
            Err(why) => eprintln!("authd: {why}"),
        }
    }
    let names = signin::names_slot();
    if names.is_none() {
        eprintln!("authd: no names capability: sign-in cannot start sessions");
    }
    let children = watch_children().map_err(|e| util::failed(&"a pipe", e))?;
    eprintln!("authd: {} accounts; answering at {}", people.len(), accounts::SOCKET);
    let (folder, socket) = (security_keys::FOLDER, keysd::protocol::SOCKET);
    let keys = security_keys::SecurityKeys::new(Path::new(folder), Path::new(socket));
    let mut authd = Authd::new(listener, names, children, keys.map_err(util::fail)?);
    if !rescue::is_rescue() {
        authd.sign_in_check = sign_in_check::Check::new();
    }
    authd.start_blocking();
    if !rescue::is_rescue() {
        authd.guest_at_start();
        authd.find_file_services();
        authd.open_served_folders_of_earlier();
    }
    authd.run_loop().map_err(|e| util::failed(&"authd", e))?;
    let _ = fs::remove_file(accounts::SOCKET);
    // Asked to end: the computer is stopping, as Spark asks each service
    // to end then. The sessions that run end with it.
    record(signins::SYSTEM, 0, 0o644, Event::Down);
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The account files of alice and bob, administrators, and carol, who
    /// is not one; `disabled` names the accounts that are disabled.
    fn three_accounts(disabled: &[&str]) -> Files {
        let passwords: String = ["alice", "bob", "carol"]
            .into_iter()
            .map(|name| {
                let mark = if disabled.contains(&name) { "!" } else { "" };
                [name, ":", mark, "$argon2id$v=19$x:\n"].concat()
            })
            .collect();
        Files {
            users: accounts::users(
                "root:x:0:0::/:/bin/sh\nalice:x:1000:1000::/users/alice:/bin/sh\n\
                 bob:x:1001:1001::/users/bob:/bin/sh\ncarol:x:1002:1002::/users/carol:/bin/sh\n",
            ),
            groups: accounts::groups(
                "admins:x:10:alice,bob\nalice:x:1000:\nbob:x:1001:\ncarol:x:1002:\n",
            ),
            passwords: accounts::passwords(&passwords),
            sharing: accounts::passwords(""),
            lifecycle: Lifecycle::default(),
        }
    }

    #[test]
    fn apps_data_of_a_number_given_again_is_put_apart_and_never_over_another() {
        let place = std::env::temp_dir().join(format!("authd-app-data-{}", std::process::id()));
        let _ = fs::remove_dir_all(&place);
        // A system with none has nothing to put apart.
        part_app_data(&place, 1000).unwrap();
        for kept in ["first", "second"] {
            fs::create_dir_all(place.join("1000")).unwrap();
            fs::write(place.join("1000/notes"), kept).unwrap();
            part_app_data(&place, 1000).unwrap();
        }
        assert!(!place.join("1000").exists());
        let text = |name: &str| fs::read_to_string(place.join(name).join("notes")).unwrap();
        assert_eq!(text(".before-1000"), "first");
        assert_eq!(text(".before-1000-2"), "second");
        fs::remove_dir_all(&place).unwrap();
    }

    #[test]
    fn connections_kept_open_to_be_told_things_are_not_requests_at_once() {
        let (stream, _other) = UnixStream::pair().unwrap();
        let peer = Peer { process: 7, user: 100, login: 0 };
        let mut client = Client::new(stream, peer, Instant::now());
        assert!(client.is_one_at_once());
        client.screen_events = true;
        assert!(!client.is_one_at_once());
        client.screen_events = false;
        client.prompter = Some(Prompter::Screen);
        assert!(!client.is_one_at_once());
        client.prompter = None;
        client.session = Some(40);
        assert!(!client.is_one_at_once());
    }

    #[test]
    fn sessionds_account_joins_the_display_group_whose_number_the_kernel_knows() {
        let mut groups = accounts::groups("admins:x:10:alice\nsession:x:100:\n");
        assert_eq!(join_display(&mut groups), Ok(true));
        assert!(groups.text().ends_with("display:x:13:session\n"));
        // Once in, nothing changes.
        assert_eq!(join_display(&mut groups), Ok(false));
        // A display group made before the account is joined.
        let mut groups = accounts::groups("display:x:13:\n");
        assert_eq!(join_display(&mut groups), Ok(true));
        assert_eq!(groups.text(), "display:x:13:session\n");
        // One of that name with another number is not the system's.
        let mut groups = accounts::groups("display:x:1005:\n");
        assert!(join_display(&mut groups).is_err());
        assert_eq!(groups.text(), "display:x:1005:\n");
        // Nor is the number another group's.
        let mut groups = accounts::groups("screens:x:13:\n");
        assert!(join_display(&mut groups).is_err());
    }

    #[test]
    fn no_change_leaves_the_machine_without_an_enabled_administrator() {
        // Two enabled: either may go.
        let both = three_accounts(&[]);
        assert_eq!(leaves_an_administrator(&both, "alice"), Ok(()));
        assert_eq!(leaves_an_administrator(&both, "bob"), Ok(()));
        // bob is disabled, so alice is the only one who counts.
        let one = three_accounts(&["bob"]);
        let refused = leaves_an_administrator(&one, "alice").unwrap_err();
        assert!(refused.starts_with("that would leave no administrator: alice"), "{refused}");
        assert!(refused.ends_with("(ACC-102)"), "{refused}");
        // bob, disabled already, and carol, no administrator, change
        // nothing of it; nor does an account that is not there.
        for name in ["bob", "carol", "nobody"] {
            assert_eq!(leaves_an_administrator(&one, name), Ok(()), "{name}");
        }
    }

    #[test]
    fn an_administrator_with_an_end_date_does_not_last() {
        let mut files = three_accounts(&[]);
        files.lifecycle = Lifecycle::parse("1001 expires 2099-12-31\n");
        // bob ends one day, so alice is the only one who lasts, and bob
        // and carol change nothing of it.
        let refused = leaves_an_administrator(&files, "alice").unwrap_err();
        assert!(refused.contains("enabled and has no end date"), "{refused}");
        assert_eq!(leaves_an_administrator(&files, "bob"), Ok(()));
        assert_eq!(leaves_an_administrator(&files, "carol"), Ok(()));
    }

    #[test]
    fn root_and_the_account_itself_read_its_end_date() {
        let mut files = three_accounts(&[]);
        files.lifecycle = Lifecycle::parse("1001 expires 2027-06-30\n1001 change-password yes\n");
        let (root, bob) =
            (Peer { process: 9, user: 0, login: 0 }, Peer { process: 9, user: 1001, login: 0 });
        let said = "expires=2027-06-30 change-password=yes password-changed=-";
        for peer in [root, bob] {
            assert_eq!(lifecycle_of(&files, "bob", peer), Answer::Done(said.into()));
        }
        let carol = Peer { process: 9, user: 1002, login: 0 };
        // Anyone else gets one refusal, whether the account is there or not.
        let refused = lifecycle_of(&files, "bob", carol);
        assert!(
            matches!(&refused, Answer::Refused(why) if why.starts_with("only an administrator"))
        );
        assert_eq!(lifecycle_of(&files, "nobody", carol), refused);
        assert_eq!(
            lifecycle_of(&files, "nobody", root),
            Answer::Refused("there is no account nobody".into())
        );
    }

    #[test]
    fn only_root_asks_of_another_persons_account() {
        // `user show`, `user steps reset` and `user token remove` ask
        // through `person`, as disabling an account does.
        let files = three_accounts(&[]);
        let what = "removes another account's second steps";
        let refused =
            person(&files, "carol", Peer { process: 9, user: 1000, login: 0 }, what).unwrap_err();
        assert_eq!(refused, format!("only an administrator, inside elevate, {what}"));
        let root = Peer { process: 9, user: 0, login: 0 };
        assert_eq!(person(&files, "carol", root, what).map(|u| u.uid), Ok(1002));
        assert!(person(&files, "root", root, what).is_err(), "root is no person's account");
        assert!(person(&files, "nobody", root, what).is_err());
    }

    #[test]
    fn an_elevated_commands_question_goes_to_the_pane_it_was_elevated_in() {
        let session = |name: &str, terminal: &str, elevated| Session {
            name: name.into(),
            terminal: terminal.into(),
            from: String::new(),
            number: 1000,
            group: 1000,
            elevated,
            remote: false,
            recorded: false,
            job: None,
        };
        let mut sessions = HashMap::new();
        // alice elevated process 41 in pane pts/0; its own terminal is
        // pts/3. bob signed in on pts/1, as process 50.
        sessions.insert(41, session("alice", "pts/0", true));
        sessions.insert(50, session("bob", "pts/1", false));
        // Elevated from a program with no terminal: nowhere to ask.
        sessions.insert(60, session("carol", NO_TERMINAL, true));
        let terminal_of = |process: u64| match process {
            41 => Some("pts/3".to_string()),
            50 => Some("pts/1".to_string()),
            60 => Some("pts/4".to_string()),
            _ => None,
        };
        let found = elevated_by(&sessions, "pts/3", terminal_of);
        assert_eq!(found.map(|(p, s)| (p, s.terminal.as_str())), Some((41, "pts/0")));
        // A session that is not an elevated command's is not one.
        assert!(elevated_by(&sessions, "pts/1", terminal_of).is_none());
        assert!(elevated_by(&sessions, "pts/4", terminal_of).is_none());
        assert!(elevated_by(&sessions, "pts/9", terminal_of).is_none());
        assert!(elevated_by(&sessions, "none", terminal_of).is_none());
        // Once the command no longer acts for root, or has ended, neither.
        assert!(elevated_by(&sessions, "pts/3", |_| None).is_none());
        // `user end` ends bob's session, and no elevated command, another
        // account's session or a process authd did not start.
        assert!(started_for(&sessions, "bob", 50));
        assert!(!started_for(&sessions, "alice", 50));
        assert!(!started_for(&sessions, "alice", 41));
        assert!(!started_for(&sessions, "bob", 51));
        assert!(!started_for(&sessions, "bob", u64::MAX));
    }

    #[test]
    fn the_last_sign_in_is_told_with_the_wrong_passwords_since() {
        let when = |time: i64| format!("<{time}>");
        let place = |time, terminal: &str, from: &str| Place {
            time,
            terminal: terminal.into(),
            from: from.into(),
            via: String::new(),
        };
        assert!(latest_lines(&Latest::default(), "bob", when).is_empty());
        let latest = Latest { sign_in: Some(place(5, "pts/1", "")), failed: 0, last_failed: None };
        assert_eq!(latest_lines(&latest, "bob", when), ["Last sign-in: <5> on pts/1"]);
        let latest = Latest {
            sign_in: Some(place(5, "pts/1", "")),
            failed: 1,
            last_failed: Some(place(9, "pts/2", "10.0.0.2")),
        };
        assert_eq!(
            latest_lines(&latest, "bob", when),
            [
                "Last sign-in: <5> on pts/1",
                "Since then, 1 wrong password was typed for bob, the last on <9> on pts/2 from \
                 10.0.0.2."
            ]
        );
        let latest = Latest { sign_in: None, failed: 3, last_failed: Some(place(9, "tty1", "")) };
        assert_eq!(
            latest_lines(&latest, "bob", when),
            ["Before this sign-in, 3 wrong passwords were typed for bob, the last on <9> on tty1."]
        );
    }

    #[test]
    fn notices_wait_for_each_person() {
        let mut notices = Notices::parse("alice\tYour password was reset.\nbad line\n");
        assert_eq!(notices.of("alice"), ["Your password was reset."]);
        notices.add("bob", "The password of alice\nwas reset.");
        notices.add("alice", "Another.");
        assert_eq!(notices.of("bob"), ["The password of alice was reset."]);
        assert_eq!(notices.of("alice").len(), 2);
        let left = notices.without("alice");
        assert_eq!(left.text(), "bob\tThe password of alice was reset.\n");
        assert_eq!(Notices::parse(&left.text()), left);
        assert!(notices.of("carol").is_empty());
        // A renamed account's go with it.
        let renamed = notices.renamed("alice", "ally");
        assert!(renamed.of("alice").is_empty());
        assert_eq!(renamed.of("ally").len(), 2);
        assert_eq!(renamed.of("bob"), ["The password of alice was reset."]);
    }

    #[test]
    fn the_decoy_costs_what_a_password_does() {
        let made = hash::hash(b"\0no account", &[0x5a; hash::SALT], Cost::DEFAULT);
        assert_eq!(made.as_deref(), Ok(DECOY));
    }

    #[test]
    fn waits_grow_after_the_first_tries() {
        let waits: Vec<u64> = (1..=9).map(|n| wait_after(n).as_secs()).collect();
        assert_eq!(waits, [2, 2, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(wait_after(1000), LONGEST_WAIT);
    }
}
