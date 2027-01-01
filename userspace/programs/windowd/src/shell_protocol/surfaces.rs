// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd's panels: the taskbar, the Super menu and whatever else of
//! the desktop's own lies on a screen (`dukovo_shell_surface_v1`, ADR
//! 1202).
//!
//! A panel is a wl_surface that desktopd gave the role of a shell
//! surface, on one screen and in one layer. What desktopd sets of it is
//! pending until the surface's next commit. After the first, the panel is
//! told its size, and from the first commit with a buffer it shows and
//! reserves what it asked to ([`place`]).
//!
//! **The layers.** `background` is under every window and `panel` over
//! them, `top` is over the window that fills the screen too, and what is
//! windowd's own, a card or a prompt, is over all of them
//! ([`crate::scene`]). Within a layer a panel made later is in front.
//!
//! **The parts.** [`keyboard`] has which panel the keys go to and when
//! one is told that the person is done with it, [`shown`] what a frame
//! and the pointer meet of a panel, [`glass`] what shows blurred behind
//! one, [`hiding`] how one slides away and back, [`left_out`] what of one no
//! picture has, [`pictures`] the small
//! pictures of windows in one, and [`spoken`] what the screen reader is told
//! of one.
//!
//! **When desktopd ends,** its panels are gone, and what they reserved
//! stays reserved until the next one has a panel on that screen: the
//! windows do not move twice for a desktopd that is started again. Where
//! the person wants none any more ([`Surfaces::ends`]) nothing stays.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_popup::XdgPopup;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{IsAlive, Logical, Rectangle, Size};
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, give_role, with_states};
use smithay::wayland::shell::xdg::{XdgPopupSurfaceData, XdgShellHandler};
use sysapi::time::monotonic_ns;
use window_protocols::shell::{
    BLUR_WHOLE, Backdrop, DESTROY, Keyboard, LENGTH_MOST, Layer, NAME_MOST, manager, surface,
};

use super::{Fault, send, text_of};
use crate::access::PanelSays;
use crate::copies::Copies;
use crate::frame_clock::Clock;
use crate::shell::Shell;
use crate::windows::{self, work::Reserved};
use place::{Edges, Wanted};

pub mod glass;
pub mod hiding;
pub mod keyboard;
pub mod left_out;
pub mod pictures;
pub mod place;
pub mod shown;
pub mod spoken;

/// The role of a panel's wl_surface.
pub const ROLE: &str = "dukovo_shell_surface_v1";

/// How many panels there are at the most: a taskbar, a menu and a few
/// more on each of as many screens as a machine has outputs for, and far
/// fewer than would slow a frame.
const MOST: usize = 64;

/// A panel.
#[derive(Debug)]
pub struct Panel {
    /// desktopd's object for it.
    object: ObjectId,
    /// Its own surface.
    surface: WlSurface,
    /// The screen it is on.
    screen: Output,
    layer: Layer,
    /// What it is called in the log, and to the screen reader.
    name: String,
    /// What desktopd set of it, until and since the last commit.
    pending: Wanted,
    now: Wanted,
    /// Whether it was committed: it is told a size only then.
    committed: bool,
    /// Whether it has a buffer: it shows.
    mapped: bool,
    /// Where it lies, once it was committed.
    place: Rectangle<i32, Logical>,
    /// The size it was last told, and the serial of that event: those of
    /// a panel are counted from 1.
    told: Option<Size<i32, Logical>>,
    serial: u32,
    /// The serial of the last one that it acknowledged, or 0: it may have
    /// a buffer from the first on.
    acked: u32,
    /// How it lay before it went to another edge, until it is drawn for
    /// the new one.
    turns: Option<Turns>,
    /// Whether desktopd ever asked when to draw it.
    animates: bool,
    /// Whether nobody can see it, and whether desktopd was told so.
    unseen: bool,
    suspended: bool,
    /// Whether it was told that the person is done with it.
    dismissed: bool,
    /// Whether it had the keyboard for a switch between the windows.
    switches: bool,
    /// Its frame clock.
    pub clock: Clock,
    /// The blurred picture behind it.
    glass: glass::Glass,
    /// How far it has slid off its edge.
    hiding: hiding::Hiding,
    /// The small pictures of windows in it.
    pictures: pictures::Pictures,
    /// The parts of it that pictures leave out.
    left_out: left_out::LeftOut,
    /// What desktopd says it holds.
    says: PanelSays,
}

