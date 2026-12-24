// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The link between a screen session's window server and sessiond: one
//! line a message, ended by a newline (ADR 1120).
//!
//! The link is a connected Unix stream socket that authd made and
//! handed to the session's keeper, which hands it on to each window
//! server. sessiond draws the sign-in and lock screens and lends the
//! window server the front. It says `front` when it lends it, and asks
//! for it back with `give-back WHY`, which the window server answers by
//! returning the front at once. It also says `locked` and `unlocked`,
//! which suspend the toplevels and hold the banners back
//! (`Desktop::lock`), `sign-out`, which the programs are told of and
//! which is answered once nothing holds it back or the person signs out
//! all the same (`session_protocol`), `access AID on|off`, which turns
//! on at the window server's first start what was on at the sign-in,
//! `reader comes`, which comes with the connection what the desktop's screen
//! reader has said and shown in braille goes on while something reads
//! ([`screen_loan::Borrowed::read_over`]),
//! `prompt waiting` and `prompt none`, which show and take away the
//! notice that a prompt waits for the secure key, `verified` and
//! `updated`, which are passed on to the programs, `picture W H`, which
//! comes with a memory file that the window server draws a scaled copy
//! of its first screen in, `ai-service comes`, which comes with what the
//! service that answers AI clients needs (`consent::service`),
//! `notifications comes`, which comes with the connection to notifyd that
//! desktopd is handed (`shell_protocol::area`), `level KIND PERCENT`, the
//! brightness or the battery to show on the screen for a moment
//! (`crate::osd`), `battery TEXT`, what the battery is doing, for the list
//! of windows,
//! `battery-low PERCENT SECONDS`, which a notification warns of, and
//! `lid closed`, `lid open` and `console-done`, which this server acts
//! on none of. A line it does not know is passed over, so that a later
//! sessiond may say more than this window server hears.
//!
//! The window server says `up` once it serves, `settings` and `look`
//! when what the person set of locking, or how their desktop looks, is
//! known or changes, `lock` and `console N` when the person asks for
//! one, `brightness up`, `down`, `cycle` or `least` for a brightness key,
//! `verify` when a program asks to confirm the person, `notifications`
//! when desktopd asks for that connection, `picture` once the picture is
//! drawn, and `sign-out ready` and `sign-out
//! canceled` as the sign-out goes. No line is longer than
//! [`LINE_MAX`](display::screen_link::LINE_MAX) bytes with its newline: a longer one that arrives is
//! dropped whole, and one is never sent.
//!
//! When the link hangs up, sessiond is gone. The window server goes on
//! and connects to sessiond's `screens` socket until sessiond is there
//! again (`Screen::keep_up`): it says `up` with its display holder, and
//! that connection is the link from then on. Where a line is lost,
//! look for `desktop:` in the window server's log.

use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};

pub use display::screen_link::{LevelKind, Said, Says, Step, VolumeKey};
use screen_loan::LineLink;

/// The window server's end of the link.
#[derive(Debug)]
pub struct ScreenLink(LineLink);

impl ScreenLink {
    /// The link whose end is `end`, which is read and written without
    /// waiting.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(end: OwnedFd) -> io::Result<ScreenLink> {
        // One memory file comes with a `picture` line, two descriptors with
        // an `ai-service` one, one with a `reader` one and one with a
        // `notifications` one, and each line's are taken before the next
        // line's.
        LineLink::new("desktop", "sessiond".to_owned(), end)
            .map(|link| ScreenLink(link.keeping_fds(5)))
    }

    /// The first descriptor that came with a line and is not taken yet.
    pub fn take_fd(&mut self) -> Option<OwnedFd> {
        self.0.take_fd()
    }

    /// The link, to wait on, until sessiond has hung up.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.0.waited_on()
    }

    /// Whether sessiond hung up the link.
    pub fn is_gone(&self) -> bool {
        self.0.is_gone()
    }

    /// Whether lines wait to be written, so that the link is to be
    /// waited on until it takes more.
    pub fn writes(&self) -> bool {
        self.0.writes()
    }

    /// Says `says` to sessiond, as far as the link takes it now.
    pub fn say(&mut self, says: &Says) {
        self.0.say(&says.line());
    }

    /// Says `says` to sessiond with `fds`, if the link takes it now. Returns
    /// whether it was said.
    pub fn say_with(&mut self, says: &Says, fds: &[BorrowedFd<'_>]) -> bool {
        self.0.say_with(&says.line(), fds)
    }

    /// Writes as much of what waits as the link takes now.
    pub fn write(&mut self) {
        self.0.write();
    }

    /// Reads what sessiond wrote and returns the lines it knows. A line
    /// it does not know is passed over.
    pub fn hear(&mut self) -> Vec<Said> {
        self.0.hear().iter().filter_map(|line| Said::parse(line)).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use display::screen_link::Why;

    use super::*;

    #[test]
    fn what_sessiond_says_is_heard_and_the_unknown_passed_over() {
        let (ours, mut sessiond) = UnixStream::pair().unwrap();
        let mut link = ScreenLink::new(OwnedFd::from(ours)).unwrap();
        sessiond.write_all(b"front\nlocked\nlid closed\nshine on\ngive-back console\n").unwrap();
        assert_eq!(
            link.hear(),
            [Said::Front, Said::Locked, Said::Lid { closed: true }, Said::GiveBack(Why::Console)]
        );
        link.say(&Says::Up { terminal: false });
        link.say(&Says::Settings { lock_after: 60, lock_on_lid: false });
        let mut got = [0u8; 128];
        let read = sessiond.read(&mut got).unwrap();
        assert_eq!(&got[..read], b"up\nsettings lock_after=60 lock_on_lid=no\n");
    }
}
