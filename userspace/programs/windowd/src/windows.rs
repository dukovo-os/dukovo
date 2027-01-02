// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows and their frames: where each is, in which order they
//! lie, and what changes that (ADR 0721).
//!
//! Every window has windowd's frame around it (ADR 0719). A window is
//! where its frame's box is; the program's own surface lies in the box
//! as the frame's layout says, and shows cut to it, so that nothing a
//! program draws reaches over the frame.
//!
//! A window is as its program last drew it. Maximizing, restoring and
//! resizing ask the program for a size, and the frame takes the new
//! shape when the program has drawn that size, so that frame and
//! content never differ on the screen. A resize asks for one size at a
//! time ([`resize`]).
//!
//! A window a program asks to be full screen fills its screen with no
//! frame (ADR 0728), and is as it was before when it is that no more.
//!
//! A window's title bar is windowd's whole or shared with the window's
//! program ([`crate::titlebar`]). A window keeps its frame's box when
//! the bar changes hands: its own surface is the bar's rows higher
//! while the bar is shared.
//!
//! Nothing here reaches the seat: who has the keyboard is the
//! [`Shell`](crate::shell::Shell)'s to say.

mod arrange;
pub mod desks;
mod dialogs;
pub mod glaze;
mod groups;
mod icons;
mod known;
pub mod layouts;
mod panes;
mod shape;
mod stack;
mod stuck;
pub mod tabs;
pub use known::{Known, PutBack};
pub use panes::are_of_one_app;
pub mod resize;
mod told;
mod unseen;
pub mod views;
pub mod work;
pub mod zones;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use manifest::bundle::FromFolder;
use smithay::backend::renderer::element::Id;
use smithay::desktop::utils::with_surfaces_surface_tree;
use smithay::desktop::{PopupManager, Space, Window, WindowSurfaceType};
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point, Rectangle, Serial, Size};
use smithay::wayland::compositor::{SurfaceData, send_surface_state, with_states};
use smithay::wayland::fractional_scale::with_fractional_scale;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::{SurfaceCachedState, ToplevelStateSet, XdgToplevelSurfaceData};
use window_frame::developed::titled;
use window_frame::draw::FADE_NS;
use window_frame::letters::Letters;
use window_frame::pill::Who;
use window_frame::{
    AppIcon, Bar, Beneath, Button, Canvas, Edge, Layout, Lit, Look, Margins, Part, Rect, Shape,
    Theme, Zoom,
};
use window_protocols::shell::TITLE_MOST;

use desks::{Desk, Desks, Moved, Row};
use icons::Icons;
use resize::Resize;
use shape::Lead;
use work::Reserved;
use zones::{Divider, Fills, Outer, Side, Splits, Zone};

use crate::clients::{self, Peer};
use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::plates::Plate;
use crate::screens::layout;
use crate::shell::app_of;

use crate::titlebar::TitleBar;
use dialogs::Veil;

/// How far down and to the right of the window before it a new window
/// shows.
const STEP: i32 = 32;

/// After how many windows the steps start again at the middle.
const STEPS: i32 = 8;

/// How much of a title bar's width stays on a screen when the keys move
/// a window.
const KEPT: i32 = 48;

/// What is under a place of the desktop.
#[derive(Debug, Clone, PartialEq)]
pub enum Under {
    /// No window.
    Nothing,
    /// A surface of a program's, which hears the pointer.
    Surface {
        /// The window it is of.
        window: Window,
        /// The surface.
        surface: WlSurface,
        /// Where the surface's top left corner is on the desktop.
        at: Point<f64, Logical>,
    },
    /// A part of a window that is windowd's: its frame, or a place of
    /// its content where the program hears no pointer.
    Part {
        /// The window.
        window: Window,
        /// The part.
        part: Part,
    },
    /// A surface of a panel of the desktop's own, or of a popup of one,
    /// which hears the pointer ([`crate::shell_protocol::surfaces`]).
    Panel {
        /// The panel's own surface.
        panel: WlSurface,
        /// The surface.
        surface: WlSurface,
        /// Where the surface's top left corner is on the desktop.
        at: Point<f64, Logical>,
    },
    /// The edge of a window that clearing the desk took off it
    /// ([`crate::shell_protocol::cleared`]).
    Edge,
}

impl Under {
    /// The window, if any.
    pub fn window(&self) -> Option<&Window> {
        match self {
            Under::Nothing | Under::Panel { .. } | Under::Edge => None,
            Under::Surface { window, .. } | Under::Part { window, .. } => Some(window),
        }
    }
}

/// Where a window that is maximized or snapped goes when it is
/// restored.
#[derive(Debug, Clone, Copy, Default)]
pub struct Restore {
    /// The corner of the frame's box, or `None` for the middle of the
    /// screen: the window was maximized when it first showed.
    at: Option<Point<i32, Logical>>,
    /// The size of the frame's box, or `None` for the size the program
    /// chooses.
    frame: Option<Size<i32, Logical>>,
}

/// Where a full-screen window was before, with a frame's sides, to be
/// there again.
#[derive(Debug, Clone, Copy)]
struct Back {
    /// The corner of the frame's box.
    at: Point<i32, Logical>,
    /// The size of the frame's box.
    frame: Size<i32, Logical>,
}

/// The screen a program named for a window to be full screen on when it
/// first shows, kept with the window.
#[derive(Debug, Default)]
struct FullOn(std::cell::RefCell<Option<String>>);

/// The splits of a screen's desktop that a drag of an edge moves: the
/// edge of a snapped window where it meets the other zones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    /// The screen's name, and which of its desktops.
    screen: String,
    desk: usize,
    /// The divider the drag moves across the screen, if any.
    across: Option<Divider>,
    /// The side whose parts it moves the meeting of, if any.
    down: Option<Side>,
    /// Where that divider was, and that side's parts met, when it began.
    from: Point<i32, Logical>,
}

impl Split {
    /// Whether a window snapped to `zone` has another area when the
    /// splits move.
    fn moves(&self, zone: Zone) -> bool {
        self.across.is_some_and(|divider| zone.lies_on(divider))
            || matches!(zone, Zone::Quarter(side, _) if Some(side) == self.down)
    }
}

/// Where a window was on a screen that went: it goes back there when
/// the screen is there again, unless the person has moved it since.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Home {
    /// The screen's name.
    screen: String,
    /// The screen's area of the desktop then.
    area: Rectangle<i32, Logical>,
    /// The corner of the frame's box then, or where a maximized window
    /// was to go when restored.
    at: Option<Point<i32, Logical>>,
    /// Which of the screen's desktops the window was on.
    desk: usize,
}

/// Where a window that fills nothing was before its screen's area
/// changed, and where the change put it. While the window is still
/// there, the next change is reckoned from where it was: a screen made
/// larger and as it was again has the window where it was, to the
/// point, however the places between were rounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Came {
    /// The screen's area before the first change.
    area: Rectangle<i32, Logical>,
    /// The corner of the frame's box then.
    at: Point<i32, Logical>,
    /// The corner the last change put it at.
    put: Point<i32, Logical>,
}

/// A screen: its name and its area of the desktop.
pub type Screen = (String, Rectangle<i32, Logical>);

/// The screen of `screens`, each with its area of the desktop, most of
/// `area` is on; of those that share as much, the one furthest left.
fn most_of<T>(
    screens: &[(T, Rectangle<i32, Logical>)],
    area: Rectangle<i32, Logical>,
) -> Option<&(T, Rectangle<i32, Logical>)> {
    let shared = |screen: &&(T, Rectangle<i32, Logical>)| {
        let shared = screen.1.intersection(area).map_or(0, |shared| shared.size.w * shared.size.h);
        (shared, core::cmp::Reverse(screen.1.loc.x))
    };
    screens.iter().max_by_key(shared)
}

/// The zoom of `screen`.
fn zoom_of(screen: &Output) -> Zoom {
    Zoom::of(screen.current_scale().fractional_scale()).unwrap_or_default()
}

/// Tells the program of `surface` the zoom and the turn of `screen`,
/// for it to draw the surface and those under it so.
pub fn tell(surface: &WlSurface, screen: &Output) {
    with_surfaces_surface_tree(surface, |surface, states| told(surface, states, screen));
}

/// Tells one surface so, if it was not told the same before: the whole
/// zoom and the turn by `wl_surface`, the zoom itself to a program
/// that asked by `wp_fractional_scale_v1`.
fn told(surface: &WlSurface, states: &SurfaceData, screen: &Output) {
    let zoom = screen.current_scale();
    send_surface_state(surface, states, zoom.integer_scale(), screen.current_transform());
    with_fractional_scale(states, |asked| asked.set_preferred_scale(zoom.fractional_scale()));
}

/// Has `states` say which sides of a window lie against its screen's
/// edges because it is snapped to `zone`, or none for `None`.
fn tiled(states: &mut ToplevelStateSet, zone: Option<Zone>) {
    let against = zone.map_or([false; 4], Zone::against);
    let edges = [State::TiledLeft, State::TiledRight, State::TiledTop, State::TiledBottom];
    for (edge, against) in edges.into_iter().zip(against) {
        if against {
            states.set(edge);
        } else {
            states.unset(edge);
        }
    }
}

/// What a frame's strips were last drawn to show.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    /// The zoom of the screen they were drawn for, and where the
    /// frame's parts are in that screen's pixels.
    zoom: Zoom,
    drawn: Layout,
    title: String,
    acting: Option<(String, usize)>,
    icon: Option<Rc<AppIcon>>,
    active: bool,
    edited: bool,
    opens: bool,
    kept: bool,
    lit: Lit,
    pressed: Option<Button>,
    tabs: Option<tabs::Bar>,
}

/// How far along a fade's first frame shows it, in nanoseconds: the
/// pointer came to the button before the frame, and a first frame with
/// nothing of the fade in it would show the person a frame late.
const FADE_LEAD_NS: u64 = FADE_NS / 12;

/// A fade of a frame's buttons that is under way (windowd(1), LOOKS).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fade {
    /// What the buttons showed when it began, and what they are to.
    from: Lit,
    to: Lit,
    /// When it began, on the monotonic clock: [`FADE_LEAD_NS`] before
    /// its first frame, or not yet.
    since_ns: Option<u64>,
}

/// Whom a title bar names, as the frame library takes it.
fn named(acting: Option<&(String, usize)>) -> Option<Who<'_>> {
    acting.map(|(name, more)| Who { name, more: *more })
}

/// A window and its frame.
#[derive(Debug)]
pub struct Framed {
    /// The program's window.
    pub window: Window,
    /// Its number, by which an AI client names it ([`Windows::for_client`]).
    number: u64,
    /// Where the corner of the frame's box is on the desktop.
    at: Point<i32, Logical>,
    /// Where the parts of the frame are.
    layout: Layout,
    /// Whether the window is off the screens, in the list alone.
    minimized: bool,
    /// The name of the screen it is on, and which of that screen's
    /// desktops.
    screen: String,
    desk: usize,
    /// The window's title, as its program last gave it.
    title: String,
    /// The AI client that acts in it, by its name, and how many more do
    /// (ADR 1049).
    acting: Option<(String, usize)>,
    /// Where its frame shows the mark of that client, from the corner of
    /// the frame's box: a press there is windowd's.
    mark: Option<Rect>,
    /// Where it shows a title that opens something, in the same way.
    title_at: Option<Rect>,
    /// The ID of its app's launcher, whose icon its frame shows, and
    /// whether that was looked for.
    launcher: Option<String>,
    named: bool,
    /// Whether its program is elevated: its frame says so (ADR 0843).
    elevated: bool,
    /// Whether its program is of an app that runs from its developer's
    /// folder: its frame says so (ADR 1244).
    developed: bool,
    /// Where a maximized window goes when it is restored.
    restore: Restore,
    /// The area a window that was asked to be maximized or snapped
    /// fills once its program has drawn it so.
    fills: Rectangle<i32, Logical>,
    /// The zone of its screen the window is snapped to.
    zone: Option<Zone>,
    /// Whether its program was asked to draw it full screen, and where
    /// a window that is neither maximized nor snapped goes when it is
    /// that no more.
    full: bool,
    back: Option<Back>,
    /// The resize that is under way.
    resize: Option<Resize>,
    /// Where it goes back to when a screen that went is there again.
    home: Option<Home>,
    /// Where it was before its screen's area changed, while it is
    /// where the change put it.
    came: Option<Came>,
    /// Where it was before its screen's panels came where its title bar
    /// was, while it is where it went out of their way ([`work`]).
    aside: Option<work::Aside>,
    /// What the renderer knows the colour under the window's own
    /// pixels by: the black around a full-screen window whose program
    /// drew it smaller than its screen, or the line's colour under
    /// content that shows at another size than its own.
    ground: Id,
    /// The zoom of the screen most of the window is on, and where the
    /// parts of the frame are in that screen's pixels: the frame is
    /// drawn for them (ADR 0878). At a zoom of one that is the layout.
    zoom: Zoom,
    drawn: Layout,
    /// The frame's pixels, each strip where the layout in pixels has
    /// it.
    strips: Vec<Picture>,
    /// The bar itself under the region of a shared title bar,
    /// which shows where the program's pixels there are see-through
    /// (ADR 0862).
    under: Vec<Picture>,
    /// What a frame of glass draws around its box, its shadow and the
    /// light around it: they change with the frame's size and with
    /// little else, so they are pictures of their own (ADR 0879).
    halo: Vec<Picture>,
    /// What lies beneath each strip of a frame of glass, blurred, and
    /// what that was made from: the frame is drawn over it.
    beneath: Vec<Beneath>,
    seen: Option<glaze::Seen>,
    shown: Option<Shown>,
    /// How far each button is lit, and the fade that changes it.
    lit: Lit,
    fade: Option<Fade>,
    /// Counts the times a window was given the keyboard or came up behind
    /// the one that has it: the larger, the later.
    used: u64,
    /// Whether it was given the keyboard.
    had_keys: bool,
    /// The window this one is a dialog of ([`dialogs`]), or lies in a place
    /// of.
    parent: Option<Window>,
    /// Where in the window `parent` it lies, if it does ([`panes`]).
    pane: Option<panes::Pane>,
    /// Whether its program does not answer ([`crate::answers`]): its title
    /// says so, and its content is dimmed.
    stuck: bool,
    /// Whether that is because the person paused it.
    paused: bool,
    /// What the renderer knows the veil over the window's content by,
    /// which veil shows, and its picture if it has one: the hatch of high
    /// contrast, or the dimming of a window whose program does not answer.
    veil: Id,
    veiled: Veil,
    veil_picture: Option<Picture>,
    /// How it shows where a slow machine moves it.
    plate: Plate,
    /// The bar of tabs its frame shows, whether another tab shows in its
    /// place, and the configure whose size it is yet to draw there
    /// ([`tabs`]).
    tabs: Option<tabs::Bar>,
    behind: bool,
    catches_up: Option<Serial>,
}

