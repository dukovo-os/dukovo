// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window a process shows itself in (`dukovo_find_window_v1`, ADR
//! 1239).
//!
//! A program that tells the person what is in the way, as Files does of
//! what holds a drive they want to take out, has the number of a process.
//! The process that holds the file is often not the one with the window:
//! in a terminal it is the shell, or a command the shell runs. So windowd
//! goes up from the process to the nearest one that has a window here
//! ([`Shell::window_of_process`]), and of its windows takes the one used last.
//!
//! The person's own programs are offered it and no other. They can read
//! `/processes` as windowd does, so an answer tells them little; a window
//! comes forward only by what the person did in the program that asks, and
//! one act brings one window ([`Spent`]).
//!
//! When the wrong window comes forward, look at the `parent` lines of
//! `/processes/N/status` from the process up; when none does, at the log,
//! which says when a request came without the person's input.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::wayland::seat::WaylandFocus;
use sysapi::time::monotonic_ns;
use window_protocols::find_window::{FIND_WINDOW, object};

use crate::clients::{Kind, Peer};
use crate::log::say;
use crate::shell::Shell;
use crate::shell_protocol::serials::{ACT, Spent, Use};
use crate::starts::MINUTE_NS;

/// How many processes are looked at, from the one asked about up. Nothing
/// a person starts is as deep, and no number of them holds windowd up.
const STEPS_MOST: usize = 64;

/// What windowd keeps to find the windows of processes and show them.
#[derive(Debug)]
pub struct Finder {
    /// The process above another one.
    parent: fn(u64) -> Option<u64>,
    /// What the person did that brought a window already. A serial is of
    /// one program alone, so one list serves them all.
    spent: Spent,
    /// When a request without the person's input was last logged.
    passed_over: Option<u64>,
}

impl Default for Finder {
    fn default() -> Finder {
        Finder { parent, spent: Spent::default(), passed_over: None }
    }
}

impl Finder {
    /// Has `parent` say which process is above another.
    #[cfg(test)]
    pub fn above(&mut self, parent: fn(u64) -> Option<u64>) {
        self.parent = parent;
    }
}

/// The process above `process`, as the kernel says: none for one that is
/// gone.
fn parent(process: u64) -> Option<u64> {
    parent_in(&std::fs::read(format!("/processes/{process}/status")).ok()?)
}

/// The number of the parent in the text of `/processes/N/status`.
fn parent_in(status: &[u8]) -> Option<u64> {
    let mut lines = status.split(|&byte| byte == b'\n');
    let number = lines.find_map(|line| line.strip_prefix(b"parent:"))?;
    str::from_utf8(number).ok()?.trim().parse().ok()
}

impl Shell {
    /// The window that the process `process` shows itself in to `asker`,
    /// whose own windows are none of it: one of its own or of the nearest
    /// process above it that has one, and of several the one used last.
    fn window_of_process(&self, process: u64, asker: &ClientId) -> Option<&Window> {
        let shown: Vec<(u64, &Window)> = self
            .windows
            .by_use()
            .into_iter()
            .filter_map(|framed| {
                let client = framed.window.wl_surface()?.client()?;
                let process = Peer::of(&client).who.process;
                (client.id() != *asker).then_some((process, &framed.window))
            })
            .collect();
        if shown.is_empty() {
            return None;
        }
        core::iter::successors(Some(process), |&below| (self.finder.parent)(below))
            .take(STEPS_MOST)
            .find_map(|at| shown.iter().find(|(process, _)| *process == at))
            .map(|(_, window)| *window)
    }

    /// Shows the window of `process`, as the person asked in the program
    /// `asker` by the event of `serial`.
    fn show_window_of(&mut self, process: u64, asker: &ClientId, serial: u32) {
        let now_ns = monotonic_ns();
        let (inputs, spent) = (&self.clipboard.inputs, &mut self.finder.spent);
        let mut asked = |serial| spent.take(inputs, asker, serial, Use::Request, now_ns);
        // What the screen reader did reaches a program as no event, so its
        // serial is that of an older one.
        if !asked(serial) && !asked(ACT) {
            let said = &mut self.finder.passed_over;
            if said.is_none_or(|at| now_ns.saturating_sub(at) >= MINUTE_NS) {
                *said = Some(now_ns);
                say("a program asked to show a window without the person's input");
            }
            return;
        }
        if let Some(window) = self.window_of_process(process, asker).cloned() {
            self.go_to(&window);
            // The program leads there, and may do so later than the person
            // asked: a card that has the keyboard keeps it.
            self.went_elsewhere = false;
        }
    }
}

/// The global, and its bound objects.
#[derive(Debug)]
struct Offer;

/// Offers the protocol on `display` to the person's own programs, for as
/// long as the display is there.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    let handle = display.backend_handle();
    handle.create_global::<Shell>(&FIND_WINDOW, FIND_WINDOW.version, Arc::new(Offer))
}

impl GlobalHandler<Shell> for Offer {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        data.downcast_ref::<Peer>().is_some_and(|peer| peer.who.kind == Kind::Own)
    }

    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let number = |high, low| u64::from(high) << 32 | u64::from(low);
        match (request.opcode, &request.args[..]) {
            (object::FIND, &[Argument::Uint(high), Argument::Uint(low)]) => {
                let has = shell.window_of_process(number(high, low), &client).is_some();
                let args = [high, low, has.into()].map(Argument::Uint);
                let found = Message {
                    sender_id: request.sender_id,
                    opcode: object::FOUND,
                    args: args.into_iter().collect(),
                };
                // A program that is gone hears nothing.
                let _ = handle.send_event(found);
            }
            (
                object::SHOW,
                &[Argument::Uint(high), Argument::Uint(low), Argument::Uint(serial)],
            ) => shell.show_window_of(number(high, low), &client, serial),
            _ => {}
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _object: ObjectId,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parent_is_read_from_the_kernel_s_words() {
        let status = b"name: sh\nstate: waiting\nparent: 4294967297\ngroup: 9\n";
        assert_eq!(parent_in(status), Some(0x1_0000_0001));
        for none in [&b"name: init\n"[..], b"parent: \n", b"parent: -1\n", b"parent: \xff\n", b""] {
            assert_eq!(parent_in(none), None);
        }
        assert_eq!(parent(u64::MAX), None);
    }
}
