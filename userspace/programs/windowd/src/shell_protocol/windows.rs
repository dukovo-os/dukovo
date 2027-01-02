// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktopd is told of the windows, and what it has done with one
//! (`dukovo_shell_windows_v1`).
//!
//! Every window that is no dialog and no utility window has an object, as
//! long as it lives and is neither. A dialog counts for the window it is
//! of: that window is the one worked in while the dialog has the keyboard,
//! and was used when the dialog was.
//!
//! **What is sent.** What was said of each window is kept. Each time the
//! desktop settles after something changed, what is so is held against it
//! ([`settle`]), and what differs is sent before one `done`. Nothing is
//! sent, and nothing looked at, while nothing changed. Where a window is
//! and its title are said once for each frame that is drawn at the most
//! ([`Told::framed`]): a program that gives its window a thousand titles a
//! second, or a window that follows a fast mouse, makes no thousand
//! events.
//!
//! **What leaves a window** is its title and the application ID its
//! program gave it, both cut and without control characters, an elevated
//! program's as well: desktopd is a part of the desktop, and shows them as
//! windowd's own list does.
//!
//! **What is asked.** What raises a window or closes one is held to a
//! person's input ([`Shell::person_asked`]). The rest is what the window's
//! own menu does, by the same calls.

mod icons;
mod layouts;
mod switched;

use std::borrow::Cow;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use sysapi::time::monotonic_ns;
use window_protocols::shell::{
    Belongs as Kind, DESTROY, NAME_MOST, Progress, TITLE_MOST, WINDOW, manager, state, window,
    windows,
};
use window_protocols::title_bar;

use super::belongs::Belongs;
use super::serials::Use;
use super::{Desktopd, Fault, cleaned, screen_of, send, text_of};
use crate::consent::halves;
use crate::manager::{Asked, close};
use crate::shell::Shell;
use crate::starts::MINUTE_NS;
use crate::taskbar_protocol::{self, OnButton};
use crate::titlebar::TitleBar;
use crate::windows::Framed;
use crate::windows::desks::{Desk, Row};
use crate::windows::zones::Fills;

/// The most windows desktopd is told of, the ones that opened first: more
/// than a person can tell apart, and few enough that a program which opens
/// them without end costs the desktop nothing it feels.
const WINDOWS_MOST: usize = 512;

/// Where a window is: desktopd's object of its screen, the number of its
/// desktop, and its frame from the screen's corner.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    output: ObjectId,
    desktop: u32,
    at: (i32, i32),
    size: (u32, u32),
}

/// A window desktopd was told of, and what it was told.
#[derive(Debug)]
struct Shown {
    window: Window,
    /// Its object, until desktopd lets that go.
    object: Option<ObjectId>,
    belongs: Belongs,
    title: Option<String>,
    state: Option<u32>,
    place: Option<Place>,
    used: Option<u32>,
    /// The number of its group, or 0.
    group: u32,
    /// What its button shows, once it was told of anything.
    progress: Option<(Progress, u32)>,
    badge: Option<u32>,
}

/// The desktops of a screen as desktopd was told them: its object of the
/// screen, and the desktops.
type Desktops = (ObjectId, Row);

/// A screen of which desktopd has an object, with that object, the
/// screen's name and its area of the desktop.
struct Screen {
    output: ObjectId,
    name: String,
    area: Rectangle<i32, Logical>,
}

/// A window as it is, for what was said of it to be held against.
struct Now<'a> {
    framed: &'a Framed,
    state: u32,
    used: u64,
    /// What its button shows.
    on_button: OnButton,
    badge: u32,
}

/// What desktopd is told of the windows.
#[derive(Debug, Default)]
pub struct Told {
    /// Its object, while it is told.
    object: Option<ObjectId>,
    /// In the order they were told.
    windows: Vec<Shown>,
    desktops: Vec<Desktops>,
    offers: Vec<layouts::Offer>,
    /// Whether what is so is to be looked at though no window changed.
    stale: bool,
    /// Whether the launchers, or what a program calls itself, changed.
    owners_stale: bool,
    /// Whether a title or a place was said since the last frame, and
    /// whether another waits for the next.
    paced: bool,
    waits: bool,
}

impl Told {
    /// desktopd has another object of a screen than before: it can be told
    /// what is there.
    pub fn output_bound(&mut self) {
        self.stale = true;
    }

