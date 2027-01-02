// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's session as the programs hear of it
//! (`dukovo_session_v1`, version 2 of `dukovo-session-v1.xml`).
//!
//! A program makes a session object with `get_session` and is sent the
//! session's state at once and on each change: whether it is locked and
//! whether this desktop is in front. Through it the program hears of
//! three more things, each of which windowd decides by what it knows
//! itself and never by what a program says.
//!
//! **Signing out.** sessiond says `sign-out`. Each session object is
//! sent `signing_out`, and each toplevel of a program that has none
//! is sent xdg-shell's `close`. The programs close their windows and
//! say `unsaved` for each that holds the sign-out and then `done`.
//! The sign-out waits until every object said `done` and no toplevel
//! is left but those that hold it and the others of their programs,
//! which may stay open until the person chose, at most
//! [`SIGN_OUT_WAIT_NS`]. With no toplevel left windowd says `sign-out
//! ready`; otherwise the person is shown the sign-out sheet
//! ([`crate::sign_out`]) and chooses. Nothing holds a forced
//! sign-out, and no sheet shows for it: windowd says `sign-out ready`
//! once every object said `done` and no window of a program that has
//! none is left, or when the time is over.
//!
//! **A newer version.** sessiond says `updated` with a bundle's ID, and
//! the session objects of the programs that the runner of an app named
//! as that bundle's are sent it (ADR 0841).
//!
//! **Confirming the person.** `verify_person` asks sessiond to show its
//! password prompt, and is answered `unavailable` at once unless the
//! asking window has the keyboard and a real key or button press
//! reached its program in the last [`INPUT_WITHIN_NS`]. The record of
//! real input is [`Sessions::input`], which the desktop calls where it
//! gives a key press or a button press to a program, never from
//! anything a program sent. So no program, script or synthetic input
//! can raise the prompt.
//!
//! What this module says to sessiond waits in [`Sessions::take_says`].
//! Where a program's request is not answered as it should be, look for
//! `desktop:` in windowd's log. The tests are at the end of the file
//! and in `tests/session.rs`.

use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::Arc;

use display::screen_link::{
    APP_MAX, Behind, Launches, Opens, Says, Verdict, WITHIN_MOST_MS, WORDS_MAX, is_id,
};
use manifest::bundle::name_by_id;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use window_protocols::session::object as session;
use window_protocols::shell::How;

use crate::clients::{Kind, Peer};
use crate::shell::Shell;
use crate::shell_protocol::launch::Start;

/// How long a sign-out that nothing forces waits for the programs to
/// say they are done and to close their windows, in nanoseconds.
pub const SIGN_OUT_WAIT_NS: u64 = 5_000_000_000;

/// How long ago at the most a real key or button press reached a
/// program for it to ask to confirm the person, in nanoseconds.
pub const INPUT_WITHIN_NS: u64 = 2_000_000_000;

/// How long after the person canceled a program's request that
/// program is answered `canceled` at once, in nanoseconds.
pub const CANCELED_FOR_NS: u64 = 10_000_000_000;

/// What a program that asks to confirm the person is told when no
/// sign-in screen is there to do it on.
const NO_SCREEN: &str = "The session has no sign-in screen to confirm on.";

/// What the program of a window is called when nothing else says.
const A_PROGRAM: &str = "A program";

/// A session object of a program.
#[derive(Debug)]
struct Object {
    id: ObjectId,
    client: ClientId,
    /// What the program is to the desktop, as the connection says.
    kind: Kind,
    /// The serial of the last sign-out the program said `done` for.
    done: u32,
}

/// A sign-out that runs.
#[derive(Debug)]
struct Signing {
    serial: u32,
    forced: bool,
    /// When it stops waiting for the programs, on the monotonic clock.
    until: u64,
    /// The windows that hold it, with the session object that said so.
    held: Vec<(ObjectId, WlSurface)>,
    /// Whether it was decided: windowd said `ready`, or the sheet shows.
    decided: bool,
}

/// A request to confirm the person that sessiond has not answered.
#[derive(Debug)]
struct Asking {
    /// windowd's own number for it, which sessiond knows it by.
    number: u32,
    object: ObjectId,
    client: ClientId,
    /// The program's number for it.
    id: u32,
}

/// A toplevel that is open, as the sign-out looks at it.
#[derive(Debug, Clone)]
pub struct Open {
    /// Its surface.
    pub surface: WlSurface,
    /// Its program.
    pub client: ClientId,
    /// The name windowd has for the program.
    pub app: String,
    /// The window's title.
    pub title: String,
}

/// A window the sign-out sheet lists.
#[derive(Debug, Clone)]
pub struct Listed {
    /// Its surface.
    pub surface: WlSurface,
    /// The name windowd has for its program.
    pub app: String,
    /// The window's title.
    pub title: String,
}

/// What a sign-out comes to once the programs have had their say.
#[derive(Debug)]
pub enum Step {
    /// Nothing holds it: windowd said `sign-out ready`.
    Ready,
    /// The person is to choose, with these windows listed: those that
    /// hold the sign-out first, then the toplevels still open.
    Sheet(Vec<Listed>),
}

/// What a program asked to confirm the person with.
#[derive(Debug)]
pub struct Verify<'a> {
    /// The program's number for the request.
    pub id: u32,
    /// Why, in the program's words.
    pub reason: &'a str,
    /// How long a yes may be kept, in milliseconds, as the program
    /// asked.
    pub within_ms: u32,
}

/// What windowd finds true of the window that a request to confirm the
/// person names.
#[derive(Debug, Clone, Copy)]
pub struct Standing {
    /// Whether the surface is a toplevel of the asking program.
    pub own_toplevel: bool,
    /// Whether that toplevel has the keyboard.
    pub focused: bool,
}

/// What windowd calls the program that asks, never what it says.
#[derive(Debug, Clone)]
pub struct Names {
    /// The bundle's ID, if the program is an app's.
    pub bundle: Option<String>,
    /// The app's name, or the program's file name.
    pub app: String,
}

/// The session objects, and what the programs and sessiond have asked
/// through them.
#[derive(Debug)]
pub struct Sessions {
    display: DisplayHandle,
    objects: Vec<Object>,
    locked: bool,
    front: bool,
    /// Whether a sessiond is there to answer a request to confirm the
    /// person: a console's desktop has none.
    linked: bool,
    /// The serial of the last sign-out begun.
    serial: u32,
    signing: Option<Signing>,
    /// Whether the session is on its way out: from sessiond's word of a
    /// sign-out until it is canceled. It outlasts `signing`, which ends as
    /// the person signs out all the same.
    leaves: bool,
    asking: Option<Asking>,
    /// The last number given to a request to sessiond.
    numbered: u32,
    /// What sessiond is to be told, oldest first.
    says: Vec<Says>,
    /// The files that go with the `run` lines of those, by their numbers.
    commands: Vec<(u32, OwnedFd)>,
    /// When a real key or button press last reached each program that
    /// had one, on the monotonic clock.
    typed: Vec<(ClientId, u64)>,
    /// Until when each program whose request the person canceled is
    /// answered `canceled` at once.
    canceled: Vec<(ClientId, u64)>,
}