/// How a panel lay that goes to another edge. As large as it was there it
/// would lie across the screen at the new one, so it stays where it is.
#[derive(Clone, Copy, Debug)]
struct Turns {
    was: Wanted,
    place: Rectangle<i32, Logical>,
    /// The serial of the size it was told for the new edge, once it was.
    told: Option<u32>,
}

/// The panels.
#[derive(Debug, Default)]
pub struct Surfaces {
    /// The panels, in the order they were made.
    panels: Vec<Panel>,
    /// What the panels of a desktopd that ended reserved, by the screen's
    /// name.
    left: BTreeMap<String, Reserved>,
    /// Which panel has the keyboard.
    keys: keyboard::Keys,
    /// Who can see the panels.
    seen: shown::Seen,
    /// Whether no desktopd is to follow the one there is.
    last: bool,
    /// Whether something changed that decides where the panels lie.
    changed: bool,
    /// The small pictures of windows and desktops that show in the panels,
    /// and in windowd's own boxes.
    pub copies: Copies,
}

/// What desktopd asked for with `get_shell_surface`.
pub struct Asked<'a> {
    /// The wl_surface.
    pub surface: ObjectId,
    /// The screen, if it is there still.
    pub output: Option<Output>,
    /// The layer's number.
    pub layer: u32,
    /// What the surface is called in the log.
    pub name: &'a CString,
}

/// Whether `surface` has a buffer, or is to have one with its next
/// commit.
fn has_buffer(surface: &WlSurface) -> bool {
    let attached = with_states(surface, |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        matches!(attributes.pending().buffer, Some(BufferAssignment::NewBuffer(_)))
    });
    attached || shows_buffer(surface)
}

