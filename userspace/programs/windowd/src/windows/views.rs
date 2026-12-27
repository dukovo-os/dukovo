// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a screen shows of the windows, from the front to the back, and
//! where.
//!
//! At rest each window that shows is in its own place. Four things have
//! windows elsewhere, or other windows than those that show: a view of the
//! desktop's ([`crate::scenes`]), a look at one window or through all of
//! them ([`crate::outlines`]), a change of desktops ([`crate::slides`]), and
//! a desk that is cleared ([`crate::shell_protocol::cleared`]). [`Views`]
//! holds them, and here is where they meet: [`Windows::stack_on`] says which
//! windows lie on a screen and at which place, and everything that draws the
//! windows asks it. What is asked of the windows themselves, as what is
//! under the pointer, goes by their own places.
//!
//! Where nothing is to move on the desktop, windows are in their new places
//! at once, and a picture of how the screen was fades out over them
//! ([`Windows::keep_before`]).

use std::collections::BTreeMap;

use smithay::backend::renderer::element::Id;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::{Shape, Zoom};

use super::desks::Row;
use super::{Framed, Screen, Windows, zoom_of};
use crate::motion::{Pose, Way};
use crate::outlines::{Outlines, There, on_screen};
use crate::picture::Picture;
use crate::plates::Beats;
use crate::scenes::{Asked, Own, Scenes};
use crate::shell_protocol::cleared::{Cleared, past_the_edge};
use crate::slides::{GAP, Slides};

/// What the renderer knows the dark by that lies over what is behind the
/// windows of a view.
#[derive(Debug)]
struct Dark(Id);

impl Default for Dark {
    fn default() -> Dark {
        Dark(Id::new())
    }
}

/// How a screen was before what changed on it.
#[derive(Debug)]
struct Before {
    picture: Picture,
    /// The windows whose contents it shows.
    shows: Vec<Window>,
}

/// What has windows elsewhere than in their own places, or looking
/// otherwise.
#[derive(Debug, Default)]
pub struct Views {
    /// The desktop's views.
    pub scenes: Scenes<Window>,
    /// The looks at one window, or through all.
    pub outlines: Outlines<Window>,
    /// The desktops that slide past.
    pub slides: Slides<Window>,
    /// The windows that clearing the desk took off it.
    pub cleared: Cleared<Window>,
    /// Whether the frames of moving windows come in time.
    pub beats: Beats,
    /// Whether windows that a view moves are plates, as the last frame has
    /// them.
    plates: bool,
    /// Whether anything was on its way with the last frame.
    went_on: bool,
    /// How the screens were before what changed on them where nothing
    /// moves, by the screens' names, while that fades out.
    before: BTreeMap<String, Before>,
    dark: Dark,
}

impl Views {
    /// Whether every window that shows is itself and in its own place, on
    /// every screen.
    fn none(&self) -> bool {
        !self.scenes.any()
            && !self.outlines.any()
            && !self.slides.any()
            && !self.cleared.any()
            && self.before.is_empty()
    }

    /// Whether the desktop has a view or a look on any screen: what desktopd
    /// began, and is to end.
    pub fn any_is_the_desktops(&self) -> bool {
        self.scenes.any() || self.outlines.any()
    }

    /// Whether it has one on `screen`.
    pub fn is_the_desktops(&self, screen: &str) -> bool {
        self.scenes.lives(screen) || self.outlines.lives(screen)
    }

    /// Whether windows of `screen` are on their way, or its desktops slide.
    pub fn moves_on(&self, screen: &str) -> bool {
        self.scenes.moves(screen) || self.slides.lives(screen)
    }

    /// Whether anything goes on, and is due another frame.
    pub fn go_on(&self) -> bool {
        self.went_on
    }

    /// Whether a view moves the windows of `screen` by itself, each frame a
    /// little further.
    pub fn runs_on(&self, screen: &str) -> bool {
        self.scenes.way(screen).is_some_and(|way| way.moves() && way.runs())
    }
}