impl Framed {
    /// Its number, which no other window of the session has.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// Whether its program was asked to draw it over the whole screen.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Where the corner of the frame's box is on the desktop.
    pub fn at(&self) -> Point<i32, Logical> {
        self.at
    }

    /// Where the parts of the frame are.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The zoom of the screen the frame is drawn for.
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Where the parts of the frame are in the pixels of that screen,
    /// from the corner of the frame's box.
    pub fn drawn(&self) -> &Layout {
        &self.drawn
    }

    /// The frame's pixels, each strip where the layout in pixels has
    /// it.
    pub fn strips(&self) -> &[Picture] {
        &self.strips
    }

    /// What lies under the window's surface where its program draws over
    /// the frame, in the region of a shared title bar and in the rows the
    /// frame goes on under: the frame itself.
    pub fn under(&self) -> &[Picture] {
        &self.under
    }

    /// What a frame of glass draws around its box, each part where
    /// the layout in pixels has it. No other frame has any.
    pub fn halo(&self) -> &[Picture] {
        &self.halo
    }

    /// How the window shows where a slow machine moves it.
    pub fn plate(&self) -> &Plate {
        &self.plate
    }

    /// Whether its frame is that of the window the person works in.
    pub fn is_active(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.active)
    }

    /// Whether its program is elevated: its frame says so.
    pub fn is_elevated(&self) -> bool {
        self.elevated
    }

    /// The icon of its app that its frame shows, `side` pixels wide and
    /// high, if it shows one.
    pub fn icon_at(&self, side: i32) -> Option<Rc<AppIcon>> {
        let icon = self.shown.as_ref()?.icon.as_ref()?;
        Some(if icon.side() == side { icon.clone() } else { Rc::new(icon.resized(side)) })
    }

    /// The window's title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The AI client that acts in the window, by its name.
    #[cfg(test)]
    pub fn acting(&self) -> Option<(&str, usize)> {
        self.acting.as_ref().map(|(name, more)| (name.as_str(), *more))
    }

    /// Where the frame shows the mark of a client that acts in the window,
    /// from the corner of its box.
    #[cfg(test)]
    pub fn mark(&self) -> Option<Rect> {
        self.mark
    }

    /// Where the frame shows a title that opens something, on the desktop.
    pub fn title_at(&self) -> Option<Rectangle<i32, Logical>> {
        let title = self.title_at?;
        Some(Rectangle::new(self.at + Point::from((title.x, title.y)), (title.w, title.h).into()))
    }

    /// Where `part`, in the pixels the frame is drawn for, is in points:
    /// all the points it touches.
    fn in_points(&self, part: Option<Rect>) -> Option<Rect> {
        let zoom = self.zoom.number();
        let from = |pixels: i32| (f64::from(pixels) / zoom).floor() as i32;
        let to = |pixels: i32| (f64::from(pixels) / zoom).ceil() as i32;
        let part = part?;
        let (x, y) = (from(part.x), from(part.y));
        Some(Rect::new(x, y, to(part.right()) - x, to(part.bottom()) - y))
    }

    /// Whether the window is off the screens.
    pub fn minimized(&self) -> bool {
        self.minimized
    }

    /// The frame's box on the desktop.
    pub fn frame(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.at, (self.layout.frame.w, self.layout.frame.h).into())
    }

    /// Where the top left corner of the window's own surface is on the
    /// desktop.
    pub fn surface_at(&self) -> Point<i32, Logical> {
        let within = Point::from((self.layout.surface.x, self.layout.surface.y));
        self.at + within - self.window.geometry().loc
    }

    /// Where the top left corner of the window's geometry is on the
    /// desktop: what the program reckons its window's places from.
    pub fn geometry_at(&self) -> Point<i32, Logical> {
        self.at + Point::from((self.layout.surface.x, self.layout.surface.y))
    }

    /// The area a full-screen window's own surface shows in and
    /// nowhere else, whatever size its program drew: its screen.
    pub fn shows_within(&self) -> Option<Rectangle<i32, Logical>> {
        (self.layout.shape == Shape::Full).then_some(self.fills)
    }

    /// The screen a full-screen window fills, where its program drew
    /// it smaller than that: the rest of the screen is black.
    pub fn around(&self) -> Option<(&Id, Rectangle<i32, Logical>)> {
        let short = self.layout.shape == Shape::Full && !self.frame().contains_rect(self.fills);
        short.then_some((&self.ground, self.fills))
    }

    /// What the renderer knows the colour under the window's content
    /// by. Pixels a screen shows at another size than their own fade
    /// out at their edges; under them is that colour, not what lies
    /// under the window.
    pub fn ground(&self) -> &Id {
        &self.ground
    }

    /// What the window fills of its screen, or is asked to.
    pub fn fills(&self) -> Fills {
        match self.zone {
            _ if self.full => Fills::Screen,
            Some(zone) => Fills::Zone(zone),
            None if self.maximized() => Fills::All,
            None => Fills::Nothing,
        }
    }

    /// The shape of `window` as its program has drawn it.
    fn drawn_shape(window: &Window) -> Shape {
        let states = window.toplevel().map(|toplevel| toplevel.current_state().states);
        match states {
            Some(states) if states.contains(State::Fullscreen) => Shape::Full,
            Some(states) if states.contains(State::Maximized) => Shape::Maximized,
            _ => Shape::Normal,
        }
    }

    /// Where the corner of a full-screen window's box is: its screen's,
    /// or for one its program drew smaller than the screen, where the
    /// window is in the screen's middle.
    fn full_at(&self) -> Point<i32, Logical> {
        let spare = self.fills.size - self.frame().size;
        self.fills.loc + Point::from((spare.w.max(0) / 2, spare.h.max(0) / 2))
    }

    /// Whether the program was asked to draw the window maximized, or
    /// has.
    pub fn maximized(&self) -> bool {
        let asked = self.window.toplevel().is_some_and(|toplevel| {
            toplevel.with_pending_state(|state| state.states.contains(State::Maximized))
        });
        asked || self.layout.shape == Shape::Maximized
    }

    /// The smallest and the largest size the program takes for the
    /// window's content, where 0 is no limit.
    fn limits(&self) -> (Size<i32, Logical>, Size<i32, Logical>) {
        let Some(surface) = self.window.wl_surface() else { return Default::default() };
        with_states(&surface, |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let current = cached.current();
            (current.min_size, current.max_size)
        })
    }

    /// Asks the program for the size nearest to the one it drew that its
    /// own least and greatest allow, if the window is a floating one
    /// drawn outside them: a program that names a size gives it as both
    /// limits and waits for the window server to configure it, as
    /// xdg-shell has no other way to ask. Nothing is sent when the
    /// program was asked for that size already.
    fn keep_within_limits(&self) {
        if self.resize.is_some() || self.in_pane() || !matches!(self.fills(), Fills::Nothing) {
            return;
        }
        let Some(toplevel) = self.window.toplevel() else { return };
        let (least, most) = self.limits();
        let drawn = self.window.geometry().size;
        let within = |drawn: i32, least: i32, most: i32| {
            let capped = if most > 0 { drawn.min(most) } else { drawn };
            capped.max(least)
        };
        let wanted =
            Size::from((within(drawn.w, least.w, most.w), within(drawn.h, least.h, most.h)));
        if wanted == drawn {
            return;
        }
        toplevel.with_pending_state(|state| state.size = Some(wanted));
        toplevel.send_pending_configure();
    }

    /// The size nearest to `width` by `height`, which may be less than
    /// nothing, that the window's surface can have under a title bar
    /// that is `bar`'s: within its least and greatest, and in its aspect
    /// ratio if it has one, kept as `lead` says.
    fn fitted(
        &self,
        theme: &Theme,
        bar: Bar,
        (width, height): (i32, i32),
        lead: Lead,
    ) -> Size<i32, Logical> {
        let (least, most) = self.limits();
        let own = Layout::least(theme, bar);
        let none = |most: i32| if most > 0 { most } else { i32::MAX };
        let least = (least.w.max(own.0), least.h.max(own.1));
        let most = (none(most.w), none(most.h));
        match TitleBar::of(&self.window).aspect() {
            Some(ratio) => {
                // The rows of a shared bar are not content.
                let extra = if bar == Bar::Shared { theme.bar } else { 0 };
                Size::from(shape::keep(ratio, (width, height), lead, least, most, extra))
            }
            None => Size::from((width.min(most.0).max(least.0), height.min(most.1).max(least.1))),
        }
    }

    /// Whether the window has a shape or a greatest size to keep where
    /// it fills an area of a screen.
    fn bounded(&self) -> bool {
        let most = self.limits().1;
        most.w > 0 || most.h > 0 || TitleBar::of(&self.window).aspect().is_some()
    }

    /// The size a program is asked for, for its surface in a frame of
    /// `shape` that has `area` to fill: all of it, or the largest its
    /// limits and ratio allow in it.
    fn size_in(
        &self,
        theme: &Theme,
        shape: Shape,
        bar: Bar,
        area: Size<i32, Logical>,
    ) -> Size<i32, Logical> {
        let size = inside(theme, shape, bar, area);
        if shape == Shape::Full || !self.bounded() {
            return size;
        }
        self.fitted(theme, bar, (size.w, size.h), Lead::Fit)
    }

    /// Where the corner of the box of a window that fills `fills` is:
    /// there, or in its middle for a window that keeps a shape or a
    /// greatest size and takes less of it.
    fn filled_at(&self) -> Point<i32, Logical> {
        if !self.bounded() {
            return self.fills.loc;
        }
        // A size's difference is never below zero.
        let spare = self.fills.size - self.frame().size;
        self.fills.loc + Point::from((spare.w / 2, spare.h / 2))
    }

    /// The button `hot` is under the pointer, or none is: its fill
    /// fades in and the others' out, or all are as they are to be at
    /// once if nothing moves on this desktop (`still`) or the frame
    /// was not drawn yet.
    fn light(&mut self, hot: Option<Button>, still: bool) {
        let to = Lit::on(hot);
        if still || self.shown.is_none() {
            self.lit = to;
        }
        if self.lit == to {
            self.fade = None;
        } else if self.fade.is_none_or(|fade| fade.to != to) {
            self.fade = Some(Fade { from: self.lit, to, since_ns: None });
        }
    }

    /// It is `now_ns`: the buttons are as far lit as a fade that is
    /// under way has them by now, and the frame is drawn so. Returns
    /// whether the fade goes on.
    fn fade(&mut self, dress: &Dress, icons: &mut Icons, now_ns: u64) -> bool {
        let (Some(fade), Some(shown)) = (&mut self.fade, &self.shown) else { return false };
        let since = *fade.since_ns.get_or_insert(now_ns.saturating_sub(FADE_LEAD_NS));
        self.lit = fade.from.towards(fade.to, now_ns.saturating_sub(since));
        if self.lit == fade.to {
            self.fade = None;
        }
        let (zoom, active, pressed) = (shown.zoom, shown.active, shown.pressed);
        self.draw(dress, icons, zoom, active, pressed);
        self.fade.is_some()
    }

    /// The layout of the frame, of `shape`, as the program has drawn the
    /// window now.
    fn laid(&self, theme: &Theme, shape: Shape) -> Layout {
        let row = self.tabs.as_ref().map(tabs::Bar::row);
        if let Some(size) = self.size_in_pane(theme) {
            // The frame is as large as the place, whatever its program drew.
            return Layout::of(theme, (size.w, size.h), Shape::Pane, Bar::Full, None);
        }
        Windows::layout_of(theme, &self.window, shape).with_tabs(theme, row)
    }

    /// Where the parts of the frame are in the pixels of a screen at
    /// `zoom`, laid out from `theme`, the theme in those pixels: the
    /// surface is as many pixels as its program draws for that zoom.
    fn laid_for(&self, theme: &Theme, zoom: Zoom) -> Layout {
        let layout = &self.layout;
        if zoom.is_one() {
            return *layout;
        }
        let surface = layout.surface;
        // The region is kept from the frame's corner, and asked for
        // from the surface's.
        let region = layout.region.map(|region| zoom.rect(region.moved(-surface.x, -surface.y)));
        let glass = layout.glass.map_or(0, |glass| zoom.pixels(glass.h));
        Layout::of(theme, zoom.size((surface.w, surface.h)), layout.shape, layout.bar, region)
            .extended(glass)
            .with_tabs_of(layout, zoom)
    }

    /// Draws the strips anew if they do not show the frame already as
    /// it is to look on a screen at `zoom`: of the window the person
    /// works in or not, with its app's icon of `icons`, its buttons as far
    /// lit as they are and `pressed` held down. Returns whether they were
    /// drawn.
    fn draw(
        &mut self,
        dress: &Dress,
        icons: &mut Icons,
        zoom: Zoom,
        active: bool,
        pressed: Option<Button>,
    ) -> bool {
        let theme = dress.theme.zoomed(zoom);
        let layout = self.laid_for(&theme, zoom);
        let (elevated, developed, lit) = (self.elevated, self.developed, self.lit);
        // The close button closes every tab: its dot is for any of them.
        let any =
            self.tabs.as_ref().is_some_and(|bar| bar.tabs().iter().any(|(_, edited)| *edited));
        let edited = any || self.edited();
        let (opens, kept) = {
            let own = TitleBar::of(&self.window);
            (own.hints().opens, own.above())
        };
        let icon = self.launcher.as_ref().and_then(|app| icons.show(app, theme.icon_side, false));
        let title = self.title_shown();
        let before = self.shown.as_ref();
        let framed = before.is_some_and(|shown| {
            shown.zoom == zoom && shown.drawn == layout && shown.active == active
        });
        let titled = before.is_some_and(|shown| shown.title == *title);
        let beside_as_before = before.is_some_and(|shown| {
            shown.acting == self.acting
                && shown.icon == icon
                && shown.edited == edited
                && shown.opens == opens
                && shown.kept == kept
                && shown.lit == lit
                && shown.pressed == pressed
                && shown.tabs == self.tabs
        });
        if framed && titled && beside_as_before {
            return false;
        }
        let (title, acting) = (title.into_owned(), named(self.acting.as_ref()));
        let tabs = self.tabs.as_ref().map(tabs::Bar::drawn);
        let look = Look {
            title: &title,
            acting,
            active,
            icon: icon.as_deref(),
            elevated,
            developed,
            edited,
            opens,
            kept,
            lit,
            pressed,
            tabs: self.tabs.as_ref().zip(tabs.as_deref()).map(|(bar, tabs)| bar.shown(tabs)),
        };
        let anew = match (framed, beside_as_before) {
            (false, _) => Anew::Frame,
            // The mark of an AI client follows the title.
            (true, true) if acting.is_none() && tabs.is_none() => Anew::Title,
            (true, _) => Anew::Bar,
        };
        let mark = window_frame::draw::mark_at(&theme, &*dress.letters, &layout, &look);
        let title_at = window_frame::draw::title_at(&theme, &*dress.letters, &layout, &look);
        (self.zoom, self.drawn) = (zoom, layout);
        // What lay beneath the strips of a frame of glass lies there
        // until it is looked at again ([`Windows::glaze`]), unless the
        // strips are others now.
        if self.beneath.len() != layout.strips().len() {
            self.beneath.clear();
        }
        let pictures = (&mut self.strips, self.beneath.as_slice());
        draw_strips(pictures, zoom, &theme, &*dress.letters, &layout, &look, anew);
        if !framed {
            self.draw_under(&theme, active);
            let look = Look {
                title: "",
                acting: None,
                active,
                icon: None,
                elevated,
                developed,
                edited: false,
                opens: false,
                kept: false,
                lit: Lit::NONE,
                pressed: None,
                tabs: None,
            };
            let rects = layout.halo();
            self.halo.resize_with(rects.len(), Picture::default);
            for (part, rect) in self.halo.iter_mut().zip(rects) {
                part.draw(zoom, rect, |canvas| {
                    window_frame::draw::halo(&theme, &layout, &look, canvas);
                });
            }
        }
        (self.mark, self.title_at) = (self.in_points(mark), self.in_points(title_at));
        let acting = self.acting.clone();
        self.shown = Some(Shown {
            zoom,
            drawn: layout,
            title,
            acting,
            icon,
            active,
            edited,
            opens,
            kept,
            lit,
            pressed,
            tabs: self.tabs.clone(),
        });
        true
    }

    /// What lies beneath the strips of the frame is `beneath` now: the
    /// strips, and the bar under a shared bar's region, are drawn
    /// again over it, as they last were in all else.
    fn lay_over(&mut self, dress: &Dress, beneath: Vec<Beneath>) {
        self.beneath = beneath;
        let Some(shown) = &self.shown else { return };
        let (zoom, active) = (shown.zoom, shown.active);
        let theme = dress.theme.zoomed(zoom);
        let tabs = shown.tabs.as_ref().map(tabs::Bar::drawn);
        let look = Look {
            title: &shown.title,
            acting: named(shown.acting.as_ref()),
            active,
            icon: shown.icon.as_deref(),
            elevated: self.elevated,
            developed: self.developed,
            edited: shown.edited,
            opens: shown.opens,
            kept: shown.kept,
            lit: shown.lit,
            pressed: shown.pressed,
            tabs: shown.tabs.as_ref().zip(tabs.as_deref()).map(|(bar, tabs)| bar.shown(tabs)),
        };
        let pictures = (&mut self.strips, self.beneath.as_slice());
        draw_strips(pictures, zoom, &theme, &*dress.letters, &shown.drawn, &look, Anew::Frame);
        self.draw_under(&theme, active);
    }

    /// Draws the frame under the parts of the surface that lie over it
    /// ([`Layout::over_frame`]) from `theme`, the theme in the pixels the
    /// frame is drawn for, of the window the person works in or not.
    fn draw_under(&mut self, theme: &Theme, active: bool) {
        let (zoom, layout) = (self.zoom, self.drawn);
        // The fill is the same whatever the title and the buttons are.
        let look = Look {
            title: "",
            acting: None,
            active,
            icon: None,
            elevated: self.elevated,
            developed: self.developed,
            edited: false,
            opens: false,
            kept: false,
            lit: Lit::NONE,
            pressed: None,
            tabs: None,
        };
        // What lies beneath the first strip is known for these too
        // ([`Framed::bands`]).
        let beneath = self.beneath.first();
        let parts: Vec<Rect> = layout.over_frame().collect();
        self.under.resize_with(parts.len(), Picture::default);
        for (part, rect) in self.under.iter_mut().zip(parts) {
            part.draw(zoom, rect, |canvas| match beneath {
                Some(beneath) => {
                    window_frame::draw::under_region_over(theme, &layout, &look, beneath, canvas);
                }
                None => window_frame::draw::under_region(theme, &layout, &look, canvas),
            });
        }
    }
}