/// Whether `surface` was committed with a buffer.
pub fn shows_buffer(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

/// Makes the panel `asked` for, whose object is `object`.
///
/// # Errors
///
/// What desktopd did wrong, for its manager.
pub fn get(
    shell: &mut Shell,
    handle: &Handle,
    object: ObjectId,
    asked: Asked<'_>,
) -> Result<Arc<dyn ObjectData<Shell>>, Fault> {
    let layer =
        Layer::of(asked.layer).ok_or(Fault(manager::BAD_LAYER, c"there is no such layer"))?;
    let name = text_of(asked.name, NAME_MOST)?.to_owned();
    let role = Fault(manager::ROLE, c"the surface has another role, a shell surface or a buffer");
    let display = DisplayHandle::from(handle.clone());
    let surface = WlSurface::from_id(&display, asked.surface).map_err(|_| role)?;
    let surfaces = &mut shell.desktopd.surfaces;
    if surfaces.of(&surface).is_some() || has_buffer(&surface) || give_role(&surface, ROLE).is_err()
    {
        return Err(role);
    }
    let data = Arc::new(Object { surface: surface.clone() });
    // A screen that is gone already has none, and neither does a desktop
    // that has as many as there may be.
    let Some(screen) = asked.output.filter(|_| surfaces.panels.len() < MOST) else {
        send(&display, &object, surface::CLOSED, []);
        return Ok(data);
    };
    windows::tell(&surface, &screen);
    surfaces.last = false;
    surfaces.panels.push(Panel {
        object,
        surface,
        screen,
        layer,
        name,
        pending: Wanted::default(),
        now: Wanted::default(),
        committed: false,
        mapped: false,
        place: Rectangle::default(),
        told: None,
        serial: 0,
        acked: 0,
        turns: None,
        animates: false,
        unseen: false,
        suspended: false,
        dismissed: false,
        clock: Clock::default(),
        glass: glass::Glass::default(),
        switches: false,
        hiding: hiding::Hiding::default(),
        pictures: pictures::Pictures::default(),
        left_out: left_out::LeftOut::default(),
        says: PanelSays::default(),
    });
    Ok(data)
}

impl Panel {
    /// The screen it is on.
    pub fn screen(&self) -> &Output {
        &self.screen
    }

    /// Whether it shows and can have the keyboard.
    fn takes_keys(&self) -> bool {
        self.mapped && self.now.keyboard == Keyboard::OnDemand
    }

    /// Lies at `place` from now on, and is told so if that is another
    /// size than it was told.
    fn lie(&mut self, display: &DisplayHandle, place: Rectangle<i32, Logical>) {
        self.place = place;
        if self.told == Some(place.size) {
            // It is as large at another edge as it was.
            self.turns = self.turns.filter(|turns| turns.told.is_some());
            return;
        }
        self.told = Some(place.size);
        self.serial = self.serial.saturating_add(1);
        // A place is a point wide and high at the least.
        let (width, height) = (place.size.w.unsigned_abs(), place.size.h.unsigned_abs());
        let args = [self.serial, width, height].map(Argument::Uint);
        send(display, &self.object, surface::CONFIGURE, args);
        if let Some(turns) = &mut self.turns {
            turns.told = Some(self.serial);
        }
    }

    /// Whether it keeps something of its screen: it reserves and shows.
    fn keeps(&self) -> bool {
        self.mapped && self.now.reserves().is_some()
    }
}

impl Surfaces {
    /// The panel whose own surface is `surface`.
    pub fn of(&self, surface: &WlSurface) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.surface == *surface)
    }

    /// As [`Surfaces::of`], to change it.
    pub fn of_mut(&mut self, surface: &WlSurface) -> Option<&mut Panel> {
        self.panels.iter_mut().find(|panel| panel.surface == *surface)
    }

    /// Every panel, in the order they were made.
    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Panel> {
        self.panels.iter_mut()
    }

    /// The person wants no desktopd: what the last one reserved, or
    /// reserves as it ends, is the windows'.
    pub fn ends(&mut self) {
        self.last = true;
        self.left.clear();
        self.changed = true;
    }

    /// Whether desktopd has a panel on `screen` that does for a taskbar:
    /// one that reserves rows or columns, or is in the layer `panel`.
    pub fn furnishes(&self, screen: &Output) -> bool {
        let does = |panel: &Panel| {
            panel.screen == *screen
                && panel.mapped
                && (panel.keeps() || panel.layer == Layer::Panel)
        };
        self.panels.iter().any(does)
    }

    /// Lays the panels of `screen`, whose area is `area`: those that
    /// reserve in the order they were made, each in what the ones before
    /// it leave, and the others in what is left of the screen then.
    /// Returns what is reserved.
    fn lay(
        &mut self,
        display: &DisplayHandle,
        screen: &Output,
        area: Rectangle<i32, Logical>,
    ) -> Reserved {
        let name = screen.name();
        if self.furnishes(screen) {
            self.left.remove(&name);
        }
        let mut reserved = Reserved::default();
        let on = |panel: &&mut Panel| panel.screen == *screen && panel.committed;
        for panel in self.panels.iter_mut().filter(on) {
            let Some(keeps) = panel.now.reserves() else { continue };
            panel.lie(display, panel.now.place_in(reserved.within(area)));
            if panel.mapped {
                reserved = place::reserve(reserved, keeps, area);
            }
        }
        let reserved = self.left.get(&name).copied().unwrap_or(reserved);
        let work = reserved.within(area);
        for panel in self.panels.iter_mut().filter(on) {
            if panel.now.reserves().is_none() {
                panel.lie(display, panel.now.place_in(work));
            }
        }
        reserved
    }
}

