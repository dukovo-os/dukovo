// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows of a screen, each where it shows, and what lies behind them.
//!
//! A window in its own place is drawn as it is. One that is elsewhere
//! ([`crate::windows::views`]) is drawn from the same pieces onto a screen
//! that is moved and scaled so that the window's frame fills the rectangle
//! it is to show in ([`Onto::posed`]), and each piece is as faint as the
//! window is. A window that a slow machine moves is a plate
//! ([`crate::plates`]), and so is a private one wherever a view of the
//! desktop's has it ([`Placed::private`]): nothing that its program draws is
//! looked at for that. desktopd says over the plate what it stands for.

use smithay::backend::renderer::TextureFilter;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::Output;
use smithay::utils::{Logical, Physical, Point, Rectangle};
use window_frame::{Colour, Rect, Shape, Theme, Zoom};
use window_protocols::shell::Layer;

use super::leave_out::{Has, Thing, has};
use super::{Behind, Mark, Onto, Piece, Preview, ReadIn, Scene, solid, window};
use crate::copies::{Asked, Of};
use crate::motion::Pose;
use crate::picture::Picture;
use crate::plates;
use crate::windows::views::{Placed, Stack};
use crate::windows::zones::Fills;
use crate::windows::{Framed, Windows, glaze};

/// How small a window that rests is shown, of its own size, when its pixels
/// are too many for the screen's to show each of them: the renderer looks at
/// four of them for one of the screen's, and passes over the others.
const SMALL: f64 = 0.75;

impl Onto {
    /// The same screen, drawn so that a window whose frame is `frame` is
    /// where `pose` has it: its frame as large as fits into that, in the
    /// middle.
    #[must_use]
    pub fn posed(self, frame: Rectangle<i32, Logical>, pose: Pose) -> Onto {
        let strength = self.strength * pose.strength as f32;
        let (own, place) = (frame.to_f64(), pose.place);
        if own.size.w < 1.0 || own.size.h < 1.0 || own.size == place.size {
            // As the screen has its pixels, to the pixel.
            let by: Point<i32, Physical> =
                (place.loc - own.loc).to_physical_precise_round(self.zoom);
            return Onto { shift: self.shift - by, strength, ..self };
        }
        let by = (place.size.w / own.size.w).min(place.size.h / own.size.h);
        let spare = (place.size.w - own.size.w * by, place.size.h - own.size.h * by);
        let corner = place.loc + Point::from((spare.0 / 2.0, spare.1 / 2.0));
        let at: Point<i32, Physical> =
            (corner - self.corner.to_f64()).to_physical_precise_round(self.zoom);
        let shift = self.shift - at;
        Onto { corner: frame.loc, zoom: self.zoom * by, shift, strength, scaled: true, ..self }
    }
}

/// The small picture of itself that takes the place of the window `placed`
/// of `screen`, if it rests there at less than [`SMALL`] of its size. While
/// it moves nobody sees what the renderer passes over of it.
pub fn at_rest(screen: &Output, placed: &Placed<'_>) -> Option<Asked> {
    let (own, place) = (placed.framed.frame(), placed.pose.place.size);
    let whole = placed.framed.shows_within().is_none_or(|within| within == own);
    if placed.moves || placed.plate || placed.private || own.is_empty() || !whole {
        return None;
    }
    let size = own.size.to_f64();
    let by = (place.w / size.w).min(place.h / size.h);
    let of = Of::Window(placed.framed.window.clone());
    (by < SMALL).then(|| Asked::fitting(screen, of, size.upscale(by)))
}

/// The windows of a screen, and what lies behind them.
#[derive(Clone, Copy, Debug)]
pub struct Desk<'a> {
    /// The windows.
    pub windows: &'a Windows,
    /// The preview under one of them.
    pub preview: Option<Preview<'a>>,
    /// The box around what the screen reader reads in one of them.
    pub mark: Option<Mark<'a>>,
    /// What lies behind them all.
    pub behind: Behind<'a>,
}

