// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a screen's frame is drawn from.
//!
//! From the front: the box around what the screen reader reads, the card
//! that asks the person, which nothing covers (ADR 1048), the mark of the
//! AI clients that act (ADR 1049), the banners, the picture of what the
//! person drags (ADR 1227), the boxes windowd shows over the windows, then
//! each window in the windows' order, and of each window its popups, the
//! strips of its frame and its own surface. Under a window that is dragged
//! to an edge of the desktop lies the preview of what it will fill there
//! (ADR 0727). The desktop's own panels lie among the
//! windows as their layers say, and behind them all lies the picture
//! desktopd gave ([`Scene::pieces_under`], ADR 1202).
//!
//! A frame is drawn for the pixels of its window's screen, and the surface
//! lies where that frame has its place, to the pixel (ADR 0878). The surface
//! is cut to the places the frame's layout gives it, so that a program draws
//! nowhere else: the content, and the region of a title bar the program
//! shares (ADR 0720). It lies behind the frame, which is see-through there,
//! and behind it in that region lies the bar itself, for what the program
//! leaves see-through (ADR 0862).
//!
//! A surface is one piece of the frame however many parts it shows in:
//! the damage tracker knows a piece by its surface, and two pieces of
//! one surface would each be taken for the other, moved. So a surface
//! is cut to the rectangle around its parts ([`Cut`]), and drawn in the
//! parts alone.

pub mod desk;
pub mod leave_out;

use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::element::{
    Element, Id, Kind, RenderElement, UnderlyingStorage, render_elements,
};
use smithay::backend::renderer::pixman::{PixmanError, PixmanFrame, PixmanRenderer};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::desktop::{PopupManager, Window};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::seat::WaylandFocus;

use window_frame::{Colour, Rect, Shape, Theme, veil};
use window_protocols::shell::Layer;

use crate::banners::Banners;
use crate::capture::sign::Sign;
use crate::cards::Pictures;
use crate::consent::Status;
use crate::copies::{self, Asked, Copies, Of};
use crate::near;
use crate::numbers::Numbers;
use crate::picture::{Fit, Laid, Picture};
use crate::screen_picture::Stage;
use crate::shell_protocol::surfaces::Surfaces;
use crate::shell_protocol::wallpaper::{self, Wallpapers};
use crate::windows::zones::Fills;
use crate::windows::{Framed, Windows};

pub use desk::Desk;
use desk::filled;
use leave_out::{For, LeaveOut, Thing};

render_elements! {
    /// One thing a screen's frame is drawn from.
    pub Piece<=PixmanRenderer>;
    /// windowd's own pixels: a strip of a window's frame, a panel or
    /// a banner.
    Own=Laid,
    /// The picture behind the windows.
    Paper=wallpaper::Laid,
    /// A surface of a popup, of a panel of the desktop's own or of what is
    /// dragged, whole.
    Popup=WaylandSurfaceRenderElement<PixmanRenderer>,
    /// A surface of a window, where the window's frame lets it show.
    Window=Cut,
    /// A small picture of a window or a desktop.
    Small=CropRenderElement<copies::Laid>,
    /// A rectangle of one colour: the ground under a window's content,
    /// or a part of a preview.
    Solid=SolidColorRenderElement,
}

impl Piece {
    /// Draws what of the piece lies in the pixels `seen` of its
    /// screen's frame into `frame`, a picture of those pixels alone:
    /// what lies beneath a frame of glass is looked at so (ADR 0879).
    /// `scale` is the screen's zoom.
    ///
    /// # Errors
    ///
    /// What the renderer fails with.
    pub fn draw_within(
        &self,
        frame: &mut PixmanFrame<'_, '_>,
        scale: f64,
        seen: Rectangle<i32, Physical>,
    ) -> Result<(), PixmanError> {
        let geometry = self.geometry(Scale::from(scale));
        let Some(shown) = geometry.intersection(seen) else { return Ok(()) };
        let dst = Rectangle::new(geometry.loc - seen.loc, geometry.size);
        if let Piece::Window(cut) = self {
            return cut.draw_within(frame, geometry, dst, shown);
        }
        let within = Rectangle::new(shown.loc - geometry.loc, shown.size);
        let around = Rectangle::from_size(seen.size);
        near::draw(self, frame, (self.src(), dst), &[within], &[], around)
    }

    /// Draws what of the piece lies in the pixels `seen` of its
    /// screen's frame into `frame`, that screen's frame itself, where
    /// the piece lies at `scale` pixels to a point: the magnifier's
    /// lens is drawn so, over what the frame holds (ADR 0894).
    ///
    /// # Errors
    ///
    /// What the renderer fails with.
    pub fn draw_in_place(
        &self,
        frame: &mut PixmanFrame<'_, '_>,
        scale: f64,
        seen: Rectangle<i32, Physical>,
    ) -> Result<(), PixmanError> {
        let geometry = self.geometry(Scale::from(scale));
        let Some(shown) = geometry.intersection(seen) else { return Ok(()) };
        let within = Rectangle::new(shown.loc - geometry.loc, shown.size);
        near::draw(self, frame, (self.src(), geometry), &[within], &[], seen)
    }