/// A window as a screen shows it.
#[derive(Clone, Copy, Debug)]
pub struct Placed<'a> {
    /// The window.
    pub framed: &'a Framed,
    /// Where it shows, and how much of it.
    pub pose: Pose,
    /// Whether a view moves it.
    pub moves: bool,
    /// Whether it is a plate meanwhile.
    pub plate: bool,
    /// Whether nothing that its program draws is to be seen there: it is
    /// private, and a view of the desktop's has the screen.
    pub private: bool,
}

/// What a screen shows of the windows, all from the front to the back.
#[derive(Debug)]
pub struct Stack<'a> {
    /// The window that fills the screen with no frame, and those in front
    /// of it: they lie over the panels.
    pub over: Vec<Placed<'a>>,
    /// How the screen was, and how much of that shows, of 1.
    pub before: Option<(&'a Picture, f64)>,
    /// The window that is peeked at, and its dialogs.
    pub peeked: Vec<Placed<'a>>,
    /// The outlines of the others, and how much of them shows, of 1.
    pub outlines: Option<(&'a Picture, f64)>,
    /// The other windows.
    pub under: Vec<Placed<'a>>,
}

impl Stack<'_> {
    /// Its windows.
    pub fn windows(&self) -> impl Iterator<Item = &Placed<'_>> {
        self.over.iter().chain(&self.peeked).chain(&self.under)
    }
}

/// The area of the screen named `name`, if it is one of `screens`.
fn area_of(screens: &[Screen], name: &str) -> Option<Rectangle<i32, Logical>> {
    screens.iter().find(|(other, _)| other == name).map(|(_, area)| *area)
}

impl Windows {
    /// Where `framed`, a window of the screen whose area is `area`, lies on
    /// its desktop: in its own place, or past the screen's edge when the desk
    /// was cleared. `None` for one that is minimized or behind another tab.
    fn on_its_desk(&self, framed: &Framed, area: Rectangle<i32, Logical>) -> Option<Pose> {
        let whole = Pose::whole(framed.frame());
        let Some(out) = self.views.cleared.out(&framed.window) else {
            return (!framed.minimized && !framed.behind).then_some(whole);
        };
        let past = past_the_edge(framed.frame(), area).to_f64();
        Some(whole.moved((past.x * out, past.y * out)))
    }

    /// Where it lies on that screen, whose desktops may slide.
    fn on_its_screen(&self, framed: &Framed, area: Rectangle<i32, Logical>) -> Option<Pose> {
        let (screen, slides) = (framed.screen.as_str(), &self.views.slides);
        let there = self.on_its_desk(framed, area)?;
        if !slides.lives(screen) {
            return self.on_shown_desk(framed).then_some(there);
        }
        if slides.stays(screen, &framed.window) {
            return Some(there);
        }
        let desk = *self.row(screen).numbers().get(framed.desk)?;
        let off = slides.offset(screen, desk)?;
        Some(there.moved((off * f64::from(area.size.w + GAP), 0.0)))
    }

    /// Where it shows there while the desktop's views are left aside: a
    /// window that is peeked at shows in its own place wherever it was.
    fn without_scene(&self, framed: &Framed, area: Rectangle<i32, Logical>) -> Option<Pose> {
        let there = self.on_its_screen(framed, area);
        let showing = self.showing(&framed.window);
        let outlines = &self.views.outlines;
        let strength = outlines.strength(&framed.screen, &framed.window, showing);
        if showing {
            return there.map(|pose| pose.at_strength(strength));
        }
        let peeked = Pose::whole(framed.frame()).at_strength(strength);
        if strength > 0.0 { Some(peeked) } else { there }
    }

    /// `framed` as the views of its screen take it.
    fn own(&self, framed: &Framed, area: Rectangle<i32, Logical>) -> Own<Window> {
        Own {
            window: framed.window.clone(),
            frame: framed.frame(),
            shows: self.without_scene(framed, area),
        }
    }

    /// The windows of the screen named `screen`, on all of its desktops and
    /// minimized ones too, as its views take them.
    pub fn own_on(&self, screen: &str) -> Vec<Own<Window>> {
        let Some(area) = area_of(&self.screens(), screen) else { return Vec::new() };
        let its = self.framed.iter().filter(|framed| framed.screen == screen);
        its.map(|framed| self.own(framed, area)).collect()
    }

