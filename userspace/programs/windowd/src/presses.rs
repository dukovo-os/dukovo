// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd tells authd(8) of the person: whether they did something in
//! a program's window a moment ago, when that program asks for an
//! administrator's work (ADR 1272).
//!
//! A program says itself which key or button of the person's it asks for, by
//! the serial that windowd sent it. Only windowd knows whether that is so, so
//! authd asks it on a link that windowd opens and keeps, and each act leads
//! to one question: a press and its release are one act.
//!
//! The answer names the window that it was in, by a number, since a page of
//! Settings that an administrator unlocked is unlocked in its window alone.
//! windowd tells authd as such a window closes and as the session locks, which
//! end that ([`Shell::end_leases`]). If it cannot, it ends the link, which ends
//! every such lease as well.
//!
//! While authd is away it is tried again with longer and longer waits, and no
//! program can ask for an administrator's work then. `log desktop windowd`
//! says once why it was lost.

use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use accounts::request::{ClientsWork, PressAsked, Request, WorkWaits};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use sysapi::net::connect_now;

use crate::clients::{Kind, Peer};
use crate::clipboard::input::PASTE_WINDOW_NS;
use crate::log;
use crate::shell::Shell;
use crate::shell_protocol::serials::{ACT, Use};
use crate::windows::Windows;

/// How long after a link that said nothing the next is made, and how long
/// at the most after several.
const RETRY_NS: u64 = 1_000_000_000;
const RETRY_MOST_NS: u64 = 60_000_000_000;

/// authd's answer to the link.
const OK: &str = "ok";

/// The link to authd.
#[derive(Debug)]
pub struct Link {
    socket: PathBuf,
    stream: Option<UnixStream>,
    /// What was read of the next line.
    pending: Vec<u8>,
    /// When authd is tried next, on the monotonic clock, while there is no
    /// link.
    retry_at: u64,
    /// How long after a try that fails the next one is.
    retry_in: u64,
    /// How many jobs of the stopped clients' wait, if authd said that since
    /// it was asked last.
    waits: Option<usize>,
}

impl Link {
    /// No link yet: the first try is due at once.
    pub fn new() -> Link {
        Link::at(accounts::SOCKET.into())
    }

    /// As [`Link::new`], with authd's socket at `socket`.
    fn at(socket: PathBuf) -> Link {
        let (pending, retry_at, retry_in) = (Vec::new(), 0, RETRY_NS);
        Link { socket, stream: None, pending, retry_at, retry_in, waits: None }
    }

    /// The descriptor to wait on until it can be read, while there is a
    /// link.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// When authd is tried next, while there is no link.
    pub fn due(&self) -> Option<u64> {
        self.stream.is_none().then_some(self.retry_at)
    }

    /// Makes the link at `now_ns` if that is due.
    pub fn tick(&mut self, now_ns: u64) {
        if self.due().is_some_and(|due| due <= now_ns) {
            match self.says(&Request::Presses) {
                Ok(stream) => self.stream = Some(stream),
                Err(why) => self.lost(now_ns, &why.to_string()),
            }
        }
    }

    /// Has authd get `request` on a connection of its own, which waits for
    /// nobody.
    fn says(&self, request: &Request) -> io::Result<UnixStream> {
        let mut stream = connect_now(&self.socket)?;
        stream.write_all(&request.encode())?;
        stream.shutdown(Shutdown::Write)?;
        Ok(stream)
    }

    /// The link ended or failed at `now_ns`, which the log says once for as
    /// long as authd is away.
    fn lost(&mut self, now_ns: u64, why: &str) {
        if self.retry_in == RETRY_NS {
            log::say(&format!("presses: authd does not ask what the person did: {why}"));
        }
        self.stream = None;
        self.pending = Vec::new();
        self.retry_at = now_ns.saturating_add(self.retry_in);
        self.retry_in = self.retry_in.saturating_mul(2).min(RETRY_MOST_NS);
    }

    /// Tells authd at `now_ns` what ended leases, if anything did. Where it
    /// does not hear that, the link ends, and all of them with it.
    pub fn tell(&mut self, now_ns: u64, ended: &[Ended]) {
        if self.stream.is_none() {
            return;
        }
        for ended in ended {
            let window = match ended {
                Ended::All => None,
                Ended::Window(number) => Some(*number),
            };
            if let Err(why) = self.says(&Request::Left { window }) {
                self.lost(now_ns, &format!("it does not hear that a window closed: {why}"));
                return;
            }
        }
    }

