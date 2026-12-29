// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person marks for a picture, as plain data.
//!
//! A [`Marking`] knows the screens and the windows as they were when it
//! began, and is told of each motion, press and key. It answers with what
//! is to be done ([`Does`]), and says what is lit ([`Marking::lit`]) and
//! what the screen reader says ([`Marking::says`]). It draws nothing
//! itself: [`look`] does, and [`crate::desktop`] passes it the input.
//!
//! A part is counted in the pixels of the screen it is on, since its
//! picture has the screen's own pixels: a part is on one screen, the one
//! the drag began on, however far the pointer goes.
//!
//! A drag marks a part, and letting go of it takes the picture. The part
//! stays instead, with handles at its edges and corners, when Alt is held,
//! when an arrow key moved it, and when it is the one that was taken before:
//! then Enter takes it, a drag on a handle pulls it, and Shift keeps its
//! shape. A drag beside the handles of the part from before marks another.

pub mod look;

use input::abi::{
    KEY_C, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_KPENTER, KEY_LEFT, KEY_RIGHT, KEY_TAB, KEY_UP,
};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::menu::Icon;
use window_frame::{Rect, Zoom};

/// How many seconds pass before the person marks again, once they asked
/// for time to open a menu or to point at something.
pub const COUNTDOWN_SECONDS: u32 = 5;

/// How far the pointer goes with its button held before that is a drag,
/// in points: a hand that presses does not hold still.
const SLOP: f64 = 4.0;

/// How many pixels an arrow key moves a part or its edges, and how many
/// with Ctrl held.
const STEPS: (i32, i32) = (1, 16);

/// How far from the middle of a handle a press is on it, in points: farther
/// than the handle is drawn, which a hand would miss.
const REACH: f64 = 10.0;

/// The handles of a part: which of its edges each pulls, -1 for the left or
/// the top one, 1 for the right or the bottom one and 0 for neither.
pub const HANDLES: [(i32, i32); 8] =
    [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];

/// What the bar on top offers, from its left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A part of a screen, which a drag or the arrow keys mark.
    Part,
    /// A window.
    Window,
    /// All of the screen the pointer is on.
    Screen,
    /// To mark in five seconds, on what the screens show then.
    Later,
    /// To take no picture.
    Leave,
}

impl Way {
    /// All of them, in the bar's order.
    pub const ALL: [Way; 5] = [Way::Part, Way::Window, Way::Screen, Way::Later, Way::Leave];

    /// Those of a person who marks the part that an app gets a picture of:
    /// the windows and the screens were on the card before.
    pub const OF_AREA: [Way; 2] = [Way::Part, Way::Leave];

    /// Those of a person who marks what an AI client gets a picture of: as for
    /// one of their own, and now, since the client waits.
    pub const OF_CLIENT: [Way; 4] = [Way::Part, Way::Window, Way::Screen, Way::Leave];

    /// What the bar says of it: its name, and how it is done.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Way::Part => ("A part", "drag"),
            Way::Window => ("A window", "press it"),
            Way::Screen => ("The whole screen", "Enter"),
            Way::Later => ("In 5 seconds", ""),
            Way::Leave => ("Leave", "Escape"),
        }
    }

    /// Its picture on the bar.
    fn icon(self) -> Option<Icon> {
        match self {
            Way::Part => Some(Icon::Picture),
            Way::Window => Some(Icon::Window),
            Way::Screen => Some(Icon::Screen),
            Way::Later => Some(Icon::Clock),
            Way::Leave => None,
        }
    }

    /// What the screen reader says when the keyboard comes to it.
    fn spoken(self) -> &'static str {
        match self {
            Way::Part => "A part. The arrows mark it, with Shift its size, and Enter takes it.",
            Way::Window => "A window. The arrows go through the windows, and Enter takes one.",
            Way::Screen => "The whole screen. Enter takes it.",
            Way::Later => "In 5 seconds. Enter starts the count.",
            Way::Leave => "Leave. Enter takes no picture.",
        }
    }
}