/// An argument that is a number.
fn number(of: u32) -> Argument<ObjectId, RawFd> {
    Argument::Uint(of)
}

/// An argument that is `text`, which has no NUL.
fn text(of: &str) -> Argument<ObjectId, RawFd> {
    let cleaned = of.replace('\0', " ");
    Argument::Str(Some(Box::new(CString::new(cleaned).unwrap_or_default())))
}

impl Sessions {
    /// No session object, for a desktop that serves on `display`.
    pub fn new(display: &DisplayHandle) -> Sessions {
        Sessions {
            display: display.clone(),
            objects: Vec::new(),
            locked: false,
            front: false,
            linked: false,
            serial: 0,
            signing: None,
            leaves: false,
            asking: None,
            numbered: 0,
            says: Vec::new(),
            commands: Vec::new(),
            typed: Vec::new(),
            canceled: Vec::new(),
        }
    }

    /// Sends `event` of `opcode` with `args` from `object`.
    fn send(&self, object: &ObjectId, opcode: u16, args: Vec<Argument<ObjectId, RawFd>>) {
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        // An object whose program is gone hears nothing.
        let _ = self.display.backend_handle().send_event(event);
    }

    /// Sends `event` of `opcode` with `args` from each session object.
    fn send_all(&self, opcode: u16, args: &[Argument<ObjectId, RawFd>]) {
        for object in &self.objects {
            self.send(&object.id, opcode, args.to_vec());
        }
    }

    /// A program made the session object `id`, as `kind` of the
    /// connection `client`. It is told the state at once.
    pub fn bind(&mut self, id: ObjectId, client: ClientId, kind: Kind) {
        let args = vec![number(u32::from(self.locked)), number(u32::from(self.front))];
        self.send(&id, session::STATE, args);
        self.objects.push(Object { id, client, kind, done: 0 });
    }

    /// The session object `id` is gone, or its program is: what it
    /// held back or asked for is dropped.
    pub fn drop_object(&mut self, id: &ObjectId) {
        self.objects.retain(|object| object.id != *id);
        if let Some(signing) = &mut self.signing {
            signing.held.retain(|(owner, _)| owner != id);
        }
        if self.asking.as_ref().is_some_and(|asking| asking.object == *id) {
            self.asking = None;
        }
    }

    fn tell_state(&self) {
        let args = [number(u32::from(self.locked)), number(u32::from(self.front))];
        self.send_all(session::STATE, &args);
    }

    /// The session is locked or not, as sessiond says. A sign-out that
    /// nothing forces ends with the lock, as if canceled, and sessiond
    /// is told so: nobody who stands there may choose for a person who
    /// is away.
    pub fn set_locked(&mut self, locked: bool) {
        if std::mem::replace(&mut self.locked, locked) != locked {
            self.tell_state();
        }
        if locked && self.signing.as_ref().is_some_and(|signing| !signing.forced) {
            self.end_sign_out();
        }
    }

    /// The desktop is in front on the screens, or not.
    pub fn set_front(&mut self, front: bool) {
        if std::mem::replace(&mut self.front, front) != front {
            self.tell_state();
        }
    }

    /// There is a sessiond to confirm the person on, or not. A request
    /// that waits for it is answered `unavailable` when it is gone.
    pub fn set_linked(&mut self, linked: bool) {
        if std::mem::replace(&mut self.linked, linked) && !linked {
            let reason = "The session lost its sign-in screen.";
            if let Some(asking) = self.asking.take() {
                self.answer(&asking.object, asking.id, session::UNAVAILABLE, reason);
            }
        }
    }

    /// The next number for a request to sessiond, which is never 0.
    fn next_number(&mut self) -> u32 {
        self.numbered = self.numbered.wrapping_add(1).max(1);
        self.numbered
    }

    /// Has the app of the bundle `id` started, to open as `opens` says (ADR
    /// 1098). Returns the number sessiond answers
    /// with, or nothing if `id` can be no bundle's.
    pub fn start_app(&mut self, id: &str, opens: Opens) -> Option<u32> {
        is_id(id).then(|| {
            let serial = self.next_number();
            self.says.push(Says::App { serial, id: id.to_owned(), opens });
            serial
        })
    }

    /// Has the system's own launcher `launcher` started for an AI client's
    /// call, `how` its window opens. Returns the number sessiond answers
    /// with.
    pub fn launch_for_client(&mut self, launcher: &str, how: Launches) -> u32 {
        let (serial, launcher) = (self.next_number(), launcher.to_owned());
        let (task, folder, activation) = (None, None, None);
        self.says.push(Says::Launch { serial, launcher, task, folder, how, activation });
        serial
    }

    /// Has the system's Terminal started for a place of an app's window.
    /// Returns the number sessiond answers with.
    pub fn launch_in_pane(&mut self) -> u32 {
        self.launch_for_client("terminal-pane", Launches::Behind)
    }

    /// Has what desktopd asked for with `start` started. Returns the number
    /// sessiond answers with.
    pub fn launch(&mut self, start: &Start) -> u32 {
        let how = match start.how {
            How::Administrator => Launches::Administrator,
            How::Person | How::Quiet if start.terminal => Launches::InTerminal,
            How::Person | How::Quiet if start.by_person => Launches::InFront,
            How::Person | How::Quiet => Launches::Behind,
        };
        let serial = self.next_number();
        let Start { launcher, task, folder, activation, .. } = start.clone();
        self.says.push(Says::Launch { serial, launcher, task, folder, how, activation });
        serial
    }

    /// Has the command of the person's own that the sealed file `command`
    /// holds started as `start` says. Returns the number sessiond answers
    /// with.
    pub fn run(&mut self, start: &Start, command: OwnedFd) -> u32 {
        let serial = self.next_number();
        let administrator = start.how == How::Administrator;
        let launcher = Some(start.launcher.clone()).filter(|launcher| !launcher.is_empty());
        let (terminal, activation) = (start.terminal, start.activation.clone());
        self.says.push(Says::Run { serial, terminal, administrator, launcher, activation });
        self.commands.push((serial, command));
        serial
    }

    /// The file that goes with the `run` line numbered `serial`.
    pub fn take_command(&mut self, serial: u32) -> Option<OwnedFd> {
        let at = self.commands.iter().position(|(of, _)| *of == serial)?;
        Some(self.commands.swap_remove(at).1)
    }

    /// Asks what the account's managers allow AI clients, or, with its
    /// name, the client `client`. Returns the number sessiond answers
    /// with.
    pub fn ask_rule(&mut self, client: &str) -> u32 {
        let serial = self.next_number();
        self.says.push(Says::AiActions(serial, client_name(client)));
        serial
    }

    /// Answers sessiond's question `serial`: the app is called `app`, and
    /// `client` is the AI client that may be behind what it asks.
    pub fn who_asked(&mut self, serial: u32, app: String, client: Option<Behind>) {
        self.says.push(Says::WhoAsked { serial, app, client });
    }

