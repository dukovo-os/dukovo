// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd does for desktopd(8), which draws the taskbar, the Super
//! menu and the desktop's other panels (`dukovo_shell_v1`, ADR 1202).
//!
//! **Who is offered it.** Only the connection windowd made for the
//! desktopd it started itself ([`crate::desktop_program`]). A program that
//! connects to the desktop, whatever it calls itself, is not offered the
//! global and cannot bind it.
//!
//! **The parts.** [`surfaces`] has the panels: where they lie, what they
//! keep free of windows and which has the keyboard. [`wallpaper`] has the
//! pictures behind the windows. [`windows`] tells of the programs'
//! windows and does what is asked of one, [`keys`] passes on the keys that
//! are the desktop's own, [`area`] leaves it the notifications and the mark
//! of the AI clients, [`shots`] the bar of the pictures of the screen, and
//! [`launch`] has apps started. What a person has to
//! have asked for is held to that by [`serials`]. Whose a window is
//! comes from [`belongs`], and [`cleared`] is the desk that is cleared.
//! [`copies`] is what the person copied, which desktopd keeps, and
//! [`scenes`] has the windows of a screen elsewhere for a view of the
//! desktop's.
//!
//! **When desktopd is gone or hangs,** windowd goes on: it keeps the
//! pictures, forgets the panels, shows the notifications and the mark
//! again, and does itself what it can for the keys. desktopd is asked now
//! and then whether it runs ([`Alive`]).

use std::borrow::Cow;
use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::Arc;

use smithay::output::Output;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use sysapi::time::monotonic_ns;
use window_protocols::shell::{MANAGER, SAID_MOST, Shot, manager, session};

use self::serials::Use;
use crate::clients::{Peer, Serves};
use crate::screen_picture;
use crate::shell::Shell;
use crate::starts::MINUTE_NS;

pub mod area;
pub mod belongs;
pub mod cleared;
pub mod copies;
pub mod keys;
pub mod launch;
pub mod pixels;
pub mod scenes;
pub mod serials;
pub mod shots;
pub mod started;
pub mod surfaces;
pub mod wallpaper;
pub mod windows;

/// How long desktopd may take to say that it runs before what waits for it
/// is windowd's: as long as a person waits for a key without pressing it
/// again.
pub const HANGS_NS: u64 = 1_000_000_000;

/// An argument of an event.
type Arg = Argument<ObjectId, RawFd>;

/// What desktopd did wrong, which ends its connection: the error's number
/// in the object's interface, and what is said with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault(pub u32, pub &'static std::ffi::CStr);

impl Fault {
    /// Ends the connection of `sender` for it.
    fn post(self, handle: &Handle, sender: ObjectId) {
        handle.post_error(sender, self.0, self.1.to_owned());
    }
}

/// `text`, a text of desktopd's, if it is UTF-8 of at most `most` bytes
/// with no control character.
fn text_of(text: &CString, most: usize) -> Result<&str, Fault> {
    let text = text.to_str().ok().filter(|text| text.len() <= most);
    text.filter(|text| !text.chars().any(char::is_control))
        .ok_or(Fault(manager::BAD_TEXT, c"a text is too long or holds a control character"))
}

/// `text`, a text of a program's, as desktopd is told it: without its
/// control characters, and cut at `most` bytes, on a character's edge.
fn cleaned(text: &str, most: usize) -> Cow<'_, str> {
    if text.chars().any(char::is_control) {
        let mut kept: String = text.chars().filter(|c| !c.is_control()).collect();
        kept.truncate(kept.floor_char_boundary(most));
        return Cow::Owned(kept);
    }
    Cow::Borrowed(&text[..text.floor_char_boundary(most)])
}

/// The screen that desktopd's object `output` stands for, if it is there.
fn screen_of(handle: &Handle, output: &ObjectId) -> Option<Output> {
    let display = DisplayHandle::from(handle.clone());
    Output::from_resource(&WlOutput::from_id(&display, output.clone()).ok()?)
}

/// Whether desktopd runs, by its answers to `ping`.
#[derive(Debug, Default)]
struct Alive {
    /// The last serial asked with, and when.
    last: u32,
    last_ns: u64,
    /// When the ping that waits for its answer was sent. A desktopd that has
    /// not bound its manager owes that as if it had been asked.
    asked_ns: Option<u64>,
    /// When the last ping it answered was sent: it has read what it was sent
    /// before.
    ran_ns: u64,
}

