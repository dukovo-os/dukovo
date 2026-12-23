// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a frame and the pointer meet of the panels: their pixels, where
//! they hear the pointer, and when desktopd is to draw them.
//!
//! A panel shows on its own screen alone, with its popups right over it.
//! desktopd is told that nobody sees a panel only once it asked when to
//! draw it: a panel that is drawn when something changes is drawn then
//! whether it is seen or not, and is in place when it is seen again. Nor
//! is it told of a panel that shows nothing yet, which it then would not
//! draw at all: the session comes in front once the desktop is drawn, and
//! until then nobody sees any of it.

use std::time::Duration;

use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::surface::render_elements_from_surface_tree;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::utils::{
    send_frames_surface_tree, under_from_surface_tree, with_surfaces_surface_tree,
};
use smithay::desktop::{PopupManager, WindowSurfaceType};
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle};
use smithay::wayland::compositor::{SurfaceAttributes, SurfaceData};
use smithay::wayland::presentation::PresentationFeedbackCachedState;
use window_protocols::shell::{Layer, surface};

use super::super::send;
use super::{Panel, Surfaces};
use crate::scene::{Onto, Piece};
use crate::shell::Shell;
use crate::windows::{self, Under, Windows};

/// Who can see the panels.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// Whether the desktop is in front.
    front: bool,
    /// Whether the session is locked.
    locked: bool,
}

/// Whether desktopd waits for a frame of a surface of the tree of
/// `root`, or to hear when one showed.
pub fn asks_for_frames(root: &WlSurface) -> bool {
    let mut asks = false;
    with_surfaces_surface_tree(root, |_, states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        asks |= !attributes.current().frame_callbacks.is_empty();
        let mut feedback = states.cached_state.get::<PresentationFeedbackCachedState>();
        asks |= !feedback.current().callbacks.is_empty();
    });
    asks
}

impl Panel {
    /// Where the corner of its surface is on the desktop, as desktopd
    /// last drew it.
    pub fn at(&self) -> Point<i32, Logical> {
        let drawn = with_renderer_surface_state(&self.surface, |state| state.surface_size());
        self.now.corner(self.place, drawn.flatten().unwrap_or(self.place.size))
    }

    /// Whether it is drawn on `screen`.
    pub fn shows_on(&self, screen: &Output) -> bool {
        self.mapped && self.screen == *screen
    }

    /// Whether it is on `screen`, and somebody can see it.
    fn seen_on(&self, screen: &Output) -> bool {
        self.shows_on(screen) && !self.unseen
    }

    /// Its surfaces and those of its popups.
    fn trees(&self) -> impl Iterator<Item = WlSurface> {
        let popups = PopupManager::popups_for_surface(&self.surface);
        let popups: Vec<WlSurface> = popups.map(|(popup, _)| popup.wl_surface().clone()).collect();
        popups.into_iter().chain([self.surface.clone()])
    }

    /// The surface of it, or of a popup of it, that hears the pointer at
    /// `at`, and where that surface's corner is.
    fn under(&self, at: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let corner = self.at();
        let from = |surface: &WlSurface, offset: Point<i32, Logical>| {
            let all = WindowSurfaceType::ALL;
            let on = under_from_surface_tree(surface, at - corner.to_f64(), offset, all);
            on.map(|(surface, place)| (surface, (place + corner).to_f64()))
        };
        let mut popups = PopupManager::popups_for_surface(&self.surface);
        popups
            .find_map(|(popup, within)| from(popup.wl_surface(), within - popup.geometry().loc))
            .or_else(|| from(&self.surface, Point::default()))
    }