    /// The person wants to see the log of what AI clients did, or what those
    /// called `client` did.
    pub fn open_log(&mut self, client: Option<&str>) {
        self.says.push(Says::ActionsLog(client.map(client_name)));
    }

    /// The person would have a manager allow the AI client `name`.
    pub fn ask_manager(&mut self, name: &str) {
        self.says.push(Says::AskManager(client_name(name)));
    }

    /// What sessiond is to be told, since this was last asked.
    pub fn take_says(&mut self) -> Vec<Says> {
        std::mem::take(&mut self.says)
    }

    /// A real key or button press reached the program `client` at
    /// `now_ns`.
    pub fn input(&mut self, client: &ClientId, now_ns: u64) {
        self.typed
            .retain(|(other, at)| other != client && now_ns.saturating_sub(*at) <= INPUT_WITHIN_NS);
        self.typed.push((client.clone(), now_ns));
        self.canceled.retain(|(_, until)| *until > now_ns);
    }

    /// Begins a sign-out at `now_ns`, `forced` or not, with the
    /// toplevels `open` as `(surface, program)`. Each session object is
    /// told. Returns the surfaces of the toplevels of the programs that
    /// have none, which are to be sent `close`. A sign-out that runs is
    /// begun anew, with a serial of its own.
    pub fn sign_out(
        &mut self,
        now_ns: u64,
        forced: bool,
        open: &[(WlSurface, ClientId)],
    ) -> Vec<WlSurface> {
        self.serial = self.serial.wrapping_add(1).max(1);
        let until = now_ns.saturating_add(SIGN_OUT_WAIT_NS);
        self.signing =
            Some(Signing { serial: self.serial, forced, until, held: Vec::new(), decided: false });
        let args = [number(self.serial), number(u32::from(forced))];
        self.send_all(session::SIGNING_OUT, &args);
        let without =
            |client: &ClientId| self.objects.iter().all(|object| object.client != *client);
        open.iter()
            .filter(|(_, client)| without(client))
            .map(|(surface, _)| surface.clone())
            .collect()
    }

    /// The session is on its way out, which desktopd is to be told before
    /// [`Sessions::sign_out`] tells the programs.
    pub fn leave(&mut self) {
        self.leaves = true;
    }

    /// Whether the session is on its way out.
    pub fn leaves(&self) -> bool {
        self.leaves
    }

    /// When a sign-out that waits for the programs stops, on the
    /// monotonic clock.
    pub fn due(&self) -> Option<u64> {
        self.signing.as_ref().filter(|signing| !signing.decided).map(|signing| signing.until)
    }

    /// The window `surface` holds the sign-out of `serial`, as the
    /// session object `object` says. Ignored for a forced sign-out, for
    /// another serial and for an object that is not there.
    pub fn unsaved(&mut self, object: &ObjectId, serial: u32, surface: WlSurface) {
        let Some(signing) = self.signing.as_mut().filter(|s| s.serial == serial && !s.forced)
        else {
            return;
        };
        if self.objects.iter().any(|known| known.id == *object)
            && !signing.held.iter().any(|(_, held)| *held == surface)
        {
            signing.held.push((object.clone(), surface));
        }
    }

    /// The program of the session object `object` has said all it will
    /// for the sign-out of `serial`. Ignored for another serial.
    pub fn done(&mut self, object: &ObjectId, serial: u32) {
        if self.signing.as_ref().is_none_or(|signing| signing.serial != serial) {
            return;
        }
        if let Some(object) = self.objects.iter_mut().find(|known| known.id == *object) {
            object.done = serial;
        }
    }

    /// Settles a sign-out at `now_ns`, once every object said `done` and
    /// no toplevel of `open` is left but those that hold it and the
    /// others of their programs, or when the time is over. It is settled
    /// once. Nothing holds a forced one: it waits for no window of a
    /// program that said `done`, and what is open then is not shown.
    pub fn progress(&mut self, now_ns: u64, open: &[Open]) -> Option<Step> {
        let signing = self.signing.as_mut().filter(|signing| !signing.decided)?;
        let holds = |window: &Open| signing.held.iter().any(|(_, held)| *held == window.surface);
        let (held, mut others): (Vec<&Open>, Vec<&Open>) =
            open.iter().partition(|open| holds(open));
        let done = |object: &Object| object.done == signing.serial;
        // Nothing more comes of a window whose program said `done`, where
        // nothing holds the sign-out or the program holds it with another.
        others.retain(|window| {
            let mut its = self.objects.iter().filter(|object| object.client == window.client);
            let may_stay = signing.forced || held.iter().any(|held| held.client == window.client);
            !(may_stay && its.clone().next().is_some() && its.all(done))
        });
        let all_done = self.objects.iter().all(done);
        if !(all_done && others.is_empty()) && now_ns < signing.until {
            return None;
        }
        signing.decided = true;
        if open.is_empty() || signing.forced {
            self.says.push(Says::SignOutReady);
            return Some(Step::Ready);
        }
        let listed = |window: &&Open| Listed {
            surface: window.surface.clone(),
            app: window.app.clone(),
            title: window.title.clone(),
        };
        self.says.push(Says::SignOutHeld);
        Some(Step::Sheet(held.iter().chain(&others).map(listed).collect()))
    }

    /// The person chose to sign out all the same.
    pub fn sign_out_anyway(&mut self) {
        if self.signing.take().is_some() {
            self.says.push(Says::SignOutReady);
        }
    }

    /// The person canceled the sign-out, or went back to a window.
    pub fn cancel_sign_out(&mut self) {
        self.end_sign_out();
    }

    /// Ends the sign-out that runs, telling the programs and sessiond,
    /// which otherwise waits for it.
    fn end_sign_out(&mut self) {
        let Some(signing) = self.signing.take() else { return };
        self.leaves = false;
        self.send_all(session::SIGN_OUT_CANCELED, &[number(signing.serial)]);
        self.says.push(Says::SignOutCanceled);
    }

    /// sessiond says a newer `version` of the app `app` is installed.
    pub fn updated(&self, app: &str, version: &str) {
        for object in &self.objects {
            if matches!(&object.kind, Kind::App(its) if its.id == app) {
                self.send(&object.id, session::UPDATED, vec![text(version)]);
            }
        }
    }

    fn answer(&self, object: &ObjectId, id: u32, result: u32, reason: &str) {
        self.send(object, session::VERIFIED, vec![number(id), number(result), text(reason)]);
    }

    /// Whether a real key or button press reached `client` within
    /// [`INPUT_WITHIN_NS`] of `now_ns`.
    pub fn typed_lately(&self, client: &ClientId, now_ns: u64) -> bool {
        let typed = self.typed.iter().find(|(other, _)| other == client);
        typed.is_some_and(|(_, at)| now_ns.saturating_sub(*at) <= INPUT_WITHIN_NS)
    }

