// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The box over a window whose program does not answer
//! ([`crate::answers`]), when the person closes that window.
//!
//! It is windowd's own, as the sign-out sheet is ([`crate::sign_out`]), and
//! has the keys and the pointer while it shows ([`crate::manager`]). It lies
//! over the middle of its window and says how long the program has not
//! answered, once a second. **Wait** has the keys first; Esc and the box's
//! close button are Wait too. A press beside the box does nothing: only its
//! own buttons end it, as the next press of someone who presses again and
//! again is not to be taken for an answer.
//!
//! **End it** has the program ended ([`Stuck`]). windowd names its process
//! by what the kernel says of its connection, never by what the program
//! says. In a screen session authd ends it, by sessiond, which looks at
//! whose the process is once more; a desktop with no sessiond ends a program
//! of its own account itself ([`end`]).
//!
//! The box of an elevated program's window has Wait alone: what runs as the
//! administrator is not the person's to end from the desktop.
//!
//! A program that a signal stopped, as System monitor pauses one, does not
//! answer either ([`stands_still`]): the box says that it is paused and has
//! **Go on**, which only the person's press sends. In a screen session authd
//! has all of the program's processes go on, as it would end them. Go on
//! takes the box away and leaves the window open.
//!
//! When the program answers after all, the box goes and its window is asked
//! to close as any other is.

use std::io;

use input::abi::{
    KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_KPENTER, KEY_LEFT, KEY_RIGHT, KEY_SPACE, KEY_TAB, KEY_UP,
};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use sysapi::process;
use window_frame::Zoom;
use window_frame::stuck::{self as drawn, Button, Lit, Placed, Said, Spot};

use crate::clients::Peer;
use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;

/// What stands for the name of a window that has no title.
const UNTITLED: &str = "Window";

/// What the person can do, and what of an elevated program.
const WHAT: &str = "You can wait, or end it. Unsaved work in it is lost.";
const PAUSED: &str = "Go on has it run again. If you end it, unsaved work in it is lost.";
const ELEVATED: &str = "It runs as administrator. End it from a terminal.";

/// The buttons, in their order: Wait is the default.
const BUTTONS: [Button<'static>; 2] =
    [Button { words: "Wait", off: false }, Button { words: "End it", off: false }];

/// Those of a paused program.
const PAUSED_BUTTONS: [Button<'static>; 3] =
    [BUTTONS[0], Button { words: "Go on", off: false }, BUTTONS[1]];

/// The place of Wait among them.
const WAIT: usize = 0;

/// The most processes of one program that go on.
const TREE_MOST: usize = 256;

/// A second, in nanoseconds.
const SECOND_NS: u64 = 1_000_000_000;

/// A program that does not answer, by who the kernel says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stuck {
    /// Its process.
    pub process: u64,
    /// The number of the account it runs as.
    pub user: u32,
    /// Whether it is a part of the desktop itself.
    pub desktop: bool,
}

impl Stuck {
    /// The program of `window`, while it is connected.
    pub fn of(window: &Window) -> Option<Stuck> {
        let client = window.wl_surface()?.client()?;
        let peer = Peer::of(&client);
        let (process, user) = (peer.who.process, peer.who.user);
        Some(Stuck { process, user, desktop: peer.serves().is_some() })
    }

    /// Why a window server that runs as the process `own` of the account
    /// `account` may not end it, if it may not.
    fn refused(self, own: u64, account: u32) -> Option<&'static str> {
        if self.user != account {
            Some("it runs as another account")
        } else if self.desktop || self.process == own || self.process == 0 {
            Some("it is part of the desktop")
        } else {
            None
        }
    }
}

