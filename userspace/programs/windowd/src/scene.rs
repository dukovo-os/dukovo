// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a screen's frame is drawn from.
//!
//! From the front: the box around what the screen reader reads, the card
//! that asks the person, which nothing covers (ADR 1048), the mark of the
//! AI clients that act (ADR 1049), the banners, the box windowd shows over
//! the windows, then each window in the windows' order, and of each window
//! its popups, the strips of its frame and its own surface. Under a window
//! that is dragged to an edge of the desktop lies the preview of what it
//! will fill there (ADR 0727). The desktop's own panels lie among the
//! windows as their layers say, and behind them all lies the picture
//! desktopd gave ([`Scene::pieces_under`], ADR 1202). A frame is drawn for the pixels of its
//! window's screen, and the surface lies where that frame has its
//! place, to the pixel (ADR 0878). The surface is cut to the
//! places the frame's layout gives it, so that a program draws nowhere
//! else: the content, and the region of a title bar the program shares
//! (ADR 0720). It lies behind the frame, which is see-through there,
//! and behind it in that region lies the bar itself, for what the
//! program leaves see-through (ADR 0862).
//!
//! A surface is one piece of the frame however many parts it shows in:
//! the damage tracker knows a piece by its surface, and two pieces of
//! one surface would each be taken for the other, moved. So a surface
//! is cut to the rectangle around its parts ([`Cut`]), and drawn in the
//! parts alone.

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
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Transform};
use smithay::wayland::seat::WaylandFocus;

use window_frame::{Colour, Shape, Theme};
use window_protocols::shell::Layer;

use crate::banners::Banners;
use crate::consent::Status;
use crate::near;
use crate::picture::{Fit, Laid, Picture};
use crate::screen_picture::Stage;
use crate::screen_picture::taking::Plate;
use crate::shell_protocol::surfaces::Surfaces;
use crate::shell_protocol::wallpaper::{self, Wallpapers};
use crate::windows::zones::Fills;
use crate::windows::{Framed, Windows};