    /// The session object `object` of `client` asks to confirm the
    /// person, at `now_ns`: it is answered `unavailable` at once unless
    /// sessiond is there, the window `standing` says is the program's
    /// own and has the keyboard, and a real key or button press reached
    /// the program lately. A program whose last request was canceled is
    /// answered `canceled` at once for [`CANCELED_FOR_NS`]. Otherwise
    /// sessiond is asked, with `names` for the program: the number is
    /// windowd's own, and the reason and the time are cut to what the
    /// link carries when the line is written.
    pub fn verify(
        &mut self,
        now_ns: u64,
        (object, client): (&ObjectId, &ClientId),
        ask: &Verify<'_>,
        standing: Standing,
        names: Names,
    ) {
        let refusal = if !self.linked {
            Some(NO_SCREEN)
        } else if !standing.own_toplevel {
            Some("The window is not one of this program's windows.")
        } else if !standing.focused {
            Some("The window does not have the keyboard.")
        } else if !self.typed_lately(client, now_ns) {
            Some("No key or button was pressed in the window just now.")
        } else if self.asking.is_some() {
            Some("Another confirmation is waiting.")
        } else {
            None
        };
        if let Some(reason) = refusal {
            return self.answer(object, ask.id, session::UNAVAILABLE, reason);
        }
        if self.canceled.iter().any(|(other, until)| other == client && *until > now_ns) {
            return self.answer(object, ask.id, session::CANCELED, "");
        }
        let number = self.next_number();
        self.asking =
            Some(Asking { number, object: object.clone(), client: client.clone(), id: ask.id });
        self.says.push(Says::Verify {
            id: number,
            bundle: names.bundle,
            within_ms: ask.within_ms.min(WITHIN_MOST_MS),
            app: names.app,
            words: ask.reason.to_owned(),
        });
    }

    /// sessiond answered the request `number`, at `now_ns`: the
    /// program that asked is told, if it is still there, and one whose
    /// request the person canceled is answered `canceled` for a while.
    pub fn verified(&mut self, now_ns: u64, number: u32, verdict: Verdict, words: &str) {
        if self.asking.as_ref().is_none_or(|asking| asking.number != number) {
            return;
        }
        let Some(asking) = self.asking.take() else { return };
        let result = match verdict {
            Verdict::Yes => session::YES,
            Verdict::Canceled => session::CANCELED,
            Verdict::Unavailable => session::UNAVAILABLE,
        };
        let reason = if verdict == Verdict::Unavailable { words } else { "" };
        if verdict == Verdict::Canceled {
            self.canceled.push((asking.client.clone(), now_ns.saturating_add(CANCELED_FOR_NS)));
        }
        self.answer(&asking.object, asking.id, result, reason);
    }
}

/// A client's name as the link carries it. The ask for a manager's yes
/// and the question whether one said it name the client by this, so that
/// both mean the same one.
fn client_name(name: &str) -> String {
    name[..name.floor_char_boundary(WORDS_MAX)].to_owned()
}

/// The name in the text of `/processes/N/status`, a program's file
/// name.
fn name_in(status: &[u8]) -> Option<String> {
    let line = status.split(|&byte| byte == b'\n').find_map(|line| line.strip_prefix(b"name:"))?;
    let name = String::from_utf8_lossy(line.trim_ascii()).into_owned();
    (!name.is_empty()).then_some(name)
}

/// What an app of the bundle `id` is called ([`name_by_id`]).
pub fn app_of_bundle(id: &str) -> String {
    name_by_id(id, APP_MAX)
}

/// What windowd calls the program `peer`. An app is named from its
/// bundle's ID ([`app_of_bundle`]), which its runner vouched for when it
/// connected; windowd keeps no app's name from its manifest. Any other
/// program is named by the file name of its process, which the process
/// that started it gave it and a program of the person's may choose: a
/// label, and no more, on what the program asks only for itself.
pub fn names_of(peer: &Peer) -> Names {
    let bundle = match &peer.who.kind {
        Kind::App(app) => Some(app.id.clone()),
        Kind::Own | Kind::Elevated => None,
    };
    let app = bundle.as_deref().map(app_of_bundle).or_else(|| {
        let status = std::fs::read(format!("/processes/{}/status", peer.who.process)).ok()?;
        name_in(&status)
    });
    Names { bundle, app: app.unwrap_or_else(|| A_PROGRAM.to_owned()) }
}

/// The toplevels of the programs, as the sign-out looks at them.
pub fn open_of(shell: &Shell) -> Vec<Open> {
    let mut open = Vec::new();
    for toplevel in shell.toplevels() {
        let surface = toplevel.wl_surface().clone();
        let Some(client) = surface.client() else { continue };
        let title = shell.title_of(&surface);
        let app = names_of(Peer::of(&client)).app;
        open.push(Open { surface, client: client.id(), app, title });
    }
    open
}

/// Begins the sign-out sessiond asked for, `forced` or not, at `now_ns`:
/// the programs are told, and the toplevels of those that cannot be
/// told are asked to close.
pub fn sign_out(shell: &mut Shell, now_ns: u64, forced: bool) {
    let open: Vec<(WlSurface, ClientId)> = shell
        .toplevels()
        .iter()
        .filter_map(|toplevel| {
            let surface = toplevel.wl_surface().clone();
            let client = surface.client()?.id();
            Some((surface, client))
        })
        .collect();
    let close = shell.sessions.sign_out(now_ns, forced, &open);
    for toplevel in shell.toplevels() {
        if close.contains(toplevel.wl_surface()) {
            toplevel.send_close();
        }
    }
}

/// The data of a program's session object, which keeps nothing: what
/// the object knows is in [`Sessions`].
#[derive(Debug)]
pub struct SessionObject;

/// Makes the session object of the `get_session` request `request`
/// that came on the manager's object. The object's data is always
/// returned: the backend wants one for each new object, and one whose
/// program is gone does nothing.
pub fn get_session(
    handle: &Handle,
    shell: &mut Shell,
    request: &Message<ObjectId, OwnedFd>,
) -> Option<Arc<dyn ObjectData<Shell>>> {
    let [Argument::NewId(id)] = &request.args[..] else { return None };
    let display = DisplayHandle::from(handle.clone());
    if let Ok(client) = display.get_client(request.sender_id.clone()) {
        let kind = Peer::of(&client).who.kind.clone();
        shell.sessions.bind(id.clone(), client.id(), kind);
    }
    Some(Arc::new(SessionObject))
}

