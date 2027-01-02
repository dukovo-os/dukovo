// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Screen sessions (ADR 1120): the graphical sessions sessiond(8) asks
//! authd to open at the system's sign-in screen.
//!
//! sessiond, which runs as the account `session`, sends a person's name
//! and password with the session's display holder and its end of the
//! link to the window server. authd checks them as for any sign-in, then
//! makes the session's place: the domain `people/=screen-NAME`, beside
//! the person's own, where no program of theirs can signal it (ADR 0526)
//! and a freeze of theirs leaves it drawing (ADR 0941); and the folder
//! `/system/live/authd/screens/N/`, root's, with the listening sockets
//! `wayland-0` and, for AI clients, `actions-0`, the person's, and
//! `wayland-0.apps`, root's, which only authd connects to (ADR 1098), all
//! of mode 0600, which no program of theirs can remove or replace. It
//! starts the session's keeper there, `windowd --keep-screen`, as the
//! person, in a new login session of kind `screen` (ADR 1121) whose number
//! N is the keeper's process number and the session's, and hands it the
//! holder, the link and the three sockets. Once sessiond says the window server is up and
//! in front (`screen-ready`), authd starts the person's first program,
//! `login --screen`, in their own domain, joined to login session N.
//!
//! A session ends when sessiond asks (its processes are hung up, or
//! killed when forced), when its first program ends, or when its keeper
//! does, which leaves nothing to draw it (SES-102). authd kills what is
//! left of it then, removes its folder and tells sessiond on the
//! `screen-events` connection.
//!
//! authd keeps nothing about screen sessions on disk: after authd starts
//! again, sessiond names the sessions it knows (`screen-sessions`), and
//! authd takes back each whose keeper the kernel still has as the first
//! process of a `screen` login session of that number, in a screen
//! domain, acting for a person. Their keepers are no longer authd's
//! children, so their ends are found in `/processes` rather than reaped.
//!
//! The guest (ADR 1126, [`super::guest`]) signs in here alone, with no
//! password, one session at a time, and unlocks with none, as its lock is
//! a curtain; its tile comes last and says `guest`. authd keeps its
//! session's domain, to stop it as the session ends and the guest is
//! erased, and never takes a guest session back.

use std::fs;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use accounts::managed::Place as Where;
use accounts::request::{Answer, StartedFor, TerminalShows};
use accounts::screens::{Ended, KeptScreen, LoginReport, ScreenEvent, ScreenRefusal, Tile};
use accounts::security_keys::KeyUse;
use accounts::signins::{self, Event, Seat};
use accounts::{FIRST_SERVICE, LAST_SERVICE, SESSION, User, shown};
use display::screen_link::is_folder;
use launchers::System;
use launchers::run::Command;
use radix_abi::process::LoginKind;
use ring::rand::{SecureRandom, SystemRandom};

use super::people::{self, People};
use super::{
    Authd, Checked, Client, Files, Peer, Session, disabled_words, guest, lifecycle, managing,
};
use super::{console, note_first_sign_in, password_changed, password_policy, read_text, record};
use super::{run_notes, runs, security_keys::Proof};
use crate::signin::{self, Keeper, Spares, Starts};
use crate::{elevate, proc, sessions, sys};

/// The most screen sessions at once (SES-101).
pub(super) const SCREENS_MAX: usize = 8;

/// How long a sign-in held back for a new password waits for it.
const HELD_FOR: Duration = Duration::from_mins(5);

/// The most sign-ins held back for new passwords at once: the oldest
/// goes first.
const HELD_MAX: usize = 8;

/// How often authd looks whether a session it took back, and has asked to
/// end, has ended: its keeper is not authd's child, whose end authd hears.
const ENDING_LOOK: Duration = Duration::from_millis(100);

/// How long authd keeps looking after it asked such a session to end.
/// One that has not ended by then is found ended at sessiond's next
/// request, as a session that ends by itself is.
const ENDING_LOOK_FOR: Duration = Duration::from_secs(30);

/// How long the asker waits for `login --run` to become its command, or to
/// say why it cannot: a folder on a slow drive or a share takes seconds to
/// enter. One that has said nothing by then counts as started. It is a third
/// of what sessiond waits for an answer.
const RUN_WAIT: Duration = Duration::from_secs(10);

/// The most commands whose starts are waited for at once: half of the
/// requests sessiond has open at a time, so that a share that does not answer
/// never keeps an unlock from being asked. With one more, the oldest counts
/// as started.
const STARTING_MOST: usize = 8;

/// The most bytes authd reads of what `login --run` says: a sentence with a
/// folder's name in it.
const RUN_SAID_MAX: usize = 512;

/// What a screen session's sign-in record names as its terminal: who(1)
/// shows `screen N`, from the login session.
pub(super) const TERMINAL: &str = "screen";

/// A screen session.
pub(super) struct Screen {
    /// Its number: its login session's and its keeper's process number.
    pub(super) number: u64,
    /// Its person's number and name.
    pub(super) uid: u32,
    pub(super) name: String,
    /// Whether its first program was started, after `screen-ready`.
    ready: bool,
    /// That program, `login --screen`, while authd that started it runs.
    first: Option<u64>,
    /// When it opened, in seconds since 1970.
    opened: i64,
    /// Whether its keeper is authd's child, whose end is reaped.
    child: bool,
    /// How it is ending, once something ended it.
    ending: Option<Ended>,
    /// The guest's session's domain, which authd stops as it ends; any
    /// other's it lets go of once the keeper started.
    domain: Option<Spares>,
    /// The command root's `session start` named for it, which `login
    /// --screen` starts in place of the person's `at_sign_in`; empty for
    /// theirs.
    command: Vec<String>,
    /// The terminals authd started in it that still run.
    terminals: Vec<u64>,
    /// The other programs of the system's that authd started in it, each for
    /// a launcher, that still run.
    launched: Vec<u64>,
}

/// A sign-in held back until its person chooses a new password (ADR
/// 1115), with the password it began with, which the new one may not be
/// and the keyring is resealed from.
struct Held {
    name: String,
    password: Vec<u8>,
    /// sessiond's process, which alone may use the ticket.
    process: u64,
    given: Instant,
}

impl Drop for Held {
    fn drop(&mut self) {
        accounts::wipe(&mut self.password);
    }
}

/// The screen sessions authd keeps.
#[derive(Default)]
pub(super) struct Screens {
    open: Vec<Screen>,
    /// The sign-ins held back for new passwords, by their tickets.
    held: Vec<(Vec<u8>, Held)>,
    /// When authd next looks whether a session it took back and asked to
    /// end has ended, and until when it looks.
    looking: Option<(Instant, Instant)>,
}

impl Screens {
    /// The open session of the person `uid`, if they have one.
    pub(super) fn of(&self, uid: u32) -> Option<&Screen> {
        self.open.iter().find(|screen| screen.uid == uid)
    }

    /// The numbers of the open screen sessions of `uid`.
    pub(super) fn numbers_of(&self, uid: u32) -> impl Iterator<Item = u64> + '_ {
        self.open.iter().filter(move |screen| screen.uid == uid).map(|screen| screen.number)
    }

    /// The numbers of the people with a screen session, whose keyrings
    /// and runtime folders stay.
    pub(super) fn people(&self) -> impl Iterator<Item = u32> + '_ {
        self.open.iter().map(|screen| screen.uid)
    }

    /// Marks the sessions of `uid` as ended forced, as authd ends every
    /// process of the account (ADR 0220).
    pub(super) fn ending_all_of(&mut self, uid: u32) {
        for screen in self.open.iter_mut().filter(|screen| screen.uid == uid) {
            screen.ending = Some(Ended::Forced);
        }
    }

    /// `login`, when it is the number of an open screen session.
    pub(super) fn open_number(&self, login: u64) -> Option<u64> {
        self.open.iter().any(|screen| screen.number == login && login != 0).then_some(login)
    }

    /// `login`, when it is the number of an open screen session whose
    /// person is `uid`: where that person is asked for their password
    /// (ADR 1123). No one else's is asked on their screen.
    pub(super) fn of_login(&self, login: u64, uid: u32) -> Option<u64> {
        let open = self.open.iter().find(|screen| screen.number == login && login != 0)?;
        (open.uid == uid).then_some(login)
    }

    /// The name of the person of session `number`.
    pub(super) fn name_of(&self, number: u64) -> Option<&str> {
        self.open.iter().find(|screen| screen.number == number).map(|s| s.name.as_str())
    }

    /// Forgets, and so wipes, the held sign-ins too old to finish at
    /// `now`.
    pub(super) fn forget_held(&mut self, now: Instant) {
        self.held.retain(|(_, held)| held.given + HELD_FOR > now);
    }

    /// When authd next looks whether a session it took back, and has asked
    /// to end, has ended: none while it is not looking.
    pub(super) fn ending_look(&self) -> Option<Instant> {
        self.looking.map(|(next, _)| next)
    }

    /// When the oldest held sign-in is to be forgotten.
    pub(super) fn held_until(&self) -> Option<Instant> {
        self.held.iter().map(|(_, held)| held.given + HELD_FOR).min()
    }

    fn by_number(&mut self, number: u64) -> Option<&mut Screen> {
        self.open.iter_mut().find(|screen| screen.number == number)
    }

    /// The first program of screen session `number`, `login --screen`, if
    /// this authd started it and it runs.
    pub(super) fn first_of(&self, number: u64) -> Option<u64> {
        self.open.iter().find(|screen| screen.number == number)?.first
    }

    /// What a secure screen's prompt names for process `process` of screen
    /// session `number` ([`asker_in`]).
    pub(super) fn asker_of(&self, process: u64, number: u64) -> Behind {
        let screen = self.open.iter().find(|screen| screen.number == number);
        let first = screen.and_then(|screen| screen.first);
        let terminals = screen.map_or(&[][..], |screen| &screen.terminals[..]);
        let launched = screen.map_or(&[][..], |screen| &screen.launched[..]);
        let uid = screen.map(|screen| screen.uid);
        let read = |at| proc::process(at).ok().map(|p| (p.name, p.parent, p.login));
        let ran = |at| {
            let note = run_notes::read(Path::new(run_notes::FOLDER), at, uid?)?;
            (note.screen == Some(number)).then_some(note.id)
        };
        asker_in(process, number, Begun { first, terminals, launched }, read, ran)
    }
}