/// How much of a frame looks different from what its strips show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anew {
    Frame,
    /// Its title bar alone, which is in the first strip: the others show
    /// neither the title, nor the mark beside it, nor a button.
    Bar,
    /// The title alone.
    Title,
}

/// Draws the strips of the frame of `layout` as `look` has it, each a
/// picture of `strips` for a screen at `zoom`, from `theme`, the theme
/// in that screen's pixels: over what lies beneath it, for a frame of
/// glass of which that is known. What stays as it was drawn before, by
/// `anew`, is not drawn again.
fn draw_strips(
    (strips, beneath): (&mut Vec<Picture>, &[Beneath]),
    zoom: Zoom,
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
    anew: Anew,
) {
    let rects = layout.strips();
    strips.resize_with(rects.len(), Picture::default);
    for (at, (strip, rect)) in strips.iter_mut().zip(rects).enumerate() {
        let draw = |canvas: &mut Canvas<'_>| match beneath.get(at) {
            Some(beneath) => {
                window_frame::draw::frame_over(theme, letters, layout, look, beneath, canvas);
            }
            None => window_frame::draw::frame(theme, letters, layout, look, canvas),
        };
        match (at, anew) {
            (_, Anew::Frame) | (0, Anew::Bar) => strip.draw(zoom, rect, draw),
            (0, Anew::Title) => {
                if let Some(part) = window_frame::draw::title_part(theme, layout) {
                    strip.draw_part(part, draw);
                }
            }
            (_, Anew::Bar | Anew::Title) => {}
        }
    }
}

/// The size of the surface of a window of `shape` whose frame's box is
/// `frame` and whose title bar is `bar`'s: a pixel each way at the
/// least.
fn inside(theme: &Theme, shape: Shape, bar: Bar, frame: Size<i32, Logical>) -> Size<i32, Logical> {
    let (width, height) = Margins::of(theme, shape, bar).within((frame.w, frame.h));
    Size::from((width.max(1), height.max(1)))
}

/// The windows.
#[derive(Debug, Default)]
pub struct Windows {
    /// What says in a test whether a process is paused, in the kernel's place.
    pub stands_still: Option<fn(u64) -> bool>,
    /// What the frames are drawn with, which every turn borrows.
    dress: Rc<Dress>,
    /// Whether what changes on the desktop changes at once, with
    /// nothing fading on the way (windowd.json(5), `look.motion`).
    pub still: bool,
    /// The windows that show, in their order from back to front, and
    /// the screens.
    pub space: Space<Window>,
    /// Every window a program has drawn, minimized ones too.
    framed: Vec<Framed>,
    /// Where on the desktop the keyboard on the screen is, while it shows.
    keyboard: Option<Rectangle<i32, Logical>>,
    /// How many windows have shown, for the step of the next.
    shown: i32,
    /// The number of the last one, or 0 for none ([`Windows::next_number`]).
    numbered: u64,
    /// Counts the times a window was given the keyboard.
    uses: u64,
    /// Each screen's desktops, and where the zones of each meet.
    desks: Desks,
    /// Whether every screen goes to its desktop of the same place when one
    /// does (windowd.json(5), `windows.desktops_together`).
    pub together: bool,
    /// What the desktop's panels keep of each screen, by the screen's
    /// name ([`work`]): a screen they keep nothing of has no entry.
    reserved: BTreeMap<String, Reserved>,
    /// The screen that shows larger than it is, by its name, and the
    /// zoom that what is windowd's own is drawn for on it meanwhile.
    enlarged: Option<(String, Zoom)>,
    /// The applications whose windows' contents the person hides in
    /// previews.
    pub hidden: BTreeSet<String>,
    /// The applications whose windows they keep out of what apps record and
    /// share.
    pub kept_out: BTreeSet<String>,
    /// The window in which the person was typing a password as they were to
    /// mark a picture for an AI client: none, if they were not.
    pub with_secret: Option<Window>,
    /// The windows that an app captures, each with what the renderer knows
    /// the four sides of the line around it by.
    pub shared: Vec<(Window, [Id; 4])>,
    /// Which windows share a frame, what the person does with the bar of
    /// tabs of one, and whether such a bar goes from right to left.
    tabs: tabs::sets::Sets<Window>,
    touch: Option<(Window, tabs::Touch)>,
    mirrored: bool,
    /// Which windows are side by side as one.
    groups: groups::Groups,
    /// What was arranged of each screen, by the screen's name.
    arranged: BTreeMap<String, arrange::Arranged>,
    /// What has windows elsewhere than in their own places ([`views`]).
    pub views: views::Views,
    /// The icons of the apps that have windows.
    icons: Icons,
}

impl Windows {
    /// The sizes and colours of the frames.
    pub fn theme(&self) -> &Theme {
        &self.dress.theme
    }

    /// What windowd's own things are drawn with. A clone shares it, so each
    /// turn may take one.
    pub fn dress(&self) -> &Rc<Dress> {
        &self.dress
    }

