// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's Terminal in a place of an app's window
//! (`dukovo_terminal_pane_v1`, ADR 1476).
//!
//! An app asks for one in a folder, with the person's permission `terminal`
//! and after something they did. sessiond has it started as it starts every
//! launcher: as the person and outside the app's sandbox. windowd lays its
//! window into the place that the app names, and speaks with that one process
//! over `dukovo_pane_terminal_v1` ([`link`]), which it offers to no other.
//!
//! The app hears what there is of the Terminal and nothing of what happens in
//! it. Nothing that the app asks for gives the Terminal the keyboard, but for
//! one that the person opened by the key that goes into it, and then pressed
//! nothing since. And nothing ends with the app: where it goes, or may have no
//! Terminal any more, the Terminal says whether something runs in it. If so,
//! or if it does not say, its window gets a frame of its own.

mod app;
mod goes_on;
mod link;

use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};

use manifest::bundle::permissions::at_use::Kind;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use sysapi::time::monotonic_ns;
use window_protocols::pane_terminal::object;
use window_protocols::terminal_pane::{Answer, PANES_MOST, State, pane};

pub use self::app::offer;
use crate::acts::ACT;
use crate::log;
use crate::shell::Shell;
use crate::windows::are_of_one_app;

/// How long a Terminal has to show its window, from when it was asked for.
const SHOWS_WITHIN_NS: u64 = 10_000_000_000;

/// How long a Terminal has to say whether something runs in it, once it is in
/// no pane any more. Its window does not show meanwhile, so that one in which
/// nothing runs does not flash up and go.
const SAYS_WITHIN_NS: u64 = 1_000_000_000;

/// How long one that said that it ends has to be gone.
const ENDS_WITHIN_NS: u64 = 5_000_000_000;

/// The least time between two events that say that a command ended, which tell
/// the app to look again and not what the person does.
const HINTS_APART_NS: u64 = 1_000_000_000;

/// What something waits for by the desktop's clock, which is read when the
/// desktop asks what is due.
#[derive(Debug, Clone, Copy)]
struct Wait {
    /// For how long, in nanoseconds.
    ns: u64,
    /// Until when, once the clock was read.
    until: Option<u64>,
}

impl Wait {
    fn of(ns: u64) -> Wait {
        Wait { ns, until: None }
    }

    fn until(&mut self, now_ns: u64) -> u64 {
        *self.until.get_or_insert(now_ns.saturating_add(self.ns))
    }

    fn is_over(&self, now_ns: u64) -> bool {
        self.until.is_some_and(|until| until <= now_ns)
    }
}

/// A folder that an app named and has open. Neither is looked at here: the
/// Terminal compares the two.
#[derive(Debug)]
struct Folder {
    path: CString,
    open: OwnedFd,
}

/// A line under way to a prompt.
#[derive(Debug, Clone, Copy)]
struct Line {
    /// The number that the Terminal knows it by.
    number: u32,
    /// The app's own number.
    apps: u32,
}

/// A Terminal that an app asked for.
#[derive(Debug)]
struct Terminal {
    /// The number that sessiond answers the start with.
    start: u32,
    /// The global that its process alone is offered, once it runs.
    global: Option<GlobalId>,
    /// What it has of that.
    object: Option<ObjectId>,
    /// The folder, until the Terminal was told.
    folder: Option<Folder>,
    /// The surface of its window, once it named that.
    surface: Option<WlSurface>,
    /// What went down last before the app asked, if that was the key that goes
    /// into what lies in an app's window.
    key: Option<u64>,
    line: Option<Line>,
    /// How many lines it was given.
    lines: u32,
    /// What it is waited for: its window, or its word whether it goes on.
    wait: Wait,
}

impl Terminal {
    /// Its window, if it shows or did.
    fn window(&self, shell: &Shell) -> Option<Window> {
        shell.windows.of_surface(self.surface.as_ref()?).cloned()
    }
}

/// A pane of an app's window.
#[derive(Debug)]
struct Pane {
    id: ObjectId,
    app: ClientId,
    process: u64,
    /// The own surface of the app's window.
    surface: WlSurface,
    /// Where the Terminal lies, by what the app drew last.
    place: Rectangle<i32, Logical>,
    /// The place the app named since.
    named: Option<Rectangle<i32, Logical>>,
    terminal: Option<Terminal>,
    /// What the app was told of it last.
    said: State,
    /// Whether the app was told that the person closed it.
    said_closed: bool,
    /// Whether a command ended that the app was not told of.
    owes: bool,
    /// Since when it was told of none, as a wait that is over once it may be
    /// told of another.
    told: Option<Wait>,
}

