// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of a card, drawn once for each size and scheme and copied
//! after: the face of each rank and suit, the back, the empty place and the
//! shadows.
//!
//! A [`Sprite`] is a rectangle of premultiplied pixels (blue, green, red,
//! cover), the form a canvas keeps, so that copying one over the table is a
//! blend and nothing else. Everything is drawn as the approved mockup
//! draws it: the corner indices in the desktop's letters, the pips in
//! their places, the court cards' emblem and letter on a tinted panel.

use std::collections::HashMap;

use window_frame::canvas::{Line, all_round};
use window_frame::letters::Face;
use window_frame::{Canvas, Colour, Rect};

use crate::Scheme;
use crate::cards::{Card, Suit};
use crate::glyphs::{Shape, pips};
use crate::look::{Back, Look, back_look};

use super::PIXEL;

/// How much of a pixel a mark of the suit's color covers on a court
/// card's panel, of 255.
const PANEL_FILL: u8 = 26;
/// How much its outline covers.
const PANEL_LINE: u8 = 89;

/// A picture of premultiplied pixels.
#[derive(Clone, Debug)]
pub struct Sprite {
    /// Its width in pixels.
    pub w: i32,
    /// Its height in pixels.
    pub h: i32,
    /// Its pixels, row after row: blue, green, red, cover.
    pub bytes: Vec<u8>,
}

impl Sprite {
    fn blank(w: i32, h: i32) -> Sprite {
        Sprite { w, h, bytes: vec![0; w.max(0) as usize * h.max(0) as usize * PIXEL] }
    }

    fn canvas(&mut self) -> Canvas<'_> {
        Canvas::over(Rect::new(0, 0, self.w, self.h), &mut self.bytes)
    }
}

/// What the sprites depend on: when any of it changes they are drawn
/// again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Key {
    /// A card's width in pixels.
    pub w: i32,
    /// A card's height in pixels.
    pub h: i32,
    /// The scheme.
    pub scheme: Scheme,
    /// Whether the deck has four colors.
    pub four: bool,
    /// The back.
    pub back: Back,
}

/// The cards of one size and scheme, each drawn when first wanted.
#[derive(Debug, Default)]
pub struct Sprites {
    key: Option<Key>,
    faces: HashMap<(Suit, u8), Sprite>,
    back: Option<Sprite>,
    place: Option<Sprite>,
    shadows: [Option<Sprite>; 2],
    swatches: HashMap<(Back, i32), Sprite>,
}

/// How far a shadow reaches past a card, and how far it is pushed down,
/// at rest and lifted, in pixels at scale 1.
const SHADOW: [(i32, i32); 2] = [(3, 1), (14, 6)];

impl Sprites {
    /// Keeps the sprites if they are for `key`, and lets them go
    /// otherwise.
    pub fn prepare(&mut self, key: Key) {
        if self.key != Some(key) {
            *self = Sprites { key: Some(key), ..Sprites::default() };
        }
    }

    fn key(&self) -> Key {
        self.key.unwrap_or(Key { w: 1, h: 1, scheme: Scheme::Dark, four: false, back: Back::Tide })
    }

    /// The face of `card`.
    pub fn face(
        &mut self,
        card: Card,
        look: &Look,
        letters: &dyn window_frame::letters::Letters,
    ) -> &Sprite {
        let key = self.key();
        self.faces
            .entry((card.suit, card.rank.number()))
            .or_insert_with(|| draw_face(key, card, look, letters))
    }

    /// The back.
    pub fn back(&mut self) -> &Sprite {
        let key = self.key();
        self.back.get_or_insert_with(|| draw_back(key.w, key.h, key.scheme, key.back))
    }

    /// A small back for the menu's swatch, `w` pixels wide.
    pub fn swatch(&mut self, back: Back, w: i32) -> &Sprite {
        let scheme = self.key().scheme;
        self.swatches.entry((back, w)).or_insert_with(|| draw_back(w, w * 7 / 5, scheme, back))
    }

    /// The outline of an empty place.
    pub fn place(&mut self, look: &Look) -> &Sprite {
        let key = self.key();
        self.place.get_or_insert_with(|| draw_place(key.w, key.h, look))
    }

