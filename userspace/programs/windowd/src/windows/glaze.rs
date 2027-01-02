// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What lies beneath the frames of glass (ADR 0879).
//!
//! A frame of glass is a tint over a blurred picture of what lies
//! under it on its screen: the desktop's own colour and the windows
//! behind its own. Before the screens are drawn the frames are gone
//! through from the back to the front ([`Windows::glaze`]). For each
//! frame of glass, what the screen is drawn from behind it is drawn
//! into a picture of the pixels under each of its strips and as far
//! around them as the blur reaches, that picture is blurred
//! ([`Beneath`]), and the strip is drawn again over it. The frames
//! further to the front then have that frame beneath them as it now
//! looks.
//!
//! Nothing of that is done for a frame under which nothing changed:
//! what the pictures were made from is kept by what the renderer
//! knows each piece by, how often it changed and where it lay
//! ([`Seen`]), and a frame over the same as before stays as it is. A
//! desktop at rest is looked at once and not again, and a theme that
//! was not read for frames of glass has nothing looked at at all.
//!
//! The frame of an elevated program's window lets nothing show
//! through (ADR 0875), and that of a window in a place of an app's shows
//! nothing of the app, so nothing is looked at for them. A window that
//! lies over two screens has beneath its frame what the screen it is
//! drawn for has there (ADR 0878).

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::{Element, Id};
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Bind, Color32F, ExportMem, Frame, Renderer, TextureFilter};
use smithay::reexports::pixman::{FormatCode, Image};
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Size, Transform};
use window_frame::theme::Pane;
use window_frame::{Beneath, Colour, Layout, Rect, Shape, Zoom, backdrop};

use super::{Framed, Windows, most_of};
use crate::scene::{self, Behind, Onto, Piece, Preview};

/// What the pictures of what lies beneath a frame were made from.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// The pixel of its screen the corner of the frame's box is at,
    /// and where the frame's parts are from there.
    corner: Point<i32, Physical>,
    drawn: Layout,
    /// Whether the frame is of the window the person works in: what
    /// shows through that one is stronger in colour.
    active: bool,
    /// Each piece of the screen's frame that lies under a strip or
    /// within the blur's reach of one, from the front to the back.
    pieces: Vec<Told>,
}

/// What a piece of a screen's frame was when it was looked at, and how much
/// of it showed, of 1.
pub type Told = ((Id, CommitCounter, Rectangle<i32, Physical>), f32);

/// What tells `piece` and what it shows from any other in the frame of a
/// screen whose zoom is `zoom`.
pub fn told(piece: &Piece, zoom: f64) -> Told {
    (piece.told_by(zoom), piece.alpha())
}

/// A screen as frames are looked under on it.
struct Under {
    /// Its area of the desktop and its zoom.
    area: Rectangle<i32, Logical>,
    zoom: Zoom,
    /// The desktop's own colour.
    ground: Colour,
}

impl Framed {
    /// The pixels of its screen under each strip of the frame and as
    /// far around as a blur of `pane`'s reaches, if the frame is one
    /// that shows what lies beneath it: each as a rectangle of the
    /// frame's own plane, in the strips' order. The first, of the title
    /// bar, holds the rows below the bar the frame goes on under too.
    fn bands(&self, pane: &Pane) -> Option<Vec<Rect>> {
        let shown = self.shown.as_ref()?;
        if self.elevated || matches!(shown.drawn.shape, Shape::Full | Shape::Pane) {
            return None;
        }
        let mut strips = shown.drawn.strips();
        if let (Some(bar), Some(glass)) = (strips.first_mut(), shown.drawn.glass) {
            bar.h = bar.h.max(glass.bottom() - bar.y);
        }
        Some(strips.into_iter().map(|strip| backdrop::band(strip, pane.blur)).collect())
    }
}

/// `colour`, which covers all, as the renderer takes one.
pub fn solid(colour: Colour) -> Color32F {
    let part = |part: u8| f32::from(part) / 255.0;
    Color32F::new(part(colour.red), part(colour.green), part(colour.blue), 1.0)
}