/// The Terminals in the apps' windows.
#[derive(Debug)]
pub struct Terminals {
    display: DisplayHandle,
    panes: Vec<Pane>,
    /// Those that lost their pane and have not said yet whether they go on.
    left: Vec<Terminal>,
}

impl Terminals {
    /// None yet, for the programs of `display`.
    pub fn new(display: &DisplayHandle) -> Terminals {
        Terminals { display: display.clone(), panes: Vec::new(), left: Vec::new() }
    }

    /// Sends the event `opcode` to `to`. One whose program is gone hears
    /// nothing.
    fn tell(
        &self,
        to: &ObjectId,
        opcode: u16,
        args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>,
    ) {
        let event = Message { sender_id: to.clone(), opcode, args: args.into_iter().collect() };
        let _ = self.display.backend_handle().send_event(event);
    }

    fn pane(&mut self, id: &ObjectId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|pane| pane.id == *id)
    }

    /// Every Terminal there is.
    fn all(&mut self) -> impl Iterator<Item = &mut Terminal> {
        let in_panes = self.panes.iter_mut().filter_map(|pane| pane.terminal.as_mut());
        in_panes.chain(&mut self.left)
    }

    /// Which pane the Terminal `object` is in.
    fn place_of(&self, object: &ObjectId) -> Option<usize> {
        let is_its = |terminal: &Terminal| terminal.object.as_ref() == Some(object);
        self.panes.iter().position(|pane| pane.terminal.as_ref().is_some_and(is_its))
    }

    fn of_object(&mut self, object: &ObjectId) -> Option<&mut Terminal> {
        self.all().find(|terminal| terminal.object.as_ref() == Some(object))
    }

    /// Has the app know that the pane at `at` is as `state` says.
    fn say(&mut self, at: usize, state: State) {
        self.panes[at].said = state;
        let id = self.panes[at].id.clone();
        self.tell(&id, pane::STATE, [Argument::Uint(state as u32)]);
    }

    fn answer(&self, id: &ObjectId, number: u32, answer: Answer) {
        let args = [Argument::Uint(number), Argument::Uint(answer as u32)];
        self.tell(id, pane::ANSWER, args);
    }

    /// The pane at `at` has no Terminal any more: nobody is offered its
    /// global, and the line under way is at no prompt.
    fn take(&mut self, at: usize) -> Option<Terminal> {
        let mut terminal = self.panes[at].terminal.take()?;
        self.panes[at].owes = false;
        if let Some(line) = terminal.line.take() {
            self.answer(&self.panes[at].id, line.apps, Answer::NotNow);
        }
        self.withdraw(&mut terminal);
        Some(terminal)
    }

    /// Offers the global of `terminal` no more. What it has of it goes on.
    fn withdraw(&self, terminal: &mut Terminal) {
        if let Some(global) = terminal.global.take() {
            self.display.backend_handle().remove_global::<Shell>(global);
        }
    }

    /// When something is due, at `now_ns` by the desktop's clock.
    pub fn due(&mut self, now_ns: u64) -> Option<u64> {
        let hints = self.panes.iter_mut().filter(|pane| pane.owes);
        let hints = hints.map(|pane| pane.told.as_mut().map_or(now_ns, |told| told.until(now_ns)));
        let hints = hints.min();
        let waits = self.panes.iter_mut().filter_map(|pane| pane.terminal.as_mut());
        let waits = waits.filter(|terminal| terminal.surface.is_none()).chain(&mut self.left);
        hints.into_iter().chain(waits.map(|terminal| terminal.wait.until(now_ns))).min()
    }
}

impl Shell {
    /// The app `client`, which runs as `process`, makes the pane `id` of its
    /// window `surface`. Returns whether it may have another.
    fn terminal_pane_made(
        &mut self,
        id: ObjectId,
        (app, process): (ClientId, u64),
        surface: WlSurface,
    ) -> bool {
        let panes = &mut self.terminals.panes;
        if panes.iter().filter(|pane| pane.app == app).count() >= PANES_MOST {
            return false;
        }
        panes.push(Pane {
            id,
            app,
            process,
            surface,
            place: Rectangle::default(),
            named: None,
            terminal: None,
            said: State::Closed,
            said_closed: false,
            owes: false,
            told: None,
        });
        true
    }