    /// The shadow of a card, at rest or lifted, and how far its top left
    /// corner is from the card's: left and up, and down. `None` where the
    /// scheme has no shadows.
    pub fn shadow(&mut self, lifted: bool, scale: f32, look: &Look) -> Option<(&Sprite, i32, i32)> {
        let colour = look.shadow?;
        let key = self.key();
        let (reach, down) = SHADOW[usize::from(lifted)];
        let reach = ((reach as f32 * scale).round() as i32).max(1);
        let down = (down as f32 * scale).round() as i32;
        let slot = &mut self.shadows[usize::from(lifted)];
        let sprite = slot.get_or_insert_with(|| {
            let mut sprite = Sprite::blank(key.w + 2 * reach, key.h + 2 * reach);
            let card = Rect::new(reach, reach, key.w, key.h);
            let whole = Rect::new(0, 0, sprite.w, sprite.h);
            let radius = (key.w as f32 * 0.07).round() as i32;
            sprite.canvas().shadow(card, radius, reach, colour, whole);
            sprite
        });
        Some((&*sprite, reach, reach - down))
    }
}

fn mix(from: Colour, to: Colour, at: i32, of: i32) -> Colour {
    from.towards(to, (at * 255 / of.max(1)).clamp(0, 255) as u8)
}

fn draw_back(w: i32, h: i32, scheme: Scheme, back: Back) -> Sprite {
    let paint = back_look(scheme, back);
    let mut sprite = Sprite::blank(w, h);
    let radius = (w as f32 * 0.07).round() as i32;
    let whole = Rect::new(0, 0, w, h);
    let inset = (w as f32 * 0.07).round() as i32;
    let inner = Rect::new(inset, inset, w - 2 * inset, h - 2 * inset);
    let mut canvas = sprite.canvas();
    if scheme == Scheme::HighContrast {
        canvas.round(whole, all_round(radius), |_| paint.from);
        let spacing = (w as f32 * 0.11).max(3.0);
        let (x0, y0, x1, y1) =
            (inner.x as f32, inner.y as f32, inner.right() as f32, inner.bottom() as f32);
        let mut lines = Vec::new();
        let mut c = y0 - x1;
        while c < y1 - x0 {
            let (from, to) = (x0.max(y0 - c), x1.min(y1 - c));
            if from < to {
                lines.push(Line { from: (from, from + c), to: (to, to + c) });
            }
            c += spacing;
        }
        let mut c = x0 + y0;
        while c < x1 + y1 {
            let (from, to) = (x0.max(c - y1), x1.min(c - y0));
            if from < to {
                lines.push(Line { from: (from, c - from), to: (to, c - to) });
            }
            c += spacing;
        }
        canvas.stroke(&lines, 1.2, paint.mark);
        canvas.ring(whole, radius, 2, paint.edge);
        return sprite;
    }
    canvas.round_each(whole, radius, |x, y| mix(paint.from, paint.to, x + y, w + h));
    let step = (w as f32 * 0.12).max(3.0);
    let d = step * 0.26;
    let mark = paint.mark.covering(66);
    let mut row = 0;
    let mut y = inner.y as f32;
    while y < inner.bottom() as f32 {
        let mut x = inner.x as f32 + if row % 2 == 1 { step / 2.0 } else { 0.0 };
        while x < inner.right() as f32 {
            let inside = x - d >= inner.x as f32
                && x + d <= inner.right() as f32
                && y - d >= inner.y as f32
                && y + d <= inner.bottom() as f32;
            if inside {
                canvas.shape(&[(x, y - d), (x + d, y), (x, y + d), (x - d, y)], mark);
            }
            x += step;
        }
        y += step * 0.75;
        row += 1;
    }
    canvas.ring(inner, (radius as f32 * 0.6).round() as i32, 1, Colour::WHITE.covering(140));
    canvas.ring(whole, radius, 1, paint.edge);
    sprite
}

