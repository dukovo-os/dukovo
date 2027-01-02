// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window on the window server: its xdg-shell objects, the scale it
//! is drawn at, and the frames it sends.
//!
//! A frame is drawn in pixels at the window's scale and shown at the
//! window's size in points: the viewport's destination says how large,
//! and the buffer has `round(points * scale)` pixels on each side, as
//! `wp_fractional_scale_v1` has it. A window server with no viewport
//! shows a buffer as large as it is, so the scale stays 1.
//!
//! A toplevel and a dialog have an `xdg_toplevel`, and a panel of the
//! desktop's an object of its own (`super::desk`); a popup has an
//! `xdg_popup` instead, which `super::popup` places, and no frame clock
//! or accessible object of its own: windowd times only the others, and the
//! popup's content is in its parent's tree.

use std::io;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_client::backend::{Backend, ObjectId};
use wayland_client::protocol::wl_surface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1;
use wayland_protocols::wp::viewporter::client::wp_viewport;
use wayland_protocols::xdg::dialog::v1::client::xdg_dialog_v1;
use wayland_protocols::xdg::shell::client::{xdg_popup, xdg_surface, xdg_toplevel};
use window_protocols::client::{
    self, Among, FrameClock, ShellSurface, Tabs, TabsTold, Taskbar, TitleBar, TitlePressed,
};
use window_protocols::shell::{Progress, WHOLE};
use window_protocols::tabs::{self, Mode};
use window_protocols::title_bar::{self, bar};

use super::Told;
use super::access::{Access, not_sent};
use super::foreign::{Exported, Over};
use super::present::{Acks, Configures, Surfaces, Turn, WaylandPresenter};
use crate::ledger::damaged_rows;
use crate::present::{Commit, PIXEL, Presenter};
use crate::{
    Area, Around, BarRoom, CursorShape, Event, Frame, FrameAct, FrameState, HintKind, Hints,
    Limits, NAME_MOST, OverFrame, PlatformError, Role, Size, TabAct, TabGroup, TabPlace, Tabbing,
    WindowId, WindowOptions, WindowState,
};

/// The scale of a window that was told none, as a number of 120ths:
/// `wp_fractional_scale_v1` tells the scale in them.
const UNSCALED: u32 = 120;

/// What the toplevel says of the window beside what its surface does.
type Wish = (Option<Size>, WindowState);

/// What the shell has a window be.
#[derive(Debug)]
pub(super) enum Shell {
    /// A window of its own, and its dialog object when it is a dialog
    /// the window server was told is modal.
    Toplevel(xdg_toplevel::XdgToplevel, Option<xdg_dialog_v1::XdgDialogV1>),
    /// A popup, the window it is placed against, and whether it took a
    /// grab.
    Popup {
        /// Its object.
        popup: xdg_popup::XdgPopup,
        /// Its parent.
        parent: WindowId,
        /// Whether it grabs.
        grab: bool,
        /// Whether it takes the pointer.
        takes: bool,
    },
    /// A panel of the desktop's, whose object the window has beside this.
    Panel,
}

/// A window.
#[derive(Debug)]
pub(super) struct Window {
    pub(super) surface: wl_surface::WlSurface,
    pub(super) role: Configures,
    pub(super) shell: Shell,
    panel: Option<ShellSurface>,
    viewport: Option<wp_viewport::WpViewport>,
    fraction: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
    /// What the window server said of the frames' timing and of hidden
    /// windows' shows: the count of what it heard when it was last
    /// asked, how many of its batches and of each hint were taken as
    /// events.
    pub(super) clock: Option<FrameClock>,
    pub(super) heard: u32,
    pub(super) timed: u32,
    pub(super) hints: (u32, u32),
    /// Its title bar object, which draws no part of the bar, where
    /// windowd keeps a window's hints and shape.
    pub(super) title_bar: Option<TitleBar>,
    /// Its tabs object, for a window that goes with others.
    pub(super) tabs: Option<Tabs>,
    /// Whether windowd last said it keeps the window above, and what was
    /// last taken of that.
    pub(super) above_said: Option<bool>,
    /// What windowd last said covers the window.
    covered: (i32, i32, i32, i32),
    above: bool,
    /// Its accessible object, where windowd asks what windows hold.
    pub(super) access: Option<Access>,
    /// Its name for other programs, once it was asked for.
    pub(super) exported: Option<Exported>,
    /// The window of another program that it is a dialog of.
    over: Option<Over>,
    /// Which configures are acknowledged, which the presenter shares.
    acks: Arc<Mutex<Acks>>,
    /// Whose turn it is to commit the surface, the presenter's or this
    /// thread's.
    pub(super) turn: Turn,
    /// What the toplevel or the popup said since the surface last
    /// configured.
    pub(super) wish: Wish,
    /// What the last event configured, once there was one.
    configured: Option<Wish>,
    /// The scale the window server prefers, in 120ths.
    scale_120: u32,
    /// What the pointer is while it is over the window.
    pub(super) cursor: CursorShape,
    /// Where a popup is against its parent, in points, as its last
    /// configure said.
    pub(super) place: Option<Area>,
    /// The room around a popup in its surface, which its shadow falls in.
    pub(super) around: Around,
}