    /// Where `framed` shows on the screen named `screen`, one of `screens`,
    /// if it does. The part of a window that reaches there from its own
    /// screen shows only where the window rests, or where a view has it.
    fn placed_on(&self, framed: &Framed, screen: &str, screens: &[Screen]) -> Option<Pose> {
        let (scenes, its) = (&self.views.scenes, framed.screen.as_str());
        let area = area_of(screens, its);
        let pose = match area {
            Some(area) if scenes.lives(its) => scenes.pose(its, &self.own(framed, area))?,
            Some(area) if its == screen => self.without_scene(framed, area)?,
            _ => {
                let strength = self.views.outlines.strength(its, &framed.window, true);
                let whole = Pose::whole(framed.frame()).at_strength(strength);
                self.showing(&framed.window).then_some(whole)?
            }
        };
        let reaches = if its == screen { 1.0 } else { scenes.others(screen) };
        let pose = pose.at_strength(pose.strength * reaches);
        (pose.strength > 0.0).then_some(pose)
    }

    /// The windows that may show on the screen named `screen`, from the
    /// front to the back: those that show, each that is on its way out with
    /// its desktop where it lay among the ones that stay, and then the
    /// others.
    fn front_to_back(&self, screen: &str) -> Vec<&Framed> {
        let mut order: Vec<&Framed> = self.stacked().collect();
        let slides = &self.views.slides;
        let cleared = self.views.cleared.windows().rev().filter_map(|window| self.framed(window));
        let shown = |framed: &Framed| self.space.element_location(&framed.window).is_some();
        let others = cleared.chain(self.by_use()).filter(|framed| !shown(framed));
        for framed in others {
            if order.iter().any(|other| other.window == framed.window) {
                continue;
            }
            let lies = |of: &Framed| (self.kept_above(&of.window), of.used);
            let under =
                |other: &&Framed| slides.stays(screen, &other.window) && lies(other) < lies(framed);
            let at = order.iter().position(under).unwrap_or(order.len());
            order.insert(at, framed);
        }
        order
    }

