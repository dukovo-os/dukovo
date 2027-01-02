// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens the desktop shows on, and the frames it draws on them
//! (ADR 0714).
//!
//! The desktop shows on every screen a monitor is plugged into, each in
//! the mode it prefers, side by side from left to right in the layer's
//! order ([`display::outputs`]). A screen has pictures of its mode's
//! size that windowd draws its frames in with pixman: one, which the
//! card copies from when a change says what changed, or two that take
//! turns on a card that reads the program's pages at any moment
//! (`CARD_SHARED_PAGES`), so that such a card never reads a frame that
//! is half drawn.
//!
//! A frame is drawn only for a screen whose content changed, only where
//! it changed, and no more often than the screen's beat ([`pace`]). The
//! change that shows it does not wait: the layer says with an event
//! when it shows, and windowd then tells the programs on that screen
//! that a frame was shown, which is when they draw their next.
//!
//! windowd asks for no frame while the one before it waits for its
//! beat, but for one: when it lost sight of what a screen shows, as
//! when the desktop comes to the front or screens come and go, it draws
//! the screen whole at once. That frame takes the place of one that
//! still waits (`NEWEST_WINS`).
//!
//! The screen the pointer is on may be magnified (ADRs 0886 and 0894).
//! As a whole it is drawn larger than it is, from the corner of the
//! part of it that shows: the same pieces, at more pixels to a point.
//! As a lens, the frame is drawn as ever and a box around the pointer
//! is drawn over it a second time, larger, about the pointer's tip.

mod direct;
mod feedback;
pub mod layout;
pub mod pace;
#[cfg(feature = "test-input")]
pub mod tally;

use std::cell::Cell;
use std::io;

use display::abi::{
    CARD_SHARED_PAGES, DisplayEvent, EVENT_BACK, EVENT_BEAT, EVENT_FAILED, EVENT_FRONT,
    EVENT_OVERFLOW, EVENT_SCREEN, EVENT_SHOWN, FORMAT_ARGB8888, FORMAT_XRGB8888, NEWEST_WINS,
    NO_WAIT, NOW, PLANE_CHANGED, PLANE_HOT_SPOT, PLANE_PICTURE, PLANE_PIPE, PLANE_POINTER,
    REASON_NO_THING, REASON_UNPLUGGED,
};
use display::outputs::{self, Found};
use display::wire::{self, ChangeBytes};
use display::{Holder, Unmade};
use smithay::backend::renderer::damage::{Error as DamageError, OutputDamageTracker};
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::draw_render_elements;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind as PieceKind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Bind, Color32F, Frame, Renderer, TextureFilter};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};
use sysapi::time::monotonic_ns;

use crate::banners::Banners;
use crate::frame_clock::Beat;
use crate::link::Link;
use crate::magnify::{self, View};
use crate::near::Near;
use crate::numbers::Numbers;
use crate::pointer::{self, Pointers, SIDE, Shown};
use crate::scene::leave_out::Thing;
use crate::scene::{Onto, Piece, Scene};
use crate::screen_picture::taking::On;
use crate::settings::screens::{Places, ScreensSet, Turn, Zoom};
use crate::shell::Shell;
use screen_colors::filter::{Filter, Part};
use window_frame::Colour;
use window_protocols::frame_clock::Timing;

use crate::tearing;
use direct::{Direct, Fit};
use feedback::Waiting;
use pace::{Pace, period_ns};

/// The colour of the desktop where no window is in the theme that is
/// built in, as it is designed, a dark blue grey: red, green and blue.
/// The theme the person set gives the colour that shows
/// ([`window_frame::Theme::ground`]).
#[cfg(test)]
pub const BACKGROUND: [u8; 3] = [0x12, 0x16, 0x1e];

/// `ground`, the colour of the desktop where no window is, as the
/// renderer takes a colour.
fn ground_of(ground: Colour) -> Color32F {
    let [red, green, blue] =
        [ground.red, ground.green, ground.blue].map(|part| f32::from(part) / 255.0);
    Color32F::new(red, green, blue, 1.0)
}

/// How many rectangles of a frame a change names at most. A frame that
/// changed in more places names the one rectangle around them all.
const RECTS_MAX: usize = 32;

/// The pictures a plane's frames are drawn in, in turn.
struct Pictures<L: Link> {
    /// Each picture's number and its pixels.
    made: Vec<(u32, L::Pixels)>,
    /// Which is drawn in next.
    next: usize,
    /// How many of them hold a frame drawn since the last was lost
    /// sight of.
    drawn: usize,
}

impl<L: Link> Pictures<L> {
    /// Makes the pictures of a plane of `card`: two for a card that
    /// reads the pages at any moment, and otherwise one.
    fn make(holder: &Holder<L>, card: u32, format: u32, size: (u32, u32)) -> io::Result<Self> {
        let shared = holder.card(card)?.flags & CARD_SHARED_PAGES != 0;
        let count = if shared { 2 } else { 1 };
        let made = (0..count).map(|_| L::pixels(holder, card, format, size));
        Ok(Pictures { made: made.collect::<io::Result<_>>()?, next: 0, drawn: 0 })
    }

    /// How many frames ago the picture drawn in next was drawn in, or 0
    /// when what it holds is not known.
    fn age(&self) -> usize {
        if self.drawn == self.made.len() { self.made.len() } else { 0 }
    }

    /// The picture to draw in next: its number and its pixels.
    fn target(&mut self) -> (u32, &mut L::Pixels) {
        let (picture, pixels) = &mut self.made[self.next];
        (*picture, pixels)
    }

    /// The picture drawn in next was drawn in and is shown.
    fn drew(&mut self) {
        self.next = (self.next + 1) % self.made.len();
        self.drawn = (self.drawn + 1).min(self.made.len());
    }

    /// A frame may not have shown: every picture is drawn anew.
    fn forget(&mut self) {
        self.drawn = 0;
    }

    /// Their numbers.
    fn numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.made.iter().map(|(picture, _)| *picture)
    }
}

/// The widest and the tallest picture of the pointer windowd draws:
/// the pointer at four times its size.
const SIDE_MOST: u32 = 128;

/// A screen's pointer plane, and what it shows.
struct PointerPlane<L: Link> {
    plane: u32,
    /// The width and the height of its pictures.
    side: u32,
    pictures: Pictures<L>,
    /// Which of the pointer's pictures the layer was last asked to show
    /// here ([`Pointing::picture`]), or `None` for no pointer.
    asked: Option<u64>,
}

/// What the desktop calls a screen and how it shows on it, by the
/// person's settings (ADR 0725).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Named {
    /// Its name, as programs are told it: its card's and its place on
    /// the card.
    name: String,
    /// Its monitor's maker and model, or nothing.
    monitor: String,
    zoom: Zoom,
    turn: Turn,
}

/// How the renderer turns the desktop for a screen whose picture is
/// turned by `turn`. The protocol names the turn the other way round:
/// the one that undoes the monitor's.
fn transform(turn: Turn) -> Transform {
    match turn {
        Turn::None => Transform::Normal,
        Turn::Quarter => Transform::_270,
        Turn::Half => Transform::_180,
        Turn::ThreeQuarters => Transform::_90,
    }
}

/// One screen the desktop shows on.
struct Screen<L: Link> {
    /// The layer's screen, pipe, plane and mode.
    on: outputs::Output,
    named: Named,
    /// What the programs are told of it.
    output: Output,
    /// Its place among what the programs are offered.
    global: GlobalId,
    /// The mode, as a value of the holder's.
    mode_value: u32,
    pictures: Pictures<L>,
    /// What changed between its frames, and how many pixels to a
    /// point it reckons with if not the screen's own: a magnified
    /// screen is drawn at more.
    tracker: OutputDamageTracker,
    tracked: Option<f64>,
    /// How its last frame had pixels filled in that show at another size.
    smoothed: Option<TextureFilter>,
    pace: Pace,
    pointer: Option<PointerPlane<L>>,
    /// What it shows straight from a program's memory.
    direct: Direct,
    /// Whether the change that was asked for last was to show at once,
    /// and not at a beat.
    at_once: bool,
    /// What the programs asked to be told of the frames that have not
    /// shown yet.
    waiting: Waiting,
}

/// How the screen the pointer is on is magnified (ADRs 0886, 0894).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Magnifier {
    /// By how much, in percent.
    pub percent: u32,
    /// The width and the height of the lens, in points, if the
    /// magnifier is a lens and not the whole screen.
    pub lens: Option<(f64, f64)>,
    /// How the whole screen's view follows the pointer, if it does.
    pub pointer: Option<magnify::Pointer>,
    /// Whether what is enlarged is smoothed. Otherwise a pixel that
    /// is a whole number of pixels across shows as a square.
    pub smooth: bool,
}