impl Desk<'_> {
    /// How pixels that show at another size are filled in on the screen named
    /// `screen`, which has them so by `own`: smoothed while a view has its
    /// windows at any size.
    pub fn smoothing(&self, screen: &str, own: TextureFilter) -> TextureFilter {
        if self.windows.views.scenes.lives(screen) { TextureFilter::Linear } else { own }
    }

    /// Adds to `pieces` what `among` are drawn from on the screen `onto`,
    /// whose area of the desktop is `screen`, with the preview under one of
    /// them.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn stack(
        &self,
        renderer: &mut PixmanRenderer,
        among: &[Placed<'_>],
        (screen, onto): (Rectangle<i32, Logical>, Onto),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let theme = self.windows.theme();
        for placed in among {
            let of = ReadIn::Window(&placed.framed.window);
            if let Some(mark) = self.mark.filter(|mark| mark.of == of) {
                mark.pieces(theme, onto, pieces);
            }
            self.placed(renderer, placed, (screen, onto), pieces)?;
            let its = |preview: &Preview<'_>| *preview.window == placed.framed.window;
            if let Some(preview) = self.preview.filter(its) {
                preview.pieces(theme, onto, pieces);
            }
        }
        Ok(())
    }

    /// Adds what the window `placed` is drawn from.
    fn placed(
        &self,
        renderer: &mut PixmanRenderer,
        placed: &Placed<'_>,
        (screen, onto): (Rectangle<i32, Logical>, Onto),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let (framed, theme) = (placed.framed, self.windows.theme());
        let there = onto.posed(framed.frame(), placed.pose);
        let left_out = self.behind.leaves.and_then(|leaves| leaves.plate_of(&framed.window));
        if let Some(left_out) = left_out {
            let on = (there.place(framed.at()), there.zoom);
            pieces.push(Piece::Own(left_out.laid_faint(renderer, on, there.strength)?));
            return Ok(());
        }
        // For the person alone: what an app is given has no line in it.
        let shared = self.windows.shared.iter().find(|(window, _)| *window == framed.window);
        if let Some((_, ids)) = shared.filter(|_| onto.pictured.is_none()) {
            pieces.extend(shared_line(ids, theme, there.rect(framed.frame()), (onto, there)));
        }
        if placed.plate && !placed.private {
            title(renderer, framed, (onto, there), pieces)?;
        }
        if placed.plate || placed.private {
            let colors = if placed.private { plates::hidden } else { plates::colors };
            let colors = colors(theme, framed.is_elevated());
            plate(framed, colors, (onto, there), pieces);
            return Ok(());
        }
        // A window that fills a part of its screen is on that screen
        // alone: the line and the shadow around its frame do not fall on
        // the screen beside it.
        let lies = placed.pose.place.overlaps(screen.to_f64());
        let frame = framed.fills() == Fills::Nothing || lies;
        let line = frame.then_some(theme.content_line);
        let asked = self.windows.output_of(screen).and_then(|screen| at_rest(screen, placed));
        let copy = asked.and_then(|asked| {
            let lies = asked.lies(there.place(framed.frame().loc), onto.zoom);
            let strength = (there.strength, onto.pictured);
            let copy = self.behind.panels.copies.piece(&asked, lies, lies, strength)?;
            Some((copy, lies))
        });
        let Some((copy, lies)) = copy else { return window(renderer, framed, there, line, pieces) };
        pieces.push(copy);
        // What a frame draws around its box is not in the copy: the line,
        // and for one of glass the shadow and the light around it.
        if line.is_some() && theme.pane.is_none() {
            pieces.extend(outline(framed, theme, lies, (onto, there)));
        }
        let on = (there.place(framed.at()), there.zoom);
        for part in framed.halo().iter().filter(|_| line.is_some()) {
            pieces.push(Piece::Own(part.laid_faint(renderer, on, there.strength)?));
        }
        Ok(())
    }

    /// Adds what of `stack` lies over the panels: the windows that do, and
    /// over them how the screen was, which fades out over whatever shows. With
    /// no such window that lies under the panels ([`Desk::pieces`]).
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    fn over(
        &self,
        renderer: &mut PixmanRenderer,
        stack: &Stack<'_>,
        (screen, onto): (Rectangle<i32, Logical>, Onto),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let before = stack.before.filter(|_| !stack.over.is_empty() && still(onto));
        pieces.extend(over_all(renderer, before, (screen, onto))?);
        self.stack(renderer, &stack.over, (screen, onto), pieces)
    }

    /// Adds the windows `stack` under the panels of `output`, the screen
    /// whose area of the desktop is `screen`, and what lies behind them all,
    /// from the front to the back.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        stack: &Stack<'_>,
        (output, screen): (&Output, Rectangle<i32, Logical>),
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let before = stack.before.filter(|_| stack.over.is_empty() && still(onto));
        pieces.extend(over_all(renderer, before, (screen, onto))?);
        self.stack(renderer, &stack.peeked, (screen, onto), pieces)?;
        pieces.extend(over_all(renderer, stack.outlines, (screen, onto))?);
        self.stack(renderer, &stack.under, (screen, onto), pieces)?;
        if let Some((id, covers)) = self.windows.dark_on(&output.name()) {
            let covers = Colour::BLACK.covering((covers * 255.0).round() as u8);
            pieces.push(filled(id, onto.rect(screen), covers, onto));
        }
        self.behind.pieces(renderer, self.windows, screen, onto, pieces)
    }

    /// The picture of all that `output`, the screen whose area of the desktop
    /// is `screen`, shows at `zoom` but its panels: those show on by
    /// themselves.
    ///
    /// # Errors
    ///
    /// What the renderer fails with.
    pub fn picture(
        &self,
        renderer: &mut PixmanRenderer,
        (output, screen): (&Output, Rectangle<i32, Logical>),
        zoom: Zoom,
    ) -> Result<Picture, PixmanError> {
        let onto = Onto::new(screen, zoom.number());
        let (seen, mut pieces) = (onto.rect(screen), Vec::new());
        let stack = self.windows.stack_on(&output.name());
        self.over(renderer, &stack, (screen, onto), &mut pieces)?;
        self.pieces(renderer, &stack, (output, screen), onto, &mut pieces)?;
        let ground = (zoom.number(), glaze::solid(self.windows.theme().ground));
        let pixels = glaze::pixels_of(renderer, &pieces, ground, seen)?;
        let rect = Rect::new(0, 0, seen.size.w, seen.size.h);
        Ok(Picture::of_pixels(zoom, rect, &pixels))
    }
}

