// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the eyedropper looks: the screens as they stood, the pixels around the
//! one that is pointed at drawn large in a box beside it, with what its color
//! is called, and on top who asks for a color and how one is given.
//!
//! The boxes are drawn in the pixels of the screen they are on, with the
//! colors and corners of a card, and only as the pixel is another.

use dukui_tokens::called::{self, Name, Shade};
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::utils::{Logical, Rectangle};
use window_frame::letters::words;
use window_frame::{Canvas, Colour, Rect, Theme, Zoom};

use super::{Asker, At, Eyedropper, Still};
use crate::look::Dress;
use crate::picture::Picture;
use crate::scene::{Onto, Piece};
use crate::screen_picture::marking::look::{draw_box, rooms};

/// How many pixels show large, across at the least and down: an odd number, so
/// that one is in the middle. More do across where the words under them need
/// the room.
const SHOWN: (i32, i32) = (11, 9);

/// The side of a pixel that shows large, in points.
const SIDE: i32 = 12;

/// How far from the pixel its box lies, in points, so that a pointer of any
/// size leaves the box free.
const AWAY: i32 = 24;

/// What stands for a color that no program is told.
pub const HIDDEN: &str = "Hidden";

/// How a color is given.
const HOW: &str = "Click it, or use the arrows and Enter. Escape ends this.";

/// What the color of this red, green and blue is called.
pub fn called(color: [u8; 3]) -> String {
    let (name, shade) = called::called(color.map(|channel| f64::from(channel) / 255.0));
    let name = match name {
        Name::White => "White",
        Name::Black => "Black",
        Name::Gray => "Gray",
        Name::Red => "Red",
        Name::Orange => "Orange",
        Name::Yellow => "Yellow",
        Name::Green => "Green",
        Name::Mint => "Mint",
        Name::Teal => "Teal",
        Name::Blue => "Blue",
        Name::Indigo => "Indigo",
        Name::Purple => "Purple",
        Name::Pink => "Pink",
        Name::Brown => "Brown",
    };
    match shade {
        Shade::Light => format!("{name}, light"),
        Shade::Dark => format!("{name}, dark"),
        Shade::Plain => name.to_owned(),
    }
}

/// What the box on top says of `asker`.
pub fn wants(asker: Asker<'_>) -> String {
    let Asker { name, reason } = asker;
    if reason.is_empty() {
        format!("{name} wants a color")
    } else {
        format!("{name} wants a color: \u{201c}{reason}\u{201d}")
    }
}

/// Where the box of `size` lies beside the pixel `at` of a screen of `screen`
/// pixels, `away` from it: below it and to its right, or on the side where
/// the screen has room.
fn beside(at: (i32, i32), size: (i32, i32), screen: (i32, i32), away: i32) -> (i32, i32) {
    let place = |at: i32, size: i32, screen: i32| {
        let after = at + away;
        let to = if after + size <= screen { after } else { at - away - size };
        to.clamp(0, (screen - size).max(0))
    };
    (place(at.0, size.0, screen.0), place(at.1, size.1, screen.1))
}

/// What two lines under the pixels that show large say.
pub struct Under<'a> {
    /// The first line.
    pub first: &'a str,
    /// The second, as dark or light as the first.
    pub second: &'a str,
    /// What follows it in a quieter color.
    pub aside: &'a str,
    /// The longest that the second line comes to with its aside. The box has
    /// room for it whatever they are now, so that it keeps its size while the
    /// pointer moves.
    pub longest: &'a str,
}

/// The pixels around the pixel `at` of `still`, the picture of a screen of
/// `size` pixels at `zoom`, each large, and `under` them two lines.
pub fn draw_large(
    dress: &Dress,
    (zoom, screen): (Zoom, (i32, i32)),
    still: &Picture,
    at: (i32, i32),
    under: &Under<'_>,
) -> Picture {
    let theme = &dress.theme.zoomed(zoom);
    let (colors, letters, line) = (&theme.consent, &*dress.letters, theme.hairline);
    let (aside, above, _) = rooms(theme);
    let (face, small) = (theme.text.title_face(), theme.text.menu_face());
    let side = SIDE * line;
    let widest = letters.width(face, under.first).max(letters.width(small, under.longest));
    // Two more at a time keep the one that is pointed at in the middle.
    let more = (widest + aside - SHOWN.0 * side + 2 * side - 1).max(0) / (2 * side) * 2;
    let shown = (SHOWN.0 + more, SHOWN.1);
    let grid = (shown.0 * side, shown.1 * side);
    let foot = above + letters.rows(face) + letters.rows(small) + above;
    // The line around the box goes past it, and is a part of it here.
    let edge = 2 * line;
    let size = (grid.0 + 2 * edge, grid.1 + foot + 2 * edge);
    let (x, y) = beside(at, size, screen, AWAY * line);
    let around = Rect::new(x, y, size.0, size.1);
    let from = (at.0 - shown.0 / 2, at.1 - shown.1 / 2);
    let there = Rect::new(from.0, from.1, shown.0, shown.1);
    let seen = there.shared(&Rect::new(0, 0, screen.0, screen.1));
    let pixels = still.part(seen);
    Picture::of(zoom, around.grown(line), |canvas| {
        draw_box(theme, around, canvas);
        let corner = (around.x + edge, around.y + edge);
        let cell = |x: i32, y: i32| {
            Rect::new(corner.0 + (x - from.0) * side, corner.1 + (y - from.1) * side, side, side)
        };
        // What is past the screen's edge has the box's own ground.
        let places =
            (seen.y..seen.bottom()).flat_map(|y| (seen.x..seen.right()).map(move |x| (x, y)));
        for ((x, y), pixel) in places.zip(pixels.as_chunks::<4>().0) {
            let [blue, green, red, _] = *pixel;
            canvas.fill(cell(x, y), Colour::rgb(u32::from_be_bytes([0, red, green, blue])));
        }
        // Two lines, one of which shows on any color.
        outline(canvas, cell(at.0, at.1).grown(2 * line), line, colors.background);
        outline(canvas, cell(at.0, at.1).grown(line), line, colors.warn);
        let room = grid.0 - aside;
        let (left, top) = (corner.0 + aside / 2, corner.1 + grid.1 + above);
        words(canvas, letters, (left, top), room, face, under.first, colors.text, None);
        let top = top + letters.rows(face);
        words(canvas, letters, (left, top), room, small, under.second, colors.text, None);
        let after = letters.width(small, under.second);
        let (left, room) = (left + after, room - after);
        words(canvas, letters, (left, top), room, small, under.aside, colors.muted, None);
    })
}