    /// The windows may belong to others than was said.
    pub fn owners_changed(&mut self) {
        (self.stale, self.owners_stale) = (true, true);
    }

    /// A frame is drawn. Returns whether something waited for that to be
    /// said.
    pub fn framed(&mut self) -> bool {
        self.paced = false;
        let waited = core::mem::take(&mut self.waits);
        self.stale |= waited;
        waited
    }

    /// The window whose object is `object`.
    pub(super) fn window(&self, object: &ObjectId) -> Option<Window> {
        let its = |shown: &&Shown| shown.object.as_ref() == Some(object);
        self.windows.iter().find(its).map(|shown| shown.window.clone())
    }
}

/// How a window that belongs to `belongs` is told: the kind, the text and
/// whether it is elevated.
fn words_of(belongs: &Belongs) -> (Kind, &str, bool) {
    match belongs {
        Belongs::Launcher(id) => (Kind::Launcher, id, false),
        Belongs::Program { application, elevated } => (Kind::Program, application, *elevated),
    }
}

/// `text` as an argument of an event. A text of a program's holds no NUL
/// once it is [`cleaned`].
fn text(text: &str) -> super::Arg {
    let text = std::ffi::CString::new(text).unwrap_or_default();
    Argument::Str(Some(Box::new(text)))
}

/// A number of windowd's own as an event carries it: the largest there is
/// for one that is too large, or 0 for one below that.
fn number(number: impl TryInto<u32>, or: u32) -> u32 {
    number.try_into().unwrap_or(or)
}

/// The bits of how `framed` is, but for who has the keyboard.
fn state_of(shell: &Shell, framed: &Framed) -> u32 {
    let hints = TitleBar::of(&framed.window).hints();
    let fills = match framed.fills() {
        Fills::Nothing => 0,
        Fills::All => state::MAXIMIZED,
        Fills::Screen => state::FULLSCREEN,
        Fills::Zone(_) => state::SNAPPED,
    };
    let bits = [
        (framed.minimized(), state::MINIMIZED),
        (framed.stuck(), state::STUCK),
        (framed.paused(), state::PAUSED),
        (shell.windows.private(&framed.window), state::PRIVATE),
        (shell.windows.kept_out(&framed.window), state::KEPT_OUT),
        (hints.edited, state::EDITED),
        (framed.everywhere(), state::EVERYWHERE),
        (framed.fixed(), state::FIXED),
        (framed.behind(), state::BEHIND),
        (taskbar_protocol::of(&framed.window).attention, state::ATTENTION),
    ];
    bits.into_iter().filter(|(on, _)| *on).fold(fills, |bits, (_, bit)| bits | bit)
}

/// Whether `framed` is a window desktopd is told of: one that is no dialog
/// and that its program calls no utility window.
pub fn is_listed(framed: &Framed) -> bool {
    let utility = || TitleBar::of(&framed.window).hints().kind == title_bar::Kind::Utility;
    framed.dialog_of().is_none() && !utility()
}

/// The windows desktopd is told of, as they are.
fn listed(shell: &Shell) -> Vec<Now<'_>> {
    let worked_in = |framed: &Framed| shell.active() == Some(&framed.window);
    let bit = |framed: &Framed| if worked_in(framed) { state::ACTIVE } else { 0 };
    let opened = shell.windows.opened();
    let now = |framed| Now {
        framed,
        state: state_of(shell, framed) | bit(framed),
        used: framed.last_used(),
        on_button: taskbar_protocol::of(&framed.window),
        badge: shell.badges.of(&framed.window),
    };
    let mut listed: Vec<Now<'_>> =
        opened.iter().filter(|framed| is_listed(framed)).map(now).collect();
    for dialog in opened {
        let Some(mut of) = dialog.dialog_of() else { continue };
        while let Some(parent) = shell.windows.parent(of) {
            of = parent;
        }
        if let Some(now) = listed.iter_mut().find(|now| now.framed.window == *of) {
            now.used = now.used.max(dialog.last_used());
            now.state |= bit(dialog);
            if taskbar_protocol::of(&dialog.window).attention {
                now.state |= state::ATTENTION;
            }
        }
    }
    listed
}