/// How a screen is seen in a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Seen {
    /// As it is.
    #[default]
    Plain,
    /// A part of it over all of it: so many times larger, from the
    /// place of the screen `at`.
    View { times: f64, at: (f64, f64), smooth: bool },
    /// As it is, and in a box of `size` around the pointer's tip, at
    /// `tip` of the screen, so many times larger about the tip.
    Lens { times: f64, tip: (f64, f64), size: (f64, f64), smooth: bool },
}

impl Seen {
    /// How many times larger than it is the screen is seen, or the
    /// part of it under the lens.
    fn times(self) -> f64 {
        match self {
            Seen::Plain => 1.0,
            Seen::View { times, .. } | Seen::Lens { times, .. } => times,
        }
    }

    /// How a picture that is drawn larger than it is has its pixels
    /// filled in, on a screen at `zoom`: as they are when each is a
    /// whole number of pixels across, unless the magnifier smooths,
    /// and smoothed between them otherwise.
    fn smoothing(self, zoom: Zoom) -> TextureFilter {
        let whole = match self {
            Seen::Plain => zoom.is_whole(),
            Seen::View { times, smooth, .. } | Seen::Lens { times, smooth, .. } => {
                !smooth && (zoom.number() * times).fract() == 0.0
            }
        };
        if whole { TextureFilter::Nearest } else { TextureFilter::Linear }
    }
}

/// The lines around the magnifier's lens, in points: the theme's, and
/// the dark one outside it.
const LENS_LINE: i32 = 2;
const LENS_EDGE: i32 = 1;

/// What a screen's frame is drawn of.
#[derive(Clone, Copy)]
struct Drawn<'a, 'scene> {
    scene: &'a Scene<'scene>,
    /// The pointer, if it is on the screen.
    pointing: Option<&'a Pointing<'a>>,
    /// The color filter, if one is on.
    filter: Option<&'a Filter>,
    /// How the magnifier has the screen seen.
    seen: Seen,
    /// What the renderer knows the lens's box by.
    lens: &'a Id,
}

/// Where the pointer is and what it shows, for the screens' frames.
#[derive(Debug)]
pub struct Pointing<'a> {
    /// Where it is on the desktop.
    pub at: Point<f64, Logical>,
    /// What it shows.
    pub shown: Shown<'a>,
    /// Counts the pictures the pointer has shown: another number is
    /// another picture.
    pub picture: u64,
    /// Which picture of its turn a shape that turns shows.
    pub turn: u32,
    /// The pointers the person chose.
    pub own: &'a Pointers,
}

/// What an event of the layer's means for the desktop.
#[derive(Debug, PartialEq)]
pub enum Told {
    /// Nothing more than the screens took from it.
    Nothing,
    /// A frame shows on this screen, at this time on the monotonic
    /// clock: the programs on it draw their next.
    Shown(Output, u64),
    /// The desktop is in front again.
    Front,
    /// Screens came or went, or the desktop came to the front with its
    /// screens' modes never set: [`Screens::arrange`] is due.
    Rearrange,
}

/// Why the screens could not be drawn on.
#[derive(Debug)]
pub enum Failed {
    /// A request of the layer's failed.
    Layer(io::Error),
    /// A change was refused: the entry and the reason.
    Refused(u32, u32),
    /// The renderer could not draw.
    Renderer(String),
    /// The protocols could not be set up.
    Start(String),
}

impl core::fmt::Display for Failed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Failed::Layer(error) => write!(f, "the display layer: {error}"),
            Failed::Refused(entry, reason) => {
                write!(f, "the display layer refused entry {entry} of a change for reason {reason}")
            }
            Failed::Renderer(error) => write!(f, "drawing: {error}"),
            Failed::Start(error) => f.write_str(error),
        }
    }
}

impl From<io::Error> for Failed {
    fn from(error: io::Error) -> Failed {
        Failed::Layer(error)
    }
}

impl From<PixmanError> for Failed {
    fn from(error: PixmanError) -> Failed {
        Failed::Renderer(error.to_string())
    }
}

impl From<DamageError<PixmanError>> for Failed {
    fn from(error: DamageError<PixmanError>) -> Failed {
        Failed::Renderer(error.to_string())
    }
}

/// Whether `made` failed because the holder is not in front, which a
/// holder learns from an event it may not have read yet.
fn in_back(made: &Result<(), Unmade>) -> bool {
    matches!(made, Err(Unmade::Failed(error)) if error.raw_os_error() == Some(libc::EBUSY))
}

/// Whether a change that was refused for `reason` was for a screen that has
/// no monitor any more, or for a card that is gone: the event that says so is
/// on its way.
fn is_gone(reason: u32) -> bool {
    matches!(reason, REASON_UNPLUGGED | REASON_NO_THING)
}

/// A change's failure, as the screens'.
fn unmade(unmade: Unmade) -> Failed {
    match unmade {
        Unmade::Refused { entry, reason } => Failed::Refused(entry, reason),
        Unmade::Failed(error) => Failed::Layer(error),
    }
}

/// The screens.
pub struct Screens<L: Link> {
    holder: Holder<L>,
    found: Found,
    /// The name and the monitor of each screen a monitor is plugged into.
    connected: Vec<(String, String)>,
    shown: Vec<Screen<L>>,
    /// Whether the desktop is in front: only then is a frame drawn.
    front: bool,
    /// Whether the change that sets the screens' modes, which
    /// [`Screens::arrange`] makes, was refused because the desktop was
    /// not in front: a screen session's window server arranges before
    /// sessiond lends it the front. Frames alone show nothing then, so
    /// the front's coming arranges the screens again.
    unset: bool,
    /// Whether a monitor went that a screen here still shows on. The layer
    /// refuses each change until the screens are arranged without it, for
    /// which its event is on the way: no frame is drawn before that.
    outdated: bool,
    /// The pictures and values of screens that went, which the layer keeps
    /// while the state it was last given has them.
    unused: Vec<u32>,
    /// The cookie of the last change.
    cookie: u64,
    /// Which screen the pointer was last put on.
    pointed: Option<usize>,
    /// The color filter every screen shows through, if one is on (ADR
    /// 0887).
    filter: Option<Filter>,
    /// How the screen the pointer is on is magnified, if it is.
    magnifier: Option<Magnifier>,
    /// The part of a screen that shows over all of it, and which
    /// screen's, while the magnifier is the whole screen.
    view: Option<(usize, View)>,
    /// Where the pointer was when the view last followed it: a
    /// pointer that stays leaves the view where the keys took it.
    followed: Option<Point<f64, Logical>>,
    /// What the renderer knows the lens's box by.
    lens: Id,
}