    /// Whether something the person did, which `app` names by `serial`, led to
    /// what it asks for, and to nothing else of this kind yet.
    fn led_to(&mut self, app: &ClientId, process: u64, serial: u32) -> bool {
        let now_ns = monotonic_ns();
        let inputs = &mut self.clipboard.inputs;
        // What another program does in the app is no reason to reach the
        // person's shell.
        if serial == ACT {
            return self.permissions.take_yes(now_ns, process, Kind::Terminal).is_some()
                || !inputs.is_driven(app, None) && inputs.take_act(app, now_ns);
        }
        !inputs.is_driven(app, Some(serial)) && inputs.take_press(app, serial, now_ns)
    }

    /// The app asks for a Terminal in `folder` in its pane `id`.
    fn open_terminal(&mut self, id: &ObjectId, folder: Folder, serial: u32) {
        let Some(at) = self.terminals.panes.iter().position(|pane| pane.id == *id) else { return };
        let Pane { app, process, surface, said, .. } = &self.terminals.panes[at];
        let (app, process, said) = (app.clone(), *process, *said);
        if self.terminals.panes[at].terminal.is_some() {
            return self.terminals.say(at, said);
        }
        let shows = self.windows.of_surface(surface).is_some_and(|of| self.windows.showing(of));
        // The most panes are those of a connection, and an app can have more
        // of these.
        let has_one =
            |pane: &&Pane| pane.terminal.is_some() && are_of_one_app(&pane.surface, surface);
        let its: Vec<&Pane> = self.terminals.panes.iter().filter(has_one).collect();
        let starts = |pane: &&Pane| pane.said == State::Opening;
        let is_busy = its.len() >= PANES_MOST || its.iter().any(starts);
        if !self.permissions.may(process, Kind::Terminal) {
            return self.terminals.say(at, State::NotAllowed);
        }
        if !shows || is_busy || !self.led_to(&app, process, serial) {
            return self.terminals.say(at, State::NotNow);
        }
        self.terminals.panes[at].terminal = Some(Terminal {
            start: self.sessions.launch_in_pane(),
            global: None,
            object: None,
            folder: Some(folder),
            surface: None,
            key: self.pane_key,
            line: None,
            lines: 0,
            wait: Wait::of(SHOWS_WITHIN_NS),
        });
        self.terminals.say(at, State::Opening);
    }

    /// sessiond answered the start `start`: the process, or why there is none.
    /// Returns whether that was one of a Terminal in a pane.
    pub fn terminal_started(&mut self, start: u32, started: Result<u64, &str>) -> bool {
        let is_its = |pane: &Pane| pane.terminal.as_ref().is_some_and(|its| its.start == start);
        let Some(at) = self.terminals.panes.iter().position(is_its) else { return false };
        match started {
            Ok(process) => {
                let global = link::offer(&self.terminals.display, process);
                if let Some(terminal) = &mut self.terminals.panes[at].terminal {
                    terminal.global = Some(global);
                }
            }
            Err(why) => {
                log::say(&format!("no terminal was started for an app: {why}"));
                self.terminals.take(at);
                self.terminals.say(at, State::Failed);
            }
        }
        true
    }

    /// `surface` has what its program drew next: a place that an app named
    /// before that counts now.
    pub fn terminal_places_named(&mut self, surface: &WlSurface) {
        for at in 0..self.terminals.panes.len() {
            if self.terminals.panes[at].surface == *surface
                && let Some(place) = self.terminals.panes[at].named.take()
            {
                self.place_terminal(at, place);
            }
        }
    }

    /// The pane at `at` is at `place` of its window. Where that has room, no
    /// other pane of the window shows.
    fn place_terminal(&mut self, at: usize, place: Rectangle<i32, Logical>) {
        let surface = self.terminals.panes[at].surface.clone();
        for (other, pane) in self.terminals.panes.iter_mut().enumerate() {
            if other == at {
                pane.place = place;
            } else if pane.surface == surface && !place.is_empty() {
                pane.place = Rectangle::default();
            }
        }
        for pane in &self.terminals.panes {
            let window = pane.terminal.as_ref().and_then(|its| its.window(self));
            if let Some(window) = window.filter(|window| self.windows.in_pane(window))
                && let Some(of) = self.windows.of_surface(&surface).cloned()
                && pane.surface == surface
            {
                self.windows.lay_in_pane(&window, &of, pane.place);
            }
        }
        self.changed.windows = true;
    }

