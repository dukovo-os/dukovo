// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window, or a panel of desktopd's, holds, as its program says it
//! (`dukovo_accessibility_v1`, ADRs 0880 and 1020).
//!
//! A program describes a window as a tree of nodes, in updates it
//! pushes: files of JSON (dukovo-accessibility(7)). windowd reads none
//! of them. It passes each file on to the desktop's screen reader
//! ([`crate::reader`]) with the number the reader knows the window by,
//! and counts how many the reader has not read yet. From version 2 an
//! update may come in pieces, which are passed on as they come, the
//! last with the update's serial.
//!
//! A program builds nothing until it is told that something listens,
//! with the `wanted` event: while no reader runs every window is told
//! 0, and an update that comes all the same is dropped. A program that
//! sends updates faster than the reader reads them is told to stop
//! once [`UNREAD_MOST`] updates wait, or more than [`PIECES_MOST`]
//! pieces of them, and to start over with the whole tree once they are
//! read. A whole tree in the most pieces an update has stops no
//! program by itself, so a program that starts over is not stopped
//! again for it alone.
//!
//! The protocol is spoken from the tables of `window-protocols`, with
//! no code written by a tool.

use std::cell::{RefCell, RefMut};
use std::collections::VecDeque;
use std::ffi::CStr;
use std::os::fd::OwnedFd;
use std::rc::Rc;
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
use smithay::wayland::compositor::get_role;
use smithay::wayland::seat::WaylandFocus;
use window_protocols::accessibility::{
    Action, MANAGER, PIECES_MOST, Spot, UPDATE_MOST, accessible, manager, wanted,
};

use crate::reader::FAR;

use crate::shell::Shell;
use crate::shell_protocol::surfaces;
#[cfg(feature = "test-input")]
use crate::tree_kept::Kept;

/// How many updates of one window may wait for the reader before the
/// window's program is told to stop.
pub const UNREAD_MOST: u32 = 64;

/// What windowd keeps of how one window is described.
#[derive(Debug, Default)]
pub struct Accessible {
    /// The program's accessible object for the window, while it has
    /// one, and the version it is spoken in.
    object: Option<ObjectId>,
    version: u32,
    /// What the object was last told is wanted; nothing yet for one
    /// that was just made.
    told: Option<u32>,
    /// The serial of the last update passed to the reader.
    serial: u32,
    /// The updates passed to the reader and not read yet, the oldest
    /// first: how many pieces each came in. The last is that of
    /// [`Accessible::serial`].
    waiting: VecDeque<u32>,
    /// The pieces of the update the program is sending that came
    /// before its last, and of them those passed to the reader.
    parts: u32,
    parts_passed: u32,
    /// Whether a piece of that update was dropped, and so is the rest
    /// of it.
    torn: bool,
    /// Whether the program was told to stop until they are read.
    stopped: bool,
    /// Where in the window the thing with the keyboard is and where
    /// the text cursor is, as the program last said while it was
    /// asked ([`Spot`]).
    spots: [Option<Rectangle<i32, Logical>>; 2],
    /// Whether a test that drives the desktop is bound, which asks
    /// for the tree of every window described, reader or none.
    #[cfg(feature = "test-input")]
    pub tests: bool,
    /// The tree as the program last described it, for that test.
    #[cfg(feature = "test-input")]
    pub kept: Kept,
    /// Whether the program was told that the tree is wanted and has
    /// sent no update since: the first it sends holds the whole tree.
    #[cfg(feature = "test-input")]
    coming: bool,
}

/// What the program of a panel says it holds: the panel's own, however
/// many hold it.
#[derive(Clone, Debug, Default)]
pub struct PanelSays(Rc<RefCell<Accessible>>);

/// What a program describes: a window of its, or a panel of desktopd's.
#[derive(Clone, Debug)]
pub enum Described {
    /// The window.
    Window(Window),
    /// The panel with this surface of its own, and what is kept of how it
    /// is described.
    Panel(WlSurface, PanelSays),
}

impl PartialEq for Described {
    fn eq(&self, other: &Described) -> bool {
        match (self, other) {
            (Described::Window(one), Described::Window(other)) => one == other,
            // A surface may be another panel's after the first is gone.
            (Described::Panel(_, one), Described::Panel(_, other)) => Rc::ptr_eq(&one.0, &other.0),
            _ => false,
        }
    }
}

