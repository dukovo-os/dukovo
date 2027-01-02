// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a frame and the pointer meet of the panels: their pixels, where
//! they hear the pointer, and when desktopd is to draw them.
//!
//! A panel shows on its own screen alone. Its popups, the menus, lie over
//! every panel there, so that a card that stands beside the taskbar does not
//! cover a menu that opened after it.
//! Only those of the layer `background` lie elsewhere: a menu of the
//! desktop is over the windows, right under the panels of `top`, as a
//! window that lies on the desktop would hide it.
//! desktopd is told that nobody sees a panel only once it asked when to
//! draw it: a panel that is drawn when something changes is drawn then
//! whether it is seen or not, and is in place when it is seen again. Nor
//! is it told of a panel that shows nothing yet, which it then would not
//! draw at all: the session comes in front once the desktop is drawn, and
//! until then nobody sees any of it.

use std::time::Duration;

use smithay::backend::renderer::element::surface::render_elements_from_surface_tree;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::utils::{
    send_frames_surface_tree, under_from_surface_tree, with_surfaces_surface_tree,
};
use smithay::desktop::{PopupManager, WindowSurfaceType};
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size};
use smithay::wayland::compositor::{SurfaceAttributes, SurfaceData};
use smithay::wayland::presentation::PresentationFeedbackCachedState;
use window_frame::Theme;
use window_protocols::shell::{Layer, SHOT_BAR, SHOT_TAKEN, surface};

use super::super::send;
use super::place::Edge;
use super::place::Wanted;
use super::{Panel, Surfaces};
use crate::copies::Copies;
use crate::scene::leave_out::{Has, LeaveOut, Thing, has};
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

