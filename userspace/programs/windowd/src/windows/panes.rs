// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows that lie in a place of another program's window: a program
//! of the system's shows in an app's window, and stays a window of its own
//! with a program of its own (ADR 1476).
//!
//! The app names the place and nothing else. windowd draws the title bar
//! and the line around the place, cuts what the program draws to it, and
//! gives the pointer and the keys there to the program. The app is told
//! nothing of them, and no picture of its own window holds them.
//!
//! Such a window goes with the one it lies in: it moves, minimizes and
//! comes forward with that, and is in no list beside it. It is another
//! program's all the same. A modal dialog of the app's holds up the app's
//! content and not this, and the window the person works in lies over all
//! that is the app's: what is typed goes to what is seen.
//!
//! The app can name another place at any time, and so lay the window under a
//! finger that is on its way down, or take it away from there. So a press
//! counts only where what it goes to has been seen for a while, and the place
//! stays as it is while a button is down in it.

use std::borrow::Cow;

use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Serial, Size};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::ToplevelSurface;
use window_frame::{Bar, Shape, Theme};
use window_protocols::terminal_pane::LEAST;

use super::dialogs::CLEAR_LEAST;
use super::resize::answered;
use super::{Framed, Windows, inside};
use crate::cards::HOLD_NS;
use crate::clients::Peer;

/// What the title bar of such a window says: what the program is, and
/// nothing that the program or the app names.
pub(super) const TITLE: &str = "Terminal";

/// Where in another program's window a window lies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Pane {
    /// The place the app named, from the corner of its window's geometry.
    asked: Rectangle<i32, Logical>,
    /// The size of what of it lies in the app's content, and where that is
    /// from the corner of the app's frame. It stays as it was while the
    /// place is too small to show anything in.
    within: Rectangle<i32, Logical>,
    /// Whether the place is too small now: the window does not show.
    away: bool,
    /// Whether the person closed it: what runs in the window goes on, and it
    /// does not show until the app has named a place of no size, which is how
    /// it says that it knows, and then another.
    closed: bool,
    /// Whether a button that went down in the window is held.
    held: bool,
    /// The size that its program was asked for and has not drawn yet, as the
    /// serial of its configure. Until it has, it is asked for no other: an app
    /// can name places faster than any program draws.
    out: Option<Serial>,
    seen: Seen,
}

/// What the screen showed of a window in its place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Seen {
    /// Where on the desktop its frame is, if it shows.
    at: Option<Rectangle<i32, Logical>>,
    /// Where it was before that, if it showed.
    before: Option<Rectangle<i32, Logical>>,
    /// Since when it is as it is now, in nanoseconds.
    since_ns: u64,
}

impl Framed {
    /// Whether the window lies in a place of another program's.
    pub fn in_pane(&self) -> bool {
        self.pane.is_some()
    }

    /// Whether the window is fastened to its parent: a modal dialog, or one
    /// in a place of it.
    pub fn fastened(&self) -> bool {
        self.attached() || self.in_pane()
    }

    /// Whether the window has a place and does not show in it: that is too
    /// small, or the person closed it.
    pub(super) fn put_away(&self) -> bool {
        self.pane.is_some_and(|pane| pane.away || pane.closed)
    }

    /// It lies in no window any more, and has no frame of its own yet.
    pub(super) fn leaves_pane(&mut self) {
        let pane = self.pane.unwrap_or_default();
        self.pane = Some(Pane { closed: true, held: false, seen: Seen::default(), ..pane });
        self.parent = None;
    }

    /// Its program drew it. If that is the size it was asked for in its place,
    /// it is asked for the one that the app named last.
    pub(super) fn drew_in_pane(&mut self, toplevel: &ToplevelSurface) {
        let Some(pane) = &mut self.pane else { return };
        let Some(out) = pane.out else { return };
        if answered(toplevel).is_some_and(|drawn| drawn.is_no_older_than(&out)) {
            pane.out = toplevel.send_pending_configure();
        }
    }

    /// The size its surface is to have in its place, if it lies in one.
    pub(super) fn size_in_pane(&self, theme: &Theme) -> Option<Size<i32, Logical>> {
        Some(inside(theme, Shape::Pane, Bar::Full, self.pane?.within.size))
    }
}