impl Window {
    /// Pixels to a point.
    fn scale(&self) -> f64 {
        f64::from(self.scale_120) / f64::from(UNSCALED)
    }

    /// The panel it is, if it is one.
    pub(super) fn panel(&self) -> Option<&ShellSurface> {
        self.panel.as_ref()
    }

    /// Waits for the turn to commit its surface.
    pub(super) fn take_turn(&self) -> MutexGuard<'_, ()> {
        self.turn.take()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _turn = self.turn.take();
        // A connection that is gone ends every object with it, so a
        // request that finds it gone says nothing more.
        if let Some(clock) = self.clock.take() {
            let _ = clock.stop();
        }
        if let Some(access) = self.access.take() {
            access.stop();
        }
        if let Some(object) = self.title_bar.take() {
            let _ = object.give_back();
        }
        if let Some(tabs) = self.tabs.take() {
            let _ = tabs.destroy();
        }
        drop(self.exported.take());
        drop(self.over.take());
        if let Some(fraction) = self.fraction.take() {
            fraction.destroy();
        }
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        match &self.shell {
            Shell::Toplevel(toplevel, dialog) => {
                if let Some(dialog) = dialog {
                    dialog.destroy();
                }
                toplevel.destroy();
            }
            Shell::Popup { popup, .. } => popup.destroy(),
            Shell::Panel => drop(self.panel.take()),
        }
        if let Configures::Xdg(role) = &self.role {
            role.destroy();
        }
        self.surface.destroy();
    }
}

/// The number of points a side of `pixels` has at `scale`: the one
/// [`Size::pixels`] makes `pixels` of.
pub(super) fn points_of(pixels: u32, scale: f64) -> u32 {
    (f64::from(pixels) / scale).round() as u32
}

/// A side of a viewport's destination for a side of `pixels` at `scale`.
/// The protocol takes no destination below 1, which a 1-pixel frame at a
/// scale of 3 or more would round to.
pub(super) fn destination_side(pixels: u32, scale: f64) -> i32 {
    signed(points_of(pixels, scale)).max(1)
}

/// The color a frame is all of, as its pixel, if it is of one.
fn one_color(pixels: &[u32]) -> Option<u32> {
    let (first, rest) = pixels.split_first()?;
    rest.iter().all(|pixel| pixel == first).then_some(*first)
}

/// What the states of an `xdg_toplevel.configure` say.
fn state_of(states: &[u8]) -> WindowState {
    let mut state = WindowState::default();
    for chunk in states.as_chunks::<4>().0 {
        match xdg_toplevel::State::try_from(u32::from_ne_bytes(*chunk)) {
            Ok(xdg_toplevel::State::Activated) => state.active = true,
            Ok(xdg_toplevel::State::Maximized) => state.maximized = true,
            Ok(xdg_toplevel::State::Fullscreen) => state.fullscreen = true,
            Ok(xdg_toplevel::State::Suspended) => state.suspended = true,
            Ok(xdg_toplevel::State::Resizing) => state.resizing = true,
            Ok(
                xdg_toplevel::State::TiledLeft
                | xdg_toplevel::State::TiledRight
                | xdg_toplevel::State::TiledTop
                | xdg_toplevel::State::TiledBottom,
            ) => state.tiled = true,
            _ => {}
        }
    }
    state
}

/// A length as the protocol's signed integer: one beyond it is the
/// largest.
pub(super) fn signed(length: u32) -> i32 {
    i32::try_from(length).unwrap_or(i32::MAX)
}

pub(super) fn refused(why: &str) -> PlatformError {
    PlatformError::Io(io::Error::new(io::ErrorKind::InvalidInput, why.to_owned()))
}