    /// What tells the piece and what it shows from any other: what it
    /// is known by, how often it changed, and where it lies in the
    /// frame of a screen whose zoom is `scale`.
    pub fn told_by(&self, scale: f64) -> (Id, CommitCounter, Rectangle<i32, Physical>) {
        (self.id().clone(), self.current_commit(), self.geometry(Scale::from(scale)))
    }
}

/// A surface of a window, which shows in some parts of a screen's frame
/// and nowhere else.
#[derive(Debug)]
pub struct Cut {
    /// The surface, cut to the rectangle around the parts.
    around: CropRenderElement<WaylandSurfaceRenderElement<PixmanRenderer>>,
    /// The parts.
    parts: [Option<Rectangle<i32, Physical>>; 2],
    /// How many of the screen's pixels a point of the window is across,
    /// which is not as many as the screen has where a window shows at
    /// another size.
    zoom: f64,
    /// Whether it does: a pixel of the surface then colors those beside the
    /// one it lies on, and at its edges some of what is under it shows.
    scaled: bool,
}

impl Cut {
    /// Draws what of the surface lies in `seen` of a screen's frame
    /// into `frame`, a picture of those pixels alone: `dst` is where
    /// the surface lies in that picture, and `geometry` where it lies
    /// in the screen's frame.
    fn draw_within(
        &self,
        frame: &mut PixmanFrame<'_, '_>,
        geometry: Rectangle<i32, Physical>,
        dst: Rectangle<i32, Physical>,
        seen: Rectangle<i32, Physical>,
    ) -> Result<(), PixmanError> {
        // The parts are places of the screen's frame.
        let seen = Rectangle::new(seen.loc - geometry.loc, seen.size);
        let damage: Vec<_> = self.kept(geometry.loc, [seen]).collect();
        if damage.is_empty() {
            return Ok(());
        }
        let around = Rectangle::from_size(seen.size);
        near::draw(&self.around, frame, (self.src(), dst), &damage, &[], around)
    }

    /// `surface` where it lies in `parts` of the frame of the screen
    /// `onto`, if anywhere.
    fn of(
        surface: WaylandSurfaceRenderElement<PixmanRenderer>,
        parts: [Option<Rectangle<i32, Physical>>; 2],
        onto: Onto,
    ) -> Option<Cut> {
        let around = parts.into_iter().flatten().reduce(Rectangle::merge)?;
        let around = CropRenderElement::from_element(surface, onto.zoom, around)?;
        Some(Cut { around, parts, zoom: onto.zoom, scaled: onto.scaled })
    }

    /// `rect` with its edges `by` pixels further out.
    fn grown(rect: Rectangle<i32, Physical>, by: i32) -> Rectangle<i32, Physical> {
        let size = (rect.size.w + 2 * by, rect.size.h + 2 * by);
        Rectangle::new(rect.loc - Point::from((by, by)), size.into())
    }

    /// What of `rects`, which are reckoned from the place `from` of the
    /// screen's frame, lies in the parts.
    fn kept(
        &self,
        from: Point<i32, Physical>,
        rects: impl IntoIterator<Item = Rectangle<i32, Physical>>,
    ) -> impl Iterator<Item = Rectangle<i32, Physical>> {
        rects.into_iter().flat_map(move |rect| {
            let on_screen = Rectangle::new(rect.loc + from, rect.size);
            self.parts.into_iter().flatten().filter_map(move |part| {
                let kept = on_screen.intersection(part)?;
                Some(Rectangle::new(kept.loc - from, kept.size))
            })
        })
    }
}

impl Element for Cut {
    fn id(&self) -> &Id {
        self.around.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.around.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.around.src()
    }

    fn transform(&self) -> Transform {
        self.around.transform()
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.around.geometry(Scale::from(self.zoom))
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        let changed = self.around.damage_since(Scale::from(self.zoom), commit);
        if !self.scaled {
            return changed;
        }
        let all = Rectangle::from_size(self.geometry(scale).size);
        changed.into_iter().filter_map(|rect| Cut::grown(rect, 1).intersection(all)).collect()
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        // Between the parts the surface hides nothing: what is under
        // it there shows wherever the frame over it is see-through.
        let from = self.geometry(scale).loc;
        let opaque = self.around.opaque_regions(Scale::from(self.zoom)).into_iter();
        let inward = if self.scaled { -1 } else { 0 };
        let opaque = opaque.map(|rect| Cut::grown(rect, inward)).filter(|rect| !rect.is_empty());
        self.kept(from, opaque).collect()
    }