/// The screens desktopd, the program `client`, has an object of.
fn screens(shell: &Shell, client: &Client) -> Vec<Screen> {
    let space = &shell.windows.space;
    let bound = |screen: &Output| {
        let output = screen.client_outputs(client).next()?.id();
        Some(Screen { output, name: screen.name(), area: space.output_geometry(screen)? })
    };
    space.outputs().filter_map(bound).collect()
}

/// Where `framed` is, if desktopd has an object of its screen.
fn place_of(framed: &Framed, screens: &[Screen]) -> Option<Place> {
    let screen = screens.iter().find(|screen| screen.name == framed.screen())?;
    let frame = framed.frame();
    let at = frame.loc - screen.area.loc;
    Some(Place {
        output: screen.output.clone(),
        desktop: number(framed.desk(), u32::MAX),
        at: (at.x, at.y),
        size: (number(frame.size.w, 0), number(frame.size.h, 0)),
    })
}

impl Shown {
    /// Says of the window `now` what desktopd was not told: a title or a
    /// place that it was told another of waits for the next frame while
    /// `paced`. Returns whether something was said, whether that was a
    /// title or a place, and whether one waits.
    fn say(
        &mut self,
        display: &DisplayHandle,
        now: &Now<'_>,
        screens: &[Screen],
        paced: bool,
    ) -> (bool, bool, bool) {
        let Some(object) = &self.object else { return (false, false, false) };
        let (mut said, mut drawn, mut waits) = (false, false, false);
        let mut tell = |opcode, args: Vec<super::Arg>| {
            send(display, object, opcode, args);
            said = true;
        };
        let title: Cow<'_, str> = cleaned(now.framed.title(), TITLE_MOST);
        if self.title.as_deref() != Some(&*title) {
            if paced && self.title.is_some() {
                waits = true;
            } else {
                tell(window::TITLE, vec![text(&title)]);
                (self.title, drawn) = (Some(title.into_owned()), true);
            }
        }
        if self.state != Some(now.state) {
            tell(window::STATE, vec![Argument::Uint(now.state)]);
            self.state = Some(now.state);
        }
        let place = place_of(now.framed, screens);
        if let Some(place) = place.filter(|place| self.place.as_ref() != Some(place)) {
            if paced && self.place.is_some() {
                waits = true;
            } else {
                let args = vec![
                    Argument::Object(place.output.clone()),
                    Argument::Uint(place.desktop),
                    Argument::Int(place.at.0),
                    Argument::Int(place.at.1),
                    Argument::Uint(place.size.0),
                    Argument::Uint(place.size.1),
                ];
                tell(window::PLACE, args);
                (self.place, drawn) = (Some(place), true);
            }
        }
        let used = number(now.used, u32::MAX);
        if self.used != Some(used) {
            tell(window::USED, vec![Argument::Uint(used)]);
            self.used = Some(used);
        }
        let (told_more, drew, wait_more) = self.say_on_button(display, now, paced);
        (said | told_more, drawn | drew, waits | wait_more)
    }

    /// As [`Shown::say`], of what the window's button on the taskbar shows.
    /// Nothing of that is said of a window that never had any.
    fn say_on_button(
        &mut self,
        display: &DisplayHandle,
        now: &Now<'_>,
        paced: bool,
    ) -> (bool, bool, bool) {
        let Some(object) = &self.object else { return (false, false, false) };
        let (mut said, mut waits) = (false, false);
        let progress = now.on_button.progress;
        if self.progress.unwrap_or_default() != progress {
            if paced && self.progress.is_some() {
                waits = true;
            } else {
                let (kind, done) = progress;
                let args = vec![Argument::Uint(kind as u32), Argument::Uint(done)];
                send(display, object, window::PROGRESS, args);
                (self.progress, said) = (Some(progress), true);
            }
        }
        if self.badge.unwrap_or(0) != now.badge {
            if paced && self.badge.is_some() {
                waits = true;
            } else {
                send(display, object, window::BADGE, vec![Argument::Uint(now.badge)]);
                (self.badge, said) = (Some(now.badge), true);
            }
        }
        (said, said, waits)
    }

    /// Says who the window belongs to.
    fn say_belongs(&self, display: &DisplayHandle) {
        let Some(object) = &self.object else { return };
        let (kind, app, elevated) = words_of(&self.belongs);
        let args = [Argument::Uint(kind as u32), text(app), Argument::Uint(u32::from(elevated))];
        send(display, object, window::IDENTITY, args);
    }
}

