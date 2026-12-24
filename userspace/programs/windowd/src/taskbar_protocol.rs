// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program says its button on the taskbar shows
//! (`dukovo_taskbar_v1`): the progress of something in a window, a count
//! for the program, and that a window asks for the person.
//!
//! The global is offered to every program. What is said is kept with the
//! window, or for the count with the program while it has a window, and
//! desktopd is told of a change with the rest of the window
//! ([`crate::shell_protocol::windows`]), once for each frame at the most:
//! a program that says it thousands of times a second costs a comparison
//! each time.

use std::cell::Cell;
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::ToplevelSurface;
use window_protocols::shell::{Progress, WHOLE};
use window_protocols::taskbar::{TASKBAR, numbers};

use crate::shell::Shell;

/// What one window's button shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnButton {
    /// What its program says of something in it, and how much of 1000 is
    /// done.
    pub progress: (Progress, u32),
    /// Whether it asks for the person, until it has the keyboard.
    pub attention: bool,
}

/// What `window`'s button shows.
pub fn of(window: &Window) -> OnButton {
    window.user_data().get::<Cell<OnButton>>().map_or_else(OnButton::default, Cell::get)
}

/// Has `window`'s button show what `change` makes of it. Returns whether
/// that is something else than before.
fn set(window: &Window, change: impl FnOnce(&mut OnButton)) -> bool {
    let kept = window.user_data().get_or_insert(Cell::<OnButton>::default);
    let (before, mut now) = (kept.get(), kept.get());
    change(&mut now);
    kept.set(now);
    before != now
}

/// `window` has the keyboard: it asks for nothing any more.
pub fn seen(window: &Window) {
    set(window, |shows| shows.attention = false);
}

/// The counts on the buttons of the programs that have one.
#[derive(Debug, Default)]
pub struct Badges(HashMap<ClientId, u32>);

fn client_of(window: &Window) -> Option<ClientId> {
    window.wl_surface()?.client().map(|client| client.id())
}

impl Badges {
    /// The count of the program of `window`, 0 for none.
    pub fn of(&self, window: &Window) -> u32 {
        client_of(window).and_then(|client| self.0.get(&client)).copied().unwrap_or(0)
    }
}

/// The toplevel `gone` is destroyed: a program whose last window it was
/// has no count any more.
pub fn window_gone(shell: &mut Shell, gone: &ToplevelSurface) {
    if shell.badges.0.is_empty() {
        return;
    }
    let others = shell.toplevels();
    let others = others.iter().filter(|toplevel| *toplevel != gone);
    let has: Vec<ClientId> = others
        .filter_map(|toplevel| toplevel.wl_surface().client().map(|client| client.id()))
        .collect();
    shell.badges.0.retain(|client, _| has.contains(client));
}

/// The global, and each program's bound object: both keep nothing.
#[derive(Debug)]
struct Global;

/// Offers the taskbar's global on `display`. It stays for as long as the
/// display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&TASKBAR, TASKBAR.version, Arc::new(Global))
}

impl GlobalHandler<Shell> for Global {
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

impl ObjectData<Shell> for Global {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let display = DisplayHandle::from(handle.clone());
        let window = |shell: &Shell, id: &ObjectId| {
            let toplevel = XdgToplevel::from_id(&display, id.clone()).ok()?;
            shell.window_of_toplevel(&toplevel)
        };
        let changed = match (request.opcode, &request.args[..]) {
            (
                numbers::SET_PROGRESS,
                [Argument::Object(toplevel), Argument::Uint(kind), Argument::Uint(done)],
            ) => {
                let Some(kind) = Progress::of(*kind) else {
                    let said = c"a kind of progress that is not named".to_owned();
                    handle.post_error(request.sender_id, numbers::INVALID_PROGRESS, said);
                    return None;
                };
                let done = if kind == Progress::None { 0 } else { (*done).min(WHOLE) };
                window(shell, toplevel)
                    .is_some_and(|window| set(&window, |shows| shows.progress = (kind, done)))
            }
            (numbers::SET_BADGE, &[Argument::Uint(count)]) => badge(shell, client, count),
            (numbers::REQUEST_ATTENTION, [Argument::Object(toplevel)]) => window(shell, toplevel)
                .filter(|window| shell.active() != Some(window))
                .is_some_and(|window| set(&window, |shows| shows.attention = true)),
            // `destroy` leaves what was said.
            _ => false,
        };
        shell.changed.windows |= changed;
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

/// Puts `count` on the button of the program `client`, if it has a window.
/// Returns whether that changed something. A program may say the count it has
/// as often as it likes: that is seen before its windows are looked for.
fn badge(shell: &mut Shell, client: ClientId, count: u32) -> bool {
    if shell.badges.0.get(&client).copied().unwrap_or(0) == count {
        return false;
    }
    let has_window = shell
        .toplevels()
        .iter()
        .any(|toplevel| toplevel.wl_surface().client().is_some_and(|its| its.id() == client));
    if !has_window {
        return false;
    }
    match count {
        0 => shell.badges.0.remove(&client),
        count => shell.badges.0.insert(client, count),
    };
    true
}