impl Described {
    /// What windowd keeps of how it is described.
    ///
    /// # Panics
    ///
    /// As [`Accessible::of`].
    pub fn accessible(&self) -> RefMut<'_, Accessible> {
        match self {
            Described::Window(window) => Accessible::of(window),
            Described::Panel(_, says) => says.0.borrow_mut(),
        }
    }

    /// Its own surface.
    pub fn surface(&self) -> Option<WlSurface> {
        match self {
            Described::Window(window) => window.wl_surface().map(std::borrow::Cow::into_owned),
            Described::Panel(surface, _) => Some(surface.clone()),
        }
    }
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
        let Some(object) = self.object.clone() else { return };
        let Some(what) = self.listened(listens) else { return };
        let event = Message {
            sender_id: object,
            opcode: accessible::WANTED,
            args: [Argument::Uint(what)].into_iter().collect(),
        };
        // An object whose program is gone hears nothing.
        let _ = display.backend_handle().send_event(event);
    }

    /// The desktop wants `listens` of the window now. Returns what the
    /// program is to be told is wanted, if it was told otherwise.
    fn listened(&mut self, listens: u32) -> Option<u32> {
        #[cfg(feature = "test-input")]
        let listens = if self.tests { listens | wanted::TREE } else { listens };
        if listens & wanted::TREE == 0 {
            #[cfg(feature = "test-input")]
            self.kept.clear();
            // No reader waits for what was passed on: a program that
            // was stopped begins again when one listens. Of an update
            // it is still sending, the rest is dropped.
            self.waiting.clear();
            self.stopped = false;
            self.torn |= self.parts > 0;
        }
        if listens & wanted::SPOT == 0 {
            // What the program said while it was asked is out of date
            // by the time it is asked again.
            self.spots = [None; 2];
        }
        let what = if self.stopped { listens & !wanted::TREE } else { listens };
        (self.told != Some(what)).then(|| {
            #[cfg(feature = "test-input")]
            if what & wanted::TREE == 0 {
                self.coming = false;
            } else if !self.tree_wanted() {
                self.coming = true;
            }
            self.told = Some(what);
            what
        })
    }

    /// Whether a test that asks for the tree is to wait for it: the
    /// program was asked for it for the tests, and the whole tree it
    /// sends first has yet to come.
    #[cfg(feature = "test-input")]
    pub fn tree_coming(&self) -> bool {
        self.tests && self.coming
    }

    /// Whether the program was told that updates of the tree are
    /// wanted.
    fn tree_wanted(&self) -> bool {
        self.told.is_some_and(|told| told & wanted::TREE != 0)
    }

    /// Keeps the first `size` bytes of `file`, a piece of an update
    /// that is the `last` or not, for the tests that ask for the tree,
    /// while the program is asked for it. A file that is shorter than
    /// `size`, or no file that can be read from the start, is dropped
    /// with its update, as the reader drops it, and so is a piece that
    /// would make its update larger than one may be ([`Kept::fits`]).
    #[cfg(feature = "test-input")]
    fn keep(&mut self, file: &OwnedFd, size: u32, last: bool) {
        // Whatever becomes of it, an update that ends ends the wait for
        // the first.
        self.coming &= !last;
        if !self.tests || !self.tree_wanted() {
            return;
        }
        let size = size as usize;
        let Some(bytes) = self.kept.fits(size).then(|| held_in(file, size)).flatten() else {
            self.kept.lose(last);
            return;
        };
        if last {
            self.kept.last(&bytes);
        } else {
            self.kept.piece(&bytes);
        }
    }

    /// The version of `dukovo_accessible_v1` the window's program
    /// describes it in, if it does.
    pub fn speaks(&self) -> Option<u32> {
        self.object.as_ref().map(|_| self.version)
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

    /// A piece of an update that is not its last came, with `takes`
    /// saying whether the reader takes pieces: what becomes of it.
    fn part(&mut self, takes: bool) -> Piece {
        // The last piece is still to come.
        if self.parts + 1 >= PIECES_MOST {
            return Piece::TooMany;
        }
        self.parts += 1;
        let pass = takes && self.tree_wanted() && !self.torn;
        self.parts_passed += u32::from(pass);
        self.torn |= !pass;
        if pass { Piece::Passed } else { Piece::Dropped }
    }

    /// The last piece of an update came. Returns how many pieces the
    /// update came in, if all those before it were passed to the reader
    /// and it is to be: otherwise the update is dropped. Either way the
    /// next piece begins another update.
    fn last(&mut self) -> Option<u32> {
        let pieces = self.parts_passed + 1;
        let whole = self.tree_wanted() && !self.torn;
        (self.parts, self.parts_passed, self.torn) = (0, 0, false);
        whole.then_some(pieces)
    }

    /// An update of `pieces` pieces is passed to the reader. Returns
    /// its serial, and whether the program is to be told to stop: as
    /// many wait now as may.
    fn passed(&mut self, pieces: u32) -> (u32, bool) {
        self.serial = self.serial.wrapping_add(1);
        self.waiting.push_back(pieces);
        let waiting = self.waiting.iter().sum::<u32>();
        self.stopped = self.waiting.len() >= UNREAD_MOST as usize || waiting > PIECES_MOST;
        (self.serial, self.stopped)
    }

    /// The reader read the update of `serial` and those before it.
    /// Returns whether the program, which was stopped, is to be told to
    /// start again: nothing waits any more.
    pub fn read(&mut self, serial: u32) -> bool {
        // An answer for an update that was never passed, or was
        // answered already, counts for nothing.
        let behind = self.serial.wrapping_sub(serial) as usize;
        if behind < self.waiting.len() {
            self.waiting.drain(..self.waiting.len() - behind);
        }
        let again = self.stopped && self.waiting.is_empty();
        self.stopped &= !again;
        again
    }

    /// Asks the window's program to do `action` with the node `node` of
    /// its tree, if it describes the window: with the protocol's `act`
    /// event, or with `act_on` and `argument` for an action of version
    /// 2, which a program of version 1 is not asked.
    pub fn act(&self, display: &DisplayHandle, node: u32, action: Action, argument: &CStr) {
        let Some(object) = self.object.as_ref().filter(|_| self.tree_wanted()) else { return };
        let serial = u32::from(SERIAL_COUNTER.next_serial());
        let (opcode, args) = if action.has_argument() {
            if self.version < accessible::PARTS_SINCE {
                return;
            }
            let argument = Argument::Str(Some(Box::new(argument.to_owned())));
            let args = [Argument::Uint(node), Argument::Uint(action as u32), argument];
            (accessible::ACT_ON, args.into_iter().chain([Argument::Uint(serial)]).collect())
        } else {
            let args = [node, action as u32, serial].map(Argument::Uint);
            (accessible::ACT, args.into_iter().collect())
        };
        let event = Message { sender_id: object.clone(), opcode, args };
        let _ = display.backend_handle().send_event(event);
    }
}