    /// How many of `among`, windows from the front to the back, lie over the
    /// panels of the screen named `screen`: the first that fills it with no
    /// frame, and those in front of that one. The panels lie over every
    /// window while the desktop has a view there, or outlines show.
    fn over_among<'a>(&self, screen: &str, among: impl IntoIterator<Item = &'a Framed>) -> usize {
        let views = &self.views;
        if views.scenes.lives(screen) || views.outlines.lives(screen) {
            return 0;
        }
        let fills = |framed: &Framed| {
            let full = framed.layout.shape == Shape::Full && framed.screen == screen;
            full && views.cleared.out(&framed.window).is_none()
        };
        let mut full = among.into_iter().enumerate().filter(|(_, framed)| fills(framed));
        // Two that slide past are both over them.
        let last = if views.slides.lives(screen) { full.last() } else { full.next() };
        last.map_or(0, |(at, _)| at + 1)
    }

    /// How many of the windows that show, from the front, lie over the
    /// panels of the screen named `screen`.
    pub fn over_panels(&self, screen: &str) -> usize {
        self.over_among(screen, self.stacked())
    }

    /// What the screen named `screen` shows while every window is in its own
    /// place: with nearly every frame.
    fn stack_at_rest(&self, screen: &str) -> Stack<'_> {
        let at_rest = self.stacked().map(|framed| Placed {
            framed,
            pose: Pose::whole(framed.frame()),
            moves: false,
            plate: false,
            private: false,
        });
        let mut over: Vec<Placed<'_>> = at_rest.collect();
        let under = over.split_off(self.over_panels(screen));
        Stack { over, before: None, peeked: Vec::new(), outlines: None, under }
    }

    /// What the screen named `screen` shows of the windows.
    pub fn stack_on(&self, screen: &str) -> Stack<'_> {
        if self.views.none() {
            return self.stack_at_rest(screen);
        }
        let (views, screens) = (&self.views, self.screens());
        let viewed = views.scenes.lives(screen);
        // The view may be this screen's, or that of the window's own screen
        // from which a part of the window reaches here.
        let private = |window: &Window, its: &str| {
            (viewed || views.scenes.lives(its)) && self.private(window)
        };
        let placed = |framed| {
            let pose = self.placed_on(framed, screen, &screens)?;
            let way = views.scenes.way(&framed.screen);
            let plate = views.plates && way.is_some_and(Way::moves);
            let private = private(&framed.window, &framed.screen);
            Some(Placed { framed, pose, moves: way.is_some(), plate, private })
        };
        let mut over: Vec<Placed<'_>> =
            self.front_to_back(screen).into_iter().filter_map(placed).collect();
        let mut under = over.split_off(self.over_among(screen, over.iter().map(|it| it.framed)));
        if let Some(front) = views.scenes.front(screen)
            && let Some(at) = under.iter().position(|placed| placed.framed.window == *front)
        {
            under[..=at].rotate_right(1);
        }
        let peeks = views.outlines.peeked(screen);
        let place = |placed: &Placed<'_>| peeks.iter().position(|it| *it == placed.framed.window);
        let (mut peeked, under): (Vec<_>, Vec<_>) =
            under.into_iter().partition(|placed| place(placed).is_some());
        peeked.sort_by_key(|placed| core::cmp::Reverse(place(placed)));
        // A picture from before a view, or from before a window turned
        // private, may show what the view is not to.
        let shows_private =
            |before: &&Before| viewed && before.shows.iter().any(|window| self.private(window));
        let before = views.before.get(screen).filter(|before| !shows_private(before));
        let before = before.map(|before| &before.picture).zip(self.left_of_before(screen));
        Stack { over, before, peeked, outlines: views.outlines.picture(screen), under }
    }

    /// The windows that somebody sees and where each shows, from the front
    /// to the back: in their own places, or on their own screens where a
    /// view of the desktop's has them.
    pub fn seen(&self) -> Vec<(&Framed, Rectangle<i32, Logical>)> {
        if self.at_rest() {
            return self.stacked().map(|framed| (framed, framed.frame())).collect();
        }
        let mut seen = Vec::new();
        for (screen, _) in self.screens() {
            let Stack { over, peeked, under, .. } = self.stack_on(&screen);
            let all = over.into_iter().chain(peeked).chain(under);
            let own = all.filter(|placed| placed.framed.screen == screen);
            seen.extend(own.map(|placed| (placed.framed, placed.pose.place.to_i32_round())));
        }
        seen
    }

    /// Whether the edge that a window left as the desk was cleared is under
    /// the place `at` of the desktop.
    pub fn edge_under(&self, at: Point<f64, Logical>) -> bool {
        let screens = self.screens();
        self.views.cleared.windows().filter_map(|window| self.framed(window)).any(|framed| {
            let Some(area) = area_of(&screens, &framed.screen) else { return false };
            let past = past_the_edge(framed.frame(), area);
            let there = Rectangle::new(framed.at + past, framed.frame().size);
            let left = there.intersection(area).filter(|_| framed.minimized);
            self.on_shown_desk(framed) && left.is_some_and(|left| left.to_f64().contains(at))
        })
    }

    /// Whether every screen shows every window in its own place, and nothing
    /// of a view, a look or a change of desktops.
    pub fn at_rest(&self) -> bool {
        let views = &self.views;
        let returns = |framed: &Framed| views.cleared.out(&framed.window).is_some();
        views.none()
            || (!views.scenes.any()
                && !views.outlines.any()
                && !views.slides.any()
                && views.before.is_empty()
                && !self.stacked().any(returns))
    }

    /// Whether `framed` is seen though it is minimized, on another desktop
    /// than the one that shows, or behind other windows: a view, a look or a
    /// change of desktops shows it. The edge that a cleared window leaves is
    /// worth its program's drawing only when the desk's look changed.
    pub fn in_a_view(&self, framed: &Framed) -> bool {
        let (views, screen) = (&self.views, framed.screen.as_str());
        if views.outlines.strength(screen, &framed.window, false) > 0.0
            || views.cleared.is_old(&framed.window)
        {
            return true;
        }
        let sliding = views.slides.lives(screen) && !framed.minimized;
        // This is asked of every window at each step: the screens are listed
        // only where something has windows elsewhere.
        if !views.scenes.lives(screen) && !sliding {
            return false;
        }
        let Some(area) = area_of(&self.screens(), screen) else { return false };
        if views.scenes.lives(screen) {
            return views.scenes.pose(screen, &self.own(framed, area)).is_some();
        }
        self.on_its_screen(framed, area).is_some()
    }

    /// The windows whose frames are to look as they should now: those that
    /// are not minimized, and those that may be seen all the same.
    pub(super) fn with_drawn_frames(&mut self) -> impl Iterator<Item = &mut Framed> {
        let views = &self.views;
        self.framed.iter_mut().filter(|framed| {
            (!framed.minimized && !framed.behind)
                || views.cleared.out(&framed.window).is_some()
                || views.scenes.lives(&framed.screen)
                || views.outlines.peeked(&framed.screen).contains(&framed.window)
        })
    }

    /// What the screen named `screen` has over what lies behind its windows:
    /// a dark that covers so much of it, of 1.
    pub fn dark_on(&self, screen: &str) -> Option<(&Id, f64)> {
        let covers = 1.0 - self.views.scenes.ground(screen);
        (covers > 0.0).then_some((&self.views.dark.0, covers))
    }

    /// The desktops, by their places, whose pictures show behind the windows
    /// of the screen named `screen`: one, and another over it with how much
    /// of that shows, of 1.
    pub fn papers_on(&self, screen: &str) -> (usize, Option<(usize, f64)>) {
        let row = self.row(screen);
        let Some(papers) = self.views.slides.papers(screen) else { return (row.shown(), None) };
        let over = papers.over.and_then(|(desk, share)| Some((row.place_of(desk)?, share)));
        match (row.place_of(papers.under), over) {
            (Some(under), over) => (under, over),
            // The one that closed is gone with its picture.
            (None, _) => (row.shown(), None),
        }
    }
}