impl Told {
    /// Tells desktopd, whose object is `list`, of the window `window`, which
    /// it was not told of.
    fn open(&mut self, shell: &Shell, list: &ObjectId, client: ClientId, window: &Window) -> bool {
        let Some(surface) = window.wl_surface() else { return false };
        let handle = shell.desktopd.display.backend_handle();
        let made = handle.create_object::<Shell>(client, &WINDOW, WINDOW.version, Arc::new(OfOne));
        // desktopd is gone, which is found before anything more is said.
        let Ok(object) = made else { return false };
        send(&shell.desktopd.display, list, windows::WINDOW, [Argument::NewId(object.clone())]);
        if let Some(framed) = shell.windows.framed(window) {
            let [high, low] = halves(framed.number());
            send(&shell.desktopd.display, &object, window::NUMBER, [high, low]);
        }
        let shown = Shown {
            window: window.clone(),
            object: Some(object),
            belongs: shell.belongs(&surface),
            title: None,
            state: None,
            place: None,
            used: None,
            group: 0,
            progress: None,
            badge: None,
        };
        shown.say_belongs(&shell.desktopd.display);
        self.windows.push(shown);
        true
    }

    /// Takes the windows that are not in `listed` any more off what
    /// desktopd is told of. Returns whether there was one.
    fn close_gone(&mut self, display: &DisplayHandle, listed: &[Now<'_>]) -> bool {
        let before = self.windows.len();
        self.windows.retain(|shown| {
            let stays = listed.iter().any(|now| now.framed.window == shown.window);
            if let Some(object) = shown.object.as_ref().filter(|_| !stays) {
                send(display, object, window::CLOSED, []);
            }
            stays
        });
        self.windows.len() != before
    }

    /// Says anew who each window belongs to, where that is another than
    /// was said. Returns whether one is.
    fn say_owners(&mut self, shell: &Shell) -> bool {
        let mut said = false;
        for shown in &mut self.windows {
            let Some(surface) = shown.window.wl_surface() else { continue };
            let belongs = shell.belongs(&surface);
            if shown.belongs != belongs {
                shown.belongs = belongs;
                shown.say_belongs(&shell.desktopd.display);
                said = true;
            }
        }
        said
    }

    /// Says which desktops each of `screens` has and which shows, where
    /// that is not what was said. Returns whether anything was.
    fn say_desktops(&mut self, shell: &Shell, list: &ObjectId, screens: &[Screen]) -> bool {
        let mut said = false;
        self.desktops.retain(|(told, ..)| screens.iter().any(|screen| screen.output == *told));
        for Screen { output, name, .. } in screens {
            let row = shell.windows.desks().row(name);
            let now = (output.clone(), row);
            if self.desktops.contains(&now) {
                continue;
            }
            self.desktops.retain(|(told, ..)| told != output);
            let numbers = row.numbers().iter().flat_map(|number| number.to_ne_bytes()).collect();
            let args = [
                Argument::Object(output.clone()),
                Argument::Array(Box::new(numbers)),
                Argument::Uint(number(row.shown(), 0)),
            ];
            send(&shell.desktopd.display, list, windows::DESKTOPS, args);
            self.desktops.push(now);
            said = true;
        }
        said
    }

    /// Tells desktopd what is so and was not said.
    fn settle(&mut self, shell: &Shell) {
        let display = &shell.desktopd.display;
        let Some(list) = self.object.clone() else { return };
        let Ok(client) = display.get_client(list.clone()) else { return };
        let (listed, screens) = (listed(shell), screens(shell, &client));
        let mut said = self.close_gone(display, &listed);
        if core::mem::take(&mut self.owners_stale) {
            said |= self.say_owners(shell);
        }
        let (paced, mut drawn, mut waits) = (self.paced, false, false);
        for now in &listed {
            let window = &now.framed.window;
            let known = self.windows.iter().position(|shown| shown.window == *window);
            let at = known.unwrap_or(self.windows.len());
            if known.is_none()
                && (at == WINDOWS_MOST || !self.open(shell, &list, client.id(), window))
            {
                continue;
            }
            let did = self.windows[at].say(display, now, &screens, paced);
            said |= self.windows[at].say_group(display, shell.windows.group_of(window));
            (said, drawn, waits) = (said | did.0, drawn | did.1, waits | did.2);
        }
        said |= self.say_desktops(shell, &list, &screens);
        said |= self.say_arranged(shell, &list, &screens);
        (self.paced, self.waits) = (paced | drawn, waits);
        if said {
            send(display, &list, windows::DONE, []);
        }
    }
}

/// Tells desktopd what `changed` of the windows since it was last told, if
/// it asked to be told and anything did.
pub fn settle(shell: &mut Shell, changed: bool) {
    let told = &mut shell.desktopd.windows;
    if told.object.is_none() || !(core::mem::take(&mut told.stale) || changed) {
        return;
    }
    let mut told = core::mem::take(told);
    told.settle(shell);
    shell.desktopd.windows = told;
}

/// Makes the object `object`, through which desktopd is told.
pub fn get(shell: &mut Shell, object: ObjectId) -> Result<Arc<dyn ObjectData<Shell>>, Fault> {
    let desktopd = &mut shell.desktopd;
    if desktopd.windows.object.is_some() || !desktopd.is_its(&object) {
        return Err(Fault(manager::ALREADY, c"the desktop is told of the windows already"));
    }
    desktopd.windows = Told { object: Some(object), stale: true, ..Told::default() };
    shell.windows.ask_icons_anew();
    Ok(Arc::new(OfAll))
}

impl Desktopd {
    /// Something desktopd asked for is not done: `why` is in the log, once a
    /// minute at the most.
    pub fn pass_over(&mut self, why: &str) {
        let (now, said) = (monotonic_ns(), &mut self.passed_over);
        if said.is_none_or(|at| now.saturating_sub(at) >= MINUTE_NS) {
            *said = Some(now);
            crate::log::say(why);
        }
    }
}

impl Shell {
    /// Whether a person did what led desktopd to ask, with `serial`, to
    /// have `what` done. That it is passed over for want of one is said in
    /// the log, once a minute at the most.
    pub(super) fn person_has(&mut self, serial: u32, spent_on: Use, what: &str) -> bool {
        if self.person_asked(serial, spent_on) {
            return true;
        }
        let why = format!("the desktop asked to {what} without the person's input");
        self.desktopd.pass_over(&why);
        false
    }