/// The first `size` bytes of `file`, if it holds them by its own
/// account. A pipe or a terminal, which a read could wait on for as long
/// as its program liked, has no length, and windowd waits on no program
/// (as the reader does not, `desktop-reader`'s `update_in`).
#[cfg(feature = "test-input")]
fn held_in(file: &OwnedFd, size: usize) -> Option<Vec<u8>> {
    use std::os::unix::fs::FileExt;

    let file = std::fs::File::from(file.try_clone().ok()?);
    let length = file.metadata().ok()?.len();
    if length < u64::try_from(size).ok()? {
        return None;
    }
    let mut bytes = vec![0; size];
    file.read_exact_at(&mut bytes, 0).ok().map(|()| bytes)
}

/// What becomes of a piece of an update that is not its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    /// It is passed to the reader.
    Passed,
    /// It is dropped, with the rest of its update: the tree is not
    /// wanted, or the reader takes no pieces.
    Dropped,
    /// The update has more pieces than one may have.
    TooMany,
}

/// The global, and each program's bound manager: a manager keeps
/// nothing.
#[derive(Debug)]
struct Manager;

/// A program's accessible object for the window or the panel whose own
/// surface is `surface`, or for none: it was gone when the object was
/// made.
#[derive(Debug)]
struct Object {
    surface: Option<WlSurface>,
}