/// The bar on top of a screen, in the screen's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    /// Its box.
    pub around: Rect,
    /// Where each of [`Way::ALL`] is: nowhere, if it is not offered.
    pub ways: [Rect; Way::ALL.len()],
}

/// A screen as a marking knows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// Its area of the desktop.
    pub area: Rectangle<i32, Logical>,
    /// How many of its pixels a point is across.
    pub zoom: Zoom,
    /// Its width and height in pixels, as the person sees it.
    pub size: (i32, i32),
    /// The bar on its top, which shows while the pointer is on it.
    pub bar: Bar,
}

impl Screen {
    /// The place `at` of the desktop in the screen's pixels, each side
    /// held to the screen: a place past an edge is the edge.
    fn pixel(&self, at: Point<f64, Logical>) -> (i32, i32) {
        let from = (at - self.area.loc.to_f64()).upscale(self.zoom.number());
        let within = |value: f64, most: i32| (value.round() as i32).clamp(0, most);
        (within(from.x, self.size.0), within(from.y, self.size.1))
    }

    /// The pixel that the place `at` of the desktop lies in, the nearest one
    /// of the screen for a place beside it.
    fn pixel_under(&self, at: Point<f64, Logical>) -> (i32, i32) {
        let from = (at - self.area.loc.to_f64()).upscale(self.zoom.number());
        let within = |value: f64, side: i32| (value.floor() as i32).clamp(0, (side - 1).max(0));
        (within(from.x, self.size.0), within(from.y, self.size.1))
    }

    /// All of the screen, in its pixels.
    pub fn whole(&self) -> Rect {
        Rect::new(0, 0, self.size.0, self.size.1)
    }

    /// The rectangle `area` of the desktop in the screen's pixels, which
    /// may reach past them.
    pub fn pixels_of(&self, area: Rectangle<i32, Logical>) -> Rect {
        let zoom = self.zoom.number();
        let place = |points: i32, from: i32| (f64::from(points - from) * zoom).round() as i32;
        let (x, y) = (place(area.loc.x, self.area.loc.x), place(area.loc.y, self.area.loc.y));
        let right = place(area.loc.x + area.size.w, self.area.loc.x);
        let bottom = place(area.loc.y + area.size.h, self.area.loc.y);
        Rect::new(x, y, right - x, bottom - y)
    }
}

/// A window as a marking knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Its frame on the desktop.
    pub frame: Rectangle<i32, Logical>,
    /// Its title, which the screen reader says.
    pub title: String,
    /// Whether a window or a panel lies over a part of it.
    pub covered: bool,
}

/// What a picture is taken of. The numbers are places among the marking's
/// screens and windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    /// This part of a screen, in the screen's pixels.
    Part(usize, Rect),
    /// A window.
    Window(usize),
    /// All of a screen.
    Screen(usize),
}

/// What follows from a motion, a press or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// Nothing.
    Nothing,
    /// Something else is lit, or the bar looks different.
    Changed,
    /// The picture is taken, and the marking is over.
    Takes(Thing),
    /// The marking ends, and begins again once [`COUNTDOWN_SECONDS`] have
    /// passed.
    Later,
    /// The marking ends without a picture.
    Leaves,
    /// The color under the pointer is copied, and the marking goes on.
    Copies,
}

/// What a drag does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    /// It marks a part.
    Marks,
    /// It moves this part.
    Moves(Rect),
    /// It pulls this part by one of [`HANDLES`].
    Pulls(Rect, (i32, i32)),
}

/// The keys that change what a drag does while they are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    /// Shift keeps the shape of the part: that of the one there was, or a
    /// square.
    pub shift: bool,
    /// Alt keeps the part there when the drag ends.
    pub alt: bool,
}

