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

use accounts::request::{PressAsked, Request};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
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
}

impl Link {
    /// No link yet: the first try is due at once.
    pub fn new() -> Link {
        Link::at(accounts::SOCKET.into())
    }

    /// As [`Link::new`], with authd's socket at `socket`.
    fn at(socket: PathBuf) -> Link {
        Link { socket, stream: None, pending: Vec::new(), retry_at: 0, retry_in: RETRY_NS }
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
            if line != OK {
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
    /// and a key's as a whole, since a key is pressed at no place.
    pub fn sent_in(&mut self, surface: &WlSurface, serial: u32, sent: Sent<'_>, now_ns: u64) {
        let window = self.window_around(surface);
        // A program may act on the release, which finds its window in front
        // once the press brought it there, or once what lay over it is gone.
        let (is_under, pressed, was_under) = match sent {
            Sent::Button { pressed, over } => {
                (over != window.as_ref(), pressed, &mut self.acts.button_under)
            }
            Sent::Key { pressed } => {
                let is_under =
                    window.as_ref().is_some_and(|window| is_covered(&self.windows, window));
                (is_under, pressed, &mut self.acts.key_under)
            }
        };
        *was_under = is_under || (!pressed && *was_under);
        let is_open = !*was_under;
        let events = &mut self.acts.events;
        events.retain(|(.., at)| now_ns.saturating_sub(*at) <= PASTE_WINDOW_NS);
        if let Some(window) = window.filter(|_| is_open) {
            events.push((serial, window, now_ns));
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
        let client = self.windows.by_use().into_iter().find_map(|framed| {
            let client = framed.window.wl_surface()?.client()?;
            let who = &Peer::of(&client).who;
            (who.process == asked.process && who.kind == Kind::Own).then(|| client.id())
        });
        let client = client?;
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
}

/// A key or button event that a program is sent.
#[derive(Clone, Copy, Debug)]
pub enum Sent<'a> {
    /// A key, which went down if it is `pressed`.
    Key { pressed: bool },
    /// A button. `over` is the window that lies uppermost where the pointer
    /// is, whether or not it lets the pointer through ([`uppermost`]).
    Button { pressed: bool, over: Option<&'a Window> },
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