    /// Tells authd what becomes of the administrator's work that clients
    /// began. The log says where it does not hear that.
    pub fn tell_work(&self, work: &[ClientsWork]) {
        for work in work {
            if let Err(why) = self.says(&Request::ClientsWork(*work)) {
                log::say(&format!("presses: authd does not hear of the clients' work: {why}"));
            }
        }
    }

    /// How many jobs of the stopped clients' wait for the person, if authd
    /// said that since this was asked last.
    pub fn take_waits(&mut self) -> Option<usize> {
        self.waits.take()
    }

    /// Reads what authd asks, at `now_ns`, and answers it by `did`: in which
    /// window the person did what a question names, if they did.
    pub fn hear(&mut self, now_ns: u64, mut did: impl FnMut(PressAsked) -> Option<u64>) {
        let why = loop {
            let mut read = [0; 1024];
            let Some(stream) = self.stream.as_mut() else { return };
            match stream.read(&mut read) {
                Ok(0) => break "it closed the link".to_owned(),
                Ok(count) => self.pending.extend_from_slice(&read[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == ErrorKind::WouldBlock => return,
                Err(error) => break error.to_string(),
            }
            if let Err(said) = self.take(&mut did) {
                break format!("it said {said:?}");
            }
        };
        self.lost(now_ns, &why);
    }

    /// Answers the questions that are whole in what was read.
    ///
    /// # Errors
    ///
    /// The line that is none of the link's.
    fn take(&mut self, did: &mut impl FnMut(PressAsked) -> Option<u64>) -> Result<(), String> {
        while let Some(end) = self.pending.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line[..end]);
            // authd answers.
            if let Some(WorkWaits(jobs)) = WorkWaits::decode(&line) {
                self.waits = Some(jobs);
            } else if line != OK {
                let asked = PressAsked::decode(&line).ok_or_else(|| line.to_string())?;
                let window = did(asked);
                if let Err(why) = self.says(&Request::Pressed { id: asked.id, window }) {
                    log::say(&format!("presses: authd does not hear the answer: {why}"));
                }
            }
            self.retry_in = RETRY_NS;
        }
        let is_long = self.pending.len() > PressAsked::LINE_MAX;
        if is_long { Err("a line without an end".into()) } else { Ok(()) }
    }
}

/// What ended leases of pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Every one, as the session locked.
    All,
    /// Those of the window with this number, which closed.
    Window(u64),
}

/// Where the windows lie on the desktop, each with its popups and its program,
/// from the front to the back.
type Stack = Vec<(Window, ClientId, Rectangle<i32, Logical>)>;

/// In which window the person did what the programs were told of in the last
/// second, and the windows that authd has heard of.
#[derive(Debug, Default)]
pub struct Acts {
    /// The window of each key and button event of the last second, by its
    /// serial, with when it was sent.
    events: Vec<(u32, Window, u64)>,
    /// The window of the last act that is no event, and when that was.
    act: Option<(Window, u64)>,
    /// Whether something lay over the window that the last button went down
    /// in, and over that of the last key.
    button_under: bool,
    key_under: bool,
    /// The program whose window the last press went to, whether that counted
    /// for its window, and when it was.
    last_press: Option<(ClientId, bool, u64)>,
    /// How the windows lie, as this looked last, and how they lay a moment
    /// before, each until when.
    stack: Stack,
    past: Vec<(Stack, u64)>,
    /// The windows that a question of authd's was answered with, each with a
    /// number that no other gets.
    known: Vec<(u64, Window)>,
    last: u64,
    /// What ended leases since that was told.
    ended: Vec<Ended>,
}

impl Acts {
    /// The number of `window`, a new one if it has none.
    fn number_of(&mut self, window: &Window) -> u64 {
        if let Some((number, _)) = self.known.iter().find(|(_, known)| known == window) {
            return *number;
        }
        self.last += 1;
        self.known.push((self.last, window.clone()));
        self.last
    }

    /// Whether a press at `now_ns` in a window of `client` goes on from one
    /// that was no more than `quick_ns` before it and counted for no window of
    /// that program: the second of a double click on a window that went away
    /// at the first, which the person did not mean for what lay under it.
    fn goes_on(&self, client: &ClientId, now_ns: u64, quick_ns: u64) -> bool {
        self.last_press.as_ref().is_some_and(|(its, counted, at)| {
            now_ns.saturating_sub(*at) <= quick_ns && !(*counted && its == client)
        })
    }