    /// Has the frames drawn with `dress` from now on. Every frame is
    /// drawn again when the windows are next looked over, and is laid
    /// out for the theme's sizes now: its corner stays where it is. The
    /// program of a window that fills a screen or a zone is asked to
    /// draw it at the size that fills it inside the new frame.
    pub fn dress_in(&mut self, dress: Dress) {
        self.dress = Rc::new(dress);
        self.views.cleared.look_changed();
        let theme = self.dress.theme;
        for index in 0..self.framed.len() {
            let framed = &mut self.framed[index];
            framed.shown = None;
            framed.plate.forget();
            // What lay beneath a frame of glass is looked at again,
            // and no other frame is drawn over anything.
            (framed.beneath, framed.seen) = (Vec::new(), None);
            let before = framed.layout;
            framed.layout = framed.laid(&theme, before.shape);
            if framed.layout == before {
                continue;
            }
            let shape = match framed.fills() {
                Fills::Nothing => None,
                Fills::Screen => Some(Shape::Full),
                Fills::All => Some(Shape::Maximized),
                Fills::Zone(_) => Some(Shape::Normal),
            };
            if let (Some(shape), Some(toplevel)) = (shape, framed.window.toplevel()) {
                let bar = TitleBar::of(&framed.window).told();
                let size = framed.size_in(&theme, shape, bar, framed.fills.size);
                toplevel.with_pending_state(|state| state.size = Some(size));
                toplevel.send_pending_configure();
            }
            self.put(index);
        }
        self.settle_every_pane();
    }

    /// `window` with its frame.
    pub fn framed(&self, window: &Window) -> Option<&Framed> {
        self.framed.iter().find(|framed| framed.window == *window)
    }

    fn framed_mut(&mut self, window: &Window) -> Option<&mut Framed> {
        self.framed.iter_mut().find(|framed| framed.window == *window)
    }

    /// The window whose own surface is `surface`.
    pub fn of_surface(&self, surface: &WlSurface) -> Option<&Window> {
        let has = |framed: &&Framed| framed.window.wl_surface().is_some_and(|its| *its == *surface);
        self.framed.iter().find(has).map(|framed| &framed.window)
    }

    /// The windows that show, from the front to the back.
    pub fn stacked(&self) -> impl Iterator<Item = &Framed> {
        self.space.elements().rev().filter_map(|window| self.framed(window))
    }

    /// Every window, the one that last had the keyboard first.
    pub fn by_use(&self) -> Vec<&Framed> {
        let mut all: Vec<&Framed> = self.framed.iter().collect();
        all.sort_by_key(|framed| core::cmp::Reverse(framed.used));
        all
    }

    /// The windows of the desktop at `desk` of the screen named `screen`
    /// that are not minimized, from the front to the back: as they lie
    /// over one another, or will once the desktop shows
    /// ([`Windows::desk`]).
    pub fn of_desk(&self, screen: &str, desk: usize) -> Vec<&Framed> {
        let mut all: Vec<&Framed> = if self.shown_desk(screen) == desk {
            self.stacked().collect()
        } else {
            let mut all = self.by_use();
            all.sort_by_key(|framed| !self.kept_above(&framed.window));
            all
        };
        all.retain(|framed| {
            framed.screen == screen
                && (framed.desk == desk || framed.everywhere())
                && !framed.minimized
                && !framed.behind
        });
        all
    }

    /// The windows of the desktops that show, minimized ones too, the
    /// one that last had the keyboard first: what the list of windows
    /// holds.
    pub fn listed(&self) -> Vec<&Framed> {
        let mut listed = self.by_use();
        listed.retain(|framed| !framed.behind && self.on_shown_desk(framed));
        listed
    }

    /// The desktops of the screen named `screen`.
    fn row(&self, screen: &str) -> Row {
        self.desks.row(screen)
    }

    /// Each screen's desktops, and what there is of each.
    pub fn desks(&self) -> &Desks {
        &self.desks
    }

    /// Calls the desktop at `desk` of the screen named `screen` by `name`
    /// ([`Desks::call`]).
    pub fn call_desk(&mut self, screen: &str, desk: usize, name: &str) {
        self.desks.call(screen, desk, name);
    }

    /// Has the screens' desktops be `desks`, before any window shows:
    /// as they were under the window server this one was started in
    /// the place of (ADR 0848).
    pub fn set_desks(&mut self, desks: Desks) {
        debug_assert!(self.framed.is_empty(), "the desktops are laid before any window shows");
        self.desks = desks;
    }

    /// Whether the desktop `framed` is on is the one its screen shows.
    fn on_shown_desk(&self, framed: &Framed) -> bool {
        framed.everywhere() || self.row(&framed.screen).shown() == framed.desk
    }

    /// The name of the screen the place `at` is on, or of the first.
    pub fn screen_name_at(&self, at: Point<f64, Logical>) -> Option<String> {
        let under = self.space.output_under(at).next();
        under.or_else(|| self.space.outputs().next()).map(Output::name)
    }

    /// The window at `index` is on the desktop that shows of the
    /// screen most of it is on, if that is another screen than it was
    /// on.
    fn join(&mut self, index: usize) {
        let screens = self.screens();
        let Some((name, _)) = most_of(&screens, Windows::on(&self.framed[index])) else { return };
        if self.framed[index].screen != *name {
            let desk = self.row(name).shown();
            let framed = &mut self.framed[index];
            (framed.screen, framed.desk) = (name.clone(), desk);
        }
    }

    /// Changes the desktops of the screen named `screen` as `change` says.
    /// The window `along`, if it is on that screen, is then on the desktop
    /// that shows. Returns where the desktops are then, and whether another
    /// one shows, or `None` if nothing changed ([`Row::change`]).
    pub fn desk(
        &mut self,
        screen: &str,
        change: Desk,
        along: Option<&Window>,
    ) -> Option<(Moved, bool)> {
        // A window goes along with the windows fastened to it, or the
        // window it is fastened to, and their dialogs.
        let mut along = along.map_or_default(|window| self.family_of(&self.holder(window)));
        along.extend(self.everywhere_on(screen));
        let before = self.row(screen);
        let showed: Vec<Window> =
            self.space.elements().filter(|window| self.is_on(window, screen)).cloned().collect();
        let mut row = before;
        let moved = row.change(change)?;
        for framed in self.framed.iter_mut().filter(|framed| framed.screen == screen) {
            framed.desk = moved.now(framed.desk);
            if along.contains(&framed.window) {
                framed.desk = row.shown();
            }
        }
        self.desks.follow(screen, row, moved);
        // The windows that show now are over one another as they were
        // last used.
        let mut order: Vec<usize> =
            (0..self.framed.len()).filter(|index| self.framed[*index].screen == screen).collect();
        order.sort_by_key(|index| self.framed[*index].used);
        for index in order {
            self.put(index);
            let window = self.framed[index].window.clone();
            if self.space.element_location(&window).is_some() {
                self.space.raise_element(&window, false);
            }
        }
        self.restack();
        let another = row.numbers()[row.shown()] != before.numbers()[before.shown()];
        if another {
            self.slide(screen, &before, &showed);
        }
        Some((moved, another))
    }

    /// Whether `window` is on the screen named `screen`.
    fn is_on(&self, window: &Window, screen: &str) -> bool {
        self.framed(window).is_some_and(|framed| framed.screen == screen)
    }

    /// Whether `window` shows: it is not minimized nor behind another tab,
    /// and on a desktop that shows.
    pub fn showing(&self, window: &Window) -> bool {
        let held = |framed: &Framed| framed.minimized || framed.behind;
        self.framed(window).is_some_and(|framed| !held(framed) && self.on_shown_desk(framed))
            && !self.is_put_away(window)
    }

    /// The window last used of those that show on the screen named
    /// `screen`.
    pub fn last_used_on(&self, screen: &str) -> Option<Window> {
        let shows = |framed: &&Framed| framed.screen == screen && self.showing(&framed.window);
        self.by_use().into_iter().find(shows).map(|framed| framed.window.clone())
    }

    /// Whether the person has used a window of the program of `window`.
    pub fn is_of_used(&self, window: &Window) -> bool {
        let client = |window: &Window| Resource::client(&*window.wl_surface()?);
        let Some(its) = client(window) else { return false };
        let used =
            |framed: &Framed| framed.had_keys && client(&framed.window).as_ref() == Some(&its);
        self.framed.iter().any(used)
    }

    /// `window`, and the windows it is a dialog of, the nearest first.
    fn with_parents<'a>(&'a self, window: &'a Window) -> impl Iterator<Item = &'a Window> {
        std::iter::successors(Some(window), |window| self.parent(window))
    }

    /// Whether `window` is told to no other program: its program says
    /// it is private, or the person hides the contents of its application's
    /// windows, or either is so of a window it is a dialog of.
    pub fn private(&self, window: &Window) -> bool {
        let hidden = |window: &Window| {
            !self.hidden.is_empty()
                && window.toplevel().is_some_and(|toplevel| self.hidden.contains(&app_of(toplevel)))
        };
        self.with_parents(window)
            .any(|window| TitleBar::of(window).hints().private || hidden(window))
    }

    /// Whether the person keeps `window` out of what apps record and share:
    /// the windows of its application, or of one that it is a dialog of.
    pub fn kept_out(&self, window: &Window) -> bool {
        let its = |window: &Window| {
            window.toplevel().is_some_and(|toplevel| self.kept_out.contains(&app_of(toplevel)))
        };
        !self.kept_out.is_empty() && self.with_parents(window).any(its)
    }

    /// Whether `window`, which shows for the first time, takes the
    /// keyboard from `has`, the window that has it. A window kept above
    /// does not take it by itself from one that is not, unless it is a
    /// dialog of that window (ADR 1055).
    pub fn takes_keys_as_it_shows(&self, window: &Window, has: Option<&Window>) -> bool {
        let Some(has) = has.filter(|has| self.showing(has)) else { return true };
        !self.kept_above(window)
            || self.kept_above(has)
            || self.with_parents(window).any(|of| of == has)
    }

    /// Asks the program of `window`, which fills a screen's area or a
    /// zone, for the size that does so as its ratio and limits are now.
    pub fn reshape(&mut self, window: &Window) {
        let theme = self.dress.theme;
        let Some(framed) = self.framed_mut(window) else { return };
        let shape = match framed.fills() {
            Fills::All => Shape::Maximized,
            Fills::Zone(_) => Shape::Normal,
            Fills::Nothing | Fills::Screen => return,
        };
        let bar = TitleBar::of(window).told();
        let size = framed.size_in(&theme, shape, bar, framed.fills.size);
        if let Some(toplevel) = framed.window.toplevel() {
            toplevel.with_pending_state(|state| state.size = Some(size));
            toplevel.send_pending_configure();
        }
    }

    /// The desktop that shows of the screen named `screen`, by its place.
    pub fn shown_desk(&self, screen: &str) -> usize {
        self.row(screen).shown()
    }

    /// Whether the desktop of the number `number` shows on the screen named
    /// `screen`, which is there.
    pub fn shows_desk(&self, (screen, number): &(String, u32)) -> bool {
        let there = self.space.outputs().any(|output| output.name() == *screen);
        let row = self.row(screen);
        there && row.place_of(*number) == Some(row.shown())
    }

    /// The window in front.
    pub fn front(&self) -> Option<Window> {
        self.space.elements().next_back().cloned()
    }

    /// The screens, in the order they were shown on.
    pub fn screens(&self) -> Vec<Screen> {
        let named = |screen: &Output| Some((screen.name(), self.space.output_geometry(screen)?));
        self.space.outputs().filter_map(named).collect()
    }

    /// The screen whose area of the desktop is `area`.
    pub fn output_of(&self, area: Rectangle<i32, Logical>) -> Option<&Output> {
        self.space.outputs().find(|screen| self.space.output_geometry(screen) == Some(area))
    }

    /// The magnifier shows the screen of the name `enlarged.0` so
    /// much larger that it is as a screen of the zoom `enlarged.1`, or
    /// none for `None`: the frames on it, and the boxes windowd shows
    /// there, are drawn for those pixels from now on (ADR 0886).
    /// Nothing of where they are changes, and no program is told.
    /// Returns whether that is a change.
    pub fn draw_for(&mut self, enlarged: Option<(&str, Zoom)>) -> bool {
        let before = self.enlarged.as_ref().map(|(name, zoom)| (name.as_str(), *zoom));
        if before == enlarged {
            return false;
        }
        self.enlarged = enlarged.map(|(name, zoom)| (name.to_owned(), zoom));
        true
    }

    /// The zoom that what is windowd's own is drawn for on `screen`:
    /// the screen's, unless the magnifier shows it larger.
    fn drawn_for(&self, screen: &Output) -> Zoom {
        match &self.enlarged {
            Some((name, zoom)) if *name == screen.name() => *zoom,
            _ => zoom_of(screen),
        }
    }

    /// The zoom of the screen that `framed` is on, whatever the magnifier
    /// makes of it.
    pub fn zoom_under(&self, framed: &Framed) -> Zoom {
        let on = most_of(&self.screens(), Windows::on(framed)).map(|(_, area)| *area);
        let screen = on.and_then(|area| self.output_of(area));
        screen.map_or(framed.zoom(), zoom_of)
    }

    /// The zoom each screen's frames are drawn for, and its area of the
    /// desktop. This is asked for with every turn: it copies no name.
    fn zoomed(&self) -> Vec<(Zoom, Rectangle<i32, Logical>)> {
        let on = |screen| Some((self.drawn_for(screen), self.space.output_geometry(screen)?));
        self.space.outputs().filter_map(on).collect()
    }

