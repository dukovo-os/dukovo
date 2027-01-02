// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does with desktopd(8): the keys that go to it, what it
//! is told of the windows, whether the notifications are its to show, and
//! what the session asks of it
//! ([`crate::shell_protocol`]).

use std::io::{self, Write};
use std::os::fd::{BorrowedFd, OwnedFd};
use std::path::Path;

use launchers::run::Command;
use notifications::{ROOT, Request, SOCKET};
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::utils::{Logical, Rectangle, SERIAL_COUNTER};
use sysapi::time::monotonic_ns;
use sysapi::{net, process};
use window_protocols::shell::{Key, Phase};

use super::driving::is_view;
use super::{Desktop, own_notice};
use crate::clients::Serves;
use crate::desktop_program::{HUNG_NS, STARTS_WITHIN_NS};
use crate::link::Link;
use crate::screen_link::{Says, ScreenLink};
use crate::shell_protocol::keys::Own;
use crate::shell_protocol::launch::Start;
use crate::shell_protocol::windows;

/// A connection to the notifyd at `socket` for root's desktop that is no
/// session's.
fn of_root(socket: &Path) -> io::Result<OwnedFd> {
    let mut stream = net::connect_now(socket)?;
    let desktop = Request::Desktop { account: ROOT, session: 0 };
    stream.write_all((serde_json::to_string(&desktop)? + "\n").as_bytes())?;
    Ok(stream.into())
}

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// The screen a key is for: the one the person is on.
    pub(super) fn key_screen(&self) -> Option<&Output> {
        self.shell.present_screen()
    }

    /// Where the person types on the screen a key is for, if the window they
    /// work in says so.
    fn caret(&self) -> Option<Rectangle<i32, Logical>> {
        let (surface, caret) = self.shell.text_input.caret()?;
        let windows = &self.shell.windows;
        // A popup's place would be its own, and nobody types long in one.
        let framed = windows.framed(windows.of_surface(surface)?)?;
        let screen = windows.space.output_geometry(self.key_screen()?)?;
        let at = framed.surface_at() + caret.loc - screen.loc;
        // A program may say anything: what is off the window's own frame is
        // no place to open beside.
        let shown = Rectangle::new(framed.frame().loc - screen.loc, framed.frame().size);
        shown.contains(at).then_some(Rectangle::new(at, caret.size))
    }

    /// desktopd's object of the screen a key pressed at `now_ns` is for, if
    /// desktopd takes its keys then.
    pub(super) fn desktop_takes_keys(&self, now_ns: u64) -> Option<ObjectId> {
        if self.locked || !self.shell.desktopd.takes_keys(now_ns) {
            return None;
        }
        self.shell.desktopd.output_of(self.key_screen()?)
    }

    /// Sends desktopd the `key` pressed at `now_ns`, with its number, for
    /// its object `output` of a screen. `own` is what windowd does if
    /// desktopd does not read it. A popup of a program's and an offer of
    /// windowd's are done, as for a key of the window manager's.
    pub(super) fn send_key(
        &mut self,
        (key, number): (Key, i32),
        own: Option<Own>,
        output: Option<ObjectId>,
        now_ns: u64,
    ) {
        let Some((output, program)) = output.zip(self.shell.desktopd.program().cloned()) else {
            return;
        };
        self.finish_switch();
        if is_view(key) {
            self.shell.end_taken_back();
        }
        self.shell.end_popups(None);
        self.manager.put_away_offer(&mut self.shell);
        let serial = SERIAL_COUNTER.next_serial().into();
        self.shell.clipboard.inputs.sent(&program, serial, true, monotonic_ns());
        if key == Key::Clipboard {
            self.shell.desktopd.caret_is(self.caret());
        }
        self.shell.desktopd.send_key((key, Phase::Pressed, number), (serial, output), own, now_ns);
        self.shell.hold_keys(now_ns);
    }

    /// A key or a button that was pressed at `now_ns` goes to `program`:
    /// desktopd is asked whether it runs, if that is it.
    pub(super) fn desktop_pressed(&mut self, program: &ClientId, now_ns: u64) {
        if self.shell.desktopd.program() == Some(program) {
            self.shell.desktopd.ask_alive(now_ns);
        }
    }

    /// Does what is due at `now_ns` of desktopd: the key it did not read
    /// in time, and what it is told once for each frame.
    pub(super) fn desktop_step(&mut self, now_ns: u64) {
        self.drives_step(now_ns);
        let own = self.shell.desktopd.take_own_key(now_ns);
        let does = own.is_some();
        // A screen that was locked or left meanwhile shows no list.
        match own.filter(|_| !self.locked && self.screens.front()) {
            Some(Own::Ask(ask)) => self.ask(ask, self.shell.pointer_at(), None),
            Some(Own::Show(window)) => self.show_switched(&window),
            None => {}
        }
        let framed = self.screens.due(now_ns).is_some_and(|due| due <= now_ns)
            && self.shell.desktopd.windows.framed();
        if self.area_step(now_ns) || does || framed {
            self.settle();
        }
    }

    /// Whether something came for desktopd to show, since it was last known
    /// to run.
    fn came_for_desktopd(&self) -> bool {
        self.banners.holds_since(self.shell.desktopd.ran_ns())
    }

    /// When [`Desktop::area_step`] has something to do, on the monotonic
    /// clock.
    pub(super) fn area_due(&self) -> Option<u64> {
        let desktopd = &self.shell.desktopd;
        let turns = desktopd.shows_notifications() != self.banners.is_left();
        let now = turns || desktopd.area_asks(self.came_for_desktopd());
        if now { Some(0) } else { desktopd.area_hangs_at() }
    }

    /// Finds at `now_ns` whether desktopd shows what came for it, and has
    /// the banners be here or there. Returns whether something changed.
    fn area_step(&mut self, now_ns: u64) -> bool {
        let came = self.banners.read_by(self.shell.desktopd.ran_ns());
        let stepped = self.shell.desktopd.area_step(now_ns, came);
        let left = self.shell.desktopd.shows_notifications();
        if left != self.banners.is_left() {
            let (dress, on) = (self.shell.windows.dress().clone(), self.pointer_screen());
            self.shell.changed.windows |= self.banners.leave(&dress, left, now_ns, on);
        }
        stepped || self.shell.changed.windows
    }

    /// Asks sessiond, by its `link`, for the connection to notifyd that
    /// desktopd asked for, once for each: there is none while sessiond is
    /// gone. A desktop that is no session's has no sessiond, and makes the
    /// connection itself if root runs it, as notifyd takes one from nobody
    /// else.
    pub fn ask_for_notifications(&mut self, link: Option<&mut ScreenLink>) {
        let asks = self.shell.desktopd.take_notifications_asked();
        match link {
            Some(link) if link.is_gone() => {
                if self.shell.desktopd.awaits_notifications() {
                    self.give_notifications(None);
                }
            }
            Some(link) if asks => link.say(&Says::Notifications),
            None if asks => {
                let connection = (process::euid() == ROOT).then(|| of_root(Path::new(SOCKET)));
                self.give_notifications(connection.and_then(Result::ok).as_ref());
            }
            _ => {}
        }
    }

    /// sessiond answered by its `link`: the connection `comes` with its
    /// line, or there is none for now.
    pub fn notifications_said(&mut self, link: &mut ScreenLink, comes: bool) {
        let connection = if comes { link.take_fd() } else { None };
        self.give_notifications(connection.as_ref());
    }

    /// Gives desktopd its `connection` to notifyd, or says that there is
    /// none for now.
    fn give_notifications(&mut self, connection: Option<&OwnedFd>) {
        self.shell.desktopd.give_notifications(connection);
        self.settle();
    }

    /// The person tapped the touchpad with four fingers at `now_ns`: that
    /// is a key of desktopd's, and nothing while there is none.
    pub fn four_tapped(&mut self, now_ns: u64) {
        self.super_alone = false;
        self.ctrl_tap.spoil();
        let output = self.desktop_takes_keys(now_ns);
        self.send_key((Key::Center, 0), None, output, now_ns);
        self.settle();
    }

    /// Tells desktopd how the session is and, after something of the
    /// windows `changed` or not, how they are.
    pub(super) fn tell_desktop(&mut self, changed: bool) {
        let (locked, front) = (self.locked, self.screens.front());
        self.shell.desktopd.session_is(locked, front, self.shell.sessions.leaves());
        self.shell.tell_copy();
        windows::settle(&mut self.shell, changed);
    }

    /// Whether the session is `new`, whose first window server this is: it
    /// is so for the first desktopd alone.
    pub fn session_is_new(&mut self, new: bool) {
        self.shell.desktopd.set_new(new);
    }

    /// Asks desktopd at `now_ns` whether it runs, once a minute as long as
    /// something else wakes windowd.
    pub fn look_at_desktopd(&mut self, now_ns: u64) {
        if self.shell.desktopd.ask_each_minute(now_ns) {
            // One that is gone is found so when it is next heard.
            let _ = self.display.flush_clients();
        }
    }

    /// Whether desktopd has its connection to the desktop.
    pub fn desktopd_is_connected(&self) -> bool {
        self.clients.serves(Serves::Desktop)
    }

    /// The person wants no desktopd any more: its connection ends, and
    /// what its panels kept of the screens is the windows'.
    pub fn end_desktopd(&mut self) {
        self.shell.desktopd.surfaces.ends();
        self.hang_up(Serves::Desktop);
    }

    /// desktopd was started at `now_ns`, and is to say its first word.
    pub fn desktopd_starts(&mut self, now_ns: u64) {
        // It has longer for that than for any other answer.
        let longer = STARTS_WITHIN_NS - HUNG_NS;
        self.shell.desktopd.starts(now_ns.saturating_add(longer));
    }

    /// The person asked for a panel longer ago than it may take to show.
    #[cfg(test)]
    pub fn panel_keys_are_late(&mut self) {
        self.shell.desktopd.surfaces.keys_are_late();
    }

    /// Since when desktopd owes an answer to whether it runs.
    pub fn desktopd_owes_since(&self) -> Option<u64> {
        self.shell.desktopd.owes_since()
    }

    /// Whether desktopd has drawn what the desktop is to come up with.
    pub fn desktopd_is_ready(&self) -> bool {
        self.shell.desktopd.ready(self.shell.windows.space.outputs())
    }

    /// Whether desktopd has a taskbar on the first screen, or what does
    /// for one.
    pub fn has_a_taskbar(&self) -> bool {
        let first = self.screens.outputs().into_iter().next();
        first.is_some_and(|screen| self.shell.desktopd.surfaces.furnishes(&screen))
    }

    /// Tells the person at `now_ns` that desktopd ended again and again.
    pub fn desktopd_stopped(&mut self, now_ns: u64) {
        let body = match self.shell.shortcuts.own.words("terminal", "Ctrl+Alt+T") {
            Some(keys) => format!("{keys} opens a terminal; signing out starts it again."),
            None => "Signing out starts it again.".to_owned(),
        };
        self.notified(now_ns, own_notice("The desktop stopped.", &body));
    }

    /// The folder of the person's own launchers is `folder` rather than the
    /// one below the home folder.
    #[cfg(test)]
    pub(crate) fn set_own_launchers(&mut self, folder: std::path::PathBuf) {
        self.shell.desktopd.own_launchers = Some(folder);
    }

    /// The system's own launchers are `system`.
    pub fn set_system_launchers(&mut self, system: Vec<launchers::System>) {
        self.shell.desktopd.owners.launchers.set_system(system);
        self.shell.desktopd.owners_changed();
    }

    /// The process `process` was started for `launcher` while another window
    /// server was in this one's place, as sessiond says.
    pub fn was_started_for(&mut self, process: u64, launcher: &str) {
        self.shell.desktopd.owners.started.add(process, launcher, None);
        self.shell.desktopd.windows.owners_changed();
    }

    /// sessiond said that of each program that runs. A desktopd that was
    /// started before, as the answer came late, is told of its windows anew.
    pub fn launchers_said(&mut self) {
        self.settle();
    }

    /// The bundles' launchers are `bundles`, as bundled(8) lists them for
    /// the person.
    pub fn set_bundles(&mut self, bundles: Vec<launchers::Launcher>) {
        self.shell.added_launchers.set_list(&bundles);
        self.shell.desktopd.owners.launchers.set_bundles(bundles);
        self.shell.desktopd.owners_changed();
        self.settle();
    }

    /// What to wait on for what came of the launchers that apps add.
    pub fn added_waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.shell.added_launchers.waited_on()
    }

    /// Hears at `now_ns` what came of the launchers that apps add.
    pub fn hear_added(&mut self, now_ns: u64) {
        self.shell.added_launchers.hear(now_ns);
        self.settle();
    }

    /// The command and the arguments that start the system's own launcher
    /// `launcher`, or its task `task`, if there is such a one.
    pub fn command_of(&self, launcher: &str, task: Option<&str>) -> Option<Vec<String>> {
        self.shell.desktopd.owners.launchers.command_of(launcher, task)
    }

    /// The apps desktopd asked to have started since this was last asked.
    pub fn take_launches(&mut self) -> Vec<Start> {
        self.shell.desktopd.launches.take()
    }

    /// Has sessiond start the apps desktopd asked for since this was last
    /// asked.
    pub fn launch_by_sessiond(&mut self) {
        for start in self.take_launches() {
            let serial = match start.command.as_ref().map(Command::seal) {
                None => self.shell.sessions.launch(&start),
                Some(Ok(file)) => self.shell.sessions.run(&start, file),
                Some(Err(_)) => {
                    self.launched(start.token, Err("There is no memory to start it with."));
                    continue;
                }
            };
            self.shell.desktopd.launches.sessiond_has(start.token, serial);
        }
    }

    /// The file that goes with the `run` line to sessiond numbered `serial`.
    pub fn take_command(&mut self, serial: u32) -> Option<OwnedFd> {
        self.shell.sessions.take_command(serial)
    }

    /// sessiond answered what windowd numbered `serial`. Returns whether
    /// that was a start desktopd asked for.
    pub(super) fn sessiond_launched(&mut self, serial: u32, started: Result<u64, &str>) -> bool {
        let token = self.shell.desktopd.launches.of_serial(serial);
        token.inspect(|&token| self.launched(token, started)).is_some()
    }

    /// sessiond is gone, and answers no start it was asked for.
    pub(super) fn sessiond_launches_none(&mut self) {
        for token in self.shell.desktopd.launches.with_sessiond() {
            self.launched(token, Err("The session lost its sign-in screen."));
        }
    }

    /// The start `token` of those was done as the process it says, or was
    /// not, for a reason in words for the person.
    pub fn launched(&mut self, token: u32, started: Result<u64, &str>) {
        match started {
            Ok(process) => self.shell.desktopd.launched(token, process),
            Err(why) => self.shell.desktopd.not_launched(token, why),
        }
        self.settle();
    }

    /// The titles of the windows that show, from the back to the front.
    #[cfg(test)]
    pub fn titles_shown(&self) -> Vec<String> {
        let windows = &self.shell.windows;
        let framed = windows.space.elements().filter_map(|window| windows.framed(window));
        framed.map(|framed| framed.title().to_owned()).collect()
    }

    /// The titles of the notifications that show, the newest first.
    #[cfg(test)]
    pub fn notices_shown(&self) -> Vec<String> {
        self.banners.notices().map(|(notice, _)| notice.title.clone()).collect()
    }

    /// Whether a panel of the window manager's shows, with the keys in it.
    #[cfg(test)]
    pub fn shows_a_panel(&self) -> bool {
        self.manager.takes_keys()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::{UnixListener, UnixStream};

    use super::*;

    #[test]
    fn root_s_desktop_that_is_no_session_s_says_first_whose_its_connection_is() {
        let folder = std::env::temp_dir().join(format!("windowd-of-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("socket");
        assert!(of_root(&socket).is_err(), "nothing listens");
        let listener = UnixListener::bind(&socket).unwrap();
        drop(UnixStream::from(of_root(&socket).unwrap()));
        let mut said = String::new();
        listener.accept().unwrap().0.read_to_string(&mut said).unwrap();
        let desktop = Request::Desktop { account: 0, session: 0 };
        assert_eq!(serde_json::from_str::<Request>(said.trim_end()).unwrap(), desktop);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