impl<L: Link> Screens<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// The screens `holder` reaches. None shows until
    /// [`Screens::arrange`].
    pub fn new(holder: Holder<L>) -> Screens<L> {
        Screens {
            holder,
            found: Found::default(),
            connected: Vec::new(),
            shown: Vec::new(),
            front: true,
            unset: false,
            outdated: false,
            unused: Vec::new(),
            cookie: 0,
            pointed: None,
            filter: None,
            magnifier: None,
            view: None,
            followed: None,
            lens: Id::new(),
        }
    }

    /// The screen the pointer is on is magnified as `magnifier` says
    /// from the next frame on, or not at all for `None`; the pointer
    /// is at `pointer` of the desktop. Every screen is drawn anew,
    /// whole, and the pointer's picture too.
    pub fn magnify(&mut self, magnifier: Option<Magnifier>, pointer: Point<f64, Logical>) {
        if magnifier == self.magnifier {
            return;
        }
        self.magnifier = magnifier;
        for screen in &mut self.shown {
            screen.pictures.forget();
            screen.pace.stale();
            if let Some(pointer) = &mut screen.pointer {
                // No pointer shows that was drawn for this size.
                pointer.asked = None;
            }
        }
        self.follow(pointer);
        self.point(pointer);
    }

    /// Whether a part of a screen shows over all of it: the magnifier
    /// is on, as the whole screen.
    pub fn views(&self) -> bool {
        self.view.is_some()
    }

    /// The screen that shows a part of itself over all of it, by its
    /// name, and the zoom nearest to how large it shows a point: what
    /// is drawn for that zoom is drawn for the pixels the person sees,
    /// up to the most a zoom is (ADR 0878). `None` while no screen
    /// does.
    pub fn enlarged(&self) -> Option<(&str, Zoom)> {
        let (of, view) = self.view?;
        let named = &self.shown.get(of)?.named;
        Some((named.name.as_str(), Zoom::nearest(named.zoom.number() * view.times())))
    }

    /// The area of the screen a part of which shows over all of it, and
    /// that part, both on the desktop. `None` while no screen does.
    pub fn viewed(&self) -> Option<(Rectangle<i32, Logical>, Rectangle<i32, Logical>)> {
        let (of, view) = self.view?;
        let screen = self.shown.get(of)?.area();
        let part = view.area();
        let at = screen.loc + Point::from((part.x as i32, part.y as i32));
        Some((screen, Rectangle::new(at, (part.width as i32, part.height as i32).into())))
    }

    /// How many times the magnifier enlarges what is at `at` of the
    /// desktop, and the width and the height of its lens in points if it
    /// is a lens, which is about the pointer: one, and none, away from
    /// what it enlarges.
    pub fn magnified_at(&self, at: Point<f64, Logical>) -> (f64, Option<(f64, f64)>) {
        let Some(magnifier) = self.magnifier else { return (1.0, None) };
        match (magnifier.lens, self.view) {
            (Some(lens), _) => (f64::from(magnifier.percent) / 100.0, Some(lens)),
            (None, Some((of, view))) if self.on(at) == Some(of) => (view.times(), None),
            _ => (1.0, None),
        }
    }

    /// Has the whole screen's view be of the screen the pointer is on,
    /// at `pointer` of the desktop, as large as the magnifier is set,
    /// and follow the pointer there. A screen whose view moved is due
    /// a frame.
    fn follow(&mut self, pointer: Point<f64, Logical>) {
        let whole = self.magnifier.filter(|magnifier| magnifier.lens.is_none());
        self.followed = Some(pointer);
        let Some((magnifier, on)) = whole.zip(self.on(pointer)) else {
            self.view = None;
            return;
        };
        let area = self.shown[on].area().to_f64();
        let within = (pointer.x - area.loc.x, pointer.y - area.loc.y);
        let size = (area.size.w, area.size.h);
        let before = self.view.filter(|(of, view)| *of == on && view.screen() == size);
        let mut view = before.map_or(View::of(size), |(_, view)| view);
        view.enlarge(magnifier.percent, within);
        if let Some(how) = magnifier.pointer {
            view.follow(within, how);
        }
        if before.map(|(_, view)| view) != Some(view) {
            self.shown[on].pace.stale();
        }
        self.view = Some((on, view));
    }

    /// Brings `thing`, a rectangle of the desktop, into the whole
    /// screen's view if it is on the screen that is magnified: what
    /// has the keyboard, the text cursor, or what the screen reader
    /// reads.
    pub fn look_at(&mut self, thing: Rectangle<i32, Logical>) {
        let Some((on, view)) = &mut self.view else { return };
        let screen = &mut self.shown[*on];
        let area = screen.area();
        let Some(shown) = thing.intersection(area) else { return };
        let (at, size) = ((shown.loc - area.loc).to_f64(), shown.size.to_f64());
        if !view.show(&magnify::Area::new(at.x, at.y, size.w, size.h)) {
            return;
        }
        screen.pace.stale();
        // The pointer shows where the view has its place now.
        if let Some(pointer) = self.followed {
            self.place_pointer(pointer);
        }
    }

    /// How the screen at place `at` is seen while the pointer is at
    /// `pointer` of the desktop, on the screen at place `on`.
    fn seen(&self, at: usize, on: Option<usize>, pointer: Point<f64, Logical>) -> Seen {
        let Some(magnifier) = self.magnifier else { return Seen::Plain };
        let times = f64::from(magnifier.percent) / 100.0;
        let smooth = magnifier.smooth;
        match (magnifier.lens, self.view) {
            (Some(size), _) if on == Some(at) => {
                let corner = self.shown[at].area().loc.to_f64();
                let tip = (pointer.x - corner.x, pointer.y - corner.y);
                Seen::Lens { times, tip, size, smooth }
            }
            (None, Some((of, view))) if of == at => {
                let area = view.area();
                Seen::View { times: view.times(), at: (area.x, area.y), smooth }
            }
            _ => Seen::Plain,
        }
    }

    /// The screens show through `filter` from the next frame on, or as
    /// they are drawn for `None`. Returns whether that is a change:
    /// each screen and its pointer are then drawn anew, whole.
    pub fn filter(&mut self, filter: Option<Filter>) -> bool {
        if filter == self.filter {
            return false;
        }
        self.filter = filter;
        for screen in &mut self.shown {
            screen.pictures.forget();
            screen.pace.stale();
            if let Some(pointer) = &mut screen.pointer {
                // No pointer shows that was drawn through this filter.
                pointer.asked = None;
            }
        }
        true
    }

    /// The holder.
    pub fn holder(&self) -> &Holder<L> {
        &self.holder
    }

    /// Whether the desktop is in front.
    pub fn front(&self) -> bool {
        self.front
    }

    /// Reads which screens there are, shows on each that is new or
    /// changed its mode, lets go of those that went, puts each where
    /// `set`, the person's settings, has it, and draws each a first
    /// frame. Returns what of the settings could not be followed, a
    /// line for each thing.
    ///
    /// # Errors
    ///
    /// What the layer's requests fail with, and what the renderer does.
    pub fn arrange(
        &mut self,
        renderer: &mut PixmanRenderer,
        shell: &mut Shell,
        display: &DisplayHandle,
        set: &ScreensSet,
    ) -> Result<Vec<String>, Failed> {
        let mut said = Vec::new();
        self.outdated = false;
        let screens_before = shell.windows.screens();
        let mut found = Found::read(&self.holder)?;
        let named = self.choose(&mut found, set, &mut said)?;
        self.found = found;
        self.connected =
            named.iter().map(|(_, named)| (named.name.clone(), named.monitor.clone())).collect();
        let mut before = core::mem::take(&mut self.shown);
        for on in outputs::outputs(&self.found) {
            let Some((_, named)) = named.iter().find(|(screen, _)| *screen == on.screen) else {
                continue;
            };
            let kept = before.iter().position(|screen| screen.on == on);
            let mut screen = match kept {
                Some(at) => before.remove(at),
                None => self.screen(on, named.clone(), display)?,
            };
            screen.named = named.clone();
            self.shown.push(screen);
        }
        let shown: Vec<layout::Shown<'_>> = self.shown.iter().map(Screen::laid).collect();
        let (areas, unused) = layout::places(&shown, &set.layouts);
        if let Some(why) = unused {
            let names: Vec<&str> = shown.iter().map(|screen| screen.name).collect();
            let names = names.join(", ");
            said.push(format!("the layout for {names} {why}; the screens are side by side"));
        }
        for (screen, area) in self.shown.iter().zip(areas) {
            let (turn, zoom) = (transform(screen.named.turn), screen.named.zoom);
            let scale = if zoom.is_whole() {
                Scale::Integer(zoom.whole())
            } else {
                Scale::Fractional(zoom.number())
            };
            screen.output.change_current_state(None, Some(turn), Some(scale), Some(area.loc));
            shell.windows.space.map_output(&screen.output, area.loc);
        }
        for gone in &before {
            shell.windows.space.unmap_output(&gone.output);
            display.remove_global::<Shell>(gone.global.clone());
        }
        shell.windows.screens_changed(&screens_before);
        shell.panels_follow_screens();
        shell.windows.tell_all();
        self.pointed = None;
        (self.view, self.followed) = (None, None);
        // The banners are put on the screens there are now once this is
        // done, and show with the frame after these.
        let banners = Banners::default();
        // The numbers go with the old places of the screens.
        let numbers = Numbers::default();
        let scene = Scene {
            card: None,
            card_elsewhere: &[],
            windows: &shell.windows,
            panels: &shell.desktopd.surfaces,
            wallpapers: &shell.desktopd.wallpapers,
            over: &[],
            over_is: Thing::Box,
            over_on: None,
            offered: &[],
            live: None,
            help: None,
            preview: None,
            banners: &banners,
            dragged: None,
            level: None,
            numbers: &numbers,
            acting: &[],
            signs: &[],
            mark: None,
            locator: None,
            drag_edge: None,
            leaves: None,
            picturing: None,
        };
        self.first_frames(renderer, &scene)?;
        for mut gone in before {
            gone.waiting.discard();
            let pointer = gone.pointer.iter().flat_map(|pointer| pointer.pictures.numbers());
            let own = gone.pictures.numbers().chain(pointer).chain(gone.direct.numbers());
            self.unused.extend(own.chain([gone.mode_value]));
        }
        self.drop_unused()?;
        Ok(said)
    }

    /// Lets go of what the screens that went had. The change of the first
    /// frames stopped showing it; where that one was not made, it is let go
    /// of after the next.
    fn drop_unused(&mut self) -> io::Result<()> {
        for number in core::mem::take(&mut self.unused) {
            match self.holder.drop_object(number) {
                Err(error) if error.raw_os_error() == Some(libc::EBUSY) => {
                    self.unused.push(number);
                }
                dropped => dropped?,
            }
        }
        Ok(())
    }

    /// The name and the monitor of every screen a monitor is plugged into,
    /// the ones that are not in use among them.
    pub fn connected(&self) -> impl Iterator<Item = (&str, &str)> {
        self.connected.iter().map(|(name, monitor)| (name.as_str(), monitor.as_str()))
    }

    /// What each screen with a monitor is called and how the person
    /// has set it to show, by the screen's number. `found` is left
    /// with the mode each is to show in, and with none for a screen
    /// that is set not to be in use. What cannot be followed goes to
    /// `said`.
    fn choose(
        &self,
        found: &mut Found,
        set: &ScreensSet,
        said: &mut Vec<String>,
    ) -> io::Result<Vec<(u32, Named)>> {
        let mut named = Vec::new();
        let mut unused = Vec::new();
        for at in 0..found.screens.len() {
            let (info, Some(preferred)) = found.screens[at] else { continue };
            let thing = found.things.iter().find(|thing| thing.id == info.id);
            let card = self.holder.card(info.card)?;
            let name =
                format!("{}/{}", wire::text(&card.name), thing.map_or(0, |thing| thing.index));
            let monitor = format!("{} {}", wire::text(&info.maker), wire::text(&info.name));
            let monitor = monitor.trim().to_owned();
            let screen = set.of(&name, &monitor);
            let mut mode = preferred;
            if let Some(wanted) = screen.mode {
                match layout::mode(&self.holder.modes(&info)?, wanted) {
                    Some(chosen) => mode = chosen,
                    None => said.push(format!(
                        "the screen {name} has no mode {wanted}; it shows in the one its monitor \
                         prefers"
                    )),
                }
            }
            found.screens[at].1 = Some(mode);
            if screen.used == Some(false) {
                unused.push((at, found.screens[at].1.take()));
            }
            let (zoom, turn) = (screen.zoom.unwrap_or_default(), screen.turn.unwrap_or_default());
            named.push((info.id, Named { name, monitor, zoom, turn }));
        }
        // The person is not left with no screen to set one right on.
        if !unused.is_empty() && found.screens.iter().all(|(_, mode)| mode.is_none()) {
            said.push("no screen is set to be in use; the desktop shows on every one".to_owned());
            for (at, mode) in unused {
                found.screens[at].1 = mode;
            }
        }
        Ok(named)
    }

    /// A screen for `on`: its pictures, its pointer plane's, and what
    /// the programs are told of it.
    fn screen(
        &self,
        on: outputs::Output,
        named: Named,
        display: &DisplayHandle,
    ) -> io::Result<Screen<L>> {
        let (holder, found) = (&self.holder, &self.found);
        let size = (on.mode.width, on.mode.height);
        let pictures = Pictures::make(holder, on.card, FORMAT_XRGB8888, size)?;
        let takes = |plane: &&display::abi::PlaneInfo| {
            plane.kind == PLANE_POINTER
                && plane.card == on.card
                && (plane.fixed_pipe == on.pipe || plane.fixed_pipe == 0)
                && plane.formats.contains(&FORMAT_ARGB8888)
                && plane.width_max >= SIDE
                && plane.height_max >= SIDE
        };
        let pointer = match found.planes.iter().find(takes) {
            Some(plane) => {
                let side = plane.width_max.min(plane.height_max).min(SIDE_MOST);
                Some(PointerPlane {
                    plane: plane.id,
                    side,
                    pictures: Pictures::make(holder, on.card, FORMAT_ARGB8888, (side, side))?,
                    asked: None,
                })
            }
            None => None,
        };
        let info = found.screens.iter().find(|(info, _)| info.id == on.screen);
        let info = info.map_or_default(|(info, _)| *info);
        let output = Output::new(
            named.name.clone(),
            PhysicalProperties {
                size: (info.width_mm as i32, info.height_mm as i32).into(),
                subpixel: Subpixel::Unknown,
                make: wire::text(&info.maker).to_owned(),
                model: wire::text(&info.name).to_owned(),
            },
        );
        let mode = Mode {
            size: (on.mode.width as i32, on.mode.height as i32).into(),
            refresh: on.mode.refresh_mhz as i32,
        };
        output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            Some(Scale::Integer(1)),
            None,
        );
        output.set_preferred(mode);
        Ok(Screen {
            on,
            named,
            global: output.create_global::<Shell>(display),
            tracker: OutputDamageTracker::from_output(&output),
            tracked: None,
            output,
            mode_value: holder.make_mode(&on.mode)?,
            pictures,
            pace: Pace::default(),
            pointer,
            smoothed: None,
            direct: Direct::default(),
            at_once: false,
            waiting: Waiting::default(),
        })
    }

    /// Draws every screen a whole frame and shows them with one change,
    /// which sets the modes and may blank. No pointer shows until the
    /// frames after.
    fn first_frames(
        &mut self,
        renderer: &mut PixmanRenderer,
        scene: &Scene<'_>,
    ) -> Result<(), Failed> {
        let mut made = Vec::new();
        let filter = self.filter.as_ref();
        // The magnifier comes with the frame after: these show every
        // screen there is, whole.
        let plain = Drawn { scene, pointing: None, filter, seen: Seen::Plain, lens: &self.lens };
        for screen in &mut self.shown {
            screen.pictures.forget();
            let (picture, _) = screen.draw(renderer, &plain)?;
            screen.pictures.drew();
            made.push((picture, screen.mode_value));
        }
        let on: Vec<outputs::Output> = self.shown.iter().map(|screen| screen.on).collect();
        let mut change = outputs::change(&self.found, &on, &made);
        for plane in self.found.planes.iter().filter(|plane| plane.kind == PLANE_POINTER) {
            change.set(plane.id, PLANE_PICTURE, 0);
        }
        let made = self.holder.change(&mut change);
        for screen in &mut self.shown {
            screen.pace.reset();
            screen.pace.stale();
            if let Some(pointer) = &mut screen.pointer {
                pointer.asked = None;
            }
            if made.is_ok() {
                // The call waited until every screen showed its frame.
                screen.direct.composed(&self.holder);
                screen.direct.all_shown();
            }
        }
        self.unset = in_back(&made);
        if self.unset {
            self.front = false;
            return Ok(());
        }
        self.outdated = matches!(made, Err(Unmade::Refused { reason, .. }) if is_gone(reason));
        if self.outdated {
            return Ok(());
        }
        made.map_err(unmade)
    }

    /// Whether a frame that is drawn shows.
    fn shows(&self) -> bool {
        self.front && !self.outdated
    }

    /// What `event` of the layer's means: the screens take from it what
    /// is theirs.
    pub fn told(&mut self, event: &DisplayEvent) -> Told {
        let pipe = event.thing;
        match event.kind {
            EVENT_SHOWN | EVENT_BEAT => {
                let Some(screen) = self.of_pipe(pipe) else { return Told::Nothing };
                let change = (event.kind == EVENT_SHOWN).then_some(event.cookie);
                if let Some(cookie) = change {
                    screen.direct.shown(cookie);
                }
                let (time, beat) = (event.time_ns, event.count);
                screen.waiting.shown(&screen.output, &screen.on.mode, change, time, beat);
                if core::mem::take(&mut screen.at_once) {
                    // The next frame waits for no beat either.
                    screen.pace.reset();
                } else {
                    let period = period_ns(screen.on.mode.refresh_mhz);
                    screen.pace.shown(event.time_ns, event.deadline_ns, period);
                }
                Told::Shown(screen.output.clone(), event.time_ns)
            }
            EVENT_FAILED => {
                if let Some(screen) = self.of_pipe(pipe) {
                    screen.lost();
                }
                Told::Nothing
            }
            EVENT_BACK => {
                self.front = false;
                for screen in &mut self.shown {
                    screen.pace.reset();
                    screen.waiting.discard();
                }
                Told::Nothing
            }
            EVENT_FRONT => {
                self.front = true;
                self.shown.iter_mut().for_each(Screen::lost);
                if self.unset { Told::Rearrange } else { Told::Front }
            }
            EVENT_SCREEN | EVENT_OVERFLOW => Told::Rearrange,
            _ => Told::Nothing,
        }
    }

    /// The screen `pipe` feeds.
    fn of_pipe(&mut self, pipe: u32) -> Option<&mut Screen<L>> {
        self.shown.iter_mut().find(|screen| screen.on.pipe == pipe)
    }

    /// What the screens show changed: each is due a frame.
    pub fn stale(&mut self) {
        self.shown.iter_mut().for_each(|screen| screen.pace.stale());
    }

    /// The output of each screen that shows.
    pub fn outputs(&self) -> Vec<Output> {
        self.shown.iter().map(|screen| screen.output.clone()).collect()
    }

    /// When each screen's frames must arrive, as the frame clock tells
    /// programs (`crate::frame_clock`): its refresh, and its lead, with
    /// the size of its mode in pixels as it is turned: the size of a
    /// window that fills it at a zoom of 1. No screen of windowd's
    /// refreshes when a frame is ready, so no flag is set.
    pub fn beats(&self) -> Vec<Beat> {
        let timing = |screen: &Screen<L>| Timing {
            refresh_ns: period_ns(screen.on.mode.refresh_mhz)
                .map_or(0, |period| u32::try_from(period).unwrap_or(u32::MAX)),
            lead_ns: u32::try_from(screen.pace.lead_ns()).unwrap_or(u32::MAX),
            flags: 0,
        };
        let beat = |screen: &Screen<L>| {
            let mode = (screen.on.mode.width, screen.on.mode.height);
            let size = if screen.named.turn.sideways() { (mode.1, mode.0) } else { mode };
            (screen.output.clone(), timing(screen), size)
        };
        self.shown.iter().map(beat).collect()
    }

    /// The frames of all screens since this was last called.
    #[cfg(feature = "test-input")]
    pub fn take_tally(&mut self) -> tally::Tally {
        let all = self.shown.iter_mut().map(|screen| screen.pace.tally.take());
        all.fold(tally::Tally::default(), tally::Tally::and)
    }

    /// The screens as a picture is taken of them, in their order.
    pub fn as_pictured(&self) -> Vec<On> {
        let on = |screen: &Screen<L>| {
            let (width, height) = (screen.on.mode.width as i32, screen.on.mode.height as i32);
            let sideways = screen.named.turn.sideways();
            let size = if sideways { (height, width) } else { (width, height) };
            On { area: screen.area(), zoom: screen.named.zoom, size }
        };
        self.shown.iter().map(on).collect()
    }

    /// When the next frame is to be drawn, on the monotonic clock, if
    /// one is due.
    pub fn due(&mut self, now_ns: u64) -> Option<u64> {
        if !self.shows() {
            return None;
        }
        self.shown.iter_mut().filter_map(|screen| screen.pace.due(now_ns)).min()
    }

    /// The output of each screen that [`Screens::draw`] draws a frame for at
    /// `now_ns`.
    pub fn drawn_at(&mut self, now_ns: u64) -> Vec<Output> {
        let shown = if self.shows() { &mut self.shown[..] } else { &mut [] };
        let due = |screen: &mut Screen<L>| {
            let is_due = screen.pace.due(now_ns).is_some_and(|due| due <= now_ns);
            is_due.then(|| screen.output.clone())
        };
        shown.iter_mut().filter_map(due).collect()
    }

    /// Draws a frame for each screen that is due one at `now_ns`.
    ///
    /// # Errors
    ///
    /// What the layer's requests fail with, and what the renderer does.
    pub fn draw(
        &mut self,
        renderer: &mut PixmanRenderer,
        shell: &Shell,
        scene: &Scene<'_>,
        pointing: &Pointing<'_>,
        now_ns: u64,
    ) -> Result<(), Failed> {
        if !self.shows() {
            return Ok(());
        }
        let on = self.on(pointing.at);
        for at in 0..self.shown.len() {
            if self.shown[at].pace.due(now_ns).is_none_or(|due| due > now_ns) {
                continue;
            }
            let pointer = (on == Some(at)).then_some(pointing);
            self.cookie += 1;
            let seen = self.seen(at, on, pointing.at);
            let screen = &mut self.shown[at];
            let filter = self.filter.as_ref();
            let drawn = Drawn { scene, pointing: pointer, filter, seen, lens: &self.lens };
            let made = screen.frame(&self.holder, renderer, shell, &drawn, self.cookie);
            match made {
                // The place the pointer was put at was reckoned from
                // the hot spot its picture had before.
                Ok(true) => self.point(pointing.at),
                Ok(false) => {}
                Err(Failed::Layer(error)) if error.raw_os_error() == Some(libc::EBUSY) => {
                    // The layer's event that says so is on its way.
                    self.shown[at].lost();
                    self.front = false;
                    return Ok(());
                }
                Err(Failed::Refused(_, reason)) if is_gone(reason) => {
                    // As in `first_frames`: the event arranges the screens.
                    self.shown[at].lost();
                    self.outdated = true;
                    return Ok(());
                }
                Err(failed) => {
                    // The picture is drawn in part, and shows as it was.
                    self.shown[at].lost();
                    return Err(failed);
                }
            }
        }
        Ok(())
    }

    /// The screen the place `at` of the desktop is on: its name, its
    /// monitor's maker and model, which may be nothing, and its zoom.
    pub fn named_at(&self, at: Point<f64, Logical>) -> Option<(&str, &str, Zoom)> {
        let named = &self.shown[self.on(at)?].named;
        Some((named.name.as_str(), named.monitor.as_str(), named.zoom))
    }

    /// The layout of `layouts` that is in use, once the screen named `name`
    /// has the zoom `zoom` and the others stand to it as they did, if that
    /// moves one.
    pub fn layout_with(&self, name: &str, zoom: Zoom, layouts: &[Places]) -> Option<Places> {
        let changed = self.shown.iter().position(|screen| screen.named.name == name)?;
        let shown: Vec<layout::Shown<'_>> = self.shown.iter().map(Screen::laid).collect();
        let screen = &self.shown[changed];
        let mode = (screen.on.mode.width, screen.on.mode.height);
        let size = layout::area(mode, screen.named.turn, zoom);
        layout::kept(&shown, layouts, changed, size)
    }

    /// Which screen the place `at` of the desktop is on.
    fn on(&self, at: Point<f64, Logical>) -> Option<usize> {
        self.shown.iter().position(|screen| screen.area().to_f64().contains(at))
    }

    /// Whether the screen the place `at` of the desktop is on has had a
    /// frame drawn since anything it shows last changed.
    pub fn is_drawn(&self, at: Point<f64, Logical>) -> bool {
        self.shows() && self.on(at).is_some_and(|at| !self.shown[at].pace.is_stale())
    }

    /// The place nearest to `at` that is on a screen.
    pub fn within(&self, at: Point<f64, Logical>) -> Point<f64, Logical> {
        let nearest = |screen: &Screen<L>| {
            let area = screen.area().to_f64();
            let x = at.x.clamp(area.loc.x, area.loc.x + area.size.w - 1.0);
            let y = at.y.clamp(area.loc.y, area.loc.y + area.size.h - 1.0);
            Point::<f64, Logical>::from((x, y))
        };
        let far = |to: &Point<f64, Logical>| (to.x - at.x).powi(2) + (to.y - at.y).powi(2);
        let nearest =
            self.shown.iter().map(nearest).min_by(|one, other| far(one).total_cmp(&far(other)));
        nearest.unwrap_or_default()
    }

    /// The first screen's last frame windowd composed, scaled down to
    /// `size` (width, height) as XRGB8888 rows with nothing between
    /// them, for the picture under a prompt. None while the screen has
    /// composed none, or shows a program's own buffer straight, which
    /// windowd has no copy of.
    pub fn picture(&mut self, renderer: &mut PixmanRenderer, size: (u32, u32)) -> Option<Vec<u8>> {
        let screen = self.shown.first_mut()?;
        if screen.direct.shows() || screen.pictures.drawn == 0 {
            return None;
        }
        let from = (screen.on.mode.width, screen.on.mode.height);
        let pictures = &mut screen.pictures;
        let last = (pictures.next + pictures.made.len() - 1) % pictures.made.len();
        let mut scaled = None;
        let scale = &mut |bytes: &[Cell<u8>], row_bytes: usize| {
            scaled = Some(scale_down(bytes, row_bytes, from, size));
        };
        L::change(&mut pictures.made[last].1, renderer, scale).ok()?;
        scaled
    }

    /// The first screen's area of the desktop, which a device that
    /// points at places points into.
    pub fn first(&self) -> Option<Rectangle<i32, Logical>> {
        self.shown.first().map(Screen::area)
    }

    /// Puts the pointer at `at` of the desktop, at once. The screen it
    /// came to and the one it left are due a frame, which shows it on
    /// the one and takes it from the other.
    pub fn point(&mut self, at: Point<f64, Logical>) {
        let on = self.on(at);
        if on != self.pointed {
            for crossed in [on, self.pointed].into_iter().flatten() {
                if let Some(screen) = self.shown.get_mut(crossed) {
                    screen.pace.stale();
                }
            }
            self.pointed = on;
        }
        if self.followed != Some(at) {
            self.follow(at);
            let lens = self.magnifier.is_some_and(|magnifier| magnifier.lens.is_some());
            if let Some(screen) = on.and_then(|on| self.shown.get_mut(on)).filter(|_| lens) {
                // The lens goes where the pointer does.
                screen.pace.stale();
            }
        }
        self.place_pointer(at);
    }

    /// Has the pointer's plane show the pointer where the place `at`
    /// of the desktop shows on its screen.
    fn place_pointer(&mut self, at: Point<f64, Logical>) {
        let on = self.on(at);
        let Some(screen) = on.map(|on| &self.shown[on]) else { return };
        let Some(pointer) = &screen.pointer else { return };
        // On a screen that shows a part of itself the pointer is where
        // the view shows its place.
        let within = at - screen.area().loc.to_f64();
        let zoom = screen.named.zoom.number();
        let within = match self.view {
            // The picture is drawn larger and from a whole pixel: the
            // pointer is counted from the same one, so that its tip is
            // over the enlarged pixel a press reaches.
            Some((of, view)) if Some(of) == on => {
                let scale = zoom * view.times();
                let area = view.area();
                let (left, top) = magnify::view_shift((area.x, area.y), scale);
                within.to_physical(scale).to_i32_floor() - Point::from((left, top))
            }
            _ => within.to_physical(zoom).to_i32_floor(),
        };
        let pixel = screen.turned(Rectangle::new(within, Size::from((1, 1)))).loc;
        if self.front {
            // A holder that went to the back meanwhile moves nothing,
            // and is told so by an event.
            // Far off a magnified screen is off it still.
            let near = |at: i32| at.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
            let _ = self.holder.move_pointer(pointer.plane, near(pixel.x), near(pixel.y));
        }
    }

    /// The picture of a program's buffer the screen at place `at`
    /// shows, if it shows one, and how many buffers it keeps from
    /// their programs.
    #[cfg(test)]
    pub fn straight(&self, at: usize) -> (Option<u32>, usize) {
        self.shown[at].direct.state()
    }

    /// The size of the screen at place `at`, and the pixels of
    /// windowd's own it last showed.
    #[cfg(test)]
    pub fn pixels(&mut self, at: usize) -> ((u32, u32), &mut L::Pixels) {
        let screen = &mut self.shown[at];
        let pictures = &mut screen.pictures;
        let last = (pictures.next + pictures.made.len() - 1) % pictures.made.len();
        ((screen.on.mode.width, screen.on.mode.height), &mut pictures.made[last].1)
    }

    /// The side of the pointer's picture on the screen at place `at`,
    /// and the pixels of the one it last showed, if the screen has a
    /// plane for the pointer.
    #[cfg(test)]
    pub fn pointer_pixels(&mut self, at: usize) -> Option<(u32, &mut L::Pixels)> {
        let plane = self.shown[at].pointer.as_mut()?;
        let pictures = &mut plane.pictures;
        let last = (pictures.next + pictures.made.len() - 1) % pictures.made.len();
        Some((plane.side, &mut pictures.made[last].1))
    }
}

