// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's power, told to every program (`dukovo_power_v1`, ADR
//! 1183, dukovo-power(7)): whether it runs on its battery, whether it
//! saves power, and when it sleeps.
//!
//! sessiond says all of it. Every program may bind the global: it is told
//! what powers the machine on binding, and each change and each sleep
//! afterwards. A desktop without sessiond, in a console, tells the state of
//! a machine on mains and no sleep.

use std::os::fd::{OwnedFd, RawFd};
use std::sync::Arc;

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use window_protocols::power::{POWER, State, object};

use crate::shell::Shell;

/// What windowd keeps for the programs that hear of the power.
#[derive(Debug)]
pub struct Power {
    display: DisplayHandle,
    state: State,
    objects: Vec<ObjectId>,
}

impl Power {
    /// The power of a machine on mains, on `display`, which no program
    /// asked for yet.
    pub fn new(display: &DisplayHandle) -> Power {
        Power { display: display.clone(), state: State::default(), objects: Vec::new() }
    }

    /// The power is as `state` says from now on.
    pub fn set(&mut self, state: State) {
        if self.state != state {
            self.state = state;
            for object in &self.objects {
                self.tell_state(object);
            }
        }
    }

    /// The machine sleeps a moment from now.
    pub fn sleep(&self) {
        for object in &self.objects {
            self.send(object, object::SLEEP, []);
        }
    }

    /// It woke after `seconds`.
    pub fn wake(&self, seconds: u32) {
        for object in &self.objects {
            self.send(object, object::WAKE, [Argument::Uint(seconds)]);
        }
    }

    /// Tells `object` what the power is.
    fn tell_state(&self, object: &ObjectId) {
        let (source, r#use) = self.state.values();
        self.send(object, object::STATE, [Argument::Uint(source), Argument::Uint(r#use)]);
    }

    /// Sends the event `opcode` of `object` with `args`.
    fn send<const N: usize>(
        &self,
        object: &ObjectId,
        opcode: u16,
        args: [Argument<ObjectId, RawFd>; N],
    ) {
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        // A program that is gone hears nothing.
        let _ = self.display.backend_handle().send_event(event);
    }
}

/// The global, and each program's power object: they keep nothing.
#[derive(Debug)]
struct Global;

/// Offers the power on `display`, to every program. The global stays for
/// as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&POWER, POWER.version, Arc::new(Global))
}

impl GlobalHandler<Shell> for Global {
    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        shell.power.tell_state(&object);
        shell.power.objects.push(object);
        self
    }
}

impl ObjectData<Shell> for Global {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy` is the one request, and has no arguments: the object
        // is let go of in `destroyed`.
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        shell.power.objects.retain(|known| *known != object);
    }
}