impl Told {
    /// Makes the window `id` as `options` ask, and asks for its first
    /// configure.
    pub(super) fn open_window(
        &mut self,
        id: WindowId,
        options: &WindowOptions,
        handle: &QueueHandle<Told>,
        backend: &Backend,
    ) -> Result<(), PlatformError> {
        let (compositor, ..) = self.windowing()?;
        let surface = compositor.create_surface(handle, id);
        let (role, shell, panel) = match self.role_of(id, &surface, options, handle) {
            Ok(made) => made,
            Err(error) => {
                surface.destroy();
                return Err(error);
            }
        };
        // Without a viewport a buffer shows as large as it is, so the
        // window is drawn at scale 1 and asks for no other.
        let viewport = self.viewporter.as_ref().map(|all| all.get_viewport(&surface, handle, ()));
        let fraction = self.fractions.as_ref().filter(|_| viewport.is_some());
        let fraction = fraction.map(|all| all.get_fractional_scale(&surface, handle, id));
        // A popup is timed and described with its parent. A connection that
        // is gone is found when it is read: a clock that could not be asked
        // for is not a failure of its own.
        let own = !matches!(shell, Shell::Popup { .. });
        let clocks = self.registry.as_ref().zip(self.frame_clocks).filter(|_| own);
        let clock = clocks.and_then(|(registry, global)| {
            FrameClock::of(backend, &registry.id(), global, &surface.id()).ok()
        });
        let (access, title_bar) = match &shell {
            Shell::Toplevel(toplevel, _) => {
                (self.describe(backend, &toplevel.id()), self.title_bar_of(toplevel, backend))
            }
            Shell::Popup { .. } => (None, None),
            Shell::Panel => (self.describe_panel(backend, &surface.id()), None),
        };
        if let Some(object) = &title_bar {
            // What the window server cannot be told is found when the
            // connection is read.
            let _ = object.aspect(options.limits.ratio().unwrap_or(0.0));
            let _ = object.set_above(options.above);
            let _ = say_hints(object, options.hints);
        }
        let tabs = match (&shell, &options.tabs) {
            (Shell::Toplevel(toplevel, None), Some(group)) => {
                self.tabs_of(&toplevel.id(), group, backend)
            }
            _ => None,
        };
        if let (Shell::Toplevel(toplevel, _), Some(name)) = (&shell, &options.name) {
            // Named before its first commit, a window the window server
            // knows shows where it was.
            let _ = self.name_toplevel(toplevel, name, backend);
        }
        if let (Shell::Toplevel(..), Some(claim)) = (&shell, &options.claim) {
            // A window server that takes no such request shows the window
            // as it likes.
            self.bring_forward(id, &surface, claim.clone(), handle);
        }
        if let Some((panel, claim)) = panel.as_ref().zip(options.claim.as_ref()) {
            // The window server gives it as the panel first shows.
            let _ = self.give_keyboard(panel, claim);
        }
        let over = match (&shell, &options.over) {
            (Shell::Toplevel(toplevel, None), Some(name)) => {
                self.lay_over((id, name), (&surface, toplevel), handle)
            }
            _ => None,
        };
        // A commit with no buffer asks for the first configure.
        surface.commit();
        let acks = Arc::default();
        let turn = Turn::default();
        let surfaces = Surfaces {
            surface: surface.clone(),
            role: role.clone(),
            viewport: viewport.clone(),
            acks: Arc::clone(&acks),
            turn: turn.clone(),
            panes: self.panes.made.clone(),
        };
        self.doors.lock().unwrap_or_else(PoisonError::into_inner).insert(id, surfaces);
        let window = Window {
            surface,
            role,
            shell,
            panel,
            viewport,
            fraction,
            clock,
            heard: 0,
            timed: 0,
            hints: (0, 0),
            title_bar,
            tabs,
            above_said: None,
            covered: (0, 0, 0, 0),
            above: false,
            access,
            exported: None,
            over,
            acks,
            turn,
            around: match options.role {
                Role::Popup { placement, .. } => placement.around,
                _ => Around::default(),
            },
            wish: (None, WindowState::default()),
            configured: None,
            scale_120: UNSCALED,
            cursor: CursorShape::default(),
            place: None,
        };
        self.windows.insert(id, window);
        Ok(())
    }

    /// Gives `surface`, the window `id`'s, the role that `options` ask for.
    fn role_of(
        &self,
        id: WindowId,
        surface: &wl_surface::WlSurface,
        options: &WindowOptions,
        handle: &QueueHandle<Told>,
    ) -> Result<(Configures, Shell, Option<ShellSurface>), PlatformError> {
        if let Role::Panel(panel) = &options.role {
            let panel = self.panel_of(surface, panel)?;
            return Ok((Configures::Panel(panel.acks()), Shell::Panel, Some(panel)));
        }
        let (_, all, _) = self.windowing()?;
        let role = all.get_xdg_surface(surface, handle, id);
        match self.xdg_role_of(id, (surface, &role), options, handle) {
            Ok(shell) => Ok((Configures::Xdg(role), shell, None)),
            Err(error) => {
                role.destroy();
                Err(error)
            }
        }
    }

    /// Makes a toplevel, a dialog or a popup of the xdg surface `role`.
    fn xdg_role_of(
        &self,
        id: WindowId,
        (surface, role): (&wl_surface::WlSurface, &xdg_surface::XdgSurface),
        options: &WindowOptions,
        handle: &QueueHandle<Told>,
    ) -> Result<Shell, PlatformError> {
        let toplevel = || {
            let toplevel = role.get_toplevel(handle, id);
            toplevel.set_app_id(options.app_id.clone());
            toplevel.set_title(options.title.clone());
            set_sizes(&toplevel, options.limits);
            toplevel
        };
        match options.role {
            Role::Toplevel => Ok(Shell::Toplevel(toplevel(), None)),
            Role::Dialog { parent, modal } => {
                let Some(Shell::Toplevel(parent, _)) = self.windows.get(&parent).map(|w| &w.shell)
                else {
                    return Err(refused("a dialog's parent is not an open toplevel"));
                };
                let toplevel = toplevel();
                toplevel.set_parent(Some(parent));
                let dialog = self.dialogs.as_ref().filter(|_| modal).map(|all| {
                    let dialog = all.get_xdg_dialog(&toplevel, handle, ());
                    dialog.set_modal();
                    dialog
                });
                Ok(Shell::Toplevel(toplevel, dialog))
            }
            Role::Popup { parent, placement, grab, pointer } => {
                let inputs = (grab, pointer);
                let popup = self.popup_of(id, surface, role, parent, &placement, inputs, handle)?;
                Ok(Shell::Popup { popup, parent, grab, takes: grab || pointer })
            }
            Role::Panel(_) => Err(refused("a panel is no window of xdg-shell's")),
        }
    }