impl<L: Link> Screen<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Its area of the desktop.
    fn area(&self) -> Rectangle<i32, Logical> {
        let mode = (self.on.mode.width, self.on.mode.height);
        let size = layout::area(mode, self.named.turn, self.named.zoom);
        Rectangle::new(self.output.current_location(), size)
    }

    /// The screen, as a layout looks at it.
    fn laid(&self) -> layout::Shown<'_> {
        let (name, monitor) = (self.named.name.as_str(), self.named.monitor.as_str());
        layout::Shown { name, monitor, size: self.area().size }
    }

    /// The rectangle of the screen's picture that shows `rect` of the
    /// frame as it is drawn, upright: the same where the picture is
    /// not turned.
    fn turned(&self, rect: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
        // As the renderer turns what it draws.
        let turn = transform(self.named.turn).invert();
        let mode = Size::from((self.on.mode.width as i32, self.on.mode.height as i32));
        turn.transform_rect_in(rect, &turn.transform_size(mode))
    }

    /// A frame may not have shown, or what shows is not known: the next
    /// frame is drawn whole and at once.
    fn lost(&mut self) {
        self.pictures.forget();
        self.direct.lost();
        self.waiting.discard();
        self.pace.reset();
        self.pace.stale();
        if let Some(pointer) = &mut self.pointer {
            pointer.pictures.forget();
        }
    }

    /// The one buffer of a program's that is all the screen shows, if
    /// one is and the card shows it from where the program drew it,
    /// with the picture that is made of it (ADR 0728).
    fn straight(
        &mut self,
        holder: &Holder<L>,
        shell: &Shell,
        drawn: &Drawn<'_, '_>,
    ) -> Option<(u32, Fit)> {
        // No card of Phase 20 turns a picture: windowd does, as it
        // draws. Nor does one change a picture's colors or show it
        // larger: what a filter or the magnifier shows is not what the
        // program drew.
        if self.named.turn != Turn::None || drawn.filter.is_some() || drawn.seen != Seen::Plain {
            return None;
        }
        let scene = drawn.scene;
        let area = self.area();
        let surface = scene.alone(area)?;
        let mode = (self.on.mode.width, self.on.mode.height);
        let fit = direct::fit(&surface, mode, area.size, self.direct.seen())?;
        let file = shell.files.of(&fit.buffer);
        let picture = self.direct.picture(holder, &self.on, &fit, file)?;
        Some((picture, fit))
    }

    /// Adds to `change` that `rects` of the main plane's picture
    /// changed.
    fn changed(&self, change: &mut ChangeBytes, rects: Vec<Rectangle<i32, Physical>>) {
        for rect in few(rects) {
            let (at, size) = (rect.loc, rect.size);
            let packed = wire::rect(at.x as i16, at.y as i16, size.w as u16, size.h as u16);
            change.set(self.on.plane, PLANE_CHANGED, packed);
        }
    }

    /// Has the damage tracker reckon with `scale` pixels to a point,
    /// or with the screen's own for `None`. A tracker that reckoned
    /// otherwise knows nothing of what the pictures hold.
    fn track(&mut self, scale: Option<f64>) {
        if scale == self.tracked {
            return;
        }
        self.tracked = scale;
        self.tracker = match scale {
            None => OutputDamageTracker::from_output(&self.output),
            Some(scale) => {
                let mode = (self.on.mode.width as i32, self.on.mode.height as i32);
                OutputDamageTracker::new(mode, scale, transform(self.named.turn))
            }
        };
        self.pictures.forget();
    }

    /// Where the lens is in the screen's frame, upright, for a lens of
    /// `size` with the pointer's tip at `tip` of the screen: its box,
    /// the box inside the dark line around it, and inside the theme's
    /// line what it shows.
    fn lens_at(&self, tip: (f64, f64), size: (f64, f64)) -> [Rectangle<i32, Physical>; 3] {
        let area = self.area();
        let screen = (f64::from(area.size.w), f64::from(area.size.h));
        let lens = magnify::lens_box(tip, size, screen);
        let (at, size) = ((lens.x as i32, lens.y as i32), (lens.width as i32, lens.height as i32));
        let onto = Onto::new(area, self.named.zoom.number());
        [0, LENS_EDGE, LENS_EDGE + LENS_LINE].map(|inset| {
            let at = area.loc + Point::from((at.0 + inset, at.1 + inset));
            onto.rect(Rectangle::new(at, Size::from((size.0 - 2 * inset, size.1 - 2 * inset))))
        })
    }

    /// Draws the lens over the frame in `pixels`, in the boxes `lens`
    /// as [`Screen::lens_at`] gives them: its two lines, and inside
    /// them what `scene` shows there `times` larger about the
    /// pointer's tip, at `tip` of the screen.
    fn draw_lens(
        &self,
        renderer: &mut PixmanRenderer,
        pixels: &mut L::Pixels,
        scene: &Scene<'_>,
        (times, tip): (f64, (f64, f64)),
        [outer, line, inner]: [Rectangle<i32, Physical>; 3],
    ) -> Result<(), Failed> {
        let zoom = self.named.zoom.number();
        let scale = zoom * times;
        let area = self.area();
        let onto = Onto::seen_from(area, scale, magnify::lens_shift(tip, zoom, scale));
        let pieces = scene.pieces(renderer, area, onto)?;
        let theme = scene.windows.theme();
        let mode = Size::from((self.on.mode.width as i32, self.on.mode.height as i32));
        let mut target = renderer.bind(pixels)?;
        let mut frame = renderer.render(&mut target, mode, transform(self.named.turn).invert())?;
        frame.clear(Color32F::new(0.0, 0.0, 0.0, 1.0), &[outer])?;
        frame.clear(ground_of(theme.lens_border_color), &[line])?;
        frame.clear(ground_of(theme.ground), &[inner])?;
        for piece in pieces.iter().rev() {
            piece.draw_in_place(&mut frame, scale, inner)?;
        }
        // pixman has drawn by the time it returns: nothing to wait for.
        let _ = frame.finish()?;
        Ok(())
    }

    /// Draws what the screen shows into the picture that is next, as
    /// `drawn` has it seen and colored. Returns the picture and the
    /// rectangles of it that changed.
    fn draw(
        &mut self,
        renderer: &mut PixmanRenderer,
        drawn: &Drawn<'_, '_>,
    ) -> Result<(u32, Vec<Rectangle<i32, Physical>>), Failed> {
        let Drawn { scene, filter, seen, .. } = *drawn;
        let zoom = self.named.zoom;
        let area = self.area();
        let onto = match seen {
            Seen::View { times, at, .. } => {
                let scale = zoom.number() * times;
                self.track(Some(scale));
                Onto::seen_from(area, scale, magnify::view_shift(at, scale))
            }
            Seen::Plain | Seen::Lens { .. } => {
                self.track(None);
                Onto::new(area, zoom.number())
            }
        };
        let filter_of_all = scene.smoothing(&self.named.name, seen.smoothing(zoom));
        if self.smoothed.replace(filter_of_all).is_some_and(|before| before != filter_of_all) {
            // What did not change shows otherwise all the same.
            self.pictures.forget();
        }
        let age = self.pictures.age();
        let mut pieces = scene.pieces(renderer, area, onto)?;
        let lens = match seen {
            Seen::Lens { times, tip, size, .. } => Some(((times, tip), self.lens_at(tip, size))),
            _ => None,
        };
        if let Some((_, [outer, ..])) = lens {
            // The box itself shows nothing here: it has the tracker
            // draw anew what the lens leaves, and say what changed
            // under it.
            let clear = Color32F::TRANSPARENT;
            let (id, commit) = (drawn.lens.clone(), CommitCounter::default());
            let lens =
                SolidColorRenderElement::new(id, outer, commit, clear, PieceKind::Unspecified);
            pieces.insert(0, Piece::Solid(lens));
        }
        renderer.upscale_filter(filter_of_all)?;
        let (picture, pixels) = self.pictures.target();
        let ground = ground_of(scene.windows.theme().ground);
        let mut changed = {
            // Magnified, a piece may reach further from the frame
            // than the renderer counts.
            let mode = Size::from((self.on.mode.width as i32, self.on.mode.height as i32));
            let upright = transform(self.named.turn).transform_size(mode);
            let pieces: Vec<_> = pieces.iter().map(|piece| Near::new(piece, upright)).collect();
            let mut target = renderer.bind(pixels)?;
            let drawn = self.tracker.render_output(renderer, &mut target, age, &pieces, ground)?;
            drawn.damage.cloned().unwrap_or_default()
        };
        if let Some((about, boxes)) = lens
            && changed.iter().any(|rect| rect.overlaps(boxes[0]))
        {
            // What changed under the lens, or the lens itself: all of
            // the box is drawn anew. The picture is taken out for it
            // and put back, since the screen is looked at meanwhile.
            let next = self.pictures.next;
            let (_, mut pixels) = self.pictures.made.swap_remove(next);
            let lens = self.draw_lens(renderer, &mut pixels, scene, about, boxes);
            self.pictures.made.push((picture, pixels));
            let last = self.pictures.made.len() - 1;
            self.pictures.made.swap(next, last);
            lens?;
            changed.push(boxes[0]);
        }
        let changed: Vec<_> = changed.into_iter().map(|rect| self.turned(rect)).collect();
        if let Some(filter) = filter
            && !changed.is_empty()
        {
            // What was just drawn, and no pixel of it twice.
            let parts = parts(&changed);
            let (_, pixels) = self.pictures.target();
            let filtered = &mut |bytes: &[Cell<u8>], row_bytes| {
                filter.apply(bytes, row_bytes, &parts, false);
            };
            L::change(pixels, renderer, filtered)?;
        }
        Ok((picture, changed))
    }

    /// Draws the screen a frame, with the pointer's picture if the
    /// pointer is on it, and asks the layer to show it at the next beat
    /// without waiting. When all the screen shows is one buffer of a
    /// program's that the card shows from where it is, nothing is
    /// drawn: the layer is asked to show that buffer's picture
    /// ([`direct`]), at once if the program said its frames need not
    /// wait ([`tearing`]). A frame in which nothing changed is not shown;
    /// the beat alone is asked for if a program on the screen waits to
    /// hear of one. Returns whether the pointer's picture is another.
    fn frame(
        &mut self,
        holder: &Holder<L>,
        renderer: &mut PixmanRenderer,
        shell: &Shell,
        drawn: &Drawn<'_, '_>,
        cookie: u64,
    ) -> Result<bool, Failed> {
        let started = monotonic_ns();
        let Drawn { pointing, filter, seen, .. } = *drawn;
        let mut straight = self.straight(holder, shell, drawn);
        let lone = straight.as_ref().map(|(_, fit)| fit.surface.clone());
        let at_once = lone.as_ref().is_some_and(tearing::at_once);
        // A frame that still waits for its beat is one the screen was
        // lost sight of after: this one, drawn whole, takes its place,
        // so that busy says only that the desktop is not in front.
        let when = if at_once { NOW } else { 0 };
        let mut change = ChangeBytes::new(NO_WAIT | NEWEST_WINS | when, cookie);
        // Whether the frame is one of windowd's own after a program's.
        let back = straight.is_none() && self.direct.shows();
        let mut drew = false;
        match &mut straight {
            Some((picture, fit)) => {
                if self.direct.shows_another(*picture) {
                    change.set(self.on.plane, PLANE_PICTURE, u64::from(*picture));
                }
                self.changed(&mut change, core::mem::take(&mut fit.changed));
            }
            None => {
                if back {
                    // What its own pictures hold is long out of date.
                    self.pictures.forget();
                }
                let (picture, changed) = self.draw(renderer, drawn)?;
                drew = !changed.is_empty();
                if back || (drew && self.pictures.made.len() > 1) {
                    change.set(self.on.plane, PLANE_PICTURE, u64::from(picture));
                }
                self.changed(&mut change, changed);
            }
        }
        let main = !change.is_empty();
        let pointer = self.point(renderer, pointing, (filter, seen.times()), &mut change)?;
        // A beat that is only asked for comes when it comes.
        let at_once = at_once && !change.is_empty();
        if change.is_empty() {
            if !shell.owes_frame(&self.output) {
                self.pace.unchanged();
                return Ok(false);
            }
            holder.ask_beat(self.on.pipe)?;
        } else {
            holder.change(&mut change).map_err(unmade)?;
        }
        self.at_once = at_once;
        let mut kind = Kind::empty();
        kind.set(Kind::ZeroCopy, lone.is_some());
        kind.set(Kind::Vsync, !at_once);
        let asked = shell.feedback(&self.output, lone.as_ref());
        self.waiting.handed(cookie, asked, kind, at_once.then_some(started));
        if drew {
            self.pictures.drew();
        }
        match straight {
            Some((picture, fit)) if main => self.direct.asked(cookie, picture, fit),
            None if back => self.direct.composed(holder),
            _ => {}
        }
        if let (Some(asked), Some(plane)) = (pointer, &mut self.pointer) {
            plane.asked = asked;
            if asked.is_some() {
                plane.pictures.drew();
            }
        }
        self.pace.drawn(monotonic_ns().saturating_sub(started));
        Ok(pointer.is_some_and(|asked| asked.is_some()))
    }

    /// Adds to `change` what makes the pointer plane show the pointer
    /// `pointing` describes, or no pointer for `None`, if it does not
    /// show that already, drawing the pointer's picture if need be:
    /// through `filter` if one is on, and `times` larger than it is
    /// for the magnifier. Returns what the plane is then asked to
    /// show, if that is new.
    fn point(
        &mut self,
        renderer: &mut PixmanRenderer,
        pointing: Option<&Pointing<'_>>,
        (filter, times): (Option<&Filter>, f64),
        change: &mut ChangeBytes,
    ) -> Result<Option<Option<u64>>, Failed> {
        let turn = transform(self.named.turn).invert();
        let Some(plane) = &mut self.pointer else { return Ok(None) };
        let side = plane.side as i32;
        let zoom = self.named.zoom.number() * times;
        let drawn = pointing.and_then(|pointing| {
            let Pointing { shown, own, turn, .. } = *pointing;
            let ready = pointer::ready(renderer, shown, own, zoom, plane.side, turn)?;
            Some((pointing.picture, ready))
        });
        let wanted = drawn.as_ref().map(|(picture, _)| *picture);
        if wanted == plane.asked {
            return Ok(None);
        }
        let Some((_, pointer::Ready { drawn, zoom, spot })) = drawn else {
            change.set(plane.plane, PLANE_PICTURE, 0);
            return Ok(Some(None));
        };
        let (picture, pixels) = plane.pictures.target();
        let all = Rectangle::from_size(Size::from((side, side)));
        {
            let mut target = renderer.bind(pixels)?;
            let mut frame = renderer.render(&mut target, all.size, turn)?;
            frame.clear(Color32F::TRANSPARENT, &[all])?;
            draw_render_elements(&mut frame, zoom, &drawn, &[all])?;
            // pixman has drawn by the time it returns: nothing to wait
            // for.
            let _ = frame.finish()?;
        }
        if let Some(filter) = filter {
            let whole = [(0, 0, plane.side as usize, plane.side as usize)];
            let filtered = &mut |bytes: &[Cell<u8>], row_bytes| {
                filter.apply(bytes, row_bytes, &whole, true);
            };
            L::change(pixels, renderer, filtered)?;
        }
        // The pixel of the picture, as it is turned, that shows the
        // spot.
        let spot = Point::<i32, Physical>::from((spot.0 as i32, spot.1 as i32));
        let spot = Rectangle::new(spot, Size::from((1, 1)));
        let spot = turn.transform_rect_in(spot, &all.size).loc;
        let spot = (spot.x.clamp(0, side - 1) as u64, spot.y.clamp(0, side - 1) as u64);
        change.set(plane.plane, PLANE_PIPE, u64::from(self.on.pipe));
        change.set(plane.plane, PLANE_PICTURE, u64::from(picture));
        change.set(plane.plane, PLANE_HOT_SPOT, spot.0 | spot.1 << 16);
        Ok(Some(wanted))
    }
}