    fn alpha(&self) -> f32 {
        self.around.alpha()
    }

    fn kind(&self) -> Kind {
        self.around.kind()
    }
}

impl RenderElement<PixmanRenderer> for Cut {
    fn draw(
        &self,
        frame: &mut PixmanFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), PixmanError> {
        // The renderer draws in the damage alone.
        let damage: Vec<_> = self.kept(dst.loc, damage.iter().copied()).collect();
        if damage.is_empty() {
            return Ok(());
        }
        self.around.draw(frame, src, dst, &damage, opaque_regions)
    }

    fn underlying_storage(&self, renderer: &mut PixmanRenderer) -> Option<UnderlyingStorage<'_>> {
        self.around.underlying_storage(renderer)
    }
}

/// How many pieces a frame has room for from the start: those of two windows
/// with their frames, and what lies behind them.
const PIECES: usize = 16;

/// How far in from the edges of the area it stands for a preview's
/// own edges are, and how wide the line around it is, in points.
const PREVIEW_INSET: i32 = 8;
const PREVIEW_LINE: i32 = 2;

/// How much of what is under a preview its inside covers, of 255.
const PREVIEW_COVER: u8 = 110;

/// What the renderer knows the parts of the preview by: its inside and
/// the four lines around it.
#[derive(Debug)]
pub struct Shade {
    parts: [Id; 5],
}

impl Default for Shade {
    fn default() -> Shade {
        Shade { parts: core::array::from_fn(|_| Id::new()) }
    }
}

/// The preview of the area a window that is dragged will fill.
#[derive(Debug, Clone, Copy)]
pub struct Preview<'a> {
    /// The window, which the preview lies under.
    pub window: &'a Window,
    /// The area.
    pub area: Rectangle<i32, Logical>,
    /// What the renderer knows the preview by.
    pub shade: &'a Shade,
}

impl Preview<'_> {
    /// Adds the preview's parts to `pieces`, for the screen `onto`: a
    /// see-through inside with a line around it, in the colours of a
    /// panel's chosen row.
    pub fn pieces(&self, theme: &Theme, onto: Onto, pieces: &mut Vec<Piece>) {
        let all = Rectangle::new(
            self.area.loc + Point::from((PREVIEW_INSET, PREVIEW_INSET)),
            (self.area.size.w - 2 * PREVIEW_INSET, self.area.size.h - 2 * PREVIEW_INSET).into(),
        );
        if all.size.w <= 2 * PREVIEW_LINE || all.size.h <= 2 * PREVIEW_LINE {
            return;
        }
        let (line, rows) = (PREVIEW_LINE, all.size.h - 2 * PREVIEW_LINE);
        let part = |x: i32, y: i32, w: i32, h: i32| {
            Rectangle::new(all.loc + Point::from((x, y)), (w, h).into())
        };
        let lines = [
            part(0, 0, all.size.w, line),
            part(0, all.size.h - line, all.size.w, line),
            part(0, line, line, rows),
            part(all.size.w - line, line, line, rows),
        ];
        let inside = part(line, line, all.size.w - 2 * line, rows);
        let parts = lines
            .into_iter()
            .map(|line| (line, theme.panel.chosen_line))
            .chain([(inside, theme.panel.chosen.covering(PREVIEW_COVER))]);
        for (id, (rect, colour)) in self.shade.parts.iter().zip(parts) {
            pieces.push(Piece::Solid(SolidColorRenderElement::new(
                id.clone(),
                onto.rect(rect),
                CommitCounter::default(),
                solid(colour),
                Kind::Unspecified,
            )));
        }
    }
}

/// How wide the line of the reading mark is, and the black line
/// outside it, with which it shows on any ground.
const MARK_LINE: i32 = 2;
const MARK_EDGE: i32 = 1;

/// The room between what is read and the line, so that it lies against no
/// letter: what a program marks may begin with the first one.
const MARK_ROOM: i32 = 2;

/// What the renderer knows the parts of the reading mark by: the four
/// sides of its line, and the four of the dark line outside it.
#[derive(Debug)]
pub struct MarkParts {
    parts: [Id; 8],
}

impl Default for MarkParts {
    fn default() -> MarkParts {
        MarkParts { parts: core::array::from_fn(|_| Id::new()) }
    }
}

/// What the thing is in that the screen reader reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReadIn<'a> {
    /// What the desktop draws itself, such as a card.
    Own,
    /// A window.
    Window(&'a Window),
    /// A panel of the desktop's.
    Panel,
}