    /// The toplevel the window `id` shows in, itself or the toplevel at
    /// the root of its chain of popups, and where `id`'s corner is
    /// against the toplevel's, in points: the toplevel's accessible
    /// object describes its popups too. None when `id` is not open.
    pub(super) fn toplevel_of(&self, id: WindowId) -> Option<(WindowId, (i32, i32))> {
        let mut at = id;
        let mut corner = (0_i32, 0_i32);
        // A chain of popups ends at a toplevel, and is no longer than the
        // windows there are.
        for _ in 0..=self.windows.len() {
            let window = self.windows.get(&at)?;
            let Shell::Popup { parent, .. } = window.shell else { return Some((at, corner)) };
            // A popup is told its place in its first configure, before the
            // app draws it or says what it holds.
            let place = window.place.unwrap_or_default();
            corner = (corner.0.saturating_add(place.x), corner.1.saturating_add(place.y));
            at = parent;
        }
        None
    }

    /// The window that the popup `id` was opened from.
    pub(super) fn popup_parent(&self, id: WindowId) -> Option<WindowId> {
        match self.windows.get(&id)?.shell {
            Shell::Popup { parent, .. } => Some(parent),
            Shell::Toplevel(..) | Shell::Panel => None,
        }
    }

    /// Ends the window `id`: the presenter finds it no more.
    pub(super) fn close_window(&mut self, id: WindowId) {
        self.close_panes_of(id);
        self.doors.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        self.windows.remove(&id);
    }