    /// `window` shows for the first time. If it is the window of a Terminal
    /// that an app asked for, it lies in the app's now. Returns whether it is,
    /// and if so whether the person goes into it.
    pub fn terminal_shows(&mut self, window: &Window) -> Option<bool> {
        let surface = window.wl_surface()?.into_owned();
        if self.terminals.left.iter().any(|its| its.surface.as_ref() == Some(&surface)) {
            self.windows.leave_pane(window);
            return Some(false);
        }
        let pane = self.terminals.panes.iter().find(|pane| {
            pane.terminal.as_ref().is_some_and(|its| its.surface.as_ref() == Some(&surface))
        })?;
        let key = pane.terminal.as_ref()?.key;
        let Some(of) = self.windows.of_surface(&pane.surface).cloned() else {
            // The app's window went meanwhile, and the person went nowhere.
            self.windows.leave_pane(window);
            return Some(false);
        };
        self.windows.lay_in_pane(window, &of, pane.place);
        // Who pressed the key and typed on typed for the app.
        let goes_in =
            key.is_some() && key == self.clipboard.inputs.last_down() && self.active() == Some(&of);
        Some(goes_in && self.windows.showing(window))
    }

    /// The app asks for the line `text`, its number `number`, at the prompt of
    /// the Terminal in its pane `id`.
    fn lay_line(&mut self, id: &ObjectId, number: u32, text: CString, serial: u32) {
        let Some(pane) = self.terminals.pane(id) else { return };
        let (app, process, said) = (pane.app.clone(), pane.process, pane.said);
        let terminal = pane.terminal.as_ref();
        let object = terminal.and_then(|its| its.object.clone());
        let is_busy = terminal.is_some_and(|its| its.line.is_some());
        let window = terminal.and_then(|its| its.surface.clone());
        let window = window.and_then(|surface| self.windows.of_surface(&surface).cloned());
        // The shell looks whether the line has room in its window, and the app
        // can have a part of that lie off the screen.
        let is_seen = window.is_some_and(|window| self.windows.is_whole_on_screens(&window));
        let name = self.permissions.name_of(process).and_then(|name| CString::new(name).ok());
        let (Some(object), Some(name), State::Shown, true) = (object, name, said, is_seen) else {
            return self.terminals.answer(id, number, Answer::NotNow);
        };
        if !self.led_to(&app, process, serial) {
            return self.terminals.answer(id, number, Answer::NotNow);
        }
        if is_busy {
            return self.terminals.answer(id, number, Answer::Busy);
        }
        let Some(terminal) = self.terminals.of_object(&object) else { return };
        terminal.lines = terminal.lines.wrapping_add(1);
        let line = Line { number: terminal.lines, apps: number };
        terminal.line = Some(line);
        let words = [text, name].map(|words| Argument::Str(Some(Box::new(words))));
        let args = [Argument::Uint(line.number)].into_iter().chain(words);
        self.terminals.tell(&object, object::LAY, args);
    }

    /// The app asks for the Terminal of its pane `id` back from a window of
    /// its own.
    fn take_terminal_back(&mut self, id: &ObjectId, serial: u32) {
        let Some(pane) = self.terminals.pane(id) else { return };
        let (app, process, place) = (pane.app.clone(), pane.process, pane.place);
        let surface = pane.surface.clone();
        if pane.said != State::OwnWindow || !self.led_to(&app, process, serial) {
            return;
        }
        let Some(pane) = self.terminals.pane(id) else { return };
        let Some(terminal) = pane.terminal.as_ref().and_then(|its| its.surface.clone()) else {
            return;
        };
        let of = |surface: &WlSurface| self.windows.of_surface(surface).cloned();
        if let (Some(window), Some(of)) = (of(&terminal), of(&surface)) {
            self.windows.lay_in_pane(&window, &of, place);
            self.changed.windows = true;
        }
    }
}