impl super::Desktopd {
    /// Whether desktopd shows on every one of `screens` what a desktop
    /// is: a taskbar, or a panel that does for one, and a picture behind
    /// the windows.
    pub fn ready<'a>(&self, mut screens: impl Iterator<Item = &'a Output>) -> bool {
        let furnished = |screen: &Output| {
            self.surfaces.furnishes(screen) && self.wallpapers.has_one(&screen.name())
        };
        self.is_there() && screens.all(furnished)
    }
}

impl Shell {
    /// The surface `surface` was committed, which may be a panel's own or
    /// one under a panel's.
    pub fn panel_committed(&mut self, surface: &WlSurface) {
        let root = crate::shell::root_of(surface);
        let Some(panel) = self.desktopd.surfaces.of_mut(&root) else { return };
        // A surface under the panel's that is new is told too.
        windows::tell(&root, &panel.screen);
        if !panel.animates && shown::asks_for_frames(&root) {
            panel.animates = true;
            // It is told if nobody sees it already.
            self.settle_unseen_panels();
        }
        if root != *surface {
            return;
        }
        let Some(panel) = self.desktopd.surfaces.of_mut(&root) else { return };
        if !panel.pending.has_a_size() {
            let fault = Fault(
                surface::BAD_SIZE,
                c"a length of 0 needs both of the edges it reaches between",
            );
            return self.panel_fault(&root, fault);
        }
        let mapped = shows_buffer(&root);
        if mapped && panel.acked == 0 {
            let fault =
                Fault(surface::UNCONFIGURED, c"a buffer came before a configure was acknowledged");
            return self.panel_fault(&root, fault);
        }
        let before = (panel.now, panel.mapped, panel.committed);
        (panel.now, panel.mapped, panel.committed) = (panel.pending, mapped, true);
        panel.pictures.committed();
        panel.left_out.committed();
        if mapped && !before.1 {
            panel.dismissed = false;
        }
        let drawn = |turns: &Turns| turns.told.is_some_and(|told| told <= panel.acked);
        panel.turns = panel.turns.filter(|turns| mapped && !drawn(turns));
        if mapped && before.1 && before.0.edges != panel.now.edges {
            let (was, place) = (before.0, panel.place);
            panel.turns.get_or_insert(Turns { was, place, told: None });
        }
        self.desktopd.surfaces.changed |= before != (panel.now, panel.mapped, true);
        if mapped != before.1 {
            self.settle_unseen_panels();
        }
        self.settle_panel_keys(&root);
    }

    /// desktopd did `fault` with the panel of `surface`.
    fn panel_fault(&self, surface: &WlSurface, fault: Fault) {
        if let Some(panel) = self.desktopd.surfaces.of(surface) {
            fault.post(&self.desktopd.display.backend_handle(), panel.object.clone());
        }
    }

    /// Takes the panel of `surface` off: it shows, reserves and has the
    /// keyboard no more.
    fn take_off(&mut self, surface: &WlSurface) {
        let surfaces = &mut self.desktopd.surfaces;
        surfaces.panels.retain(|panel| panel.surface != *surface);
        surfaces.changed = true;
        self.changed.windows = true;
        self.keys_from(surface);
    }