    /// Notes at `now_ns` how `windows` lie, for as long as `quick_ns`. The
    /// desktop has it look with each frame.
    pub fn look(&mut self, windows: &Windows, now_ns: u64, quick_ns: u64) {
        self.past.retain(|(_, until)| now_ns.saturating_sub(*until) <= quick_ns);
        let place = |window: &Window| {
            let client = window.wl_surface()?.client()?.id();
            Some((window.clone(), client, windows.space.element_bbox(window)?))
        };
        let stack: Stack = windows.stacked().filter_map(|framed| place(&framed.window)).collect();
        if stack != self.stack {
            self.past.push((std::mem::replace(&mut self.stack, stack), now_ns));
        }
    }

    /// Whether `window` of `client` lay open all the while to who does what
    /// `sent` says. A program sees the pointer come to a button of its own, and
    /// could take its window away just before the press, which then fell on what
    /// is under it.
    fn lay_open(&self, window: &Window, client: &ClientId, sent: Sent<'_>) -> bool {
        let is_open = |stack: &Stack| match sent {
            Sent::Button { at, .. } => {
                let mut there = stack.iter().filter(|(.., place)| place.to_f64().contains(at));
                there.next().is_some_and(|(_, its, _)| its == client)
            }
            Sent::Key { .. } => {
                let Some(nth) = stack.iter().position(|(its, ..)| its == window) else {
                    return false;
                };
                let place = stack[nth].2;
                !stack[..nth].iter().any(|(_, its, other)| its != client && other.overlaps(place))
            }
        };
        self.past.iter().all(|(stack, _)| is_open(stack))
    }

    /// In which window the event `serial`, or the act of `at_ns`, was, no more
    /// than a second before `now_ns`.
    fn window_of(&self, serial: u32, at_ns: Option<u64>, now_ns: u64) -> Option<Window> {
        if let Some(at_ns) = at_ns {
            return self.act.as_ref().filter(|(_, at)| *at == at_ns).map(|(its, _)| its.clone());
        }
        let is = |(was, _, at): &&(u32, Window, u64)| {
            *was == serial && now_ns.saturating_sub(*at) <= PASTE_WINDOW_NS
        };
        self.events.iter().find(is).map(|(_, window, _)| window.clone())
    }

    /// What ended leases since this was asked last, by what `windows` has now.
    pub fn take_ended(&mut self, windows: &Windows) -> Vec<Ended> {
        let ended = &mut self.ended;
        self.known.retain(|(number, window)| {
            let there = windows.framed(window).is_some();
            if !there {
                ended.push(Ended::Window(*number));
            }
            there
        });
        std::mem::take(ended)
    }
}

impl Shell {
    /// Ends every lease of a page (ADR 1272), as the session locks. Whatever
    /// lets another than the person's own hand press in their windows calls
    /// this as it begins: a session in which somebody helps them from
    /// elsewhere, or an action that is played.
    pub fn end_leases(&mut self) {
        // What the person did before is no reason to unlock a page after it.
        self.acts.events.clear();
        self.acts.act = None;
        // The windows get other numbers, so that what authd kept of these is
        // good for nothing, whichever of the two it hears first.
        if !self.acts.known.is_empty() {
            self.acts.known.clear();
            self.acts.ended.push(Ended::All);
        }
    }

    /// The program of `surface` is sent the key or button event `sent` with
    /// `serial` at `now_ns`. What one program shows the person over the window
    /// of another is no reason to change a setting in that, so an event counts
    /// for its window only if that lies open: a button's where the pointer is,
    /// and a key's as a whole, since a key is pressed at no place. A press
    /// less than `quick_ns` after one on another program's window counts for
    /// none either, nor one where something else lay that short a time before.
    pub fn sent_in(
        &mut self,
        surface: &WlSurface,
        serial: u32,
        sent: Sent<'_>,
        (now_ns, quick_ns): (u64, u64),
    ) {
        let Some(window) = self.window_around(surface) else { return };
        let Some(client) = surface.client().map(|client| client.id()) else { return };
        let (mut is_under, pressed) = match sent {
            Sent::Button { pressed, over, .. } => (over != Some(&window), pressed),
            Sent::Key { pressed, .. } => (is_covered(&self.windows, &window), pressed),
        };
        let acts = &mut self.acts;
        if pressed {
            acts.look(&self.windows, now_ns, quick_ns);
            is_under |= acts.goes_on(&client, now_ns, quick_ns);
            is_under |= !acts.lay_open(&window, &client, sent);
            acts.last_press = Some((client, !is_under, now_ns));
        }
        // A program may act on the release, which finds its window in front
        // once the press brought it there, or once what lay over it is gone.
        let was_under = match sent {
            Sent::Button { .. } => &mut acts.button_under,
            Sent::Key { .. } => &mut acts.key_under,
        };
        *was_under = is_under || (!pressed && *was_under);
        let is_open = !*was_under;
        acts.events.retain(|(.., at)| now_ns.saturating_sub(*at) <= PASTE_WINDOW_NS);
        if is_open {
            acts.events.push((serial, window, now_ns));
        }
    }