/// Has `program` and what of its account runs below it go on, in a desktop
/// with no sessiond to have it done.
///
/// # Errors
///
/// Why it does not, in words that go after its name.
pub fn go_on(program: Stuck) -> Result<(), String> {
    let all = processes::processes().map_err(|_| "the processes cannot be read")?;
    let mut tree = vec![program.process];
    let mut next = 0;
    while let Some(&parent) = tree.get(next) {
        let below = all.iter().filter(|p| p.parent == parent && p.user == program.user);
        tree.extend(below.map(|p| p.number).filter(|&number| number != parent));
        tree.truncate(TREE_MOST);
        next += 1;
    }
    for process in tree {
        signal_by(Stuck { process, ..program }, |number| process::kill(number, libc::SIGCONT))?;
    }
    Ok(())
}

/// Ends `program` at once, in a desktop with no sessiond to have it done.
/// The number is its process's alone: none is used twice while the machine
/// runs.
///
/// # Errors
///
/// Why it is not ended, in words that go after its name.
pub fn end(program: Stuck) -> Result<(), String> {
    signal_by(program, |number| process::kill(number, libc::SIGKILL))
}

/// As [`end`], with `kill` for the signal itself.
fn signal_by(program: Stuck, kill: impl FnOnce(i32) -> io::Result<()>) -> Result<(), String> {
    if let Some(why) = program.refused(u64::from(std::process::id()), process::euid()) {
        return Err(why.to_owned());
    }
    let number = i32::try_from(program.process).map_err(|_| "it is not running")?;
    kill(number).map_err(|error| match error.kind() {
        io::ErrorKind::PermissionDenied => "the system does not let this desktop end it".to_owned(),
        _ => "it is not running".to_owned(),
    })
}

/// What the person decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// To wait.
    Wait,
    /// To have the paused program go on.
    GoOn,
    /// To end the program.
    End,
}

/// What a key did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// Nothing, or another button has the keys.
    Stays,
    /// It chose.
    Chose(Choice),
}

/// How long the program has not answered, in words: seconds, and minutes
/// once they are more than two.
fn since(passed_ns: u64) -> String {
    let seconds = passed_ns / SECOND_NS;
    match seconds {
        1 => "It has not answered for 1 second.".to_owned(),
        2..=120 | 0 => format!("It has not answered for {seconds} seconds."),
        _ => format!("It has not answered for {} minutes.", seconds / 60),
    }
}

/// Whether the process stands still by a signal, as the kernel says.
pub fn stands_still(process: u64) -> bool {
    processes::process(process).is_ok_and(|it| it.run == "stopped")
}

/// What the box says of the program of the window `name`, which is
/// `elevated` or not and `paused` or not, and has not answered `since`.
fn said_of<'a>(name: &'a str, (elevated, paused): (bool, bool), since: &'a str) -> Said<'a> {
    let (what, buttons) = match (elevated, paused) {
        (true, _) => (ELEVATED, &BUTTONS[..=WAIT]),
        (false, true) => (PAUSED, &PAUSED_BUTTONS[..]),
        (false, false) => (WHAT, &BUTTONS[..]),
    };
    Said { name, paused, what, since, buttons }
}

/// The box on the desktop.
#[derive(Debug)]
pub struct Sheet {
    /// The window it is over.
    window: Window,
    /// The window's name.
    name: String,
    /// Whether its program is elevated, and whether it is paused.
    kind: (bool, bool),
    /// What it says of the time, and when that is next another.
    since: String,
    due_ns: u64,
    /// Its corner on the desktop, where its parts lie from there, and the
    /// zoom of the screen it shows on.
    at: Point<i32, Logical>,
    placed: Placed,
    zoom: Zoom,
    lit: Lit,
    picture: Picture,
}

