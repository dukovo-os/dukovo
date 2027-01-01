// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What programs say and ask of their windows as tabs
//! (`dukovo_tabs_v1`, ADR 1357).
//!
//! A program says of a window which of its others that goes together with,
//! and asks for what its Window menu offers. None of it is trusted: the group
//! a window is in ([`Key`]) is made up of the connection the window is of and
//! of its app as windowd knows it, and only then of the name the program
//! gave. A request names no window but those of the program's own
//! connection, which the protocol's table holds it to.
//!
//! The requests that change what shows are kept until the desktop's next
//! settle ([`Shell::settle_tabs`](crate::shell::Shell::settle_tabs)), and
//! each takes the place of the one before: a program that asks in a loop is
//! done once for what it asks a thousand times.
//!
//! The protocol is spoken from the tables of `window-protocols`, as the title
//! bar's is ([`crate::titlebar`]).

use std::borrow::Cow;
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
use smithay::reexports::wayland_server::{DisplayHandle, Resource, Weak};
use smithay::wayland::seat::WaylandFocus;
use window_protocols::tabs::{MANAGER, Mode, NAME_MOST, manager, object};

use crate::shell::{Shell, app_of};

/// Whether windows whose program leaves it to the person open as tabs. The
/// person has no setting for it.
const AUTOMATIC: bool = false;

/// What a program asks to have done with a window that shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The frame turns so many tabs on, or back for less than none.
    Turn(i32),
    /// The window has a frame of its own.
    MoveOut,
    /// Every window it goes with is a tab of its frame.
    MergeAll,
}

/// Which windows go together: those whose keys are the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    program: ClientId,
    app: String,
    name: String,
    private: bool,
}

/// One window as a tab, as its program says it.
#[derive(Debug, Default)]
struct Tab {
    /// The program's object for the window, while it has one.
    object: Option<ObjectId>,
    mode: Mode,
    /// Whether the bar shows while there is one tab too, and whether it has
    /// a button for a new one.
    always: bool,
    makes_tabs: bool,
    /// The group's name.
    name: String,
    /// The window it is to be a tab beside.
    beside: Option<Weak<WlSurface>>,
    asked: Option<Ask>,
    /// What the object was last told: until it is, the window is alone.
    told: Option<[u32; 3]>,
}

impl Tab {
    /// What the program says of `window`.
    ///
    /// # Panics
    ///
    /// If it is taken while it is held already: every use here is over
    /// before the next begins.
    fn of(window: &Window) -> RefMut<'_, Tab> {
        window.user_data().get_or_insert(RefCell::<Tab>::default).borrow_mut()
    }
}

/// The group that `window`, which is private or not, tabs in: none for a
/// window whose program has it be alone.
pub fn key_of(window: &Window, private: bool) -> Option<Key> {
    let tab = Tab::of(window);
    if tab.mode == Mode::Never {
        return None;
    }
    let program = window.wl_surface()?.client()?.id();
    Some(Key { program, app: app_of(window.toplevel()?), name: tab.name.clone(), private })
}

/// Whether `window` opens as a tab though its program names no other window.
pub fn opens_as_tab(window: &Window) -> bool {
    match Tab::of(window).mode {
        Mode::Never => false,
        Mode::Automatic => AUTOMATIC,
        Mode::Preferred => true,
    }
}

/// Whether the frame of `window` has a bar of tabs while it has one tab too.
pub fn always(window: &Window) -> bool {
    let tab = Tab::of(window);
    tab.always && tab.mode != Mode::Never
}

/// Whether the bar has a button for a new tab.
pub fn makes_tabs(window: &Window) -> bool {
    Tab::of(window).makes_tabs
}

/// Whether the program of `window` hears of its tabs.
pub fn hears(window: &Window) -> bool {
    Tab::of(window).object.is_some()
}

/// The surface of the window `window` is to be a tab beside, while that is
/// there.
pub fn beside(window: &Window) -> Option<WlSurface> {
    Tab::of(window).beside.as_ref()?.upgrade().ok()
}

/// `window` is to be beside no other any more: it is there, or cannot be.
pub fn is_beside(window: &Window) {
    Tab::of(window).beside = None;
}

/// Takes what the program of `window` asked for since it was last taken.
pub fn take_ask(window: &Window) -> Option<Ask> {
    Tab::of(window).asked.take()
}

/// Asks the program of `window` for a new tab beside it.
pub fn ask_new_tab(display: &DisplayHandle, window: &Window) {
    if let Some(object) = &Tab::of(window).object {
        send(display, object, object::NEW_TAB, &[]);
    }
}

/// Tells the program of `window` where that is among its tabs, how many there
/// are and how many other windows go with it, if one is another than it was
/// told.
pub fn tell(display: &DisplayHandle, window: &Window, now: [u32; 3]) {
    let mut tab = Tab::of(window);
    if tab.told.unwrap_or([0, 1, 0]) != now
        && let Some(object) = &tab.object
    {
        send(display, object, object::TABS, &now);
        tab.told = Some(now);
    }
}

/// Sends the event `opcode` with `args` from `object`.
fn send(display: &DisplayHandle, object: &ObjectId, opcode: u16, args: &[u32]) {
    let args = args.iter().copied().map(Argument::Uint).collect();
    let event = Message { sender_id: object.clone(), opcode, args };
    // An object whose program is gone hears nothing.
    let _ = display.backend_handle().send_event(event);
}

