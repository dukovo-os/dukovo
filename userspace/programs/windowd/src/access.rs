// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window holds, as its program says it
//! (`dukovo_accessibility_v1`, ADR 0880).
//!
//! A program describes a window as a tree of nodes, in updates it
//! pushes: files of JSON (dukovo-accessibility(7)). windowd reads none
//! of them. It passes each file on to the desktop's screen reader
//! ([`crate::reader`]) with the number the reader knows the window by,
//! and counts how many the reader has not read yet.
//!
//! A program builds nothing until it is told that something listens,
//! with the `wanted` event: while no reader runs every window is told
//! 0, and an update that comes all the same is dropped. A program that
//! sends updates faster than the reader reads them is told to stop
//! once [`UNREAD_MOST`] wait, and to start over with the whole tree
//! once they are read.
//!
//! The protocol is spoken from the tables of `window-protocols`, with
//! no code written by a tool.

use std::cell::{RefCell, RefMut};
use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{Logical, Rectangle, SERIAL_COUNTER};
use window_protocols::accessibility::{MANAGER, Spot, UPDATE_MOST, accessible, manager, wanted};

use crate::reader::FAR;

use crate::shell::Shell;

/// How many updates of one window may wait for the reader before the
/// window's program is told to stop.
pub const UNREAD_MOST: u32 = 64;

/// What windowd keeps of how one window is described.
#[derive(Debug, Default)]
pub struct Accessible {
    /// The program's accessible object for the window, while it has
    /// one.
    object: Option<ObjectId>,
    /// What the object was last told is wanted; nothing yet for one
    /// that was just made.
    told: Option<u32>,
    /// The serial of the last update passed to the reader.
    serial: u32,
    /// How many updates were passed to the reader and are not read.
    unread: u32,
    /// Whether the program was told to stop until they are read.
    stopped: bool,
    /// Where in the window the thing with the keyboard is and where
    /// the text cursor is, as the program last said while it was
    /// asked ([`Spot`]).
    spots: [Option<Rectangle<i32, Logical>>; 2],
}

impl Accessible {
    /// What windowd keeps of how `window` is described.
    ///
    /// # Panics
    ///
    /// If it is taken while it is held already: every use here is over
    /// before the next begins.
    pub fn of(window: &Window) -> RefMut<'_, Accessible> {
        window.user_data().get_or_insert(|| RefCell::new(Accessible::default())).borrow_mut()
    }

    /// Tells the window's program what is wanted of it, if it has an
    /// object and was last told otherwise: `listens` is what the
    /// desktop wants of the window now, of which a program that is
    /// stopped is told all but the tree.
    pub fn want(&mut self, display: &DisplayHandle, listens: u32) {
        let Some(object) = &self.object else { return };
        if listens & wanted::TREE == 0 {
            // No reader waits for what was passed on: a program that
            // was stopped begins again when one listens.
            (self.unread, self.stopped) = (0, false);
        }
        if listens & wanted::SPOT == 0 {
            // What the program said while it was asked is out of date
            // by the time it is asked again.
            self.spots = [None; 2];
        }
        let what = if self.stopped { listens & !wanted::TREE } else { listens };
        if self.told == Some(what) {
            return;
        }
        self.told = Some(what);
        let event = Message {
            sender_id: object.clone(),
            opcode: accessible::WANTED,
            args: [Argument::Uint(what)].into_iter().collect(),
        };
        // An object whose program is gone hears nothing.
        let _ = display.backend_handle().send_event(event);
    }

    /// Whether the program was told that updates of the tree are
    /// wanted.
    fn tree_wanted(&self) -> bool {
        self.told.is_some_and(|told| told & wanted::TREE != 0)
    }

    /// Where in the window `spot` is, if the program said.
    pub fn spot(&self, spot: Spot) -> Option<Rectangle<i32, Logical>> {
        self.spots[spot as usize]
    }

    /// The program says that `spot` is at `area` of the window, or
    /// nowhere for an empty one. What it says while the spot is not
    /// wanted is dropped.
    fn spotted(&mut self, spot: Spot, area: Rectangle<i32, Logical>) {
        if self.told.is_some_and(|told| told & wanted::SPOT != 0) {
            self.spots[spot as usize] = (!area.is_empty()).then_some(area);
        }
    }

    /// An update is passed to the reader. Returns its serial, and
    /// whether the program is to be told to stop: as many wait now as
    /// may.
    fn passed(&mut self) -> (u32, bool) {
        self.serial = self.serial.wrapping_add(1);
        self.unread += 1;
        self.stopped = self.unread >= UNREAD_MOST;
        (self.serial, self.stopped)
    }

    /// The reader read the update of `serial` and those before it.
    /// Returns whether the program, which was stopped, is to be told to
    /// start again: nothing waits any more.
    pub fn read(&mut self, serial: u32) -> bool {
        // An answer for an update that was never passed, or was
        // answered already, counts for nothing.
        let behind = self.serial.wrapping_sub(serial);
        if behind < self.unread {
            self.unread = behind;
        }
        let again = self.stopped && self.unread == 0;
        self.stopped &= !again;
        again
    }

    /// Asks the window's program to do `action` with the node `node` of
    /// its tree (the protocol's `act` event), if it describes the
    /// window.
    pub fn act(&self, display: &DisplayHandle, node: u32, action: u32) {
        let Some(object) = self.object.as_ref().filter(|_| self.tree_wanted()) else { return };
        let serial = u32::from(SERIAL_COUNTER.next_serial());
        let args = [node, action, serial].map(Argument::Uint).into_iter().collect();
        let event = Message { sender_id: object.clone(), opcode: accessible::ACT, args };
        let _ = display.backend_handle().send_event(event);
    }
}