/// The marking under way.
#[derive(Clone, Debug)]
pub struct Marking {
    screens: Vec<Screen>,
    /// The windows that show, from the front to the back.
    windows: Vec<Seen>,
    /// What windowd's own bar offers, of [`Way::ALL`]: nothing while
    /// desktopd draws the bar.
    ways: &'static [Way],
    /// Whether it is a part that an app gets, and never a whole screen.
    of_area: bool,
    way: Way,
    /// The screen the pointer or the arrow keys are on.
    on: usize,
    /// The window that is lit.
    window: Option<usize>,
    /// The part that is marked, and its screen.
    part: Option<(usize, Rect)>,
    /// Where the button went down, while it is held.
    from: Option<Point<f64, Logical>>,
    /// Whether the pointer went far enough since for a drag.
    drags: bool,
    /// What a drag from there does.
    drag: Drag,
    /// The width and height of the part there was as the drag began.
    shape: Option<(i32, i32)>,
    /// Whether the part stays until Enter, and a drag in it moves it.
    kept: bool,
    /// Whether each part does, as with Alt held.
    stays: bool,
    holds: Holds,
    /// The pixel of the screen that is pointed at.
    pixel: (i32, i32),
    /// Whether its color was copied.
    copied: bool,
}

impl Marking {
    /// A marking on `screens`, of which there is one at least, with
    /// `windows` from the front to the back and the pointer at `at`.
    pub fn new(screens: Vec<Screen>, windows: Vec<Seen>, at: Point<f64, Logical>) -> Marking {
        let mut marking = Marking {
            screens,
            windows,
            ways: &Way::ALL,
            of_area: false,
            way: Way::Part,
            on: 0,
            window: None,
            part: None,
            from: None,
            drags: false,
            drag: Drag::Marks,
            shape: None,
            kept: false,
            stays: false,
            holds: Holds::default(),
            pixel: (0, 0),
            copied: false,
        };
        marking.moved(at);
        marking
    }

    /// The marking of a part of one of `screens` and of nothing else, with
    /// the pointer at `at`. Their bars offer [`Way::OF_AREA`].
    pub fn of_area(screens: Vec<Screen>, at: Point<f64, Logical>) -> Marking {
        Marking { ways: &Way::OF_AREA, of_area: true, ..Marking::new(screens, Vec::new(), at) }
    }

    /// The marking of what an AI client gets, of `screens` and `windows` as
    /// [`Marking::new`] has them. Their bars offer [`Way::OF_CLIENT`].
    pub fn for_client(
        screens: Vec<Screen>,
        windows: Vec<Seen>,
        at: Point<f64, Logical>,
    ) -> Marking {
        Marking { ways: &Way::OF_CLIENT, ..Marking::new(screens, windows, at) }
    }

    /// Has the part `part` of the screen at place `on` there, which was taken
    /// before, where it is on that screen whole.
    pub fn with_part(&mut self, on: usize, part: Rect) {
        let whole = self.screens.get(on).map(Screen::whole);
        if !part.is_empty() && whole.is_some_and(|whole| part.shared(&whole) == part) {
            self.part = Some((on, part));
        }
    }

    /// Has each part stay once it is drawn if `stays`, until Enter takes it.
    pub fn have_parts_stay(&mut self, stays: bool) {
        self.stays = stays;
    }

    /// Has desktopd draw the bar if `elsewhere`, or windowd itself.
    pub fn bar_is_elsewhere(&mut self, elsewhere: bool) {
        self.ways = if elsewhere { &[] } else { &Way::ALL };
    }

    /// Whether windowd draws the bar itself.
    pub fn has_own_bar(&self) -> bool {
        !self.ways.is_empty()
    }

    /// `way` was chosen on the bar.
    pub fn choose(&mut self, way: Way) -> Does {
        self.way = way;
        Does::Changed
    }

    /// These keys are held from now on.
    pub fn hold(&mut self, holds: Holds) {
        self.holds = holds;
    }