/// What has the windows of a screen move, and how far they are.
impl Windows {
    /// Has the desktop's view of the screen named `screen` go on to what
    /// `asked` has it be, within `for_ns`. Whatever had the windows
    /// elsewhere there is the view's start, and over.
    pub fn commit_scene(&mut self, screen: &str, asked: &Asked<Window>, for_ns: u64) {
        let own = self.own_on(screen);
        self.views.scenes.commit(screen, asked, Way::new(for_ns, self.still), &own);
        self.views.slides.end(screen);
        self.views.outlines.end(screen);
    }

    /// Has the windows of the screen named `screen` go back to their own
    /// places within `for_ns`.
    pub fn leave_scene(&mut self, screen: &str, for_ns: u64) {
        let own = self.own_on(screen);
        self.views.scenes.leave(screen, Way::new(for_ns, self.still), &own);
    }

    /// The windows on the screen named `screen`, each with whether it shows.
    fn there_on(&self, screen: &str) -> Vec<There<Window>> {
        let its = self.framed.iter().filter(|framed| framed.screen == screen);
        its.map(|framed| (framed.window.clone(), self.showing(&framed.window))).collect()
    }

    /// The person peeks at `window` and its dialogs, wherever it is: it shows
    /// in its own place, and the other windows of its screen are outlines.
    /// It is the only one that is peeked at.
    pub fn peek(&mut self, window: &Window) {
        let family = self.family_of(&self.root(window));
        let Some(screen) = self.framed(window).map(|framed| framed.screen.clone()) else { return };
        if self.views.scenes.lives(&screen) {
            return;
        }
        let peeked: Vec<String> = self.views.outlines.peeking().cloned().collect();
        for other in peeked.iter().filter(|other| **other != screen) {
            self.views.outlines.back(other, &self.there_on(other));
        }
        let there = self.there_on(&screen);
        self.views.outlines.peek(&screen, family, &there);
    }

    /// The person peeks at `window` no more.
    pub fn peek_no_more(&mut self, window: &Window) {
        let at = self.views.outlines.peeked_at(&self.root(window)).map(str::to_owned);
        if let Some(screen) = at {
            self.views.outlines.back(&screen, &self.there_on(&screen));
        }
    }