/// The box around what the screen reader reads (ADR 0883). It lies right over
/// what that is in, so what covers a window covers the box in it.
#[derive(Debug, Clone, Copy)]
pub struct Mark<'a> {
    /// What it is around, on the desktop.
    pub area: Rectangle<i32, Logical>,
    /// What that is in.
    pub of: ReadIn<'a>,
    /// What the renderer knows the mark by.
    pub parts: &'a MarkParts,
}

/// `area`, larger by `room` on each side.
fn around(area: Rectangle<i32, Logical>, room: i32) -> Rectangle<i32, Logical> {
    let size = (area.size.w + 2 * room, area.size.h + 2 * room);
    Rectangle::new(area.loc - Point::from((room, room)), size.into())
}

/// The four sides of a line `width` wide just outside `area`.
fn sides(area: Rectangle<i32, Logical>, width: i32) -> [Rectangle<i32, Logical>; 4] {
    let (at, size) = (area.loc, area.size);
    let rect = |x: i32, y: i32, w: i32, h: i32| Rectangle::new((x, y).into(), (w, h).into());
    [
        rect(at.x - width, at.y - width, size.w + 2 * width, width),
        rect(at.x - width, at.y + size.h, size.w + 2 * width, width),
        rect(at.x - width, at.y, width, size.h),
        rect(at.x + size.w, at.y, width, size.h),
    ]
}

impl Mark<'_> {
    /// Adds the mark's parts to `pieces`, for the screen `onto`: a line
    /// of the theme's color outside the area, with [`MARK_ROOM`] between, and
    /// a dark line outside that.
    pub fn pieces(&self, theme: &Theme, onto: Onto, pieces: &mut Vec<Piece>) {
        let inner = around(self.area, MARK_ROOM);
        let outer = around(inner, MARK_LINE);
        let line = sides(inner, MARK_LINE).map(|side| (side, theme.reading_mark_color));
        let edge = sides(outer, MARK_EDGE).map(|side| (side, Colour::BLACK));
        for (id, (rect, color)) in self.parts.parts.iter().zip(line.into_iter().chain(edge)) {
            pieces.push(Piece::Solid(SolidColorRenderElement::new(
                id.clone(),
                onto.rect(rect),
                CommitCounter::default(),
                solid(color),
                Kind::Unspecified,
            )));
        }
    }
}

/// `colour` as the renderer takes one: each of red, green and blue
/// already times how much the colour covers.
pub fn solid(colour: Colour) -> Color32F {
    let cover = f32::from(colour.cover) / 255.0;
    let part = |part: u8| f32::from(part) / 255.0 * cover;
    Color32F::new(part(colour.red), part(colour.green), part(colour.blue), cover)
}

/// A box of windowd's own over the windows: a panel, the picker or a
/// banner.
#[derive(Debug, Clone, Copy)]
pub struct Over<'a> {
    /// Where the top left corner of the box is on the desktop.
    pub at: Point<i32, Logical>,
    /// Its picture.
    pub picture: &'a Picture,
}

/// The picture of what the person drags from one window to another
/// ([`crate::clipboard::drag`]).
#[derive(Debug, Clone, Copy)]
pub struct Dragged<'a> {
    /// The surface a program drew it on.
    pub surface: &'a WlSurface,
    /// Where its top left corner is on the desktop.
    pub at: Point<i32, Logical>,
}

/// The live pictures on a card that the person picks a window or a screen
/// with ([`crate::capture::picker`]).
#[derive(Debug, Clone)]
pub struct Live {
    /// Where they lie.
    pub on: Pictures,
    /// What each is of, if there is one.
    pub of: Vec<Option<Of>>,
}

impl Live {
    /// Each picture that shows any of itself, as it is asked for on
    /// `screen`, with its place and what of it shows, in the card's pixels.
    pub fn asked(&self, screen: &Output) -> impl Iterator<Item = (Asked, Rect, Rect)> {
        let points = |pixels: i32| f64::from(pixels) / self.on.zoom.number();
        self.of.iter().zip(&self.on.places).filter_map(move |(of, &(place, shows))| {
            let of = of.clone().filter(|_| !shows.is_empty())?;
            let size = Size::from((points(place.w), points(place.h)));
            Some((Asked::fitting(screen, of, size), place, shows))
        })
    }

    /// The pictures on the screen `output`, where `onto` has the card.
    fn pieces(&self, output: &Output, copies: &Copies, onto: Onto) -> Vec<Piece> {
        let (corner, times) = (onto.place(self.on.at), onto.zoom / self.on.zoom.number());
        let pixel = |at: i32| (f64::from(at) * times).round() as i32;
        let lies = |rect: Rect| {
            let (from, to) = ((rect.x, rect.y), (rect.right(), rect.bottom()));
            let at = |(x, y)| corner + Point::from((pixel(x), pixel(y)));
            Rectangle::from_extremities(at(from), at(to))
        };
        let piece = |(asked, place, shows): (Asked, Rect, Rect)| {
            copies.piece(&asked, lies(place), lies(shows), (1.0, onto.pictured))
        };
        self.asked(output).filter_map(piece).collect()
    }
}

