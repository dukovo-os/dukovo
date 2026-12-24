// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the session does with desktopd: it has its process run
//! ([`crate::desktop_program`]), tells sessiond that the desktop is up once
//! desktopd has drawn it, and asks it for desktopd's connection to notifyd.

use std::path::Path;

use sysapi::{process, time};

use super::Session;
use crate::app_list::AppList;
use crate::clients::{Serves, Who};
use crate::desktop_program::Program;
use crate::log;
use crate::screen_link::Says;

/// How long the desktop waits for desktopd to draw it before it is called
/// up: the person looks at the sign-in's own picture until then.
const UP_WITHIN_NS: u64 = 1_500_000_000;

/// The word to sessiond that the desktop is up, until it is said.
#[derive(Debug)]
pub struct Up {
    /// Whether the session is to start with a terminal.
    terminal: bool,
    /// When it is said without desktopd, once that was first waited for.
    by_ns: Option<u64>,
}

impl Up {
    /// The word for a session that starts with a `terminal` or not.
    pub fn new(terminal: bool) -> Up {
        Up { terminal, by_ns: None }
    }

    /// Whether it is said at `now_ns`: when no desktopd `runs`, when it is
    /// `ready`, or when it took too long.
    fn is_due(&mut self, now_ns: u64, runs: bool, ready: impl FnOnce() -> bool) -> bool {
        let by_ns = *self.by_ns.get_or_insert(now_ns.saturating_add(UP_WITHIN_NS));
        !runs || by_ns <= now_ns || ready()
    }

    /// By when it is said, on the monotonic clock.
    pub fn due(&self) -> Option<u64> {
        self.by_ns
    }
}

impl Session {
    /// Has desktopd run or not, as the person has the desktop's `shell`.
    pub(super) fn want_desktopd(&mut self, shell: bool) {
        let Some(program) = &mut self.desktopd else { return };
        let ends = program.want(shell, time::monotonic_ns());
        if !shell {
            // One that ended by itself left its panels' rows kept.
            self.desktop.end_desktopd();
        }
        if ends {
            self.app_list = None;
        }
    }

    /// Whether desktopd is not started yet at `now_ns`, as sessiond is still
    /// to say whose the windows are that come back: desktopd is told of all
    /// there are as it starts.
    fn awaits_launchers(&mut self, now_ns: u64) -> bool {
        self.screen.as_mut().is_some_and(|screen| screen.awaits_launchers(now_ns))
    }

    /// Looks after desktopd's process at `now_ns`: one that was just
    /// started is taken in. Returns whether one was, or the person is told
    /// something, and the desktop has something to do.
    pub(super) fn look_after_desktopd(&mut self, now_ns: u64) -> bool {
        if self.awaits_launchers(now_ns) {
            return false;
        }
        let Session { desktop, desktopd: Some(program), app_list, .. } = self else { return false };
        desktop.look_at_desktopd(now_ns);
        program.look_after(now_ns, desktop.desktopd_is_connected(), desktop.desktopd_owes_since());
        program.drawn(now_ns, || desktop.desktopd_is_ready());
        let connection = program.start(now_ns, || desktop.languages());
        if let Some(list) = app_list {
            list.tick(now_ns);
        }
        let tells = program.take_tells();
        if tells {
            desktop.desktopd_stopped(now_ns);
        }
        let Some(connection) = connection else { return tells };
        if app_list.is_none() {
            // They are of use to nobody but desktopd.
            let mut list = AppList::new(process::euid());
            list.tick(now_ns);
            *app_list = Some(list);
            let (system, passed) = launchers::system(Path::new(launchers::DIR));
            for passed in passed {
                log::say(&format!("a launcher of the system's is passed over: {passed}"));
            }
            desktop.set_system_launchers(system);
        }
        let taken = Who::connected(&connection, process::euid(), None)
            .and_then(|who| desktop.take_in_started(connection, who, Serves::Desktop));
        if let Err(error) = taken {
            // It reads the end of its connection, and ends.
            log::say(&format!("desktopd was not taken in: {error}"));
        }
        desktop.desktopd_starts(now_ns);
        true
    }

    /// Hears at `now_ns` which launchers the person's bundles have.
    pub(super) fn hear_launchers(&mut self, now_ns: u64) {
        if let Some(list) = self.app_list.as_mut().and_then(|list| list.hear(now_ns)) {
            self.desktop.set_bundles(list);
        }
    }

    /// When desktopd's process is next looked after, on the monotonic clock.
    pub(super) fn desktopd_due(&self) -> Option<u64> {
        let launchers_by = self.screen.as_ref().and_then(|screen| screen.launchers_by);
        let due = || self.desktopd.as_ref()?.due(self.desktop.desktopd_owes_since());
        launchers_by.or_else(due)
    }

    /// Asks for the connection to notifyd that desktopd wants, once the
    /// desktop was said to be up: authd gives a session nothing before.
    pub(super) fn bring_notifications(&mut self) {
        if self.up.is_none() {
            let link = self.screen.as_mut().map(|screen| &mut screen.link);
            self.desktop.ask_for_notifications(link);
        }
    }

    /// Tells sessiond at `now_ns` that the desktop is up, once it is. The
    /// link that is made again to a sessiond that started again has said so
    /// itself.
    pub(super) fn say_up(&mut self, now_ns: u64) {
        // desktopd is to start first, and draws what the desktop comes up
        // with.
        if self.awaits_launchers(now_ns) {
            return;
        }
        let Session { desktop, desktopd, screen, up, .. } = self;
        let Some(waits) = up else { return };
        if screen.as_ref().is_none_or(|screen| screen.link.is_gone()) {
            *up = None;
            return;
        }
        let runs = desktopd.as_ref().is_some_and(Program::runs);
        if !waits.is_due(now_ns, runs, || desktop.desktopd_is_ready()) {
            return;
        }
        let terminal = waits.terminal;
        *up = None;
        if let Some(screen) = screen {
            screen.link.say(&Says::Up { terminal });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_is_up_at_once_with_no_desktopd_and_else_when_it_has_drawn_or_a_while_passed() {
        assert!(Up::new(true).is_due(5, false, || false));
        assert!(Up::new(true).is_due(5, true, || true));
        let mut up = Up::new(true);
        assert_eq!(up.due(), None);
        assert!(!up.is_due(5, true, || false));
        assert_eq!(up.due(), Some(5 + UP_WITHIN_NS));
        assert!(!up.is_due(4 + UP_WITHIN_NS, true, || false));
        assert!(up.is_due(5 + UP_WITHIN_NS, true, || false));
    }
}