    /// Whether a button is held down for the marking.
    pub fn is_pressed(&self) -> bool {
        self.from.is_some()
    }

    /// Whether the pixels at the pointer show large: while a part is marked,
    /// and not while an app is to have it, nor what it is told of a color.
    pub fn shows_pixels(&self) -> bool {
        self.way == Way::Part && !self.of_area
    }

    /// The screen that is pointed at and the pixel of it, and whether its
    /// color was copied.
    pub fn pointed(&self) -> Pointed {
        (self.on, self.pixel, self.copied)
    }

    /// The screens, in their order.
    pub fn screens(&self) -> &[Screen] {
        &self.screens
    }

    /// The windows, from the front to the back.
    pub fn windows(&self) -> &[Seen] {
        &self.windows
    }

    /// Which way of the bar is chosen.
    pub fn way(&self) -> Way {
        self.way
    }

    /// The screen the pointer is on, which has the bar.
    pub fn on(&self) -> usize {
        self.on
    }

    /// What is lit: what a press or Enter takes, but that Enter takes the
    /// whole screen, if that is offered, while a part is chosen and none is
    /// marked.
    pub fn lit(&self) -> Option<Thing> {
        let part = self.part.map(|(screen, part)| Thing::Part(screen, part));
        let window = self.window.map(Thing::Window);
        match self.way {
            Way::Part if self.drags => part,
            Way::Part => part.or(window),
            Way::Window => window,
            Way::Screen => Some(Thing::Screen(self.on)),
            Way::Later | Way::Leave => None,
        }
    }

    /// What the screen reader says of what is lit.
    pub fn says(&self) -> String {
        match self.lit() {
            Some(Thing::Part(_, part)) => {
                let Rect { x, y, w, h } = part;
                format!("A part, {w} by {h} pixels, {x} from the left and {y} from the top")
            }
            Some(Thing::Window(at)) => format!("The window {}", self.windows[at].title),
            Some(Thing::Screen(at)) if self.screens.len() > 1 => {
                format!("The whole screen {} of {}", at + 1, self.screens.len())
            }
            Some(Thing::Screen(_)) | None => self.way.spoken().to_owned(),
        }
    }

    /// What the screen reader says once the person chose what the picture is
    /// of: what the keys do then, and what is lit already.
    pub fn says_way(&self) -> String {
        let (keys, lit) = (self.way.spoken(), self.says());
        // The window that a press takes among the parts is none of the keys'.
        let is_theirs = self.way != Way::Part || matches!(self.lit(), Some(Thing::Part(..)));
        if lit == keys || !is_theirs { keys.to_owned() } else { format!("{keys} {lit}") }
    }

    /// The pointer went to `at`.
    pub fn moved(&mut self, at: Point<f64, Logical>) -> Does {
        let before = (self.on, self.window, self.part, self.pixel);
        if let Some(from) = self.from.filter(|_| self.way == Way::Part) {
            let by = at - from;
            self.drags |= by.x.abs().max(by.y.abs()) > SLOP;
            if self.drags {
                self.part = self.dragged(from, at);
            }
        } else {
            let on = self.screens.iter().position(|screen| screen.area.to_f64().contains(at));
            self.on = on.unwrap_or(self.on);
            self.window = self.window_at(at);
        }
        self.pixel = self.screens[self.on].pixel_under(at);
        self.copied &= self.pixel == before.3;
        // The large pixels at the pointer show with a part alone.
        let same = before.3 == self.pixel || !self.shows_pixels();
        if same && (before.0, before.1, before.2) == (self.on, self.window, self.part) {
            Does::Nothing
        } else {
            Does::Changed
        }
    }

