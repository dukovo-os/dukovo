// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which shell an Enter the person pressed went to
//! (`dukovo_typed_v1`).
//!
//! A command a person types at a shell's prompt may use their apps on
//! their own word, and a shell's word that a line was typed is not
//! enough, since any program can write to a terminal. windowd reads the
//! keyboard itself, so it keeps each press of Enter on a device's key
//! that it sends to a terminal the system started. The terminal says
//! which of its pseudo-terminals got the press, by the key event's
//! serial, and whoever asks whether a line was typed there spends that
//! word ([`Typed::take`]).
//!
//! Only a key of the machine's devices counts, and a test's of a test
//! image: not a braille display's, mouse keys', or a key windowd makes
//! itself (`desktop.rs`, `of_a_device`). Everything is passed over when
//! in doubt, which costs the person a card and nothing else.

use std::collections::{BTreeSet, VecDeque};
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use input::abi::{KEY_ENTER, KEY_KPENTER};
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use sysapi::time::monotonic_ns;
use window_protocols::typed::{TYPED, object};

use crate::clients::{Kind, Peer};
use crate::shell::Shell;

/// How long after a press of Enter it still vouches for a line.
const FRESH_NS: u64 = 2_000_000_000;

/// How many presses are kept of each sort, the newest.
const KEPT_MOST: usize = 32;

/// A press of Enter that went to a terminal, which has not said which
/// shell got it.
#[derive(Debug)]
struct Sent {
    client: ClientId,
    process: u64,
    serial: u32,
    at_ns: u64,
}

/// A press of Enter a terminal said went to a shell of its own.
#[derive(Debug)]
struct Said {
    /// The terminal's process.
    process: u64,
    /// The file number of the shell's pseudo-terminal.
    terminal: u64,
    at_ns: u64,
}

/// The processes of the terminals the system started, which the global's
/// handler reads too.
type Terminals = Arc<Mutex<BTreeSet<u64>>>;

/// What windowd knows of the lines the person typed.
#[derive(Debug)]
pub struct Typed {
    terminals: Terminals,
    /// The Enter of a device that windowd is dealing with.
    device: Option<u16>,
    sent: VecDeque<Sent>,
    said: VecDeque<Said>,
}

/// Keeps `value` as the newest of `kept`, of which the oldest goes when
/// there is no more room.
fn keep<T>(kept: &mut VecDeque<T>, value: T) {
    if kept.len() == KEPT_MOST {
        kept.pop_front();
    }
    kept.push_back(value);
}

/// Whether a press at `at_ns` still vouches at `now_ns`.
fn fresh(at_ns: u64, now_ns: u64) -> bool {
    now_ns.saturating_sub(at_ns) <= FRESH_NS
}

impl Typed {
    /// Offers `dukovo_typed_v1` on `display`, to the connections of the
    /// terminals that are added and to no other.
    pub fn offer(display: &DisplayHandle) -> Typed {
        let terminals = Terminals::default();
        let handler = Arc::new(Offered(terminals.clone()));
        display.backend_handle().create_global::<Shell>(&TYPED, TYPED.version, handler);
        Typed { terminals, device: None, sent: VecDeque::new(), said: VecDeque::new() }
    }

    /// The system started a terminal as the process `process`. It is
    /// added before the terminal asks what windowd offers, which is not
    /// told of again.
    // Only the tests add one until windowd is told of the terminals.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn add_terminal(&mut self, process: u64) {
        self.terminals.lock().unwrap_or_else(PoisonError::into_inner).insert(process);
    }

    /// A key of a device that went down as `code` is being dealt with,
    /// or with `None` no longer is.
    pub fn device_key(&mut self, code: Option<u16>) {
        self.device = code.filter(|code| matches!(*code, KEY_ENTER | KEY_KPENTER));
    }

    /// The key `code` went down for the program of `focus`, in the key
    /// event of `serial`. `held` is whether the key was down already,
    /// as for a repeat or the same key of another keyboard.
    pub fn pressed(&mut self, code: u16, held: bool, focus: Option<&WlSurface>, serial: u32) {
        if held || self.device != Some(code) {
            return;
        }
        let Some(client) = focus.and_then(Resource::client) else { return };
        let who = &Peer::of(&client).who;
        if who.kind == Kind::Own && is_one(&self.terminals, who.process) {
            let at_ns = monotonic_ns();
            let sent = Sent { client: client.id(), process: who.process, serial, at_ns };
            keep(&mut self.sent, sent);
        }
    }

    /// The program `client` says that the Enter of the key event
    /// `serial` went to its pseudo-terminal of the number `terminal`.
    fn entered(&mut self, client: &ClientId, serial: u32, terminal: u64, now_ns: u64) {
        let at = self.sent.iter().position(|sent| sent.serial == serial && sent.client == *client);
        let Some(sent) = at.and_then(|at| self.sent.remove(at)) else { return };
        if fresh(sent.at_ns, now_ns) {
            keep(&mut self.said, Said { process: sent.process, terminal, at_ns: sent.at_ns });
        }
    }

    /// Whether the person pressed Enter in the last two seconds, at
    /// `now_ns` on the monotonic clock, for the shell on the
    /// pseudo-terminal `terminal` of the terminal that is the process
    /// `process`. Every such press is spent with the answer, so none is
    /// left to vouch for another line.
    // Only the tests ask until windowd is asked over its socket.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn take(&mut self, process: u64, terminal: u64, now_ns: u64) -> bool {
        let mut typed = false;
        self.said.retain(|said| {
            let this = said.process == process && said.terminal == terminal;
            typed |= this && fresh(said.at_ns, now_ns);
            !this
        });
        typed
    }
}