    /// Each screen's name and the zoom its frames are drawn for.
    pub fn zooms(&self) -> Vec<(String, Zoom)> {
        self.space.outputs().map(|screen| (screen.name(), self.drawn_for(screen))).collect()
    }

    /// The work area and the zoom of the screen the place `at` is on,
    /// or of the first: what a box windowd shows there is placed in and
    /// drawn for.
    pub fn on_at(&self, at: Point<f64, Logical>) -> On {
        let under = self.space.output_under(at).next();
        let screen = under.or_else(|| self.space.outputs().next());
        (self.work_at(at), screen.map_or(Zoom::ONE, |screen| self.drawn_for(screen)))
    }

    /// The work area of the screen most of `area` is on, or of the
    /// first.
    fn work_under(&self, area: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        most_of(&self.screens(), area).map_or_default(|screen| self.work_of(screen))
    }

    /// The screen most of `window` is on: the one whose zoom it is
    /// drawn at and whose refreshes it follows.
    pub fn main_screen(&self, window: &Window) -> Option<&Output> {
        let framed = self.framed(window)?;
        let screens = self.screens();
        let (name, _) = most_of(&screens, Windows::on(framed))?;
        self.space.outputs().find(|screen| screen.name() == *name)
    }

    /// Tells the program of `window` the zoom and the turn of the
    /// screen most of the window is on, for it to draw the window's
    /// surfaces and its popups' so.
    pub fn tell(&self, window: &Window) {
        let Some(screen) = self.main_screen(window) else { return };
        window.with_surfaces(|surface, states| told(surface, states, screen));
        let Some(surface) = window.wl_surface() else { return };
        for (popup, _) in PopupManager::popups_for_surface(&surface) {
            tell(popup.wl_surface(), screen);
        }
    }

    /// Tells every window's program so.
    pub fn tell_all(&self) {
        self.framed.iter().for_each(|framed| self.tell(&framed.window));
    }

    /// Tells the program of `surface`, which shows at `at` or is about
    /// to, the zoom and the turn of the screen there, or of the first.
    pub fn tell_at(&self, surface: &WlSurface, at: Point<f64, Logical>) {
        let under = self.space.output_under(at).next();
        if let Some(screen) = under.or_else(|| self.space.outputs().next()) {
            tell(surface, screen);
        }
    }

    /// The area a window fills or is on most of: what it is carried
    /// from when the screens change.
    fn on(framed: &Framed) -> Rectangle<i32, Logical> {
        if framed.fills() == Fills::Nothing { framed.frame() } else { framed.fills }
    }

    /// The screens were `before` and are others now. A window on a
    /// screen that has another area is as far across and down it as it
    /// was, and fills it if it did. A window on a screen that went is
    /// carried so to the nearest screen there is, and back when its
    /// screen is there again (ADR 0725).
    pub fn screens_changed(&mut self, before: &[Screen]) {
        let now = self.screens();
        // With no screen, every window waits where it is for one.
        if now.is_empty() || now == before {
            return;
        }
        let areas: Vec<Rectangle<i32, Logical>> = now.iter().map(|(_, area)| *area).collect();
        let area_of = |screens: &[Screen], name: &str| {
            screens.iter().find(|(other, _)| other == name).map(|(_, area)| *area)
        };
        for index in 0..self.framed.len() {
            let framed = &self.framed[index];
            let back = framed.home.as_ref().and_then(|home| {
                let gone = area_of(before, &home.screen).is_none();
                Some((home, area_of(&now, &home.screen).filter(|_| gone)?))
            });
            if let Some((home, area)) = back {
                let at = home.at.map(|at| layout::across(home.area, area, at));
                let from = most_of(before, Windows::on(framed)).map_or(area, |(_, was)| *was);
                let desk = self.row(&home.screen).nearest(home.desk);
                self.carry(index, from, area);
                self.place(index, at);
                // On its screen again, it is on the desktop it was on.
                self.join(index);
                self.framed[index].desk = desk;
                self.put(index);
                self.framed[index].home = None;
                continue;
            }
            let Some((name, was)) = most_of(before, Windows::on(framed)) else { continue };
            match area_of(&now, name) {
                Some(area) => self.carry(index, *was, area),
                None => {
                    let Some(nearest) = layout::nearest(*was, &areas) else { continue };
                    let at = if framed.maximized() { framed.restore.at } else { Some(framed.at) };
                    let home = Home { screen: name.clone(), area: *was, at, desk: framed.desk };
                    self.carry(index, *was, areas[nearest]);
                    self.framed[index].home.get_or_insert(home);
                }
            }
        }
    }

    /// Has the corner of the frame of the window at `index` be at
    /// `at`, or a maximized window go there when it is restored.
    fn place(&mut self, index: usize, at: Option<Point<i32, Logical>>) {
        let framed = &mut self.framed[index];
        if framed.maximized() {
            framed.restore.at = at;
        } else if let (true, Some(back), Some(at)) = (framed.full, &mut framed.back, at) {
            back.at = at;
        } else if let Some(at) = at {
            if let Some(resize) = &mut framed.resize {
                resize.moved(at - framed.at);
            }
            framed.at = at;
        }
    }

    /// Carries the window at `index` from the screen whose area is or
    /// was `from` to the one whose area is `to`: as far across and
    /// down it, and filling it if it filled the other. A window that
    /// fills nothing and has not been moved since it was last carried
    /// is as far across and down as it was before that ([`Came`]).
    fn carry(&mut self, index: usize, from: Rectangle<i32, Logical>, to: Rectangle<i32, Logical>) {
        if from == to {
            return;
        }
        let framed = &mut self.framed[index];
        if framed.fills() == Fills::Nothing {
            // From where it was before the changes that put it here,
            // unless it has been moved since.
            let here = Came { area: from, at: framed.at, put: framed.at };
            let came = framed.came.filter(|came| came.put == framed.at).unwrap_or(here);
            let at = layout::across(came.area, to, came.at);
            let at = self.reachable_on(self.work_in(to), at, self.framed[index].layout.frame.w);
            self.place(index, Some(at));
            let framed = &mut self.framed[index];
            framed.came = (to != came.area).then_some(Came { put: framed.at, ..came });
        } else {
            framed.restore.at = framed.restore.at.map(|at| layout::across(from, to, at));
            if let Some(back) = &mut framed.back {
                back.at = layout::across(from, to, back.at);
            }
            self.refit(index, to);
        }
        self.put(index);
    }

    /// Where the zones meet on the desktop at `desk` of the screen
    /// named `screen`.
    fn splits_of(&self, screen: &str, desk: usize) -> Splits {
        self.desks.splits.get(&(screen.to_owned(), desk)).copied().unwrap_or_default()
    }

    /// The area of `zone` in the work area of the screen whose area is
    /// `screen`, for the window at `index`: by the splits of the desktop it is on if
    /// that is its screen, and of the one that shows there otherwise.
    fn zone_area(
        &self,
        index: usize,
        screen: Rectangle<i32, Logical>,
        zone: Zone,
    ) -> Rectangle<i32, Logical> {
        let framed = &self.framed[index];
        let screens = self.screens();
        let name = screens.iter().find(|(_, area)| *area == screen).map(|(name, _)| name.as_str());
        let splits = match name {
            Some(name) if name == framed.screen => self.splits_of(name, framed.desk),
            Some(name) => self.splits_of(name, self.row(name).shown()),
            None => Splits::default(),
        };
        splits.area(self.work_in(screen), zone)
    }