    /// The screens are others: a panel whose screen went is told so and
    /// is gone, and the rest lie on the screens as they are.
    pub fn panels_follow_screens(&mut self) {
        let screens: Vec<Output> = self.windows.space.outputs().cloned().collect();
        let gone: Vec<(ObjectId, WlSurface)> = self
            .desktopd
            .surfaces
            .panels
            .iter()
            .filter(|panel| !screens.contains(&panel.screen))
            .map(|panel| (panel.object.clone(), panel.surface.clone()))
            .collect();
        for (object, surface) in gone {
            send(&self.desktopd.display, &object, surface::CLOSED, []);
            self.take_off(&surface);
        }
        let names: Vec<String> = screens.iter().map(Output::name).collect();
        self.desktopd.wallpapers.screens_are(&names, monotonic_ns());
        self.desktopd.surfaces.left.retain(|name, _| names.contains(name));
        self.windows.keep_reserved(&names);
        for panel in &self.desktopd.surfaces.panels {
            windows::tell(&panel.surface, &panel.screen);
        }
        self.desktopd.surfaces.changed = true;
        self.settle_panels();
    }

    /// Lays the panels anew if something changed that decides where they
    /// lie, and has the windows keep to what they leave. Returns whether
    /// what is left of a screen changed.
    pub fn settle_panels(&mut self) -> bool {
        if !core::mem::take(&mut self.desktopd.surfaces.changed) {
            return false;
        }
        let screens: Vec<Output> = self.windows.space.outputs().cloned().collect();
        let display = self.desktopd.display.clone();
        let mut left = false;
        for screen in &screens {
            let Some(area) = self.windows.space.output_geometry(screen) else { continue };
            let reserved = self.desktopd.surfaces.lay(&display, screen, area);
            left |= self.windows.reserve(&screen.name(), reserved);
        }
        self.changed.windows = true;
        left
    }

    /// Lets go of the panels whose surface is gone, and of the pictures of
    /// windows that are.
    pub fn refresh_panels(&mut self) {
        let dead = |panel: &&Panel| !panel.surface.alive();
        let gone: Vec<WlSurface> = self
            .desktopd
            .surfaces
            .panels
            .iter()
            .filter(dead)
            .map(|panel| panel.surface.clone())
            .collect();
        for surface in gone {
            self.take_off(&surface);
        }
        self.desktopd.surfaces.refresh_pictures(&self.windows);
    }
}

/// desktopd's object for the panel whose surface is `surface`, or for
/// none: the panel's screen went.
#[derive(Debug)]
struct Object {
    surface: WlSurface,
}

/// Has `wanted` be as the request `opcode` with `args` says.
fn set(
    wanted: &mut Wanted,
    opcode: u16,
    args: &[Argument<ObjectId, OwnedFd>],
) -> Result<(), Fault> {
    let bad = Fault(surface::BAD_VALUE, c"the argument is not one of its enum's");
    match (opcode, args) {
        (surface::SET_SIZE, &[Argument::Uint(width), Argument::Uint(height)]) => {
            if width.max(height) > LENGTH_MOST {
                return Err(Fault(surface::BAD_SIZE, c"a length is more than 16384"));
            }
            wanted.size = (width, height);
        }
        (surface::SET_ANCHOR, &[Argument::Uint(edges)]) => {
            wanted.edges = Edges::of(edges).ok_or(bad)?;
        }
        (
            surface::SET_MARGIN,
            &[Argument::Int(top), Argument::Int(right), Argument::Int(bottom), Argument::Int(left)],
        ) => wanted.margin = [top, right, bottom, left],
        (surface::SET_RESERVE, &[Argument::Uint(length)]) => wanted.reserve = length,
        (surface::SET_KEYBOARD, &[Argument::Uint(keyboard)]) => {
            wanted.keyboard = Keyboard::of(keyboard).ok_or(bad)?;
        }
        (surface::SET_BACKDROP, &[Argument::Uint(backdrop)]) => {
            wanted.backdrop = Backdrop::of(backdrop).ok_or(bad)?;
        }
        (surface::SET_DISMISS, &[Argument::Uint(dismiss)]) => wanted.dismiss = dismiss != 0,
        (surface::SET_BLUR, &[Argument::Uint(blur)]) => {
            wanted.blur = (blur <= BLUR_WHOLE).then_some(blur).ok_or(bad)?;
        }
        (surface::SET_AUTO_HIDE, &[Argument::Uint(hide)]) => wanted.hides = hide != 0,
        _ => {}
    }
    Ok(())
}