/// What a screen session's apps are known by.
#[derive(Clone, Copy)]
struct Begun<'a> {
    /// The session's first program, `login --screen`, which starts one.
    first: Option<u64>,
    /// The terminals authd started for Ctrl+Alt+T.
    terminals: &'a [u64],
    /// The programs of the system's that authd started for a launcher.
    launched: &'a [u64],
}

/// What a secure screen's prompt names of the program that asks.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Behind {
    /// The asker's file name.
    pub(super) asker: String,
    /// The file name of the program it was started in.
    pub(super) app: String,
    /// The full ID of the app in whose run it is.
    pub(super) bundle: String,
}

/// Whether `peer` is sessiond: the account [`SESSION`], numbered as a
/// service's, which no person's account can be.
pub(super) fn is_sessiond(files: &Files, peer: Peer) -> bool {
    files.users.entries().any(|user| {
        user.name == SESSION
            && user.uid == peer.user
            && (FIRST_SERVICE..=LAST_SERVICE).contains(&user.uid)
    })
}

/// What a secure screen's prompt names for process `process` of screen
/// session `number` (ADR 1123): its own name, the app it was started in,
/// as the terminal a command was typed in, and the bundle whose run it is
/// in. A process's name in /processes is the file name the process that
/// built it gave it, which a program of the person's may choose for what it
/// starts, so the app is named only from a program that `begun` has: one its
/// first program started (the person's `at_sign_in`, the terminal unless
/// they set another), or one of the system's that authd started, for
/// Ctrl+Alt+T or a launcher. A command of the person's own that authd starts
/// is none of them, as its file has whatever name they gave it. The nearest
/// such ancestor is the app; with none, as for an orphan or after authd
/// started again, the app is empty. The bundle is the one authd noted for
/// the nearest process that is a runner of an app ([`run_notes`]), which no
/// program can claim by a name or its environment. All are empty when the
/// process cannot be read or is not of the session. The asker's own name is
/// the one its parent gave it; the command the prompt shows is what runs.
/// `read` gives a process's name, parent and login session, and `ran` the
/// full ID of the app authd started a process as the runner of.
fn asker_in(
    process: u64,
    number: u64,
    begun: Begun<'_>,
    read: impl Fn(u64) -> Option<(String, u64, u64)>,
    ran: impl Fn(u64) -> Option<String>,
) -> Behind {
    // Each process and its parent, up to the session's top, at most as
    // deep as any chain of programs goes.
    const DEEPEST: usize = 64;
    let mut behind = Behind::default();
    let mut bundle = None;
    let mut named = false;
    let mut at = process;
    for _ in 0..DEEPEST {
        let Some((name, parent, login)) = read(at) else { break };
        if login != number {
            break;
        }
        if behind.asker.is_empty() {
            behind.asker.clone_from(&name);
        }
        if bundle.is_none() {
            bundle = ran(at);
        }
        let is_app = begun.first == Some(parent)
            || begun.terminals.contains(&at)
            || begun.launched.contains(&at);
        if !named && is_app {
            behind.app = name;
            named = true;
        }
        if (named && bundle.is_some()) || parent == 0 || parent == at {
            break;
        }
        at = parent;
    }
    behind.bundle = bundle.unwrap_or_default();
    behind
}

/// The command that starts the system's `launcher`, or its task `task`: in a
/// terminal, if its program needs one, and as the `administrator` through
/// elevate(8).
///
/// # Errors
///
/// When the launcher has no such task, or nobody starts it by its name.
fn command_of(
    launcher: &System,
    task: Option<&str>,
    administrator: bool,
) -> Result<Vec<String>, String> {
    if !launcher.starts {
        return Err(format!("{} runs with the session and is not started", launcher.launcher.id));
    }
    let none = || {
        let task = accounts::shown(task.unwrap_or_default());
        format!("{} has no task {task}", launcher.launcher.id)
    };
    let command = launcher.command(task).ok_or_else(none)?;
    let terminal = launcher.launcher.terminal.then(|| signin::TERMINAL.to_owned());
    let elevate = administrator.then(|| elevate::HELPER.to_owned());
    Ok(terminal.into_iter().chain(elevate).chain(command).collect())
}

/// Where a program that authd starts in a screen session runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Within<'a> {
    /// In its person's domain, and in their home folder.
    OwnDomain,
    /// In that domain, and in this folder if they may enter it.
    Folder(&'a str),
    /// In the domain of [`People::apart`], where nothing else of theirs can
    /// signal it.
    Apart,
}

/// Where the program of `launcher` runs for `whom`, in `folder` if one was
/// chosen: apart, where the launcher lets it ask for an administrator's work
/// (ADR 1272). That holds for the program itself, not for what elevate(8) or a
/// terminal runs, and not for the guest's, who is never an administrator.
fn runs_in<'a>(
    launcher: &System,
    whom: StartedFor,
    is_guest: bool,
    folder: Option<&'a str>,
) -> Within<'a> {
    let itself = whom != StartedFor::Administrator && !launcher.launcher.terminal;
    if itself && !is_guest && !launcher.administrator.is_empty() {
        return Within::Apart;
    }
    folder.map_or(Within::OwnDomain, Within::Folder)
}

/// The audit line of a command of `person`'s own that started in screen
/// session `number`, in the terminal and as the administrator as `how` says.
/// It names the program and none of its arguments, which may be secrets.
fn ran_line(person: &str, command: &Command, how: signin::Ran<'_>, number: u64) -> String {
    let program = shown(command.words.first().map_or("", String::as_str));
    let place = if how.terminal { " in a terminal" } else { "" };
    let whose = if how.administrator { " as the administrator" } else { "" };
    format!("{person} ran {program}{place}{whose} in screen session {number}")
}

/// A command of a person's own that `login --run` is about to become, and
/// whose asker waits to hear whether it does.
pub(super) struct Starting {
    /// The pipe on which `login --run` says why the command does not start. It
    /// closes as the command starts, with nothing said.
    said: OwnedFd,
    /// What it said so far, [`RUN_SAID_MAX`] bytes at most.
    why: Vec<u8>,
    /// Until when it is waited for.
    until: Instant,
    /// The command's process.
    process: u64,
    /// The screen session it is started in, and whether in the terminal.
    number: u64,
    terminal: bool,
    /// Its audit line, but for the process.
    line: String,
}

impl Starting {
    /// The pipe, to wait on.
    pub(super) fn said(&self) -> BorrowedFd<'_> {
        self.said.as_fd()
    }

    /// Until when it is waited for.
    pub(super) fn until(&self) -> Instant {
        self.until
    }

    /// Reads what `login --run` has said, without waiting: whether the command
    /// started, or why it did not. None while that is not known at `now`.
    fn heard(&mut self, now: Instant) -> Option<Result<(), String>> {
        let mut buffer = [0; RUN_SAID_MAX];
        let mut ended = false;
        while !ended && self.why.len() < RUN_SAID_MAX {
            match sysapi::fd::read(&self.said, &mut buffer) {
                Ok(0) => ended = true,
                Ok(n) => self.why.extend_from_slice(&buffer[..n]),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => ended = true,
            }
        }
        self.why.truncate(RUN_SAID_MAX);
        if !ended && self.why.len() < RUN_SAID_MAX && now < self.until {
            return None;
        }
        // It runs as the person, who may have it say anything.
        let why = String::from_utf8_lossy(&self.why);
        let why: String = why.chars().filter(|c| !c.is_control()).collect();
        Some(if why.is_empty() { Ok(()) } else { Err(why) })
    }
}

/// Has the command that is waited for longest wait no more, where
/// [`STARTING_MOST`] are waited for: it counts as started at the next look.
fn make_room(clients: &mut [Client], now: Instant) {
    let mut starting: Vec<&mut Starting> =
        clients.iter_mut().filter_map(|client| client.starting.as_mut()).collect();
    if starting.len() < STARTING_MOST {
        return;
    }
    if let Some(oldest) = starting.iter_mut().min_by_key(|starting| starting.until) {
        oldest.until = now;
    }
}

/// Answers those of `clients` whose command has started, or said why it does
/// not. One whose asker went away counts as started, and is written down.
fn answer_starts(clients: &mut [Client], screens: &mut Screens, now: Instant) {
    for client in clients {
        let Some(starting) = &mut client.starting else { continue };
        let heard = match starting.heard(now) {
            Some(heard) => heard,
            None if client.done => Ok(()),
            None => continue,
        };
        let answer = match heard {
            Ok(()) => {
                audit!("{}: process {}", starting.line, starting.process);
                if starting.terminal
                    && let Some(screen) = screens.by_number(starting.number)
                {
                    screen.terminals.push(starting.process);
                }
                let terminal = if starting.terminal { " terminal" } else { "" };
                Answer::Done(format!("{}{terminal}", starting.process))
            }
            Err(why) => failed(&why),
        };
        client.starting = None;
        client.answer(&answer, now, now);
    }
}

/// The refusal of a screen request from anyone but sessiond.
fn not_sessiond() -> Answer {
    failed("only sessiond, as the account session, asks for the screens")
}

pub(super) fn failed(words: &str) -> Answer {
    Answer::Refused(ScreenRefusal::Failed(words.into()).encode())
}

fn refused(refusal: &ScreenRefusal) -> Answer {
    Answer::Refused(refusal.encode())
}

/// The tiles for `people`, each with when they last signed in at the
/// screen, if they have, and their screen session, if they have one: the
/// one who signed in there last first, then the rest by name, and the
/// guest, numbered `guest`, last of all.
fn tiles(mut people: Vec<(&User, Option<i64>, Option<u64>)>, guest: Option<u32>) -> Vec<Tile> {
    let is_guest = |user: &User| guest == Some(user.uid);
    let last = people
        .iter()
        .filter(|(user, ..)| !is_guest(user))
        .filter_map(|&(user, at, _)| Some((at?, user.uid)))
        .max();
    people.sort_by(|a, b| {
        let first = |uid: u32| last.is_some_and(|(_, last)| last == uid);
        is_guest(a.0)
            .cmp(&is_guest(b.0))
            .then_with(|| first(b.0.uid).cmp(&first(a.0.uid)))
            .then_with(|| a.0.name.cmp(&b.0.name))
    });
    people
        .into_iter()
        .map(|(user, _, signed_in)| Tile {
            name: user.name.clone(),
            full_name: user.full_name.clone(),
            picture: super::pictures::has(user.uid),
            signed_in,
            guest: is_guest(user),
            open: false,
            key: false,
        })
        .collect()
}