/// Whether how a screen was a moment ago shows in what `onto` is for: a
/// frame, or a picture that has it.
fn still(onto: Onto) -> bool {
    onto.pictured.is_none_or(|whom| has(Thing::Still, whom) == Has::Itself)
}

/// The picture `shown` of all of the screen `onto`, whose area of the
/// desktop is `screen`, with how much of it shows, if there is one.
fn over_all(
    renderer: &mut PixmanRenderer,
    shown: Option<(&Picture, f64)>,
    (screen, onto): (Rectangle<i32, Logical>, Onto),
) -> Result<Option<Piece>, PixmanError> {
    let Some((picture, strength)) = shown else { return Ok(None) };
    let on = (onto.place(screen.loc), onto.zoom);
    Ok(Some(Piece::Own(picture.laid_faint(renderer, on, strength as f32)?)))
}

/// `rect` of a screen's frame filled with `colour`, as faint as `onto` has
/// it: the renderer knows it by `id`.
pub(super) fn filled(id: &Id, rect: Rectangle<i32, Physical>, colour: Colour, onto: Onto) -> Piece {
    let colour = solid(colour) * onto.strength;
    let commit = CommitCounter::default();
    Piece::Solid(SolidColorRenderElement::new(id.clone(), rect, commit, colour, Kind::Unspecified))
}

/// Adds the title in the middle of the plate of `framed`, which is where
/// `there` has the window's frame, on the screen `onto`: it is as large
/// wherever the window goes, and is left out on a plate that has no room for
/// it.
fn title(
    renderer: &mut PixmanRenderer,
    framed: &Framed,
    (onto, there): (Onto, Onto),
    pieces: &mut Vec<Piece>,
) -> Result<(), PixmanError> {
    let on = there.rect(framed.frame());
    let Some(title) = framed.plate().title() else { return Ok(()) };
    let spare = on.size.to_point() - title.size_on(onto.zoom).to_point();
    if spare.x >= 0 && spare.y >= 0 {
        let at = on.loc + Point::from((spare.x / 2, spare.y / 2));
        pieces.push(Piece::Own(title.laid_faint(renderer, (at, onto.zoom), there.strength)?));
    }
    Ok(())
}

/// Adds the plate of `framed`, in the colors of the plate and of its line,
/// where `there` has the window's frame, on the screen `onto`.
fn plate(
    framed: &Framed,
    (color, line_color): (Colour, Colour),
    (onto, there): (Onto, Onto),
    pieces: &mut Vec<Piece>,
) {
    let on = there.rect(framed.frame());
    let (fill, line) = framed.plate().ids();
    let wide = line_width(onto);
    let around = Rectangle::new(
        on.loc - Point::from((wide, wide)),
        (on.size.w + 2 * wide, on.size.h + 2 * wide).into(),
    );
    pieces.push(filled(fill, on, color, there));
    pieces.push(filled(line, around, line_color, there));
}

/// How many pixels of the screen `onto` the line around a window is wide that
/// shows smaller than it is: a point on every screen, so that it is seen.
fn line_width(onto: Onto) -> i32 {
    onto.zoom.round().max(1.0) as i32
}

/// The four sides of the line around the small picture of `framed`, which
/// lies at `on` of the screen `onto`, where `there` has the window's frame.
/// They leave out the corners where those are round, and in the picture.
fn outline(
    framed: &Framed,
    theme: &Theme,
    on: Rectangle<i32, Physical>,
    (onto, there): (Onto, Onto),
) -> impl Iterator<Item = Piece> {
    let wide = line_width(onto);
    let normal = framed.layout().shape == Shape::Normal;
    let round = if normal { (f64::from(theme.radius) * there.zoom).round() as i32 } else { 0 };
    let (across, down) = ((on.size.w - 2 * round).max(0), (on.size.h - 2 * round).max(0));
    let (left, top) = (on.loc.x, on.loc.y);
    let sides = [
        ((left + round, top - wide), (across, wide)),
        ((left + round, top + on.size.h), (across, wide)),
        ((left - wide, top + round), (wide, down)),
        ((left + on.size.w, top + round), (wide, down)),
    ];
    let color = theme.tone(framed.is_active(), framed.is_elevated()).outline;
    let ids = framed.plate().sides().iter();
    ids.zip(sides).map(move |(id, (corner, size))| {
        filled(id, Rectangle::new(corner.into(), size.into()), color, there)
    })
}