    /// The person did something in the window of `surface` at `now_ns` that
    /// its program hears of by no event.
    pub fn acted_in(&mut self, surface: &WlSurface, now_ns: u64) {
        self.acts.act = self.window_around(surface).map(|window| (window, now_ns));
    }

    /// In which window of the process that `asked` names the person did what
    /// it names, at most a second before `now_ns`, by the window's number, or
    /// 0 where that is in none that lay open to them. None if they did not, or
    /// if it led to a question already: it is spent with the answer.
    ///
    /// The process is one of the person's own programs with a window here: an
    /// app in a sandbox, and a program of root's, ask authd for nothing.
    pub fn person_did(&mut self, asked: PressAsked, now_ns: u64) -> Option<u64> {
        let client = self.person_s_own(asked.process)?;
        let inputs = &mut self.clipboard.inputs;
        // What the screen reader did reaches a program as no event, so its
        // serial is that of an older one.
        let act = if inputs.take_press(&client, asked.serial, now_ns) {
            None
        } else {
            let at = inputs.brought_at(&client, now_ns);
            let took = self.led_to_work.take(inputs, &client, ACT, Use::Request, now_ns);
            Some(at.filter(|_| took)?)
        };
        let window = self.acts.window_of(asked.serial, act, now_ns);
        let window = window.filter(|window| is_of(window, &client));
        Some(window.map_or(0, |window| self.acts.number_of(&window)))
    }

    /// Whether the person did what `asked` names with a device of theirs, at
    /// most a second before `now_ns` and in a window that lay open to them, for
    /// what no program that drives the desktop may do in their name: letting a
    /// client do more. It is spent with a yes.
    pub fn person_themselves_did(&mut self, asked: PressAsked, now_ns: u64) -> bool {
        let Some(client) = self.person_s_own(asked.process) else { return false };
        let inputs = &self.clipboard.inputs;
        // Without an event of its own the act may be the one it was brought
        // last, by a screen reader or by such a program.
        let brought = inputs.brought_at(&client, now_ns).is_some();
        let is_driven = inputs.is_driven(&client, Some(asked.serial))
            || (brought && inputs.is_driven(&client, None));
        !is_driven
            && !self.shortcuts.is_away()
            && self.person_did(asked, now_ns).is_some_and(|window| window != 0)
    }

    /// The program that runs as `process`, if it is one of the person's own
    /// with a window here.
    fn person_s_own(&self, process: u64) -> Option<ClientId> {
        self.windows.by_use().into_iter().find_map(|framed| {
            let client = framed.window.wl_surface()?.client()?;
            let who = &Peer::of(&client).who;
            (who.process == process && who.kind == Kind::Own).then(|| client.id())
        })
    }
}

/// A key or button event that a program is sent.
#[derive(Clone, Copy, Debug)]
pub enum Sent<'a> {
    /// The key of Linux code `code`, which went down if it is `pressed`.
    Key { code: u16, pressed: bool },
    /// A button, with the pointer at `at`. `over` is the window that lies
    /// uppermost there, whether or not it lets the pointer through
    /// ([`uppermost`]).
    Button { pressed: bool, over: Option<&'a Window>, at: Point<f64, Logical> },
}

/// Whether a window of another program lies over any part of `window`, with
/// its popups, even one that can be seen through.
fn is_covered(windows: &Windows, window: &Window) -> bool {
    let place = |window: &Window| windows.space.element_bbox(window);
    // One that does not show lies open to nobody.
    let Some(its) = place(window) else { return true };
    let client = window.wl_surface().and_then(|surface| surface.client()).map(|its| its.id());
    let mut above = windows.stacked().map(|framed| &framed.window).take_while(|at| *at != window);
    above.any(|above| {
        let is_own = client.as_ref().is_some_and(|client| is_of(above, client));
        !is_own && place(above).is_some_and(|place| place.overlaps(its))
    })
}

/// Whether `window` is one of `client`'s.
fn is_of(window: &Window, client: &ClientId) -> bool {
    let its = window.wl_surface().and_then(|surface| surface.client());
    its.is_some_and(|its| its.id() == *client)
}