impl Windows {
    /// Whether `window` lies in a place of another program's.
    pub fn in_pane(&self, window: &Window) -> bool {
        self.framed(window).is_some_and(Framed::in_pane)
    }

    /// Whether `window` is fastened to another.
    pub fn fastened(&self, window: &Window) -> bool {
        self.framed(window).is_some_and(Framed::fastened)
    }

    /// What lies in a place of a window of another program's and the person
    /// works in, as `window` is that or a dialog of it.
    pub fn pane_of<'a>(&'a self, window: &'a Window) -> Option<&'a Window> {
        self.with_parents(window).find(|of| self.in_pane(of))
    }

    /// What shows in a place of `window`, or of the window it is a dialog of.
    pub fn pane_in(&self, window: &Window) -> Option<&Window> {
        let of = self.holder(window);
        let shows = |framed: &&Framed| {
            framed.in_pane() && framed.parent.as_ref() == Some(&of) && self.showing(&framed.window)
        };
        self.framed.iter().find(shows).map(|framed| &framed.window)
    }

    /// The surface of the window in a place of which `window` lies, or what
    /// that is a dialog of.
    fn lies_in<'a>(&'a self, window: &'a Window) -> Option<Cow<'a, WlSurface>> {
        self.pane_of(window).and_then(|pane| self.parent(pane)).and_then(Window::wl_surface)
    }

    /// Whether the person who works in `has` works in a place of a window of
    /// the app that `surface` is of: nothing that app does then takes the
    /// keyboard from them.
    pub fn works_in_pane_of(&self, has: &Window, surface: &WlSurface) -> bool {
        self.lies_in(has).is_some_and(|holder| are_of_one_app(&holder, surface))
    }

    /// Whether the person works in a place of a window of the app of `window`,
    /// and that is kept on top of the other windows: it does not lie over the
    /// place for that.
    pub(super) fn yields_to_pane(&self, window: &Window) -> bool {
        let last = self.framed.iter().max_by_key(|framed| framed.used);
        let Some(works_in) = last.map(|framed| &framed.window) else { return false };
        window.wl_surface().is_some_and(|its| self.works_in_pane_of(works_in, &its))
    }

    /// Whether `window` lies in a place of a window of the app with the ID
    /// `app`, or is a dialog of one that does.
    pub fn lies_in_app(&self, window: &Window, app: &str) -> bool {
        let program = self.lies_in(window).and_then(|holder| holder.client());
        program.is_some_and(|program| Peer::of(&program).app() == Some(app))
    }

    /// Whether no part of `window` lies off the screens.
    pub fn is_whole_on_screens(&self, window: &Window) -> bool {
        let screens = self.screens().into_iter().map(|(_, area)| area);
        self.framed(window).is_some_and(|framed| framed.frame().subtract_rects(screens).is_empty())
    }

    /// Whether `window` lies in a place and does not show in it now, or is a
    /// dialog of one that does not.
    pub fn is_put_away(&self, window: &Window) -> bool {
        self.with_parents(window).any(|of| self.framed(of).is_some_and(Framed::put_away))
    }

    /// Lays `window` in the place `asked` of the window `of`, which its
    /// program named from the corner of its window's geometry, or has it
    /// lie in that place from now on. What of the place is not in the
    /// content of `of` is left out.
    pub fn lay_in_pane(&mut self, window: &Window, of: &Window, asked: Rectangle<i32, Logical>) {
        if self.family_of(window).contains(of) || self.framed(of).is_none() {
            return;
        }
        let Some(framed) = self.framed_mut(window) else { return };
        let comes = !framed.in_pane();
        let pane = framed.pane.unwrap_or_default();
        let closed = pane.closed && !asked.is_empty();
        framed.pane = Some(Pane { asked, closed, ..pane });
        framed.parent = Some(of.clone());
        self.settle_pane(window);
        if comes {
            self.lie_right_over(window, of);
        }
    }

    /// The size that a window has in the place `asked` of the window `of`, if
    /// one shows there.
    pub fn size_for_pane(
        &self,
        of: &Window,
        asked: Rectangle<i32, Logical>,
    ) -> Option<Size<i32, Logical>> {
        let within = room_in(self.framed(of)?, asked)?;
        Some(inside(&self.dress.theme, Shape::Pane, Bar::Full, within.size))
    }