/// How many points lie between a bar and what opens from it.
const ROOM: i32 = 2;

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
        let (lies, place) = self.drawn_for();
        lies.corner(place, self.drawn_size().unwrap_or(place.size)) + self.slid()
    }

    /// How and where it lies as desktopd last drew it: where it was, while
    /// desktopd has yet to draw it for the edge it goes to.
    pub(super) fn drawn_for(&self) -> (&Wanted, Rectangle<i32, Logical>) {
        self.turns.as_ref().map_or((&self.now, self.place), |turns| (&turns.was, turns.place))
    }

    /// The part of the desktop that it covers, as desktopd last drew it.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.at(), self.drawn_size().unwrap_or(self.place.size))
    }

    /// How large desktopd last drew it, if it did.
    pub(super) fn drawn_size(&self) -> Option<Size<i32, Logical>> {
        with_renderer_surface_state(&self.surface, |state| state.surface_size()).flatten()
    }

    /// Whether it is drawn on `screen`.
    pub fn shows_on(&self, screen: &Output) -> bool {
        self.mapped && !self.hiding.is_away() && self.screen == *screen
    }

    /// Whether it is on `screen`, and somebody can see it.
    pub(super) fn seen_on(&self, screen: &Output) -> bool {
        self.shows_on(screen) && !self.unseen
    }

    /// What of `work` is for what opens from it, if it is a bar along an
    /// edge: one that keeps windows off, or slides away.
    fn leaves(&self, work: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        let is_bar = self.now.reserve > 0 || self.now.hides;
        let Some(edge) = self.now.lies_along().filter(|_| is_bar) else { return work };
        let (from, to) = (work.loc, work.loc + work.size.to_point());
        let (its_from, its_to) = (self.place.loc, self.place.loc + self.place.size.to_point());
        let (mut from, mut to) = ((from.x, from.y), (to.x, to.y));
        match edge {
            Edge::Top => from.1 = from.1.max(its_to.y + ROOM),
            Edge::Bottom => to.1 = to.1.min(its_from.y - ROOM),
            Edge::Left => from.0 = from.0.max(its_to.x + ROOM),
            Edge::Right => to.0 = to.0.min(its_from.x - ROOM),
        }
        let size = ((to.0 - from.0).max(1), (to.1 - from.1).max(1));
        Rectangle::new(from.into(), size.into())
    }

    /// Whether a picture that leaves out what `leaves` does has it at all, or
    /// a frame of the screen, which leaves out nothing.
    fn is_in(&self, leaves: Option<&LeaveOut>) -> bool {
        ![SHOT_BAR, SHOT_TAKEN].contains(&&*self.name)
            || leaves.is_none_or(|leaves| has(Thing::ShotBar, leaves.whom()) != Has::Nothing)
    }

    /// Its surfaces and those of its popups.
    fn trees(&self) -> impl Iterator<Item = WlSurface> {
        let popups = PopupManager::popups_for_surface(&self.surface);
        let popups: Vec<WlSurface> = popups.map(|(popup, _)| popup.wl_surface().clone()).collect();
        popups.into_iter().chain([self.surface.clone()])
    }

    /// Whether a menu or another popup of it is open.
    pub fn has_popup(&self) -> bool {
        self.trees().nth(1).is_some()
    }

    /// Whether `surface` is one of its surfaces or of those of its popups.
    pub fn has(&self, surface: &WlSurface) -> bool {
        self.trees().any(|tree| {
            let mut found = false;
            with_surfaces_surface_tree(&tree, |other, _| found |= other == surface);
            found
        })
    }

    /// The surface of the tree of `surface`, which lies `offset` from
    /// its corner, that hears the pointer at `at`, and where that surface's
    /// corner is.
    fn hit(
        &self,
        surface: &WlSurface,
        offset: Point<i32, Logical>,
        at: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let corner = self.at();
        let all = WindowSurfaceType::ALL;
        let on = under_from_surface_tree(surface, at - corner.to_f64(), offset, all);
        on.map(|(surface, place)| (surface, (place + corner).to_f64()))
    }

    /// The popup of it that hears the pointer at `at`, as [`Panel::hit`].
    fn popup_under(&self, at: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        PopupManager::popups_for_surface(&self.surface).find_map(|(popup, within)| {
            self.hit(popup.wl_surface(), within - popup.geometry().loc, at)
        })
    }

    /// The surface of it, or of a popup of it, that hears the pointer at
    /// `at`, as [`Panel::hit`].
    pub fn under(&self, at: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.popup_under(at).or_else(|| self.hit(&self.surface, Point::default(), at))
    }

    /// Adds to `pieces` what its popups are drawn from on the screen
    /// `onto`: the plate of each, when `leaves` leaves all of the panel out
    /// of a picture, whose menus and tips say what it does.
    fn popup_pieces(
        &self,
        renderer: &mut PixmanRenderer,
        (theme, leaves): (&Theme, Option<&LeaveOut>),
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let corner = onto.place(self.at());
        let plates = leaves.filter(|leaves| self.is_left_out(leaves));
        for (popup, within) in PopupManager::popups_for_surface(&self.surface) {
            if let Some(leaves) = plates {
                let lies = Rectangle::new(self.at() + within, popup.geometry().size);
                let id = Id::from_wayland_resource(popup.wl_surface());
                leaves.stands(renderer, (theme, onto), (id, onto.rect(lies)), pieces)?;
                continue;
            }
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
        Ok(())
    }

    /// Adds to `pieces` what it is drawn from on the screen `onto`, from
    /// the front to the back: the plates of what `leaves` leaves out of a
    /// picture, its small pictures, which are of `copies`, its surfaces, and
    /// what shows blurred behind them. Its popups are not among
    /// them ([`Surfaces::popup_pieces`]).
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in the blurred picture.
    pub(super) fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        (theme, copies): (&Theme, &Copies),
        (onto, leaves): (Onto, Option<&LeaveOut>),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let corner = onto.place(self.at());
        if let Some(leaves) = leaves {
            self.plate_pieces(renderer, (theme, leaves), (corner, onto), pieces)?;
        }
        self.picture_pieces(copies, (corner, onto), pieces);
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
    /// `at`, their popups aside.
    fn under(&self, layer: Layer, screen: &Output, at: Point<f64, Logical>) -> Option<Under> {
        self.shown(layer, screen).find_map(|panel| {
            let (surface, at) = panel.hit(&panel.surface, Point::default(), at)?;
            Some(Under::Panel { panel: panel.surface.clone(), surface, at })
        })
    }

    /// The panels on `screen` whose popups show, those in front first: all of
    /// them, but where a window that fills the screen `covers` the layer
    /// [`Layer::Panel`], not that one's.
    fn with_popups(&self, screen: &Output, covers: bool) -> impl Iterator<Item = &Panel> {
        let layers = [Layer::Top, Layer::Panel, Layer::Background].into_iter();
        let layers = layers.filter(move |layer| !(covers && *layer == Layer::Panel));
        layers.flat_map(|layer| self.shown(layer, screen))
    }

    /// The popup of a panel on `screen` that hears the pointer at `at`,
    /// where a window `covers` the panels or none does.
    fn popup_under(&self, screen: &Output, covers: bool, at: Point<f64, Logical>) -> Option<Under> {
        self.with_popups(screen, covers).find_map(|panel| {
            let (surface, at) = panel.popup_under(at)?;
            Some(Under::Panel { panel: panel.surface.clone(), surface, at })
        })
    }

    /// Adds to `pieces` the popups of the panels on `screen`, where a window
    /// `covers` the panels or none does, but for what the `leaves` of `looks`
    /// leaves out of a picture.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn popup_pieces(
        &self,
        renderer: &mut PixmanRenderer,
        looks: (&Theme, Option<&LeaveOut>),
        (screen, onto): (&Output, Onto),
        covers: bool,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let mut panels = self.with_popups(screen, covers).filter(|panel| panel.is_in(looks.1));
        panels.try_for_each(|panel| panel.popup_pieces(renderer, looks, onto, pieces))
    }

    /// Adds to `pieces` what the panels of `layer` that show on `screen`
    /// are drawn from, from the front to the back, but for what `leaves`
    /// leaves out of a picture.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        layer: Layer,
        (theme, screen): (&Theme, &Output),
        (onto, leaves): (Onto, Option<&LeaveOut>),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let mut shown = self.shown(layer, screen).filter(|panel| panel.is_in(leaves));
        let looks = (theme, &self.copies);
        shown.try_for_each(|panel| panel.pieces(renderer, looks, (onto, leaves), pieces))
    }

    /// The bar of a picture of the screen, where it shows.
    pub fn shot_bar(&self) -> Option<&Panel> {
        self.showing(SHOT_BAR)
    }

    /// The small one of the picture that was taken last, where it shows.
    pub fn shot_taken(&self) -> Option<&Panel> {
        self.showing(SHOT_TAKEN)
    }

    fn showing(&self, name: &str) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.name == name && panel.shows_on(&panel.screen))
    }

    /// Adds to `pieces` what the bar of a picture is drawn from on `screen`,
    /// if it is there, with its popups in front.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn shot_bar_pieces(
        &self,
        renderer: &mut PixmanRenderer,
        (theme, screen): (&Theme, &Output),
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let Some(bar) = self.shot_bar().filter(|bar| bar.screen == *screen) else {
            return Ok(());
        };
        bar.popup_pieces(renderer, (theme, None), onto, pieces)?;
        bar.pieces(renderer, (theme, &self.copies), (onto, None), pieces)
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
    /// screen there and the windows, as they lie over one another. While a
    /// view of the desktop's has the screen, that is its panels alone.
    pub fn under(&self, at: Point<f64, Logical>) -> Under {
        let panels = &self.desktopd.surfaces;
        let Some(screen) = self.windows.space.output_under(at).next() else {
            return self.windows.under(at);
        };
        let over = self.windows.over_panels(&screen.name());
        let window = |among| match among {
            Under::Nothing => None,
            under => Some(under),
        };
        let in_front = panels
            .popup_under(screen, over > 0, at)
            .or_else(|| panels.under(Layer::Top, screen, at))
            .or_else(|| window(self.windows.under_among(self.windows.stacked().take(over), at)))
            .or_else(|| panels.under(Layer::Panel, screen, at));
        if in_front.is_some() || self.windows.views.scenes.lives(&screen.name()) {
            return in_front.unwrap_or(Under::Nothing);
        }
        window(self.windows.under_among(self.windows.stacked().skip(over), at))
            .or_else(|| self.windows.edge_under(at).then_some(Under::Edge))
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
            panel.unseen = hidden
                || panel.hiding.is_away()
                || (panel.layer != Layer::Top && covered(&self.windows, panel));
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
    /// popup is reckoned from: in what the panels leave of its screen, and
    /// [`ROOM`] from a panel that is a bar.
    pub fn room_of_panel(
        &self,
        root: &WlSurface,
    ) -> Option<(Point<i32, Logical>, Rectangle<i32, Logical>)> {
        let panel = self.desktopd.surfaces.of(root)?;
        let area = self.windows.space.output_geometry(&panel.screen)?;
        let work = self.windows.work_of(&(panel.screen.name(), area));
        // The popup slides back with its panel.
        Some((panel.at(), panel.leaves(work)))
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