impl Sheet {
    /// The box over `window`, called `name`, of a program of `kind`, elevated
    /// and paused or not, whose frame is `frame`: in the frame's middle, as
    /// near to that as leaves it whole on `screen`. The program has not
    /// answered for `passed_ns`.
    pub fn over_window(
        dress: &Dress,
        (window, name, kind): (Window, &str, (bool, bool)),
        frame: Rectangle<i32, Logical>,
        (screen, zoom): On,
        passed_ns: u64,
    ) -> Sheet {
        let name = if name.is_empty() { UNTITLED } else { name };
        let since = since(passed_ns);
        let placed = drawn::place(&dress.theme, &*dress.letters, &said_of(name, kind, &since));
        let within =
            |at: i32, size: i32, from: i32, room: i32| at.min(from + room - size).max(from);
        let size = placed.size;
        let half = Point::from((size.0 / 2, size.1 / 2));
        let middle = frame.loc + frame.size.downscale(2).to_point() - half;
        let at = Point::from((
            within(middle.x, size.0, screen.loc.x, screen.size.w),
            within(middle.y, size.1, screen.loc.y, screen.size.h),
        ));
        let mut sheet = Sheet {
            window,
            name: name.to_owned(),
            kind,
            since,
            due_ns: 0,
            at,
            placed,
            zoom,
            lit: Lit { hot: None, keyed: Some(Spot::Button(WAIT)) },
            picture: Picture::default(),
        };
        sheet.draw(dress);
        sheet
    }

    /// The window it is over.
    pub fn window(&self) -> &Window {
        &self.window
    }

    fn said(&self) -> Said<'_> {
        said_of(&self.name, self.kind, &self.since)
    }

    fn draw(&mut self, dress: &Dress) {
        let (theme, letters) = (dress.theme.zoomed(self.zoom), &*dress.letters);
        let mut picture = core::mem::take(&mut self.picture);
        let said = self.said();
        let all = drawn::place(&theme, letters, &said).bounds();
        picture.draw(self.zoom, all, |canvas| {
            drawn::draw(&theme, letters, &said, self.lit, canvas);
        });
        self.picture = picture;
    }

    /// When what it says of the time is next another, on the monotonic
    /// clock.
    pub fn due(&self) -> u64 {
        self.due_ns
    }

    /// It is `now_ns`, and the program has not answered for `passed_ns`.
    /// Returns whether the box says another thing.
    pub fn count(&mut self, dress: &Dress, now_ns: u64, passed_ns: u64) -> bool {
        self.due_ns = now_ns + SECOND_NS - passed_ns % SECOND_NS;
        let since = since(passed_ns);
        if since == self.since {
            return false;
        }
        self.since = since;
        self.draw(dress);
        true
    }

    /// What it says of the time.
    #[cfg(test)]
    pub fn says_since(&self) -> &str {
        &self.since
    }

    /// The box's picture, and where it lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at, picture: &self.picture }
    }

    /// The box's area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.at, self.placed.size.into())
    }

    fn spot_at(&self, at: Point<f64, Logical>) -> Option<Spot> {
        let within = (at - self.at.to_f64()).to_i32_floor::<i32>();
        self.placed.spot_at(within.x, within.y)
    }

    /// The pointer moved to `at`. Returns whether something else is lit.
    pub fn point(&mut self, dress: &Dress, at: Point<f64, Logical>) -> bool {
        let hot = self.spot_at(at);
        let another = core::mem::replace(&mut self.lit.hot, hot) != hot;
        if another {
            self.draw(dress);
        }
        another
    }

    fn choice(&self, spot: Spot) -> Choice {
        match spot {
            Spot::Close | Spot::Button(WAIT) => Choice::Wait,
            // Only a paused program's box has a third button, between them.
            Spot::Button(at) if at + 1 < self.said().buttons.len() => Choice::GoOn,
            Spot::Button(_) => Choice::End,
        }
    }

    /// What a press at the place `at` of the desktop chooses.
    pub fn choice_at(&self, at: Point<f64, Logical>) -> Option<Choice> {
        self.spot_at(at).map(|spot| self.choice(spot))
    }

    /// A key of Linux code `code` went down, with Shift held or not.
    pub fn key(&mut self, dress: &Dress, code: u16, shift: bool) -> Pressed {
        let back = match code {
            KEY_ESC => return Pressed::Chose(Choice::Wait),
            KEY_ENTER | KEY_KPENTER | KEY_SPACE => {
                let keyed = self.lit.keyed.unwrap_or(Spot::Button(WAIT));
                return Pressed::Chose(self.choice(keyed));
            }
            KEY_LEFT | KEY_UP => true,
            KEY_RIGHT | KEY_DOWN => false,
            KEY_TAB => shift,
            _ => return Pressed::Stays,
        };
        let count = self.placed.buttons.len();
        let from = match self.lit.keyed {
            Some(Spot::Button(at)) => at,
            _ => WAIT,
        };
        let to = if back { from + count - 1 } else { from + 1 } % count.max(1);
        self.lit.keyed = Some(Spot::Button(to));
        self.draw(dress);
        Pressed::Stays
    }

    /// What the box says, for the screen reader. The time that passes is not
    /// among it: a reader would say it every second.
    pub fn reads(&self) -> Reads<'_> {
        let said = self.said();
        let buttons = said.buttons.iter().zip(&self.placed.buttons).enumerate();
        let buttons = buttons.map(|(at, (button, rect))| ReadsButton {
            words: button.words,
            area: Rectangle::new(self.at + Point::from((rect.x, rect.y)), (rect.w, rect.h).into()),
            keyed: self.lit.keyed == Some(Spot::Button(at)),
        });
        Reads {
            title: format!("{}{}", self.name, said.title()),
            what: said.what,
            buttons: buttons.collect(),
        }
    }
}