    /// Has `window` fill `fills` of the screen most of it is on: the
    /// whole of it, a zone, or what it did before it filled either. An
    /// attached dialog fills nothing: the window it is fastened to does.
    pub fn fill(&mut self, window: &Window, fills: Fills) {
        let window = &self.holder(window);
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return;
        };
        self.join(index);
        let screens = self.screens();
        if let Some(screen) = most_of(&screens, Windows::on(&self.framed[index])) {
            self.fill_on(index, screen, fills);
        }
    }

    /// Has the window at `index` fill `fills` of `screen`. A window
    /// that is full screen stays so unless it is to be as it was.
    fn fill_on(&mut self, index: usize, screen: &Screen, fills: Fills) {
        if self.framed[index].full && fills != Fills::Nothing {
            return;
        }
        match fills {
            Fills::Screen => self.full_on(index, screen),
            Fills::All => self.maximize_on(index, self.work_of(screen)),
            Fills::Zone(zone) => {
                self.snap_on(index, screen, zone);
                self.enter_group(index);
            }
            Fills::Nothing => {
                let window = self.framed[index].window.clone();
                self.restore(&window);
            }
        }
    }

    /// Snaps the window at `index` to `zone` of `screen`: its frame is
    /// at the zone's corner, and its program is asked to draw it at the
    /// zone's size (ADR 0727).
    fn snap_on(&mut self, index: usize, screen: &Screen, zone: Zone) {
        let theme = self.dress.theme;
        let (name, work) = (&screen.0, self.work_of(screen));
        // On another screen than its own, it is on the desktop that
        // shows there.
        let framed = &self.framed[index];
        let desk = if framed.screen == *name { framed.desk } else { self.row(name).shown() };
        let fills = self.splits_of(name, desk).area(work, zone);
        let framed = &mut self.framed[index];
        let Some(toplevel) = framed.window.toplevel() else { return };
        if framed.fills() == Fills::Nothing {
            framed.restore = Restore { at: Some(framed.at), frame: Some(framed.frame().size) };
        }
        (framed.screen, framed.desk) = (name.clone(), desk);
        (framed.zone, framed.fills, framed.resize) = (Some(zone), fills, None);
        let bar = TitleBar::of(&framed.window).told();
        let size = framed.size_in(&theme, Shape::Normal, bar, fills.size);
        toplevel.with_pending_state(|state| {
            state.states.unset(State::Maximized);
            state.states.unset(State::Resizing);
            tiled(&mut state.states, Some(zone));
            state.size = Some(size);
        });
        toplevel.send_pending_configure();
        // A window that was maximized goes there once its program has
        // drawn it with a frame's sides again.
        if framed.layout.shape == Shape::Normal {
            framed.at = framed.filled_at();
            self.put(index);
        }
    }

    /// Which edges of the screen whose area is `screen` no other screen
    /// lies beyond at the place `at`.
    fn outer(&self, screen: Rectangle<i32, Logical>, at: Point<f64, Logical>) -> Outer {
        let (left, top) = (f64::from(screen.loc.x), f64::from(screen.loc.y));
        let (right, bottom) = (left + f64::from(screen.size.w), top + f64::from(screen.size.h));
        let none_at = |x: f64, y: f64| self.space.output_under((x, y)).next().is_none();
        Outer {
            left: none_at(left - 1.0, at.y),
            right: none_at(right, at.y),
            top: none_at(at.x, top - 1.0),
            bottom: none_at(at.x, bottom),
        }
    }

    /// What a window that is dragged by its title bar fills if it is
    /// let go with the pointer at `at`, and the area of that: `None`
    /// away from the edges of the desktop.
    pub fn dropped_at(&self, at: Point<f64, Logical>) -> Option<(Fills, Rectangle<i32, Logical>)> {
        let screen = self.space.output_under(at).next()?;
        let area = self.space.output_geometry(screen)?;
        let fills = zones::dragged_to(area, at, self.outer(area, at));
        // The edges are the screen's own, and what fills it is in the
        // work area.
        let on = (screen.name(), area);
        let (name, work) = (&on.0, self.work_of(&on));
        let filled = match fills {
            Fills::Nothing => return None,
            Fills::Screen => area,
            Fills::All => work,
            Fills::Zone(zone) => self.splits_of(name, self.row(name).shown()).area(work, zone),
        };
        Some((fills, filled))
    }

    /// Where `window` goes when it is restored: where it is, for one
    /// that fills nothing of its screen.
    pub fn restores_to(&self, window: &Window) -> Option<Restore> {
        let framed = self.framed(window)?;
        Some(match framed.fills() {
            Fills::Nothing => Restore { at: Some(framed.at), frame: Some(framed.frame().size) },
            _ => framed.restore,
        })
    }

    /// `window` was let go with the pointer at `at` after it was
    /// dragged by its title bar from where `was` says: it fills `fills`
    /// of the screen there, and goes back to there when it is restored.
    pub fn drop_at(
        &mut self,
        window: &Window,
        at: Point<f64, Logical>,
        fills: Fills,
        was: Option<Restore>,
    ) {
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return;
        };
        let screens = self.screens();
        let Some(screen) = screens.iter().find(|(_, area)| area.to_f64().contains(at)) else {
            return;
        };
        self.fill_on(index, screen, fills);
        if let Some(was) = was {
            self.framed[index].restore = was;
        }
    }

    /// The edge `edge` of `window` is taken hold of. If the window is
    /// snapped and the edge lies where its zone meets the others, a
    /// drag of it moves the splits of its screen's desktop: every
    /// snapped window there with a side along them is resized, paced by
    /// its program as a resize is, until [`Windows::split_done`].
    pub fn split_from(&mut self, window: &Window, edge: Edge) -> Option<Split> {
        let framed = self.framed(window).filter(|framed| !framed.full)?;
        let zone = framed.zone.filter(|zone| zone.meets_at(edge))?;
        let (screen, desk) = (framed.screen.clone(), framed.desk);
        let area =
            self.screens().iter().find(|(name, _)| *name == screen).map(|on| self.work_of(on))?;
        let split = Split {
            across: (edge.left() || edge.right()).then(|| zone.divider(edge)),
            down: zone.side().filter(|_| edge.top() || edge.bottom()),
            from: self.splits_of(&screen, desk).meet(
                area,
                zone.divider(edge),
                zone.side().unwrap_or(Side::Left),
            ),
            screen,
            desk,
        };
        for index in self.along(&split) {
            let framed = &mut self.framed[index];
            let Some(zone) = framed.zone else { continue };
            let content = framed.window.geometry().size;
            let edge = zone.moved_edge(split.across.unwrap_or(Divider::Sides));
            framed.resize = Some(Resize::new(edge, framed.frame(), content));
        }
        Some(split)
    }

    /// The windows that show snapped on the desktop `split` is of and
    /// have a side along the splits it moves.
    fn along(&self, split: &Split) -> Vec<usize> {
        let lies = |framed: &Framed| {
            (framed.screen == split.screen && framed.desk == split.desk && !framed.minimized)
                && framed.layout.shape == Shape::Normal
                && framed.zone.is_some_and(|zone| split.moves(zone))
        };
        (0..self.framed.len()).filter(|index| lies(&self.framed[*index])).collect()
    }

    /// The least a frame's box can be around the window at `index`.
    fn least_frame(&self, index: usize) -> (i32, i32) {
        let framed = &self.framed[index];
        let bar = TitleBar::of(&framed.window).told();
        let least = framed.fitted(&self.dress.theme, bar, (0, 0), Lead::Width);
        Margins::of(&self.dress.theme, Shape::Normal, bar).around((least.w, least.h))
    }

    /// The pointer has moved by `by` since the drag of `split` began:
    /// the splits are as far from where they were, or as near to that
    /// as leaves every snapped window the least its program takes, and
    /// each window along them is asked for the size of its zone.
    pub fn split_to(&mut self, split: &Split, by: Point<i32, Logical>) {
        let theme = self.dress.theme;
        let screens = self.screens();
        let Some(on) = screens.iter().find(|(name, _)| *name == split.screen) else { return };
        let area = self.work_of(on);
        let along = self.along(split);
        // How near each edge of the work area the splits may come.
        let (mut left, mut top) = (area.loc.x, area.loc.y);
        let (mut right, mut bottom) = (area.loc.x + area.size.w, area.loc.y + area.size.h);
        let now = self.splits_of(&split.screen, split.desk);
        let divider = split.across.unwrap_or(Divider::Sides);
        for index in &along {
            let (width, height) = self.least_frame(*index);
            let Some(zone) = self.framed[*index].zone else { continue };
            let (edge, has) = (zone.moved_edge(divider), now.area(area, zone));
            if split.across.is_some_and(|divider| zone.lies_on(divider)) {
                if edge.right() {
                    left = left.max(has.loc.x + width);
                } else {
                    right = right.min(has.loc.x + has.size.w - width);
                }
            }
            if edge.bottom() {
                top = top.max(area.loc.y + height);
            } else if edge.top() {
                bottom = bottom.min(area.loc.y + area.size.h - height);
            }
        }
        let to = split.from + by;
        let mut splits = self.splits_of(&split.screen, split.desk);
        if let Some(divider) = split.across {
            splits.move_divider(area, divider, to.x.min(right).max(left));
        }
        if let Some(side) = split.down {
            splits.meet_down(area, side, to.y.min(bottom).max(top));
        }
        self.desks.splits.insert((split.screen.clone(), split.desk), splits);
        for index in along {
            let framed = &mut self.framed[index];
            let Some(zone) = framed.zone else { continue };
            framed.fills = splits.area(area, zone);
            let bar = TitleBar::of(&framed.window).told();
            let margins = Margins::of(&theme, Shape::Normal, bar);
            let frame = framed.fills.size;
            let wanted = framed.fitted(&theme, bar, margins.within((frame.w, frame.h)), Lead::Fit);
            if let (Some(resize), Some(toplevel)) = (&mut framed.resize, framed.window.toplevel()) {
                resize.want(toplevel, wanted);
            }
        }
    }

    /// The drag of `split` is over: the program of each window along
    /// the splits is told so with the last size.
    pub fn split_done(&mut self, split: &Split) {
        for index in self.along(split) {
            let framed = &mut self.framed[index];
            if let (Some(resize), Some(toplevel)) = (&mut framed.resize, framed.window.toplevel())
                && resize.end(toplevel)
            {
                framed.resize = None;
            }
        }
    }

    /// Carries `window` to the screen after the one it is on, from
    /// left to right, or to the one before it for `back`. An attached
    /// dialog carries the window it is fastened to.
    pub fn next_screen(&mut self, window: &Window, back: bool) {
        let window = &self.holder(window);
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return;
        };
        let screens = self.screens();
        let areas: Vec<Rectangle<i32, Logical>> = screens.iter().map(|(_, area)| *area).collect();
        let on = most_of(&screens, Windows::on(&self.framed[index])).map(|(_, area)| *area);
        let from = on.and_then(|on| areas.iter().position(|area| *area == on));
        let Some((from, to)) =
            from.and_then(|from| Some((from, layout::beside(&areas, from, back)?)))
        else {
            return;
        };
        self.framed[index].home = None;
        self.carry(index, areas[from], areas[to]);
    }

    /// The area of the screen the place `at` is on, or of the first.
    pub fn screen_at(&self, at: Point<f64, Logical>) -> Rectangle<i32, Logical> {
        let under = self.space.output_under(at).next();
        let screen = under.or_else(|| self.space.outputs().next());
        screen.and_then(|screen| self.space.output_geometry(screen)).unwrap_or_default()
    }

    /// The size a program is told the surface of its window, whose
    /// title bar is `bar`'s, has room for on the screen the pointer, at
    /// `pointer`, is on.
    pub fn room(&self, pointer: Point<f64, Logical>, bar: Bar) -> Size<i32, Logical> {
        inside(&self.dress.theme, Shape::Normal, bar, self.work_at(pointer).size)
    }

    /// The size of the surface of a window, whose title bar is `bar`'s,
    /// that fills the work area of the screen the pointer, at `pointer`,
    /// is on.
    pub fn filling(&self, pointer: Point<f64, Logical>, bar: Bar) -> Size<i32, Logical> {
        inside(&self.dress.theme, Shape::Maximized, bar, self.work_at(pointer).size)
    }

    /// Puts the surface of the window at `index` where its frame has
    /// it, without changing the order of the windows, and the dialogs
    /// attached to it under its title bar.
    fn put(&mut self, index: usize) {
        self.lay(index);
        let window = self.framed[index].window.clone();
        for fastened in self.fastened_to(&window) {
            self.framed[fastened].at = self.fastened_at(fastened);
            self.put(fastened);
        }
    }

    /// Puts the surface of the window at `index` where its frame has
    /// it, without changing the order of the windows.
    fn lay(&mut self, index: usize) {
        self.join(index);
        let framed = &self.framed[index];
        let window = framed.window.clone();
        if !self.showing(&window) {
            self.space.unmap_elem(&window);
            return;
        }
        let at = framed.at + Point::from((framed.layout.surface.x, framed.layout.surface.y));
        if self.space.element_location(&window) == Some(at) {
            return;
        }
        // Mapping brings to the front: those that were in front are
        // brought there again, in their order.
        let over: Vec<Window> =
            self.space.elements().skip_while(|other| **other != window).skip(1).cloned().collect();
        self.space.map_element(window.clone(), at, false);
        for other in &over {
            self.space.raise_element(other, false);
        }
        self.restack();
        self.tell(&window);
    }

    /// The layout of a window's frame as the window's program has drawn
    /// it now, but for its tabs.
    fn layout_of(theme: &Theme, window: &Window, shape: Shape) -> Layout {
        let size = window.geometry().size;
        let drawn = TitleBar::of(window);
        let (bar, region) = drawn.drawn();
        Layout::of(theme, (size.w, size.h), shape, bar, region).extended(drawn.glass())
    }

    /// Where the corner of a frame `frame` wide and high first goes on
    /// `screen`: the middle, a step down and to the right of the window
    /// before it.
    fn first_place(
        &mut self,
        screen: Rectangle<i32, Logical>,
        frame: Size<i32, Logical>,
    ) -> Point<i32, Logical> {
        let step = self.shown % STEPS * STEP;
        self.shown += 1;
        let middle = |room: i32, taken: i32| ((room - taken) / 2 + step).min(room - taken).max(0);
        let within = (middle(screen.size.w, frame.w), middle(screen.size.h, frame.h));
        screen.loc + Point::from(within)
    }

    /// A program drew `window` for the first time: it shows on the
    /// screen the pointer, at `pointer`, is on, in front. A window that
    /// is known again shows as `known` says ([`known`]): where it was,
    /// and for one that is put back on its desktop, which may not be
    /// the one that shows, and minimized if it was. A dialog of
    /// `parent` shows over it ([`dialogs`]).
    pub fn show(
        &mut self,
        window: Window,
        pointer: Point<f64, Logical>,
        known: Option<Known<'_>>,
        parent: Option<Window>,
    ) {
        let place = known.map(|known| known.place);
        let parent = parent.filter(|parent| self.framed(parent).is_some());
        let shape = Windows::shape_of(&window, parent.is_some());
        let layout = Windows::layout_of(&self.dress.theme, &window, shape);
        // A window that first shows full screen does on the screen its
        // program named, if it named one that is there.
        let named = window.user_data().get::<FullOn>().and_then(|on| on.0.take());
        let named = named.filter(|_| shape == Shape::Full);
        let named = named.and_then(|name| self.screens().into_iter().find(|(on, _)| *on == name));
        let was_on = place.map(|place| self.screen_for(place, pointer));
        // A dialog that is new shows where its parent is, on the
        // parent's desktop, whichever desktop the pointer is on.
        let home = parent.as_ref().and_then(|parent| self.framed(parent));
        let home = home.filter(|_| known.is_none()).map(|home| (home.screen.clone(), home.desk));
        let beside = home
            .as_ref()
            .and_then(|(name, _)| self.screens().into_iter().find(|(on, _)| on == name));
        let (on, screen) = named.or(was_on).or(beside).unwrap_or_else(|| {
            (self.screen_name_at(pointer).unwrap_or_default(), self.screen_at(pointer))
        });
        let screen = (on, screen);
        let work = self.work_of(&screen);
        let at = match shape {
            // An attached dialog is placed once it is in the list.
            Shape::Maximized | Shape::Attached | Shape::Pane => work.loc,
            Shape::Full => screen.1.loc,
            Shape::Normal => {
                let before =
                    place.and_then(|place| self.corner_for(place, &screen, layout.frame.w));
                let over = || self.over_parent(parent.as_ref()?, (layout.frame.w, layout.frame.h));
                before.or_else(over).unwrap_or_else(|| {
                    self.first_place(work, (layout.frame.w, layout.frame.h).into())
                })
            }
        };
        let title = title_of(&window);
        let behind = parent.as_ref().and_then(|parent| self.framed(parent));
        let behind = behind.is_some_and(Framed::behind);
        let desk = match home {
            Some((name, desk)) if name == screen.0 => desk,
            _ => self.desk_for(known, &screen.0),
        };
        let number = self.next_number();
        self.framed.push(Framed {
            window: window.clone(),
            number,
            at,
            layout,
            minimized: known
                .is_some_and(|known| known.back == PutBack::Whole && known.place.minimized),
            screen: screen.0.clone(),
            desk,
            title,
            acting: None,
            mark: None,
            title_at: None,
            launcher: None,
            named: false,
            elevated: elevated(&window),
            developed: developed(&window).is_some(),
            restore: Restore::default(),
            fills: if shape == Shape::Full { screen.1 } else { work },
            zone: None,
            full: shape == Shape::Full,
            back: None,
            resize: None,
            home: None,
            came: None,
            aside: None,
            ground: Id::new(),
            zoom: Zoom::ONE,
            drawn: layout,
            strips: Vec::new(),
            under: Vec::new(),
            halo: Vec::new(),
            beneath: Vec::new(),
            seen: None,
            shown: None,
            lit: Lit::NONE,
            fade: None,
            used: 0,
            had_keys: false,
            parent,
            pane: None,
            veil: Id::new(),
            stuck: false,
            paused: false,
            veiled: Veil::None,
            veil_picture: None,
            plate: Plate::default(),
            tabs: None,
            behind,
            catches_up: None,
        });
        let within = Point::from((layout.surface.x, layout.surface.y));
        self.tell(&window);
        if self.showing(&window) {
            self.space.map_element(window, at + within, false);
            self.restack();
        }
        let last = self.framed.len() - 1;
        // A window that shows filling its screen is asked for the size
        // its ratio and greatest size allow.
        let shown = self.framed[last].window.clone();
        self.reshape(&shown);
        if shape == Shape::Full {
            self.framed[last].at = self.framed[last].full_at();
            self.put(last);
        }
        if shape == Shape::Attached {
            self.framed[last].at = self.attached_at(last);
            self.put(last);
        }
        if let Some(known) = known {
            self.settle_known(last, known, &screen);
        }
    }

    /// `window` is gone. Its dialogs are dialogs of the window it was a
    /// dialog of, as xdg-shell has it. Those of one that lay in a place of an
    /// app's are not the app's.
    pub fn gone(&mut self, window: &Window) {
        self.leave_tabs(window);
        self.space.unmap_elem(window);
        let parent = self.parent(window).filter(|_| !self.in_pane(window)).cloned();
        self.framed.retain(|framed| framed.window != *window);
        self.forget_icons();
        for orphan in self.orphaned(window, parent.as_ref()) {
            self.committed(&orphan);
        }
    }

    /// Every window there is, shown or not.
    pub fn all(&self) -> impl Iterator<Item = &Window> {
        self.framed.iter().map(|framed| &framed.window)
    }

    /// Lets go of the windows whose programs are gone, and has their
    /// dialogs be dialogs of the windows they were dialogs of.
    pub fn refresh(&mut self) {
        self.space.refresh();
        let dead: Vec<(Window, Option<Window>)> = self
            .framed
            .iter()
            .filter(|framed| !framed.window.alive())
            .map(|framed| {
                let of = framed.parent.clone().filter(|_| !framed.in_pane());
                (framed.window.clone(), of)
            })
            .collect();
        dead.iter().for_each(|(window, _)| self.leave_tabs(window));
        if !dead.is_empty() {
            self.framed.retain(|framed| framed.window.alive());
            self.forget_icons();
        }
        // The window a dead one was a dialog of may be dead too.
        let alive = |parent: &Option<Window>| {
            let mut up = parent.clone();
            while let Some(window) = up.clone().filter(|window| !window.alive()) {
                up = dead.iter().find(|(gone, _)| *gone == window).and_then(|(_, up)| up.clone());
            }
            up
        };
        for (window, parent) in &dead {
            for orphan in self.orphaned(window, alive(parent).as_ref()) {
                self.committed(&orphan);
            }
        }
    }

    /// The program of `window` drew it anew: the frame is as the
    /// window is now. Returns whether the window was one that shows or
    /// is minimized.
    pub fn committed(&mut self, window: &Window) -> bool {
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return false;
        };
        let theme = self.dress.theme;
        // A surface under the window's that is new is told too.
        self.tell(window);
        let framed = &mut self.framed[index];
        let Some(toplevel) = framed.window.toplevel().cloned() else { return false };
        // What a program draws once it was told that its window is seen.
        if !toplevel.current_state().states.contains(State::Suspended) {
            self.views.cleared.drew(window);
        }
        framed.keep_within_limits();
        framed.caught_up(&toplevel);
        framed.drew_in_pane(&toplevel);
        let shape = match framed.pane {
            Some(_) => Shape::Pane,
            None => Windows::shape_of(window, framed.parent.is_some()),
        };
        let before = framed.layout;
        framed.layout = framed.laid(&theme, shape);
        if framed.layout == before && framed.resize.is_none() {
            // An attached dialog of another window than before is under
            // that window's title bar, and one in another place is there.
            let moved = self.fastened_at(index) != self.framed[index].at;
            if matches!(shape, Shape::Attached | Shape::Pane)
                && (moved || self.showing(window) != self.space.element_location(window).is_some())
            {
                self.framed[index].at = self.fastened_at(index);
                self.put(index);
            }
            return true;
        }
        let frame = Size::from((framed.layout.frame.w, framed.layout.frame.h));
        // A window that is full screen no more is where it was before,
        // which only one that is neither maximized nor snapped has to
        // be told here. One that is asked to be full screen may still draw
        // itself as it was, and has to come back yet.
        let is_back = shape != Shape::Full && !framed.full;
        let back = if is_back { framed.back.take() } else { None };
        match (before.shape, shape) {
            (_, Shape::Full) => framed.at = framed.full_at(),
            (_, Shape::Maximized) => framed.at = framed.filled_at(),
            (_, Shape::Normal) if framed.zone.is_some() => framed.at = framed.filled_at(),
            (Shape::Full, Shape::Normal) => {
                let fills = framed.fills;
                let work = self.work_in(fills);
                let at = back.map_or_else(|| self.first_place(work, frame), |back| back.at);
                self.framed[index].at = at;
            }
            (Shape::Maximized, Shape::Normal) => {
                let (fills, restore) = (framed.fills, core::mem::take(&mut framed.restore));
                let at = restore.at.unwrap_or_else(|| self.first_place(fills, frame));
                self.framed[index].at = at;
            }
            _ => {}
        }
        let framed = &mut self.framed[index];
        // A snapped window that keeps a shape stays in its zone's middle
        // while the splits move.
        let in_middle = framed.zone.is_some() && framed.bounded();
        if let Some(resize) = &mut framed.resize {
            if shape == Shape::Normal && !in_middle {
                framed.at = resize.placed(frame);
            }
            if resize.committed(&toplevel) {
                framed.resize = None;
            }
        }
        if matches!(shape, Shape::Attached | Shape::Pane) {
            self.framed[index].at = self.fastened_at(index);
        }
        self.put(index);
        // What of their places is in its content may be another part.
        self.settle_panes(window);
        if (before.shape == Shape::Full) != (shape == Shape::Full) {
            self.restack();
        }
        true
    }

    /// The program of `window` gave it another title.
    pub fn retitled(&mut self, window: &Window) {
        if let Some(framed) = self.framed_mut(window) {
            framed.title = title_of(window);
        }
    }

    /// Whether any window has the mark of a client that acts in it.
    pub fn has_acting_marks(&self) -> bool {
        self.framed.iter().any(|framed| framed.acting.is_some())
    }

    /// The title bar of each window names the AI client that acts in it,
    /// and how many more do, which `acting` says of the surfaces the bar is
    /// over: the window's own, and those of the dialogs fastened to it,
    /// which have no bar. Returns whether any names another than before.
    pub fn mark_acting<'a>(
        &mut self,
        acting: impl Fn(&[WlSurface]) -> Option<(&'a str, usize)>,
    ) -> bool {
        let surface =
            |framed: &Framed| framed.window.toplevel().map(|top| top.wl_surface().clone());
        let under: Vec<(Window, WlSurface)> = self
            .framed
            .iter()
            .filter_map(|framed| Some((self.holder(&framed.window), surface(framed)?)))
            .collect();
        let mut changed = false;
        for framed in &mut self.framed {
            let own = under.iter().filter(|(holder, _)| *holder == framed.window);
            let surfaces: Vec<WlSurface> = own.map(|(_, surface)| surface.clone()).collect();
            let client = acting(&surfaces);
            let before = framed.acting.as_ref().map(|(name, more)| (name.as_str(), *more));
            if before != client {
                framed.acting = client.map(|(name, more)| (name.to_owned(), more));
                changed = true;
            }
        }
        changed
    }

    /// `window` was given the keyboard: it is in front, and the first
    /// of the list.
    pub fn used(&mut self, window: &Window) {
        if let Some(framed) = self.framed_mut(window) {
            framed.had_keys = true;
        }
        if let Some(program) = window.wl_surface().and_then(|surface| surface.client()) {
            Peer::of(&program).note_use();
        }
        self.comes_up(window);
    }

    /// `window` is the first of the list, with no use of it by the person:
    /// the one that they work in is `used` after it.
    pub fn comes_up(&mut self, window: &Window) {
        self.uses += 1;
        let uses = self.uses;
        if let Some(framed) = self.framed_mut(window) {
            framed.used = uses;
        }
        // A dialog stays in front of its window, which comes forward
        // with a dialog fastened to it.
        self.raise_family(window);
    }

    /// What is under the place `at` of the desktop.
    pub fn under(&self, at: Point<f64, Logical>) -> Under {
        self.under_among(self.stacked(), at)
    }

    /// What of `among`, some of the windows from the front to the back,
    /// is under the place `at` of the desktop.
    pub fn under_among<'a>(
        &self,
        among: impl Iterator<Item = &'a Framed>,
        at: Point<f64, Logical>,
    ) -> Under {
        // Nothing reaches a window that a view of the desktop's has.
        let scenes = &self.views.scenes;
        for framed in among.filter(|framed| !scenes.lives(&framed.screen)) {
            let window = &framed.window;
            // The content of a window that has a modal dialog showing,
            // and its popups, hear no pointer: it is windowd's there.
            let blocked = self.blocked(window);
            let origin = framed.surface_at().to_f64();
            let popups = WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE;
            if !blocked && let Some((surface, place)) = window.surface_under(at - origin, popups) {
                let at = (place + framed.surface_at()).to_f64();
                return Under::Surface { window: window.clone(), surface, at };
            }
            let within = (at - framed.at.to_f64()).to_i32_floor::<i32>();
            // The mark is windowd's over whatever the program draws there,
            // but for its popups, which are asked first.
            let mark = framed.mark.filter(|_| framed.acting.is_some());
            let kept = TitleBar::of(window).above();
            let part = framed.layout.part_at_pinned(within.x, within.y, mark, kept);
            match part {
                Part::Outside => continue,
                Part::Content if !blocked => {
                    let own = WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE;
                    if let Some((surface, place)) = window.surface_under(at - origin, own) {
                        let at = (place + framed.surface_at()).to_f64();
                        return Under::Surface { window: window.clone(), surface, at };
                    }
                }
                _ => {}
            }
            return Under::Part { window: window.clone(), part };
        }
        Under::Nothing
    }

    /// Moves `window` so that the corner of its frame's box is at
    /// `at`. A maximized window is moved to there once it is restored.
    /// An attached dialog moves the window it is fastened to as far,
    /// and a window's dialogs move with it.
    pub fn move_to(&mut self, window: &Window, at: Point<i32, Logical>) {
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return;
        };
        let holder = self.holder(window);
        if holder != *window {
            let by = at - self.framed[index].at;
            let Some(held) = self.framed(&holder) else { return };
            let to = held.at + by;
            self.move_to(&holder, to);
            return;
        }
        let framed = &mut self.framed[index];
        // Where the person puts it is where it stays.
        (framed.home, framed.aside) = (None, None);
        if framed.layout.shape == Shape::Maximized {
            framed.restore.at = Some(at);
            return;
        }
        // A resize whose last size the program has yet to draw goes
        // with the window.
        if let Some(resize) = &mut framed.resize {
            resize.moved(at - framed.at);
        }
        let by = at - framed.at;
        framed.at = at;
        self.put(index);
        // The dialogs that lie where the person put them go as far; an
        // attached one went where its window did.
        for dialog in self.family_of(window).into_iter().skip(1) {
            let Some(index) = self.framed.iter().position(|framed| framed.window == dialog) else {
                continue;
            };
            let framed = &mut self.framed[index];
            if framed.layout.shape == Shape::Normal && framed.zone.is_none() {
                framed.at += by;
                self.put(index);
            }
        }
    }

    /// The place nearest to `at` for the corner of a frame `width` wide
    /// that leaves some of its title bar on a screen.
    pub fn reachable(&self, at: Point<i32, Logical>, width: i32) -> Point<i32, Logical> {
        let bar = Rectangle::new(at, (width, self.dress.theme.bar).into());
        self.reachable_on(self.work_under(bar), at, width)
    }

    /// The place nearest to `at` for the corner of a frame `width` wide
    /// that leaves some of its title bar on the screen whose area is
    /// `screen`.
    fn reachable_on(
        &self,
        screen: Rectangle<i32, Logical>,
        at: Point<i32, Logical>,
        width: i32,
    ) -> Point<i32, Logical> {
        let kept = KEPT.min(width);
        // With no screen, or one narrower than what is kept, the left
        // end of the bar is the part that stays.
        let least = screen.loc.x.saturating_add(kept).saturating_sub(width);
        let most = screen.loc.x.saturating_add(screen.size.w).saturating_sub(kept);
        let x = at.x.clamp(least.min(most), most);
        let y = at.y.clamp(
            screen.loc.y,
            screen.loc.y.saturating_add((screen.size.h - self.dress.theme.bar).max(0)),
        );
        Point::from((x, y))
    }

    /// Asks the program of `window` to draw it maximized, to fill the
    /// screen most of it is on. For an attached dialog it asks that of
    /// the window it is fastened to.
    pub fn maximize(&mut self, window: &Window) {
        let window = &self.holder(window);
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return;
        };
        let fills = self.work_under(self.framed[index].frame());
        self.maximize_on(index, fills);
    }

    /// Asks the program of the window at `index` to draw it maximized,
    /// to fill `fills`, the work area of a screen.
    fn maximize_on(&mut self, index: usize, fills: Rectangle<i32, Logical>) {
        let theme = self.dress.theme;
        let framed = &mut self.framed[index];
        let Some(toplevel) = framed.window.toplevel() else { return };
        let asked = toplevel.with_pending_state(|state| state.states.contains(State::Maximized));
        if asked && framed.fills == fills {
            return;
        }
        if framed.full {
            // It is maximized once it is full screen no more.
            framed.zone = None;
            toplevel.with_pending_state(|state| {
                state.states.set(State::Maximized);
                tiled(&mut state.states, None);
            });
            return;
        }
        // A snapped window goes back to where it was before the snap.
        if framed.layout.shape == Shape::Normal && framed.zone.is_none() {
            framed.restore = Restore { at: Some(framed.at), frame: Some(framed.frame().size) };
        }
        (framed.zone, framed.fills, framed.resize) = (None, fills, None);
        let bar = TitleBar::of(&framed.window).told();
        let size = framed.size_in(&theme, Shape::Maximized, bar, framed.fills.size);
        toplevel.with_pending_state(|state| {
            state.states.set(State::Maximized);
            state.states.unset(State::Resizing);
            tiled(&mut state.states, None);
            state.size = Some(size);
        });
        toplevel.send_pending_configure();
        // One that is drawn maximized already, as when it was asked to
        // be restored and is let go at the top of another screen, is
        // there at once.
        if framed.layout.shape == Shape::Maximized {
            framed.at = framed.filled_at();
            self.put(index);
        }
    }

    /// Asks the program of `window`, which is maximized or snapped, to
    /// draw it as it was before. A snapped window is where it was
    /// before at once.
    pub fn restore(&mut self, window: &Window) {
        let theme = self.dress.theme;
        let window = &self.holder(window);
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return;
        };
        let framed = &mut self.framed[index];
        if framed.full {
            return self.unfull(window);
        }
        if framed.fills() == Fills::Nothing {
            return;
        }
        let Some(toplevel) = framed.window.toplevel() else { return };
        let bar = TitleBar::of(window).told();
        let size = framed.restore.frame.map(|frame| inside(&theme, Shape::Normal, bar, frame));
        // A resize of the split it lay along, whose last size its
        // program has yet to draw, is over for it.
        framed.resize = None;
        toplevel.with_pending_state(|state| {
            state.states.unset(State::Maximized);
            state.states.unset(State::Resizing);
            tiled(&mut state.states, None);
            state.size = size;
        });
        toplevel.send_pending_configure();
        // A window that is drawn maximized goes there once its program
        // has drawn it with a frame's sides again.
        if framed.zone.take().is_some() && framed.layout.shape == Shape::Normal {
            let at = core::mem::take(&mut framed.restore).at;
            self.place(index, at);
            self.put(index);
        }
    }

    /// The program of `window` asks for the window to be maximized no
    /// more. A full-screen window stays that, and is not maximized
    /// once it is full screen no more.
    pub fn unmaximize(&mut self, window: &Window) {
        match self.framed_mut(window) {
            Some(framed) if framed.full => {
                if let Some(toplevel) = framed.window.toplevel() {
                    toplevel.with_pending_state(|state| state.states.unset(State::Maximized));
                }
            }
            Some(framed) if framed.maximized() => self.restore(window),
            _ => {}
        }
    }

    /// The program of `window` names `screen`, or none, for the window
    /// to be full screen on when it first shows.
    pub fn full_when_shown(window: &Window, screen: Option<String>) {
        window.user_data().insert_if_missing(FullOn::default);
        if let Some(on) = window.user_data().get::<FullOn>() {
            on.0.replace(screen);
        }
    }

    /// What `window` fills of its screen, or is asked to.
    pub fn fills(&self, window: &Window) -> Fills {
        self.framed(window).map_or(Fills::Nothing, Framed::fills)
    }

    /// Asks the program of `window` to draw it full screen: to fill the
    /// screen named `screen` if that is there, and the one most of the
    /// window is on otherwise, with no frame (ADR 0728). For an attached
    /// dialog it asks that of the window it is fastened to.
    pub fn full(&mut self, window: &Window, screen: Option<&str>) {
        let window = &self.holder(window);
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return;
        };
        let screens = self.screens();
        let named = screen.and_then(|name| screens.iter().find(|(on, _)| on == name));
        let on = named.or_else(|| most_of(&screens, Windows::on(&self.framed[index])));
        if let Some(screen) = on {
            self.full_on(index, screen);
        }
    }

    /// Asks the program of the window at `index` to draw it full
    /// screen on `screen`.
    fn full_on(&mut self, index: usize, (name, area): &Screen) {
        let desk = self.row(name).shown();
        let framed = &mut self.framed[index];
        let Some(toplevel) = framed.window.toplevel() else { return };
        if framed.full && framed.fills == *area {
            return;
        }
        if !framed.full && framed.layout.shape == Shape::Normal && framed.zone.is_none() {
            framed.back = Some(Back { at: framed.at, frame: framed.frame().size });
        }
        if framed.screen != *name {
            (framed.screen, framed.desk) = (name.clone(), desk);
        }
        (framed.full, framed.fills, framed.resize) = (true, *area, None);
        let size = area.size;
        toplevel.with_pending_state(|state| {
            state.states.set(State::Fullscreen);
            state.states.unset(State::Resizing);
            state.size = Some(size);
        });
        toplevel.send_pending_configure();
        // One that is drawn full screen already goes to another screen
        // at once.
        if framed.layout.shape == Shape::Full {
            framed.at = framed.full_at();
            self.put(index);
        }
    }

    /// Asks the program of `window`, which is full screen, to draw it
    /// as it was before: maximized, snapped, or where it was at the
    /// size it had.
    pub fn unfull(&mut self, window: &Window) {
        let theme = self.dress.theme;
        let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
            return;
        };
        let framed = &self.framed[index];
        let Some(toplevel) = framed.window.toplevel().filter(|_| framed.full) else { return };
        let (screen, work) = (framed.fills, self.work_in(framed.fills));
        let zone = framed.zone.map(|zone| self.zone_area(index, screen, zone));
        let maximized =
            toplevel.with_pending_state(|state| state.states.contains(State::Maximized));
        let bar = TitleBar::of(window).told();
        let framed = &mut self.framed[index];
        let size = match (maximized, zone, framed.back) {
            (true, _, _) => {
                framed.fills = work;
                Some(framed.size_in(&theme, Shape::Maximized, bar, work.size))
            }
            (false, Some(area), _) => {
                framed.fills = area;
                Some(framed.size_in(&theme, Shape::Normal, bar, area.size))
            }
            (false, None, Some(back)) => Some(inside(&theme, Shape::Normal, bar, back.frame)),
            (false, None, None) => None,
        };
        framed.full = false;
        if let Some(toplevel) = framed.window.toplevel() {
            toplevel.with_pending_state(|state| {
                state.states.unset(State::Fullscreen);
                state.size = size;
            });
            toplevel.send_pending_configure();
        }
    }

    /// The width of the frame of `window`, which is maximized or
    /// snapped, once it is restored, if its program does not choose
    /// it.
    pub fn restored_width(&self, window: &Window) -> Option<i32> {
        Some(self.framed(window)?.restore.frame?.w)
    }

    /// Takes `window` off the screens, with its dialogs: an attached
    /// dialog, with the window it is fastened to. They stay in the
    /// list.
    pub fn minimize(&mut self, window: &Window) {
        self.minimize_family(window);
    }

    /// Shows `window`, which is minimized, where it was, in front, with
    /// the windows it is a dialog of and their dialogs.
    pub fn unminimize(&mut self, window: &Window) {
        self.unminimize_family(window);
    }

    /// Starts a resize of `window` by `edge`: the sides `edge` does not
    /// name stay where they are until [`Windows::resize_done`]. Returns
    /// whether the window can be resized now: one that is maximized or
    /// attached cannot. A snapped window is snapped no more: it is where it is,
    /// as a window the person put there.
    pub fn resize_from(&mut self, window: &Window, edge: Edge) -> bool {
        let Some(framed) = self.framed_mut(window) else { return false };
        if framed.maximized() || framed.minimized || framed.full || framed.fastened() {
            return false;
        }
        if framed.zone.take().is_some() {
            framed.restore = Restore::default();
            if let Some(toplevel) = framed.window.toplevel() {
                // The program is told with the resize's first size.
                toplevel.with_pending_state(|state| tiled(&mut state.states, None));
            }
        }
        framed.resize = Some(Resize::new(edge, framed.frame(), framed.window.geometry().size));
        // The size the person gives it is the one it keeps.
        framed.aside = None;
        true
    }

    /// The pointer has moved by `by` since the resize of `window`
    /// began: the program is asked for the size that puts the edge
    /// under it.
    pub fn resize_by(&mut self, window: &Window, by: Point<i32, Logical>) {
        let theme = self.dress.theme;
        let Some(framed) = self.framed_mut(window) else { return };
        let Some(frame) = framed.resize.as_ref().map(|resize| resize.dragged(by)) else { return };
        let bar = TitleBar::of(window).told();
        let margins = Margins::of(&theme, Shape::Normal, bar);
        let lead = framed.resize.as_ref().map_or(Lead::Width, Resize::lead);
        let wanted = framed.fitted(&theme, bar, margins.within((frame.w, frame.h)), lead);
        let (Some(resize), Some(toplevel)) = (&mut framed.resize, framed.window.toplevel()) else {
            return;
        };
        resize.want(toplevel, wanted);
    }

    /// The program of `window` was told that its title bar changes
    /// hands, and that its surface is to be `grows` higher for it: a
    /// resize that is under way is for a surface as much higher.
    pub fn bar_told(&mut self, window: &Window, grows: i32) {
        if let Some(resize) = self.framed_mut(window).and_then(|framed| framed.resize.as_mut()) {
            resize.grow(grows);
        }
    }

    /// The resize of `window` is over: its program is told so with the
    /// last size.
    pub fn resize_done(&mut self, window: &Window) {
        let Some(framed) = self.framed_mut(window) else { return };
        let (Some(resize), Some(toplevel)) = (&mut framed.resize, framed.window.toplevel()) else {
            return;
        };
        if resize.end(toplevel) {
            framed.resize = None;
        }
    }

    /// Draws anew the frames that do not show what they should: `active`
    /// is the window the person works in, `hot` the button the pointer
    /// is on and `pressed` the button that is held down. A fill under
    /// the pointer fades in and out ([`Windows::fade`]). Returns
    /// whether any frame changed or is to.
    pub fn redraw(
        &mut self,
        active: Option<&Window>,
        hot: Option<(&Window, Button)>,
        pressed: Option<(&Window, Button)>,
    ) -> bool {
        let dress = self.dress.clone();
        let still = self.still;
        let screens = self.zoomed();
        let mut changed = self.settle_views();
        let mut icons = std::mem::take(&mut self.icons);
        for framed in self.with_drawn_frames() {
            // A frame is drawn for the screen most of its window is
            // on, the screen its program is told to draw for.
            let zoom = most_of(&screens, Windows::on(framed)).map_or(Zoom::ONE, |on| on.0);
            let of = |button: Option<(&Window, Button)>| {
                button.filter(|(window, _)| **window == framed.window).map(|(_, button)| button)
            };
            let (hot, pressed) = (of(hot), of(pressed));
            let active = active == Some(&framed.window);
            framed.light(hot, still);
            changed |=
                framed.draw(&dress, &mut icons, zoom, active, pressed) | framed.fade.is_some();
        }
        self.icons = icons;
        changed | self.settle_veils()
    }

    /// It is `now_ns`: the frames whose buttons fade are drawn as far
    /// lit as they are by now. Returns whether any fades on, and is due
    /// another frame.
    pub fn fade(&mut self, now_ns: u64) -> bool {
        let dress = self.dress.clone();
        let mut fades = false;
        let mut icons = std::mem::take(&mut self.icons);
        for framed in self.with_drawn_frames() {
            fades |= framed.fade(&dress, &mut icons, now_ns);
        }
        self.icons = icons;
        fades
    }
}