    /// Adds to `pieces` what it is drawn from on the screen `onto`, from
    /// the front to the back: its popups, its surfaces, and what shows
    /// blurred behind them.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in the blurred picture.
    pub(super) fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let corner = onto.place(self.at());
        for (popup, within) in PopupManager::popups_for_surface(&self.surface) {
            let offset: Point<i32, Physical> =
                (within - popup.geometry().loc).to_physical_precise_round(onto.zoom());
            pieces.extend(render_elements_from_surface_tree(
                renderer,
                popup.wl_surface(),
                corner + offset,
                onto.zoom(),
                1.0,
                Kind::Unspecified,
            ));
        }
        self.own_pieces(renderer, onto, pieces);
        self.glass.pieces(renderer, corner, onto.zoom(), pieces)
    }

    /// Adds its own surfaces alone, as [`Panel::pieces`] does.
    pub(super) fn own_pieces(
        &self,
        renderer: &mut PixmanRenderer,
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) {
        pieces.extend(render_elements_from_surface_tree(
            renderer,
            &self.surface,
            onto.place(self.at()),
            onto.zoom(),
            1.0,
            Kind::Unspecified,
        ));
    }
}

impl Surfaces {
    /// The panels of `layer` that show on `screen`, from the front to the
    /// back.
    pub fn shown(&self, layer: Layer, screen: &Output) -> impl DoubleEndedIterator<Item = &Panel> {
        self.panels.iter().rev().filter(move |panel| panel.layer == layer && panel.shows_on(screen))
    }

    /// Each screen that a panel named `name` shows on, and whether all of
    /// it is seen there: with no window that fills the screen over it, and in
    /// the part of the screen that the magnifier shows, if that is `viewed`,
    /// the area of the screen it enlarges and that part. One that lies under
    /// the windows counts as not seen.
    pub fn named(
        &self,
        name: &str,
        windows: &Windows,
        viewed: Option<(Rectangle<i32, Logical>, Rectangle<i32, Logical>)>,
    ) -> Vec<(Rectangle<i32, Logical>, bool)> {
        let screens = windows.space.outputs().filter_map(|screen| {
            let area = windows.space.output_geometry(screen)?;
            let shows = viewed.filter(|(of, _)| *of == area).map_or(area, |(_, part)| part);
            let covered = windows.over_panels(&screen.name()) > 0;
            let named = |panel: &&Panel| panel.name == name && panel.shows_on(screen);
            let seen = self.panels.iter().filter(named).map(|panel| {
                let over = match panel.layer {
                    Layer::Background => false,
                    Layer::Panel => !covered,
                    Layer::Top => true,
                };
                over && shows.contains_rect(panel.place)
            });
            Some((area, seen.reduce(|seen, other| seen || other)?))
        });
        screens.collect()
    }

    /// Whether a panel shows on `screen` over the window that fills it.
    pub fn covers(&self, screen: &Output) -> bool {
        self.shown(Layer::Top, screen).next().is_some()
    }

    /// What of the panels of `layer` on `screen` hears the pointer at
    /// `at`.
    fn under(&self, layer: Layer, screen: &Output, at: Point<f64, Logical>) -> Option<Under> {
        self.shown(layer, screen).find_map(|panel| {
            let (surface, at) = panel.under(at)?;
            Some(Under::Panel { panel: panel.surface.clone(), surface, at })
        })
    }

    /// Adds to `pieces` what the panels of `layer` that show on `screen`
    /// are drawn from, from the front to the back.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        layer: Layer,
        (screen, onto): (&Output, Onto),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        self.shown(layer, screen).try_for_each(|panel| panel.pieces(renderer, onto, pieces))
    }

    /// Whether desktopd waits for a frame of a panel that is seen on
    /// `screen`.
    pub fn owe_frame(&self, screen: &Output) -> bool {
        let mut seen = self.panels.iter().filter(|panel| panel.seen_on(screen));
        seen.any(|panel| panel.trees().any(|tree| asks_for_frames(&tree)))
    }

    /// Has `take` see each surface that a frame of `screen` shows of the
    /// panels.
    pub fn with_surfaces(&self, screen: &Output, mut take: impl FnMut(&WlSurface, &SurfaceData)) {
        for panel in self.panels.iter().filter(|panel| panel.seen_on(screen)) {
            for tree in panel.trees() {
                with_surfaces_surface_tree(&tree, &mut take);
            }
        }
    }

    /// A frame showed on `screen` at `time`: desktopd is told for each
    /// panel that is seen there.
    pub fn frame_shown(&self, screen: &Output, time: Duration) {
        for panel in self.panels.iter().filter(|panel| panel.seen_on(screen)) {
            for tree in panel.trees() {
                send_frames_surface_tree(&tree, screen, time, None, |_, _| Some(screen.clone()));
            }
        }
    }
}