fn draw_place(w: i32, h: i32, look: &Look) -> Sprite {
    let mut sprite = Sprite::blank(w, h);
    let radius = (w as f32 * 0.07).round() as i32;
    let whole = Rect::new(0, 0, w, h);
    let width = if look.scheme == Scheme::HighContrast { 2 } else { (w / 60).max(1) };
    let mut canvas = sprite.canvas();
    canvas.round(whole, all_round(radius), |_| look.place_fill);
    canvas.ring(whole, radius, width, look.place);
    sprite
}

fn draw_face(
    key: Key,
    card: Card,
    look: &Look,
    letters: &dyn window_frame::letters::Letters,
) -> Sprite {
    let (w, h) = (key.w, key.h);
    let mut sprite = Sprite::blank(w, h);
    let mut canvas = sprite.canvas();
    let (wf, hf) = (w as f32, h as f32);
    let radius = (wf * 0.07).round() as i32;
    let whole = Rect::new(0, 0, w, h);
    let high = look.scheme == Scheme::HighContrast;
    let colour = look.suit(card.suit, key.four);
    canvas.round(whole, all_round(radius), |_| look.face);
    canvas.ring(whole, radius, if high { 2 } else { 1 }, look.edge);
    // The rank at the top left and the suit at the top right: both read
    // from the top edge alone.
    let rank = match card.rank.number() {
        1 => "A".to_owned(),
        11 => "J".to_owned(),
        12 => "Q".to_owned(),
        13 => "K".to_owned(),
        number => number.to_string(),
    };
    let face = Face::of((wf * 0.23 * 10.0).round() as i32, 700);
    let shift = if rank == "10" { wf * 0.02 } else { 0.0 };
    letters.write(
        &mut canvas,
        ((wf * 0.075 - shift).round() as i32, (wf * 0.045).round() as i32),
        face,
        &rank,
        colour,
    );
    let shape = Shape::suit(card.suit);
    shape.paint(&mut canvas, wf - wf * 0.19, wf * 0.175, wf * 0.21, colour);
    // The middle.
    let (top, bottom, mid) = (hf * 0.27, hf * 0.90, wf / 2.0);
    let number = card.rank.number();
    if (2..=10).contains(&number) {
        let size = wf * 0.16;
        for &(across, down) in pips(number) {
            let y = top + size * 0.55 + down * (bottom - top - size * 1.1);
            shape.paint(&mut canvas, mid + across * wf * 0.25, y, size, colour);
        }
    } else if number == 1 {
        shape.paint(&mut canvas, mid, (top + bottom) / 2.0, wf * 0.42, colour);
    } else {
        let panel = Rect::new(
            (wf * 0.15).round() as i32,
            (hf * 0.27).round() as i32,
            (wf * 0.70).round() as i32,
            (hf * 0.64).round() as i32,
        );
        let corner = (wf * 0.05).round() as i32;
        if high {
            canvas.ring(panel, corner, 2, Colour::BLACK);
        } else {
            canvas.round(panel, all_round(corner), |_| colour.covering(PANEL_FILL));
            canvas.ring(panel, corner, 1, colour.covering(PANEL_LINE));
        }
        let (py, pw, ph) = (panel.y as f32, panel.w as f32, panel.h as f32);
        let at = (mid, py + ph * 0.26);
        let size = pw * 0.45;
        match number {
            13 => Shape::crown().paint(&mut canvas, at.0, at.1, size, colour),
            12 => Shape::crescent().paint(&mut canvas, at.0, at.1, size, colour),
            _ => {
                Shape::plume().paint(&mut canvas, at.0, at.1, size, colour);
                let vein = [(-0.24, 0.36), (0.0, 0.0), (0.26, -0.38)]
                    .map(|(x, y): (f32, f32)| (at.0 + x * size, at.1 + y * size));
                let lines =
                    [Line { from: vein[0], to: vein[1] }, Line { from: vein[1], to: vein[2] }];
                canvas.stroke(&lines, (size * 0.05).max(1.0), colour.towards(Colour::WHITE, 140));
            }
        }
        let letter = match number {
            13 => "K",
            12 => "Q",
            _ => "J",
        };
        let big = Face::of((wf * 0.36 * 10.0).round() as i32, 700);
        let baseline = py + ph * 0.86;
        let across = mid - letters.width(big, letter) as f32 / 2.0;
        let down = baseline - letters.rows(big) as f32 * 0.8;
        letters.write(
            &mut canvas,
            (across.round() as i32, down.round() as i32),
            big,
            letter,
            colour,
        );
    }
    sprite
}

