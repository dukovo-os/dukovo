// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What shows blurred behind a panel that asked for glass (ADR 0879).
//!
//! The picture is made as that of a window's frame of glass is, from the
//! pixels under the panel and as far around it as the blur reaches
//! ([`window_frame::backdrop`]). It lies right behind the panel's own
//! surface and shows where that has any color at all: around a panel's
//! round corners, where the surface is clear, the desktop shows as it is.
//! While the person has transparency off there is none, and desktopd
//! draws its panel on a ground of its own.
//!
//! desktopd says how much of the blur there is (`set_blur`), and with none
//! what lies behind shows as it is.
//!
//! It is made anew only when something under it changed, the panel moved or
//! was given another blur, or its own surface has color in other places than
//! before: over the wallpaper alone it is kept.

use std::cell::RefCell;

use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::{CommitCounter, with_renderer_surface_state};
use smithay::backend::renderer::{Color32F, Renderer, TextureFilter};
use smithay::output::Output;
use smithay::utils::{Logical, Physical, Point, Rectangle};
use window_frame::theme::Pane;
use window_frame::{Beneath, Colour, Rect, Zoom, backdrop};
use window_protocols::shell::{BLUR_WHOLE, Backdrop, Layer};

use super::{Panel, Surfaces};
use crate::picture::Picture;
use crate::scene::{Onto, Piece, Scene};
use crate::windows::glaze::{pixels_of, solid};

/// What a piece of a frame was when it was looked at.
type Told = (Id, CommitCounter, Rectangle<i32, Physical>);

/// The blurred picture behind a panel, if it has one.
#[derive(Debug, Default)]
pub struct Glass(RefCell<Option<Made>>);

/// A blurred picture, and what it was made from.
#[derive(Debug)]
struct Made {
    picture: Picture,
    beneath: Beneath,
    /// Where the panel was in its screen's frame, as far as that shows it,
    /// at which zoom, and the pieces under it.
    on: (Rectangle<i32, Physical>, Zoom),
    /// How much of the blur there was.
    blur: u32,
    /// How far from the panel's corner that begins.
    from: Point<i32, Physical>,
    lower: Vec<Told>,
    /// The panel's own pieces, and where they have color.
    own: Vec<Told>,
    colored: Vec<bool>,
}

impl Glass {
    /// Adds the picture to `pieces`, for a panel whose corner is at the
    /// pixel `corner` of the frame of a screen whose zoom is `zoom`.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take the picture in.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        corner: Point<i32, Physical>,
        zoom: f64,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        if let Some(made) = &*self.0.borrow() {
            let from = made.from.to_f64().upscale(zoom / made.on.1.number());
            let corner = corner + from.to_i32_round();
            pieces.push(Piece::Own(made.picture.laid(renderer, corner, zoom)?));
        }
        Ok(())
    }
}

/// A screen as the panels are looked under on it.
struct Under {
    onto: Onto,
    /// All of its frame.
    frame: Rectangle<i32, Physical>,
    zoom: Zoom,
    pane: Pane,
    ground: Colour,
}

impl Panel {
    /// Whether it asked for glass that blurs.
    fn wants_glass(&self) -> bool {
        self.now.backdrop == Backdrop::Glass && self.now.blur > 0
    }

    /// Looks at what lies beneath the panel, which has `lower` behind it
    /// on the screen `under`, and makes the picture of that anew if it is
    /// another than it was made from.
    fn glaze(
        &self,
        renderer: &mut PixmanRenderer,
        under: &Under,
        lower: &[Piece],
    ) -> Result<(), PixmanError> {
        let zoom = under.zoom.number();
        let drawn = with_renderer_surface_state(&self.surface, |state| state.surface_size());
        let Some(size) = drawn.flatten().filter(|size| !size.is_empty()) else { return Ok(()) };
        // A surface may say that it is far larger than its screen, and only
        // what shows of it is looked under.
        let all_of_it: Rectangle<i32, Physical> =
            Rectangle::new(under.onto.place(self.at()), size.to_physical_precise_round(zoom));
        let Some(on) = all_of_it.intersection(under.frame) else {
            self.glass.0.take();
            return Ok(());
        };
        let from = on.loc - all_of_it.loc;
        let mut own = Vec::new();
        self.own_pieces(renderer, under.onto, &mut own);
        let all = Rect::new(0, 0, on.size.w, on.size.h);
        let (blur, saturate, brighten) = look_through(&under.pane, self.now.blur);
        let band = backdrop::band(all, blur);
        let near = Rectangle::new(on.loc + Point::from((band.x, band.y)), (band.w, band.h).into());
        let told = |piece: &Piece| piece.told_by(zoom);
        let lower_told: Vec<Told> =
            lower.iter().map(told).filter(|(_, _, lies)| lies.overlaps(near)).collect();
        let own_told: Vec<Told> = own.iter().map(told).collect();
        let mut made = self.glass.0.borrow_mut();
        let on = (on, under.zoom);
        let same = made.as_ref().is_some_and(|made| {
            (made.on, made.blur) == (on, self.now.blur) && made.lower == lower_told
        });
        if same && made.as_ref().is_some_and(|made| made.own == own_told) {
            return Ok(());
        }
        let clear = pixels_of(renderer, &own, (zoom, Color32F::TRANSPARENT), on.0)?;
        // The cover is in the highest byte.
        let colored: Vec<bool> = clear.iter().map(|pixel| pixel >> 24 != 0).collect();
        let kept = made.take().filter(|_| same);
        let (beneath, mut picture) = match kept {
            // Its colors changed, and not where it has any.
            Some(kept) if kept.colored == colored => {
                *made = Some(Made { own: own_told, from, ..kept });
                return Ok(());
            }
            Some(kept) => (kept.beneath, kept.picture),
            None => {
                let seen = pixels_of(renderer, lower, (zoom, solid(under.ground)), near)?;
                let beneath = Beneath::of(band, &seen, blur, saturate, brighten);
                (beneath, Picture::default())
            }
        };
        draw(&mut picture, under.zoom, all, &beneath, &colored);
        let blur = self.now.blur;
        let (lower, own) = (lower_told, own_told);
        *made = Some(Made { picture, beneath, on, blur, from, lower, own, colored });
        Ok(())
    }
}