    /// Gives the window `id` the lasting name `name`.
    pub(super) fn name(
        &self,
        id: WindowId,
        name: &str,
        backend: &Backend,
    ) -> Result<(), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        let Shell::Toplevel(toplevel, _) = &window.shell else {
            return Err(PlatformError::Lacks("a name for what is no window of its own"));
        };
        self.name_toplevel(toplevel, name, backend)
    }

    /// Gives `toplevel` the lasting name `name`, which a window server
    /// that knows no windows by name is not told.
    fn name_toplevel(
        &self,
        toplevel: &xdg_toplevel::XdgToplevel,
        name: &str,
        backend: &Backend,
    ) -> Result<(), PlatformError> {
        let Some((registry, global)) = self.registry.as_ref().zip(self.sessions) else {
            return Ok(());
        };
        if !(1..=NAME_MOST).contains(&name.len()) {
            return Err(refused("a window's name is empty or too long"));
        }
        client::name_window(backend, &registry.id(), global, &toplevel.id(), name).map_err(not_sent)
    }

    /// Gives the window `id` the title `title`.
    pub(super) fn retitle(&self, id: WindowId, title: &str) -> Result<(), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        match &window.shell {
            Shell::Toplevel(toplevel, _) => toplevel.set_title(title.to_owned()),
            // Its title is its tree's alone.
            Shell::Panel => {}
            Shell::Popup { .. } => return Err(PlatformError::Lacks("a title for a popup")),
        }
        Ok(())
    }

    /// Asks for the window `id` to be `size` points: xdg-shell has a
    /// client name a size only as the least and the greatest its window
    /// takes, so both are `size`, and the commit applies them.
    pub(super) fn refit(&self, id: WindowId, size: Size) -> Result<(), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        let Shell::Toplevel(toplevel, _) = &window.shell else {
            return Err(PlatformError::Lacks("a size for a window but its place's"));
        };
        let (width, height) = (signed(size.width), signed(size.height));
        let _turn = window.turn.take();
        toplevel.set_min_size(width, height);
        toplevel.set_max_size(width, height);
        window.surface.commit();
        Ok(())
    }

    /// The title bar object of `toplevel`, where windowd offers the
    /// version that keeps what a program says of its window.
    fn title_bar_of(
        &self,
        toplevel: &xdg_toplevel::XdgToplevel,
        backend: &Backend,
    ) -> Option<TitleBar> {
        let global = self.title_bars.filter(|(_, version)| *version >= bar::HINTS_SINCE)?;
        let registry = self.registry.as_ref()?.id();
        let object = TitleBar::of(backend, &registry, global, &toplevel.id()).ok()?;
        object.keep_full().ok()?;
        Some(object)
    }

    /// The tabs object of `toplevel`, which goes with the windows `group`
    /// says, where windowd offers tabs.
    fn tabs_of(&self, toplevel: &ObjectId, group: &TabGroup, backend: &Backend) -> Option<Tabs> {
        let registry = self.registry.as_ref()?.id();
        let object = Tabs::of(backend, &registry, self.tab_bars?, toplevel).ok()?;
        let mode = match group.tabbing {
            Tabbing::Never => Mode::Never,
            Tabbing::Automatic => Mode::Automatic,
            Tabbing::Preferred => Mode::Preferred,
        };
        let makes = if group.makes { tabs::object::MAKES_TABS } else { 0 };
        let flags = makes | if group.always { tabs::object::ALWAYS } else { 0 };
        object.set_group(mode, flags, &group.name).ok()?;
        let beside = group.beside.and_then(|beside| self.toplevel_window(beside).ok());
        if let Some((_, beside)) = beside {
            object.open_beside(&beside.id()).ok()?;
        }
        Some(object)
    }

    /// Asks `act` of the tabs of the frame of the window `id`.
    pub(super) fn ask_of_tabs(&self, id: WindowId, act: TabAct) -> Result<(), PlatformError> {
        let (window, _) = self.toplevel_window(id)?;
        let tabs = window.tabs.as_ref().ok_or(PlatformError::Lacks("dukovo_tabs_v1"))?;
        let asked = match act {
            TabAct::ShowNext => tabs.show_next(),
            TabAct::ShowPrevious => tabs.show_previous(),
            TabAct::MoveOut => tabs.move_out(),
            TabAct::MergeAll => tabs.merge_all(),
        };
        asked.map_err(|_| PlatformError::Gone)
    }

    /// Takes what windowd said of the windows' tabs.
    pub(super) fn hear_tabs(&mut self) {
        for (id, window) in &self.windows {
            let told = window.tabs.as_ref().map_or_default(Tabs::told);
            self.events.extend(told.into_iter().map(|told| match told {
                TabsTold::NewTab => Event::NewTab(*id),
                TabsTold::Tabs(Among { place, count, others }) => {
                    Event::Tabs { window: *id, place: TabPlace { place, count, others } }
                }
            }));
        }
    }

    /// The window `id`, which is a toplevel or a dialog, with its
    /// xdg_toplevel.
    pub(super) fn toplevel_window(
        &self,
        id: WindowId,
    ) -> Result<(&Window, &xdg_toplevel::XdgToplevel), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        match &window.shell {
            Shell::Toplevel(toplevel, _) => Ok((window, toplevel)),
            Shell::Popup { .. } | Shell::Panel => {
                Err(PlatformError::Lacks("this of what is no window of its own"))
            }
        }
    }

    /// Has the window `id` keep `limits`.
    pub(super) fn limit(&self, id: WindowId, limits: Limits) -> Result<(), PlatformError> {
        let (window, toplevel) = self.toplevel_window(id)?;
        let _turn = window.turn.take();
        set_sizes(toplevel, limits);
        if let Some(object) = &window.title_bar {
            object.aspect(limits.ratio().unwrap_or(0.0)).map_err(|_| PlatformError::Gone)?;
        }
        window.surface.commit();
        Ok(())
    }

    /// Has the window `id` stay above the others, or not.
    pub(super) fn keep_above(&self, id: WindowId, above: bool) -> Result<(), PlatformError> {
        let (window, _) = self.toplevel_window(id)?;
        if let Some(object) = &window.title_bar {
            let _turn = window.turn.take();
            object.set_above(above).map_err(|_| PlatformError::Gone)?;
            window.surface.commit();
        }
        Ok(())
    }

    /// Says `hints` of the window `id`.
    pub(super) fn hint(&self, id: WindowId, hints: Hints) -> Result<(), PlatformError> {
        let (window, _) = self.toplevel_window(id)?;
        if let Some(object) = &window.title_bar {
            let _turn = window.turn.take();
            say_hints(object, hints).map_err(|_| PlatformError::Gone)?;
            window.surface.commit();
        }
        Ok(())
    }

    /// Asks for a part of the title bar of the window `id`, or leaves the
    /// bar to the window server.
    pub(super) fn share_bar(&self, id: WindowId, share: bool) -> Result<(), PlatformError> {
        let object = self.drawn_over(id)?;
        let asked = if share { object.share() } else { object.keep_full() };
        asked.map_err(|_| PlatformError::Gone)
    }

    /// Says what the window `id` draws over its frame, which holds from
    /// the commit of its next frame.
    pub(super) fn draw_over_frame(
        &self,
        id: WindowId,
        over: OverFrame,
    ) -> Result<(), PlatformError> {
        let object = self.drawn_over(id)?;
        let region = over
            .region
            .map_or((0, 0, 0, 0), |area| (area.x, area.y, signed(area.width), signed(area.height)));
        object.region(region).map_err(|_| PlatformError::Gone)?;
        object.glass(over.rows).map_err(|_| PlatformError::Gone)
    }

    /// The title bar object of the window `id`, from a window server that
    /// draws the frame under what the app names.
    fn drawn_over(&self, id: WindowId) -> Result<&TitleBar, PlatformError> {
        let (window, _) = self.toplevel_window(id)?;
        let object = window.title_bar.as_ref().filter(|_| self.frame_goes_on());
        object.ok_or(PlatformError::Lacks("a frame the app draws over"))
    }

    /// Whether the window server draws its frame under the rows an app
    /// names, and takes a title bar back that an app gave up.
    fn frame_goes_on(&self) -> bool {
        self.title_bars.is_some_and(|(_, version)| version >= bar::GLASS_SINCE)
    }

    /// Has the window server do `act` with the window `id`, for the
    /// person's last press in the app's windows.
    pub(super) fn act_on_frame(&self, id: WindowId, act: FrameAct) -> Result<(), PlatformError> {
        let (window, toplevel) = self.toplevel_window(id)?;
        let pressed = self.pressed.zip(self.seat.as_ref());
        let refused = || refused("the person pressed nothing in the app's windows");
        match act {
            FrameAct::Move => {
                let (serial, seat) = pressed.ok_or_else(refused)?;
                toplevel._move(seat, serial);
            }
            FrameAct::Menu(x, y) => {
                let (serial, seat) = pressed.ok_or_else(refused)?;
                toplevel.show_window_menu(seat, serial, x, y);
            }
            FrameAct::ToggleMaximized if window.wish.1.maximized => toplevel.unset_maximized(),
            FrameAct::ToggleMaximized => toplevel.set_maximized(),
        }
        Ok(())
    }

    /// What the frame of `window` leaves to the app, as the window server
    /// last said.
    fn frame_of(&self, window: &Window) -> FrameState {
        if !self.frame_goes_on() {
            return FrameState::default();
        }
        let Some(said) = window.title_bar.as_ref().and_then(TitleBar::said) else {
            return FrameState::default();
        };
        FrameState {
            bar: Some(BarRoom { height: said.height, left: said.left, right: said.right }),
            shared: said.mode == title_bar::Mode::Shared,
            goes_on: true,
        }
    }

    /// The window server's taskbar, where it offers one.
    fn taskbar(&self) -> Result<&Taskbar, PlatformError> {
        self.taskbar.as_ref().ok_or(PlatformError::Lacks("dukovo_taskbar_v1"))
    }

    /// Says how far something in the window `id` is, or that nothing is.
    pub(super) fn show_progress(
        &self,
        id: WindowId,
        done: Option<f64>,
    ) -> Result<(), PlatformError> {
        let taskbar = self.taskbar()?;
        let (_, toplevel) = self.toplevel_window(id)?;
        let (kind, done) = match done {
            // From 0 to 1, as the caller was held to.
            Some(done) => (Progress::Normal, (done * f64::from(WHOLE)).round() as u32),
            None => (Progress::None, 0),
        };
        taskbar.set_progress(&toplevel.id(), kind, done).map_err(|_| PlatformError::Gone)
    }

    /// Puts `count` on the button of the app.
    pub(super) fn count_on_button(&self, count: u32) -> Result<(), PlatformError> {
        self.taskbar()?.set_badge(count).map_err(|_| PlatformError::Gone)
    }

    /// Has the button of the window `id` ask for the person.
    pub(super) fn ask_for_person(&self, id: WindowId) -> Result<(), PlatformError> {
        let taskbar = self.taskbar()?;
        let (_, toplevel) = self.toplevel_window(id)?;
        taskbar.request_attention(&toplevel.id()).map_err(|_| PlatformError::Gone)
    }

    /// Asks for the window `id` to fill its screen, or to be as it was.
    pub(super) fn fill(&self, id: WindowId, full: bool) -> Result<(), PlatformError> {
        let (_, toplevel) = self.toplevel_window(id)?;
        if full {
            toplevel.set_fullscreen(None);
        } else {
            toplevel.unset_fullscreen();
        }
        Ok(())
    }

    /// Takes what windowd said of keeping windows above, and tells of a
    /// window whose state that changes. A window that has not been
    /// configured is told with its first configure.
    pub(super) fn hear_above(&mut self) {
        let heard: Vec<(WindowId, bool)> = self
            .windows
            .iter_mut()
            .filter_map(|(id, window)| {
                let said = window.title_bar.as_ref()?.above()?;
                if window.above_said.replace(said) == Some(said) {
                    return None;
                }
                window.above = said;
                window.configured.is_some().then_some((*id, said))
            })
            .collect();
        for (id, _) in heard {
            self.configured(id, None, None);
        }
    }

    /// Takes what windowd said covers each window, and tells of a window
    /// whose cover that changes.
    pub(super) fn hear_covered(&mut self) {
        for (id, window) in &mut self.windows {
            let said = window.title_bar.as_ref().and_then(TitleBar::covered);
            let Some(said) = said.filter(|said| *said != window.covered) else { continue };
            window.covered = said;
            let (x, y, width, height) = said;
            let side = |length: i32| u32::try_from(length).unwrap_or_default();
            let area = Area { x, y, width: side(width), height: side(height) };
            self.events.push_back(Event::Covered { window: *id, area });
        }
    }

    /// Takes the presses on the titles of windows, each of which counts as
    /// one in its window for a popup that takes the keyboard.
    pub(super) fn hear_title_presses(&mut self) {
        for (id, window) in &self.windows {
            let pressed = window.title_bar.as_ref().and_then(TitleBar::take_pressed);
            let Some(TitlePressed { serial, at: (x, y, width, height) }) = pressed else {
                continue;
            };
            self.pressed = Some(serial);
            let side = |length: i32| u32::try_from(length).unwrap_or_default();
            let at = Area { x, y, width: side(width), height: side(height) };
            self.events.push_back(Event::TitlePressed { window: *id, at });
        }
    }

    /// Has the pointer show `shape` while it is over the window `id`.
    pub(super) fn reshape(
        &mut self,
        id: WindowId,
        shape: CursorShape,
    ) -> Result<(), PlatformError> {
        let window = self.windows.get_mut(&id).ok_or(PlatformError::NoWindow(id))?;
        window.cursor = shape;
        if self.pointer.over == Some(id) {
            self.show_cursor();
        }
        Ok(())
    }

    /// Sends `frame` as the next of the window `id`, through the
    /// presenter the UI thread keeps. Returns whether it went: not while
    /// the window server holds every buffer.
    pub(super) fn present_frame(
        &self,
        id: WindowId,
        frame: &Frame<'_>,
        presenter: &mut WaylandPresenter,
    ) -> Result<bool, PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        let (width, height) = (frame.width, frame.height);
        let whole = (width as usize).checked_mul(height as usize);
        if width == 0 || height == 0 || whole != Some(frame.pixels.len()) {
            return Err(refused("the frame's pixels are not as many as its size says"));
        }
        if window.configured.is_none() {
            return Err(refused("the window has no size yet: it was not configured"));
        }
        // The configures were acknowledged as they came.
        let commit = Commit {
            number: frame.number,
            damage: frame.damage,
            configure: None,
            scale: window.scale(),
            covers: false,
            panes: &[],
        };
        if let Some(color) = one_color(frame.pixels)
            && presenter.commit_color(id, color, (width, height), &commit)?
        {
            return Ok(true);
        }
        let Some(canvas) = presenter.canvas(id, width, height)? else { return Ok(false) };
        // The frame is whole, so the rows the buffer is behind by are
        // written from it too.
        let changed = damaged_rows(frame.damage, height);
        for rows in [canvas.behind.rows(), changed] {
            copy_rows(canvas.pixels, canvas.stride, frame, rows);
        }
        presenter.commit(id, &commit)?;
        Ok(true)
    }

    /// Makes the window `id` as the window server last said of it, in
    /// the configure `serial` if one said it, and at a scale of
    /// `scale_120` 120ths, if that is a change.
    pub(super) fn configured(&mut self, id: WindowId, serial: Option<u32>, scale_120: Option<u32>) {
        let Some(window) = self.windows.get(&id) else { return };
        let frame = self.frame_of(window);
        let Some(window) = self.windows.get_mut(&id) else { return };
        let scale_120 = scale_120.unwrap_or(window.scale_120);
        let (size, state) = window.wish;
        let state = WindowState { above: window.above, frame, ..state };
        let changed = window.configured != Some((size, state)) || window.scale_120 != scale_120;
        if let Some(serial) = serial {
            let mut acks = window.acks.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(serial) = acks.heard(serial, changed && !self.presenting) {
                window.role.ack(serial);
            }
        }
        if !changed {
            return;
        }
        window.scale_120 = scale_120;
        window.configured = Some((size, state));
        let scale = window.scale();
        let serial = serial.filter(|_| !self.presenting);
        self.events.push_back(Event::Configure { window: id, size, state, scale, serial });
    }
}