impl SessionObject {
    /// The program asks to confirm the person, through the object
    /// `object`, for the window of `surface`.
    fn verify_person(
        handle: &Handle,
        shell: &mut Shell,
        (object, client): (&ObjectId, &ClientId),
        [id, surface, reason, within_ms]: [&Argument<ObjectId, OwnedFd>; 4],
    ) {
        let (Argument::Uint(id), Argument::Object(surface)) = (id, surface) else { return };
        let (Argument::Str(Some(reason)), Argument::Uint(within_ms)) = (reason, within_ms) else {
            return;
        };
        let Ok(reason) = reason.to_str() else {
            let said = c"the reason is not UTF-8 text".to_owned();
            handle.post_error(object.clone(), session::BAD_REASON, said);
            return;
        };
        let display = DisplayHandle::from(handle.clone());
        let Ok(asking) = display.get_client(object.clone()) else { return };
        let surface = WlSurface::from_id(&display, surface.clone()).ok();
        let own_toplevel = surface.as_ref().is_some_and(|surface| {
            surface.client().is_some_and(|owner| owner.id() == *client)
                && shell.window_with(surface).is_some()
        });
        let focus = shell.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        let focused = own_toplevel && focus.as_ref() == surface.as_ref();
        let ask = Verify { id: *id, reason, within_ms: *within_ms };
        let names = names_of(Peer::of(&asking));
        let now_ns = sysapi::time::monotonic_ns();
        let standing = Standing { own_toplevel, focused };
        shell.sessions.verify(now_ns, (object, client), &ask, standing, names);
    }
}