/// The global, and each program's bound manager: a manager keeps nothing.
#[derive(Debug)]
struct Manager;

/// A program's object for the window whose own surface is `surface`, or for
/// none: the window was gone when it was made.
#[derive(Debug)]
struct Object {
    surface: Option<WlSurface>,
}

impl Object {
    /// The window `object`, which this is the data of, is the object of. A
    /// surface may have become another window's since it was made; the object
    /// then does nothing more.
    fn window(&self, shell: &Shell, object: &ObjectId) -> Option<Window> {
        let window = shell.window_with(self.surface.as_ref()?)?;
        let its = Tab::of(&window).object.as_ref() == Some(object);
        its.then_some(window)
    }
}

/// Offers the tabs' manager on `display`. The global stays for as long as the
/// display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&MANAGER, MANAGER.version, Arc::new(Manager))
}

/// The window of the toplevel `id`, drawn or not yet.
fn window_of(handle: &Handle, shell: &Shell, id: &ObjectId) -> Option<Window> {
    let toplevel = XdgToplevel::from_id(&DisplayHandle::from(handle.clone()), id.clone()).ok()?;
    shell.window_of_toplevel(&toplevel)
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
        let [Argument::NewId(made), Argument::Object(toplevel)] = &request.args[..] else {
            return None;
        };
        debug_assert_eq!(request.opcode, manager::GET_TABS);
        let Some(window) = window_of(handle, shell, toplevel) else {
            return Some(Arc::new(Object { surface: None }));
        };
        let had = Tab::of(&window).object.is_some();
        if had {
            let said = c"the toplevel has a tabs object already".to_owned();
            handle.post_error(request.sender_id, manager::ALREADY_EXISTS, said);
            return None;
        }
        *Tab::of(&window) = Tab { object: Some(made.clone()), ..Tab::default() };
        shell.changed.windows = true;
        Some(Arc::new(Object { surface: window.wl_surface().map(Cow::into_owned) }))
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

/// What a program names with `set_group`, or none for what this version of
/// the protocol does not know.
fn group_of(mode: u32, flags: u32, name: &[u8]) -> Option<(Mode, u32, String)> {
    let known = flags & !(object::ALWAYS | object::MAKES_TABS) == 0 && name.len() <= NAME_MOST;
    Some((Mode::of(mode).filter(|_| known)?, flags, String::from_utf8_lossy(name).into_owned()))
}

impl ObjectData<Shell> for Object {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy` has no arguments, and is told of in `destroyed`.
        if request.opcode == object::DESTROY {
            return None;
        }
        let window = self.window(shell, &request.sender_id)?;
        let asked = match (request.opcode, &request.args[..]) {
            (object::SET_GROUP, [Argument::Uint(mode), Argument::Uint(flags), name]) => {
                let Argument::Str(Some(name)) = name else { return None };
                let Some((mode, flags, name)) = group_of(*mode, *flags, name.as_bytes()) else {
                    let said = c"a mode, a flag or a length that is not named".to_owned();
                    handle.post_error(request.sender_id, object::INVALID_GROUP, said);
                    return None;
                };
                {
                    let mut tab = Tab::of(&window);
                    (tab.mode, tab.name) = (mode, name);
                    tab.always = flags & object::ALWAYS != 0;
                    tab.makes_tabs = flags & object::MAKES_TABS != 0;
                }
                shell.settle_bar(&window);
                None
            }
            (object::OPEN_BESIDE, [Argument::Object(sibling)]) => {
                let sibling = window_of(handle, shell, sibling).filter(|its| *its != window);
                let surface = sibling.as_ref().and_then(WaylandFocus::wl_surface);
                Tab::of(&window).beside = surface.map(|surface| surface.downgrade());
                None
            }
            (object::SHOW_NEXT, []) => Some(Ask::Turn(1)),
            (object::SHOW_PREVIOUS, []) => Some(Ask::Turn(-1)),
            (object::MOVE_OUT, []) => Some(Ask::MoveOut),
            (object::MERGE_ALL, []) => Some(Ask::MergeAll),
            _ => None,
        };
        if let Some(asked) = asked {
            let mut tab = Tab::of(&window);
            tab.asked = Some(match (tab.asked, asked) {
                (Some(Ask::Turn(before)), Ask::Turn(by)) => Ask::Turn(before.saturating_add(by)),
                _ => asked,
            });
        }
        shell.changed.windows = true;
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
        // A window with no object is alone in its frame.
        *Tab::of(&window) = Tab::default();
        shell.settle_bar(&window);
        shell.changed.windows = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_protocol_does_not_name_is_no_group() {
        let named = group_of(2, object::ALWAYS, b"text").unwrap();
        assert_eq!(named, (Mode::Preferred, object::ALWAYS, "text".to_owned()));
        assert!(group_of(3, 0, b"").is_none());
        assert!(group_of(1, 4, b"").is_none());
        assert!(group_of(1, 0, &[b'a'; NAME_MOST]).is_some());
        assert!(group_of(1, 0, &[b'a'; NAME_MOST + 1]).is_none());
    }
}