render_elements! {
    /// One thing a screen's frame is drawn from.
    pub Piece<=PixmanRenderer>;
    /// windowd's own pixels: a strip of a window's frame, a panel or
    /// a banner.
    Own=Laid,
    /// The picture behind the windows.
    Paper=wallpaper::Laid,
    /// A surface of a popup or of a panel of the desktop's own, whole.
    Popup=WaylandSurfaceRenderElement<PixmanRenderer>,
    /// A surface of a window, where the window's frame lets it show.
    Window=Cut,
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

    /// `surface` where it lies in `parts` of a screen's frame, if
    /// anywhere.
    fn of(
        surface: WaylandSurfaceRenderElement<PixmanRenderer>,
        parts: [Option<Rectangle<i32, Physical>>; 2],
    ) -> Option<Cut> {
        let around = parts.into_iter().flatten().reduce(Rectangle::merge)?;
        let around = CropRenderElement::from_element(surface, 1.0, around)?;
        Some(Cut { around, parts })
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

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.around.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.around.damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        // Between the parts the surface hides nothing: what is under
        // it there shows wherever the frame over it is see-through.
        let from = self.geometry(scale).loc;
        self.kept(from, self.around.opaque_regions(scale)).collect()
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

/// How far in from the edges of the area it stands for a preview's
/// own edges are, and how wide the line around it is, in points.
const PREVIEW_INSET: i32 = 8;
const PREVIEW_LINE: i32 = 2;

/// How much of a window's content the dim over it covers while a modal
/// dialog of the window shows, of 255.
const VEIL_COVER: u8 = 110;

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

/// The box around what the screen reader reads (ADR 0883).
#[derive(Debug, Clone, Copy)]
pub struct Mark<'a> {
    /// What it is around, on the desktop.
    pub area: Rectangle<i32, Logical>,
    /// What the renderer knows the mark by.
    pub parts: &'a MarkParts,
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
    /// of the theme's color just outside the area, and a dark line
    /// outside that.
    pub fn pieces(&self, theme: &Theme, onto: Onto, pieces: &mut Vec<Piece>) {
        let outer = Rectangle::new(
            self.area.loc - Point::from((MARK_LINE, MARK_LINE)),
            (self.area.size.w + 2 * MARK_LINE, self.area.size.h + 2 * MARK_LINE).into(),
        );
        let line = sides(self.area, MARK_LINE).map(|side| (side, theme.reading_mark_color));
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

/// What the screens show beside the windows.
#[derive(Debug, Clone, Copy)]
pub struct Scene<'a> {
    /// The windows.
    pub windows: &'a Windows,
    /// The desktop's own panels.
    pub panels: &'a Surfaces,
    /// The pictures behind the windows.
    pub wallpapers: &'a Wallpapers,
    /// The box over them.
    pub over: Option<Over<'a>>,
    /// The help line of a desktop with no window.
    pub help: Option<Over<'a>>,
    /// The preview under one of them.
    pub preview: Option<Preview<'a>>,
    /// The banners, which are over everything but the level and the
    /// reading mark.
    pub banners: &'a Banners,
    /// The card that asks the person ([`crate::cards`]), over everything
    /// but the reading mark.
    pub card: Option<Over<'a>>,
    /// The marks of the AI clients that act ([`crate::consent`]), over
    /// everything but the card.
    pub acting: &'a [Status],
    /// The on-screen level ([`crate::osd`]), over everything but the card
    /// and those marks.
    pub level: Option<Over<'a>>,
    /// The box around what the screen reader reads, in front of all
    /// but the pointer locator's rings.
    pub mark: Option<Mark<'a>>,
    /// The pointer locator's rings, while they show, in front of all.
    pub locator: Option<Over<'a>>,
    /// What stands in the place of the windows that a picture of the
    /// screen leaves out: none in a frame.
    pub plates: &'a [Plate],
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
/// screen's.
#[derive(Debug, Clone, Copy)]
pub struct Onto {
    corner: Point<i32, Logical>,
    zoom: f64,
    shift: Point<i32, Physical>,
}

impl Onto {
    /// How many of its pixels a point of the desktop is across.
    pub fn zoom(self) -> f64 {
        self.zoom
    }

    /// The screen whose area of the desktop is `screen`, at `zoom`.
    pub fn new(screen: Rectangle<i32, Logical>, zoom: f64) -> Onto {
        Onto { corner: screen.loc, zoom, shift: Point::default() }
    }

    /// That screen drawn at `zoom` pixels to a point, with what would
    /// lie at the pixel `shift` in its frame's corner.
    pub fn seen_from(screen: Rectangle<i32, Logical>, zoom: f64, shift: (i32, i32)) -> Onto {
        Onto { corner: screen.loc, zoom, shift: shift.into() }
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
        let mut pieces = Vec::new();
        let theme = self.windows.theme();
        match self.picturing {
            Some(Stage::Marking(shown)) => {
                shown.pieces(renderer, screen, (theme, onto), &mut pieces)?;
                return Ok(pieces);
            }
            Some(Stage::Counting(counting)) => pieces.push(onto.own(renderer, counting.over())?),
            None => {}
        }
        if let Some(locator) = self.locator {
            pieces.push(onto.own(renderer, locator)?);
        }
        if let Some(mark) = self.mark {
            mark.pieces(theme, onto, &mut pieces);
        }
        let own =
            self.card.into_iter().chain(self.acting.iter().map(Status::over)).chain(self.level);
        for over in own.chain(self.banners.overs()).chain(self.over) {
            pieces.push(onto.own(renderer, over)?);
        }
        if let Some(output) = self.windows.output_of(screen) {
            self.panels.pieces(renderer, Layer::Top, (output, onto), &mut pieces)?;
            self.pieces_under(renderer, Layer::Top, (output, screen), onto, &mut pieces)?;
        }
        Ok(pieces)
    }

    /// Adds to `pieces` what lies under the panels of `layer` on
    /// `output`, the screen whose area of the desktop is `screen`, from
    /// the front to the back: the layers are, from the front, the panels
    /// of `top`, the window that fills the screen and those in front of
    /// it, the panels of `panel`, the other windows, and what lies behind
    /// them all ([`Behind`]).
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces_under(
        &self,
        renderer: &mut PixmanRenderer,
        layer: Layer,
        (output, screen): (&Output, Rectangle<i32, Logical>),
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let behind = Behind { panels: self.panels, wallpapers: self.wallpapers };
        if layer == Layer::Background {
            return behind.paper(renderer, self.windows, (output, screen), onto, pieces);
        }
        let over = self.windows.over_panels(&output.name());
        if layer == Layer::Top {
            let first = self.windows.stacked().take(over);
            self.stack(renderer, first, (screen, onto), pieces)?;
            self.panels.pieces(renderer, Layer::Panel, (output, onto), pieces)?;
        }
        if let Some(help) = self.help {
            pieces.push(onto.own(renderer, help)?);
        }
        self.stack(renderer, self.windows.stacked().skip(over), (screen, onto), pieces)?;
        behind.pieces(renderer, self.windows, screen, onto, pieces)
    }

    /// Adds to `pieces` what `among`, some of the windows from the front
    /// to the back, are drawn from, with the preview under one of them.
    fn stack<'a>(
        &self,
        renderer: &mut PixmanRenderer,
        among: impl Iterator<Item = &'a Framed>,
        (screen, onto): (Rectangle<i32, Logical>, Onto),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let theme = self.windows.theme();
        for framed in among {
            if let Some(plate) = self.plates.iter().find(|plate| plate.window == framed.window) {
                let over = Over { at: framed.at(), picture: &plate.picture };
                pieces.push(onto.own(renderer, over)?);
                continue;
            }
            of_window(renderer, theme, framed, (screen, onto), pieces)?;
            if let Some(preview) = self.preview.filter(|preview| *preview.window == framed.window) {
                preview.pieces(theme, onto, pieces);
            }
        }
        Ok(())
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
        self.panels.pieces(renderer, Layer::Background, (output, onto), pieces)?;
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
        let desk = windows.shown_desk(&on.0.name());
        self.wallpapers.pieces(renderer, on, desk, onto, pieces)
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
        if self.over.is_some()
            || self.card.is_some()
            || !self.acting.is_empty()
            || self.level.is_some()
            || self.mark.is_some()
            || self.locator.is_some()
            || self.help.is_some()
            || self.preview.is_some()
            || self.picturing.is_some()
            || !self.banners.is_empty()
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
    for (popup, within) in PopupManager::popups_for_surface(&surface) {
        let offset = framed.window.geometry().loc + within - popup.geometry().loc;
        pieces.extend(render_elements_from_surface_tree(
            renderer,
            popup.wl_surface(),
            origin + pixels(offset),
            onto.zoom,
            1.0,
            Kind::Unspecified,
        ));
    }
    // What a frame of glass draws around its box lies outside the
    // box: among the strips or after them is all one.
    for strip in framed.strips().iter().chain(framed.halo()).filter(|_| line.is_some()) {
        pieces.push(Piece::Own(strip.laid(renderer, corner, onto.zoom)?));
    }
    // While a modal dialog of the window shows, its content is veiled:
    // dimmed, or hatched in high contrast.
    match framed.veil() {
        Some((_, Some(hatch))) => pieces.push(Piece::Own(hatch.laid(renderer, corner, onto.zoom)?)),
        Some((id, None)) => pieces.push(Piece::Solid(SolidColorRenderElement::new(
            id.clone(),
            fit.rect(drawn.content),
            CommitCounter::default(),
            solid(Colour::BLACK.covering(VEIL_COVER)),
            Kind::Unspecified,
        ))),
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
        1.0,
        Kind::Unspecified,
    );
    let cut = whole.into_iter().filter_map(|surface| Cut::of(surface, parts));
    pieces.extend(cut.map(Piece::Window));
    // Behind the surface, the bar itself where the program draws a
    // part of the bar: what the program leaves see-through there shows
    // the bar (ADR 0862).
    if let Some(under) = framed.under().filter(|_| line.is_some()) {
        pieces.push(Piece::Own(under.laid(renderer, corner, onto.zoom)?));
    }
    if let Some((id, around)) = framed.around() {
        pieces.push(Piece::Solid(SolidColorRenderElement::new(
            id.clone(),
            onto.rect(around),
            CommitCounter::default(),
            solid(Colour::BLACK),
            Kind::Unspecified,
        )));
    } else if let Some(line) = line
        && !(fit.is_pixel_for_pixel() && onto.zoom.fract() == 0.0)
        && drawn.bar_rows() > 0
    {
        // Pixels shown at another size than their own fade out over
        // the last of them at each edge, and would show a tenth or
        // more of what lies under the window there: under the content
        // is the colour of the line around it.
        pieces.push(Piece::Solid(SolidColorRenderElement::new(
            framed.ground().clone(),
            fit.rect(drawn.content),
            CommitCounter::default(),
            solid(line),
            Kind::Unspecified,
        )));
    }
    Ok(())
}