/// `rects` as parts of a picture for a filter: what of each lies in no
/// rectangle before it, since the rectangles a frame changed may
/// overlap.
fn parts(rects: &[Rectangle<i32, Physical>]) -> Vec<Part> {
    let mut apart: Vec<Rectangle<i32, Physical>> = Vec::with_capacity(rects.len());
    for rect in rects {
        let new = rect.subtract_rects(apart.iter().copied());
        apart.extend(new);
    }
    let part = |rect: Rectangle<i32, Physical>| {
        // A rectangle that begins left of or above the picture is cut
        // there.
        let (left, top) = (rect.loc.x.max(0), rect.loc.y.max(0));
        let (right, bottom) = (rect.loc.x + rect.size.w, rect.loc.y + rect.size.h);
        let (wide, high) = ((right - left).max(0), (bottom - top).max(0));
        (left as usize, top as usize, wide as usize, high as usize)
    };
    apart.into_iter().map(part).collect()
}

/// `rects`, or the one rectangle around them when they are more than a
/// change names.
fn few(rects: Vec<Rectangle<i32, Physical>>) -> Vec<Rectangle<i32, Physical>> {
    if rects.len() <= RECTS_MAX {
        return rects;
    }
    let around = rects.iter().copied().reduce(Rectangle::merge);
    around.into_iter().collect()
}