/// When `uid` last signed in at the screen, from their sign-in records.
fn last_at_screen(uid: u32) -> Option<i64> {
    let records = signins::parse(&read_text(&signins::of(uid)).unwrap_or_default());
    records
        .iter()
        .filter(|record| matches!(&record.event, Event::In(seat) if seat.terminal == TERMINAL))
        .map(|record| record.time)
        .max()
}

/// A new ticket for a held sign-in.
fn ticket() -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; 32];
    SystemRandom::new().fill(&mut bytes).map_err(|_| String::from("no random bytes to be had"))?;
    Ok(bytes)
}

/// The folder of screen session `number`'s sockets.
fn folder(number: u64) -> String {
    format!("{}/{number}", signin::SCREENS)
}

/// The socket at which the window server of screen session `number` takes
/// the runners of apps, which authd alone connects to for them.
pub(super) fn runners_socket(number: u64) -> PathBuf {
    PathBuf::from(format!("{}{}", signin::wayland_display(number), display::apps::SUFFIX))
}

/// Makes screen session `number`'s folder, root's, mode 0755, and its
/// three listening sockets in it, mode 0600: what its keeper gets. Two are
/// `user`'s, for their programs. The runners' stays root's: a program that
/// connects there may pass for any app (ADR 0841), and authd connects for
/// each runner it started. The kernel keeps the lineage of each program
/// that connects to `actions-0` (ADR 1097), by which the service there
/// names its clients: from the start, as one may connect before the
/// service runs.
fn bind_sockets(number: u64, user: &User) -> io::Result<[OwnedFd; 3]> {
    let folder = folder(number);
    // The folder opens to all only once each socket has its owner and
    // its mode. The number is a process's, which no other has while the
    // machine runs, so no folder of it is there already.
    fs::DirBuilder::new().mode(0o700).create(&folder)?;
    let bind = |path: &Path, theirs: bool| -> io::Result<UnixListener> {
        let listener = UnixListener::bind(path)?;
        if theirs {
            std::os::unix::fs::chown(path, Some(user.uid), Some(user.gid))?;
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    };
    let sockets = [
        bind(Path::new(&signin::wayland_display(number)), true)?,
        bind(&runners_socket(number), false)?,
        bind(&Path::new(&folder).join("actions-0"), true)?,
    ];
    sysapi::lineage::keep(&sockets[2])?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;
    Ok(sockets.map(OwnedFd::from))
}

/// Removes screen session `number`'s folder.
fn remove_folder(number: u64) {
    if let Err(err) = fs::remove_dir_all(folder(number))
        && err.kind() != io::ErrorKind::NotFound
    {
        eprintln!("authd: cannot remove {}: {err}", folder(number));
    }
}

/// Signals every process of login session `number` with `signal`, through
/// the kernel (ADR 1139), whether or not they are below authd, as a
/// session's are not when authd took it back after starting again: how
/// many it reached. SIGKILL is sent until none is left that it has not
/// reached, as a process may make another as it ends.
///
/// # Errors
///
/// The kernel's refusal, or processes that made more as fast as they
/// ended, in words.
fn signal_login(number: u64, signal: libc::c_int) -> Result<u32, String> {
    let passes = if signal == libc::SIGKILL { super::END_PASSES } else { 1 };
    let mut sent = 0u32;
    for _ in 0..passes {
        // Signal numbers are positive.
        let now = signin::signal_login(number, signal.unsigned_abs()).map_err(|status| {
            format!(
                "the kernel did not signal login session {number}: {}",
                sys::status_name(status.0)
            )
        })?;
        sent = sent.saturating_add(now);
        if now == 0 || passes == 1 {
            return Ok(sent);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(format!("login session {number}'s processes made more as fast as {sent} of them ended"))
}

/// [`signal_login`] where nobody waits for the answer: a failure is logged.
fn signal_login_logged(number: u64, signal: libc::c_int) {
    if let Err(why) = signal_login(number, signal) {
        eprintln!("authd: {why}");
    }
}

/// Ends what is left of login session `number`, whose keeper ended and so
/// the session as `how`; `asked` is how authd had asked it to end before.
///
/// Once signed out, the programs are hung up a single time: many take the
/// first hangup as the word to save and end, and die of the next one in the
/// middle of that. After a fault or a forced end nothing draws them, and
/// they end at once.
fn end_rest(number: u64, how: Ended, asked: Option<Ended>) {
    if let Some(signal) = signal_for_rest(how, asked) {
        signal_login_logged(number, signal);
    }
}

/// The signal of [`end_rest`], or none for programs that end already.
fn signal_for_rest(how: Ended, asked: Option<Ended>) -> Option<libc::c_int> {
    match (how, asked) {
        (Ended::SignedOut, Some(Ended::SignedOut)) => None,
        (Ended::SignedOut, _) => Some(libc::SIGHUP),
        _ => Some(libc::SIGKILL),
    }
}

/// The person whose screen session `process`, a keeper the kernel still
/// has, is, by `processes`: one that is the first process of a `screen`
/// login session of its own number, in a screen domain, acting for a
/// person. Whether one of their processes in their own domain is in the
/// session too, as `login --screen` is once it was ready.
fn taken_back<'a>(
    files: &'a Files,
    number: u64,
    processes: &[proc::Process],
) -> Option<(&'a User, bool)> {
    let keeper = processes.iter().find(|p| p.number == number && !p.zombie())?;
    let user = files.users.entries().find(|user| user.uid == keeper.user && user.is_person())?;
    let screen_domain = format!("people/{}", people::screen_domain_name(user));
    if keeper.login != number
        || keeper.login_kind != Some(LoginKind::Screen)
        || keeper.domain_path != screen_domain
    {
        return None;
    }
    let own_domain = format!("people/{}", people::domain_name(user));
    let ready = processes.iter().any(|p| {
        p.login == number && p.user == user.uid && p.domain_path == own_domain && !p.zombie()
    });
    Some((user, ready))
}

impl Authd {
    /// `tiles`: the people who may be picked at the sign-in screen, as
    /// [`tiles`] orders them.
    pub(super) fn tiles(&mut self, files: &Files, peer: Peer) -> Answer {
        if !is_sessiond(files, peer) {
            return not_sessiond();
        }
        self.tidy_screens();
        let people: Vec<_> = files
            .users
            .entries()
            .filter(|user| user.is_person())
            .map(|user| {
                let signed_in = self.screens.of(user.uid).map(|screen| screen.number);
                (user, last_at_screen(user.uid), signed_in)
            })
            .collect();
        let guest = files.guest().map(|guest| guest.uid);
        let mut tiles = tiles(people, guest);
        // An empty hash is an empty password; a disabled one is marked.
        for tile in &mut tiles {
            tile.key = files.user(&tile.name).is_some_and(|user| self.signs_in_by_key(user.uid));
            tile.open = files.passwords.entries().any(|p| p.name == tile.name && p.hash.is_empty());
        }
        Answer::Done(Tile::encode_all(&tiles))
    }

    /// `screen-session`: opens `name`'s screen session with the holder and
    /// the link client `i` sent, if `password` is theirs, the account is a
    /// person's and they may sign in now.
    pub(super) fn screen_session(
        &mut self,
        i: usize,
        files: &Files,
        name: &str,
        password: &[u8],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        if !is_sessiond(files, peer) {
            return (not_sessiond(), now);
        }
        self.tidy_screens();
        if let Some(guest) = files.guest().filter(|guest| guest.name == name).cloned() {
            return (self.guest_screen_session(files, &guest, descriptors, peer), now);
        }
        let checked = self.check_proof_why(files, name, password, KeyUse::SignIn, peer, now);
        let proof = checked.as_ref().map_or(Proof::Password, |proof| *proof);
        if let Err((answer, at, why)) = checked {
            let refusal = match why {
                Checked::Wrong => {
                    // Recorded for lastb(1), and for the person whose
                    // account it was (ADR 0254).
                    let failed = Event::Failed {
                        name: shown(name),
                        terminal: TERMINAL.into(),
                        from: String::new(),
                    };
                    match files.user(name) {
                        Some(user) => record(&signins::of(user.uid), user.gid, 0o640, failed),
                        None => record(signins::UNKNOWN, 0, 0o600, failed),
                    }
                    self.wrong_refusal(name, peer, at, now)
                }
                Checked::Closed => ScreenRefusal::Closed(answer_words(&answer)),
                Checked::Failed => ScreenRefusal::Failed(answer_words(&answer)),
            };
            return (refused(&refusal), now);
        }
        let Some(user) = files.user(name).cloned() else {
            return (failed(&format!("there is no account {}", shown(name))), now);
        };
        // root and the system's accounts sign in at a text console, as
        // root's password is for elevate; said only to who knows it.
        if !user.is_person() {
            let why = format!("{} signs in at a text console, not at the screen", shown(name));
            return (refused(&ScreenRefusal::NotNow(why)), now);
        }
        if let Err(why) = managing::may_sign_in(&user, Where::Screen) {
            return (refused(&ScreenRefusal::NotNow(why)), now);
        }
        if let Err(refusal) = self.may_open(&user) {
            return (refused(&refusal), now);
        }
        if files.lifecycle.must_change(user.uid) {
            // The old password reseals the keyring, and only it changes itself.
            if proof == Proof::Key {
                let why = "Your password has to be changed first. Sign in with your password";
                return (refused(&ScreenRefusal::NotNow(why.into())), now);
            }
            return match ticket() {
                Ok(ticket) => {
                    let held = Held {
                        name: user.name.clone(),
                        password: password.to_vec(),
                        process: peer.process,
                        given: now,
                    };
                    self.screens.forget_held(now);
                    if self.screens.held.len() >= HELD_MAX {
                        self.screens.held.remove(0);
                    }
                    self.screens.held.push((ticket.clone(), held));
                    (refused(&ScreenRefusal::ChangePassword(ticket)), now)
                }
                Err(why) => (failed(&why), now),
            };
        }
        let password = proof.opens_keyring(password);
        let opened = self.open_screen(files, &user, password, descriptors, Vec::new(), peer);
        if matches!(opened, Answer::Done(_)) {
            self.notify_of_locked_keyring(&user, proof);
        }
        (opened, now)
    }

    /// `screen-new-password`: the new password of the person whose
    /// sign-in `ticket` held back. The password policy rules it as it
    /// rules `passwd`, the one the account has is refused, and the keyring
    /// is resealed under it; then the session opens. A refusal keeps the
    /// sign-in held, until its ticket is too old.
    pub(super) fn screen_new_password(
        &mut self,
        i: usize,
        files: &Files,
        ticket: &[u8],
        new: &[u8],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        if !is_sessiond(files, peer) {
            return (not_sessiond(), now);
        }
        self.screens.forget_held(now);
        let Some(index) = self
            .screens
            .held
            .iter()
            .position(|(kept, held)| kept == ticket && held.process == peer.process)
        else {
            return (failed("that sign-in is over: sign in again"), now);
        };
        let held = &self.screens.held[index].1;
        let Some(user) = files.user(&held.name).cloned() else {
            return (failed(&format!("there is no account {}", shown(&held.name))), now);
        };
        // What held at the first step may have changed in the minutes since.
        if files.disabled(&user.name) {
            return (refused(&ScreenRefusal::Closed(disabled_words(&user.name))), now);
        }
        if let Some(day) = files.ended(&user) {
            let why = lifecycle::ended_words(&shown(&user.name), day);
            return (refused(&ScreenRefusal::Closed(why)), now);
        }
        if let Err(why) = managing::may_sign_in(&user, Where::Screen) {
            return (refused(&ScreenRefusal::NotNow(why)), now);
        }
        if held.password == new {
            let why = "that is the password it has now: the new one is another";
            return (failed(why), now);
        }
        if let Some(why) = password_policy::refusal(&user.name, new) {
            return (failed(&why), now);
        }
        if let Err(refusal) = self.may_open(&user) {
            return (refused(&refusal), now);
        }
        if let Err(why) = password_changed(files, &user, new, true) {
            return (failed(&why), now);
        }
        audit!(
            "the password of {} was changed, as its next sign-in asked, at the screen",
            user.name
        );
        let (_, held) = self.screens.held.remove(index);
        if let Some(said) = self.reseal_keyring(&user, Some(&held.password), new) {
            eprintln!("authd: {said}");
        }
        drop(held);
        (self.open_screen(files, &user, new, descriptors, Vec::new(), peer), now)
    }

    /// Opens a guest session, `guest` being the guest's account, with the
    /// holder and the link in `descriptors`: no password is asked, and
    /// none is read. Not while the last guest session is being erased
    /// (SES-103), nor while one runs.
    fn guest_screen_session(
        &mut self,
        files: &Files,
        guest: &User,
        descriptors: Vec<OwnedFd>,
        peer: Peer,
    ) -> Answer {
        if let Some(why) = self.guest_held_back() {
            return refused(&ScreenRefusal::Busy(why));
        }
        if let Err(refusal) = self.may_open(guest) {
            return refused(&refusal);
        }
        self.open_screen(files, guest, &[], descriptors, Vec::new(), peer)
    }

    /// Why `user` may not have a new screen session now: they have one,
    /// or there are [`SCREENS_MAX`].
    fn may_open(&self, user: &User) -> Result<(), ScreenRefusal> {
        if self.screens.of(user.uid).is_some() {
            let why = format!("{} has a screen session: unlock it", user.name);
            return Err(ScreenRefusal::Busy(why));
        }
        if self.screens.open.len() >= SCREENS_MAX {
            let why = format!(
                "{SCREENS_MAX} people are signed in at the screen, as many as may be: one signs \
                 out first (SES-101)"
            );
            return Err(ScreenRefusal::Busy(why));
        }
        Ok(())
    }

    /// The refusal of a wrong password for `name` from `peer`, whose next
    /// try is checked at `next`.
    fn wrong_refusal(&self, name: &str, peer: Peer, next: Instant, now: Instant) -> ScreenRefusal {
        let tries = self.wrong.get(&(name.to_string(), peer.source())).map_or(1, |w| w.count);
        let wait = next.saturating_duration_since(now);
        ScreenRefusal::Wrong { wait_s: wait.as_secs() + u64::from(wait.subsec_nanos() > 0), tries }
    }

    /// Opens `user`'s screen session: their keyring, with `password`, the
    /// session's domain and sockets, and its keeper, with `descriptors`,
    /// the holder and the link. Answers `ok N`.
    fn open_screen(
        &mut self,
        files: &Files,
        user: &User,
        password: &[u8],
        descriptors: Vec<OwnedFd>,
        command: Vec<String>,
        peer: Peer,
    ) -> Answer {
        let Ok([holder, link]) = <[OwnedFd; 2]>::try_from(descriptors) else {
            return failed("a screen session comes with its display holder and its link");
        };
        let Some(names) = self.names else {
            return failed(
                "authd holds no names capability to start sessions with: its service file needs \
                 `names = true`",
            );
        };
        let domain = match People::screen_domain(user) {
            Ok(domain) => domain,
            Err(why) => return failed(&why),
        };
        let null = match fs::File::open("/devices/null") {
            Ok(null) => null,
            Err(err) => return failed(&format!("cannot open /devices/null: {err}")),
        };
        // Open before the session's programs run, which may need it.
        let is_guest = files.is_guest(user);
        if is_guest {
            self.open_guest_keyring(user);
        } else {
            self.open_keyring_at_sign_in(files, user, password);
        }
        self.open_for_session(user);
        runs::tell_home(user.uid);
        let groups = guest::other_groups(files, user);
        let keeper = Keeper {
            null: null.as_fd(),
            holder: holder.as_fd(),
            link: link.as_fd(),
            domain: domain.slot(0),
        };
        let mut bound = None;
        let started = signin::start_keeper(names, user, &groups, &keeper, |number| {
            bound = Some(number);
            bind_sockets(number, user).map_err(|err| format!("its sockets: {err}"))
        });
        // The domain lives while its processes run: authd needs it no more,
        // but for the guest's, which it stops as the session ends.
        let domain = is_guest.then_some(domain);
        let number = match started {
            Ok(number) => number,
            Err(why) => {
                if let Some(number) = bound {
                    remove_folder(number);
                }
                self.close_idle_keyrings();
                return failed(&why);
            }
        };
        audit!(
            "{} opened a screen session: {number}, its keeper process {number}, for process {} \
             (user {})",
            user.name,
            peer.process,
            peer.user
        );
        self.screens.open.push(Screen {
            number,
            uid: user.uid,
            name: user.name.clone(),
            ready: false,
            first: None,
            opened: console::unix_now(),
            child: true,
            ending: None,
            domain,
            command,
            terminals: Vec::new(),
            launched: Vec::new(),
        });
        Answer::Done(number.to_string())
    }

    /// `screen-ready`: screen session `number`'s window server is up and
    /// in front, so its person's first program starts, `login --screen`,
    /// in their own domain, joined to the session; and the sign-in is
    /// recorded. Once only.
    pub(super) fn screen_ready(
        &mut self,
        files: &Files,
        number: u64,
        terminal: bool,
        peer: Peer,
    ) -> Answer {
        if !is_sessiond(files, peer) {
            return not_sessiond();
        }
        let Some(screen) = self.screens.by_number(number) else {
            return failed(&format!("there is no screen session {number}"));
        };
        if screen.ready || screen.ending.is_some() {
            return failed(&format!("screen session {number} is ready already"));
        }
        let Some(user) = files.users.entries().find(|user| user.uid == screen.uid).cloned() else {
            return failed(&format!("the account of screen session {number} is gone"));
        };
        let Some(names) = self.names else {
            return failed("authd holds no names capability to start sessions with");
        };
        let null = match fs::File::open("/devices/null") {
            Ok(null) => null,
            Err(err) => return failed(&format!("cannot open /devices/null: {err}")),
        };
        let groups = guest::other_groups(files, &user);
        let domain = self.people.of(&user);
        let command = screen.command.clone();
        // The terminal is authd's to start, so that it is known for the
        // system's (ADR 1098).
        let terminal = terminal && command.is_empty();
        let starts = match &command[..] {
            [] if terminal => Starts::Nothing,
            [] => Starts::Theirs,
            command => Starts::Command(command),
        };
        let started =
            signin::start_screen(names, &user, &groups, number, null.as_fd(), domain, starts);
        let first = match started {
            Ok(first) => first,
            Err(why) => return failed(&why),
        };
        if let Some(screen) = self.screens.by_number(number) {
            (screen.ready, screen.first) = (true, Some(first));
        }
        note_first_sign_in();
        let process = first as i32;
        let seat = Seat {
            name: user.name.clone(),
            terminal: TERMINAL.into(),
            from: String::new(),
            session: process as u32,
            via: String::new(),
        };
        record(&signins::of(user.uid), user.gid, 0o640, Event::In(seat));
        audit!(
            "{} signed in at the screen: session {number}, first process {first}, for process {} \
             (user {})",
            user.name,
            peer.process,
            peer.user
        );
        self.sessions.insert(
            process,
            Session {
                name: user.name.clone(),
                terminal: TERMINAL.into(),
                from: String::new(),
                number: user.uid,
                group: user.gid,
                elevated: false,
                remote: false,
                recorded: true,
                job: None,
            },
        );
        if !terminal {
            return Answer::Done(String::new());
        }
        // A session with no terminal is one its person can still press
        // Ctrl+Alt+T in.
        match self.start_terminal(files, number, &user, &TerminalShows::Shell) {
            Ok(process) => Answer::Done(process.to_string()),
            Err(why) => {
                audit!("the terminal of screen session {number} did not start: {why}");
                Answer::Done(String::new())
            }
        }
    }

    /// `screen-unlock`: whether `password` is the person's of screen
    /// session `number`, who may be at the screen now.
    pub(super) fn screen_unlock(
        &mut self,
        files: &Files,
        number: u64,
        password: &[u8],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        if !is_sessiond(files, peer) {
            return (not_sessiond(), now);
        }
        let Some(screen) = self.screens.by_number(number) else {
            return (failed(&format!("there is no screen session {number}")), now);
        };
        let name = screen.name.clone();
        // The guest's lock is a curtain: it has no password to ask for.
        if files.guest().is_some_and(|guest| guest.uid == screen.uid) {
            audit!("the guest unlocked screen session {number}, for process {}", peer.process);
            return (Answer::Done(String::new()), now);
        }
        let checked = self.check_proof_why(files, &name, password, KeyUse::SignIn, peer, now);
        let proof = checked.as_ref().map_or(Proof::Password, |proof| *proof);
        if let Err((answer, at, why)) = checked {
            let refusal = match why {
                Checked::Wrong => self.wrong_refusal(&name, peer, at, now),
                Checked::Closed => ScreenRefusal::Closed(answer_words(&answer)),
                Checked::Failed => ScreenRefusal::Failed(answer_words(&answer)),
            };
            return (refused(&refusal), now);
        }
        if let Some(user) = files.user(&name) {
            if let Err(why) = managing::may_sign_in(user, Where::Screen) {
                return (refused(&ScreenRefusal::NotNow(why)), now);
            }
            // A session opened with no password, by itself at the boot or
            // by root's `session start`, has its keyring opened by its
            // first unlock; one already open stays as it is.
            self.open_keyring_at_sign_in(files, user, proof.opens_keyring(password));
            self.notify_of_locked_keyring(user, proof);
        }
        audit!("{name} unlocked screen session {number}, for process {}", peer.process);
        (Answer::Done(String::new()), now)
    }

    /// The person of screen session `number`, for a request that `peer`
    /// makes of it as it runs: sessiond's alone.
    pub(super) fn running_screen(
        &mut self,
        files: &Files,
        number: u64,
        peer: Peer,
    ) -> Result<User, Answer> {
        if !is_sessiond(files, peer) {
            return Err(not_sessiond());
        }
        self.person_of_screen(files, number)
    }

    /// The person of screen session `number`, in which `peer` has something
    /// started: sessiond, or a program of the system's that runs apart from
    /// the person's ([`People::apart`]). What such a one started itself would
    /// run beside it, and could signal it (ADR 1272).
    fn starting_screen(&mut self, files: &Files, number: u64, peer: Peer) -> Result<User, Answer> {
        if !is_sessiond(files, peer) && !self.runs_apart(files, number, peer) {
            return Err(not_sessiond());
        }
        self.person_of_screen(files, number)
    }

    /// Whether `peer` is of screen session `number` and runs in the domain of
    /// [`People::apart`] of its person, where nothing runs but what authd
    /// started there and the commands of the system's that it runs.
    fn runs_apart(&self, files: &Files, number: u64, peer: Peer) -> bool {
        let user = files.users.entries().find(|user| user.uid == peer.user);
        let its = proc::process(peer.process).map(|process| process.domain_path);
        self.screens.of_login(peer.login, peer.user) == Some(number)
            && user.zip(its.ok()).is_some_and(|(user, its)| {
                its == format!("people/{}", people::apart_domain_name(user))
            })
    }

    /// The person of screen session `number`, which runs.
    fn person_of_screen(&mut self, files: &Files, number: u64) -> Result<User, Answer> {
        let Some(screen) = self.screens.by_number(number) else {
            return Err(failed(&format!("there is no screen session {number}")));
        };
        if !screen.ready || screen.ending.is_some() {
            return Err(failed(&format!("screen session {number} is not running")));
        }
        let uid = screen.uid;
        let user = files.users.entries().find(|user| user.uid == uid).cloned();
        user.ok_or_else(|| failed(&format!("the account of screen session {number} is gone")))
    }

    /// `screen-terminal`: the person in screen session `number` pressed
    /// Ctrl+Alt+T, which its window server told sessiond: the terminal
    /// starts as their first program does, as them, in their own domain
    /// and joined to the session. The window server does not start it
    /// itself: what it starts runs in the screen domain, out of the
    /// person's limits and able to signal it (ADR 1120).
    pub(super) fn screen_terminal(
        &mut self,
        files: &Files,
        number: u64,
        shows: &TerminalShows,
        peer: Peer,
    ) -> Answer {
        let user = match self.running_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        match self.start_terminal(files, number, &user, shows) {
            Ok(process) => Answer::Done(process.to_string()),
            Err(why) => failed(&why),
        }
    }

    /// Starts the system's terminal in `user`'s screen session `number`:
    /// its process number.
    fn start_terminal(
        &mut self,
        files: &Files,
        number: u64,
        user: &User,
        shows: &TerminalShows,
    ) -> Result<u64, String> {
        let of = match shows {
            TerminalShows::LogOf(client) => Some(format!("--client={client}")),
            TerminalShows::Shell | TerminalShows::Log => None,
        };
        let runs = if *shows == TerminalShows::Shell { &[] } else { signin::ACTIONS_LOG };
        let command: Vec<&str> =
            [signin::TERMINAL].iter().chain(runs).copied().chain(of.as_deref()).collect();
        let command = (&*command, StartedFor::Person, None);
        let process = self.start_in_screen(files, number, user, command, Within::OwnDomain)?;
        audit!("{} started a terminal in screen session {number}: process {process}", user.name);
        Ok(process)
    }

    /// `screen-program`: the person in screen session `number` chose the
    /// launcher `name` of the system's own on the desktop, or its task
    /// `task`: its program starts as a terminal does. The file in the
    /// sealed image says what that is, so whoever asks chooses one of a few
    /// commands and gives none (ADR 1203). It starts in `folder`, if one was
    /// chosen that the person may enter, and else in their home. As the `administrator` it runs
    /// through elevate(8), which asks on the secure screen as for a command
    /// typed in a terminal. `activation` is the token by which its window
    /// comes in front, for one the person started.
    pub(super) fn screen_program(
        &mut self,
        files: &Files,
        number: u64,
        (name, task, folder): (&str, Option<&str>, Option<&str>),
        (whom, activation): (StartedFor, Option<&str>),
        peer: Peer,
    ) -> Answer {
        let user = match self.starting_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        if !folder.is_none_or(is_folder) {
            return failed("a program starts in an absolute path of at most 1024 bytes");
        }
        let launcher = launchers::system_launcher(Path::new(launchers::DIR), name);
        let command = launcher.and_then(|launcher| {
            let command = command_of(&launcher, task, whom == StartedFor::Administrator)?;
            Ok((command, runs_in(&launcher, whom, files.is_guest(&user), folder)))
        });
        let (command, within) = match command {
            Ok(command) => command,
            Err(why) => return failed(&why),
        };
        let command: Vec<&str> = command.iter().map(String::as_str).collect();
        match self.start_in_screen(files, number, &user, (&command, whom, activation), within) {
            Ok(process) => {
                let whose = match whom {
                    StartedFor::Person => "",
                    StartedFor::Administrator => " as the administrator",
                    StartedFor::Client => " for an AI client",
                };
                audit!(
                    "{} started the system's {name}{whose} in screen session {number}: process \
                     {process}",
                    user.name
                );
                if command[0] == signin::TERMINAL {
                    return Answer::Done(format!("{process} terminal"));
                }
                // With elevate it is no app that asks but the desktop, where
                // the person had the launcher run as an administrator.
                if whom != StartedFor::Administrator
                    && let Some(screen) = self.screens.by_number(number)
                {
                    screen.launched.push(process);
                }
                Answer::Done(process.to_string())
            }
            Err(why) => failed(&why),
        }
    }

    /// Starts `command`, a path of the system's and its arguments, for `whom`
    /// in `user`'s screen session `number`, where `within` says: its process
    /// number. By the token `activation`, if there is one, its window comes
    /// in front.
    pub(super) fn start_in_screen(
        &mut self,
        files: &Files,
        number: u64,
        user: &User,
        (command, whom, activation): (&[&str], StartedFor, Option<&str>),
        within: Within<'_>,
    ) -> Result<u64, String> {
        let names = self.names.ok_or("authd holds no names capability to start programs with")?;
        let null = fs::File::open("/devices/null")
            .map_err(|err| format!("cannot open /devices/null: {err}"))?;
        let groups = guest::other_groups(files, user);
        let (domain, folder) = match within {
            Within::Apart => (Some(self.people.apart(user)?), None),
            Within::Folder(folder) => (self.people.of(user), Some(folder)),
            Within::OwnDomain => (self.people.of(user), None),
        };
        let divides = within != Within::Apart;
        let folder = folder.unwrap_or(&user.home);
        let null = null.as_fd();
        let runs =
            signin::InScreen { number, null, domain, divides, command, whom, activation, folder };
        let process = signin::start_in_screen(names, user, &groups, &runs)?;
        if command.first() == Some(&signin::TERMINAL)
            && let Some(screen) = self.screens.by_number(number)
        {
            screen.terminals.push(process);
        }
        Ok(process)
    }

    /// `screen-run`: the person in screen session `number` chose a command of
    /// their own on the desktop, one of their launchers' or one they typed in
    /// its Run box: it starts as they would start it in a terminal of theirs,
    /// in no shell, in the system's terminal or as the administrator as `how`
    /// says. `login --run` finds the program and enters the folder as them,
    /// which may take a while: the answer to client `i` waits for that, by
    /// [`Authd::look_at_starts`], and the one returned here is given only when
    /// nothing was started.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn screen_run(
        &mut self,
        i: usize,
        files: &Files,
        number: u64,
        command: &Command,
        how: signin::Ran<'_>,
        peer: Peer,
        now: Instant,
    ) -> Answer {
        let user = match self.starting_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        if let Err(why) = command.check() {
            return failed(why);
        }
        match self.run_in_screen(files, number, &user, command, how) {
            Ok((process, said)) => {
                make_room(&mut self.clients, now);
                self.look_at_starts(now);
                self.clients[i].starting = Some(Starting {
                    said,
                    why: Vec::new(),
                    until: now + RUN_WAIT,
                    process,
                    number,
                    terminal: how.terminal,
                    line: ran_line(&user.name, command, how, number),
                });
                Answer::Done(String::new())
            }
            Err(why) => failed(&why),
        }
    }

    /// Answers those whose command has started, or said why it does not.
    pub(super) fn look_at_starts(&mut self, now: Instant) {
        answer_starts(&mut self.clients, &mut self.screens, now);
    }

    /// Starts `command`, one of `user`'s own, in their screen session
    /// `number`, in the terminal and as the administrator as `how` says: its
    /// process number, and the pipe on which `login --run` says why it does not
    /// start.
    fn run_in_screen(
        &mut self,
        files: &Files,
        number: u64,
        user: &User,
        command: &Command,
        how: signin::Ran<'_>,
    ) -> Result<(u64, OwnedFd), String> {
        let names = self.names.ok_or("authd holds no names capability to start programs with")?;
        let null = fs::File::open("/devices/null")
            .map_err(|err| format!("cannot open /devices/null: {err}"))?;
        let no_pipe = |err| format!("cannot make a pipe: {err}");
        let (said, says) = sysapi::fd::pipe().map_err(no_pipe)?;
        sysapi::fd::set_nonblocking(&said, true).map_err(no_pipe)?;
        let groups = guest::other_groups(files, user);
        let domain = self.people.of(user);
        let process = signin::run_in_screen(
            names,
            user,
            &groups,
            number,
            null.as_fd(),
            domain,
            (command, how),
            says.as_fd(),
        )?;
        // authd's own end closes as this returns: the pipe ends with the
        // program's.
        Ok((process, said))
    }

    /// `screen-start`: opens `name`'s screen session with no password, as
    /// root's `session start` and the boot's automatic sign-in ask
    /// sessiond to, which alone asks it. Every check of a sign-in but the
    /// password holds: a person's account, not the guest's, enabled, not
    /// ended, inside its hours and allowed at the screen, and not one to
    /// choose a new password, which is chosen at the sign-in screen. The
    /// automatic sign-in (`auto`) is refused an administrator's account,
    /// checked at each boot since an account may have become one since
    /// (SES-104). Its keyring stays closed until the person's password
    /// opens it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn screen_start(
        &mut self,
        i: usize,
        files: &Files,
        name: &str,
        auto: bool,
        command: &[String],
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        if !is_sessiond(files, peer) {
            return (not_sessiond(), now);
        }
        self.tidy_screens();
        let Some(user) = files.user(name).cloned() else {
            return (failed(&format!("there is no account {}", shown(name))), now);
        };
        let refusal = if !user.is_person() || files.is_guest(&user) {
            Some(ScreenRefusal::NotNow(format!(
                "{} is not a person's account that signs in at the screen",
                shown(name)
            )))
        } else if files.disabled(name) {
            Some(ScreenRefusal::Closed(disabled_words(name)))
        } else if let Some(day) = files.ended(&user) {
            Some(ScreenRefusal::Closed(lifecycle::ended_words(&shown(name), day)))
        } else if auto && accounts::is_admin(&user, &files.groups) {
            Some(ScreenRefusal::NotNow(format!(
                "{} is an administrator, whose session never opens by itself: an unattended \
                 machine would be root's to anyone who walks up (SES-104)",
                shown(name)
            )))
        } else if files.lifecycle.must_change(user.uid) {
            Some(ScreenRefusal::NotNow(format!(
                "{} chooses a new password at the sign-in screen first",
                shown(name)
            )))
        } else {
            managing::may_sign_in(&user, Where::Screen).err().map(ScreenRefusal::NotNow)
        };
        if let Some(refusal) = refusal {
            return (refused(&refusal), now);
        }
        if let Err(refusal) = self.may_open(&user) {
            return (refused(&refusal), now);
        }
        let how = if auto { "signs in automatically" } else { "starts without a password" };
        audit!(
            "a screen session for {} {how}, for process {} (user {})",
            user.name,
            peer.process,
            peer.user
        );
        (self.open_screen(files, &user, &[], descriptors, command.to_vec(), peer), now)
    }

    /// `ask-time-for`: the managed person `name`, at the time-up screen
    /// over their screen session, asks their managers for `minutes` more
    /// with their own password (ADR 1111): sessiond's to ask.
    pub(super) fn ask_time_for(
        &mut self,
        files: &Files,
        name: &str,
        password: &[u8],
        minutes: u32,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        if !is_sessiond(files, peer) {
            return (not_sessiond(), now);
        }
        let Some(user) = files.user(name).cloned() else {
            return (failed(&format!("there is no account {}", shown(name))), now);
        };
        if self.screens.of(user.uid).is_none() {
            return (failed(&format!("{} has no screen session", shown(name))), now);
        }
        let checked = self.check_password_why(files, name, password, peer.source(), peer, now);
        if let Err((answer, at, why)) = checked {
            let refusal = match why {
                Checked::Wrong => self.wrong_refusal(name, peer, at, now),
                Checked::Closed => ScreenRefusal::Closed(answer_words(&answer)),
                Checked::Failed => ScreenRefusal::Failed(answer_words(&answer)),
            };
            return (refused(&refusal), now);
        }
        // Asked as the person asks for themselves.
        let asker = Peer { process: peer.process, user: user.uid, login: 0 };
        self.family.look_again();
        (managing::ask_time(files, minutes, asker), now)
    }

    /// `end-screen-session`: hangs up the processes of screen session
    /// `number`, or kills them when `forced`: sessiond's to ask, or
    /// root's. Answered once the signals went; the session's end follows
    /// on the events connection when its keeper ended.
    pub(super) fn end_screen_session(
        &mut self,
        files: &Files,
        number: u64,
        forced: bool,
        peer: Peer,
    ) -> Answer {
        if !is_sessiond(files, peer) && !peer.is_root() {
            return failed("only sessiond or an administrator inside elevate ends screen sessions");
        }
        self.tidy_screens();
        let Some(screen) = self.screens.by_number(number) else {
            return failed(&format!("there is no screen session {number}"));
        };
        let how = if forced { Ended::Forced } else { Ended::SignedOut };
        let (was, name, child) = (screen.ending.replace(how), screen.name.clone(), screen.child);
        let signal = if forced { libc::SIGKILL } else { libc::SIGHUP };
        let sent = match signal_login(number, signal) {
            Ok(sent) => sent,
            Err(why) => {
                if let Some(screen) = self.screens.by_number(number) {
                    screen.ending = was;
                }
                return failed(&why);
            }
        };
        audit!(
            "screen session {number} of {name} {}: {sent} processes, for process {} (user {})",
            if forced { "was ended forced" } else { "signs out" },
            peer.process,
            peer.user
        );
        // Its end is heard when its keeper ends: as authd's child, or, for
        // one taken back, by looking.
        if !child {
            let now = Instant::now();
            self.screens.looking = Some((now + ENDING_LOOK, now + ENDING_LOOK_FOR));
        }
        Answer::Done(sent.to_string())
    }

    /// `screen-events`: client `i` is sessiond's connection for the
    /// sessions' events, in place of any it had.
    pub(super) fn screen_events(&mut self, i: usize, files: &Files, peer: Peer) -> Answer {
        if !is_sessiond(files, peer) {
            return not_sessiond();
        }
        for (j, client) in self.clients.iter_mut().enumerate() {
            if client.screen_events && j != i {
                client.done = true;
            }
        }
        self.clients[i].screen_events = true;
        // Guest sessions ended as authd started, before sessiond came: it
        // reads these after the answer.
        let now = Instant::now();
        for number in std::mem::take(&mut self.guest.ended_at_start) {
            let line = ScreenEvent::Ended { number, how: Ended::Forced }.encode();
            self.clients[i].tell(line.as_bytes(), now);
        }
        // And the sessions past their hours, which a sessiond that started
        // again shows the time-up screen over.
        let frozen: Vec<ScreenEvent> = self
            .times
            .frozen()
            .filter_map(|(uid, until)| {
                let number = self.screens.of(uid)?.number;
                let until = until.and_then(|at| u64::try_from(at).ok()).unwrap_or(0);
                Some(ScreenEvent::Frozen { number, until })
            })
            .collect();
        for event in frozen {
            self.clients[i].tell(event.encode().as_bytes(), now);
        }
        self.file_services.tell_again();
        Answer::Done(String::new())
    }

    /// `screen-sessions`: which of `numbers` authd keeps, taking back each
    /// that it lost track of as it started again. A session it has open
    /// stays, named or not, until its keeper ends. Answers those named that
    /// it keeps, each with the terminals it started there.
    pub(super) fn screen_sessions(&mut self, files: &Files, numbers: &[u64], peer: Peer) -> Answer {
        if !is_sessiond(files, peer) {
            return not_sessiond();
        }
        self.tidy_screens();
        let processes = proc::processes().unwrap_or_default();
        let boot = sessions::boot_seconds();
        for &number in numbers {
            if self.screens.open.iter().any(|screen| screen.number == number) {
                continue;
            }
            let Some((user, ready)) = taken_back(files, number, &processes) else { continue };
            // A guest's is ended and erased as authd starts, never kept.
            if self.screens.of(user.uid).is_some() || files.is_guest(user) {
                continue;
            }
            let started = processes.iter().find(|p| p.number == number).map_or(0, |p| p.started_ns);
            audit!("took back screen session {number} of {}", user.name);
            self.open_for_session(user);
            self.screens.open.push(Screen {
                number,
                uid: user.uid,
                name: user.name.clone(),
                ready,
                first: None,
                opened: boot + (started / 1_000_000_000) as i64,
                child: false,
                ending: None,
                domain: None,
                command: Vec::new(),
                terminals: Vec::new(),
                launched: Vec::new(),
            });
        }
        let kept: Vec<KeptScreen> = self
            .screens
            .open
            .iter()
            .filter(|screen| numbers.contains(&screen.number))
            .map(|screen| KeptScreen { number: screen.number, terminals: screen.terminals.clone() })
            .collect();
        // The folders of sessions no one keeps hold nothing anyone uses.
        if let Ok(entries) = fs::read_dir(signin::SCREENS) {
            for entry in entries.flatten() {
                let number = entry.file_name().to_str().and_then(|n| n.parse::<u64>().ok());
                if number.is_some_and(|n| !self.screens.open.iter().any(|s| s.number == n)) {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
        Answer::Done(KeptScreen::encode_all(&kept))
    }

    /// `session-of`: who login session `login` is (ADR 1121), for root and
    /// sessiond: its account, kind, terminal, start and, over SSH, the
    /// client's address.
    pub(super) fn session_of(&self, files: &Files, login: u64, peer: Peer) -> Answer {
        if !is_sessiond(files, peer) && !peer.is_root() {
            return Answer::Refused("only sessiond and root ask who a login session is".into());
        }
        if let Some(screen) = self.screens.open.iter().find(|screen| screen.number == login) {
            let report = LoginReport {
                account: screen.name.clone(),
                kind: "screen".into(),
                terminal: format!("{TERMINAL} {login}"),
                started: screen.opened,
                address: None,
            };
            return Answer::Done(report.encode());
        }
        let found = i32::try_from(login)
            .ok()
            .and_then(|process| self.sessions.get(&process))
            .filter(|session| !session.elevated)
            .zip(proc::process(login).ok().filter(|p| p.login == login && !p.zombie()));
        let Some((session, first)) = found else {
            return Answer::Refused(format!(
                "there is no login session {login} that authd started"
            ));
        };
        let report = LoginReport {
            account: session.name.clone(),
            kind: first.login_kind.map_or("unknown", LoginKind::name).to_string(),
            terminal: session.terminal.clone(),
            started: sessions::boot_seconds() + (first.started_ns / 1_000_000_000) as i64,
            address: session.remote.then(|| session.from.clone()).filter(|from| !from.is_empty()),
        };
        Answer::Done(report.encode())
    }

    /// Takes in the end of `process`, which ended as `ended`: a screen
    /// session's keeper, whose session ends with it, or its first program,
    /// whose end signs the session out. Whether it was one.
    pub(super) fn screen_process_ended(&mut self, process: i32, ended: ExitStatus) -> bool {
        let Ok(number) = u64::try_from(process) else { return false };
        if let Some(screen) = self.screens.open.iter().find(|s| s.number == number && s.child) {
            // A keeper that ends well ends as the person signed out, as the
            // menu's Sign out asks it to.
            let how = screen.ending.unwrap_or(if ended.success() {
                Ended::SignedOut
            } else {
                Ended::Keeper
            });
            end_rest(number, how, screen.ending);
            self.screen_gone(number, how);
            return true;
        }
        // A terminal of Ctrl+Alt+T ended, or what a launcher started.
        for screen in &mut self.screens.open {
            screen.terminals.retain(|&terminal| terminal != number);
            screen.launched.retain(|&program| program != number);
        }
        // Its first program ended: the person signed out.
        if let Some(screen) = self.screens.open.iter_mut().find(|s| s.first == Some(number)) {
            screen.first = None;
            if screen.ending.is_none() {
                screen.ending = Some(Ended::SignedOut);
                signal_login_logged(screen.number, libc::SIGHUP);
            }
        }
        false
    }

    /// Forgets screen session `number`, which ended as `how`: removes its
    /// folder and tells sessiond. A guest's is erased then, its domains
    /// stopped first.
    fn screen_gone(&mut self, number: u64, how: Ended) {
        let Some(index) = self.screens.open.iter().position(|s| s.number == number) else {
            return;
        };
        let screen = self.screens.open.remove(index);
        remove_folder(number);
        audit!("screen session {number} of {} ended: {}", screen.name, how.word());
        self.tell_screen_events(&ScreenEvent::Ended { number, how });
        self.close_idle_keyrings();
        if let Some(domain) = screen.domain {
            let mut domains = vec![domain];
            domains.extend(self.people.take(screen.uid));
            self.start_wipe(screen.uid, domains, &[]);
        }
    }

    /// Tells sessiond that person `uid`'s screen session, if they have
    /// one, is past their hours (ADR 1111), until `until` if their hours
    /// come again: it shows the time-up screen over it.
    pub(super) fn tell_frozen(&mut self, uid: u32, until: Option<i64>) {
        if let Some(number) = self.screens.of(uid).map(|screen| screen.number) {
            let until = until.and_then(|at| u64::try_from(at).ok()).unwrap_or(0);
            self.tell_screen_events(&ScreenEvent::Frozen { number, until });
        }
    }

    /// Tells sessiond that the programs of person `uid`'s screen session, if
    /// they have one, pause a moment from now.
    pub(super) fn tell_pausing(&mut self, uid: u32) {
        if let Some(number) = self.screens.of(uid).map(|screen| screen.number) {
            self.tell_screen_events(&ScreenEvent::Pausing { number });
        }
    }

    /// Tells sessiond that person `uid`'s screen session, if they have
    /// one, has time again.
    pub(super) fn tell_thawed(&mut self, uid: u32) {
        if let Some(number) = self.screens.of(uid).map(|screen| screen.number) {
            self.tell_screen_events(&ScreenEvent::Thawed { number });
        }
    }

    /// Tells `event` on sessiond's `screen-events` connection: whether
    /// there was one.
    pub(super) fn tell_screen_events(&mut self, event: &ScreenEvent) -> bool {
        let line = event.encode();
        let now = Instant::now();
        let mut told = false;
        for client in self.clients.iter_mut().filter(|c| c.screen_events && !c.done) {
            client.tell(line.as_bytes(), now);
            told = true;
        }
        told
    }

    /// Looks, when it is time, whether a session authd took back and asked
    /// to end has ended, until none is ending or it has looked for
    /// [`ENDING_LOOK_FOR`].
    pub(super) fn look_at_ending_screens(&mut self, now: Instant) {
        let Some((next, until)) = self.screens.looking else { return };
        if now < next {
            return;
        }
        self.tidy_screens();
        let ending = self.screens.open.iter().any(|s| !s.child && s.ending.is_some());
        self.screens.looking = (ending && now < until).then_some((now + ENDING_LOOK, until));
    }

    /// Forgets the sessions taken back whose keepers the kernel no longer
    /// has, ending what is left of them, and the held sign-ins too old to
    /// finish.
    fn tidy_screens(&mut self) {
        let gone: Vec<u64> = self
            .screens
            .open
            .iter()
            .filter(|screen| !screen.child)
            .filter(|screen| {
                proc::process(screen.number)
                    .map_or(true, |p| p.zombie() || p.login != screen.number)
            })
            .map(|screen| screen.number)
            .collect();
        for number in gone {
            let ending = self.screens.by_number(number).and_then(|s| s.ending);
            // authd hears no exit status of a keeper it did not start, which
            // may have ended as the person signed out: what is left is hung
            // up then, as at a sign-out.
            end_rest(number, ending.unwrap_or(Ended::SignedOut), ending);
            self.screen_gone(number, ending.unwrap_or(Ended::Keeper));
        }
        let now = Instant::now();
        self.screens.forget_held(now);
    }
}

/// The words of a refusal.
fn answer_words(answer: &Answer) -> String {
    match answer {
        Answer::Refused(why) | Answer::Done(why) => why.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_session_that_signs_out_is_hung_up_once() {
        // Its keeper ended by itself, as the menu's Sign out asks it to.
        assert_eq!(signal_for_rest(Ended::SignedOut, None), Some(libc::SIGHUP));
        assert_eq!(signal_for_rest(Ended::SignedOut, Some(Ended::SignedOut)), None);
        assert_eq!(signal_for_rest(Ended::Forced, Some(Ended::Forced)), Some(libc::SIGKILL));
        assert_eq!(signal_for_rest(Ended::Keeper, None), Some(libc::SIGKILL));
    }

    fn person(name: &str, uid: u32) -> User {
        User {
            name: name.into(),
            uid,
            gid: uid,
            full_name: format!("{name} full"),
            home: format!("/users/{name}"),
            shell: String::new(),
        }
    }

    #[test]
    fn a_launcher_s_program_runs_in_a_terminal_and_through_elevate_where_it_should() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let command = |name: &str, task, administrator| {
            let launcher = launchers::system_launcher(&folder, name).unwrap();
            command_of(&launcher, task, administrator).map(|command| command.join(" "))
        };
        let terminal = "/system/commands/terminal";
        let elevate = "/system/commands/elevate";
        let log = "/system/commands/log -f";
        assert_eq!(command("terminal", None, false).unwrap(), terminal);
        assert_eq!(command("terminal", None, true).unwrap(), format!("{elevate} {terminal}"));
        assert_eq!(command("logs", None, false).unwrap(), format!("{terminal} {log}"));
        assert_eq!(command("logs", None, true).unwrap(), format!("{terminal} {elevate} {log}"));
        assert_eq!(command("logs", Some("week"), false).unwrap_err(), "logs has no task week");
    }

    #[test]
    fn a_program_runs_apart_only_if_its_launcher_lets_it_ask_for_an_administrators_work() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let within = |name: &str, whom, is_guest| {
            let launcher = launchers::system_launcher(&folder, name).unwrap();
            runs_in(&launcher, whom, is_guest, None)
        };
        for whom in [StartedFor::Person, StartedFor::Client] {
            assert_eq!(within("settings", whom, false), Within::Apart);
            // What the person's own programs are started from.
            assert_eq!(within("atlas", whom, false), Within::OwnDomain);
            assert_eq!(within("terminal", whom, false), Within::OwnDomain);
        }
        // elevate(8) is what runs then, and the guest administers nothing.
        assert_eq!(within("settings", StartedFor::Administrator, false), Within::OwnDomain);
        assert_eq!(within("settings", StartedFor::Person, true), Within::OwnDomain);
        for system in launchers::system(&folder).0.iter().filter(|l| !l.administrator.is_empty()) {
            assert!(!system.launcher.terminal, "{}", system.launcher.id);
        }
        let atlas = launchers::system_launcher(&folder, "atlas").unwrap();
        let there = runs_in(&atlas, StartedFor::Person, false, Some("/data"));
        assert_eq!(there, Within::Folder("/data"));
    }

    #[test]
    fn the_audit_line_of_a_command_names_its_program_and_not_its_arguments() {
        let command = |words: &[&str]| Command {
            folder: "/users/ana/secret".into(),
            words: words.iter().map(|&word| word.into()).collect(),
        };
        let line = |words: &[&str], how| ran_line("ana", &command(words), how, 40);
        let as_administrator =
            signin::Ran { terminal: true, administrator: true, activation: None };
        assert_eq!(
            line(&["copy", "--password=pw"], signin::Ran::default()),
            "ana ran copy in screen session 40"
        );
        assert_eq!(
            line(&["/x/a\nb", "pw"], as_administrator),
            "ana ran /x/a?b in a terminal as the administrator in screen session 40"
        );
    }

    /// A command asked for at `asked`, and the end that its starter says on.
    fn starting(asked: Instant) -> (Starting, fs::File) {
        let (said, says) = sysapi::fd::pipe().unwrap();
        sysapi::fd::set_nonblocking(&said, true).unwrap();
        let starting = Starting {
            said,
            why: Vec::new(),
            until: asked + RUN_WAIT,
            process: 50,
            number: 40,
            terminal: true,
            line: "ana ran copy in screen session 40".into(),
        };
        (starting, says.into())
    }

    #[test]
    fn a_command_that_does_not_start_is_refused_with_what_its_starter_said() {
        let now = Instant::now();
        let why = |said: &[u8]| {
            let (mut starting, mut says) = starting(now);
            says.write_all(said).unwrap();
            drop(says);
            starting.heard(now).unwrap()
        };
        // The pipe that ends with nothing said is a command that started.
        assert_eq!(why(b""), Ok(()));
        assert_eq!(why(b"There is no program x.\n").unwrap_err(), "There is no program x.");
        assert_eq!(why(&[b'a'; 4000]).unwrap_err().len(), RUN_SAID_MAX);
    }

    #[test]
    fn a_commands_starter_is_heard_as_late_as_it_speaks_up_to_a_bound() {
        let now = Instant::now();
        let (mut slow, mut says) = starting(now);
        assert_eq!(slow.heard(now), None);
        // Slower than a busy computer is, and in two pieces.
        let later = now + RUN_WAIT / 2;
        says.write_all(b"There is no ").unwrap();
        assert_eq!(slow.heard(later), None);
        says.write_all(b"program x.").unwrap();
        drop(says);
        assert_eq!(slow.heard(later).unwrap().unwrap_err(), "There is no program x.");
        // One that says nothing in time counts as started.
        let (mut silent, _says) = starting(now);
        assert_eq!(silent.heard(now + RUN_WAIT), Some(Ok(())));
    }

    #[test]
    fn commands_that_start_keep_nobody_else_waiting_and_the_oldest_gives_way() {
        let now = Instant::now();
        let mut screens = Screens::default();
        // The first was asked for first.
        let asked = |i: usize| now + Duration::from_millis(i as u64);
        let (mut clients, mut says): (Vec<Client>, Vec<_>) = (0..STARTING_MOST)
            .map(|i| {
                let (stream, _other) = std::os::unix::net::UnixStream::pair().unwrap();
                let peer = Peer { process: 7, user: 300, login: 0 };
                let mut client = Client::new(stream, peer, now);
                assert!(client.is_one_at_once());
                let (starting, says) = starting(asked(i));
                client.starting = Some(starting);
                (client, Some(says))
            })
            .unzip();
        let answers = |clients: &[Client]| -> Vec<Option<String>> {
            let text = |(bytes, _): &(Vec<u8>, Instant)| String::from_utf8(bytes.clone()).unwrap();
            clients.iter().map(|client| client.answer.as_ref().map(text)).collect()
        };
        answer_starts(&mut clients, &mut screens, now);
        assert!(answers(&clients).iter().all(Option::is_none));
        // sessiond's own four at once are left for an unlock.
        assert!(clients.iter().all(|client| !client.is_one_at_once()));

        // With one more to come the first counts as started, and only it.
        make_room(&mut clients, now);
        answer_starts(&mut clients, &mut screens, now);
        let given = answers(&clients);
        let done = Answer::Done("50 terminal".into()).encode();
        assert_eq!(given[0].as_deref(), Some(&*done));
        assert!(given[1..].iter().all(Option::is_none));
        // There is room then.
        make_room(&mut clients, now);
        answer_starts(&mut clients, &mut screens, now);
        assert!(answers(&clients)[1..].iter().all(Option::is_none));

        // One that fails is told why, while the others wait on.
        says[3].take().unwrap().write_all(b"There is no program x.").unwrap();
        answer_starts(&mut clients, &mut screens, now);
        let given = answers(&clients);
        let refused = failed("There is no program x.").encode();
        assert_eq!(given[3].as_deref(), Some(&*refused));
        assert_eq!(given.iter().flatten().count(), 2);
    }

    #[test]
    fn sessiond_alone_may_ask_for_a_command_to_run() {
        let users = "root:x:0:0::/:/bin/sh\nsession:x:300:300::/:/bin/sh\n\
                     alice:x:1000:1000::/users/alice:/bin/sh\n";
        let files = Files {
            users: accounts::users(users),
            groups: accounts::groups(""),
            passwords: accounts::passwords(""),
            sharing: accounts::passwords(""),
            lifecycle: lifecycle::Lifecycle::default(),
        };
        let by = |user| is_sessiond(&files, Peer { process: 7, user, login: 0 });
        assert!(by(300));
        assert!(!by(0) && !by(1000));
    }

    const NOTHING_BEGUN: Begun<'static> = Begun { first: None, terminals: &[], launched: &[] };

    #[test]
    fn a_prompt_names_only_a_program_the_session_started_as_the_app() {
        // elevate 40, in a shell 30, in the terminal 20, which login 10,
        // the session's first program, started; authd 2 is outside, and
        // started the terminal 60 for Ctrl+Alt+T, atlas 80 for a launcher of
        // the system's and 85, a program of the person's own that is named
        // as they like. The orphan 70, which named itself, was left to
        // process 1 by what started it.
        let tree = |at: u64| -> Option<(String, u64, u64)> {
            let (name, parent, login) = match at {
                40 => ("elevate", 30, 10),
                30 => ("sh", 20, 10),
                20 => ("terminal", 10, 10),
                10 => ("login", 2, 10),
                2 => ("authd", 1, 0),
                50 => ("odd", 50, 10),
                61 => ("elevate", 60, 10),
                60 => ("terminal", 2, 10),
                81 => ("elevate", 80, 10),
                80 => ("atlas", 2, 10),
                86 => ("elevate", 85, 10),
                85 => ("Software Update", 2, 10),
                90 => ("elevate", 2, 10),
                71 => ("elevate", 70, 10),
                70 => ("Software Update", 1, 10),
                _ => return None,
            };
            Some((name.into(), parent, login))
        };
        let named = |asker: &str, app: &str| {
            let (asker, app) = (asker.to_string(), app.to_string());
            Behind { asker, app, bundle: String::new() }
        };
        let none = |_| None;
        let begun = Begun { first: Some(10), terminals: &[60], launched: &[80] };
        let asker = |process, number| asker_in(process, number, begun, tree, none);
        assert_eq!(asker(40, 10), named("elevate", "terminal"));
        assert_eq!(asker(20, 10), named("terminal", "terminal"));
        assert_eq!(asker(61, 10), named("elevate", "terminal"));
        assert_eq!(asker(81, 10), named("elevate", "atlas"));
        // What neither the session's first program nor a launcher of the
        // system's started is no app.
        assert_eq!(asker(86, 10), named("elevate", ""));
        assert_eq!(asker(90, 10), named("elevate", ""));
        assert_eq!(asker(71, 10), named("elevate", ""));
        assert_eq!(asker(10, 10), named("login", ""));
        assert_eq!(asker(50, 10), named("odd", ""));
        // Not of the session, or gone: nothing to name.
        assert_eq!(asker(40, 11), named("", ""));
        assert_eq!(asker(99, 10), named("", ""));
        // After authd started again: it knows of nothing that it started.
        assert_eq!(asker_in(40, 10, NOTHING_BEGUN, tree, none), named("elevate", ""));
        assert_eq!(asker_in(81, 10, NOTHING_BEGUN, tree, none), named("elevate", ""));
    }

    #[test]
    fn a_prompt_names_the_bundle_of_the_nearest_runner_in_the_session() {
        // elevate 40, started by the app 30, which its runner 20 runs, which
        // authd 2 started. 25 is a runner too, of another session, where the
        // program 41 of this one was left after it.
        let tree = |at: u64| -> Option<(String, u64, u64)> {
            let (name, parent, login) = match at {
                40 => ("elevate", 30, 10),
                30 => ("disks", 20, 10),
                20 => ("bundle", 2, 10),
                41 => ("elevate", 25, 10),
                25 => ("bundle", 2, 11),
                _ => return None,
            };
            Some((name.into(), parent, login))
        };
        let bundle = |process, noted: &[(u64, &str)]| {
            let ran = |at| noted.iter().find(|(of, _)| *of == at).map(|(_, id)| (*id).to_owned());
            asker_in(process, 10, NOTHING_BEGUN, tree, ran).bundle
        };
        assert_eq!(bundle(40, &[(20, "org.dukovo.disks")]), "org.dukovo.disks");
        assert_eq!(bundle(20, &[(20, "org.dukovo.disks")]), "org.dukovo.disks");
        // The nearest, where one app runs another.
        let both = [(30, "org.dukovo.repair"), (20, "org.dukovo.disks")];
        assert_eq!(bundle(40, &both), "org.dukovo.repair");
        assert_eq!(bundle(40, &[]), "");
        assert_eq!(bundle(41, &[(25, "org.dukovo.disks")]), "");
        // The walk goes on past the terminal the session started.
        let ran = |at| (at == 20).then(|| "org.dukovo.terminal".to_owned());
        let begun = Begun { terminals: &[30], ..NOTHING_BEGUN };
        let behind = asker_in(40, 10, begun, tree, ran);
        assert_eq!((behind.app.as_str(), behind.bundle.as_str()), ("disks", "org.dukovo.terminal"));
    }

    #[test]
    fn a_screen_session_asks_only_its_own_person() {
        let mut screens = Screens::default();
        screens.open.push(Screen {
            number: 10,
            uid: 1000,
            name: "ana".into(),
            ready: true,
            first: None,
            opened: 0,
            child: false,
            ending: None,
            domain: None,
            command: Vec::new(),
            terminals: Vec::new(),
            launched: Vec::new(),
        });
        assert_eq!(screens.of_login(10, 1000), Some(10));
        assert_eq!(screens.of_login(10, 1001), None);
        assert_eq!(screens.of_login(11, 1000), None);
        assert_eq!(screens.of_login(0, 1000), None);
    }

    #[test]
    fn the_last_at_the_screen_comes_first_then_everyone_by_name() {
        let (ana, bo, cy) = (person("ana", 1000), person("bo", 1001), person("cy", 1002));
        let tiles =
            tiles(vec![(&ana, Some(10), None), (&bo, None, None), (&cy, Some(20), Some(7))], None);
        let names: Vec<_> = tiles.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["cy", "ana", "bo"]);
        assert_eq!(tiles[0].signed_in, Some(7));
        assert_eq!(tiles[1].full_name, "ana full");
    }

    #[test]
    fn with_no_one_at_the_screen_yet_the_tiles_go_by_name() {
        let (ana, bo) = (person("ana", 1000), person("bo", 1001));
        let tiles = tiles(vec![(&bo, None, None), (&ana, None, None)], None);
        let names: Vec<_> = tiles.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["ana", "bo"]);
    }

    #[test]
    fn a_tile_tells_nothing_of_how_the_account_stands() {
        // A disabled, ended or managed account is a tile as any other:
        // nothing of the account but its names and its session goes in.
        let ana = person("ana", 1000);
        let tile = &tiles(vec![(&ana, None, None)], None)[0];
        assert_eq!(tile.encode(), "ana:ana full:");
    }

    #[test]
    fn the_guests_tile_comes_last_and_says_so() {
        let (ana, bo) = (person("ana", 1000), person("bo", 1001));
        let mut guest = person("guest", 59_001);
        guest.full_name = "Guest".into();
        // Even signed in at the screen last, and running.
        let people = vec![(&guest, Some(30), Some(412)), (&bo, None, None), (&ana, Some(10), None)];
        let tiles = tiles(people, Some(59_001));
        let names: Vec<_> = tiles.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["ana", "bo", "guest"]);
        assert_eq!(tiles[2].encode(), "guest:Guest:signed-in=412 guest");
        assert!(!tiles[0].guest && !tiles[1].guest);
    }
}