/// Whether the program of `window` is elevated: root's, in a desktop
/// that is not root's.
pub fn elevated(window: &Window) -> bool {
    let kind = window.wl_surface().and_then(|surface| clients::kind_of(&surface));
    kind.is_some_and(|kind| kind.elevated())
}

/// What the app of the program of `window` is, if it runs from its
/// developer's folder, as the ID says that its runner gave.
fn developed(window: &Window) -> Option<FromFolder> {
    window.wl_surface().and_then(|surface| clients::kind_of(&surface))?.developed()
}

/// The title of `window`: the one its program gave it, or none. That of an
/// app in the making has a word behind it that says so, which no title of
/// the program's leaves out or pushes out of sight.
fn title_of(window: &Window) -> String {
    let Some(surface) = window.wl_surface() else { return String::new() };
    let title = with_states(&surface, |states| {
        let role = states.data_map.get::<XdgToplevelSurfaceData>();
        let title = role.and_then(|role| role.lock().ok()?.title.clone());
        title.unwrap_or_default()
    });
    match developed(window) {
        Some(what) => titled(&title, what.mark(), TITLE_MOST),
        None => title,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_frame_has_a_place_with_no_screen() {
        // Twice what is kept of a bar is more than the frame and no
        // screen have between them.
        let windows = Windows::default();
        assert_eq!(windows.reachable((30, 20).into(), 60), Point::from((-KEPT, 0)));
    }
}