    /// `window` lies in no window any more, and does not show until
    /// [`Windows::take_from_pane`] gives it a frame of its own.
    pub fn leave_pane(&mut self, window: &Window) {
        let Some(framed) = self.framed_mut(window) else { return };
        framed.leaves_pane();
        self.show_as_it_lies(window);
    }

    /// What lay in a place of a window that is gone, or that it left.
    pub fn in_no_pane(&self) -> Vec<Window> {
        let lies = |framed: &&Framed| framed.in_pane() && framed.parent.is_none();
        self.framed.iter().filter(lies).map(|framed| framed.window.clone()).collect()
    }

    /// Whether the person closed `window` in its place.
    pub fn is_closed_pane(&self, window: &Window) -> bool {
        self.framed(window).and_then(|framed| framed.pane).is_some_and(|pane| pane.closed)
    }

    /// Gives `window`, which lies in a place of another's, a frame of its
    /// own where it is, as large as it was there.
    pub fn take_from_pane(&mut self, window: &Window) {
        let Some(framed) = self.framed_mut(window) else { return };
        if framed.pane.take().is_none() {
            return;
        }
        framed.parent = None;
        self.show_as_it_lies(window);
    }

    /// The person closes `window`, if it lies in a place of another's: it
    /// shows there no more, and its program goes on. Returns that other.
    pub fn close_pane(&mut self, window: &Window) -> Option<Window> {
        let framed = self.framed_mut(window)?;
        let pane = framed.pane.as_mut()?;
        // They know that it goes, and may press what is there then at once.
        (pane.closed, pane.held, pane.seen) = (true, false, Seen::default());
        let of = framed.parent.clone();
        self.show_as_it_lies(window);
        of
    }

    /// The one of `window` and what lies in places of it that the person
    /// worked in last: where they go on when they come back to it.
    pub fn comes_back_to(&self, window: &Window) -> Window {
        let lies = |framed: &&Framed| {
            framed.in_pane() && framed.parent.as_ref() == Some(window) && !framed.put_away()
        };
        let panes = self.framed.iter().filter(lies);
        let last = self.framed(window).into_iter().chain(panes).max_by_key(|framed| framed.used);
        last.map_or_else(|| window.clone(), |framed| framed.window.clone())
    }

    /// A button went down in `window`: if it lies in a place of another's, it
    /// stays as it is there until [`Windows::let_panes_go`].
    pub fn hold_pane(&mut self, window: &Window) {
        if let Some(pane) = self.framed_mut(window).and_then(|framed| framed.pane.as_mut()) {
            pane.held = true;
        }
    }

    /// No button is down: what was held in its place lies where its app named
    /// meanwhile.
    pub fn let_panes_go(&mut self) {
        let held = |framed: &Framed| framed.pane.is_some_and(|pane| pane.held);
        let all: Vec<Window> = self
            .framed
            .iter()
            .filter(|framed| held(framed))
            .map(|framed| framed.window.clone())
            .collect();
        for window in &all {
            if let Some(pane) = self.framed_mut(window).and_then(|framed| framed.pane.as_mut()) {
                pane.held = false;
            }
            self.settle_pane(window);
        }
    }

    /// The screens show the windows as they are now, at `now_ns`, where
    /// `is_drawn` says so of a point of the desktop.
    pub fn panes_drawn(&mut self, now_ns: u64, is_drawn: impl Fn(Point<f64, Logical>) -> bool) {
        for index in 0..self.framed.len() {
            let Some(pane) = self.framed[index].pane else { continue };
            let at = self.shows_at(&self.framed[index]);
            let middle = at.map(|at| (at.loc + at.size.downscale(2).to_point()).to_f64());
            if at != pane.seen.at && middle.is_none_or(&is_drawn) {
                let seen = Seen { at, before: pane.seen.at, since_ns: now_ns };
                self.framed[index].pane = Some(Pane { seen, ..pane });
            }
        }
    }