/// What the screens show beside the windows.
#[derive(Debug, Clone, Copy)]
pub struct Scene<'a> {
    /// The windows.
    pub windows: &'a Windows,
    /// The desktop's own panels.
    pub panels: &'a Surfaces,
    /// The pictures behind the windows.
    pub wallpapers: &'a Wallpapers,
    /// The boxes over them, from the front to the back.
    pub over: &'a [Over<'a>],
    /// What those are to a picture.
    pub over_is: Thing,
    /// The name of the screen those boxes are cut to, if they reach past it
    /// and are not to show on the next.
    pub over_on: Option<&'a str>,
    /// The windows the boxes offer, and where each one's small picture lies
    /// over them on the desktop.
    pub offered: &'a [(Window, Rectangle<i32, Logical>)],
    /// The live pictures on the card, if it has any.
    pub live: Option<&'a Live>,
    /// The help line of a desktop with no window.
    pub help: Option<Over<'a>>,
    /// The preview under one of them.
    pub preview: Option<Preview<'a>>,
    /// The banners, which are over everything but the level and the
    /// reading mark.
    pub banners: &'a Banners,
    /// What the person drags, under the pointer and over every window.
    pub dragged: Option<Dragged<'a>>,
    /// The card that asks the person ([`crate::cards`]), over everything
    /// but the reading mark in it.
    pub card: Option<Over<'a>>,
    /// The same card on the other screens, for one that shows on every
    /// screen.
    pub card_elsewhere: &'a [Over<'a>],
    /// The marks of the AI clients that act ([`crate::consent`]), over
    /// everything but the card.
    pub acting: &'a [Status],
    /// What says on each screen which app captures what.
    pub signs: &'a [Sign],
    /// The on-screen level ([`crate::osd`]), over everything but the card
    /// and those marks.
    pub level: Option<Over<'a>>,
    /// The screens' numbers ([`crate::numbers`]), under what is over the
    /// level.
    pub numbers: &'a Numbers,
    /// The box around what the screen reader reads, in front of what that is
    /// in.
    pub mark: Option<Mark<'a>>,
    /// The pointer locator's rings, while they show, in front of all.
    pub locator: Option<Over<'a>>,
    /// The ring of a drag held at a screen's edge ([`crate::drag_edge`]),
    /// over what is dragged.
    pub drag_edge: Option<Over<'a>>,
    /// In a picture, what stands for what it leaves out
    /// ([`Scene::pictured`]). `None` for a frame, which shows it all.
    pub leaves: Option<&'a LeaveOut>,
    /// What the person marks for a picture, which is all a screen shows
    /// while they do.
    pub picturing: Option<&'a Stage>,
}

/// A screen as a frame is drawn for it: where the top left corner of
/// its area of the desktop is, and how many of its pixels a point of
/// the desktop is across. For the magnifier a screen is drawn larger
/// than it is, and from a place of it other than its corner (ADR
/// 0886): by more pixels to a point, with every place moved up and to
/// the left by as many pixels as the view's corner is from the
/// screen's. A window that is not in its own place has the screen drawn so
/// too ([`Onto::posed`]).
#[derive(Debug, Clone, Copy)]
pub struct Onto {
    corner: Point<i32, Logical>,
    zoom: f64,
    shift: Point<i32, Physical>,
    /// How much shows of what is drawn, of 1.
    strength: f32,
    /// Whether that is a window at another size than its own.
    scaled: bool,
    /// Whom it is for, if it is for a picture and not for a frame.
    pictured: Option<For>,
}

impl Onto {
    /// How many of its pixels a point of the desktop is across.
    pub fn zoom(self) -> f64 {
        self.zoom
    }

    /// Whom it is for, if it is for a picture and not for a frame.
    pub fn pictured(self) -> Option<For> {
        self.pictured
    }

    /// The screen whose area of the desktop is `screen`, at `zoom`.
    pub fn new(screen: Rectangle<i32, Logical>, zoom: f64) -> Onto {
        Onto::seen_from(screen, zoom, (0, 0))
    }

    /// That screen drawn at `zoom` pixels to a point, with what would
    /// lie at the pixel `shift` in its frame's corner.
    pub fn seen_from(screen: Rectangle<i32, Logical>, zoom: f64, shift: (i32, i32)) -> Onto {
        let shift = shift.into();
        Onto { corner: screen.loc, zoom, shift, strength: 1.0, scaled: false, pictured: None }
    }