/// The code of a color, as the box beside the pointer writes it.
pub fn code([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02X}{green:02X}{blue:02X}")
}

/// Draws the line around `rect`, `width` wide and in it.
fn outline(canvas: &mut Canvas<'_>, rect: Rect, width: i32, color: Colour) {
    let Rect { x, y, w, h } = rect;
    for side in [
        Rect::new(x, y, w, width),
        Rect::new(x, rect.bottom() - width, w, width),
        Rect::new(x, y, width, h),
        Rect::new(rect.right() - width, y, width, h),
    ] {
        canvas.fill(side, color);
    }
}

/// The box that says who asks, for a screen of `size` at `zoom`: on its top,
/// or at its foot.
fn draw_asker(dress: &Dress, (zoom, size): (Zoom, (i32, i32)), says: &str, top: bool) -> Picture {
    let theme: &Theme = &dress.theme.zoomed(zoom);
    let (colors, letters, margin) = (&theme.consent, &*dress.letters, theme.banner.margin);
    let (aside, above, _) = rooms(theme);
    let (face, small) = (theme.text.title_face(), theme.text.menu_face());
    let widest = letters.width(face, says).max(letters.width(small, HOW));
    let room = widest.min(size.0 - 2 * margin - 2 * aside).max(1);
    let rows = letters.rows(face) + above / 2 + letters.rows(small);
    let (width, height) = (room + 2 * aside, rows + 2 * above);
    let y = if top { margin } else { size.1 - margin - height };
    let around = Rect::new((size.0 - width) / 2, y, width, height);
    Picture::of(zoom, around.grown(theme.hairline), |canvas| {
        draw_box(theme, around, canvas);
        let (left, top) = (around.x + aside, around.y + above);
        words(canvas, letters, (left, top), room, face, says, colors.text, None);
        let under = top + letters.rows(face) + above / 2;
        words(canvas, letters, (left, under), room, small, HOW, colors.muted, None);
    })
}

/// The boxes as they were drawn last.
#[derive(Debug)]
pub struct Drawn {
    /// Who asks, on the top of each screen and at its foot.
    asker: Vec<[Picture; 2]>,
    /// The pixels that show large, and the pixel in their middle.
    large: Option<(At, Picture)>,
}

impl Drawn {
    /// Those for `asker` on `stills`.
    pub fn new(dress: &Dress, asker: Asker<'_>, stills: &[Still]) -> Drawn {
        let says = wants(asker);
        let on = |still: &Still| {
            [true, false].map(|top| draw_asker(dress, (still.on.zoom, still.on.size), &says, top))
        };
        Drawn { asker: stills.iter().map(on).collect(), large: None }
    }

    /// Draws the pixels around the pixel `at`, which is of `color` and on
    /// `still`, if they are not drawn.
    pub fn settle(&mut self, dress: &Dress, still: &Still, at: At, color: Option<[u8; 3]>) {
        if self.large.as_ref().is_none_or(|(was, _)| *was != at) {
            // Where no program is told the color, that is what it says, which
            // is longer than any color's name.
            let longest = "No app is told it";
            let hidden = || (HIDDEN.to_owned(), longest.to_owned());
            let (code, name) = color.map_or_else(hidden, |color| (code(color), called(color)));
            let under = Under { first: &code, second: "", aside: &name, longest };
            let on = (still.on.zoom, still.on.size);
            let large = draw_large(dress, on, &still.picture, at.1, &under);
            self.large = Some((at, large));
        }
    }

    /// The boxes on the screen at place `on`, from the front to the back. Who
    /// asks is said on its top, and at its foot while the pixels are there.
    pub fn boxes(&self, on: usize) -> impl Iterator<Item = &Picture> {
        let large = self.large.as_ref().filter(|((of, _), _)| *of == on).map(|(_, large)| large);
        let asker = large.zip(self.asker.get(on)).map(|(large, [top, foot])| {
            let covered = large.rect().shared(&top.rect());
            if covered.is_empty() { top } else { foot }
        });
        large.into_iter().chain(asker)
    }
}

impl Eyedropper {
    /// Adds to `pieces` what the screen whose area of the desktop is `area`
    /// shows, from the front to the back.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        area: Rectangle<i32, Logical>,
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let on = self.stills().iter().position(|still| still.on.area == area);
        let Some((on, still)) = on.map(|on| (on, &self.stills()[on])) else { return Ok(()) };
        let corner = onto.place(area.loc);
        for picture in self.drawn().boxes(on).chain([&still.picture]) {
            pieces.push(Piece::Own(picture.laid(renderer, corner, onto.zoom())?));
        }
        Ok(())
    }
}