    /// Whether a press at `at` of the desktop, where `window` is uppermost, at
    /// `now_ns` comes too soon after that changed for the person to have meant
    /// what is there now: a window came into a place of another's there, or
    /// left it.
    pub fn changed_just_now(&self, window: &Window, at: Point<f64, Logical>, now_ns: u64) -> bool {
        self.framed.iter().any(|framed| {
            let Some(Pane { seen, .. }) = framed.pane else { return false };
            let now = self.shows_at(framed);
            let is_new = now != seen.at || now_ns < seen.since_ns.saturating_add(HOLD_NS);
            let is_there = |area: Rectangle<i32, Logical>| area.to_f64().contains(at);
            let is_of_it = framed.window == *window || framed.parent.as_ref() == Some(window);
            is_new && is_of_it && [now, seen.at, seen.before].into_iter().flatten().any(is_there)
        })
    }

    /// Where the frame of `framed` is on the desktop, if it shows.
    fn shows_at(&self, framed: &Framed) -> Option<Rectangle<i32, Logical>> {
        self.showing(&framed.window).then(|| framed.frame())
    }

    /// The part of `area` beside what lies in places of `window` that a menu
    /// of it goes to which opens at `at`: the largest that holds that point,
    /// or all of `area` where that is too small to show anything in. A menu
    /// lies under those.
    pub fn clear_of_panes(
        &self,
        window: &Window,
        area: Rectangle<i32, Logical>,
        at: Point<i32, Logical>,
    ) -> Rectangle<i32, Logical> {
        let lies = |framed: &&Framed| framed.in_pane() && framed.parent.as_ref() == Some(window);
        let mut area = area;
        for framed in self.framed.iter().filter(lies) {
            let over = self.shows_at(framed).and_then(|it| it.intersection(area));
            let Some(over) = over.filter(|over| !over.is_empty()) else { continue };
            let (left, top) = (over.loc.x, over.loc.y);
            let (right, bottom) = (left + over.size.w, top + over.size.h);
            let end = area.loc + area.size;
            let parts = [
                Rectangle::from_extremities(area.loc, (end.x, top)),
                Rectangle::from_extremities((area.loc.x, bottom), end),
                Rectangle::from_extremities(area.loc, (left, end.y)),
                Rectangle::from_extremities((right, area.loc.y), end),
            ];
            let fits = |part: &Rectangle<i32, Logical>| {
                part.size.w >= CLEAR_LEAST && part.size.h >= CLEAR_LEAST && part.contains(at)
            };
            let largest =
                parts.into_iter().filter(fits).max_by_key(|part| part.size.w * part.size.h);
            area = largest.unwrap_or(area);
        }
        area
    }

    /// Has each window that lies in a place of `of` lie there as `of` is
    /// now.
    pub(super) fn settle_panes(&mut self, of: &Window) {
        self.settle_those(|framed| framed.parent.as_ref() == Some(of));
    }

    /// Has every window that lies in a place of another lie there as the
    /// frames are drawn now.
    pub(super) fn settle_every_pane(&mut self) {
        self.settle_those(|_| true);
    }

    fn settle_those(&mut self, which: impl Fn(&Framed) -> bool) {
        let lies = |framed: &&Framed| framed.in_pane() && which(framed);
        let all: Vec<Window> =
            self.framed.iter().filter(lies).map(|framed| framed.window.clone()).collect();
        for window in &all {
            self.settle_pane(window);
        }
    }

    /// Reckons what of its place `window` has, asks its program for that
    /// size and lays it there.
    fn settle_pane(&mut self, window: &Window) {
        let theme = self.dress.theme;
        let lies = self.framed(window).and_then(|framed| framed.parent.clone().zip(framed.pane));
        let Some((parent, pane)) = lies.filter(|(_, pane)| !pane.held) else { return };
        let Some(of) = self.framed(&parent) else { return };
        let fits = room_in(of, pane.asked);
        let (on, desk) = (of.screen.clone(), of.desk);
        let Some(framed) = self.framed_mut(window) else { return };
        (framed.screen, framed.desk) = (on, desk);
        let mut now = Pane { within: fits.unwrap_or(pane.within), away: fits.is_none(), ..pane };
        framed.pane = Some(now);
        if let (Some(size), Some(toplevel)) =
            (framed.size_in_pane(&theme), framed.window.toplevel())
            && !now.away
        {
            toplevel.with_pending_state(|state| state.size = Some(size));
            if toplevel.is_initial_configure_sent() && now.out.is_none() {
                now.out = toplevel.send_pending_configure();
                framed.pane = Some(now);
            }
        }
        let showed = self.space.element_location(window).is_some();
        self.show_as_it_lies(window);
        if showed {
            self.lie_over(window, &parent);
        } else {
            self.lie_right_over(window, &parent);
        }
    }