impl Shell {
    /// What is under the place `at` of the desktop: the panels of the
    /// screen there and the windows, as they lie over one another.
    pub fn under(&self, at: Point<f64, Logical>) -> Under {
        let panels = &self.desktopd.surfaces;
        let screen = self.windows.space.output_under(at).next();
        let Some(screen) = screen.filter(|_| !panels.panels.is_empty()) else {
            return self.windows.under(at);
        };
        let over = self.windows.over_panels(&screen.name());
        let window = |among| match among {
            Under::Nothing => None,
            under => Some(under),
        };
        panels
            .under(Layer::Top, screen, at)
            .or_else(|| window(self.windows.under_among(self.windows.stacked().take(over), at)))
            .or_else(|| panels.under(Layer::Panel, screen, at))
            .or_else(|| window(self.windows.under_among(self.windows.stacked().skip(over), at)))
            .or_else(|| panels.under(Layer::Background, screen, at))
            .unwrap_or(Under::Nothing)
    }

    /// The session is `locked` or not.
    pub fn panels_locked(&mut self, locked: bool) {
        self.desktopd.surfaces.seen.locked = locked;
        self.settle_unseen_panels();
    }

    /// The desktop is `in_front` or not, or windows moved.
    pub fn panels_in_front(&mut self, in_front: bool) {
        self.desktopd.surfaces.seen.front = in_front;
        self.settle_unseen_panels();
    }

    /// Tells desktopd of each panel that it has drawn whether nobody sees
    /// it, if it asked when to draw the panel and that changed: while the
    /// desktop is locked or not in front nobody sees any, and while a
    /// window fills the screen nobody sees those under it.
    pub fn settle_unseen_panels(&mut self) {
        let super::super::Desktopd { surfaces, display, .. } = &mut self.desktopd;
        let hidden = !surfaces.seen.front || surfaces.seen.locked;
        let covered =
            |windows: &Windows, panel: &Panel| windows.over_panels(&panel.screen.name()) > 0;
        for panel in &mut surfaces.panels {
            panel.unseen = hidden || (panel.layer != Layer::Top && covered(&self.windows, panel));
            let asks = panel.animates || panel.clock.is_kept();
            let suspended = panel.unseen && panel.mapped;
            if asks && suspended != panel.suspended {
                panel.suspended = suspended;
                let suspended = Argument::Uint(u32::from(suspended));
                send(display, &panel.object, surface::SUSPENDED, [suspended]);
            }
        }
    }

    /// Where a popup of the panel of `root` may lie, from the corner the
    /// popup is reckoned from: in what the panels leave of its screen.
    pub fn room_of_panel(
        &self,
        root: &WlSurface,
    ) -> Option<(Point<i32, Logical>, Rectangle<i32, Logical>)> {
        let panel = self.desktopd.surfaces.of(root)?;
        let area = self.windows.space.output_geometry(&panel.screen)?;
        Some((panel.at(), self.windows.work_of(&(panel.screen.name(), area))))
    }

    /// Tells desktopd the zoom and the turn `surface` is to be drawn for,
    /// if it is of the panel of `root`: those of the panel's screen.
    /// Returns whether it is.
    pub fn tell_of_panel(&self, surface: &WlSurface, root: &WlSurface) -> bool {
        let Some(panel) = self.desktopd.surfaces.of(root) else { return false };
        windows::tell(surface, &panel.screen);
        true
    }
}