/// What windowd does for desktopd.
#[derive(Debug)]
pub struct Desktopd {
    display: DisplayHandle,
    /// desktopd's manager, while it is there.
    object: Option<ObjectId>,
    /// The program that it is of.
    program: Option<ClientId>,
    /// The bits of the event `session`.
    session: u32,
    /// Whether the session is new and no desktopd has been in it.
    new: bool,
    alive: Alive,
    /// What the person did that led to something already, whichever object
    /// asked for it.
    spent: serials::Spent,
    /// When the log last said that something was asked for without the
    /// person.
    passed_over: Option<u64>,
    /// Its panels.
    pub surfaces: surfaces::Surfaces,
    /// The pictures behind the windows.
    pub wallpapers: wallpaper::Wallpapers,
    /// What it is told of the windows.
    pub windows: windows::Told,
    /// Its object for the keys, while it takes them.
    pub keys: keys::Taken,
    /// Its object for the notification area, while it shows that.
    area: area::Area,
    /// Its object for the bar of the pictures of the screen.
    shots: shots::Shots,
    /// The apps it asked to have started.
    pub launches: launch::Launches,
    /// The folder of the person's own launchers where it is not below the
    /// home folder that the environment names, for a test.
    pub own_launchers: Option<std::path::PathBuf>,
    /// What windows are told apart by, and whether it changed since the
    /// title bars were looked over for it.
    pub owners: belongs::Owners,
    owners_new: bool,
    /// What it is told of the copies.
    pub copies: copies::Copies,
    /// Its views, which have windows elsewhere than in their places.
    scenes: scenes::Made,
}

/// Sends the event `opcode` of `object` with `args`. An object whose
/// program is gone hears nothing.
fn send(
    display: &DisplayHandle,
    object: &ObjectId,
    opcode: u16,
    args: impl IntoIterator<Item = Arg>,
) {
    let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
    let _ = display.backend_handle().send_event(event);
}

impl Desktopd {
    /// No desktopd has connected to `display` yet.
    pub fn new(display: &DisplayHandle) -> Desktopd {
        Desktopd {
            display: display.clone(),
            object: None,
            program: None,
            session: 0,
            new: false,
            alive: Alive::default(),
            spent: serials::Spent::default(),
            passed_over: None,
            surfaces: surfaces::Surfaces::default(),
            wallpapers: wallpaper::Wallpapers::default(),
            windows: windows::Told::default(),
            keys: keys::Taken::default(),
            area: area::Area::default(),
            shots: shots::Shots::default(),
            launches: launch::Launches::default(),
            own_launchers: None,
            owners: belongs::Owners::default(),
            copies: copies::Copies::default(),
            owners_new: false,
            scenes: scenes::Made::default(),
        }
    }

    /// Tells desktopd the event `opcode` of its manager, if it is there.
    pub fn tell(&self, opcode: u16, args: impl IntoIterator<Item = Arg>) {
        if let Some(object) = &self.object {
            send(&self.display, object, opcode, args);
        }
    }

    /// The windows may belong to others than before.
    pub fn owners_changed(&mut self) {
        self.windows.owners_changed();
        self.owners_new = true;
    }

    /// Whether desktopd is there: it has bound its manager.
    pub fn is_there(&self) -> bool {
        self.object.is_some()
    }

    /// The program desktopd is, while it is there.
    pub fn program(&self) -> Option<&ClientId> {
        self.program.as_ref()
    }

    /// Whether the session is `new`: the person signed in, and this is its
    /// first window server.
    pub fn set_new(&mut self, new: bool) {
        self.new = new;
    }

    /// The session is `locked`, has the machine's screens (`front`), or
    /// signs out (`leaves`): desktopd is told what changed.
    pub fn session_is(&mut self, locked: bool, front: bool, leaves: bool) {
        let bit = |on: bool, bit: u32| if on { bit } else { 0 };
        let now = bit(locked, session::LOCKED)
            | bit(front, session::FRONT)
            | bit(self.new, session::NEW)
            | bit(leaves, session::SIGNING_OUT);
        if now != self.session {
            self.session = now;
            self.tell(manager::SESSION, [Argument::Uint(now)]);
        }
    }

    /// Asks desktopd at `now_ns` whether it runs, unless it was asked and
    /// has not answered.
    pub fn ask_alive(&mut self, now_ns: u64) {
        if self.is_there() && self.alive.asked_ns.is_none() {
            self.alive.last = self.alive.last.wrapping_add(1);
            (self.alive.last_ns, self.alive.asked_ns) = (now_ns, Some(now_ns));
            self.tell(manager::PING, [Argument::Uint(self.alive.last)]);
        }
    }