    /// Has `window`, and with it every dialog of its, show or not as it lies
    /// in its place now.
    fn show_as_it_lies(&mut self, window: &Window) {
        self.committed(window);
        for dialog in self.family_of(window).iter().skip(1) {
            let maps = self.space.element_location(dialog).is_some();
            let index = self.framed.iter().position(|framed| framed.window == *dialog);
            if let Some(index) = index.filter(|_| maps != self.showing(dialog)) {
                self.put(index);
            }
        }
    }

    /// Has `window`, with its dialogs, lie right over `of` if it lies below
    /// it.
    fn lie_over(&mut self, window: &Window, of: &Window) {
        let place = |window: &Window| self.space.elements().position(|other| other == window);
        if place(window).zip(place(of)).is_some_and(|(below, at)| below < at) {
            self.lie_right_over(window, of);
        }
    }

    /// Has `window`, with its dialogs, lie right over `of`: under the dialogs
    /// of that one, and no nearer to the front than they are among the other
    /// windows.
    fn lie_right_over(&mut self, window: &Window, of: &Window) {
        let order: Vec<Window> = self.space.elements().cloned().collect();
        let Some(at) = order.iter().position(|other| other == of) else { return };
        let family = self.family_of(window);
        let above = order[at + 1..].iter().filter(|other| !family.contains(other));
        for raised in family.iter().chain(above) {
            self.space.raise_element(raised, false);
        }
        self.restack();
    }

    /// Where the corner of the frame of the window at `index` goes, which
    /// lies in a place of its parent's.
    pub(super) fn pane_at(&self, index: usize) -> Option<Point<i32, Logical>> {
        let framed = &self.framed[index];
        let of = self.framed(framed.parent.as_ref()?)?;
        Some(of.at + framed.pane?.within.loc)
    }
}

/// Whether the surfaces `one` and `other` are of one app: of one program, or of
/// two that run as the same bundle, which are as good as one.
pub fn are_of_one_app(one: &WlSurface, other: &WlSurface) -> bool {
    let app = |of: &WlSurface| Peer::of(&of.client()?).app().map(str::to_owned);
    one.id().same_client_as(&other.id()) || app(one).is_some_and(|its| app(other) == Some(its))
}

/// What of the place `asked`, which the program of `of` named from the corner
/// of its window's geometry, a window can show in, from the corner of the
/// frame: nothing where that is too small.
fn room_in(of: &Framed, asked: Rectangle<i32, Logical>) -> Option<Rectangle<i32, Logical>> {
    let (surface, content) = (of.layout.surface, of.layout.content);
    let content = Rectangle::new((content.x, content.y).into(), (content.w, content.h).into());
    // A place as large as a program can name does not overflow.
    let corner =
        Point::from((asked.loc.x.saturating_add(surface.x), asked.loc.y.saturating_add(surface.y)));
    let within = shared(Rectangle::new(corner, asked.size), content);
    within.filter(|it| it.size.w >= LEAST.0 && it.size.h >= LEAST.1)
}

/// What `place`, which a program named, has of `content`, if anything.
fn shared(
    place: Rectangle<i32, Logical>,
    content: Rectangle<i32, Logical>,
) -> Option<Rectangle<i32, Logical>> {
    let end = |at: i32, room: i32, most: i32| at.saturating_add(room.max(0)).min(most);
    let (left, top) = (place.loc.x.max(content.loc.x), place.loc.y.max(content.loc.y));
    let right = end(place.loc.x, place.size.w, content.loc.x + content.size.w);
    let bottom = end(place.loc.y, place.size.h, content.loc.y + content.size.h);
    (left < right && top < bottom)
        .then(|| Rectangle::new((left, top).into(), (right - left, bottom - top).into()))
}