/// The line around a window that an app captures, which lies at `on` of the
/// screen `onto`, where `there` has its frame: inside of that, so that a window
/// that fills the screen has it too.
fn shared_line(
    ids: &[Id; 4],
    theme: &Theme,
    on: Rectangle<i32, Physical>,
    (onto, there): (Onto, Onto),
) -> impl Iterator<Item = Piece> {
    let wide = 2 * line_width(onto);
    let ((left, top), (across, down)) = (on.loc.into(), on.size.into());
    let sides = [
        ((left, top), (across, wide)),
        ((left, top + down - wide), (across, wide)),
        ((left, top + wide), (wide, down - 2 * wide)),
        ((left + across - wide, top + wide), (wide, down - 2 * wide)),
    ];
    let color = theme.consent.warn;
    let sides = ids.iter().zip(sides).filter(|(_, (_, (wide, high)))| *wide > 0 && *high > 0);
    sides.map(move |(id, (corner, size))| {
        filled(id, Rectangle::new(corner.into(), size.into()), color, there)
    })
}

impl Scene<'_> {
    /// How pixels that show at another size are filled in on the screen named
    /// `screen`, as [`Desk::smoothing`] says.
    pub fn smoothing(&self, screen: &str, own: TextureFilter) -> TextureFilter {
        self.desk().smoothing(screen, own)
    }

    /// The windows, and what lies behind them.
    pub(super) fn desk(&self) -> Desk<'_> {
        let Scene { panels, wallpapers, leaves, preview, mark, .. } = *self;
        let behind = Behind { panels, wallpapers, leaves };
        Desk { windows: self.windows, preview, mark, behind }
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
        let desk = self.desk();
        if layer == Layer::Background {
            return desk.behind.paper(renderer, self.windows, (output, screen), onto, pieces);
        }
        let stack = self.windows.stack_on(&output.name());
        if layer == Layer::Top {
            desk.over(renderer, &stack, (screen, onto), pieces)?;
            let on = (self.windows.theme(), output);
            self.panels.pieces(renderer, Layer::Panel, on, (onto, self.leaves), pieces)?;
        }
        if let Some(help) = self.help {
            pieces.push(onto.own(renderer, help)?);
        }
        desk.pieces(renderer, &stack, (output, screen), onto, pieces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// A screen at `zoom` whose corner is not the desktop's.
    fn onto(zoom: f64) -> Onto {
        Onto::new(rect(1000, 0, 800, 600), zoom)
    }

    fn at(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_window_in_its_own_place_is_drawn_as_without_a_pose() {
        let frame = rect(1033, 77, 301, 203);
        for zoom in [1.0, 1.25, 1.5, 2.0] {
            let posed = onto(zoom).posed(frame, Pose::whole(frame));
            assert_eq!(posed.rect(frame), onto(zoom).rect(frame));
            assert_eq!((posed.zoom, posed.strength, posed.scaled), (zoom, 1.0, false));
        }
    }

    #[test]
    fn a_window_that_is_moved_keeps_its_pixels() {
        let frame = rect(1033, 77, 301, 203);
        let posed = onto(1.25).posed(frame, Pose::whole(frame).moved((-40.0, 8.0)));
        let own = onto(1.25).rect(frame);
        assert_eq!(posed.rect(frame), at(own.loc.x - 50, own.loc.y + 10, own.size.w, own.size.h));
        assert_eq!(posed.zoom, 1.25);
    }

    #[test]
    fn a_frame_fills_the_place_it_is_given_and_keeps_its_shape_there() {
        let frame = rect(1100, 100, 400, 200);
        let pose = |place| Pose { place, strength: 0.5 };
        let posed = onto(1.0).posed(frame, pose(rect(1300, 60, 100, 50).to_f64()));
        assert_eq!(posed.rect(frame), at(300, 60, 100, 50));
        assert_eq!((posed.zoom, posed.strength, posed.scaled), (0.25, 0.5, true));
        // In the middle of a place of another shape.
        let posed = onto(2.0).posed(frame, pose(rect(1300, 60, 100, 90).to_f64()));
        assert_eq!(posed.rect(frame), at(600, 160, 200, 100));
    }
}