    /// Asks desktopd at `now_ns` whether it runs, if it was not asked for a
    /// minute. Returns whether it was asked.
    pub fn ask_each_minute(&mut self, now_ns: u64) -> bool {
        let due = self.is_there() && now_ns.saturating_sub(self.alive.last_ns) >= MINUTE_NS;
        if due {
            self.ask_alive(now_ns);
        }
        due
    }

    /// A desktopd that was started owes its first word, as if it had been
    /// asked at `since_ns`: one that never binds its manager hangs too.
    pub fn starts(&mut self, since_ns: u64) {
        self.alive.asked_ns = Some(since_ns);
    }

    /// Since when desktopd owes an answer to whether it runs.
    pub fn owes_since(&self) -> Option<u64> {
        self.alive.asked_ns
    }

    /// Until when desktopd is known to have read what it was sent.
    pub fn ran_ns(&self) -> u64 {
        self.alive.ran_ns
    }

    /// Whether desktopd is there at `now_ns` and does not hang: it has not
    /// owed an answer for [`HANGS_NS`].
    pub fn runs(&self, now_ns: u64) -> bool {
        let hangs = |since: u64| now_ns.saturating_sub(since) >= HANGS_NS;
        self.is_there() && !self.owes_since().is_some_and(hangs)
    }

    /// desktopd answered the ping `serial`.
    fn answered(&mut self, serial: u32) {
        if self.owes_since().is_none() || serial != self.alive.last {
            return;
        }
        self.alive.ran_ns = self.alive.asked_ns.take().unwrap_or_default();
        self.area.answered();
        // A key that was sent after that ping is not answered for yet.
        if let Some(at_ns) = self.keys.answered() {
            self.ask_alive(at_ns);
        }
    }

    /// Whether `object` is of the desktopd that is heard, and not of one
    /// that another took the place of.
    fn is_its(&self, object: &ObjectId) -> bool {
        self.object.as_ref().is_some_and(|own| own.same_client_as(object))
    }

    /// desktopd bound its manager `object`.
    fn bound(&mut self, object: ObjectId, program: ClientId) {
        // What the desktopd of before was told is not what this one was.
        self.unbound();
        self.windows = windows::Told::default();
        self.copies = copies::Copies::default();
        self.object = Some(object);
        self.program = Some(program);
        // It reads its files first, and is asked in a while.
        self.alive.last_ns = monotonic_ns();
        self.tell(manager::SESSION, [Argument::Uint(self.session)]);
    }

    /// desktopd let its manager go, or ended.
    fn unbound(&mut self) {
        // What opens with the session opened for the one that is gone.
        if self.object.take().is_some() {
            self.new = false;
            self.session &= !session::NEW;
        }
        self.program = None;
        self.alive.asked_ns = None;
        self.keys.lost();
        self.area.lost();
        self.shots.lost();
        self.scenes.lost();
        self.launches.let_go();
    }
}

impl Shell {
    /// Whether `serial` stands for something the person did in the desktop
    /// in the last second and that is still good for `what`. It is spent
    /// on that with the answer.
    pub fn person_asked(&mut self, serial: u32, what: Use) -> bool {
        let Desktopd { program, spent, .. } = &mut self.desktopd;
        let inputs = &self.clipboard.inputs;
        program
            .as_ref()
            .is_some_and(|program| spent.take(inputs, program, serial, what, monotonic_ns()))
    }

    /// When the person did in the desktop what `serial` stands for, which was
    /// in the second before `now_ns`. What they do in a program from then on
    /// says that they went on there, also before the desktop asked.
    pub fn person_asked_at(&self, serial: u32, now_ns: u64) -> u64 {
        let inputs = &self.clipboard.inputs;
        let at = self.desktopd.program.as_ref().and_then(|program| match serial {
            serials::ACT => inputs.brought_at(program, now_ns),
            _ => inputs.carried_at(program, serial, now_ns),
        });
        at.unwrap_or(now_ns)
    }

    /// The person turned the wheel, or scrolled, over `surface`: noted where
    /// that is the desktop's, which alone has a use for it.
    pub fn scrolled_over(&mut self, surface: Option<&WlSurface>) {
        let its = surface.filter(|surface| self.desktopd.is_its(&surface.id()));
        if let Some(program) = self.desktopd.program.as_ref().filter(|_| its.is_some()) {
            self.clipboard.inputs.scrolled(program, monotonic_ns());
        }
    }

    /// Whether they did so in the last second, for a step that has led to
    /// nothing yet. It is spent with the answer.
    pub fn person_scrolled(&mut self) -> bool {
        let inputs = &mut self.clipboard.inputs;
        let program = self.desktopd.program.as_ref();
        program.is_some_and(|program| inputs.take_scroll(program, monotonic_ns()))
    }