    /// The place of the desktop `at` as a place of the frame, to the
    /// nearest pixel.
    pub fn place(self, at: Point<i32, Logical>) -> Point<i32, Physical> {
        let place: Point<i32, Physical> = (at - self.corner).to_physical_precise_round(self.zoom);
        place - self.shift
    }

    /// The rectangle of the desktop `rect` as one of the frame, each
    /// of its edges to the nearest pixel, so that two that share an
    /// edge on the desktop share it in the frame.
    pub fn rect(self, rect: Rectangle<i32, Logical>) -> Rectangle<i32, Physical> {
        let (from, to) = (self.place(rect.loc), self.place(rect.loc + rect.size.to_point()));
        Rectangle::new(from, (to - from).to_size())
    }

    /// The box `over` as a piece of the frame.
    fn own(self, renderer: &mut PixmanRenderer, over: Over<'_>) -> Result<Piece, PixmanError> {
        Ok(Piece::Own(over.picture.laid(renderer, self.place(over.at), self.zoom)?))
    }
}

impl Scene<'_> {
    /// The screen whose area of the desktop is `screen` as the scene is
    /// drawn on it at `zoom`.
    pub fn onto(&self, screen: Rectangle<i32, Logical>, zoom: f64) -> Onto {
        Onto { pictured: self.leaves.map(LeaveOut::whom), ..Onto::new(screen, zoom) }
    }

    /// What the frame of the screen whose area of the desktop is
    /// `screen` is drawn from, as `onto` has the screen drawn, from the
    /// front to the back.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        screen: Rectangle<i32, Logical>,
        onto: Onto,
    ) -> Result<Vec<Piece>, PixmanError> {
        let mut pieces = Vec::with_capacity(PIECES);
        let theme = self.windows.theme();
        match self.picturing {
            Some(Stage::Marking(shown)) => {
                for sign in self.signs {
                    pieces.push(onto.own(renderer, sign.over())?);
                }
                if let Some(output) = self.windows.output_of(screen) {
                    let on = (theme, output);
                    self.panels.shot_bar_pieces(renderer, on, onto, &mut pieces)?;
                }
                shown.pieces(renderer, screen, (theme, onto), &mut pieces)?;
                return Ok(pieces);
            }
            Some(Stage::Pointing(dropper)) => {
                for sign in self.signs {
                    pieces.push(onto.own(renderer, sign.over())?);
                }
                dropper.pieces(renderer, screen, onto, &mut pieces)?;
                return Ok(pieces);
            }
            Some(Stage::Counting(counting)) => pieces.push(onto.own(renderer, counting.over())?),
            None => {}
        }
        if let Some(locator) = self.locator {
            pieces.push(onto.own(renderer, locator)?);
        }
        let mark_of = |of| self.mark.filter(|mark| mark.of == of);
        if let Some(mark) = mark_of(ReadIn::Own) {
            mark.pieces(theme, onto, &mut pieces);
        }
        let output = self.windows.output_of(screen);
        if let (Some(live), Some(output)) = (self.live, output) {
            pieces.extend(live.pieces(output, &self.panels.copies, onto));
        }
        let cards = self.card.into_iter().chain(self.card_elsewhere.iter().copied());
        let boxes = self.acting.iter().map(Status::over).chain(self.level);
        let own = cards.map(|card| (Thing::Card, card));
        let own = own.chain(self.signs.iter().map(|sign| (Thing::Sign, sign.over())));
        let own = own.chain(boxes.chain(self.numbers.overs()).map(|over| (Thing::Box, over)));
        for own in own.chain(self.banners.overs().map(|banner| (Thing::Banner, banner))) {
            self.own(renderer, own, onto, &mut pieces)?;
        }
        if let Some(ring) = self.drag_edge {
            pieces.push(onto.own(renderer, ring)?);
        }
        if let Some(Dragged { surface, at }) = self.dragged {
            let (at, kind) = (onto.place(at), Kind::Unspecified);
            let drawn =
                render_elements_from_surface_tree(renderer, surface, at, onto.zoom, 1.0, kind);
            pieces.extend(drawn.into_iter().map(Piece::Popup));
        }
        pieces.extend(output.into_iter().flat_map(|output| self.offered_on(output, onto)));
        // A frame ends where its screen does: what is cut to one screen is
        // left out of the others' frames.
        let here = self.over_on.is_none_or(|on| output.is_some_and(|output| output.name() == on));
        for over in self.over.iter().filter(|_| here) {
            self.own(renderer, (self.over_is, *over), onto, &mut pieces)?;
        }
        if let Some(output) = output {
            if let Some(mark) = mark_of(ReadIn::Panel) {
                mark.pieces(theme, onto, &mut pieces);
            }
            let covers = self.windows.over_panels(&output.name()) > 0;
            let looks = (theme, self.leaves);
            self.panels.popup_pieces(renderer, looks, (output, onto), covers, &mut pieces)?;
            let leaves = self.leaves;
            self.panels.pieces(
                renderer,
                Layer::Top,
                (theme, output),
                (onto, leaves),
                &mut pieces,
            )?;
            self.pieces_under(renderer, Layer::Top, (output, screen), onto, &mut pieces)?;
        }
        Ok(pieces)
    }

    /// The small pictures of the windows that are offered, on the screen
    /// `output`.
    fn offered_on(self, output: &Output, onto: Onto) -> impl Iterator<Item = Piece> {
        self.offered.iter().filter_map(move |(window, place)| {
            let asked = Asked::on(output, Of::Window(window.clone()), place.size);
            let size = place.size.to_physical_precise_round(onto.zoom());
            let lies = Rectangle::new(onto.place(place.loc), size);
            self.panels.copies.piece(&asked, lies, lies, (1.0, onto.pictured))
        })
    }
}