    /// The person looks through all windows of the screen named `screen`, or
    /// `on` not, no more.
    pub fn look_through(&mut self, screen: &str, on: bool) {
        let there = self.there_on(screen);
        if !on {
            self.views.outlines.look_no_more(screen, &there);
        } else if !self.views.scenes.lives(screen) {
            self.views.outlines.look_through(screen, &there);
        }
    }

    /// The person looks at no window and through none.
    pub fn look_no_more(&mut self) {
        for (screen, _) in self.screens() {
            self.views.outlines.back(&screen, &self.there_on(&screen));
        }
    }

    /// Another desktop of the screen named `screen` shows than in `before`,
    /// its row as it was, when the windows `showed` were seen there: the
    /// desktops slide past. While the desktop has a view of the screen, that
    /// shows nothing of them, and the change is at once.
    pub(super) fn slide(&mut self, screen: &str, before: &Row, showed: &[Window]) {
        let there = area_of(&self.screens(), screen).is_some();
        if !there || self.views.scenes.lives(screen) {
            return;
        }
        let now = self.row(screen);
        let (from, to) = (before.numbers()[before.shown()], now.numbers()[now.shown()]);
        // One that was made since lies after the one it was made from.
        let onward = before.place_of(to).is_none_or(|place| place > before.shown());
        let stays = showed.iter().filter(|window| self.showing(window)).cloned().collect();
        self.views.slides.turned(screen, (from, to), onward, stays, self.still);
    }

    /// The windows of the screen named `screen` are in their own places at
    /// once, and look as they do.
    pub fn end_views_on(&mut self, screen: &str) {
        let views = &mut self.views;
        views.scenes.end(screen);
        views.outlines.end(screen);
        views.slides.end(screen);
        views.before.remove(screen);
    }

    /// Everything that moves windows is over at once, and every window
    /// where it goes: nobody sees the desktop.
    pub fn end_views(&mut self) {
        let screens: Vec<String> = self.screens().into_iter().map(|(name, _)| name).collect();
        screens.iter().for_each(|screen| self.end_views_on(screen));
        self.views.cleared.end_motion();
    }

    /// Has each window that clearing the desk took off it go to where it
    /// belongs by now, and draws the outlines of the screens on which any
    /// show, if a window's frame changed. Returns whether anything is to be
    /// seen of that.
    pub(super) fn settle_views(&mut self) -> bool {
        let framed = &self.framed;
        let minimized = |window: &Window| {
            framed.iter().find(|framed| framed.window == *window).map(|framed| framed.minimized)
        };
        let turned = self.views.cleared.settle(minimized, self.still);
        // This is asked with every turn of a desktop that has none.
        if self.views.none() {
            return turned;
        }
        self.end_views_of_gone();
        self.end_peeks_at_gone();
        let zooms = self.zooms();
        for (screen, area) in self.screens() {
            if !self.views.outlines.lives(&screen) {
                continue;
            }
            let zoom = zooms.iter().find(|(of, _)| *of == screen).map_or(Zoom::ONE, |on| on.1);
            let outlined = |framed: &&Framed| {
                framed.screen == screen
                    && !self.views.outlines.peeked(&screen).contains(&framed.window)
            };
            let mut frames: Vec<_> = self.stacked().filter(outlined).collect();
            frames.reverse();
            let frames =
                frames.iter().map(|framed| on_screen(framed.frame(), area, zoom)).collect();
            let (size, theme) = (zoom.size((area.size.w, area.size.h)), self.dress.theme);
            self.views.outlines.draw(&screen, (size, zoom), &theme.zoomed(zoom), frames);
        }
        turned
    }

    /// What had the windows of a screen elsewhere is over once that is gone:
    /// no frame of it would end that, and another view ends only on screens
    /// that are there.
    fn end_views_of_gone(&mut self) {
        let (views, there) = (&self.views, self.screens());
        let seen = views.scenes.screens().chain(views.outlines.screens());
        let seen = seen.chain(views.slides.screens()).chain(views.before.keys());
        let gone = seen.filter(|screen| area_of(&there, screen).is_none());
        let gone: Vec<String> = gone.cloned().collect();
        gone.iter().for_each(|screen| self.end_views_on(screen));
    }