/// The `bytes` of a frame `from` (width, height) pixels large, with
/// `row_bytes` from one row to the next, as XRGB8888 scaled down to
/// `to`: each pixel of the result is the average of the block of the
/// frame that it stands for, byte by byte, so that the byte order is
/// the frame's. A side of `to` that is more than the frame's repeats the
/// frame's pixels, so that the result always has `to`'s size.
pub fn scale_down(
    bytes: &[Cell<u8>],
    row_bytes: usize,
    from: (u32, u32),
    to: (u32, u32),
) -> Vec<u8> {
    let to = (to.0.max(1) as usize, to.1.max(1) as usize);
    let from = (from.0 as usize, from.1 as usize);
    let mut scaled = Vec::with_capacity(to.0 * to.1 * 4);
    for row in 0..to.1 {
        // The frame's rows and columns from `row` and `column` on, at
        // least one of each.
        let (top, bottom) =
            (row * from.1 / to.1, ((row + 1) * from.1 / to.1).max(row * from.1 / to.1 + 1));
        for column in 0..to.0 {
            let left = column * from.0 / to.0;
            let right = ((column + 1) * from.0 / to.0).max(left + 1);
            let mut sums = [0usize; 4];
            for y in top..bottom.min(from.1) {
                for x in left..right.min(from.0) {
                    let at = y * row_bytes + x * 4;
                    for (sum, byte) in sums.iter_mut().zip(&bytes[at..at + 4]) {
                        *sum += usize::from(byte.get());
                    }
                }
            }
            let count = (bottom.min(from.1) - top) * (right.min(from.0) - left);
            scaled.extend(sums.map(|sum| (sum / count) as u8));
        }
    }
    scaled
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of `width` by `height` pixels whose pixel (x, y) has the
    /// bytes `pixel(x, y)`, with `extra` bytes after each row.
    fn frame(
        (width, height): (usize, usize),
        extra: usize,
        pixel: impl Fn(usize, usize) -> [u8; 4],
    ) -> (Vec<Cell<u8>>, usize) {
        let row_bytes = width * 4 + extra;
        let bytes = vec![Cell::new(0xee); row_bytes * height];
        for y in 0..height {
            for x in 0..width {
                for (at, byte) in pixel(x, y).into_iter().enumerate() {
                    bytes[y * row_bytes + x * 4 + at].set(byte);
                }
            }
        }
        (bytes, row_bytes)
    }

    #[test]
    fn a_frame_is_scaled_down_by_the_average_of_the_block_each_pixel_stands_for() {
        // 8 by 4, with the corner of each 2 by 2 block one blue, green
        // and red apart, and bytes after each row that are left out.
        let (bytes, row_bytes) = frame((8, 4), 8, |x, y| {
            let (block_x, block_y) = (x / 2, y / 2);
            let base = (block_y * 4 + block_x) as u8 * 10;
            let own = if (x % 2, y % 2) == (1, 1) { 4 } else { 0 };
            [base + own, base + 1 + own, base + 2 + own, 0]
        });
        let scaled = scale_down(&bytes, row_bytes, (8, 4), (4, 2));
        assert_eq!(scaled.len(), 4 * 2 * 4);
        // Each block's average has one more than its base: the one
        // pixel of the four that is 4 more adds 1.
        for block in 0..8u8 {
            let base = block * 10 + 1;
            let at = usize::from(block) * 4;
            assert_eq!(scaled[at..at + 4], [base, base + 1, base + 2, 0], "block {block}");
        }
    }

    #[test]
    fn a_smaller_frame_repeats_its_pixels_and_uneven_blocks_are_whole() {
        let (bytes, row_bytes) = frame((3, 3), 0, |x, y| [(x + 3 * y) as u8; 4]);
        let larger = scale_down(&bytes, row_bytes, (3, 3), (6, 6));
        assert_eq!(
            (larger.len(), larger[..4].to_vec(), larger[20..24].to_vec()),
            (144, vec![0; 4], vec![2; 4])
        );
        assert_eq!(larger[140..], [8; 4]);
        // 3 by 3 down to 2 by 1: the first column is one pixel wide,
        // the second two, and the one row has all three.
        let scaled = scale_down(&bytes, row_bytes, (3, 3), (2, 1));
        assert_eq!(scaled, [3; 4].into_iter().chain([4; 4]).collect::<Vec<u8>>());
    }
}