    /// The button went down at `at`.
    pub fn pressed(&mut self, at: Point<f64, Logical>) -> Does {
        self.moved(at);
        if let Some(way) = self.way_at(at) {
            self.way = way;
            return match way {
                Way::Part | Way::Window => Does::Changed,
                Way::Screen | Way::Later | Way::Leave => self.taken(),
            };
        }
        self.from = Some(at);
        self.drag = self.drag_from(at);
        self.shape = self.part.map(|(_, part)| (part.w, part.h));
        Does::Nothing
    }

    /// What a drag from the place `at` does.
    fn drag_from(&self, at: Point<f64, Logical>) -> Drag {
        let Some((_, part)) = self.part.filter(|(on, _)| *on == self.on) else {
            return Drag::Marks;
        };
        let screen = &self.screens[self.on];
        let (x, y) = screen.pixel(at);
        let reach = (REACH * screen.zoom.number()) as i32;
        let near = |handle: &(i32, i32)| {
            let (left, top) = handle_at(part, *handle);
            (left - x).abs().max((top - y).abs()) <= reach
        };
        match HANDLES.into_iter().find(near) {
            Some(handle) => Drag::Pulls(part, handle),
            None if self.kept && part.contains(x, y) => Drag::Moves(part),
            None => Drag::Marks,
        }
    }

    /// The button went up at `at`: a drag took its part, or left it there if
    /// it is to stay, and a press the window under the pointer, or the whole
    /// screen when that is chosen. A press where a part is there takes
    /// nothing: Enter takes the part. A drag that ends where it began marked
    /// nothing, and takes nothing.
    pub fn released(&mut self, at: Point<f64, Logical>) -> Does {
        self.moved(at);
        if self.from.take().is_none() {
            return Does::Nothing;
        }
        if std::mem::take(&mut self.drags) {
            self.kept = self.stays || self.holds.alt || self.drag != Drag::Marks;
            let taken = self.part.filter(|_| !self.kept);
            return taken.map_or(Does::Changed, |(on, part)| Does::Takes(Thing::Part(on, part)));
        }
        match self.way {
            Way::Screen => Does::Takes(Thing::Screen(self.on)),
            Way::Part if self.part.is_some() => Does::Nothing,
            _ => self.window.map_or(Does::Nothing, |window| Does::Takes(Thing::Window(window))),
        }
    }

    /// The key of Linux code `code` went down with Shift and Ctrl held or
    /// not. Any other key than those the bar tells of does nothing.
    pub fn key(&mut self, code: u16, shift: bool, ctrl: bool) -> Does {
        let step = if ctrl { STEPS.1 } else { STEPS.0 };
        match code {
            KEY_ESC => Does::Leaves,
            KEY_ENTER | KEY_KPENTER => self.taken(),
            KEY_C if self.shows_pixels() => {
                self.copied = true;
                Does::Copies
            }
            KEY_TAB if self.has_own_bar() => {
                let count = self.ways.len();
                let at = self.ways.iter().position(|way| *way == self.way).unwrap_or(0);
                self.way = self.ways[(at + if shift { count - 1 } else { 1 }) % count];
                Does::Changed
            }
            KEY_LEFT => self.arrow((-step, 0), shift),
            KEY_RIGHT => self.arrow((step, 0), shift),
            KEY_UP => self.arrow((0, -step), shift),
            KEY_DOWN => self.arrow((0, step), shift),
            _ => Does::Nothing,
        }
    }

    /// What Enter does, and the button that takes the picture.
    pub fn taken(&self) -> Does {
        let screen = Thing::Screen(self.on);
        let part = self.part.map(|(on, part)| Thing::Part(on, part));
        match self.way {
            Way::Part if self.of_area => part.map_or(Does::Nothing, Does::Takes),
            Way::Part => Does::Takes(part.unwrap_or(screen)),
            Way::Window => {
                self.window.map_or(Does::Nothing, |window| Does::Takes(Thing::Window(window)))
            }
            Way::Screen => Does::Takes(screen),
            Way::Later => Does::Later,
            Way::Leave => Does::Leaves,
        }
    }