/// Gives `toplevel` the least and greatest size of `limits`, where a
/// side of 0 is no limit.
fn set_sizes(toplevel: &xdg_toplevel::XdgToplevel, limits: Limits) {
    let sides = |size: Option<Size>| {
        let size = size.unwrap_or_default();
        (signed(size.width), signed(size.height))
    };
    let ((least_width, least_height), (most_width, most_height)) =
        (sides(limits.min), sides(limits.max));
    toplevel.set_min_size(least_width, least_height);
    toplevel.set_max_size(most_width, most_height);
}

/// Says `hints` through `object`.
fn say_hints(object: &TitleBar, hints: Hints) -> Result<(), window_protocols::client::NotSent> {
    let flags = [
        (hints.private, bar::PRIVATE),
        (hints.edited, bar::EDITED),
        (hints.glass, bar::GLASS),
        (hints.opens && object.version() >= bar::OPENS_SINCE, bar::OPENS),
    ];
    let flags = flags.iter().filter(|(on, _)| *on).fold(0, |all, (_, flag)| all | flag);
    let kind = match hints.kind {
        HintKind::Normal => title_bar::Kind::Normal,
        HintKind::Utility => title_bar::Kind::Utility,
        HintKind::Document => title_bar::Kind::Document,
        HintKind::Game => title_bar::Kind::Game,
    };
    object.hints(flags, kind)
}

