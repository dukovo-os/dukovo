// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd and the Terminal of a pane say to each other
//! (`dukovo_pane_terminal_v1`).

use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;

use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use window_protocols::pane_terminal::{PANE_TERMINAL, object};
use window_protocols::terminal_pane::{Answer, State};

use super::{ENDS_WITHIN_NS, Wait};
use crate::clients::{Kind as Is, Peer};
use crate::log;
use crate::shell::Shell;

/// Offers the global on `display` to the process `process`, which the system
/// started as the Terminal of a pane, and to no other program.
pub(super) fn offer(display: &DisplayHandle, process: u64) -> GlobalId {
    let handle = display.backend_handle();
    let version = PANE_TERMINAL.version;
    handle.create_global::<Shell>(&PANE_TERMINAL, version, Arc::new(Offered(process)))
}

/// The global of the Terminal that is this process, and its bound object.
#[derive(Debug)]
struct Offered(u64);

impl GlobalHandler<Shell> for Offered {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        // A sandboxed program or root's is no Terminal of the desktop's,
        // whatever its process number.
        data.downcast_ref::<Peer>()
            .is_some_and(|peer| peer.who.kind == Is::Own && peer.who.process == self.0)
    }

    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        global: GlobalId,
        id: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        let terminals = &mut shell.terminals;
        let its = terminals.all().find(|its| its.global.as_ref() == Some(&global));
        // The first object has the folder, and another hears nothing.
        if let Some(its) = its
            && let Some(folder) = its.folder.take()
        {
            its.object = Some(id.clone());
            let path = Argument::Str(Some(Box::new(folder.path)));
            let args = [path, Argument::Fd(folder.open.as_raw_fd())];
            terminals.tell(&id, object::FOLDER, args);
        }
        self
    }
}

impl ObjectData<Shell> for Offered {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let id = request.sender_id;
        let done = match (request.opcode, &request.args[..]) {
            (object::TAKE, [Argument::Object(window)]) => {
                let display = DisplayHandle::from(handle.clone());
                let window = XdgToplevel::from_id(&display, window.clone()).ok();
                let named = window.is_some_and(|window| shell.terminal_names(&id, &window));
                named.then_some(()).ok_or((object::BAD_WINDOW, c"the window is none to name now"))
            }
            (object::LAID, &[Argument::Uint(number), Argument::Uint(answer)]) => {
                let laid = shell.line_laid(&id, number, answer);
                laid.then_some(()).ok_or((object::BAD_ANSWER, c"the answer is none to give now"))
            }
            (object::NO_FOLDER, []) => {
                shell.terminal_has_no_folder(&id);
                Ok(())
            }
            (object::COMMAND_ENDED, []) => {
                shell.command_ended(&id);
                Ok(())
            }
            (object::ENDS, []) => {
                shell.terminals.decides(&id, ENDS_WITHIN_NS);
                Ok(())
            }
            (object::STAYS, []) => {
                shell.terminals.decides(&id, 0);
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err((error, said)) = done {
            handle.post_error(id, error, said.to_owned());
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        id: ObjectId,
    ) {
        shell.terminal_gone(&id);
    }
}

impl super::Terminals {
    /// The Terminal `object` that is in no pane any more said what becomes of
    /// it: it is waited for as long as `ns`, and then its window shows if it
    /// is there.
    fn decides(&mut self, object: &ObjectId, ns: u64) {
        let its = self.left.iter_mut().find(|its| its.object.as_ref() == Some(object));
        its.into_iter().for_each(|its| its.wait = Wait::of(ns));
    }
}

impl Shell {
    /// The Terminal `object` says that `window` is the one for its pane.
    /// Returns whether it may: it named none before, and that has not shown.
    fn terminal_names(&mut self, object: &ObjectId, window: &XdgToplevel) -> bool {
        let toplevels = self.toplevels();
        let named = toplevels.iter().find(|toplevel| toplevel.xdg_toplevel() == window);
        let Some(named) = named.filter(|its| self.windows.of_surface(its.wl_surface()).is_none())
        else {
            return false;
        };
        let place = self.terminals.place_of(object);
        let size = place.and_then(|at| {
            let pane = &self.terminals.panes[at];
            let of = self.windows.of_surface(&pane.surface)?;
            self.windows.size_for_pane(of, pane.place)
        });
        let Some(terminal) = self.terminals.of_object(object) else { return true };
        if terminal.surface.is_some() {
            return false;
        }
        terminal.surface = Some(named.wl_surface().clone());
        if let Some(size) = size {
            named.with_pending_state(|state| state.size = Some(size));
            if named.is_initial_configure_sent() {
                named.send_pending_configure();
            }
        }
        true
    }

    /// The Terminal `object` says what became of the line `number`. Returns
    /// whether that is under way, and the answer one of the protocol's.
    fn line_laid(&mut self, object: &ObjectId, number: u32, answer: u32) -> bool {
        let answer = Answer::OF_TERMINAL.into_iter().find(|known| *known as u32 == answer);
        let Some(answer) = answer else { return false };
        // The app of one that is in no pane any more was told already.
        let terminals = &mut self.terminals;
        let Some(at) = terminals.place_of(object) else { return true };
        let line = terminals.panes[at]
            .terminal
            .as_mut()
            .and_then(|its| its.line.take_if(|line| line.number == number));
        let Some(line) = line else { return false };
        terminals.answer(&terminals.panes[at].id, line.apps, answer);
        true
    }

    /// The Terminal `object` opens in no folder such as it was given.
    fn terminal_has_no_folder(&mut self, object: &ObjectId) {
        if let Some(at) = self.terminals.place_of(object) {
            log::say("a terminal that was started for an app opens in no folder such as it named");
            self.terminal_ended(at);
            self.terminals.say(at, State::NoFolder);
        }
    }

    /// A command ended in the Terminal `object`. The app hears of it while it
    /// shows what it shows beside that.
    fn command_ended(&mut self, object: &ObjectId) {
        if let Some(at) = self.terminals.place_of(object) {
            let pane = &mut self.terminals.panes[at];
            pane.owes = matches!(pane.said, State::Shown | State::PutAway);
        }
    }

    /// The Terminal `object` is gone.
    fn terminal_gone(&mut self, object: &ObjectId) {
        self.terminals.left.retain(|its| its.object.as_ref() != Some(object));
        if let Some(at) = self.terminals.place_of(object) {
            self.terminal_ended(at);
        }
    }

    /// The pane at `at` has no Terminal any more, as that says. A window that
    /// is there all the same is one like another.
    fn terminal_ended(&mut self, at: usize) {
        if let Some(terminal) = self.terminals.take(at) {
            self.leaves_its_pane(&terminal);
        }
    }
}