/// How what is drawn larger than it is has its pixels filled in on a screen
/// at `zoom`, as the screen's own frame has them.
pub fn smoothing(zoom: Zoom) -> TextureFilter {
    if zoom.is_whole() { TextureFilter::Nearest } else { TextureFilter::Linear }
}

/// The pixels `seen` of the frame of a screen whose zoom is `zoom`,
/// as `lower` draws them over `ground`: `lower` is from the front to
/// the back. Each pixel has how much it covers in the highest byte, its
/// red in the next, its green in the one after and its blue in the
/// lowest.
///
/// # Errors
///
/// What the renderer fails with.
pub fn pixels_of(
    renderer: &mut PixmanRenderer,
    lower: &[Piece],
    over: (f64, Color32F),
    seen: Rectangle<i32, Physical>,
) -> Result<Vec<u32>, PixmanError> {
    let number = |pixel: &[u8; 4]| u32::from_ne_bytes(*pixel);
    with_pixels_of(renderer, lower, over, seen, |bytes| {
        bytes.as_chunks::<4>().0.iter().map(number).collect()
    })
}

/// What `read` makes of the bytes of the pixels that [`pixels_of`] gives,
/// row by row with nothing between them.
///
/// # Errors
///
/// What the renderer fails with.
pub fn with_pixels_of<T>(
    renderer: &mut PixmanRenderer,
    lower: &[Piece],
    (zoom, ground): (f64, Color32F),
    seen: Rectangle<i32, Physical>,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T, PixmanError> {
    let size: Size<i32, Physical> = seen.size;
    let mut image = Image::new(FormatCode::A8R8G8B8, size.w as usize, size.h as usize, false)
        .map_err(|_| PixmanError::Unsupported)?;
    let mut target = renderer.bind(&mut image)?;
    {
        let mut frame = renderer.render(&mut target, size, Transform::Normal)?;
        frame.clear(ground, &[Rectangle::from_size(size)])?;
        for piece in lower.iter().rev() {
            piece.draw_within(&mut frame, zoom, seen)?;
        }
        // pixman has drawn by the time it returns: nothing to wait for.
        let _ = frame.finish()?;
    }
    let all: Rectangle<i32, Buffer> = Rectangle::from_size((size.w, size.h).into());
    let copy = renderer.copy_framebuffer(&target, all, Fourcc::Argb8888)?;
    Ok(read(renderer.map_texture(&copy)?))
}

impl Windows {
    /// Looks at what lies beneath each frame of glass that shows, and
    /// draws anew, over what is there now, each frame under which
    /// something changed since it was last looked at. `preview` is
    /// what shows under a window that is dragged, and `behind_all` what
    /// lies behind every window. In a picture the plates of the windows that
    /// it leaves out stand beneath. Returns whether any frame was drawn.
    ///
    /// # Errors
    ///
    /// What the renderer fails with. The frames that were not come to
    /// stay as they were.
    pub fn glaze(
        &mut self,
        renderer: &mut PixmanRenderer,
        preview: Option<Preview<'_>>,
        behind_all: Behind<'_>,
    ) -> Result<bool, PixmanError> {
        let dress = self.dress.clone();
        if dress.theme.pane.is_none() {
            return Ok(false);
        }
        let (screens, zooms) = (self.screens(), self.zooms());
        // The windows that show, from the back to the front, and the
        // screen each is drawn for.
        let stack: Vec<(usize, Option<&str>)> = self
            .space
            .elements()
            .filter_map(|window| self.framed.iter().position(|framed| framed.window == *window))
            .map(|index| {
                let on = most_of(&screens, Windows::on(&self.framed[index]));
                (index, on.map(|(name, _)| name.as_str()))
            })
            .collect();
        let mut drew = false;
        for (name, area) in &screens {
            // A frame that is on its way shows what it was last drawn over.
            if self.views.moves_on(name) {
                continue;
            }
            let zoom = zooms.iter().find(|(of, _)| of == name).map_or(Zoom::ONE, |(_, zoom)| *zoom);
            let Some(pane) = dress.theme.zoomed(zoom).pane else { continue };
            let under = Under { area: *area, zoom, ground: dress.theme.ground };
            // Nothing is in front of the last frame of glass on this
            // screen that anything is looked at for.
            let glass = |(index, on): &(usize, Option<&str>)| {
                *on == Some(name.as_str()) && self.framed[*index].bands(&pane).is_some()
            };
            let Some(last) = stack.iter().rposition(glass) else { continue };
            renderer.upscale_filter(smoothing(zoom))?;
            let onto = Onto::new(*area, zoom.number());
            let mut lower: Vec<Piece> = Vec::new();
            behind_all.pieces(renderer, self, *area, onto, &mut lower)?;
            for (place, (index, on)) in stack.iter().enumerate().take(last + 1) {
                let mut behind = Vec::new();
                if let Some(preview) = preview.filter(|it| *it.window == self.framed[*index].window)
                {
                    preview.pieces(&dress.theme, onto, &mut behind);
                    lower.splice(0..0, behind.drain(..));
                }
                if *on == Some(name.as_str()) {
                    drew |= self.glaze_one(renderer, *index, &under, &pane, &lower)?;
                }
                if place < last {
                    let framed = &self.framed[*index];
                    let leaves = behind_all.leaves;
                    if let Some(plate) = leaves.and_then(|it| it.plate_of(&framed.window)) {
                        let at = onto.place(framed.at());
                        behind.push(Piece::Own(plate.laid(renderer, at, onto.zoom())?));
                    } else {
                        let onto = (*area, onto);
                        scene::of_window(renderer, &dress.theme, framed, onto, &mut behind)?;
                    }
                    lower.splice(0..0, behind);
                }
            }
        }
        Ok(drew)
    }

    /// Looks at what lies beneath the frame of the window at `index`,
    /// which is drawn for the screen `under` and has `lower` behind it
    /// there, and draws the frame anew if that is another than it was
    /// drawn over. Returns whether it was drawn.
    fn glaze_one(
        &mut self,
        renderer: &mut PixmanRenderer,
        index: usize,
        under: &Under,
        pane: &Pane,
        lower: &[Piece],
    ) -> Result<bool, PixmanError> {
        let framed = &self.framed[index];
        let (Some(bands), Some(shown)) = (framed.bands(pane), &framed.shown) else {
            return Ok(false);
        };
        let zoom = under.zoom.number();
        let corner = Onto::new(under.area, zoom).place(framed.at());
        let on_screen = |band: &Rect| -> Rectangle<i32, Physical> {
            Rectangle::new(corner + Point::from((band.x, band.y)), (band.w, band.h).into())
        };
        let near = |piece: &&Piece| {
            let lies = piece.told_by(zoom).2;
            bands.iter().any(|band| on_screen(band).overlaps(lies))
        };
        let seen = Seen {
            corner,
            drawn: shown.drawn,
            active: shown.active,
            pieces: lower.iter().filter(near).map(|piece| told(piece, zoom)).collect(),
        };
        if framed.seen.as_ref() == Some(&seen) {
            return Ok(false);
        }
        let which = usize::from(!shown.active);
        let mut beneath = Vec::with_capacity(bands.len());
        for band in &bands {
            let pixels = pixels_of(renderer, lower, (zoom, solid(under.ground)), on_screen(band))?;
            let (strong, light) = (pane.saturate[which], pane.brighten[which]);
            beneath.push(Beneath::of(*band, &pixels, pane.blur, strong, light));
        }
        let dress = self.dress.clone();
        let framed = &mut self.framed[index];
        framed.lay_over(&dress, beneath);
        framed.seen = Some(seen);
        Ok(true)
    }
}