impl Object {
    /// Does the request `opcode` with `args`.
    fn asked(
        &self,
        handle: &Handle,
        shell: &mut Shell,
        opcode: u16,
        args: &[Argument<ObjectId, OwnedFd>],
    ) -> Result<(), Fault> {
        match (opcode, args) {
            // desktopd takes it away itself: what it reserved is free.
            (DESTROY, _) => shell.take_off(&self.surface),
            (surface::TAKE_KEYBOARD, &[Argument::Uint(serial)]) => {
                shell.take_keyboard(&self.surface, serial);
            }
            (surface::LEAVE_KEYBOARD, []) => shell.keys_from(&self.surface),
            (surface::GET_POPUP, [Argument::Object(popup)]) => {
                return self.adopt(handle, shell, popup);
            }
            (surface::ACK_CONFIGURE, &[Argument::Uint(serial)]) => {
                let Some(panel) = shell.desktopd.surfaces.of_mut(&self.surface) else {
                    return Ok(());
                };
                if serial == 0 || serial > panel.serial {
                    let never = c"no configure event had the serial that is acknowledged";
                    return Err(Fault(surface::BAD_SERIAL, never));
                }
                panel.acked = panel.acked.max(serial);
            }
            (surface::CLEAR_PICTURES | surface::ADD_PICTURE | surface::ADD_DESKTOP_PICTURE, _) => {
                shell.set_pictures(&self.surface, opcode, args);
            }
            (surface::CLEAR_LEFT_OUT | surface::LEAVE_OUT, _) => {
                let mut gone = left_out::LeftOut::default();
                let panel = shell.desktopd.surfaces.of_mut(&self.surface);
                return panel.map_or(&mut gone, |panel| &mut panel.left_out).set(opcode, args);
            }
            _ => {
                // The arguments are held to the protocol for a panel that
                // is gone too.
                let mut gone = Wanted::default();
                let panel = shell.desktopd.surfaces.of_mut(&self.surface);
                let wanted = panel.map_or(&mut gone, |panel| &mut panel.pending);
                return set(wanted, opcode, args);
            }
        }
        Ok(())
    }

    /// The popup whose object is `popup` is one of the panel's.
    fn adopt(&self, handle: &Handle, shell: &mut Shell, popup: &ObjectId) -> Result<(), Fault> {
        let display = DisplayHandle::from(handle.clone());
        let Ok(popup) = XdgPopup::from_id(&display, popup.clone()) else { return Ok(()) };
        // One that was destroyed meanwhile has no surface.
        let Some(popup) = shell.xdg_shell_state().get_popup(&popup) else { return Ok(()) };
        if popup.get_parent_surface().is_some() || popup.is_initial_configure_sent() {
            return Err(Fault(surface::BAD_POPUP, c"the popup has a parent or has been committed"));
        }
        with_states(popup.wl_surface(), |states| {
            let role = states.data_map.get::<XdgPopupSurfaceData>();
            if let Some(mut role) = role.and_then(|role| role.lock().ok()) {
                role.parent = Some(self.surface.clone());
            }
        });
        Ok(())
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
        if let Err(fault) = self.asked(handle, shell, request.opcode, &request.args) {
            fault.post(handle, request.sender_id);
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
        // A panel that was not destroyed by its own request goes with
        // desktopd's connection. A surface may have become another panel
        // since, whose object is not this one.
        let surfaces = &mut shell.desktopd.surfaces;
        let Some(panel) = surfaces.of(&self.surface).filter(|panel| panel.object == object) else {
            return;
        };
        if panel.keeps() && !surfaces.last {
            let name = panel.screen.name();
            let reserved = shell.windows.reserved_on(&name);
            surfaces.left.entry(name).or_insert(reserved);
        }
        shell.take_off(&self.surface);
    }
}
