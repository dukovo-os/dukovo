// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The buttons that apps have on their pages in Settings (ADR 1273). A
//! button names a command, which the app runs as the person's own.
//!
//! bundled(8) says on its link that Settings asks for one and that the app's
//! signed manifest has it ([`Told::Press`]). windowd says whether the person
//! pressed it, by the serial that Settings was sent: in a window of that very
//! process which lay open to them, a moment ago, and once for each press
//! ([`Shell::person_did`]). Neither takes the other's part on trust, and no app
//! asks here for anything.
//!
//! What Settings itself may do for a press of the person's alone, such as giving
//! an app a permission back, bundled asks about in the same way
//! ([`Told::Did`]) and does itself: no app hears of it, and a program that
//! drives the desktop presses none of it ([`Shell::person_themselves_did`]).
//!
//! An app that runs is sent the event `run`, and its window comes in front. One
//! that does not run is started in front, and hears of the command as it
//! binds the protocol. An app whose toolkit does not know the event has its
//! window come in front, and nothing else.
//!
//! [`Told::Press`]: manifest::bundle::permissions::at_use::Told::Press
//! [`Told::Did`]: manifest::bundle::permissions::at_use::Told::Did

use accounts::request::PressAsked;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::wayland::seat::WaylandFocus;

use super::{Shortcuts, object, text};
use crate::clients::Peer;
use crate::shell::Shell;

/// A button that Settings says the person pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    /// The number of bundled's question.
    pub number: u64,
    /// The process of Settings.
    pub process: u64,
    /// The serial of the event that it was told of the press by.
    pub serial: u32,
    /// The bundle's ID of the app, and the command that it runs; none for what
    /// bundled does itself.
    pub runs: Option<(String, String)>,
}

impl Shortcuts {
    /// Whether nobody can press anything: the session is locked, or this
    /// desktop is not in front.
    pub fn is_away(&self) -> bool {
        self.locked || !self.front
    }

    /// Whether the program of the object `id` hears of commands that the
    /// person runs from outside of its windows.
    fn hears_runs(&self, id: &ObjectId) -> bool {
        let info = self.display.backend_handle().object_info(id.clone());
        info.is_ok_and(|info| info.version >= object::RUN_SINCE)
    }

    /// Tells the program of the object `id`, of the bundle `bundle`, which it
    /// just made, of the commands that it was started for.
    pub(super) fn runs_waiting(&mut self, id: &ObjectId, bundle: &str, now_ns: u64) {
        if self.hears_runs(id) {
            for command in self.waking.take_runs(bundle, now_ns) {
                self.tell(id, object::RUN, vec![text(&command)]);
            }
        }
    }

    /// Has the program `program` of the bundle `bundle` run `command`, if it
    /// hears of such.
    fn run_in(&self, bundle: &str, program: &ClientId, command: &str) -> bool {
        let handle = self.display.backend_handle();
        let is_its = |id| handle.get_client(id).is_ok_and(|client| client == *program);
        let mut objects = self
            .objects
            .iter()
            .filter(|bound| bound.bundle.as_deref() == Some(bundle) && is_its(bound.id.clone()));
        let hears = objects.find(|bound| self.hears_runs(&bound.id));
        if let Some(bound) = hears {
            self.tell(&bound.id, object::RUN, vec![text(command)]);
        }
        hears.is_some()
    }

    /// A program of the bundle `bundle` that hears of commands, the last that
    /// began to.
    fn program_of(&self, bundle: &str) -> Option<ClientId> {
        let mut objects = self.objects.iter().rev();
        let bound = objects
            .find(|bound| bound.bundle.as_deref() == Some(bundle) && self.hears_runs(&bound.id))?;
        self.display.backend_handle().get_client(bound.id.clone()).ok()
    }

    /// Has the app of `bundle` started for `command`, at `now_ns`.
    fn start_to_run(&mut self, bundle: &str, command: &str, now_ns: u64) {
        self.waking.wake_to_run(bundle, command, now_ns);
    }
}

impl Shell {
    /// Has the app of `button` run its command, if the person pressed it at
    /// most a second before `now_ns`. Returns whether they did.
    pub fn press_button(&mut self, button: &Button, now_ns: u64) -> bool {
        let Button { process, serial, .. } = button;
        if self.shortcuts.is_away() {
            return false;
        }
        let asked = PressAsked { id: button.number, process: *process, serial: *serial };
        // What Settings does itself, such as giving a permission back, lets
        // an app or a client do more, so it takes the person's own hand.
        let Some((bundle, command)) = &button.runs else {
            return self.person_themselves_did(asked, now_ns);
        };
        // A number of 0 is a press that another program's window lay over.
        if self.person_did(asked, now_ns).is_none_or(|window| window == 0) {
            return false;
        }
        match self.window_of_app(bundle) {
            Some((window, program)) => {
                self.go_to(&window);
                if self.shortcuts.run_in(bundle, &program, command) {
                    self.clipboard.inputs.brought(&program, now_ns);
                }
            }
            None => match self.shortcuts.program_of(bundle) {
                // It runs with no window, and opens one for the command.
                Some(program) => {
                    self.shortcuts.run_in(bundle, &program, command);
                    self.clipboard.inputs.brought(&program, now_ns);
                }
                None => self.shortcuts.start_to_run(bundle, command, now_ns),
            },
        }
        true
    }

    /// The window of the app of `bundle` that the person used last, and its
    /// program.
    fn window_of_app(&self, bundle: &str) -> Option<(Window, ClientId)> {
        self.windows.by_use().into_iter().find_map(|framed| {
            let client = framed.window.wl_surface()?.client()?;
            let is_its = Peer::of(&client).app() == Some(bundle);
            is_its.then(|| (framed.window.clone(), client.id()))
        })
    }
}