#[cfg(test)]
mod tests {
    use window_frame::letters::Fixed;

    use super::*;
    use crate::cards::Rank;
    use crate::look::look;

    fn key(scheme: Scheme) -> Key {
        Key { w: 100, h: 140, scheme, four: false, back: Back::Tide }
    }

    fn pixel(sprite: &Sprite, x: i32, y: i32) -> [u8; 4] {
        let at = ((y * sprite.w + x) as usize) * PIXEL;
        [sprite.bytes[at], sprite.bytes[at + 1], sprite.bytes[at + 2], sprite.bytes[at + 3]]
    }

    #[test]
    fn a_face_is_the_color_of_the_card_with_see_through_corners() {
        let mut sprites = Sprites::default();
        sprites.prepare(key(Scheme::Light));
        let paint = look(Scheme::Light);
        let card = Card::new(Suit::Hearts, Rank::Ace, 0);
        let sprite = sprites.face(card, &paint, &Fixed::new());
        assert_eq!(pixel(sprite, 0, 0)[3], 0, "the corner lets the table through");
        assert_eq!(
            pixel(sprite, 50, 100),
            [pixel(sprite, 50, 100)[0], pixel(sprite, 50, 100)[1], pixel(sprite, 50, 100)[2], 255]
        );
        // The big ace is in the middle, in red.
        let middle = pixel(sprite, 50, 77);
        assert_eq!(middle[3], 255);
        assert!(middle[2] > 150 && middle[0] < 100, "red, got {middle:?}");
        // A corner of the card's face is white.
        assert_eq!(pixel(sprite, 20, 130), [255, 255, 255, 255]);
    }

    #[test]
    fn a_back_differs_from_a_face_and_each_back_from_the_others() {
        let tide = draw_back(100, 140, Scheme::Dark, Back::Tide);
        let ember = draw_back(100, 140, Scheme::Dark, Back::Ember);
        assert_ne!(pixel(&tide, 30, 30), pixel(&ember, 30, 30));
        assert_eq!(pixel(&tide, 0, 0)[3], 0);
        assert_eq!(pixel(&tide, 50, 70)[3], 255);
    }

    #[test]
    fn the_high_contrast_back_is_drawn_in_black_and_white_alone() {
        let back = draw_back(100, 140, Scheme::HighContrast, Back::Tide);
        for at in back.bytes.as_chunks::<PIXEL>().0 {
            let [b, g, r] = [at[0], at[1], at[2]];
            assert!(b == g && g == r, "gray only, got {at:?}");
        }
    }

    #[test]
    fn the_sprites_are_kept_for_one_key_and_let_go_when_it_changes() {
        let mut sprites = Sprites::default();
        sprites.prepare(key(Scheme::Dark));
        let _ = sprites.back();
        assert!(sprites.back.is_some());
        sprites.prepare(key(Scheme::Dark));
        assert!(sprites.back.is_some());
        sprites.prepare(key(Scheme::Light));
        assert!(sprites.back.is_none());
    }

    #[test]
    fn a_lifted_shadow_reaches_further_than_a_resting_one_and_high_contrast_has_none() {
        let mut sprites = Sprites::default();
        sprites.prepare(key(Scheme::Dark));
        let paint = look(Scheme::Dark);
        let rest = sprites.shadow(false, 1.0, &paint).map(|(sprite, ..)| sprite.w).unwrap();
        let lifted = sprites.shadow(true, 1.0, &paint).map(|(sprite, ..)| sprite.w).unwrap();
        assert!(lifted > rest);
        sprites.prepare(key(Scheme::HighContrast));
        assert!(sprites.shadow(false, 1.0, &look(Scheme::HighContrast)).is_none());
    }
}