    /// Does the request `opcode` with `args` for `window`.
    fn do_with(
        &mut self,
        handle: &Handle,
        window: &Window,
        opcode: u16,
        args: &[Argument<ObjectId, OwnedFd>],
    ) {
        match (opcode, args) {
            (window::ACTIVATE, &[Argument::Uint(serial)]) => {
                if self.person_carried() || self.person_has(serial, Use::Request, "raise a window")
                {
                    self.go_to(window);
                }
            }
            (window::MINIMIZE, []) => self.minimize(window),
            (window::MAXIMIZE, &[Argument::Uint(on)]) => {
                // A window that fills its screen is its program's to put
                // back, as in the menu.
                match (on != 0, self.windows.fills(window)) {
                    (_, Fills::Screen) => {}
                    (true, _) => self.windows.maximize(window),
                    (false, _) => self.windows.restore(window),
                }
            }
            (window::CLOSE, &[Argument::Uint(serial)]) => {
                if self.person_has(serial, Use::Closing, "close a window") {
                    close(self, window);
                }
            }
            (
                window::OPEN_MENU,
                [
                    Argument::Object(output),
                    Argument::Int(x),
                    Argument::Int(y),
                    Argument::Uint(serial),
                ],
            ) => {
                let area = screen_of(handle, output)
                    .and_then(|screen| self.windows.space.output_geometry(&screen));
                if let Some(area) = area
                    && self.person_has(*serial, Use::Request, "open a window's menu")
                {
                    // A place off the screen is brought onto it.
                    let within = |at: i32, room: i32| at.clamp(0, (room - 1).max(0));
                    let at = (within(*x, area.size.w), within(*y, area.size.h));
                    self.asked.push(Asked::Menu(window.clone(), area.loc + Point::from(at)));
                }
            }
            (window::MOVE_TO, [Argument::Object(output), Argument::Uint(desk)]) => {
                if let Some(screen) = screen_of(handle, output) {
                    self.windows.move_to_desk(window, &screen.name(), *desk as usize);
                    self.pass_on();
                }
            }
            (window::SHOW_EVERYWHERE, &[Argument::Uint(on)]) => {
                self.windows.show_everywhere(window, on != 0);
                self.pass_on();
            }
            (window::PEEK, &[Argument::Uint(0)]) => self.windows.peek_no_more(window),
            (window::PEEK, &[Argument::Uint(_)]) => self.windows.peek(window),
            _ => {}
        }
        self.changed.windows = true;
    }
}

/// desktopd's object for all of the windows.
#[derive(Debug)]
struct OfAll;

impl ObjectData<Shell> for OfAll {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let Message { sender_id: sender, opcode, args } = request;
        // The object of a desktopd that another took the place of asks for
        // nothing any more.
        if shell.desktopd.windows.object.as_ref() != Some(&sender) {
            return None;
        }
        if let windows::SET_ICON | windows::NO_ICON = opcode {
            if let Err(fault) = shell.take_icon(opcode, args) {
                fault.post(handle, sender);
            }
            return None;
        }
        match (opcode, &args[..]) {
            (windows::CLEAR, &[Argument::Uint(serial)]) => {
                if shell.person_carried()
                    || shell.person_has(serial, Use::Request, "clear the desk")
                {
                    shell.clear_desk();
                }
            }
            (
                windows::SHOW_DESKTOP,
                [Argument::Object(output), Argument::Uint(desk), Argument::Uint(serial)],
            ) => {
                let moved = shell.person_scrolled() || shell.person_carried();
                if (moved || shell.person_has(*serial, Use::Request, "go to a desktop"))
                    && let Some(screen) = screen_of(handle, output)
                {
                    shell.change_desks(&screen.name(), Desk::Show(*desk as usize), None);
                }
            }
            (windows::ADD_DESKTOP, [Argument::Object(output)]) => {
                if let Some(screen) = screen_of(handle, output) {
                    shell.change_desks(&screen.name(), Desk::Append, None);
                }
            }
            (windows::CLOSE_DESKTOP, [Argument::Object(output), Argument::Uint(desk)]) => {
                if let Some(screen) = screen_of(handle, output) {
                    shell.change_desks(&screen.name(), Desk::CloseAt(*desk as usize), None);
                }
            }
            (
                windows::MOVE_DESKTOP,
                [Argument::Object(output), Argument::Uint(desk), Argument::Uint(to)],
            ) => {
                if let Some(screen) = screen_of(handle, output) {
                    let carry = Desk::Carry(*desk as usize, *to as usize);
                    shell.change_desks(&screen.name(), carry, None);
                }
            }
            (
                windows::NAME_DESKTOP,
                [Argument::Object(output), Argument::Uint(desk), Argument::Str(Some(name))],
            ) => match text_of(name, NAME_MOST) {
                Ok(name) => {
                    if let Some(screen) = screen_of(handle, output) {
                        shell.windows.call_desk(&screen.name(), *desk as usize, name);
                    }
                }
                Err(fault) => fault.post(handle, sender),
            },
            (windows::LOOK_THROUGH, [Argument::Object(output), Argument::Uint(through)]) => {
                if let Some(screen) = screen_of(handle, output) {
                    shell.windows.look_through(&screen.name(), *through != 0);
                    shell.changed.windows = true;
                }
            }
            // `destroy` is told of in `destroyed`.
            _ => shell.lay(handle, opcode, &args),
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
        if shell.desktopd.windows.object == Some(object) {
            shell.desktopd.windows = Told::default();
            // What it asked of them for as long as it wants is over with it.
            shell.windows.look_no_more();
            shell.changed.windows = true;
        }
    }
}

/// desktopd's object for one of them.
#[derive(Debug)]
struct OfOne;

impl ObjectData<Shell> for OfOne {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let Message { sender_id: sender, opcode, args } = request;
        // A window that is gone, which desktopd may not have read yet, has
        // nothing done with it.
        if opcode != DESTROY
            && let Some(window) = shell.desktopd.windows.window(&sender)
        {
            shell.do_with(handle, &window, opcode, &args);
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
        // The window stays known: it is not told of again.
        let its = |shown: &&mut Shown| shown.object.as_ref() == Some(&object);
        if let Some(shown) = shell.desktopd.windows.windows.iter_mut().find(its) {
            shown.object = None;
            shell.windows.peek_no_more(&shown.window);
            shell.changed.windows = true;
        }
    }
}
