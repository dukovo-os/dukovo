// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktopd is told of the keys (`dukovo_shell_keys_v1`).
//!
//! While desktopd has its object for them and does not hang, a key that is
//! the desktop's own ([`crate::keys::desktop`]) is sent to it, with a
//! serial that stands for the person's input. With each goes a ping: a key
//! that desktopd did not read within a second is windowd's to do, if
//! windowd has something it does for that key, and so is one that waits
//! when desktopd ends. It is done once.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use window_protocols::shell::{Key, Phase, keys, manager};

use super::{Desktopd, Fault, HANGS_NS, send};
use crate::keys::Ask;
use crate::shell::Shell;

/// A key that desktopd was sent and has not answered for.
#[derive(Debug)]
struct Waiting {
    /// What windowd does for the key itself.
    own: Ask,
    /// When it was pressed.
    at_ns: u64,
    /// Whether the ping that is not answered was sent after the key: the
    /// answer to one from before says nothing of the key.
    covered: bool,
    /// Whether the desktopd that was sent it is gone.
    lost: bool,
}

/// desktopd's object for the keys, and the key that waits.
#[derive(Debug, Default)]
pub struct Taken {
    object: Option<ObjectId>,
    /// The key that was pressed last, if windowd does something for it
    /// itself.
    waiting: Option<Waiting>,
}

impl Taken {
    /// desktopd answered its ping. Returns when the key was pressed that
    /// is to be asked about with the next, if one waits that this one was
    /// not sent for.
    pub(super) fn answered(&mut self) -> Option<u64> {
        let mut waiting = self.waiting.take()?;
        if waiting.covered {
            return None;
        }
        waiting.covered = true;
        let at_ns = waiting.at_ns;
        self.waiting = Some(waiting);
        Some(at_ns)
    }

    /// desktopd is gone: the key that waits is windowd's at once.
    pub(super) fn lost(&mut self) {
        self.object = None;
        if let Some(waiting) = &mut self.waiting {
            waiting.lost = true;
        }
    }
}

impl Desktopd {
    /// Whether the keys go to desktopd at `now_ns`: it asked for them and
    /// does not hang.
    pub fn takes_keys(&self, now_ns: u64) -> bool {
        self.keys.object.is_some() && self.runs(now_ns)
    }

    /// desktopd's object of `screen`, if it has one.
    pub fn output_of(&self, screen: &Output) -> Option<ObjectId> {
        let client = self.display.get_client(self.object.clone()?).ok()?;
        screen.client_outputs(&client).next().map(|output| output.id())
    }

    /// Sends desktopd the `key` with its `number`, of the serial `serial`
    /// and for its object `output` of a screen, which was pressed at
    /// `now_ns`, and asks whether it runs. `own` is what windowd does for
    /// the key itself.
    pub fn send_key(
        &mut self,
        (key, phase, number): (Key, Phase, i32),
        (serial, output): (u32, ObjectId),
        own: Option<Ask>,
        now_ns: u64,
    ) {
        let Some(object) = &self.keys.object else { return };
        let args = [
            Argument::Uint(key as u32),
            Argument::Uint(phase as u32),
            Argument::Int(number),
            Argument::Uint(serial),
            Argument::Object(output),
        ];
        send(&self.display, object, keys::KEY, args);
        let covered = self.owes_since().is_none();
        let waits = |own| Waiting { own, at_ns: now_ns, covered, lost: false };
        self.keys.waiting = own.map(waits);
        self.ask_alive(now_ns);
    }

    /// When the key that waits is windowd's to do, on the monotonic clock.
    pub fn key_due(&self) -> Option<u64> {
        let waiting = self.keys.waiting.as_ref()?;
        let since = self.owes_since().unwrap_or(waiting.at_ns);
        Some(if waiting.lost { 0 } else { since.saturating_add(HANGS_NS) })
    }

    /// What windowd is to do at `now_ns` for the key that waited for
    /// desktopd long enough, once.
    pub fn take_own_key(&mut self, now_ns: u64) -> Option<Ask> {
        self.key_due().filter(|due| *due <= now_ns)?;
        self.keys.waiting.take().map(|waiting| waiting.own)
    }
}

/// Makes the object `object`, through which desktopd is told.
pub fn get(shell: &mut Shell, object: ObjectId) -> Result<Arc<dyn ObjectData<Shell>>, Fault> {
    let desktopd = &mut shell.desktopd;
    if desktopd.keys.object.is_some() || !desktopd.is_its(&object) {
        return Err(Fault(manager::ALREADY, c"the desktop has the keys already"));
    }
    desktopd.keys.object = Some(object);
    Ok(Arc::new(OfKeys))
}

/// desktopd's object for the keys.
#[derive(Debug)]
struct OfKeys;

impl ObjectData<Shell> for OfKeys {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy`, the only one, is told of in `destroyed`.
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        if shell.desktopd.keys.object == Some(object) {
            shell.desktopd.keys.lost();
        }
    }
}