/// The global, and each program's bound manager: a manager keeps
/// nothing.
#[derive(Debug)]
struct Manager;

/// A program's accessible object for the window whose own surface is
/// `surface`, or for none: the window was gone when it was made.
#[derive(Debug)]
struct Object {
    surface: Option<WlSurface>,
}

impl Object {
    /// The window `object`, which this is the data of, is the
    /// accessible object of. A surface may have become another
    /// window's since the object was made; the object then does
    /// nothing more.
    fn window(&self, shell: &Shell, object: &ObjectId) -> Option<Window> {
        let window = shell.window_with(self.surface.as_ref()?)?;
        let its = Accessible::of(&window).object.as_ref() == Some(object);
        its.then_some(window)
    }
}

/// Offers the accessibility manager on `display`. The global stays for
/// as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&MANAGER, MANAGER.version, Arc::new(Manager))
}

impl GlobalHandler<Shell> for Manager {
    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _manager: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

impl ObjectData<Shell> for Manager {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // The backend has held the arguments to the table: the other
        // request, `destroy`, has none and makes nothing.
        let [Argument::NewId(object), Argument::Object(toplevel)] = &request.args[..] else {
            return None;
        };
        debug_assert_eq!(request.opcode, manager::GET_ACCESSIBLE);
        let display = DisplayHandle::from(handle.clone());
        let window = XdgToplevel::from_id(&display, toplevel.clone())
            .ok()
            .and_then(|toplevel| shell.window_of_toplevel(&toplevel));
        let Some(window) = window else { return Some(Arc::new(Object { surface: None })) };
        if Accessible::of(&window).object.is_some() {
            let said = c"the toplevel has an accessible object already".to_owned();
            handle.post_error(request.sender_id, manager::ALREADY, said);
            return None;
        }
        *Accessible::of(&window) =
            Accessible { object: Some(object.clone()), ..Accessible::default() };
        // The program is answered at once, with what is wanted of a
        // window the reader knows, and with nothing for one it has yet
        // to be told of ([`crate::reader::settle`]).
        let listens = shell.reader.listens_to(&window);
        Accessible::of(&window).want(&display, listens);
        let surface = window.toplevel().map(|toplevel| toplevel.wl_surface().clone());
        Some(Arc::new(Object { surface }))
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _manager: ObjectId,
    ) {
    }
}

impl ObjectData<Shell> for Object {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        mut request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        if request.opcode == accessible::SPOT {
            let &[
                Argument::Uint(kind),
                Argument::Int(x),
                Argument::Int(y),
                Argument::Int(width),
                Argument::Int(height),
            ] = &request.args[..]
            else {
                return None;
            };
            let spot = Spot::of(kind)?;
            let window = self.window(shell, &request.sender_id)?;
            let near = |value: i32| value.clamp(-FAR, FAR);
            let area =
                Rectangle::new((near(x), near(y)).into(), (near(width), near(height)).into());
            Accessible::of(&window).spotted(spot, area);
            return None;
        }
        // `destroy` is told of in `destroyed`.
        if request.opcode != accessible::UPDATE {
            return None;
        }
        let [Argument::Fd(_), Argument::Uint(size)] = &request.args[..] else { return None };
        let size = *size;
        if size > UPDATE_MOST {
            let said = c"an update is larger than the protocol allows".to_owned();
            handle.post_error(request.sender_id, accessible::TOO_LARGE, said);
            return None;
        }
        let Argument::Fd(file) = request.args.swap_remove(0) else { return None };
        let window = self.window(shell, &request.sender_id)?;
        let display = DisplayHandle::from(handle.clone());
        let mut accessible = Accessible::of(&window);
        // An update nothing asked for is dropped, and its file closed.
        if !accessible.tree_wanted() {
            return None;
        }
        let number = shell.reader.number_of(&window)?;
        let (serial, stop) = accessible.passed();
        shell.reader.pass(number, &file, size, serial);
        if stop {
            let listens = shell.reader.listens_to(&window);
            accessible.want(&display, listens);
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        let Some(window) = self.window(shell, &object) else { return };
        *Accessible::of(&window) = Accessible::default();
        // The reader forgets what the window held.
        shell.reader.undescribed(&window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window's state whose program was told the tree is wanted.
    fn listened_to() -> Accessible {
        Accessible { told: Some(wanted::TREE), ..Accessible::default() }
    }

    #[test]
    fn a_program_is_stopped_when_too_many_updates_wait_and_started_when_all_are_read() {
        let mut accessible = listened_to();
        for serial in 1..UNREAD_MOST {
            assert_eq!(accessible.passed(), (serial, false));
        }
        assert_eq!(accessible.passed(), (UNREAD_MOST, true));
        // Some are read: more wait still.
        assert!(!accessible.read(UNREAD_MOST - 1));
        assert_eq!(accessible.unread, 1);
        assert!(accessible.read(UNREAD_MOST));
        assert!(!accessible.stopped);
        // It is told so once.
        assert!(!accessible.read(UNREAD_MOST));
    }

    #[test]
    fn an_answer_for_no_update_that_waits_counts_for_nothing() {
        let mut accessible = listened_to();
        accessible.passed();
        accessible.passed();
        // Of an update that was never passed.
        assert!(!accessible.read(7));
        assert_eq!(accessible.unread, 2);
        assert!(!accessible.read(1));
        assert_eq!(accessible.unread, 1);
        // Of one that was answered already.
        assert!(!accessible.read(1));
        assert_eq!(accessible.unread, 1);
        assert!(!accessible.read(2));
        assert_eq!(accessible.unread, 0);
    }

    #[test]
    fn a_window_with_no_object_is_told_and_asked_nothing() {
        let accessible = Accessible::default();
        assert!(!accessible.tree_wanted());
        assert_eq!(accessible.told, None);
    }
}