/// Writes the rows `rows` of `frame` into `pixels`, whose rows are
/// `stride` bytes.
fn copy_rows(pixels: &mut [u8], stride: usize, frame: &Frame<'_>, rows: Range<u32>) {
    let width = frame.width as usize;
    for row in rows.start as usize..rows.end as usize {
        let to = &mut pixels[row * stride..][..width * PIXEL];
        let from = &frame.pixels[row * width..][..width];
        for (to, from) in to.as_chunks_mut::<PIXEL>().0.iter_mut().zip(from) {
            *to = from.to_ne_bytes();
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, WindowId> for Told {
    fn event(
        told: &mut Told,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        window: &WindowId,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                let Some(shown) = told.windows.get_mut(window) else { return };
                let size = u32::try_from(width).ok().zip(u32::try_from(height).ok());
                let size = size.filter(|(width, height)| *width > 0 && *height > 0);
                shown.wish =
                    (size.map(|(width, height)| Size { width, height }), state_of(&states));
            }
            xdg_toplevel::Event::ConfigureBounds { width, height } => {
                let size = u32::try_from(width).ok().zip(u32::try_from(height).ok());
                // A side of zero is one the window server does not know.
                if let Some((width, height)) =
                    size.filter(|(width, height)| *width > 0 && *height > 0)
                {
                    let size = Size { width, height };
                    told.events.push_back(Event::Room { window: *window, size });
                }
            }
            xdg_toplevel::Event::Close => told.events.push_back(Event::Close(*window)),
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, WindowId> for Told {
    fn event(
        told: &mut Told,
        _surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        window: &WindowId,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            told.configured(*window, Some(serial), None);
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, WindowId> for Told {
    fn event(
        told: &mut Told,
        _fraction: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        window: &WindowId,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let wp_fractional_scale_v1::Event::PreferredScale { scale } = event else { return };
        let Some(shown) = told.windows.get_mut(window) else { return };
        // The scale comes with the first configure, which the window
        // is not told of before it is whole; a later one is a
        // configure of its own.
        if shown.configured.is_none() {
            shown.scale_120 = scale.max(1);
        } else {
            told.configured(*window, None, Some(scale.max(1)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_of_points_has_as_many_pixels_as_the_scale_rounds_to() {
        let pixels = |points, scale| Size { width: points, height: points }.pixels(scale).width;
        assert_eq!(pixels(800, 1.0), 800);
        assert_eq!(pixels(800, 1.25), 1000);
        assert_eq!(pixels(333, 1.25), 416);
        assert_eq!(pixels(333, 1.5), 500);
        assert_eq!(pixels(101, 2.5), 253);
        let window = Size { width: 640, height: 480 }.pixels(1.5);
        assert_eq!((window.width, window.height), (960, 720));
    }

    #[test]
    fn the_points_of_a_window_s_pixels_are_the_points_they_were_made_of() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            for points in 1..=2000 {
                let pixels = Size { width: points, height: 1 }.pixels(scale).width;
                assert_eq!(points_of(pixels, scale), points, "{points} at {scale}");
            }
        }
    }

    #[test]
    fn a_viewport_destination_is_never_below_one() {
        assert_eq!(destination_side(1, 3.0), 1);
        assert_eq!(destination_side(1, 2.5), 1);
        assert_eq!(destination_side(0, 1.0), 1);
        assert_eq!(destination_side(960, 1.5), 640);
        assert_eq!(destination_side(u32::MAX, 1.0), i32::MAX);
    }

    #[test]
    fn the_scale_is_told_in_120ths() {
        let scales = [(120, 1.0), (150, 1.25), (180, 1.5), (300, 2.5), (121, 121.0 / 120.0)];
        for (told, scale) in scales {
            assert_eq!(f64::from(told) / f64::from(UNSCALED), scale);
        }
    }

    #[test]
    fn a_frame_of_one_color_is_found_and_one_of_two_is_not() {
        assert_eq!(one_color(&[0xff10_2030; 64]), Some(0xff10_2030));
        assert_eq!(one_color(&[7]), Some(7));
        assert_eq!(one_color(&[]), None);
        let mut pixels = vec![0xff10_2030; 64];
        pixels[63] = 0xff10_2031;
        assert_eq!(one_color(&pixels), None);
    }

    #[test]
    fn the_states_of_a_configure_are_the_windows() {
        use xdg_toplevel::State;
        let states = |all: &[State]| -> Vec<u8> {
            all.iter().flat_map(|state| (*state as u32).to_ne_bytes()).collect()
        };
        assert_eq!(state_of(&[]), WindowState::default());
        let said = state_of(&states(&[State::Activated, State::Maximized, State::Resizing]));
        let resizing =
            WindowState { active: true, maximized: true, resizing: true, ..WindowState::default() };
        assert_eq!(said, resizing);
        for edge in [State::TiledLeft, State::TiledRight, State::TiledTop, State::TiledBottom] {
            assert!(state_of(&states(&[edge])).tiled);
        }
        let said = state_of(&states(&[State::Fullscreen, State::Suspended]));
        assert_eq!(
            said,
            WindowState { fullscreen: true, suspended: true, ..WindowState::default() }
        );
        // A state of a later version is left alone.
        assert_eq!(state_of(&99_u32.to_ne_bytes()), WindowState::default());
    }
}