    /// A window that is gone is not peeked at.
    fn end_peeks_at_gone(&mut self) {
        let outlines = &self.views.outlines;
        let gone = |screen: &&String| {
            outlines.peeked(screen).first().is_some_and(|window| self.framed(window).is_none())
        };
        let screens: Vec<String> = outlines.peeking().filter(gone).cloned().collect();
        for screen in &screens {
            self.views.outlines.back(screen, &self.there_on(screen));
        }
    }

    /// The ways on the screen named `screen`.
    fn ways_on(&self, screen: &str) -> impl Iterator<Item = &Way> {
        let views = &self.views;
        let its = self.framed.iter().filter(move |framed| framed.screen == screen);
        let cleared = its.filter_map(|framed| views.cleared.way(&framed.window));
        views.scenes.way(screen).into_iter().chain(views.slides.way(screen)).chain(cleared)
    }

    /// The screens of which a picture is to be taken before their next
    /// frames, which fades out over those ([`Windows::keep_before`]), with
    /// the area and the zoom of each.
    pub fn wanting_before(&self) -> Vec<(Output, Rectangle<i32, Logical>, Zoom)> {
        let wants = |screen: &&Output| self.ways_on(&screen.name()).any(Way::waits_for_picture);
        let on = |screen: &Output| {
            Some((screen.clone(), self.space.output_geometry(screen)?, zoom_of(screen)))
        };
        self.space.outputs().filter(wants).filter_map(on).collect()
    }

    /// Keeps `picture`, of how the screen named `screen` looks beside its
    /// panels, until it has faded out.
    pub fn keep_before(&mut self, screen: &str, picture: Picture) {
        let stack = self.stack_on(screen);
        let open = stack.windows().filter(|placed| !placed.private);
        let mut shows: Vec<Window> = open.map(|placed| placed.framed.window.clone()).collect();
        if stack.before.is_some()
            && let Some(before) = self.views.before.get(screen)
        {
            // What was fading out is a part of the picture.
            let also = before.shows.iter().filter(|window| !shows.contains(window));
            shows.extend(also.cloned().collect::<Vec<_>>());
        }
        self.views.before.insert(screen.to_owned(), Before { picture, shows });
    }

    /// How much of that picture shows, of 1, if any.
    fn left_of_before(&self, screen: &str) -> Option<f64> {
        self.ways_on(screen).filter_map(Way::left_of_picture).reduce(f64::max)
    }

    /// It is `now_ns`: everything that moves windows is as far as it is by
    /// now. Returns whether anything goes on, and is due another frame, and
    /// whether everything came to rest with this one.
    pub fn step_views(&mut self, now_ns: u64) -> (bool, bool) {
        let views = &mut self.views;
        let goes_on = views.scenes.step(now_ns)
            | views.outlines.step(now_ns)
            | views.slides.step(now_ns)
            | views.cleared.step(now_ns);
        views.plates = views.scenes.any() && views.beats.have_plates(now_ns);
        let mut before = core::mem::take(&mut self.views.before);
        before.retain(|screen, _| self.left_of_before(screen).is_some_and(|left| left > 0.0));
        self.views.before = before;
        let mut beats = core::mem::take(&mut self.views.beats);
        beats.rest_but(|screen| self.views.runs_on(screen));
        self.views.beats = beats;
        if self.views.plates {
            self.write_plates();
        }
        let went_on = core::mem::replace(&mut self.views.went_on, goes_on);
        (goes_on, went_on && !goes_on)
    }

    /// Writes the title on the plate of each window that a view moves, where
    /// it is not there yet.
    fn write_plates(&mut self) {
        let (dress, scenes) = (&self.dress, &self.views.scenes);
        for framed in self.framed.iter_mut().filter(|framed| scenes.moves(&framed.screen)) {
            framed.plate.show(dress, framed.zoom, &framed.title, framed.elevated);
        }
    }
}