/// Whether the system started a terminal as the process `process`.
fn is_one(terminals: &Terminals, process: u64) -> bool {
    terminals.lock().unwrap_or_else(PoisonError::into_inner).contains(&process)
}

/// The global, and a terminal's bound object.
#[derive(Debug)]
struct Offered(Terminals);

impl GlobalHandler<Shell> for Offered {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        // A sandboxed program or root's is no terminal of the
        // desktop's, whatever its process number.
        data.downcast_ref::<Peer>()
            .is_some_and(|peer| peer.who.kind == Kind::Own && is_one(&self.0, peer.who.process))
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

impl ObjectData<Shell> for Offered {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        if let (
            object::ENTERED,
            &[Argument::Uint(serial), Argument::Uint(high), Argument::Uint(low)],
        ) = (request.opcode, &request.args[..])
        {
            let terminal = u64::from(high) << 32 | u64::from(low);
            shell.typed.entered(&client, serial, terminal, monotonic_ns());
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
    use smithay::reexports::wayland_server::Display;

    use super::*;

    const SECOND: u64 = 1_000_000_000;

    /// What windowd knows after a press of Enter at `at_ns` of the
    /// event 7 went to the terminal that is process 40, and that
    /// terminal's client.
    fn pressed_at(at_ns: u64) -> (Display<Shell>, Typed, ClientId) {
        let display = Display::<Shell>::new().unwrap();
        let mut typed = Typed::offer(&display.handle());
        let client = some_client(&display);
        keep(&mut typed.sent, Sent { client: client.clone(), process: 40, serial: 7, at_ns });
        (display, typed, client)
    }

    /// The ID of a program that connects to `display`.
    fn some_client(display: &Display<Shell>) -> ClientId {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        display.handle().insert_client(ours, Arc::new(())).unwrap().id()
    }

    #[test]
    fn an_enter_the_terminal_names_is_taken_once() {
        let (_display, mut typed, client) = pressed_at(SECOND);
        typed.entered(&client, 7, 90, SECOND);
        assert!(typed.take(40, 90, 2 * SECOND));
        assert!(!typed.take(40, 90, 2 * SECOND));
    }

    #[test]
    fn an_enter_is_no_other_shell_s_or_terminal_s() {
        let (_display, mut typed, client) = pressed_at(SECOND);
        typed.entered(&client, 7, 90, SECOND);
        assert!(!typed.take(40, 91, SECOND));
        assert!(!typed.take(41, 90, SECOND));
        assert!(typed.take(40, 90, SECOND));
    }

    #[test]
    fn a_serial_of_no_press_or_of_another_program_s_is_passed_over() {
        let (display, mut typed, client) = pressed_at(SECOND);
        typed.entered(&client, 8, 90, SECOND);
        typed.entered(&some_client(&display), 7, 90, SECOND);
        assert!(!typed.take(40, 90, SECOND));
        // A press names one shell, the first one said.
        typed.entered(&client, 7, 90, SECOND);
        typed.entered(&client, 7, 91, SECOND);
        assert!(!typed.take(40, 91, SECOND));
        assert!(typed.take(40, 90, SECOND));
    }

    #[test]
    fn a_press_more_than_two_seconds_old_vouches_for_nothing() {
        let (_display, mut typed, client) = pressed_at(SECOND);
        typed.entered(&client, 7, 90, 3 * SECOND + 1);
        assert!(!typed.take(40, 90, 3 * SECOND + 1));
        let (_display, mut typed, client) = pressed_at(SECOND);
        typed.entered(&client, 7, 90, 3 * SECOND);
        assert!(!typed.take(40, 90, 3 * SECOND + 1));
        let (_display, mut typed, client) = pressed_at(SECOND);
        typed.entered(&client, 7, 90, 3 * SECOND);
        assert!(typed.take(40, 90, 3 * SECOND));
    }

    #[test]
    fn the_newest_thirty_two_are_kept() {
        let (_display, mut typed, client) = pressed_at(SECOND);
        for serial in 0..40 {
            let sent = Sent { client: client.clone(), process: 40, serial, at_ns: SECOND };
            keep(&mut typed.sent, sent);
        }
        assert_eq!(typed.sent.len(), KEPT_MOST);
        for serial in 0..40 {
            typed.entered(&client, serial, u64::from(serial), SECOND);
        }
        assert!(!typed.take(40, 7, SECOND));
        assert!(typed.take(40, 39, SECOND));
    }
}