/// How far `pane` blurs, and how strong and how light it makes the colors,
/// with `share` thousandths of its blur: the less there is of it, the
/// nearer what is beneath is to how it is.
fn look_through(pane: &Pane, share: u32) -> (i32, i32, i32) {
    let share = share.min(BLUR_WHOLE).cast_signed();
    let part = |whole: i32| whole * share / BLUR_WHOLE.cast_signed();
    let toned = |whole: i32| 100 + part(whole - 100);
    (part(pane.blur), toned(pane.saturate[0]), toned(pane.brighten[0]))
}

/// Draws `beneath` into `picture`, the picture of `all` for a screen at
/// `zoom`, where `colored` says that the panel has color.
fn draw(picture: &mut Picture, zoom: Zoom, all: Rect, beneath: &Beneath, colored: &[bool]) {
    picture.draw(zoom, all, |canvas| {
        canvas.clear();
        for y in 0..all.h {
            for x in 0..all.w {
                // A pixel for each of `all`'s, a row after another.
                if colored[(y * all.w + x) as usize] {
                    canvas.fill(Rect::new(x, y, 1, 1), beneath.at(x, y));
                }
            }
        }
    });
}

impl Surfaces {
    /// Whether a panel that shows on `screen` in `layer` asked for glass.
    fn glass_on(&self, layer: Layer, screen: &Output) -> bool {
        self.shown(layer, screen).any(Panel::wants_glass)
    }
}

impl Scene<'_> {
    /// Looks at what lies beneath each panel of glass that shows, and
    /// makes the picture of it anew where that changed.
    ///
    /// # Errors
    ///
    /// What the renderer fails with.
    pub fn glaze_panels(&self, renderer: &mut PixmanRenderer) -> Result<(), PixmanError> {
        let theme = self.windows.theme();
        for panel in &self.panels.panels {
            if theme.pane.is_none() || !panel.wants_glass() || !panel.mapped {
                panel.glass.0.take();
            }
        }
        if theme.pane.is_none() {
            return Ok(());
        }
        let layers = [Layer::Background, Layer::Panel, Layer::Top];
        for screen in self.windows.space.outputs() {
            let Some(area) = self.windows.space.output_geometry(screen) else { continue };
            // What lies in front of the last panel of glass is not looked
            // at.
            let glass = |layer: &Layer| self.panels.glass_on(*layer, screen);
            let Some(last) = layers.iter().rposition(glass) else { continue };
            let (_, zoom) = self.windows.on_at(area.loc.to_f64());
            let Some(pane) = theme.zoomed(zoom).pane else { continue };
            // What is drawn larger than it is has its pixels as the
            // screen's own frame has them.
            let filter =
                if zoom.is_whole() { TextureFilter::Nearest } else { TextureFilter::Linear };
            renderer.upscale_filter(filter)?;
            let onto = Onto::new(area, zoom.number());
            let under = Under { onto, frame: onto.rect(area), zoom, pane, ground: theme.ground };
            for layer in &layers[..=last] {
                self.glaze_layer(renderer, *layer, (screen, area), &under)?;
            }
        }
        Ok(())
    }

    /// Does so for the panels of `layer` on `screen`.
    fn glaze_layer(
        &self,
        renderer: &mut PixmanRenderer,
        layer: Layer,
        (screen, area): (&Output, Rectangle<i32, Logical>),
        under: &Under,
    ) -> Result<(), PixmanError> {
        if !self.panels.glass_on(layer, screen) {
            return Ok(());
        }
        let mut lower = Vec::new();
        self.pieces_under(renderer, layer, (screen, area), under.onto, &mut lower)?;
        for panel in self.panels.shown(layer, screen).rev() {
            if panel.wants_glass() {
                panel.glaze(renderer, under, &lower)?;
            }
            let mut its = Vec::new();
            panel.pieces(renderer, under.onto, &mut its)?;
            lower.splice(0..0, its);
        }
        Ok(())
    }
}