/// What lies behind every window: the desktop's own panels of the layer
/// `background`, and the picture desktopd gave.
#[derive(Debug, Clone, Copy)]
pub struct Behind<'a> {
    /// The desktop's own panels.
    pub panels: &'a Surfaces,
    /// The pictures.
    pub wallpapers: &'a Wallpapers,
    /// In a picture, what stands for what it leaves out.
    pub leaves: Option<&'a LeaveOut>,
}

impl Behind<'_> {
    /// Adds to `pieces` what of it lies on the screen of `windows` whose
    /// area is `screen`, from the front to the back.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        self,
        renderer: &mut PixmanRenderer,
        windows: &Windows,
        screen: Rectangle<i32, Logical>,
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let Some(output) = windows.output_of(screen) else { return Ok(()) };
        let on = (windows.theme(), output);
        self.panels.pieces(renderer, Layer::Background, on, (onto, self.leaves), pieces)?;
        self.paper(renderer, windows, (output, screen), onto, pieces)
    }

    /// Adds the picture alone, as [`Behind::pieces`] does.
    fn paper(
        self,
        renderer: &mut PixmanRenderer,
        windows: &Windows,
        on: (&Output, Rectangle<i32, Logical>),
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let desks = windows.papers_on(&on.0.name());
        self.wallpapers.pieces(renderer, on, desks, onto, pieces)
    }
}

/// Adds to `pieces` what `framed` is drawn from on the screen `onto`,
/// whose area of the desktop is `screen`, from the front to the back.
///
/// # Errors
///
/// If the renderer cannot take in pixels of windowd's own.
pub fn of_window(
    renderer: &mut PixmanRenderer,
    theme: &Theme,
    framed: &Framed,
    (screen, onto): (Rectangle<i32, Logical>, Onto),
    pieces: &mut Vec<Piece>,
) -> Result<(), PixmanError> {
    // A window that fills a part of its screen is on that screen
    // alone: the line and the shadow around its frame do not fall on
    // the screen beside it.
    let frame = framed.fills() == Fills::Nothing || framed.frame().overlaps(screen);
    window(renderer, framed, onto, frame.then_some(theme.content_line), pieces)
}

impl Scene<'_> {
    /// The surface that is all the screen whose area of the desktop is
    /// `screen` shows, if one surface is: the only surface of a window
    /// that fills the screen with no frame, with no popup, in front of
    /// every other window that reaches the screen, and with nothing of
    /// windowd's over it, on this screen or another, nor a panel of the
    /// desktop's in the layer over it. A frame of that
    /// screen is that surface's pixels and nothing else, if they are as
    /// many as the screen's.
    pub fn alone(&self, screen: Rectangle<i32, Logical>) -> Option<WlSurface> {
        if !self.over.is_empty()
            || self.card.is_some()
            || !self.acting.is_empty()
            || !self.signs.is_empty()
            || self.level.is_some()
            || !self.numbers.is_empty()
            || self.mark.is_some()
            || self.locator.is_some()
            || self.help.is_some()
            || self.preview.is_some()
            || self.picturing.is_some()
            || !self.banners.is_empty()
            || self.dragged.is_some()
            || self.drag_edge.is_some()
            || !self.windows.at_rest()
            || self.windows.output_of(screen).is_some_and(|output| self.panels.covers(output))
        {
            return None;
        }
        for framed in self.windows.stacked() {
            let surface = framed.window.wl_surface()?;
            // A popup may reach anywhere, onto a screen its window is
            // not on too.
            if PopupManager::popups_for_surface(&surface).next().is_some() {
                return None;
            }
            if !framed.frame().overlaps(screen) {
                continue;
            }
            let fills = framed.layout().shape == Shape::Full
                && framed.surface_at() == screen.loc
                && framed.frame() == screen;
            let mut surfaces = 0;
            framed.window.with_surfaces(|_, _| surfaces += 1);
            return (fills && surfaces == 1).then(|| surface.into_owned());
        }
        None
    }
}