/// The window that lies uppermost at `at`, with its popups, even if it lets
/// the pointer through there.
pub fn uppermost(windows: &Windows, at: Point<f64, Logical>) -> Option<Window> {
    let mut stacked = windows.stacked().map(|framed| &framed.window);
    let holds = |window: &&Window| {
        windows.space.element_bbox(window).is_some_and(|its| its.to_f64().contains(at))
    };
    stacked.find(holds).cloned()
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    /// An authd at a socket of its own, and the link to it.
    fn with_authd(name: &str) -> (PathBuf, UnixListener, Link) {
        let socket = std::env::temp_dir().join(format!("presses-{}-{name}", std::process::id()));
        // One that a test of before left is in the way.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let link = Link::at(socket.clone());
        (socket, listener, link)
    }

    /// The request that comes next, and its connection.
    fn request(listener: &UnixListener) -> (Request, UnixStream) {
        let mut stream = listener.accept().unwrap().0;
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        (Request::decode(&bytes).unwrap(), stream)
    }

    #[test]
    fn each_question_is_answered_once_by_its_number() {
        let (socket, listener, mut link) = with_authd("asks");
        link.tick(0);
        let (asked, mut authd) = request(&listener);
        assert_eq!(asked, Request::Presses);
        let questions = [(4, 640, 31), (5, 641, 0)].map(|(id, process, serial)| PressAsked {
            id,
            process,
            serial,
        });
        authd.write_all(b"ok\npress 4 640 31\npress 5 641").unwrap();
        let mut heard = Vec::new();
        link.hear(1, |asked| {
            heard.push(asked);
            Some(3)
        });
        assert_eq!(heard, questions[..1]);
        assert_eq!(request(&listener).0, Request::Pressed { id: 4, window: Some(3) });
        authd.write_all(b" 0\n").unwrap();
        link.hear(2, |asked| (asked != questions[1]).then_some(3));
        assert_eq!(request(&listener).0, Request::Pressed { id: 5, window: None });
        assert_eq!(link.due(), None, "the link stays");
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn authd_hears_what_becomes_of_the_clients_work_and_says_how_much_waits() {
        let (socket, listener, mut link) = with_authd("work");
        link.tick(0);
        let (_, mut authd) = request(&listener);
        link.tell_work(&[ClientsWork::Waits]);
        assert_eq!(request(&listener).0, Request::ClientsWork(ClientsWork::Waits));
        authd.write_all(b"ok\n").unwrap();
        link.hear(1, |_| None);
        assert_eq!(link.take_waits(), None);
        authd.write_all(WorkWaits(2).encode().as_bytes()).unwrap();
        link.hear(2, |_| None);
        assert_eq!((link.take_waits(), link.take_waits()), (Some(2), None));
        assert_eq!(link.due(), None, "the link stays");
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn a_link_that_cannot_say_that_a_window_closed_ends_and_every_lease_with_it() {
        let (socket, listener, mut link) = with_authd("left");
        link.tell(0, &[Ended::All]);
        assert_eq!(link.due(), Some(0), "nobody asked anything yet");
        link.tick(0);
        let (_, mut authd) = request(&listener);
        link.tell(1, &[Ended::Window(3), Ended::All]);
        assert_eq!(request(&listener).0, Request::Left { window: Some(3) });
        assert_eq!(request(&listener).0, Request::Left { window: None });
        assert_eq!(link.due(), None);
        std::fs::remove_file(&socket).unwrap();
        link.tell(2, &[Ended::Window(4)]);
        assert_eq!(link.due(), Some(2 + RETRY_NS));
        assert_eq!(authd.read(&mut [0; 8]).unwrap(), 0, "authd sees the link end");
    }

    #[test]
    fn a_link_that_says_another_thing_or_ends_is_made_anew_later_each_time() {
        for (name, says) in [
            ("refused", &b"no only the window server of a screen session\n"[..]),
            ("ends", b""),
            ("other", b"press 1 2\n"),
            ("long", &[b'x'; PressAsked::LINE_MAX + 1]),
        ] {
            let (socket, listener, mut link) = with_authd(name);
            link.tick(0);
            let (_, mut authd) = request(&listener);
            authd.write_all(says).unwrap();
            if says.is_empty() {
                drop(authd);
            }
            link.hear(5, |asked| panic!("{asked:?}"));
            assert_eq!(link.due(), Some(5 + RETRY_NS), "{name}");
            std::fs::remove_file(&socket).unwrap();
            link.tick(5 + RETRY_NS);
            assert_eq!(link.due(), Some(5 + 3 * RETRY_NS), "{name}");
        }
    }
}