impl ObjectData<Shell> for SessionObject {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let display = DisplayHandle::from(handle.clone());
        let object = &request.sender_id;
        match (request.opcode, &request.args[..]) {
            (session::UNSAVED, [Argument::Uint(serial), Argument::Object(surface)]) => {
                let surface = WlSurface::from_id(&display, surface.clone()).ok()?;
                let own = surface.client().is_some_and(|owner| owner.id() == client);
                if own && shell.window_with(&surface).is_some() {
                    shell.sessions.unsaved(object, *serial, surface);
                }
            }
            (session::DONE, [Argument::Uint(serial)]) => shell.sessions.done(object, *serial),
            (session::VERIFY_PERSON, [id, surface, reason, within_ms]) => {
                let ask = [id, surface, reason, within_ms];
                SessionObject::verify_person(handle, shell, (object, &client), ask);
            }
            // `destroy` is told of in `destroyed`.
            _ => {}
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        shell.sessions.drop_object(&object);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    use smithay::reexports::wayland_server::Display;
    use smithay::reexports::wayland_server::backend::{ClientData, DisconnectReason};
    use window_protocols::session::SESSION;

    use super::*;
    use crate::clients::App;

    /// The data of a program the tests make up.
    #[derive(Debug)]
    struct Made;

    impl ClientData for Made {
        fn initialized(&self, _client: ClientId) {}

        fn disconnected(&self, _client: ClientId, _reason: DisconnectReason) {}
    }

    /// The data of a surface the tests make up, which asks nothing.
    #[derive(Debug)]
    struct Plain;

    impl ObjectData<Shell> for Plain {
        fn request(
            self: Arc<Self>,
            _handle: &Handle,
            _shell: &mut Shell,
            _client: ClientId,
            _request: Message<ObjectId, OwnedFd>,
        ) -> Option<Arc<dyn ObjectData<Shell>>> {
            None
        }

        fn destroyed(self: Arc<Self>, _: &Handle, _: &mut Shell, _: ClientId, _: ObjectId) {}
    }

    /// What a program heard of its session object.
    #[derive(Debug, PartialEq, Eq)]
    enum Heard {
        State(u32, u32),
        SigningOut(u32, u32),
        Canceled(u32),
        Updated(String),
        Verified(u32, u32, String),
    }

    /// A program the tests made up: its connection's id, and the end of
    /// the connection the program reads.
    struct Program {
        client: ClientId,
        wire: UnixStream,
    }

    impl Program {
        /// What the program has been sent since this was last asked.
        fn heard(&mut self) -> Vec<Heard> {
            self.wire.set_nonblocking(true).unwrap();
            let mut bytes = Vec::new();
            let _ = self.wire.read_to_end(&mut bytes);
            let mut heard = Vec::new();
            let mut at = 0;
            while at + 8 <= bytes.len() {
                let head = u32::from_ne_bytes(bytes[at + 4..at + 8].try_into().unwrap());
                let (size, opcode) = ((head >> 16) as usize, (head & 0xffff) as u16);
                let body = &bytes[at + 8..at + size];
                at += size;
                let number = |place: usize| {
                    u32::from_ne_bytes(body[place * 4..place * 4 + 4].try_into().unwrap())
                };
                let string = |place: usize| {
                    let length = number(place) as usize;
                    let text = &body[place * 4 + 4..place * 4 + 4 + length.saturating_sub(1)];
                    String::from_utf8(text.to_vec()).unwrap()
                };
                heard.push(match opcode {
                    session::STATE => Heard::State(number(0), number(1)),
                    session::SIGNING_OUT => Heard::SigningOut(number(0), number(1)),
                    session::SIGN_OUT_CANCELED => Heard::Canceled(number(0)),
                    session::UPDATED => Heard::Updated(string(0)),
                    session::VERIFIED => Heard::Verified(number(0), number(1), string(2)),
                    other => panic!("an event of number {other} that the protocol has not"),
                });
            }
            heard
        }
    }

    /// Sessions on a display of their own, and the programs the tests
    /// make up.
    struct Rig {
        display: Display<Shell>,
        sessions: Sessions,
    }

    impl Rig {
        fn new() -> Rig {
            let display = Display::<Shell>::new().unwrap();
            let sessions = Sessions::new(&display.handle());
            Rig { display, sessions }
        }

        fn program(&mut self) -> Program {
            let (ours, theirs) = UnixStream::pair().unwrap();
            let client = self.display.handle().insert_client(ours, Arc::new(Made)).unwrap();
            Program { client: client.id(), wire: theirs }
        }

        /// A session object of `program` that is `kind` to the desktop.
        fn object(&mut self, program: &Program, kind: Kind) -> ObjectId {
            let handle = self.display.handle();
            let id = handle
                .backend_handle()
                .create_object::<Shell>(
                    program.client.clone(),
                    &SESSION,
                    2,
                    Arc::new(SessionObject),
                )
                .unwrap();
            self.sessions.bind(id.clone(), program.client.clone(), kind);
            id
        }

        /// A surface of `program`.
        fn surface(&mut self, program: &Program) -> WlSurface {
            let handle = self.display.handle();
            let interface = WlSurface::interface();
            let backend = handle.backend_handle();
            let id = backend
                .create_object::<Shell>(program.client.clone(), interface, 6, Arc::new(Plain))
                .unwrap();
            WlSurface::from_id(&handle, id).unwrap()
        }

        /// Has what the sessions sent reach the programs.
        fn flush(&mut self) {
            self.display.flush_clients().unwrap();
        }
    }

    const SECOND: u64 = 1_000_000_000;

    fn app(id: &str) -> Kind {
        Kind::App(Arc::new(App { id: id.to_owned(), reads_clipboard: false, quiet: false }))
    }

    fn open(surface: &WlSurface, title: &str) -> Open {
        Open {
            surface: surface.clone(),
            client: surface.client().unwrap().id(),
            app: "Notes".to_owned(),
            title: title.to_owned(),
        }
    }

    #[test]
    fn a_session_object_is_told_the_state_at_once_and_at_each_change() {
        let mut rig = Rig::new();
        let mut program = rig.program();
        rig.sessions.set_front(true);
        rig.object(&program, Kind::Own);
        rig.flush();
        assert_eq!(program.heard(), [Heard::State(0, 1)]);
        rig.sessions.set_locked(true);
        // What did not change is not told again.
        rig.sessions.set_locked(true);
        rig.sessions.set_front(true);
        rig.sessions.set_front(false);
        rig.flush();
        assert_eq!(program.heard(), [Heard::State(1, 1), Heard::State(1, 0)]);
        // A program with two session objects hears each of them.
        rig.object(&program, Kind::Own);
        rig.sessions.set_locked(false);
        rig.flush();
        assert_eq!(program.heard().len(), 3);
    }

    #[test]
    fn a_sign_out_with_no_program_and_no_window_says_ready_at_once() {
        let mut rig = Rig::new();
        assert!(rig.sessions.sign_out(0, false, &[]).is_empty());
        assert_eq!(rig.sessions.due(), Some(5 * SECOND));
        assert!(matches!(rig.sessions.progress(0, &[]), Some(Step::Ready)));
        assert_eq!(rig.sessions.take_says(), [Says::SignOutReady]);
        // It is decided once.
        assert!(rig.sessions.progress(SECOND, &[]).is_none());
        assert_eq!(rig.sessions.due(), None);
    }

    #[test]
    fn a_window_that_holds_the_sign_out_shows_the_sheet_once_every_program_is_done() {
        let mut rig = Rig::new();
        let (mut notes, mut other) = (rig.program(), rig.program());
        let (held, free) = (rig.object(&notes, Kind::Own), rig.object(&other, Kind::Own));
        let (draft, saved) = (rig.surface(&notes), rig.surface(&other));
        rig.flush();
        notes.heard();
        other.heard();
        assert!(rig.sessions.sign_out(SECOND, false, &[]).is_empty());
        rig.flush();
        assert_eq!(notes.heard(), [Heard::SigningOut(1, 0)]);
        assert_eq!(other.heard(), [Heard::SigningOut(1, 0)]);
        rig.sessions.unsaved(&held, 1, draft.clone());
        rig.sessions.done(&held, 1);
        // One program has not said it is done.
        let windows = [open(&draft, "Letter"), open(&saved, "Todo")];
        assert!(rig.sessions.progress(2 * SECOND, &windows[..1]).is_none());
        rig.sessions.done(&free, 1);
        let Some(Step::Sheet(listed)) = rig.sessions.progress(2 * SECOND, &windows[..1]) else {
            panic!("the sheet is not shown");
        };
        assert_eq!(listed.len(), 1);
        assert_eq!((&listed[0].surface, listed[0].title.as_str()), (&draft, "Letter"));
        assert_eq!(rig.sessions.take_says(), [Says::SignOutHeld]);
        // Sign out anyway lets the session end, and tells no program.
        rig.sessions.sign_out_anyway();
        assert_eq!(rig.sessions.take_says(), [Says::SignOutReady]);
        rig.flush();
        assert!(notes.heard().is_empty());
    }

    #[test]
    fn the_other_windows_of_a_program_that_holds_the_sign_out_are_not_listed() {
        let mut rig = Rig::new();
        let (browser, late) = (rig.program(), rig.program());
        let (object, other) = (rig.object(&browser, Kind::Own), rig.object(&late, Kind::Own));
        let surfaces = [rig.surface(&browser), rig.surface(&browser), rig.surface(&late)];
        let windows =
            [open(&surfaces[0], "Letter"), open(&surfaces[1], "News"), open(&surfaces[2], "Todo")];
        rig.sessions.sign_out(0, false, &[]);
        rig.sessions.unsaved(&object, 1, surfaces[0].clone());
        rig.sessions.done(&other, 1);
        // The one that holds it has not said all it will.
        assert!(rig.sessions.progress(SECOND, &windows[..2]).is_none());
        rig.sessions.done(&object, 1);
        // A window of a program that holds nothing is waited for.
        assert!(rig.sessions.progress(SECOND, &windows).is_none());
        let Some(Step::Sheet(listed)) = rig.sessions.progress(SECOND, &windows[..2]) else {
            panic!("the sheet is not shown");
        };
        let titles: Vec<&str> = listed.iter().map(|window| window.title.as_str()).collect();
        assert_eq!(titles, ["Letter"]);
    }

    #[test]
    fn a_toplevel_left_open_is_waited_for_for_five_seconds_and_then_listed() {
        let mut rig = Rig::new();
        let (mut stubborn, quiet) = (rig.program(), rig.program());
        let object = rig.object(&quiet, Kind::Own);
        let (mine, theirs) = (rig.surface(&stubborn), rig.surface(&quiet));
        let toplevels = [(mine.clone(), stubborn.client.clone()), (theirs, quiet.client.clone())];
        // The program with no session object is asked to close its window.
        let close = rig.sessions.sign_out(10 * SECOND, false, &toplevels);
        assert_eq!(close, std::slice::from_ref(&mine));
        rig.sessions.done(&object, 1);
        let windows = [open(&mine, "Terminal")];
        assert!(rig.sessions.progress(14 * SECOND, &windows).is_none());
        // The window closed: nothing holds the sign-out.
        let mut again = Rig::new();
        again.sessions.sign_out(0, false, &[]);
        assert!(matches!(again.sessions.progress(SECOND, &[]), Some(Step::Ready)));
        let Some(Step::Sheet(listed)) = rig.sessions.progress(15 * SECOND, &windows) else {
            panic!("the sheet is not shown after the wait");
        };
        assert_eq!(listed[0].surface, mine);
        stubborn.heard();
    }

    #[test]
    fn a_forced_sign_out_is_told_and_never_held_or_shown() {
        let mut rig = Rig::new();
        let mut program = rig.program();
        let object = rig.object(&program, Kind::Own);
        let surface = rig.surface(&program);
        rig.flush();
        program.heard();
        rig.sessions.sign_out(0, true, &[]);
        rig.flush();
        assert_eq!(program.heard(), [Heard::SigningOut(1, 1)]);
        // A program that cannot be told was asked to close its window.
        let plain = rig.program();
        let untold = rig.surface(&plain);
        let windows = [open(&surface, "Letter"), open(&untold, "Plain")];
        rig.sessions.unsaved(&object, 1, surface.clone());
        assert!(rig.sessions.progress(SECOND, &windows[..1]).is_none());
        rig.sessions.done(&object, 1);
        assert!(rig.sessions.progress(SECOND, &windows).is_none());
        assert_eq!(rig.sessions.due(), Some(SIGN_OUT_WAIT_NS));
        assert!(rig.sessions.take_says().is_empty());
        assert!(matches!(rig.sessions.progress(SIGN_OUT_WAIT_NS, &windows), Some(Step::Ready)));
        assert_eq!(rig.sessions.take_says(), [Says::SignOutReady]);
        // A window that its program leaves open, as it has kept what is
        // unsaved, is not waited for.
        rig.sessions.sign_out(10 * SECOND, true, &[]);
        rig.sessions.done(&object, 2);
        assert!(matches!(rig.sessions.progress(11 * SECOND, &windows[..1]), Some(Step::Ready)));
        assert_eq!(rig.sessions.take_says(), [Says::SignOutReady]);
    }

    #[test]
    fn what_a_program_says_of_an_old_sign_out_is_ignored() {
        let mut rig = Rig::new();
        let program = rig.program();
        let object = rig.object(&program, Kind::Own);
        let surface = rig.surface(&program);
        rig.sessions.sign_out(0, false, &[]);
        // A second sign-out begins again, with a serial of its own.
        rig.sessions.sign_out(SECOND, false, &[]);
        rig.sessions.unsaved(&object, 1, surface.clone());
        rig.sessions.done(&object, 1);
        let windows = [open(&surface, "Letter")];
        assert!(rig.sessions.progress(2 * SECOND, &windows).is_none());
        // The time it waits is the second's.
        assert_eq!(rig.sessions.due(), Some(6 * SECOND));
        rig.sessions.done(&object, 2);
        // The window the old serial's `unsaved` named is a window left
        // open, not one that holds this sign-out: it is waited for until
        // the time is over, and listed as one that is left open.
        assert!(rig.sessions.progress(2 * SECOND, &windows).is_none());
        let Some(Step::Sheet(listed)) = rig.sessions.progress(6 * SECOND, &windows) else {
            panic!("the sheet is not shown");
        };
        assert_eq!(listed.len(), 1);
        // After it was decided, `done` for any serial changes nothing.
        rig.sessions.done(&object, 3);
        assert!(rig.sessions.progress(3 * SECOND, &windows).is_none());
    }

    #[test]
    fn cancel_and_a_lock_end_the_sign_out_and_tell_each_program_and_sessiond() {
        let mut rig = Rig::new();
        let mut program = rig.program();
        rig.object(&program, Kind::Own);
        rig.sessions.sign_out(0, false, &[]);
        rig.sessions.cancel_sign_out();
        assert_eq!(rig.sessions.take_says(), [Says::SignOutCanceled]);
        rig.sessions.sign_out(0, false, &[]);
        rig.sessions.set_locked(true);
        assert_eq!(rig.sessions.take_says(), [Says::SignOutCanceled]);
        rig.flush();
        let heard = program.heard();
        let ended = [Heard::SigningOut(1, 0), Heard::Canceled(1)];
        assert_eq!(heard[1..3], ended);
        assert_eq!(heard[3..], [Heard::SigningOut(2, 0), Heard::State(1, 0), Heard::Canceled(2)]);
        // A forced sign-out goes on while the session is locked.
        rig.sessions.sign_out(0, true, &[]);
        rig.sessions.set_locked(false);
        rig.sessions.set_locked(true);
        rig.flush();
        assert!(!program.heard().iter().any(|heard| matches!(heard, Heard::Canceled(_))));
    }

    #[test]
    fn a_newer_version_is_told_to_the_programs_of_that_app_alone() {
        let mut rig = Rig::new();
        let (mut notes, mut clock, mut own) = (rig.program(), rig.program(), rig.program());
        rig.object(&notes, app("org.dukovo.notes"));
        rig.object(&clock, app("org.dukovo.clock"));
        rig.object(&own, Kind::Own);
        rig.flush();
        for program in [&mut notes, &mut clock, &mut own] {
            program.heard();
        }
        rig.sessions.updated("org.dukovo.notes", "1.2.0");
        rig.flush();
        assert_eq!(notes.heard(), [Heard::Updated("1.2.0".to_owned())]);
        assert!(clock.heard().is_empty() && own.heard().is_empty());
    }

    /// A rig whose sessiond is there, and a program with a session
    /// object that has pressed a key at `typed_at`.
    fn asking(typed_at: Option<u64>) -> (Rig, Program, ObjectId) {
        let mut rig = Rig::new();
        let mut program = rig.program();
        let object = rig.object(&program, Kind::Own);
        rig.sessions.set_linked(true);
        if let Some(at) = typed_at {
            rig.sessions.input(&program.client, at);
        }
        rig.flush();
        program.heard();
        (rig, program, object)
    }

    fn ask(rig: &mut Rig, (program, object): (&Program, &ObjectId), now: u64, standing: Standing) {
        let ask = Verify { id: 7, reason: "Change who may sign in", within_ms: 900_000 };
        let names =
            Names { bundle: Some("org.dukovo.settings".to_owned()), app: "Settings".into() };
        rig.sessions.verify(now, (object, &program.client), &ask, standing, names);
    }

    const GOOD: Standing = Standing { own_toplevel: true, focused: true };

    fn unavailable(program: &mut Program, rig: &mut Rig) -> String {
        rig.flush();
        let heard = program.heard();
        match &heard[..] {
            [Heard::Verified(7, 2, reason)] => reason.clone(),
            other => panic!("not an unavailable answer: {other:?}"),
        }
    }

    #[test]
    fn a_request_goes_to_sessiond_when_the_window_has_the_keys_and_a_real_press_reached_it() {
        let (mut rig, program, object) = asking(Some(10 * SECOND));
        ask(&mut rig, (&program, &object), 11 * SECOND, GOOD);
        let says = rig.sessions.take_says();
        let [Says::Verify { id, bundle, within_ms, app, words }] = &says[..] else {
            panic!("{says:?}");
        };
        // The number is windowd's own, the time is cut to the most, and
        // the names are windowd's.
        assert_eq!((*id, within_ms), (1, &300_000));
        assert_eq!((bundle.as_deref(), app.as_str()), (Some("org.dukovo.settings"), "Settings"));
        assert_eq!(words, "Change who may sign in");
    }

    #[test]
    fn a_request_is_refused_at_once_without_the_keyboard_a_window_of_its_own_or_a_press() {
        let (mut rig, mut program, object) = asking(Some(10 * SECOND));
        ask(&mut rig, (&program, &object), 11 * SECOND, Standing { focused: false, ..GOOD });
        assert!(unavailable(&mut program, &mut rig).contains("keyboard"));
        ask(
            &mut rig,
            (&program, &object),
            11 * SECOND,
            Standing { own_toplevel: false, focused: true },
        );
        assert!(unavailable(&mut program, &mut rig).contains("not one of this program"));
        // A press that was 2 seconds ago counts, and one later does not.
        ask(&mut rig, (&program, &object), 12 * SECOND, GOOD);
        assert_eq!(rig.sessions.take_says().len(), 1);
        rig.sessions.verified(12 * SECOND, 1, Verdict::Yes, "");
        rig.flush();
        program.heard();
        ask(&mut rig, (&program, &object), 12 * SECOND + 1, GOOD);
        assert!(unavailable(&mut program, &mut rig).contains("just now"));
        let (mut rig, mut program, object) = asking(None);
        ask(&mut rig, (&program, &object), 11 * SECOND, GOOD);
        assert!(unavailable(&mut program, &mut rig).contains("just now"));
        assert!(rig.sessions.take_says().is_empty());
    }

    #[test]
    fn a_press_that_reached_another_program_is_no_press_for_this_one() {
        let (mut rig, mut program, object) = asking(None);
        let other = rig.program();
        rig.sessions.input(&other.client, 10 * SECOND);
        ask(&mut rig, (&program, &object), 10 * SECOND, GOOD);
        assert!(unavailable(&mut program, &mut rig).contains("just now"));
    }

    #[test]
    fn without_sessiond_a_request_is_unavailable_and_one_that_waits_is_when_it_goes() {
        let (mut rig, mut program, object) = asking(Some(10 * SECOND));
        rig.sessions.set_linked(false);
        ask(&mut rig, (&program, &object), 10 * SECOND, GOOD);
        let reason = unavailable(&mut program, &mut rig);
        assert_eq!(reason, "The session has no sign-in screen to confirm on.");
        rig.sessions.set_linked(true);
        ask(&mut rig, (&program, &object), 10 * SECOND, GOOD);
        assert_eq!(rig.sessions.take_says().len(), 1);
        rig.sessions.set_linked(false);
        assert!(unavailable(&mut program, &mut rig).contains("lost"));
    }

    #[test]
    fn what_sessiond_answers_is_told_to_the_program_that_asked() {
        let (mut rig, mut program, object) = asking(Some(10 * SECOND));
        ask(&mut rig, (&program, &object), 10 * SECOND, GOOD);
        rig.sessions.take_says();
        // An answer to a number windowd did not give is dropped.
        rig.sessions.verified(10 * SECOND, 9, Verdict::Yes, "");
        rig.flush();
        assert!(program.heard().is_empty());
        rig.sessions.verified(10 * SECOND, 1, Verdict::Unavailable, "The session is locked.");
        rig.flush();
        let said = Heard::Verified(7, 2, "The session is locked.".to_owned());
        assert_eq!(program.heard(), [said]);
        // A second answer to it finds nothing waiting.
        rig.sessions.verified(10 * SECOND, 1, Verdict::Yes, "");
        rig.flush();
        assert!(program.heard().is_empty());
        ask(&mut rig, (&program, &object), 10 * SECOND, GOOD);
        rig.sessions.verified(10 * SECOND, 2, Verdict::Yes, "ignored words");
        rig.flush();
        assert_eq!(program.heard(), [Heard::Verified(7, 0, String::new())]);
    }

    #[test]
    fn a_program_whose_request_was_canceled_is_canceled_at_once_for_ten_seconds() {
        let (mut rig, mut program, object) = asking(Some(10 * SECOND));
        ask(&mut rig, (&program, &object), 10 * SECOND, GOOD);
        rig.sessions.verified(10 * SECOND, 1, Verdict::Canceled, "");
        rig.flush();
        assert_eq!(program.heard(), [Heard::Verified(7, 1, String::new())]);
        rig.sessions.take_says();
        // Pressed keys keep it asking for no more.
        rig.sessions.input(&program.client, 15 * SECOND);
        ask(&mut rig, (&program, &object), 15 * SECOND, GOOD);
        rig.flush();
        assert_eq!(program.heard(), [Heard::Verified(7, 1, String::new())]);
        assert!(rig.sessions.take_says().is_empty());
        // Ten seconds after, it is asked as any.
        rig.sessions.input(&program.client, 20 * SECOND);
        ask(&mut rig, (&program, &object), 20 * SECOND, GOOD);
        assert_eq!(rig.sessions.take_says().len(), 1);
    }

    #[test]
    fn a_program_that_goes_takes_its_waiting_request_and_hold_with_it() {
        let (mut rig, program, object) = asking(Some(10 * SECOND));
        let surface = rig.surface(&program);
        rig.sessions.sign_out(10 * SECOND, false, &[]);
        rig.sessions.unsaved(&object, 1, surface.clone());
        ask(&mut rig, (&program, &object), 10 * SECOND, GOOD);
        rig.sessions.drop_object(&object);
        // Another confirmation may be asked now, and the sign-out has
        // no program to wait for or window that is held.
        let (other, other_object) = (rig.program(), rig.object(&program, Kind::Own));
        rig.sessions.input(&other.client, 10 * SECOND);
        rig.sessions.input(&program.client, 10 * SECOND);
        ask(&mut rig, (&program, &other_object), 10 * SECOND, GOOD);
        assert_eq!(rig.sessions.take_says().len(), 2);
        rig.sessions.drop_object(&other_object);
        let windows = [open(&surface, "Letter")];
        assert!(rig.sessions.progress(10 * SECOND, &windows).is_none());
        let Some(Step::Sheet(listed)) = rig.sessions.progress(15 * SECOND, &windows) else {
            panic!("a window left open is listed");
        };
        assert_eq!(listed.len(), 1);
    }

    #[test]
    fn the_line_for_sessiond_has_the_names_windowd_has_and_a_reason_cut_to_fit() {
        let (mut rig, program, object) = asking(Some(10 * SECOND));
        let reason = format!("{}\nverify 2 - 5 X\tY", "é".repeat(150));
        let ask = Verify { id: 7, reason: &reason, within_ms: 5 };
        let names = Names { bundle: None, app: "Terminal".into() };
        rig.sessions.verify(10 * SECOND, (&object, &program.client), &ask, GOOD, names);
        let says = rig.sessions.take_says();
        let line = says[0].line();
        assert!(line.len() <= display::screen_link::LINE_MAX);
        assert_eq!(line.matches('\n').count(), 1);
        assert!(line.starts_with("verify 1 - 5 Terminal\t"), "{line}");
        let Some(Says::Verify { words, .. }) = Says::parse(line.trim_end_matches('\n')) else {
            panic!("{line}");
        };
        assert_eq!(words.len(), display::screen_link::WORDS_MAX);
    }

    #[test]
    fn the_name_of_a_program_is_the_file_name_its_process_has() {
        let status = b"number: 41\nname: terminal\nstate: running\n";
        assert_eq!(name_in(status), Some("terminal".to_owned()));
        assert_eq!(name_in(b"number: 41\nname:\n"), None);
        assert_eq!(name_in(b"state: running\n"), None);
        assert_eq!(app_of_bundle("org.example.notes"), "notes");
        assert_eq!(app_of_bundle("notes"), "notes");
        assert_eq!(app_of_bundle("org.example."), "org.example.");
    }

    #[test]
    fn an_app_that_runs_from_a_folder_is_named_as_its_release_with_its_mark() {
        assert_eq!(app_of_bundle("org.example.notes.dev"), "notes (developing)");
        assert_eq!(app_of_bundle("org.example.lang.dev@3"), "lang (developing)");
        assert_eq!(app_of_bundle("org.example.notes.dev-package"), "notes (package)");
        // The link to sessiond cuts a name, and the mark is not what goes.
        let long = app_of_bundle(&format!("org.example.{}.dev", "a".repeat(63)));
        assert!(long.len() <= APP_MAX, "{long}");
        assert!(long.ends_with("a (developing)"), "{long}");
    }
}