    /// An arrow key goes `by` further: it moves a part, or with `grows`
    /// its right and bottom edges, and goes through the windows or the
    /// screens where one of those is chosen.
    fn arrow(&mut self, by: (i32, i32), grows: bool) -> Does {
        let next = |at: Option<usize>, count: usize| match at {
            Some(at) if by.0 + by.1 > 0 => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
            None => 0,
        };
        match self.way {
            Way::Part => (self.part, self.kept) = (Some(self.stepped(by, grows)), true),
            Way::Window if self.windows.is_empty() => return Does::Nothing,
            Way::Window => self.window = Some(next(self.window, self.windows.len())),
            Way::Screen => self.on = next(Some(self.on), self.screens.len()),
            Way::Later | Way::Leave => return Does::Nothing,
        }
        Does::Changed
    }

    /// The part after an arrow key: the middle of the screen, half as wide
    /// and as high as it, where none was marked.
    fn stepped(&self, (x, y): (i32, i32), grows: bool) -> (usize, Rect) {
        let Some((on, part)) = self.part else {
            let (width, height) = self.screens[self.on].size;
            return (self.on, Rect::new(width / 4, height / 4, width / 2, height / 2));
        };
        let (width, height) = self.screens[on].size;
        let part = if grows {
            let side = |side: i32, by: i32, room: i32| (side + by).clamp(1, room.max(1));
            let (w, h) = (side(part.w, x, width - part.x), side(part.h, y, height - part.y));
            Rect { w, h, ..part }
        } else {
            let place = |at: i32, by: i32, room: i32| (at + by).clamp(0, room.max(0));
            let (left, top) = (place(part.x, x, width - part.w), place(part.y, y, height - part.h));
            Rect { x: left, y: top, ..part }
        };
        (on, part)
    }

    /// The part once a drag went from `from` to `to`, on the screen it began
    /// on. One with no pixel in it is none.
    fn dragged(&self, from: Point<f64, Logical>, to: Point<f64, Logical>) -> Option<(usize, Rect)> {
        let screen = &self.screens[self.on];
        let (from, to) = (screen.pixel(from), screen.pixel(to));
        let keeps = self.holds.shift.then(|| self.shape.unwrap_or((1, 1)));
        let part = match self.drag {
            Drag::Marks => {
                let toward =
                    (if to.0 < from.0 { -1 } else { 1 }, if to.1 < from.1 { -1 } else { 1 });
                between(from, to, toward, keeps, screen.size)
            }
            Drag::Moves(part) => {
                let place = |at: i32, by: i32, room: i32| (at + by).clamp(0, room.max(0));
                let x = place(part.x, to.0 - from.0, screen.size.0 - part.w);
                let y = place(part.y, to.1 - from.1, screen.size.1 - part.h);
                Rect { x, y, ..part }
            }
            Drag::Pulls(part, handle) => pulled(part, handle, to, keeps, screen.size),
        };
        (!part.is_empty()).then_some((self.on, part))
    }

    /// The way of the bar at the place `at` of the desktop.
    pub fn way_at(&self, at: Point<f64, Logical>) -> Option<Way> {
        let screen = &self.screens[self.on];
        let (x, y) = screen.pixel(at);
        let on = screen.bar.ways.iter().position(|way| way.contains(x, y))?;
        Some(Way::ALL[on]).filter(|way| self.ways.contains(way))
    }

    /// The window at the place `at` of the desktop. windowd's own bar covers
    /// those under it.
    fn window_at(&self, at: Point<f64, Logical>) -> Option<usize> {
        let screen = &self.screens[self.on];
        let (x, y) = screen.pixel(at);
        if self.has_own_bar() && screen.bar.around.contains(x, y) {
            return None;
        }
        self.windows.iter().position(|window| window.frame.to_f64().contains(at))
    }
}