/// What the box says, for the screen reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reads<'a> {
    /// Its title.
    pub title: String,
    /// What the person can do.
    pub what: &'a str,
    /// Its buttons, in their order.
    pub buttons: Vec<ReadsButton<'a>>,
}

/// A button of the box, for the screen reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadsButton<'a> {
    /// What it says.
    pub words: &'a str,
    /// Where it lies on the desktop.
    pub area: Rectangle<i32, Logical>,
    /// Whether it has the keys.
    pub keyed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: Stuck = Stuck { process: 70, user: 1000, desktop: false };

    #[test]
    fn windowd_ends_only_a_program_of_its_own_account_that_is_no_part_of_the_desktop() {
        assert_eq!(PROGRAM.refused(5, 1000), None);
        let other = Some("it runs as another account");
        assert_eq!(PROGRAM.refused(5, 1001), other);
        assert_eq!(Stuck { user: 0, ..PROGRAM }.refused(5, 1000), other);
        let part = Some("it is part of the desktop");
        assert_eq!(Stuck { desktop: true, ..PROGRAM }.refused(5, 1000), part);
        assert_eq!(PROGRAM.refused(70, 1000), part);
        // 0 would be windowd's own process group.
        assert_eq!(Stuck { process: 0, ..PROGRAM }.refused(5, 1000), part);
    }

    #[test]
    fn a_program_that_runs_is_ended_and_why_another_is_not_is_said() {
        let own = Stuck { user: process::euid(), ..PROGRAM };
        let mut killed = None;
        assert_eq!(
            signal_by(own, |number| {
                killed = Some(number);
                Ok(())
            }),
            Ok(())
        );
        assert_eq!(killed, Some(70));
        let fails = |code| move |_| Err(io::Error::from_raw_os_error(code));
        assert_eq!(signal_by(own, fails(libc::ESRCH)), Err("it is not running".to_owned()));
        let barred = "the system does not let this desktop end it".to_owned();
        assert_eq!(signal_by(own, fails(libc::EPERM)), Err(barred));
        // A number no process can have, and a program that is refused, reach
        // no kill.
        let never = |_| panic!("it was signaled");
        let past = Stuck { process: u64::MAX, ..own };
        assert_eq!(signal_by(past, never), Err("it is not running".to_owned()));
        assert!(signal_by(Stuck { desktop: true, ..own }, never).is_err());
    }

    #[test]
    fn the_time_is_said_in_seconds_and_past_two_minutes_in_minutes() {
        let said = |seconds| since(seconds * SECOND_NS);
        assert_eq!(said(12), "It has not answered for 12 seconds.");
        assert_eq!(said(120), "It has not answered for 120 seconds.");
        assert_eq!(said(121), "It has not answered for 2 minutes.");
    }
}