impl Object {
    /// The window or the panel `object`, which this is the data of, is
    /// the accessible object of. A surface may have become another
    /// window's since the object was made; the object then does
    /// nothing more.
    fn described(&self, shell: &Shell, object: &ObjectId) -> Option<Described> {
        let surface = self.surface.as_ref()?;
        let window = shell.window_with(surface).map(Described::Window);
        let what = window.or_else(|| shell.desktopd.surfaces.described(surface))?;
        let its = what.accessible().object.as_ref() == Some(object);
        its.then_some(what)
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
        let [Argument::NewId(object), Argument::Object(of)] = &request.args[..] else {
            return None;
        };
        let display = DisplayHandle::from(handle.clone());
        let what = if request.opcode == manager::GET_SHELL_ACCESSIBLE {
            let surface = WlSurface::from_id(&display, of.clone()).ok();
            if surface.as_ref().and_then(get_role) != Some(surfaces::ROLE) {
                let said = c"the surface is no shell surface".to_owned();
                handle.post_error(request.sender_id, manager::ROLE, said);
                return None;
            }
            surface.and_then(|surface| shell.desktopd.surfaces.described(&surface))
        } else {
            let toplevel = XdgToplevel::from_id(&display, of.clone()).ok();
            let window = toplevel.and_then(|toplevel| shell.window_of_toplevel(&toplevel));
            window.map(Described::Window)
        };
        let Some(what) = what else { return Some(Arc::new(Object { surface: None })) };
        if what.accessible().object.is_some() {
            let said = c"the toplevel has an accessible object already".to_owned();
            handle.post_error(request.sender_id, manager::ALREADY, said);
            return None;
        }
        // Later versions describe a window as version 2 does.
        let version = handle.object_info(object.clone()).map_or(1, |info| info.version);
        let version = version.min(accessible::PARTS_SINCE);
        *what.accessible() = Accessible {
            object: Some(object.clone()),
            version,
            #[cfg(feature = "test-input")]
            // A test that asks for the trees gets those of windows.
            tests: matches!(what, Described::Window(_)) && shell.test_input.wants_trees(),
            ..Accessible::default()
        };
        // The program is answered at once, with what is wanted of a
        // window the reader knows, and with nothing for one it has yet
        // to be told of ([`crate::reader::settle`]). The reader hears
        // which version the window is described in first.
        if let Some(number) = shell.reader.number_of(&what) {
            shell.reader.speaks(number, version);
        }
        let listens = shell.reader.listens_to(&what);
        what.accessible().want(&display, listens);
        Some(Arc::new(Object { surface: what.surface() }))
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
        request: Message<ObjectId, OwnedFd>,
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
            let what = self.described(shell, &request.sender_id)?;
            let near = |value: i32| value.clamp(-FAR, FAR);
            let area =
                Rectangle::new((near(x), near(y)).into(), (near(width), near(height)).into());
            what.accessible().spotted(spot, area);
            return None;
        }
        // `destroy` is told of in `destroyed`.
        let last = match request.opcode {
            accessible::UPDATE => true,
            accessible::UPDATE_PART => false,
            _ => return None,
        };
        // An update that is dropped is dropped whole: nothing is owed.
        let _ = self.updated(handle, shell, request, last);
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        let Some(what) = self.described(shell, &object) else { return };
        *what.accessible() = Accessible::default();
        // The reader forgets what the window held.
        shell.reader.undescribed(&what);
    }
}