/// Where the middle of the handle `handle` of `part` is, one of [`HANDLES`].
pub fn handle_at(part: Rect, (across, down): (i32, i32)) -> (i32, i32) {
    (part.x + part.w * (across + 1) / 2, part.y + part.h * (down + 1) / 2)
}

/// The screen that is pointed at, the pixel of it, and whether the color of
/// that was copied.
pub type Pointed = (usize, (i32, i32), bool);

/// The rectangle between `from`, which stays, and `to`, which is `toward` it:
/// -1 for the left or up. With `keeps` it has the shape of that width and
/// height, as large as `to` asks and a screen of `size` lets it be.
fn between(
    from: (i32, i32),
    to: (i32, i32),
    toward: (i32, i32),
    keeps: Option<(i32, i32)>,
    size: (i32, i32),
) -> Rect {
    let (mut wide, mut high) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
    if let Some((of_wide, of_high)) = keeps {
        let (of_wide, of_high) = (f64::from(of_wide.max(1)), f64::from(of_high.max(1)));
        let room = |from: i32, toward: i32, size: i32| {
            f64::from(if toward < 0 { from } else { size - from })
        };
        let most = (room(from.0, toward.0, size.0) / of_wide)
            .min(room(from.1, toward.1, size.1) / of_high);
        let times = (f64::from(wide) / of_wide).max(f64::from(high) / of_high).min(most);
        (wide, high) = ((of_wide * times).round() as i32, (of_high * times).round() as i32);
    }
    let x = if toward.0 < 0 { from.0 - wide } else { from.0 };
    let y = if toward.1 < 0 { from.1 - high } else { from.1 };
    Rect::new(x, y, wide, high)
}

/// `part` with the edges of `handle` pulled to `to`, past the ones across
/// from them if it is there. With `keeps` it keeps its shape, and the edge or
/// the corner across from the handle stays.
fn pulled(
    part: Rect,
    (across, down): (i32, i32),
    to: (i32, i32),
    keeps: Option<(i32, i32)>,
    size: (i32, i32),
) -> Rect {
    let from = (
        if across < 0 { part.right() } else { part.x },
        if down < 0 { part.bottom() } else { part.y },
    );
    // An edge alone goes one way, and the other side is as long as it was,
    // or as the shape has it.
    let still = |stays: i32, end: i32| if keeps.is_some() { stays } else { end };
    let to = (
        if across == 0 { still(from.0, part.right()) } else { to.0 },
        if down == 0 { still(from.1, part.bottom()) } else { to.1 },
    );
    let toward = |pulls: i32, from: i32, to: i32| match to.cmp(&from) {
        core::cmp::Ordering::Less => -1,
        core::cmp::Ordering::Equal if pulls < 0 => -1,
        _ => 1,
    };
    let toward = (toward(across, from.0, to.0), toward(down, from.1, to.1));
    between(from, to, toward, keeps, size)
}

/// The seconds before the person marks again, or what they marked is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Countdown {
    /// When it is over, on the monotonic clock.
    until_ns: u64,
}

/// A second, in the clock's nanoseconds.
const SECOND_NS: u64 = 1_000_000_000;

impl Countdown {
    /// A countdown of `seconds` that begins at `now_ns`.
    pub fn new(now_ns: u64, seconds: u32) -> Countdown {
        Countdown { until_ns: now_ns + u64::from(seconds) * SECOND_NS }
    }

    /// How many whole seconds are left at `now_ns`, a begun one counted: 0
    /// once it is over.
    pub fn left(self, now_ns: u64) -> u32 {
        let left = self.until_ns.saturating_sub(now_ns).div_ceil(SECOND_NS);
        u32::try_from(left).unwrap_or(u32::MAX)
    }

    /// When the number changes next, after it showed `left`.
    pub fn due(self, left: u32) -> u64 {
        self.until_ns.saturating_sub(u64::from(left.saturating_sub(1)) * SECOND_NS)
    }
}

#[cfg(test)]
mod tests;