    /// The person carries a drag over `surface`: noted where that is the
    /// desktop's, whose buttons bring a window up for a drop.
    pub fn carried_over(&mut self, surface: Option<&WlSurface>) {
        let its = surface.filter(|surface| self.desktopd.is_its(&surface.id()));
        if let Some(program) = self.desktopd.program.as_ref().filter(|_| its.is_some()) {
            self.clipboard.inputs.carried(program, monotonic_ns());
        }
    }

    /// Whether they did so in the last second, for a step that has led to
    /// nothing yet. It is spent with the answer.
    pub fn person_carried(&mut self) -> bool {
        let inputs = &mut self.clipboard.inputs;
        let program = self.desktopd.program.as_ref();
        program.is_some_and(|program| inputs.take_carried(program, monotonic_ns()))
    }
}

/// The global, and desktopd's bound manager.
#[derive(Debug)]
struct Offer;

/// Offers the manager on `display`, to the desktopd windowd started and to
/// no other program. The global stays for as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&MANAGER, MANAGER.version, Arc::new(Offer))
}

impl GlobalHandler<Shell> for Offer {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        data.downcast_ref::<Peer>().is_some_and(|peer| peer.serves() == Some(Serves::Desktop))
    }

    fn bind(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        _global: GlobalId,
        object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        // The desktopd of before may not have been let go of yet: the
        // newer one is the one that is heard. One that binds twice is
        // wrong in more than this.
        if shell.desktopd.program.as_ref() == Some(&client) {
            Fault(manager::ALREADY, c"the manager is bound already").post(handle, object);
        } else {
            shell.desktopd.bound(object, client);
            shell.join_the_desktop();
        }
        self
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let Message { sender_id: sender, opcode, args } = request;
        let mut args = args.into_iter();
        // The backend has held the arguments to the table.
        let done = match (opcode, args.next()) {
            (manager::GET_SHELL_SURFACE, Some(Argument::NewId(object))) => {
                let (surface, output, layer, name) =
                    (args.next(), args.next(), args.next(), args.next());
                let (
                    Some(Argument::Object(surface)),
                    Some(Argument::Object(output)),
                    Some(Argument::Uint(layer)),
                    Some(Argument::Str(Some(name))),
                ) = (surface, output, layer, name)
                else {
                    return None;
                };
                let output = screen_of(handle, &output);
                let asked = surfaces::Asked { surface, output, layer, name: &name };
                surfaces::get(shell, handle, object, asked).map(Some)
            }
            (manager::GET_WINDOWS, Some(Argument::NewId(object))) => {
                windows::get(shell, object).map(Some)
            }
            (manager::GET_KEYS, Some(Argument::NewId(object))) => {
                keys::get(shell, object).map(Some)
            }
            (manager::GET_AREA, Some(Argument::NewId(object))) => {
                area::get(shell, object).map(Some)
            }
            (manager::ACT, Some(Argument::Uint(serial))) => {
                shell.act_for_client(serial);
                Ok(None)
            }
            (manager::GET_SHOTS, Some(Argument::NewId(object))) => {
                shots::get(shell, object).map(Some)
            }
            (manager::GET_SCENE, Some(Argument::NewId(object))) => {
                let (Some(Argument::Object(output)), Some(Argument::Uint(kind))) =
                    (args.next(), args.next())
                else {
                    return None;
                };
                let screen = screen_of(handle, &output);
                scenes::get(shell, object, screen, kind).map(Some)
            }
            (manager::SET_WALLPAPER, Some(Argument::Object(output))) => {
                let (desktop, file) = (args.next(), args.next());
                let numbers: Vec<u32> = args
                    .filter_map(|arg| if let Argument::Uint(n) = arg { Some(n) } else { None })
                    .collect();
                let (
                    Some(Argument::Uint(desktop)),
                    Some(Argument::Fd(file)),
                    &[width, height, stride, fade_ms],
                ) = (desktop, file, &numbers[..])
                else {
                    return None;
                };
                let picture = wallpaper::Given { file, size: (width, height), stride, fade_ms };
                screen_of(handle, &output)
                    .map_or(Ok(()), |screen| wallpaper::set(shell, &screen, desktop, picture))
                    .map(|()| None)
            }
            (manager::LAUNCH, Some(Argument::Uint(token))) => {
                let (
                    Some(Argument::Str(Some(launcher))),
                    Some(Argument::Str(Some(task))),
                    Some(Argument::Str(Some(folder))),
                    Some(Argument::Uint(how)),
                    Some(Argument::Uint(serial)),
                ) = (args.next(), args.next(), args.next(), args.next(), args.next())
                else {
                    return None;
                };
                let (launcher, task, folder) = (&*launcher, &*task, &*folder);
                let asked = launch::Asked { token, launcher, task, folder, how, serial };
                launch::ask(shell, asked).map(|()| None)
            }
            (manager::RUN, Some(Argument::Uint(token))) => {
                let (
                    Some(Argument::Fd(command)),
                    Some(Argument::Str(Some(launcher))),
                    Some(Argument::Uint(terminal)),
                    Some(Argument::Uint(how)),
                    Some(Argument::Uint(serial)),
                ) = (args.next(), args.next(), args.next(), args.next(), args.next())
                else {
                    return None;
                };
                let (launcher, terminal) = (&launcher, terminal != 0);
                let asked = launch::AskedRun { token, command, launcher, terminal, how, serial };
                launch::ask_run(shell, &asked).map(|()| None)
            }
            (manager::OPEN_FOR, Some(Argument::Uint(token))) => {
                let (
                    Some(Argument::Str(Some(launcher))),
                    Some(Argument::Str(Some(app))),
                    Some(Argument::Str(Some(press))),
                ) = (args.next(), args.next(), args.next())
                else {
                    return None;
                };
                let (launcher, app, press) = (&*launcher, &*app, &*press);
                let asked = launch::AskedFor { token, launcher, app, press };
                launch::ask_for(shell, handle, asked).map(|()| None)
            }
            (manager::OPEN_HERE, Some(Argument::Uint(token))) => {
                let (Some(Argument::Str(Some(launcher))), Some(Argument::Uint(serial))) =
                    (args.next(), args.next())
                else {
                    return None;
                };
                launch::ask_here(shell, token, &launcher, serial).map(|()| None)
            }
            (manager::PONG, Some(Argument::Uint(serial))) => {
                if shell.desktopd.object.as_ref() == Some(&sender) {
                    shell.desktopd.answered(serial);
                }
                Ok(None)
            }
            (manager::TAKE_PICTURE, Some(Argument::Uint(of))) => {
                let Some(Argument::Uint(serial)) = args.next() else { return None };
                // Passed over without a press of the person's.
                if let Some(of) = Shot::of(of)
                    && shell.person_asked(serial, Use::Picture)
                {
                    shell.picture_asked = Some(screen_picture::Asked::Shot(of));
                }
                Ok(None)
            }
            (manager::SAY, Some(Argument::Str(Some(words)))) => {
                let Some(Argument::Uint(now)) = args.next() else { return None };
                text_of(&words, SAID_MOST).map(|words| {
                    if now == 0 {
                        shell.reader.did(words);
                    } else {
                        shell.reader.say_now(words);
                    }
                    None
                })
            }
            (manager::READ_COPY, Some(Argument::Uint(copy))) => {
                let (Some(Argument::Uint(kind)), Some(Argument::Fd(pipe))) =
                    (args.next(), args.next())
                else {
                    return None;
                };
                shell.read_copy(&sender, copy, kind, &pipe);
                Ok(None)
            }
            (manager::OFFER_COPY, Some(Argument::Object(source))) => {
                let (Some(Argument::Uint(instead)), Some(Argument::Uint(serial))) =
                    (args.next(), args.next())
                else {
                    return None;
                };
                shell.offer_copy(handle, &sender, source, (instead, serial));
                Ok(None)
            }
            (manager::PASTE, Some(Argument::Object(source))) => {
                let Some(Argument::Uint(serial)) = args.next() else { return None };
                shell.paste_copy(handle, &sender, source, serial);
                Ok(None)
            }
            // `destroy` is told of in `destroyed`.
            _ => Ok(None),
        };
        done.unwrap_or_else(|fault| {
            fault.post(handle, sender);
            None
        })
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        if shell.desktopd.object == Some(object) {
            shell.desktopd.unbound();
            // One that goes on without it is as good as one that hangs.
            shell.desktopd.starts(monotonic_ns());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cleaned;

    #[test]
    fn a_program_s_text_loses_its_control_characters_and_is_cut_on_a_character_s_edge() {
        assert_eq!(cleaned("Letter to Zoë", 64), "Letter to Zoë");
        assert_eq!(cleaned("a\nb\u{7f}c\0\u{85}", 64), "abc");
        assert_eq!(cleaned("Zoë", 3), "Zo");
        assert_eq!(cleaned("\tZoë", 3), "Zo");
        assert_eq!(cleaned("", 3), "");
    }
}