impl Object {
    /// Passes the update or the piece of one that `request` carries to
    /// the reader: the update's `last` piece, or one before it. None
    /// where it went nowhere: its window is gone, or nothing reads it.
    fn updated(
        &self,
        handle: &Handle,
        shell: &mut Shell,
        mut request: Message<ObjectId, OwnedFd>,
        last: bool,
    ) -> Option<()> {
        let [Argument::Fd(_), Argument::Uint(size)] = &request.args[..] else { return None };
        let size = *size;
        let too_large = || {
            let said = c"an update is larger than the protocol allows".to_owned();
            handle.post_error(request.sender_id.clone(), accessible::TOO_LARGE, said);
        };
        if size > UPDATE_MOST {
            too_large();
            return None;
        }
        let Argument::Fd(file) = request.args.swap_remove(0) else { return None };
        // A piece whose window is gone is dropped, and its file
        // closed, as is one nothing asked for.
        let what = self.described(shell, &request.sender_id)?;
        let display = DisplayHandle::from(handle.clone());
        let mut accessible = what.accessible();
        #[cfg(feature = "test-input")]
        accessible.keep(&file, size, last);
        if !last {
            match accessible.part(shell.reader.takes_parts()) {
                Piece::TooMany => too_large(),
                Piece::Passed => {
                    // The tree is wanted only of a window the reader
                    // knows.
                    let number = shell.reader.number_of(&what)?;
                    shell.reader.pass_part(number, &file, size);
                }
                Piece::Dropped => {}
            }
            return None;
        }
        let pieces = accessible.last()?;
        let number = shell.reader.number_of(&what)?;
        let (serial, stop) = accessible.passed(pieces);
        shell.reader.pass(number, &file, size, serial);
        if stop {
            let listens = shell.reader.listens_to(&what);
            accessible.want(&display, listens);
        }
        Some(())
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
            assert_eq!(accessible.passed(1), (serial, false));
        }
        assert_eq!(accessible.passed(1), (UNREAD_MOST, true));
        // Some are read: more wait still.
        assert!(!accessible.read(UNREAD_MOST - 1));
        assert_eq!(accessible.waiting.len(), 1);
        assert!(accessible.read(UNREAD_MOST));
        assert!(!accessible.stopped);
        // It is told so once.
        assert!(!accessible.read(UNREAD_MOST));
    }

    #[test]
    fn a_whole_tree_in_the_most_pieces_stops_no_program_but_more_pieces_waiting_do() {
        let mut accessible = listened_to();
        for _ in 1..PIECES_MOST {
            assert_eq!(accessible.part(true), Piece::Passed);
        }
        let pieces = accessible.last();
        assert_eq!(pieces, Some(PIECES_MOST));
        assert_eq!(accessible.passed(PIECES_MOST), (1, false));
        // One piece more, while those wait, is one too many.
        assert_eq!(accessible.last(), Some(1));
        assert_eq!(accessible.passed(1), (2, true));
        assert!(!accessible.read(1));
        assert!(accessible.read(2));
    }

    #[test]
    fn an_update_of_more_pieces_than_it_may_have_is_an_error() {
        let mut accessible = listened_to();
        for _ in 1..PIECES_MOST {
            assert_eq!(accessible.part(true), Piece::Passed);
        }
        assert_eq!(accessible.part(true), Piece::TooMany);
    }

    #[test]
    fn an_update_a_piece_of_which_was_dropped_is_dropped_whole() {
        // The reader takes no pieces.
        let mut accessible = listened_to();
        assert_eq!(accessible.part(false), Piece::Dropped);
        assert_eq!(accessible.part(true), Piece::Dropped);
        assert_eq!(accessible.last(), None);
        // The next update is another.
        assert_eq!(accessible.part(true), Piece::Passed);
        assert_eq!(accessible.last(), Some(2));
        // The reader goes while an update comes: of it, nothing more
        // is passed, even to a reader that comes before its end.
        let mut accessible = listened_to();
        assert_eq!(accessible.part(true), Piece::Passed);
        assert_eq!(accessible.listened(0), Some(0));
        assert_eq!(accessible.listened(wanted::TREE), Some(wanted::TREE));
        assert_eq!(accessible.part(true), Piece::Dropped);
        assert_eq!(accessible.last(), None);
    }

    #[test]
    fn an_answer_for_no_update_that_waits_counts_for_nothing() {
        let mut accessible = listened_to();
        accessible.passed(1);
        accessible.passed(3);
        // Of an update that was never passed.
        assert!(!accessible.read(7));
        assert_eq!(accessible.waiting, [1, 3]);
        assert!(!accessible.read(1));
        assert_eq!(accessible.waiting, [3]);
        // Of one that was answered already.
        assert!(!accessible.read(1));
        assert_eq!(accessible.waiting, [3]);
        assert!(!accessible.read(2));
        assert!(accessible.waiting.is_empty());
    }

    #[test]
    fn a_window_with_no_object_is_told_and_asked_nothing() {
        let accessible = Accessible::default();
        assert!(!accessible.tree_wanted());
        assert_eq!((accessible.told, accessible.speaks()), (None, None));
    }
}
