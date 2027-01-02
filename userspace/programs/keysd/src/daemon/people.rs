// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who asks, and whether that person is at the computer: at its screen, as
//! sessiond says, or signed in at a console of its own. A card works only
//! for who is, and stops when they go.
//!
//! What a session is, the kernel says: each process is in the login session
//! of the sign-in that it came from, which has a kind (ADR 1121). A session
//! over SSH, in the web console, of a share or of a job is nobody at the
//! computer, also while the same person sits there. A process in no login
//! session, as the person's SSH agent, counts as the person.

use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use std::{fs, io};

use radix_abi::process::{self, LoginKind, PipeFlags};
use radix_abi::startup::SLOT_PROCESS;
use sysapi::kernel::{self, SYS};
use sysapi::lineage;
use sysapi::poll::wait_readable;

/// The kernel's processes.
const PROCESSES: &str = "/processes";

/// The process that asks, as the kernel knew it when it connected.
#[derive(Clone, Copy, Debug)]
pub struct Who {
    /// The user it acts for.
    pub user: u32,
    /// Its number.
    pub process: u64,
    /// Its login session, and that session's kind if this program knows it.
    pub login: u64,
    pub kind: Option<LoginKind>,
}

impl Who {
    /// The process at the other end of `stream`, a connection that came over
    /// a listener with lineages.
    ///
    /// # Errors
    ///
    /// What the kernel refuses it with.
    pub fn of(stream: &UnixStream) -> io::Result<Who> {
        let lineage = lineage::of(stream)?;
        let asks = lineage.processes.first().ok_or(io::ErrorKind::InvalidData)?;
        Ok(Who { user: asks.user, process: asks.number, login: asks.login, kind: asks.login_kind })
    }

    /// Whether it is the system that asks, or an administrator as root.
    pub fn is_root(&self) -> bool {
        self.user == 0
    }
}

/// Where a person is at this computer.
#[derive(Debug)]
pub enum Seat {
    /// At the screen, with their session in front and not locked.
    Screen,
    /// Signed in at a console: what is readable once that session ended.
    Console(OwnedFd),
    /// Root, which is nowhere and everywhere.
    Root,
}

impl Seat {
    /// Whether `user` is still there.
    pub fn holds(&self, user: u32, people: &dyn People) -> bool {
        match self {
            Seat::Screen => people.at_screen() == Some(user),
            // One that cannot be asked about is taken to have ended.
            Seat::Console(ends) => wait_readable(ends, Duration::ZERO).is_ok_and(|ended| !ended),
            Seat::Root => true,
        }
    }

    /// What is readable once nobody is there any more, where that is told so.
    pub fn ends(&self) -> Option<std::os::fd::BorrowedFd<'_>> {
        match self {
            Seat::Console(ends) => Some(ends.as_fd()),
            Seat::Screen | Seat::Root => None,
        }
    }
}

/// What is known of the people at this computer.
pub trait People: Send + Sync {
    /// The person at the screen, if somebody is.
    fn at_screen(&self) -> Option<u32>;

    /// Where the person for whom `who` asks is at the computer, or none if
    /// they are not, or ask from elsewhere.
    fn seat(&self, who: &Who) -> Option<Seat>;
}

/// The people as sessiond and the kernel know them.
#[derive(Default)]
pub struct Present {
    /// Who is at the screen, 0 for nobody.
    front: AtomicU32,
}

impl Present {
    /// Takes note of who is at the screen from now on.
    pub fn front(&self, user: Option<u32>) {
        self.front.store(user.unwrap_or(0), Ordering::SeqCst);
    }

    fn screen(&self, user: u32) -> Option<Seat> {
        (self.at_screen() == Some(user)).then_some(Seat::Screen)
    }
}

impl People for Present {
    fn at_screen(&self) -> Option<u32> {
        Some(self.front.load(Ordering::SeqCst)).filter(|&user| user != 0)
    }

    fn seat(&self, who: &Who) -> Option<Seat> {
        if who.is_root() {
            return Some(Seat::Root);
        }
        match who.kind? {
            LoginKind::Screen => self.screen(who.user),
            LoginKind::Console => console(who.login, who.user),
            LoginKind::None => self.screen(who.user).or_else(|| any_console(who.user)),
            _ => None,
        }
    }
}

/// The console that login session `number` of `user` is signed in at.
fn console(number: u64, user: u32) -> Option<Seat> {
    // Opened before it is looked at: what is readable once it ended is then
    // that of the process whose status was read, as no number comes twice.
    let ends = kernel::new_descriptor(|to| {
        process::process_file(&SYS, SLOT_PROCESS, number, to, PipeFlags::CLOSE_ON_EXEC)
    });
    let seat = Seat::Console(ends.ok()?);
    is_at_console(number, user).then_some(seat)
}

/// Any console that `user` is signed in at.
fn any_console(user: u32) -> Option<Seat> {
    let numbers = fs::read_dir(PROCESSES).ok()?;
    numbers
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|&number| is_at_console(number, user))
        .find_map(|number| console(number, user))
}

fn is_at_console(number: u64, user: u32) -> bool {
    fs::read_to_string(format!("{PROCESSES}/{number}/status"))
        .is_ok_and(|status| leads_console(&status, number, user))
}

/// Whether `status`, process `number`'s, is that of the first process of a
/// console's login session of `user`, which runs as long as the session.
fn leads_console(status: &str, number: u64, user: u32) -> bool {
    let said = |key: &str| {
        status.lines().find_map(|line| line.split_once(": ").filter(|(name, _)| *name == key))
    };
    said("user").and_then(|(_, value)| value.parse().ok()) == Some(user)
        && said("login").is_some_and(|(_, login)| login == format!("{number} console"))
        && said("state").is_some_and(|(_, state)| state != "exited")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_process_of_ones_own_console_session_is_a_sign_in_there() {
        let status = "name: login: x\nstate: alive\nuser: 1000\nsession: 9\nlogin: 9 console\n";
        assert!(leads_console(status, 9, 1000));
        assert!(!leads_console(status, 10, 1000), "a program of the session");
        assert!(!leads_console(status, 9, 1001), "somebody else's session");
        for other in ["login: 9 ssh", "login: 9 screen", "login: 99 console", "login: 0 none", ""] {
            assert!(!leads_console(&status.replace("login: 9 console", other), 9, 1000), "{other}");
        }
        assert!(!leads_console(&status.replace("alive", "exited"), 9, 1000), "it ended");
    }

    #[test]
    fn a_program_in_a_session_from_elsewhere_is_not_at_the_screen_with_its_person() {
        let present = Present::default();
        present.front(Some(1000));
        let who = |user, kind| Who { user, process: 50, login: 40, kind };
        for kind in [LoginKind::Screen, LoginKind::None] {
            assert!(matches!(present.seat(&who(1000, Some(kind))), Some(Seat::Screen)));
            assert!(present.seat(&who(1001, Some(kind))).is_none(), "another person");
        }
        for kind in [
            Some(LoginKind::Ssh),
            Some(LoginKind::Web),
            Some(LoginKind::Share),
            Some(LoginKind::Job),
            Some(LoginKind::Help),
            None,
        ] {
            assert!(present.seat(&who(1000, kind)).is_none(), "{kind:?}");
        }
        assert!(Seat::Screen.holds(1000, &present));
        present.front(None);
        assert!(present.seat(&who(1000, Some(LoginKind::Screen))).is_none(), "locked");
        assert!(!Seat::Screen.holds(1000, &present));
        assert!(present.seat(&who(0, Some(LoginKind::Ssh))).is_some(), "root may");
    }
}