/// Adds to `pieces` what `framed` is drawn from on the screen `onto`:
/// its popups, its own pixels, and its frame if `line` is set, the
/// colour of the line around its content.
fn window(
    renderer: &mut PixmanRenderer,
    framed: &Framed,
    onto: Onto,
    line: Option<Colour>,
    pieces: &mut Vec<Piece>,
) -> Result<(), PixmanError> {
    let Some(surface) = framed.window.wl_surface() else { return Ok(()) };
    // The frame's corner is the nearest pixel to its place, and all
    // else lies from there as the frame was drawn: the content meets
    // the frame's lines at every zoom.
    let corner = onto.place(framed.at());
    let drawn = framed.drawn();
    let fit = Fit::new(corner, framed.zoom(), onto.zoom);
    let pixels = |points: Point<i32, Logical>| -> Point<i32, Physical> {
        points.to_physical_precise_round(onto.zoom)
    };
    let origin = fit.point(drawn.surface.x, drawn.surface.y) - pixels(framed.window.geometry().loc);
    // A window at another size than its own shows none: those that a view of
    // the desktop's came upon are closed, and nothing reaches one that its
    // program opens meanwhile.
    let popups = PopupManager::popups_for_surface(&surface);
    for (popup, within) in popups.filter(|_| !onto.scaled) {
        let offset = framed.window.geometry().loc + within - popup.geometry().loc;
        pieces.extend(render_elements_from_surface_tree(
            renderer,
            popup.wl_surface(),
            origin + pixels(offset),
            onto.zoom,
            onto.strength,
            Kind::Unspecified,
        ));
    }
    let own = |renderer: &mut PixmanRenderer, picture: &Picture| {
        let laid = picture.laid_faint(renderer, (corner, onto.zoom), onto.strength)?;
        Ok::<_, PixmanError>(Piece::Own(laid))
    };
    // What a frame of glass draws around its box lies outside the
    // box: among the strips or after them is all one.
    for strip in framed.strips().iter().chain(framed.halo()).filter(|_| line.is_some()) {
        pieces.push(own(renderer, strip)?);
    }
    // While a modal dialog of the window shows, its content is veiled:
    // dimmed, or hatched in high contrast.
    match framed.veil() {
        Some((_, Some(hatch))) => pieces.push(own(renderer, hatch)?),
        Some((id, None)) => {
            let dim = Colour::BLACK.covering(veil::COVER);
            pieces.push(filled(id, fit.rect(drawn.content), dim, onto));
        }
        None => {}
    }
    // A full-screen window shows on its screen alone, whatever size
    // its program drew.
    let within = framed.shows_within().map(|within| onto.rect(within));
    let mut parts = [Some(drawn.content), drawn.region].into_iter().flatten().filter_map(|part| {
        let part = fit.rect(part);
        within.map_or(Some(part), |within| part.intersection(within))
    });
    let parts = [parts.next(), parts.next()];
    let whole: Vec<WaylandSurfaceRenderElement<PixmanRenderer>> = render_elements_from_surface_tree(
        renderer,
        &surface,
        origin,
        onto.zoom,
        onto.strength,
        Kind::Unspecified,
    );
    let cut = whole.into_iter().filter_map(|surface| Cut::of(surface, parts, onto));
    pieces.extend(cut.map(Piece::Window));
    // Behind the surface, the frame itself where the program draws over
    // it: what the program leaves see-through there shows the frame
    // (ADRs 0862 and 1238).
    for under in framed.under().iter().filter(|_| line.is_some()) {
        pieces.push(own(renderer, under)?);
    }
    if let Some((id, around)) = framed.around() {
        pieces.push(filled(id, onto.rect(around), Colour::BLACK, onto));
    } else if let Some(line) = line.filter(|_| framed.in_pane()) {
        // The app around it neither shows through what the program leaves
        // see-through nor where it has yet to draw its new size.
        pieces.push(filled(framed.ground(), fit.rect(drawn.content), line, onto));
    } else if let Some(line) = line
        && !(fit.is_pixel_for_pixel() && onto.zoom.fract() == 0.0)
        // A window that is faint shows what lies under it all the same.
        && onto.strength >= 1.0
        && drawn.bar_rows() > 0
    {
        // Pixels shown at another size than their own fade out over
        // the last of them at each edge, and would show a tenth or
        // more of what lies under the window there: under the content
        // is the colour of the line around it.
        pieces.push(filled(framed.ground(), fit.rect(drawn.content), line, onto));
    }
    Ok(())
}
